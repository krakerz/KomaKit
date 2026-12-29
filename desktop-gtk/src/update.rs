//! In-app self-updater for installed KomaKit Desktop bundles.
//!
//! Checks published `desktop-v*` GitHub releases, downloads the platform archive
//! with streaming progress and optional SHA-256 verification, extracts it into
//! a staging directory, and swaps files in place with full rollback on error.

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Default GitHub releases endpoint for KomaKit Desktop.
pub const RELEASES_API: &str = "https://api.github.com/repos/krakerz/KomaKit/releases?per_page=30";

/// Tag prefix identifying desktop releases (distinguishes from Android `v*` and `plugin-*`).
pub const TAG_PREFIX: &str = "desktop-v";

/// Current crate version baked in at compile time.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// Hard upper bound on downloaded archive size (512 MiB).
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// Required HTTPS prefix for production release asset downloads.
const DOWNLOAD_URL_PREFIX: &str = "https://github.com/krakerz/KomaKit/releases/download/";

/// Staging subdirectory created under the bundle root during an update.
const STAGING_DIR_NAME: &str = ".update-staging";

/// Backup subdirectory created under the bundle root to hold replaced files.
const BACKUP_DIR_NAME: &str = ".update-old";

/// Staging directory created beside a macOS `.app` bundle during an update.
const MAC_STAGING_DIR_NAME: &str = ".komakit-update-staging";

/// Marker file placed inside `KomaKit.app/Contents/Resources/` by `package-macos.sh`.
const MAC_INSTALL_MARKER: &str = ".komakit-install";

/// Windows process flag that suppresses spawning a console window for `tar`.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Pending install target scheduled to be launched after `app.run()` returns.
static PENDING_RELAUNCH: OnceLock<Mutex<Option<InstallKind>>> = OnceLock::new();

/// Whether this process is running from an updatable bundle or a source build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    Bundle(PathBuf),
    MacApp(PathBuf),
    Source,
}

impl InstallKind {
    /// Returns true for updatable installed builds (directory bundle or macOS `.app`).
    #[must_use]
    pub fn is_installed(&self) -> bool {
        !matches!(self, Self::Source)
    }

    /// Human-readable label for the settings screen.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Bundle(_) => "Installed bundle",
            Self::MacApp(_) => "Installed app bundle",
            Self::Source => "Source build",
        }
    }
}

/// Metadata describing an available desktop release update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub asset_name: String,
    pub asset_url: String,
    pub digest: Option<String>,
    pub release_notes: String,
    pub html_url: String,
}

/// Thread-safe download progress counters shared between worker and UI timer.
#[derive(Debug, Default)]
pub struct Progress {
    pub received: AtomicU64,
    pub total: AtomicU64,
}

impl Progress {
    /// Creates a zeroed progress tracker.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a human-readable progress string (e.g. `"34% · 3.5 / 10.1 MB"`).
    #[must_use]
    pub fn describe(&self) -> String {
        let received = self.received.load(Ordering::Relaxed);
        let total = self.total.load(Ordering::Relaxed);
        let recv_mb = received as f64 / (1024.0 * 1024.0);
        if total > 0 {
            let pct = ((received as f64 / total as f64) * 100.0).clamp(0.0, 100.0);
            let total_mb = total as f64 / (1024.0 * 1024.0);
            format!("{pct:.0}% · {recv_mb:.1} / {total_mb:.1} MB")
        } else {
            format!("{recv_mb:.1} MB")
        }
    }

    /// Returns download completion fraction in `0.0..=1.0`, or `None` if total is unknown.
    #[must_use]
    pub fn fraction(&self) -> Option<f64> {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return None;
        }
        let received = self.received.load(Ordering::Relaxed);
        Some((received as f64 / total as f64).clamp(0.0, 1.0))
    }
}

/// Minimal GitHub release API payload needed for update selection.
#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseJson {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<AssetJson>,
}

/// Minimal GitHub release asset payload.
#[derive(Debug, Clone, Deserialize)]
pub struct AssetJson {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub digest: Option<String>,
}

/// Returns the expected release archive filename for the given OS.
#[must_use]
pub const fn expected_asset_name(is_windows: bool) -> &'static str {
    if is_windows {
        "komakit-desktop-windows-x86_64.zip"
    } else {
        "komakit-desktop-linux-x86_64.tar.gz"
    }
}

/// Returns the expected release archive filename for Windows, macOS, or Linux.
#[must_use]
pub const fn expected_asset_name_for(is_windows: bool, is_macos: bool) -> &'static str {
    if is_macos {
        "komakit-desktop-macos-arm64.zip"
    } else {
        expected_asset_name(is_windows)
    }
}

