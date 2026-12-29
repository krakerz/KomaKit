//! Crash-isolated client for the Kotlin/JVM `desktop-core sidecar` worker process.
//!
//! Communicates over newline-delimited JSON-RPC on stdin/stdout. If an extension crashes the
//! JVM (for example, HotSpot `generateOopMap.cpp` under `-Xverify:none`), the UI stays alive,
//! surfaces the stderr tail, and transparently restarts the sidecar on the next request.

use crate::model::{
    BrowserPurpose, BrowserSession, BrowserStatus, Challenge, ChallengeKind, ChapterItem,
    ExtensionInfo, FetchImageReply, LocalDir, MangaItem, MangasPage, PageItem,
    PluginClearCacheResult, PluginDescribeReply, PluginInfo, PluginManagedCallResult,
    PluginReleaseCheck, PluginSettingsPayload, SettingValue, SidecarPing, SourceFilter,
    SourcePrefsReply,
};
use anyhow::{Context, Result, anyhow, bail};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

const STDERR_RING_LIMIT: usize = 40;
const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(90);
/// Installs and extension/plugin loading download APKs and convert dex, so they get longer.
const LONG_CALL_TIMEOUT: Duration = Duration::from_secs(300);
const PLUGIN_LONG_TIMEOUT: Duration = Duration::from_secs(120);
const PLUGIN_MEDIUM_TIMEOUT: Duration = Duration::from_secs(45);
const PLUGIN_SHORT_TIMEOUT: Duration = Duration::from_secs(20);

#[allow(dead_code)]
pub const PLUGIN_ERR_NOT_SUPPORTED: i32 = 1;
#[allow(dead_code)]
pub const PLUGIN_ERR_INTERNAL: i32 = 2;
#[allow(dead_code)]
pub const PLUGIN_ERR_BAD_ARGS: i32 = 3;
pub const PLUGIN_ERR_CANCELLED: i32 = 4;
#[allow(dead_code)]
pub const PLUGIN_ERR_FORBIDDEN: i32 = 5;

/// Typed error returned by the sidecar when a `plugin.*` RPC fails with a `pluginErrorCode`.
#[derive(Debug, Clone)]
pub struct PluginRpcError {
    pub code: i32,
    pub message: String,
}

impl std::fmt::Display for PluginRpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PluginRpcError {}

/// A source needs a check that only the user can pass, in a browser window.
#[derive(Debug, Clone)]
pub struct ChallengeRequired {
    pub challenge: Challenge,
    message: String,
}

impl std::fmt::Display for ChallengeRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ChallengeRequired {}

/// Returns the challenge details if `err` (or a wrapped cause) is a [`ChallengeRequired`].
#[must_use]
pub fn challenge_of(err: &anyhow::Error) -> Option<&Challenge> {
    err.downcast_ref::<ChallengeRequired>()
        .map(|c| &c.challenge)
}

fn is_plugin_method(method: &str) -> bool {
    method.starts_with("plugin.")
}

/// How long a request may take before it times out (non-plugin timeouts kill the sidecar).
fn timeout_for(method: &str) -> Duration {
    match method {
        "ext.install_url" | "ext.install" | "ext.load_dir" | "ext.load" | "plugin.describe" => {
            LONG_CALL_TIMEOUT
        }
        "plugin.call" | "plugin.install_url" => PLUGIN_LONG_TIMEOUT,
        "plugin.install"
        | "plugin.set_enabled"
        | "plugin.set_trust"
        | "plugin.check_update"
        | "plugin.uninstall" => PLUGIN_MEDIUM_TIMEOUT,
        "plugin.list"
        | "plugin.cancel"
        | "plugin.settings_schema"
        | "plugin.set_setting"
        | "plugin.clear_cache" => PLUGIN_SHORT_TIMEOUT,
        _ => DEFAULT_CALL_TIMEOUT,
    }
}

type PendingMap = HashMap<u64, mpsc::Sender<io::Result<Value>>>;

struct SidecarProcess {
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    next_id: AtomicU64,
    pending: Arc<Mutex<PendingMap>>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    dead: AtomicBool,
    exit_logged: AtomicBool,
}

/// The JVM prints this warning at every start.
fn is_stderr_noise(line: &str) -> bool {
    line.contains("Options -Xverify:none")
}

/// Returns `<sidecar_home>/jre` when a bundled Java runtime sits beside `bin/desktop-core[.args]`.
#[cfg(any(not(windows), test))]
fn bundled_jre_home(start_file: &Path) -> Option<PathBuf> {
    let home = std::path::absolute(start_file)
        .ok()?
        .ancestors()
        .nth(2)?
        .to_path_buf();
    let jre = home.join("jre");
    let java = jre
        .join("bin")
        .join(if cfg!(windows) { "java.exe" } else { "java" });
    java.is_file().then_some(jre)
}

impl SidecarProcess {
    fn spawn(bin_path: &Path) -> Result<Self> {
        #[cfg(windows)]
        let mut cmd = sidecar_command(bin_path)?;
        #[cfg(not(windows))]
        let mut cmd = Command::new(bin_path);
        cmd.arg("sidecar");

        #[cfg(not(windows))]
        if let Some(jre) = bundled_jre_home(bin_path) {
            cmd.env("JAVA_HOME", jre);
        } else if std::env::var_os("JAVA_HOME").is_none()
            && PathBuf::from("/usr/lib/jvm/java-25-openjdk").is_dir()
        {
            cmd.env("JAVA_HOME", "/usr/lib/jvm/java-25-openjdk");
        }

        tracing::info!("starting the sidecar {}", bin_path.display());
        Self::spawn_command(cmd).with_context(|| {
            format!(
                "starting the sidecar {} (needs Java 25 or newer)",
                bin_path.display()
            )
        })
    }

