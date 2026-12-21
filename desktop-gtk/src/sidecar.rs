//! Crash-isolated client for the Kotlin/JVM `desktop-core sidecar` worker process.
//!
//! Communicates over newline-delimited JSON-RPC on stdin/stdout. If an extension crashes the
//! JVM (for example, HotSpot `generateOopMap.cpp` under `-Xverify:none`), the UI stays alive,
//! surfaces the stderr tail, and transparently restarts the sidecar on the next request.

use crate::model::{
    ChapterItem, ExtensionInfo, FetchImageReply, MangaItem, MangasPage, PageItem,
    PluginDescribeReply, SidecarPing, SourceFilter, SourcePrefsReply,
};
use anyhow::{Context, Result, anyhow, bail};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

const STDERR_RING_LIMIT: usize = 40;

struct SidecarProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

impl SidecarProcess {
    fn spawn(bin_path: &PathBuf) -> Result<Self> {
        let mut cmd = Command::new(bin_path);
        cmd.arg("sidecar")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if std::env::var_os("JAVA_HOME").is_none()
            && PathBuf::from("/usr/lib/jvm/java-25-openjdk").is_dir()
        {
            cmd.env("JAVA_HOME", "/usr/lib/jvm/java-25-openjdk");
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("spawning sidecar {}", bin_path.display()))?;
        let stdin = child.stdin.take().context("sidecar stdin unavailable")?;
        let stdout = BufReader::new(child.stdout.take().context("sidecar stdout unavailable")?);
        let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_RING_LIMIT)));

        if let Some(stderr) = child.stderr.take() {
            let tail = Arc::clone(&stderr_tail);
            thread::Builder::new()
                .name("sidecar-stderr".into())
                .spawn(move || {
                    let reader = BufReader::new(stderr);
                    for line in reader.lines().map_while(Result::ok) {
                        let mut guard = tail.lock().expect("stderr tail lock poisoned");
                        if guard.len() >= STDERR_RING_LIMIT {
                            guard.pop_front();
                        }
                        guard.push_back(line);
                    }
                })
                .ok();
        }

        Ok(Self {
            child,
            stdin,
            stdout,
            next_id: 1,
            stderr_tail,
        })
    }

    fn stderr_summary(&self) -> String {
        let guard = self.stderr_tail.lock().expect("stderr tail lock poisoned");
        let lines: Vec<&str> = guard
            .iter()
            .map(String::as_str)
            .filter(|l| !l.contains("Options -Xverify:none"))
            .rev()
            .take(6)
            .collect();
        if lines.is_empty() {
            return String::new();
        }
        lines.into_iter().rev().collect::<Vec<_>>().join(" | ")
    }

    fn call_raw(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({
            "id": id,
            "method": method,
            "params": params,
        });
        let mut line = serde_json::to_string(&payload).context("serializing sidecar request")?;
        line.push('\n');

        if let Err(err) = self
            .stdin
            .write_all(line.as_bytes())
            .and_then(|()| self.stdin.flush())
        {
            let tail = self.stderr_summary();
            return Err(anyhow!("sidecar crashed before {method}: {err} ({tail})"));
        }

        let mut resp_line = String::new();
        match self.stdout.read_line(&mut resp_line) {
            Ok(0) => {
                let status = self.child.try_wait().ok().flatten();
                let tail = self.stderr_summary();
                bail!("JVM sidecar exited unexpectedly ({status:?}) during {method}. {tail}");
            }
            Ok(_) => {}
            Err(err) => {
                let tail = self.stderr_summary();
                bail!("reading sidecar reply for {method}: {err}. {tail}");
            }
        }

        let resp: Value = serde_json::from_str(&resp_line)
            .with_context(|| format!("invalid JSON from sidecar for {method}: {resp_line}"))?;
        let ok = resp.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if !ok {
            let msg = resp
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown sidecar error");
            bail!("{msg}");
        }
        Ok(resp.get("result").cloned().unwrap_or(Value::Null))
    }
}