/// Matches either the legacy unversioned asset name (`komakit-desktop-linux-x86_64.tar.gz`)
/// or the versioned form (`komakit-desktop-v<version>-linux-x86_64.tar.gz`).
#[must_use]
pub fn asset_matches(actual: &str, expected: &str) -> bool {
    if actual == expected {
        return true;
    }
    let Some(suffix) = expected.strip_prefix("komakit-desktop-") else {
        return false;
    };
    let Some(rest) = actual.strip_prefix("komakit-desktop-v") else {
        return false;
    };
    let Some(ver) = rest.strip_suffix(suffix).and_then(|s| s.strip_suffix('-')) else {
        return false;
    };
    !ver.is_empty() && !ver.contains('/')
}

/// Returns the expected release archive filename for the current target OS.
#[must_use]
pub const fn asset_name() -> &'static str {
    expected_asset_name_for(cfg!(windows), cfg!(target_os = "macos"))
}

/// Returns the expected main executable filename for the given OS.
#[must_use]
pub const fn expected_exe_name(is_windows: bool) -> &'static str {
    if is_windows {
        "komakit-gtk.exe"
    } else {
        "komakit-gtk"
    }
}

/// Returns true when the test/QA override URL environment variable is set.
#[must_use]
pub fn has_url_override() -> bool {
    std::env::var_os("KOMAKIT_UPDATE_URL").is_some_and(|v| !v.is_empty())
}

fn is_macos_app_bundle(app: &Path) -> bool {
    app.extension().is_some_and(|ext| ext == "app")
        && (app
            .join("Contents/Resources")
            .join(MAC_INSTALL_MARKER)
            .is_file()
            || app.join("Contents").join(MAC_INSTALL_MARKER).is_file()
            || app.join("Contents/Resources/desktop-core-sidecar").is_dir()
            || app.join("Contents/MacOS/desktop-core-sidecar").is_dir())
}

/// Detects whether KomaKit Desktop is running from an installed bundle or source build.
#[must_use]
pub fn install_kind() -> InstallKind {
    if let Some(root) = std::env::var_os("KOMAKIT_UPDATE_ROOT") {
        let path = PathBuf::from(root);
        if path.is_dir() {
            return InstallKind::Bundle(path);
        }
    }
    let exe = std::env::current_exe().ok();
    if cfg!(target_os = "macos")
        && let Some(app) = exe.as_deref().and_then(|path| {
            path.ancestors()
                .find(|dir| dir.extension().is_some_and(|ext| ext == "app"))
        })
        && is_macos_app_bundle(app)
    {
        return InstallKind::MacApp(app.to_path_buf());
    }
    if let Some(dir) = exe
        .as_deref()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        && dir.join("desktop-core-sidecar").is_dir()
    {
        return InstallKind::Bundle(dir);
    }
    InstallKind::Source
}

/// Parses a semver-like version string (`major.minor.patch`) after stripping optional
/// `desktop-v` / `v` prefixes and `-prerelease` / `+build` suffixes.
#[must_use]
pub fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let stripped = raw
        .trim()
        .strip_prefix(TAG_PREFIX)
        .or_else(|| raw.trim().strip_prefix('v'))
        .unwrap_or_else(|| raw.trim());
    let core = stripped.split(['-', '+']).next().unwrap_or(stripped);
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Selects the highest published `desktop-v*` release newer than `current` that has
/// `expected_asset`, combining release notes across all newer published desktop releases.
#[must_use]
pub fn select_update(
    releases: &[ReleaseJson],
    current: &str,
    expected_asset: &str,
) -> Option<UpdateInfo> {
    let current_ver = parse_version(current)?;

    let mut newer: Vec<((u64, u64, u64), &ReleaseJson)> = releases
        .iter()
        .filter(|r| !r.draft && r.tag_name.starts_with(TAG_PREFIX))
        .filter_map(|r| {
            let ver = parse_version(&r.tag_name)?;
            (ver > current_ver).then_some((ver, r))
        })
        .collect();

    newer.sort_by_key(|a| std::cmp::Reverse(a.0));

    let (target_ver, target_release, asset) = newer.iter().find_map(|(ver, rel)| {
        let asset = rel
            .assets
            .iter()
            .find(|a| asset_matches(&a.name, expected_asset))?;
        Some((*ver, *rel, asset))
    })?;

    let release_notes = combine_release_notes(&newer);
    let version = format!("{}.{}.{}", target_ver.0, target_ver.1, target_ver.2);

    Some(UpdateInfo {
        version,
        tag_name: target_release.tag_name.clone(),
        asset_name: asset.name.clone(),
        asset_url: asset.browser_download_url.clone(),
        digest: asset.digest.clone(),
        release_notes,
        html_url: target_release.html_url.clone(),
    })
}

fn combine_release_notes(newer_desc: &[((u64, u64, u64), &ReleaseJson)]) -> String {
    if newer_desc.len() == 1 {
        return newer_desc[0]
            .1
            .body
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_owned();
    }
    let mut sections = Vec::with_capacity(newer_desc.len());
    for (_, rel) in newer_desc {
        let body = rel.body.as_deref().unwrap_or("").trim();
        if body.is_empty() {
            sections.push(format!("## {}", rel.tag_name));
        } else {
            sections.push(format!("## {}\n\n{body}", rel.tag_name));
        }
    }
    sections.join("\n\n")
}