    fn spawn_command(mut cmd: Command) -> Result<Self> {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take().context("sidecar stdin unavailable")?;
        let stdout = child.stdout.take().context("sidecar stdout unavailable")?;
        let pending: Arc<Mutex<PendingMap>> = Arc::default();
        let demux_pending = Arc::clone(&pending);
        thread::Builder::new()
            .name("sidecar-stdout".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) => match serde_json::from_str::<Value>(&line) {
                            Ok(val) => {
                                if let Some(id) = val.get("id").and_then(Value::as_u64) {
                                    let tx = demux_pending
                                        .lock()
                                        .expect("sidecar pending lock poisoned")
                                        .remove(&id);
                                    if let Some(tx) = tx {
                                        let _ = tx.send(Ok(val));
                                    } else {
                                        tracing::warn!(
                                            "ignoring sidecar reply for unknown/timed-out id {id}"
                                        );
                                    }
                                } else {
                                    // Replies can hold settings or logins, so only their size is logged.
                                    tracing::warn!(
                                        "sidecar reply missing id ({} bytes)",
                                        line.len()
                                    );
                                }
                            }
                            Err(err) => {
                                tracing::warn!(
                                    "invalid JSON from sidecar ({} bytes): {err}",
                                    line.len()
                                );
                            }
                        },
                        Err(err) => {
                            let mut map =
                                demux_pending.lock().expect("sidecar pending lock poisoned");
                            for (_, tx) in map.drain() {
                                let _ = tx.send(Err(io::Error::new(err.kind(), err.to_string())));
                            }
                            break;
                        }
                    }
                }
                // Drop all remaining senders so waiting callers wake up with Disconnected.
                demux_pending
                    .lock()
                    .expect("sidecar pending lock poisoned")
                    .clear();
            })
            .context("spawning sidecar stdout reader")?;
        let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_RING_LIMIT)));

        if let Some(stderr) = child.stderr.take() {
            let tail = Arc::clone(&stderr_tail);
            thread::Builder::new()
                .name("sidecar-stderr".into())
                .spawn(move || {
                    let reader = BufReader::new(stderr);
                    // `lines()` ends at the first one that isn't UTF-8, and then a full pipe blocks the sidecar.
                    for line in reader.split(b'\n').map_while(Result::ok) {
                        let line = String::from_utf8_lossy(&line).trim_end().to_owned();
                        if !is_stderr_noise(&line) {
                            tracing::info!(target: "sidecar", "{line}");
                        }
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
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            next_id: AtomicU64::new(1),
            pending,
            stderr_tail,
            dead: AtomicBool::new(false),
            exit_logged: AtomicBool::new(false),
        })
    }

    fn is_dead(&self) -> bool {
        if self.dead.load(Ordering::Acquire) {
            return true;
        }
        let status = self
            .child
            .lock()
            .expect("sidecar child lock poisoned")
            .try_wait()
            .ok()
            .flatten();
        if let Some(status) = status {
            self.dead.store(true, Ordering::Release);
            self.log_exit("exited", status);
        }
        status.is_some()
    }

    /// Several places can notice the exit first; only that one logs it.
    fn log_exit(&self, how: &str, status: ExitStatus) {
        if !self.exit_logged.swap(true, Ordering::AcqRel) {
            tracing::info!("sidecar {how} ({status})");
        }
    }

    fn stderr_summary(&self) -> String {
        let guard = self.stderr_tail.lock().expect("stderr tail lock poisoned");
        let lines: Vec<&str> = guard
            .iter()
            .map(String::as_str)
            .filter(|l| !is_stderr_noise(l))
            .rev()
            .take(6)
            .collect();
        if lines.is_empty() {
            return String::new();
        }
        lines.into_iter().rev().collect::<Vec<_>>().join(" | ")
    }

    fn call_raw(&self, method: &str, params: Value) -> Result<Value> {
        self.call_raw_with_timeout(method, params, timeout_for(method))
    }

    fn call_raw_with_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let payload = json!({
            "id": id,
            "method": method,
            "params": params,
        });
        let mut line = serde_json::to_string(&payload).context("serializing sidecar request")?;
        line.push('\n');

        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .expect("sidecar pending lock poisoned")
            .insert(id, tx);

        let write_res = {
            let mut stdin = self.stdin.lock().expect("sidecar stdin lock poisoned");
            stdin
                .write_all(line.as_bytes())
                .and_then(|()| stdin.flush())
        };
        if let Err(err) = write_res {
            self.pending
                .lock()
                .expect("sidecar pending lock poisoned")
                .remove(&id);
            self.kill();
            let tail = self.stderr_summary();
            return Err(anyhow!("sidecar crashed before {method}: {err} ({tail})"));
        }

        let resp = match rx.recv_timeout(timeout) {
            Ok(Ok(val)) => val,
            Ok(Err(err)) => {
                self.kill();
                let tail = self.stderr_summary();
                bail!("reading sidecar reply for {method}: {err}. {tail}");
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.dead.store(true, Ordering::Release);
                let status = self
                    .child
                    .lock()
                    .expect("sidecar child lock poisoned")
                    .try_wait()
                    .ok()
                    .flatten();
                if let Some(status) = status {
                    self.log_exit("exited", status);
                }
                let tail = self.stderr_summary();
                bail!("JVM sidecar exited unexpectedly ({status:?}) during {method}. {tail}");
            }
            Err(RecvTimeoutError::Timeout) => {
                self.pending
                    .lock()
                    .expect("sidecar pending lock poisoned")
                    .remove(&id);
                if is_plugin_method(method) {
                    let tail = self.stderr_summary();
                    bail!(
                        "plugin call timed out after {}s during {method}. {tail}",
                        timeout.as_secs()
                    );
                }
                self.kill();
                let tail = self.stderr_summary();
                bail!(
                    "sidecar timed out after {}s during {method}; restarting it. {tail}",
                    timeout.as_secs()
                );
            }
        };

        let ok = resp.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if !ok {
            let msg = resp
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown sidecar error");
            if let Some(challenge) = resp
                .get("challenge")
                .and_then(|c| serde_json::from_value(c.clone()).ok())
            {
                return Err(ChallengeRequired {
                    challenge,
                    message: msg.to_owned(),
                }
                .into());
            }
            if let Some(code) = resp.get("pluginErrorCode").and_then(Value::as_i64) {
                return Err(PluginRpcError {
                    code: code as i32,
                    message: msg.to_owned(),
                }
                .into());
            }
            bail!("{msg}");
        }
        Ok(resp.get("result").cloned().unwrap_or(Value::Null))
    }

    fn kill(&self) {
        self.dead.store(true, Ordering::Release);
        let mut child = self.child.lock().expect("sidecar child lock poisoned");
        let how = match child.try_wait() {
            Ok(Some(_)) => "exited",
            _ => "stopped by KomaKit",
        };
        // Ends the sidecar's browser as well; on Unix a watchdog process does that.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill")
                .args(["/T", "/F", "/PID", &child.id().to_string()])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
        let _ = child.kill();
        let status = child.wait();
        drop(child);
        if let Ok(status) = status {
            self.log_exit(how, status);
        }
    }
}