impl Drop for SidecarProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Thread-safe handle to the supervised JVM sidecar process.
#[derive(Clone)]
pub struct SidecarClient {
    bin_path: PathBuf,
    inner: Arc<Mutex<Option<SidecarProcess>>>,
}

impl SidecarClient {
    #[must_use]
    pub fn new(custom_bin: Option<String>) -> Self {
        let bin_path = custom_bin
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(discover_sidecar_bin);
        Self {
            bin_path,
            inner: Arc::new(Mutex::new(None)),
        }
    }

    #[must_use]
    pub fn binary_path(&self) -> &PathBuf {
        &self.bin_path
    }

    /// Stops and clears the current sidecar process (next call will spawn a fresh one).
    pub fn restart(&self) -> Result<SidecarPing> {
        {
            let mut guard = self.inner.lock().expect("sidecar lock poisoned");
            *guard = None;
        }
        self.ping()
    }

    fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let mut guard = self.inner.lock().expect("sidecar lock poisoned");
        if guard.is_none() {
            if !self.bin_path.is_file() {
                bail!(
                    "desktop-core sidecar not found at {}. Run: ./gradlew :desktop-core:installDist",
                    self.bin_path.display()
                );
            }
            *guard = Some(SidecarProcess::spawn(&self.bin_path)?);
        }
        let proc = guard.as_mut().expect("sidecar initialized");
        let val = match proc.call_raw(method, params) {
            Ok(v) => v,
            Err(err) => {
                // Drop dead sidecar if it exited/crashed so the next call recovers cleanly.
                if proc.child.try_wait().ok().flatten().is_some()
                    || err.to_string().contains("exited unexpectedly")
                    || err.to_string().contains("sidecar crashed")
                {
                    *guard = None;
                }
                return Err(err);
            }
        };
        serde_json::from_value(val).with_context(|| format!("decoding reply for {method}"))
    }

    pub fn ping(&self) -> Result<SidecarPing> {
        self.call("ping", json!({}))
    }

    pub fn list_extensions(&self) -> Result<Vec<ExtensionInfo>> {
        self.call("ext.list", json!({}))
    }

    pub fn install_apk(&self, apk_path: &str) -> Result<Value> {
        self.call("ext.install", json!({ "apkPath": apk_path }))
    }

    pub fn install_url(&self, url: &str, file_name: &str) -> Result<Value> {
        self.call(
            "ext.install_url",
            json!({ "url": url, "fileName": file_name }),
        )
    }

    pub fn uninstall_extension(&self, package_name: &str) -> Result<Value> {
        self.call("ext.uninstall", json!({ "packageName": package_name }))
    }

    pub fn load_extension_pkg(&self, package_name: &str) -> Result<ExtensionInfo> {
        self.call("ext.load", json!({ "packageName": package_name }))
    }

    pub fn load_dir(&self, dir_path: &str) -> Result<Vec<ExtensionInfo>> {
        self.call("ext.load_dir", json!({ "dirPath": dir_path }))
    }

    pub fn popular(&self, package_name: &str, source_id: &str, page: i32) -> Result<MangasPage> {
        self.call(
            "ext.popular",
            json!({ "packageName": package_name, "sourceId": source_id, "page": page }),
        )
    }

    pub fn latest(&self, package_name: &str, source_id: &str, page: i32) -> Result<MangasPage> {
        self.call(
            "ext.latest",
            json!({ "packageName": package_name, "sourceId": source_id, "page": page }),
        )
    }

    pub fn search(
        &self,
        package_name: &str,
        source_id: &str,
        query: &str,
        page: i32,
    ) -> Result<MangasPage> {
        self.search_with_filters(package_name, source_id, query, page, None)
    }

    pub fn search_with_filters(
        &self,
        package_name: &str,
        source_id: &str,
        query: &str,
        page: i32,
        filters: Option<&[SourceFilter]>,
    ) -> Result<MangasPage> {
        let mut params = json!({
            "packageName": package_name,
            "sourceId": source_id,
            "query": query,
            "page": page,
        });
        if let Some(list) = filters
            && !list.is_empty()
        {
            params["filters"] = serde_json::to_value(list).context("serializing filters")?;
        }
        self.call("ext.search", params)
    }

    pub fn filters(&self, package_name: &str, source_id: &str) -> Result<Vec<SourceFilter>> {
        self.call(
            "ext.filters",
            json!({ "packageName": package_name, "sourceId": source_id }),
        )
    }

    pub fn source_prefs(&self, package_name: &str, source_id: &str) -> Result<SourcePrefsReply> {
        self.call(
            "ext.prefs",
            json!({ "packageName": package_name, "sourceId": source_id }),
        )
    }

    pub fn set_source_pref(
        &self,
        package_name: &str,
        source_id: &str,
        key: &str,
        kind: &str,
        value: Value,
    ) -> Result<Value> {
        let mut params = json!({
            "packageName": package_name,
            "sourceId": source_id,
            "key": key,
            "kind": kind,
        });
        if kind == "STRING_SET" {
            params["values"] = value;
        } else {
            params["value"] = value;
        }
        self.call("ext.set_pref", params)
    }

    pub fn details(
        &self,
        package_name: &str,
        source_id: &str,
        manga_url: &str,
        title: &str,
    ) -> Result<MangaItem> {
        self.call(
            "ext.details",
            json!({ "packageName": package_name, "sourceId": source_id, "mangaUrl": manga_url, "title": title }),
        )
    }

    pub fn chapters(
        &self,
        package_name: &str,
        source_id: &str,
        manga_url: &str,
        title: &str,
    ) -> Result<Vec<ChapterItem>> {
        self.call(
            "ext.chapters",
            json!({ "packageName": package_name, "sourceId": source_id, "mangaUrl": manga_url, "title": title }),
        )
    }

    pub fn pages(
        &self,
        package_name: &str,
        source_id: &str,
        chapter_url: &str,
        memo: Option<&Value>,
    ) -> Result<Vec<PageItem>> {
        let mut params = json!({
            "packageName": package_name,
            "sourceId": source_id,
            "chapterUrl": chapter_url,
        });
        if let Some(m) = memo {
            params["memo"] = m.clone();
        }
        self.call("ext.pages", params)
    }

    pub fn fetch_image(
        &self,
        package_name: &str,
        source_id: &str,
        url: &str,
        cache_key: &str,
    ) -> Result<FetchImageReply> {
        self.call(
            "ext.fetch_image",
            json!({ "packageName": package_name, "sourceId": source_id, "url": url, "cacheKey": cache_key }),
        )
    }

    pub fn plugin_describe(&self, apk_path: &str) -> Result<PluginDescribeReply> {
        self.call("plugin.describe", json!({ "apkPath": apk_path }))
    }

    #[allow(dead_code)]
    pub fn plugin_call(
        &self,
        apk_path: &str,
        method: &str,
        args_json: &str,
        image_path: Option<&str>,
    ) -> Result<Value> {
        let mut params = json!({
            "apkPath": apk_path,
            "method": method,
            "argsJson": args_json,
        });
        if let Some(p) = image_path {
            params["imagePath"] = json!(p);
        }
        self.call("plugin.call", params)
    }

    pub fn clear_cache(&self) -> Result<Value> {
        self.call("cache.clear", json!({}))
    }
}

fn discover_sidecar_bin() -> PathBuf {
    let candidates = [
        PathBuf::from("desktop-core/build/install/desktop-core/bin/desktop-core"),
        PathBuf::from("../desktop-core/build/install/desktop-core/bin/desktop-core"),
    ];
    for c in candidates {
        if c.is_file() {
            return c;
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let beside = dir.join("desktop-core-sidecar/bin/desktop-core");
        if beside.is_file() {
            return beside;
        }
    }
    PathBuf::from("desktop-core/build/install/desktop-core/bin/desktop-core")
}