/// Validates that a URL is safe to fetch from.
///
/// Permits loopback HTTP only when `allow_loopback` is true (i.e. `KOMAKIT_UPDATE_URL` override).
/// Otherwise requires HTTPS targeting GitHub hosts.
///
/// # Errors
/// Returns an error if the scheme or host is not allowed.
pub fn source_of(url: &str, allow_loopback: bool) -> Result<()> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| anyhow!("invalid update URL: missing scheme"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = strip_port(authority).to_ascii_lowercase();

    if host.is_empty() {
        bail!("invalid update URL: missing host");
    }

    if allow_loopback && is_loopback_host(&host) && (scheme == "http" || scheme == "https") {
        return Ok(());
    }

    if scheme != "https" {
        bail!("update URL must use HTTPS: {url}");
    }

    let allowed = host == "api.github.com"
        || host == "github.com"
        || host.ends_with(".githubusercontent.com");
    if !allowed {
        bail!("update URL host is not allowed: {host}");
    }
    Ok(())
}

fn validate_asset_url(url: &str, allow_loopback: bool) -> Result<()> {
    source_of(url, allow_loopback)?;
    if !allow_loopback && !url.starts_with(DOWNLOAD_URL_PREFIX) {
        bail!("update asset URL must start with {DOWNLOAD_URL_PREFIX}");
    }
    if allow_loopback {
        let (scheme, rest) = url
            .split_once("://")
            .ok_or_else(|| anyhow!("invalid asset URL"))?;
        let host =
            strip_port(rest.split(['/', '?', '#']).next().unwrap_or("")).to_ascii_lowercase();
        if !is_loopback_host(&host) && (scheme != "https" || !url.starts_with(DOWNLOAD_URL_PREFIX))
        {
            bail!("update asset URL must be loopback or start with {DOWNLOAD_URL_PREFIX}");
        }
    }
    Ok(())
}

fn strip_port(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        rest.split_once(']').map_or(authority, |(host, _)| host)
    } else {
        authority
            .split_once(':')
            .map_or(authority, |(host, _)| host)
    }
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

fn build_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(30))
        .user_agent(&format!("KomaKit-Desktop/{CURRENT}"))
        .build()
}

/// Checks GitHub Releases (or `KOMAKIT_UPDATE_URL`) synchronously for a newer desktop bundle.
///
/// # Errors
/// Returns an error if the update URL is invalid, the network request fails, or JSON parsing fails.
pub fn check_sync(kind: &InstallKind) -> Result<Option<UpdateInfo>> {
    if !kind.is_installed() {
        return Ok(None);
    }

    let override_url = std::env::var("KOMAKIT_UPDATE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let allow_loopback = override_url.is_some();
    let url = override_url.as_deref().unwrap_or(RELEASES_API);

    source_of(url, allow_loopback)?;

    let response = build_agent()
        .get(url)
        .call()
        .with_context(|| format!("failed to fetch releases from {url}"))?;
    let value: serde_json::Value = response
        .into_json()
        .context("failed to parse releases JSON")?;

    let releases: Vec<ReleaseJson> = if value.is_array() {
        serde_json::from_value(value).context("failed to decode releases array")?
    } else {
        let single: ReleaseJson =
            serde_json::from_value(value).context("failed to decode release object")?;
        vec![single]
    };

    Ok(select_update(&releases, CURRENT, asset_name()))
}

/// Verifies a computed lowercase hex SHA-256 against an optional GitHub `"sha256:<hex>"` digest.
///
/// # Errors
/// Returns an error if a digest is present and does not match (or has an unexpected format).
pub fn verify_sha256(computed_hex: &str, expected_digest: Option<&str>) -> Result<()> {
    let Some(expected) = expected_digest else {
        return Ok(());
    };
    let expected_hex = expected
        .trim()
        .strip_prefix("sha256:")
        .or_else(|| expected.trim().strip_prefix("SHA256:"))
        .ok_or_else(|| anyhow!("unsupported digest format: {expected}"))?;
    if !computed_hex.eq_ignore_ascii_case(expected_hex) {
        bail!("SHA-256 mismatch: expected {expected_hex}, got {computed_hex}");
    }
    Ok(())
}

/// Downloads, verifies, extracts, and atomically swaps an update into the installed bundle root.
///
/// # Errors
/// Returns an error if the installation is not a bundle, the asset URL is invalid, the download
/// exceeds [`MAX_DOWNLOAD_BYTES`], SHA-256 verification fails, extraction fails, or swapping fails
/// (in which case all swapped files are rolled back).
#[expect(
    dead_code,
    reason = "kept as unguarded convenience wrapper alongside apply_sync_with_swap_guard"
)]
pub fn apply_sync(kind: &InstallKind, info: &UpdateInfo, progress: &Progress) -> Result<()> {
    apply_sync_with_swap_guard(kind, info, progress, |swap| swap())
}