impl Drop for SidecarProcess {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Marks queued background work as no longer wanted. Clones share the flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug, Clone, Copy)]
enum Priority {
    User,
    Image,
}

#[derive(Default)]
struct GateState {
    busy: bool,
    user_waiting: usize,
}

/// Admits one request at a time to the single-threaded sidecar, user requests before images.
/// A plain mutex would let a backlog of cover fetches starve the next click.
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    freed: Condvar,
}

impl Gate {
    fn acquire(&self, priority: Priority) -> GateGuard<'_> {
        let mut state = self.state.lock().expect("sidecar gate lock poisoned");
        match priority {
            Priority::User => {
                state.user_waiting += 1;
                state = self
                    .freed
                    .wait_while(state, |s| s.busy)
                    .expect("sidecar gate lock poisoned");
                state.user_waiting -= 1;
            }
            Priority::Image => {
                state = self
                    .freed
                    .wait_while(state, |s| s.busy || s.user_waiting > 0)
                    .expect("sidecar gate lock poisoned");
            }
        }
        state.busy = true;
        GateGuard(self)
    }
}

struct GateGuard<'a>(&'a Gate);

impl Drop for GateGuard<'_> {
    fn drop(&mut self) {
        self.0
            .state
            .lock()
            .expect("sidecar gate lock poisoned")
            .busy = false;
        self.0.freed.notify_all();
    }
}

/// What the sidecar needs to ask a source about a title.
#[derive(Debug, Clone, Copy)]
pub struct MangaRef<'a> {
    pub url: &'a str,
    pub title: &'a str,
    /// What the source stored with the title; some can't find it again without.
    pub memo: Option<&'a Value>,
}

impl MangaRef<'_> {
    fn params(self, package_name: &str, source_id: &str) -> Value {
        let mut params = json!({
            "packageName": package_name,
            "sourceId": source_id,
            "mangaUrl": self.url,
            "title": self.title,
        });
        if let Some(memo) = self.memo {
            params["memo"] = memo.clone();
        }
        params
    }
}

impl<'a> From<&'a MangaItem> for MangaRef<'a> {
    fn from(manga: &'a MangaItem) -> Self {
        Self {
            url: &manga.url,
            title: &manga.title,
            memo: manga.memo.as_ref(),
        }
    }
}

/// What a source gets to know about a chapter when it lists the pages.
#[derive(Debug, Clone, Copy)]
pub struct ChapterRef<'a> {
    pub url: &'a str,
    pub name: &'a str,
    pub memo: Option<&'a Value>,
}

/// Thread-safe handle to the supervised JVM sidecar process.
#[derive(Clone)]
pub struct SidecarClient {
    bin_path: PathBuf,
    inner: Arc<Mutex<Option<Arc<SidecarProcess>>>>,
    gate: Arc<Gate>,
    spawns: Arc<AtomicU64>,
    /// Set when a process died or was killed after a failed request, until the next spawn.
    lost: Arc<AtomicBool>,
    /// Packages that crashed the sidecar: an image request would load them again.
    blocked: Arc<Mutex<BTreeSet<String>>>,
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
            gate: Arc::default(),
            spawns: Arc::default(),
            lost: Arc::default(),
            blocked: Arc::default(),
        }
    }

    #[must_use]
    pub fn binary_path(&self) -> &PathBuf {
        &self.bin_path
    }

    /// How many sidecar processes have been started. A change means loaded extensions were lost.
    #[must_use]
    pub fn spawn_generation(&self) -> u64 {
        self.spawns.load(Ordering::Acquire)
    }

    /// Whether the sidecar went down since the last call and nothing has respawned it yet.
    /// Reports each loss once, so a sidecar that cannot start is not retried forever.
    #[must_use]
    pub fn take_lost(&self) -> bool {
        self.lost.swap(false, Ordering::AcqRel)
    }

    /// Replaces the set of packages whose image and page list requests are refused.
    pub fn set_blocked(&self, packages: BTreeSet<String>) {
        *self.blocked() = packages;
    }

    fn refuse_blocked(&self, package_name: &str) -> Result<()> {
        if self.blocked().contains(package_name) {
            bail!("{package_name} crashed the sidecar. Load it again from Extensions to retry.");
        }
        Ok(())
    }

    fn blocked(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.blocked.lock().expect("blocked set lock poisoned")
    }

    /// Stops any running sidecar process and runs `f` while holding both the request gate and
    /// the process lock, preventing gated and ungated callers from respawning it mid-operation.
    pub fn with_stopped<T>(&self, f: impl FnOnce() -> T) -> T {
        let _turn = self.gate.acquire(Priority::User);
        let mut guard = self.inner.lock().expect("sidecar lock poisoned");
        if let Some(proc) = guard.take() {
            proc.kill();
        }
        f()
    }

    /// Stops and clears the current sidecar process (next call will spawn a fresh one).
    pub fn restart(&self) -> Result<SidecarPing> {
        self.with_stopped(|| {});
        self.ping()
    }

    fn ensure_process(&self) -> Result<Arc<SidecarProcess>> {
        let mut guard = self.inner.lock().expect("sidecar lock poisoned");
        if let Some(proc) = guard.as_ref()
            && !proc.is_dead()
        {
            return Ok(Arc::clone(proc));
        }
        if !self.bin_path.is_file() {
            bail!(
                "desktop-core sidecar not found at {}. Run: ./gradlew :desktop-core:installDist",
                self.bin_path.display()
            );
        }
        let proc = Arc::new(SidecarProcess::spawn(&self.bin_path)?);
        *guard = Some(Arc::clone(&proc));
        self.lost.store(false, Ordering::Release);
        self.spawns.fetch_add(1, Ordering::AcqRel);
        Ok(proc)
    }

    fn evict_process(&self, proc: &Arc<SidecarProcess>) {
        let mut guard = self.inner.lock().expect("sidecar lock poisoned");
        if guard.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, proc)) {
            *guard = None;
            self.lost.store(true, Ordering::Release);
        }
    }

    fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let _turn = self.gate.acquire(Priority::User);
        self.call_admitted(method, params)
    }

    /// Calls a `plugin.*` RPC without holding `self.gate` so plugin work runs concurrently.
    fn call_plugin<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        self.call_admitted(method, params)
    }

    /// Sends one request without holding `self.inner` while waiting for the reply.
    fn call_admitted<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let proc = self.ensure_process()?;
        let val = match proc.call_raw(method, params) {
            Ok(v) => v,
            Err(err) => {
                // Drop dead sidecar if it exited/crashed so the next call recovers cleanly.
                let plugin_timeout =
                    is_plugin_method(method) && err.to_string().contains("plugin call timed out");
                if !plugin_timeout
                    && (proc.is_dead()
                        || err.to_string().contains("exited unexpectedly")
                        || err.to_string().contains("sidecar crashed")
                        || err.to_string().contains("reading sidecar reply")
                        || err.to_string().contains("timed out"))
                {
                    self.evict_process(&proc);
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

    pub fn unload_extension_pkg(&self, package_name: &str) -> Result<Value> {
        self.call("ext.unload", json!({ "packageName": package_name }))
    }

    pub fn load_extension_pkg(&self, package_name: &str) -> Result<ExtensionInfo> {
        let info = self.call("ext.load", json!({ "packageName": package_name }))?;
        self.blocked().remove(package_name);
        Ok(info)
    }

    pub fn load_dir(&self, dir_path: &str) -> Result<Vec<ExtensionInfo>> {
        self.call("ext.load_dir", json!({ "dirPath": dir_path }))
    }

    pub fn local_dir(&self) -> Result<LocalDir> {
        self.call("local.get_dir", json!({}))
    }

    /// `None` goes back to the default folder.
    pub fn set_local_dir(&self, path: Option<&str>) -> Result<LocalDir> {
        self.call("local.set_dir", json!({ "path": path }))
    }

    /// Returns detected browser info and the current browser session, if any.
    pub fn browser_status(&self) -> Result<BrowserStatus> {
        self.call("browser.status", json!({}))
    }

    /// Sets or clears (`None`) the configured browser executable path.
    pub fn set_browser_path(&self, path: Option<&str>) -> Result<BrowserStatus> {
        self.call("browser.set_path", json!({ "path": path }))
    }

    /// Opens a browser window for a challenge or site visit.
    pub fn browser_open(
        &self,
        url: &str,
        purpose: BrowserPurpose,
        kind: Option<ChallengeKind>,
    ) -> Result<BrowserSession> {
        self.call(
            "browser.open",
            json!({ "url": url, "purpose": purpose, "kind": kind }),
        )
    }

    /// Marks an open browser session as finished by the user.
    pub fn browser_finish(&self, id: u64) -> Result<BrowserSession> {
        self.call("browser.finish", json!({ "id": id }))
    }

    /// Cancels an open browser session.
    pub fn browser_cancel(&self, id: u64) -> Result<BrowserSession> {
        self.call("browser.cancel", json!({ "id": id }))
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
        manga: MangaRef<'_>,
    ) -> Result<MangaItem> {
        self.call("ext.details", manga.params(package_name, source_id))
    }

    pub fn chapters(
        &self,
        package_name: &str,
        source_id: &str,
        manga: MangaRef<'_>,
    ) -> Result<Vec<ChapterItem>> {
        self.call("ext.chapters", manga.params(package_name, source_id))
    }

    pub fn pages(
        &self,
        package_name: &str,
        source_id: &str,
        chapter: ChapterRef<'_>,
    ) -> Result<Vec<PageItem>> {
        let mut params = json!({
            "packageName": package_name,
            "sourceId": source_id,
            "chapterUrl": chapter.url,
            "name": chapter.name,
        });
        if let Some(m) = chapter.memo {
            params["memo"] = m.clone();
        }
        self.call("ext.pages", params)
    }

    /// [`Self::pages`], retried once with a memo from a refetched chapter list when the stored
    /// one is missing or stale.
    ///
    /// # Errors
    /// Returns the first `pages` error if there is no retry or the retry fails, or an error if
    /// the package is blocked.
    pub fn pages_with_memo_refresh(
        &self,
        package_name: &str,
        source_id: &str,
        chapter: ChapterRef<'_>,
        manga: MangaRef<'_>,
    ) -> Result<Vec<PageItem>> {
        // Queued downloads would otherwise crash the sidecar once per chapter.
        self.refuse_blocked(package_name)?;
        retry_with_fresh_memo(
            chapter.memo,
            |memo| self.pages(package_name, source_id, ChapterRef { memo, ..chapter }),
            || {
                if manga.url.is_empty() {
                    return None;
                }
                let chapters = self.chapters(package_name, source_id, manga).ok()?;
                chapters.into_iter().find(|c| c.url == chapter.url)?.memo
            },
        )
    }

    /// Fetches an image, sending nothing if `token` is cancelled before its turn. Image requests
    /// always yield to other requests.
    ///
    /// # Errors
    /// Returns an error if cancelled, if the package is blocked, or if the sidecar request fails.
    pub fn fetch_image_cancellable(
        &self,
        package_name: &str,
        source_id: &str,
        url: &str,
        cache_key: &str,
        token: &CancelToken,
    ) -> Result<FetchImageReply> {
        self.fetch(
            package_name,
            json!({ "packageName": package_name, "sourceId": source_id, "url": url, "cacheKey": cache_key }),
            token,
        )
    }

    /// Like [`Self::fetch_image_cancellable`], for a page of a chapter: its source makes the request, and first looks
    /// up the image's address if the page came without one.
    ///
    /// # Errors
    /// The same as for other images.
    pub fn fetch_page_cancellable(
        &self,
        package_name: &str,
        source_id: &str,
        page: &PageItem,
        cache_key: &str,
        token: &CancelToken,
    ) -> Result<FetchImageReply> {
        self.fetch(
            package_name,
            json!({
                "packageName": package_name,
                "sourceId": source_id,
                "url": page.image_url,
                "cacheKey": cache_key,
                "page": { "index": page.index, "url": page.url },
            }),
            token,
        )
    }

    fn fetch(
        &self,
        package_name: &str,
        params: Value,
        token: &CancelToken,
    ) -> Result<FetchImageReply> {
        let cancelled = || anyhow!("image request cancelled");
        if token.is_cancelled() {
            return Err(cancelled());
        }
        let _turn = self.gate.acquire(Priority::Image);
        if token.is_cancelled() {
            return Err(cancelled());
        }
        // Checked with the gate held: the request ahead of this one may have been the crash.
        self.refuse_blocked(package_name)?;
        self.call_admitted("ext.fetch_image", params)
    }

    #[allow(dead_code)]
    pub fn plugin_describe(&self, apk_path: &str) -> Result<PluginDescribeReply> {
        self.call_plugin("plugin.describe", json!({ "apkPath": apk_path }))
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
        self.call_plugin("plugin.call", params)
    }

    pub fn plugin_list(&self) -> Result<Vec<PluginInfo>> {
        self.call_plugin("plugin.list", json!({}))
    }

    pub fn plugin_install(&self, apk_path: &Path) -> Result<PluginInfo> {
        self.call_plugin(
            "plugin.install",
            json!({ "apkPath": apk_path.display().to_string() }),
        )
    }

    pub fn plugin_install_url(&self, package_name: &str, url: &str) -> Result<PluginInfo> {
        self.call_plugin(
            "plugin.install_url",
            json!({ "packageName": package_name, "url": url }),
        )
    }

    pub fn plugin_uninstall(&self, package_name: &str) -> Result<bool> {
        let reply: PluginUninstallReply =
            self.call_plugin("plugin.uninstall", json!({ "packageName": package_name }))?;
        Ok(reply.removed)
    }

    pub fn plugin_set_trust(&self, package_name: &str, trusted: bool) -> Result<PluginInfo> {
        self.call_plugin(
            "plugin.set_trust",
            json!({ "packageName": package_name, "trusted": trusted }),
        )
    }

    pub fn plugin_set_enabled(&self, package_name: &str, enabled: bool) -> Result<PluginInfo> {
        self.call_plugin(
            "plugin.set_enabled",
            json!({ "packageName": package_name, "enabled": enabled }),
        )
    }

    pub fn plugin_settings_schema(&self, package_name: &str) -> Result<PluginSettingsPayload> {
        self.call_plugin(
            "plugin.settings_schema",
            json!({ "packageName": package_name }),
        )
    }

    pub fn plugin_set_setting(
        &self,
        package_name: &str,
        key: &str,
        value: &SettingValue,
    ) -> Result<BTreeMap<String, SettingValue>> {
        let reply: PluginSetSettingReply = self.call_plugin(
            "plugin.set_setting",
            json!({ "packageName": package_name, "key": key, "value": value }),
        )?;
        Ok(reply.values)
    }

    pub fn plugin_clear_cache(&self, package_name: Option<&str>) -> Result<PluginClearCacheResult> {
        let params = match package_name {
            Some(pkg) => json!({ "packageName": pkg }),
            None => json!({}),
        };
        self.call_plugin("plugin.clear_cache", params)
    }

    pub fn plugin_check_update(&self, package_name: &str) -> Result<PluginReleaseCheck> {
        self.call_plugin(
            "plugin.check_update",
            json!({ "packageName": package_name }),
        )
    }

    pub fn plugin_call_managed(
        &self,
        package_name: &str,
        method: &str,
        args_json: &str,
        image_path: Option<&Path>,
        call_id: Option<&str>,
    ) -> Result<PluginManagedCallResult> {
        let mut params = json!({
            "packageName": package_name,
            "method": method,
            "argsJson": args_json,
        });
        if let Some(path) = image_path {
            params["imagePath"] = json!(path.display().to_string());
        }
        if let Some(id) = call_id {
            params["callId"] = json!(id);
        }
        self.call_plugin("plugin.call", params)
    }

    pub fn plugin_cancel(&self, package_name: &str, call_id: &str) -> Result<()> {
        let _: Value = self.call_plugin(
            "plugin.cancel",
            json!({ "packageName": package_name, "callId": call_id }),
        )?;
        Ok(())
    }

    pub fn clear_cache(&self) -> Result<Value> {
        self.call("cache.clear", json!({}))
    }
}

#[derive(serde::Deserialize)]
struct PluginUninstallReply {
    #[serde(default)]
    removed: bool,
}

#[derive(serde::Deserialize)]
struct PluginSetSettingReply {
    #[serde(default)]
    values: BTreeMap<String, SettingValue>,
}

fn retry_with_fresh_memo(
    memo: Option<&Value>,
    mut pages: impl FnMut(Option<&Value>) -> Result<Vec<PageItem>>,
    fresh_memo: impl FnOnce() -> Option<Value>,
) -> Result<Vec<PageItem>> {
    let first = pages(memo);
    let worth_retrying = match &first {
        Ok(list) => list.is_empty(),
        Err(err) => {
            challenge_of(err).is_none()
                && (memo.is_none() || err.to_string().contains("Refresh Chapter List"))
        }
    };
    if !worth_retrying {
        return first;
    }
    match fresh_memo() {
        Some(fresh) => pages(Some(&fresh)).or(first),
        None => first,
    }
}

/// What Gradle writes to start the sidecar: a shell script, and java's arguments for Windows.
const SIDECAR_START: &str = if cfg!(windows) {
    "desktop-core.args"
} else {
    "desktop-core"
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn sidecar_command(start_file: &Path) -> Result<Command> {
    use std::os::windows::process::CommandExt;
    if start_file
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("args"))
    {
        return java_command(start_file);
    }
    let mut cmd = Command::new(start_file);
    cmd.creation_flags(CREATE_NO_WINDOW);
    Ok(cmd)
}

/// Starts java itself, in the sidecar's folder. Gradle's batch file passes full paths, which fails in folders with
/// characters outside the system's code page and in very deep ones.
#[cfg(windows)]
fn java_command(start_file: &Path) -> Result<Command> {
    use std::os::windows::process::CommandExt;
    let start_file = std::path::absolute(start_file)?;
    let home = start_file
        .ancestors()
        .nth(2)
        .context("sidecar folder not found")?;
    let rel = start_file
        .strip_prefix(home)
        .context("sidecar args file outside home")?;
    let bundled = home.join(r"jre\bin\java.exe");
    let java = if bundled.is_file() {
        bundled
    } else {
        std::env::var_os("JAVA_HOME").map_or_else(
            || PathBuf::from("java.exe"),
            |jdk| PathBuf::from(jdk).join(r"bin\java.exe"),
        )
    };
    let mut cmd = Command::new(java);
    cmd.current_dir(home)
        .arg(format!("@{}", rel.display()))
        .creation_flags(CREATE_NO_WINDOW);
    Ok(cmd)
}

fn discover_sidecar_bin() -> PathBuf {
    let exe = std::env::current_exe().ok();
    discover_sidecar_bin_from(exe.as_deref(), Path::new("."))
}

fn discover_sidecar_bin_from(exe: Option<&Path>, cwd_base: &Path) -> PathBuf {
    let installed = cwd_base
        .join("desktop-core/build/install/desktop-core/bin")
        .join(SIDECAR_START);
    let mut candidates = Vec::new();
    if let Some(dir) = exe.and_then(Path::parent) {
        candidates.push(
            dir.join("desktop-core-sidecar")
                .join("bin")
                .join(SIDECAR_START),
        );
        if let Some(contents) = dir.parent() {
            candidates.push(
                contents
                    .join("Resources")
                    .join("desktop-core-sidecar")
                    .join("bin")
                    .join(SIDECAR_START),
            );
        }
    }
    candidates.push(installed.clone());
    candidates.push(
        cwd_base
            .join("../desktop-core/build/install/desktop-core/bin")
            .join(SIDECAR_START),
    );
    candidates
        .into_iter()
        .find(|c| c.is_file())
        .unwrap_or(installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_depends_on_method() {
        assert_eq!(timeout_for("ping"), DEFAULT_CALL_TIMEOUT);
        assert_eq!(timeout_for("ext.popular"), DEFAULT_CALL_TIMEOUT);
        for m in ["ext.install_url", "ext.install", "ext.load_dir", "ext.load"] {
            assert_eq!(timeout_for(m), LONG_CALL_TIMEOUT, "{m}");
        }
    }

    fn fake_sidecar(script: &str) -> SidecarProcess {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(script);
        SidecarProcess::spawn_command(cmd).expect("spawn fake sidecar")
    }

    fn dead_sidecar_bin() -> String {
        static BIN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        BIN.get_or_init(|| {
            let dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .unwrap_or_else(std::env::temp_dir);
            let out = dir.join(format!(
                "komakit_test_dead_sidecar_{}{}",
                std::process::id(),
                std::env::consts::EXE_SUFFIX,
            ));
            let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
            let mut child = Command::new(rustc)
                .args([
                    "--crate-name",
                    "dead_sidecar",
                    "-C",
                    "debuginfo=0",
                    "-",
                    "-o",
                ])
                .arg(&out)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn rustc for dead sidecar fixture");
            child
                .stdin
                .take()
                .expect("rustc stdin")
                .write_all(b"fn main() { std::process::exit(1); }\n")
                .expect("write rustc source");
            let output = child.wait_with_output().expect("wait for rustc");
            assert!(
                output.status.success(),
                "rustc failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            out.into_os_string()
                .into_string()
                .expect("dead sidecar path is valid UTF-8")
        })
        .clone()
    }

    #[test]
    fn silent_sidecar_times_out_and_is_killed() {
        let proc = fake_sidecar("cat >/dev/null");
        let err = proc
            .call_raw_with_timeout("ping", json!({}), Duration::from_millis(200))
            .expect_err("must time out");
        let msg = err.to_string();
        assert!(msg.contains("timed out") && msg.contains("ping"), "{msg}");
        assert!(
            proc.child
                .lock()
                .expect("child lock")
                .try_wait()
                .expect("try_wait")
                .is_some()
        );
    }

    #[test]
    fn stderr_is_read_past_a_line_that_is_not_utf8() {
        let proc = fake_sidecar(r"printf 'caf\351\nlater\n' >&2; cat >/dev/null");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !proc.stderr_summary().contains("later") {
            assert!(std::time::Instant::now() < deadline, "second line missing");
            thread::sleep(Duration::from_millis(5));
        }
        assert!(proc.stderr_summary().contains("caf\u{fffd}"));
    }

    #[test]
    fn unknown_reply_id_is_ignored_while_matching_id_succeeds() {
        let proc = fake_sidecar(
            r#"read l; echo '{"id":99,"ok":true,"result":1}'; echo '{"id":1,"ok":true,"result":7}'; cat >/dev/null"#,
        );
        let v = proc
            .call_raw_with_timeout("ping", json!({}), Duration::from_secs(5))
            .expect("matching reply");
        assert_eq!(v, json!(7));
    }

    #[test]
    fn matching_reply_id_returns_result() {
        let proc = fake_sidecar(r#"read l; echo '{"id":1,"ok":true,"result":7}'; cat >/dev/null"#);
        let v = proc
            .call_raw_with_timeout("ping", json!({}), Duration::from_secs(5))
            .expect("reply");
        assert_eq!(v, json!(7));
    }

    #[test]
    fn concurrent_plugin_calls_demux_out_of_order() {
        let proc = Arc::new(fake_sidecar(
            r#"
read l1
(sleep 0.15; echo '{"id":1,"ok":true,"result":"slow"}') &
read l2
echo '{"id":2,"ok":true,"result":"fast"}'
wait
cat >/dev/null
"#,
        ));
        let finished = Arc::new(Mutex::new(Vec::new()));
        let t1 = {
            let proc = Arc::clone(&proc);
            let finished = Arc::clone(&finished);
            thread::spawn(move || {
                let v = proc
                    .call_raw_with_timeout("plugin.call", json!({}), Duration::from_secs(5))
                    .expect("slow call");
                finished.lock().expect("finished").push(v);
            })
        };
        // Give thread 1 a moment to send id 1 first.
        thread::sleep(Duration::from_millis(25));
        let t2 = {
            let proc = Arc::clone(&proc);
            let finished = Arc::clone(&finished);
            thread::spawn(move || {
                let v = proc
                    .call_raw_with_timeout("plugin.list", json!({}), Duration::from_secs(5))
                    .expect("fast call");
                finished.lock().expect("finished").push(v);
            })
        };
        t1.join().expect("join t1");
        t2.join().expect("join t2");
        assert_eq!(
            *finished.lock().expect("finished"),
            vec![json!("fast"), json!("slow")]
        );
        assert!(!proc.is_dead());
    }

    #[test]
    fn plugin_error_code_deserializes_to_plugin_rpc_error() {
        let proc = fake_sidecar(
            r#"read l; echo '{"id":1,"ok":false,"error":"cancelled by user","pluginErrorCode":4}'; cat >/dev/null"#,
        );
        let err = proc
            .call_raw_with_timeout("plugin.call", json!({}), Duration::from_secs(5))
            .expect_err("plugin rpc error");
        let rpc = err
            .downcast_ref::<PluginRpcError>()
            .expect("downcast PluginRpcError");
        assert_eq!(rpc.code, PLUGIN_ERR_CANCELLED);
        assert_eq!(rpc.message, "cancelled by user");
    }

    #[test]
    fn plugin_timeout_does_not_kill_sidecar() {
        let proc = fake_sidecar("cat >/dev/null");
        let err = proc
            .call_raw_with_timeout("plugin.call", json!({}), Duration::from_millis(120))
            .expect_err("plugin call must time out");
        assert!(err.to_string().contains("plugin call timed out"), "{err}");
        assert!(!proc.is_dead());
    }

    fn wait_for_user_waiter(gate: &Gate) {
        while gate.state.lock().expect("gate").user_waiting == 0 {
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn user_request_overtakes_queued_images() {
        let gate = Arc::new(Gate::default());
        let order = Arc::new(Mutex::new(Vec::new()));
        let busy = gate.acquire(Priority::User);
        let queue = |priority: Priority, name: &'static str| {
            let (gate, order) = (Arc::clone(&gate), Arc::clone(&order));
            thread::spawn(move || {
                let _turn = gate.acquire(priority);
                order.lock().expect("order").push(name);
            })
        };
        let mut threads: Vec<_> = (0..5).map(|_| queue(Priority::Image, "image")).collect();
        thread::sleep(Duration::from_millis(100));
        threads.push(queue(Priority::User, "user"));
        wait_for_user_waiter(&gate);
        drop(busy);
        for t in threads {
            t.join().expect("join");
        }
        let order = order.lock().expect("order");
        assert_eq!(order.len(), 6);
        assert_eq!(order[0], "user", "{order:?}");
    }

    #[test]
    fn gate_is_released_when_the_holder_panics() {
        let gate = Gate::default();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _turn = gate.acquire(Priority::User);
            panic!("boom");
        }));
        assert!(result.is_err());
        let _turn = gate.acquire(Priority::Image);
    }

    #[test]
    fn image_cancelled_while_waiting_sends_nothing() {
        let client = SidecarClient::new(Some(dead_sidecar_bin()));
        let token = CancelToken::new();
        let busy = client.gate.acquire(Priority::User);
        let waiter = {
            let (client, token) = (client.clone(), token.clone());
            thread::spawn(move || {
                client.fetch_image_cancellable("pkg", "1", "http://x/a.png", "a", &token)
            })
        };
        thread::sleep(Duration::from_millis(100));
        token.cancel();
        drop(busy);
        let err = waiter.join().expect("join").expect_err("cancelled");
        assert!(err.to_string().contains("cancelled"), "{err}");
        // Sending would have had to spawn the process first.
        assert_eq!(client.spawn_generation(), 0);
    }

    #[test]
    fn blocked_package_is_refused_without_a_sidecar() {
        let client = SidecarClient::new(Some(dead_sidecar_bin()));
        client
            .clone()
            .set_blocked(BTreeSet::from(["pkg".to_owned()]));
        let err = client
            .fetch_image_cancellable("pkg", "1", "http://x/a.png", "a", &CancelToken::new())
            .expect_err("blocked");
        assert!(err.to_string().contains("crashed the sidecar"), "{err}");
        client
            .pages_with_memo_refresh(
                "pkg",
                "1",
                ChapterRef {
                    url: "/ch/1",
                    name: "Chapter 1",
                    memo: None,
                },
                MangaRef {
                    url: "/m/1",
                    title: "Title",
                    memo: None,
                },
            )
            .expect_err("blocked");
        assert_eq!(client.spawn_generation(), 0);
    }

    #[test]
    fn a_failed_memo_retry_reports_the_first_error() {
        let mut calls = 0;
        let err = retry_with_fresh_memo(
            None,
            |_| {
                calls += 1;
                Err(anyhow!("error {calls}"))
            },
            || Some(json!({})),
        )
        .expect_err("both calls fail");
        assert_eq!(err.to_string(), "error 1");
        assert_eq!(calls, 2);
    }

    #[test]
    fn an_unrelated_error_with_a_memo_is_not_retried() {
        let err = retry_with_fresh_memo(
            Some(&json!({})),
            |_| Err(anyhow!("HTTP 500")),
            || panic!("must not refetch"),
        )
        .expect_err("fails");
        assert_eq!(err.to_string(), "HTTP 500");
    }

    #[test]
    fn generation_increments_on_every_respawn() {
        // Exits at once, so each call finds a dead process and the next one spawns again.
        let client = SidecarClient::new(Some(dead_sidecar_bin()));
        assert_eq!(client.spawn_generation(), 0);
        let err = client.ping().expect_err("dead sidecar");
        assert!(!err.to_string().contains("not found"), "{err}");
        assert_eq!(client.spawn_generation(), 1);
        let err = client.ping().expect_err("dead sidecar");
        assert!(!err.to_string().contains("not found"), "{err}");
        assert_eq!(client.spawn_generation(), 2);
    }

    #[test]
    fn a_lost_sidecar_is_reported_once() {
        let client = SidecarClient::new(Some(dead_sidecar_bin()));
        assert!(!client.take_lost(), "never started is not lost");
        let err = client.ping().expect_err("dead sidecar");
        assert!(!err.to_string().contains("not found"), "{err}");
        assert!(client.take_lost());
        assert!(!client.take_lost());
    }

    #[cfg(windows)]
    #[test]
    fn sidecar_command_dispatches_args_file_and_executable() {
        let args_cmd = sidecar_command(Path::new(r"C:\app\desktop-core\bin\desktop-core.args"))
            .expect("args command");
        assert_eq!(
            args_cmd.get_current_dir(),
            Some(Path::new(r"C:\app\desktop-core"))
        );
        let args: Vec<_> = args_cmd.get_args().collect();
        assert_eq!(args, [std::ffi::OsStr::new(r"@bin\desktop-core.args")]);

        let exe_cmd =
            sidecar_command(Path::new(r"C:\app\custom-sidecar.exe")).expect("exe command");
        assert_eq!(
            exe_cmd.get_program(),
            std::ffi::OsStr::new(r"C:\app\custom-sidecar.exe")
        );
        assert_eq!(exe_cmd.get_args().count(), 0);
    }

    #[test]
    fn challenge_reply_is_downcastable_also_through_context() {
        let proc = fake_sidecar(
            r#"read l; echo '{"id":1,"ok":false,"error":"Challenge required","challenge":{"url":"https://example.com/a","host":"example.com","kind":"cloudflare"}}'; cat >/dev/null"#,
        );
        let err = proc
            .call_raw_with_timeout("ext.popular", json!({}), Duration::from_secs(5))
            .expect_err("challenge error");
        let ch = challenge_of(&err).expect("challenge_of finds challenge");
        assert_eq!(ch.url, "https://example.com/a");
        assert_eq!(ch.host, "example.com");
        assert_eq!(ch.kind, ChallengeKind::Cloudflare);

        let wrapped = err.context("loading popular list");
        let ch_wrapped = challenge_of(&wrapped).expect("challenge_of finds through context");
        assert_eq!(ch_wrapped.host, "example.com");
    }

    #[test]
    fn plain_error_reply_has_no_challenge() {
        let proc =
            fake_sidecar(r#"read l; echo '{"id":1,"ok":false,"error":"boom"}'; cat >/dev/null"#);
        let err = proc
            .call_raw_with_timeout("ext.popular", json!({}), Duration::from_secs(5))
            .expect_err("plain error");
        assert!(challenge_of(&err).is_none());
        assert_eq!(err.to_string(), "boom");
    }

    #[test]
    fn retry_with_fresh_memo_does_not_retry_on_challenge() {
        let err = retry_with_fresh_memo(
            None,
            |_| {
                Err(ChallengeRequired {
                    challenge: Challenge {
                        url: "https://example.com".to_owned(),
                        host: "example.com".to_owned(),
                        kind: ChallengeKind::AwsWaf,
                    },
                    message: "Challenge required".to_owned(),
                }
                .into())
            },
            || panic!("must not refetch on challenge"),
        )
        .expect_err("fails with challenge");
        assert!(challenge_of(&err).is_some());
    }

    #[test]
    fn bundled_jre_home_detects_adjacent_jre() {
        let root = std::env::temp_dir().join(format!("komakit_jre_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin_dir = root.join("sidecar").join("bin");
        let start_file = bin_dir.join(SIDECAR_START);
        std::fs::create_dir_all(&bin_dir).expect("create bin dir");
        std::fs::write(&start_file, b"").expect("create start file");

        assert_eq!(bundled_jre_home(&start_file), None);

        let jre_bin = root.join("sidecar").join("jre").join("bin");
        std::fs::create_dir_all(&jre_bin).expect("create jre bin dir");
        let java_bin = jre_bin.join(if cfg!(windows) { "java.exe" } else { "java" });
        std::fs::write(&java_bin, b"").expect("create java binary");

        let expected = std::path::absolute(root.join("sidecar").join("jre")).expect("abs jre");
        assert_eq!(bundled_jre_home(&start_file), Some(expected));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn plugin_set_setting_reply_decodes_values_wrapper() {
        let raw = r#"{"values":{"server_url":{"type":"str","value":"http://localhost:8080"},"enabled":{"type":"bool","value":true}}}"#;
        let reply: PluginSetSettingReply =
            serde_json::from_str(raw).expect("decode plugin.set_setting reply");
        assert_eq!(
            reply.values.get("server_url"),
            Some(&SettingValue::Str {
                value: "http://localhost:8080".to_owned(),
            })
        );
        assert_eq!(
            reply.values.get("enabled"),
            Some(&SettingValue::Bool { value: true })
        );
    }

    #[test]
    fn plugin_uninstall_reply_decodes_removed_wrapper() {
        let reply: PluginUninstallReply =
            serde_json::from_str(r#"{"removed":true}"#).expect("decode plugin.uninstall reply");
        assert!(reply.removed);
    }

    #[test]
    fn discover_sidecar_bin_prefers_bundle_and_macos_resources() {
        let root =
            std::env::temp_dir().join(format!("komakit_discover_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        // CWD dev build also exists, to verify bundle locations win even when CWD has one.
        let cwd = root.join("repo");
        let cwd_sidecar = cwd
            .join("desktop-core/build/install/desktop-core/bin")
            .join(SIDECAR_START);
        std::fs::create_dir_all(cwd_sidecar.parent().expect("parent")).expect("create cwd sidecar");
        std::fs::write(&cwd_sidecar, b"").expect("write cwd sidecar");

        // 1. Linux/Windows sibling bundle layout: <exe_dir>/desktop-core-sidecar/bin/...
        let flat_exe = root.join("flat/komakit-gtk");
        let flat_sidecar = root
            .join("flat/desktop-core-sidecar/bin")
            .join(SIDECAR_START);
        std::fs::create_dir_all(flat_sidecar.parent().expect("parent"))
            .expect("create flat sidecar");
        std::fs::write(&flat_sidecar, b"").expect("write flat sidecar");
        assert_eq!(
            discover_sidecar_bin_from(Some(&flat_exe), &cwd),
            flat_sidecar
        );

        // 2. macOS app bundle layout: <Contents>/Resources/desktop-core-sidecar/bin/...
        let mac_exe = root.join("KomaKit.app/Contents/MacOS/komakit-gtk");
        let mac_sidecar = root
            .join("KomaKit.app/Contents/Resources/desktop-core-sidecar/bin")
            .join(SIDECAR_START);
        std::fs::create_dir_all(mac_sidecar.parent().expect("parent")).expect("create mac sidecar");
        std::fs::write(&mac_sidecar, b"").expect("write mac sidecar");
        let found_mac = discover_sidecar_bin_from(Some(&mac_exe), &cwd);
        assert_eq!(found_mac, mac_sidecar);
        assert!(
            !found_mac
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir)),
            "expected clean path without '..': {found_mac:?}"
        );

        // 3. No bundle sidecar falls back to CWD dev build.
        let bare_exe = root.join("bare/komakit-gtk");
        assert_eq!(
            discover_sidecar_bin_from(Some(&bare_exe), &cwd),
            cwd_sidecar
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn with_stopped_terminates_running_process() {
        let client = SidecarClient::new(None);
        let proc = Arc::new(fake_sidecar("cat >/dev/null"));
        *client.inner.lock().expect("sidecar lock poisoned") = Some(Arc::clone(&proc));

        let ran = client.with_stopped(|| {
            assert!(proc.is_dead(), "process should be stopped inside closure");
            42
        });
        assert_eq!(ran, 42);
        assert!(
            client
                .inner
                .lock()
                .expect("sidecar lock poisoned")
                .is_none(),
            "client.inner should be cleared"
        );
    }
}