/// Downloads, verifies, extracts, and atomically swaps an update, running only the final
/// in-place swap inside `guard` so callers can stop processes that hold bundle files open.
///
/// # Errors
/// Returns an error if the installation is not a bundle, the asset URL is invalid, the download
/// exceeds [`MAX_DOWNLOAD_BYTES`], SHA-256 verification fails, extraction fails, or swapping fails
/// (in which case all swapped files are rolled back).
pub fn apply_sync_with_swap_guard<G>(
    kind: &InstallKind,
    info: &UpdateInfo,
    progress: &Progress,
    guard: G,
) -> Result<()>
where
    G: FnOnce(&mut dyn FnMut() -> Result<()>) -> Result<()>,
{
    let root = match kind {
        InstallKind::Bundle(root) => root,
        InstallKind::MacApp(app) => return apply_mac_app(app, info, progress, guard),
        InstallKind::Source => bail!("updates can only be applied to an installed bundle"),
    };

    let allow_loopback = has_url_override();
    validate_asset_url(&info.asset_url, allow_loopback)?;

    let staging = root.join(STAGING_DIR_NAME);
    let backup = root.join(BACKUP_DIR_NAME);
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_dir_all(&backup);
    fs::create_dir_all(&staging).context("failed to create update staging directory")?;

    let archive_path = staging.join(&info.asset_name);
    let part_path = staging.join(format!("{}.part", info.asset_name));

    let download_result = download_and_verify(
        &info.asset_url,
        &part_path,
        info.digest.as_deref(),
        progress,
    );
    if let Err(err) = download_result {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    fs::rename(&part_path, &archive_path).context("failed to finalize downloaded archive")?;

    let extracted = staging.join("extracted");
    fs::create_dir_all(&extracted).context("failed to create extraction directory")?;
    extract_archive(&archive_path, &extracted)?;

    let exe_name = expected_exe_name(cfg!(windows));
    let bundle_src = find_bundle_root(&extracted, exe_name)?;
    guard(&mut || replace_tree(&bundle_src, root, &backup))?;

    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

/// Downloads, verifies, extracts, and swaps a macOS `.app` bundle in place.
fn apply_mac_app<G>(app: &Path, info: &UpdateInfo, progress: &Progress, guard: G) -> Result<()>
where
    G: FnOnce(&mut dyn FnMut() -> Result<()>) -> Result<()>,
{
    let allow_loopback = has_url_override();
    validate_asset_url(&info.asset_url, allow_loopback)?;

    let parent = app
        .parent()
        .context("the app bundle has no parent folder")?;
    let staging = parent.join(MAC_STAGING_DIR_NAME);
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).context("failed to create update staging directory")?;

    let archive_path = staging.join(&info.asset_name);
    let part_path = staging.join(format!("{}.part", info.asset_name));

    let download_result = download_and_verify(
        &info.asset_url,
        &part_path,
        info.digest.as_deref(),
        progress,
    );
    if let Err(err) = download_result {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    fs::rename(&part_path, &archive_path).context("failed to finalize downloaded archive")?;

    let extracted = staging.join("extracted");
    fs::create_dir_all(&extracted).context("failed to create extraction directory")?;
    extract_archive(&archive_path, &extracted)?;

    let unpacked = fs::read_dir(&extracted)
        .context("failed to read extracted update directory")?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|dir| dir.extension().is_some_and(|ext| ext == "app"))
        .context("the update archive has no .app bundle")?;

    let old = staging.join("old.app");
    guard(&mut || {
        fs::rename(app, &old).context("couldn't move the old app aside")?;
        if let Err(err) = fs::rename(&unpacked, app) {
            let _ = fs::rename(&old, app);
            return Err(err).context("couldn't install the updated app bundle");
        }
        Ok(())
    })?;

    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

fn download_and_verify(
    url: &str,
    part_path: &Path,
    expected_digest: Option<&str>,
    progress: &Progress,
) -> Result<()> {
    progress.received.store(0, Ordering::Relaxed);
    progress.total.store(0, Ordering::Relaxed);

    let response = build_agent()
        .get(url)
        .call()
        .with_context(|| format!("failed to download update from {url}"))?;

    if let Some(len) = response
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok())
    {
        if len > MAX_DOWNLOAD_BYTES {
            bail!("update archive exceeds maximum allowed size ({len} bytes)");
        }
        progress.total.store(len, Ordering::Relaxed);
    }

    let mut reader = response.into_reader();
    let mut file = File::create(part_path).context("failed to create temporary download file")?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut received: u64 = 0;

    loop {
        let n = reader
            .read(&mut buf)
            .context("download stream interrupted")?;
        if n == 0 {
            break;
        }
        received = received.saturating_add(n as u64);
        if received > MAX_DOWNLOAD_BYTES {
            bail!("update archive exceeded maximum allowed size ({MAX_DOWNLOAD_BYTES} bytes)");
        }
        file.write_all(&buf[..n])
            .context("failed to write downloaded bytes")?;
        hasher.update(&buf[..n]);
        progress.received.store(received, Ordering::Relaxed);
    }
    file.flush().context("failed to flush downloaded file")?;
    drop(file);

    let digest_hex = bytes_to_hex(&hasher.finalize());
    verify_sha256(&digest_hex, expected_digest)?;
    Ok(())
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Resolves Windows' built-in bsdtar (`%SystemRoot%\System32\tar.exe`) so `.zip` extraction
/// isn't shadowed by GNU `tar.exe` from Git for Windows or MSYS2 on `PATH`.
#[cfg(any(windows, test))]
fn resolve_windows_tar(system_root: Option<&std::ffi::OsStr>) -> PathBuf {
    if let Some(root) = system_root {
        let candidate = PathBuf::from(root).join("System32").join("tar.exe");
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from("tar")
}

fn extract_archive(archive: &Path, dest: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    let (tool, mut cmd) = {
        let mut cmd = Command::new("ditto");
        cmd.arg("-x").arg("-k").arg(archive).arg(dest);
        ("ditto", cmd)
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let (tool, mut cmd) = {
        let mut cmd = Command::new("tar");
        cmd.arg("-xzf")
            .arg(archive)
            .arg("--no-same-owner")
            .arg("--no-same-permissions")
            .arg("-C")
            .arg(dest);
        ("tar", cmd)
    };
    #[cfg(windows)]
    let (tool, mut cmd) = {
        use std::os::windows::process::CommandExt;
        let tar_bin = resolve_windows_tar(std::env::var_os("SystemRoot").as_deref());
        let mut cmd = Command::new(&tar_bin);
        cmd.arg("-xf")
            .arg(archive)
            .arg("-C")
            .arg(dest)
            .creation_flags(CREATE_NO_WINDOW);
        ("tar", cmd)
    };

    let status = cmd
        .status()
        .with_context(|| format!("failed to execute {tool} for extraction"))?;
    if !status.success() {
        bail!("archive extraction failed with exit status {status}");
    }
    Ok(())
}

/// Locates the extracted bundle directory containing a regular file named `exe_name`.
///
/// Rejects symlinks to prevent symlink-based file overwrite attacks.
///
/// # Errors
/// Returns an error if no valid bundle directory with a regular `exe_name` file is found.
pub fn find_bundle_root(extracted: &Path, exe_name: &str) -> Result<PathBuf> {
    if has_regular_file(extracted, exe_name) {
        return Ok(extracted.to_path_buf());
    }
    let nested = extracted.join("komakit-desktop");
    if has_regular_file(&nested, exe_name) {
        return Ok(nested);
    }
    bail!("extracted archive does not contain regular executable {exe_name}");
}

fn has_regular_file(dir: &Path, name: &str) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        if entry.file_name() == name {
            return entry.file_type().is_ok_and(|ft| ft.is_file());
        }
    }
    false
}

/// A recorded file placement performed during `replace_tree`.
struct SwapRecord {
    dst: PathBuf,
    backup: Option<PathBuf>,
}

/// Recursively moves every regular file from `src` into `dst`, backing up overwritten files
/// under `backup` and rolling back all completed swaps on any error.
///
/// # Errors
/// Returns an error if reading `src`, backing up an existing file, or moving a new file fails.
pub fn replace_tree(src: &Path, dst: &Path, backup: &Path) -> Result<()> {
    replace_tree_with_hook(src, dst, backup, |_| Ok(()))
}

fn replace_tree_with_hook<F>(
    src: &Path,
    dst: &Path,
    backup: &Path,
    mut before_move: F,
) -> Result<()>
where
    F: FnMut(&Path) -> Result<()>,
{
    let mut files = Vec::new();
    collect_regular_files(src, Path::new(""), &mut files)?;

    let mut swaps: Vec<SwapRecord> = Vec::with_capacity(files.len());
    for rel in files {
        let src_file = src.join(&rel);
        let dst_file = dst.join(&rel);

        if let Err(err) = (|| -> Result<()> {
            before_move(&rel)?;

            if let Some(parent) = dst_file.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create dir {}", parent.display()))?;
            }

            let backup_file = if dst_file.exists() {
                let target = backup.join(&rel);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).with_context(|| {
                        format!("failed to create backup dir {}", parent.display())
                    })?;
                }
                fs::rename(&dst_file, &target).with_context(|| {
                    format!(
                        "failed to back up {} -> {}",
                        dst_file.display(),
                        target.display()
                    )
                })?;
                Some(target)
            } else {
                None
            };

            if let Err(err) = move_file(&src_file, &dst_file) {
                if let Some(ref bkp) = backup_file {
                    let _ = fs::rename(bkp, &dst_file);
                }
                return Err(err).with_context(|| {
                    format!(
                        "failed to install {} -> {}",
                        src_file.display(),
                        dst_file.display()
                    )
                });
            }

            swaps.push(SwapRecord {
                dst: dst_file,
                backup: backup_file,
            });
            Ok(())
        })() {
            undo_swaps(&swaps);
            return Err(err);
        }
    }

    Ok(())
}

fn collect_regular_files(base: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let dir = base.join(rel);
    for entry in
        fs::read_dir(&dir).with_context(|| format!("failed to read directory {}", dir.display()))?
    {
        let entry = entry?;
        let ft = entry.file_type()?;
        let child_rel = rel.join(entry.file_name());
        if ft.is_dir() {
            collect_regular_files(base, &child_rel, out)?;
        } else if ft.is_file() {
            out.push(child_rel);
        }
    }
    Ok(())
}

fn move_file(src: &Path, dst: &Path) -> Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(src, dst)?;
            fs::remove_file(src)?;
            Ok(())
        }
    }
}

fn undo_swaps(swaps: &[SwapRecord]) {
    for record in swaps.iter().rev() {
        let _ = fs::remove_file(&record.dst);
        if let Some(ref bkp) = record.backup {
            let _ = fs::rename(bkp, &record.dst);
        }
    }
}

/// Best-effort cleanup of `.update-old` and `.update-staging` left by a prior update.
pub fn clean_up_previous() {
    match install_kind() {
        InstallKind::Bundle(root) => clean_up_dir(&root),
        InstallKind::MacApp(app) => {
            if let Some(parent) = app.parent() {
                let _ = fs::remove_dir_all(parent.join(MAC_STAGING_DIR_NAME));
            }
        }
        InstallKind::Source => {}
    }
}

/// Removes `.update-old` and `.update-staging` under `root`, ignoring missing directories.
pub fn clean_up_dir(root: &Path) {
    let _ = fs::remove_dir_all(root.join(BACKUP_DIR_NAME));
    let _ = fs::remove_dir_all(root.join(STAGING_DIR_NAME));
}

/// Records the installed bundle executable or `.app` bundle to be launched right after `app.run()` exits.
///
/// # Errors
/// Returns an error if `kind` is not an installed bundle.
pub fn schedule_relaunch(kind: &InstallKind) -> Result<()> {
    if !kind.is_installed() {
        bail!("cannot relaunch a non-bundle installation");
    }
    let slot = PENDING_RELAUNCH.get_or_init(|| Mutex::new(None));
    *slot.lock().expect("relaunch mutex poisoned") = Some(kind.clone());
    Ok(())
}

/// Spawns the scheduled updated executable or `.app` bundle, if one was recorded via [`schedule_relaunch`].
pub fn spawn_pending_relaunch() {
    let Some(slot) = PENDING_RELAUNCH.get() else {
        return;
    };
    let Some(kind) = slot.lock().expect("relaunch mutex poisoned").take() else {
        return;
    };
    match kind {
        InstallKind::Bundle(root) => {
            let exe = root.join(expected_exe_name(cfg!(windows)));
            if let Err(err) = Command::new(&exe).spawn() {
                tracing::error!("failed to relaunch {}: {err}", exe.display());
            }
        }
        InstallKind::MacApp(app) => {
            if let Err(err) = Command::new("open").arg("-n").arg(&app).spawn() {
                tracing::error!("failed to relaunch {}: {err}", app.display());
            }
        }
        InstallKind::Source => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock before epoch")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "komakit-update-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn release(tag: &str, draft: bool, body: &str, asset: &str, url: &str) -> ReleaseJson {
        ReleaseJson {
            tag_name: tag.to_owned(),
            draft,
            body: Some(body.to_owned()),
            html_url: format!("https://github.com/krakerz/KomaKit/releases/tag/{tag}"),
            assets: vec![AssetJson {
                name: asset.to_owned(),
                browser_download_url: url.to_owned(),
                digest: None,
            }],
        }
    }

    #[test]
    fn parse_version_numeric_and_prefixes() {
        assert_eq!(parse_version("0.3.0"), Some((0, 3, 0)));
        assert_eq!(parse_version("desktop-v0.10.2"), Some((0, 10, 2)));
        assert_eq!(parse_version("v1.2.3-rc1"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.3.0+build.4"), Some((0, 3, 0)));
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
        assert_eq!(parse_version("invalid"), None);
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
    }

    #[test]
    fn expected_asset_names_match_platforms() {
        assert_eq!(
            expected_asset_name(false),
            "komakit-desktop-linux-x86_64.tar.gz"
        );
        assert_eq!(
            expected_asset_name(true),
            "komakit-desktop-windows-x86_64.zip"
        );
        assert_eq!(
            expected_asset_name_for(false, true),
            "komakit-desktop-macos-arm64.zip"
        );
        assert_eq!(
            expected_asset_name_for(false, false),
            "komakit-desktop-linux-x86_64.tar.gz"
        );
        assert_eq!(
            expected_asset_name_for(true, false),
            "komakit-desktop-windows-x86_64.zip"
        );
    }

    #[test]
    fn asset_matches_versioned_and_legacy_names() {
        let linux = expected_asset_name(false);
        let windows = expected_asset_name(true);
        let macos = expected_asset_name_for(false, true);

        assert!(asset_matches(linux, linux));
        assert!(asset_matches(
            "komakit-desktop-v0.4.1-linux-x86_64.tar.gz",
            linux
        ));
        assert!(!asset_matches(
            "komakit-desktop-v0.4.1-linux-x86_64.tar.gz.sig",
            linux
        ));
        assert!(!asset_matches(
            "komakit-desktop-v0.4.1-windows-x86_64.zip",
            linux
        ));
        assert!(!asset_matches(
            "komakit-desktop-v-linux-x86_64.tar.gz",
            linux
        ));

        assert!(asset_matches(windows, windows));
        assert!(asset_matches(
            "komakit-desktop-v0.4.1-windows-x86_64.zip",
            windows
        ));
        assert!(!asset_matches(
            "komakit-desktop-v0.4.1-windows-x86_64.zip.sig",
            windows
        ));
        assert!(!asset_matches(
            "komakit-desktop-v0.4.1-linux-x86_64.tar.gz",
            windows
        ));

        assert!(asset_matches(macos, macos));
        assert!(asset_matches(
            "komakit-desktop-v0.5.0-macos-arm64.zip",
            macos
        ));
        assert!(!asset_matches(
            "komakit-desktop-v0.5.0-macos-arm64.zip.sig",
            macos
        ));
        assert!(!asset_matches(
            "komakit-desktop-v0.5.0-linux-x86_64.tar.gz",
            macos
        ));
        assert!(!asset_matches(
            "komakit-desktop-v0.5.0-windows-x86_64.zip",
            macos
        ));
        assert!(!asset_matches("komakit-desktop-v-macos-arm64.zip", macos));
    }

    #[test]
    fn select_update_filters_and_combines_notes() {
        let asset = "komakit-desktop-linux-x86_64.tar.gz";
        let releases = vec![
            release(
                "desktop-v0.5.0",
                true,
                "draft notes",
                asset,
                "https://github.com/krakerz/KomaKit/releases/download/desktop-v0.5.0/a",
            ),
            release(
                "v9.9.9",
                false,
                "android release",
                asset,
                "https://github.com/krakerz/KomaKit/releases/download/v9.9.9/a",
            ),
            release(
                "plugin-v2.0.0",
                false,
                "plugin release",
                asset,
                "https://github.com/krakerz/KomaKit/releases/download/plugin-v2.0.0/a",
            ),
            release(
                "desktop-v0.3.0",
                false,
                "current",
                asset,
                "https://github.com/krakerz/KomaKit/releases/download/desktop-v0.3.0/a",
            ),
            release(
                "desktop-v0.4.0",
                false,
                "Added self-updater",
                asset,
                "https://github.com/krakerz/KomaKit/releases/download/desktop-v0.4.0/a",
            ),
            release(
                "desktop-v0.4.1",
                false,
                "Fixed crash",
                asset,
                "https://github.com/krakerz/KomaKit/releases/download/desktop-v0.4.1/a",
            ),
        ];

        let info = select_update(&releases, "0.3.0", asset).expect("should select update");
        assert_eq!(info.version, "0.4.1");
        assert_eq!(info.tag_name, "desktop-v0.4.1");
        assert!(info.release_notes.contains("## desktop-v0.4.1"));
        assert!(info.release_notes.contains("Fixed crash"));
        assert!(info.release_notes.contains("## desktop-v0.4.0"));
        assert!(info.release_notes.contains("Added self-updater"));
        assert!(!info.release_notes.contains("draft notes"));
        assert!(!info.release_notes.contains("android release"));
    }

    #[test]
    fn source_of_pins_github_https_and_gates_loopback() {
        assert!(source_of(RELEASES_API, false).is_ok());
        assert!(
            source_of(
                "https://github.com/krakerz/KomaKit/releases/download/desktop-v0.4.0/a.tar.gz",
                false
            )
            .is_ok()
        );
        assert!(
            source_of(
                "http://api.github.com/repos/krakerz/KomaKit/releases",
                false
            )
            .is_err()
        );
        assert!(source_of("https://evil.example.com/releases", false).is_err());
        assert!(source_of("http://127.0.0.1:8080/releases.json", false).is_err());
        assert!(source_of("http://127.0.0.1:8080/releases.json", true).is_ok());
        assert!(source_of("http://localhost:8080/releases.json", true).is_ok());
        assert!(source_of("http://[::1]:8080/releases.json", true).is_ok());
    }

    #[test]
    fn progress_describe_and_fraction() {
        let p = Progress::new();
        assert_eq!(p.fraction(), None);
        assert_eq!(p.describe(), "0.0 MB");

        p.received.store(3_670_016, Ordering::Relaxed);
        p.total.store(10_590_617, Ordering::Relaxed);
        let frac = p.fraction().expect("total is known");
        assert!((frac - 0.346).abs() < 0.01);
        assert!(p.describe().contains("35%"));
        assert!(p.describe().contains("3.5 / 10.1 MB"));
    }

    #[test]
    fn sha256_verification_passes_and_rejects_mismatch() {
        let hex = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(verify_sha256(hex, None).is_ok());
        assert!(verify_sha256(hex, Some(&format!("sha256:{hex}"))).is_ok());
        assert!(verify_sha256(hex, Some(&format!("sha256:{}", hex.to_uppercase()))).is_ok());
        assert!(verify_sha256(hex, Some("sha256:0000")).is_err());
        assert!(verify_sha256(hex, Some("md5:abc")).is_err());
    }

    #[test]
    fn replace_tree_updates_and_backs_up() {
        let base = make_temp_dir("replace-ok");
        let src = base.join("src");
        let dst = base.join("dst");
        let backup = base.join("backup");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(dst.join("sub")).unwrap();

        fs::write(dst.join("a.txt"), "old-a").unwrap();
        fs::write(dst.join("sub/b.txt"), "old-b").unwrap();
        fs::write(src.join("a.txt"), "new-a").unwrap();
        fs::write(src.join("sub/b.txt"), "new-b").unwrap();
        fs::write(src.join("new.txt"), "brand-new").unwrap();

        replace_tree(&src, &dst, &backup).unwrap();

        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "new-a");
        assert_eq!(fs::read_to_string(dst.join("sub/b.txt")).unwrap(), "new-b");
        assert_eq!(
            fs::read_to_string(dst.join("new.txt")).unwrap(),
            "brand-new"
        );
        assert_eq!(fs::read_to_string(backup.join("a.txt")).unwrap(), "old-a");
        assert_eq!(
            fs::read_to_string(backup.join("sub/b.txt")).unwrap(),
            "old-b"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn replace_tree_rolls_back_on_mid_swap_failure() {
        let base = make_temp_dir("replace-rollback");
        let src = base.join("src");
        let dst = base.join("dst");
        let backup = base.join("backup");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();

        fs::write(dst.join("existing.txt"), "orig").unwrap();
        fs::write(src.join("existing.txt"), "updated").unwrap();
        fs::write(src.join("added.txt"), "extra").unwrap();
        fs::write(src.join("fail.txt"), "boom").unwrap();

        let err = replace_tree_with_hook(&src, &dst, &backup, |rel| {
            if rel == Path::new("fail.txt") {
                bail!("injected failure");
            }
            Ok(())
        });
        assert!(err.is_err());
        assert_eq!(
            fs::read_to_string(dst.join("existing.txt")).unwrap(),
            "orig"
        );
        assert!(!dst.join("added.txt").exists());
        assert!(!dst.join("fail.txt").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn find_bundle_root_rejects_symlink_exe() {
        let base = make_temp_dir("symlink");
        let real = base.join("real");
        fs::write(&real, "bin").unwrap();
        std::os::unix::fs::symlink(&real, base.join("komakit-gtk")).unwrap();

        assert!(find_bundle_root(&base, "komakit-gtk").is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn clean_up_dir_removes_update_artifacts() {
        let base = make_temp_dir("cleanup");
        fs::create_dir_all(base.join(BACKUP_DIR_NAME)).unwrap();
        fs::create_dir_all(base.join(STAGING_DIR_NAME)).unwrap();

        clean_up_dir(&base);

        assert!(!base.join(BACKUP_DIR_NAME).exists());
        assert!(!base.join(STAGING_DIR_NAME).exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn is_macos_app_bundle_detects_resources_marker_and_sidecar() {
        let base = make_temp_dir("mac-bundle-detect");

        let empty_app = base.join("Empty.app");
        fs::create_dir_all(empty_app.join("Contents/Resources")).unwrap();
        assert!(!is_macos_app_bundle(&empty_app));

        let marker_app = base.join("Marker.app");
        fs::create_dir_all(marker_app.join("Contents/Resources")).unwrap();
        fs::write(
            marker_app
                .join("Contents/Resources")
                .join(MAC_INSTALL_MARKER),
            b"",
        )
        .unwrap();
        assert!(is_macos_app_bundle(&marker_app));

        let sidecar_app = base.join("Sidecar.app");
        fs::create_dir_all(sidecar_app.join("Contents/Resources/desktop-core-sidecar")).unwrap();
        assert!(is_macos_app_bundle(&sidecar_app));

        let not_app = base.join("NotAnApp");
        fs::create_dir_all(not_app.join("Contents/Resources/desktop-core-sidecar")).unwrap();
        assert!(!is_macos_app_bundle(&not_app));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_windows_tar_prefers_system32_and_falls_back() {
        assert_eq!(resolve_windows_tar(None), PathBuf::from("tar"));

        let base = make_temp_dir("resolve-win-tar");
        assert_eq!(
            resolve_windows_tar(Some(base.as_os_str())),
            PathBuf::from("tar")
        );

        let sys32 = base.join("System32");
        fs::create_dir_all(&sys32).unwrap();
        let tar_exe = sys32.join("tar.exe");
        fs::write(&tar_exe, b"").unwrap();
        assert_eq!(resolve_windows_tar(Some(base.as_os_str())), tar_exe);

        let _ = fs::remove_dir_all(&base);
    }
}
