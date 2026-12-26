//! Domain models for KomaKit GTK desktop state and sidecar RPC payloads.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A user-defined library category (mirrors Android KomaKit categories).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub order: u32,
}

/// A Mihon-compatible extension repository (`index.min.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionRepo {
    pub name: String,
    pub base_url: String,
    pub index_url: String,
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub signing_key_fingerprint: Option<String>,
    #[serde(default)]
    pub last_refreshed_ms: u64,
}

/// Entry from a Mihon extension repository `index.min.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoExtensionEntry {
    pub name: String,
    pub pkg: String,
    pub apk: String,
    pub lang: String,
    pub code: i64,
    pub version: String,
    #[serde(default)]
    pub nsfw: i32,
    #[serde(default)]
    pub sources: Vec<RepoSourceEntry>,
    /// Populated locally from the owning repo.
    #[serde(default)]
    pub repo_base_url: String,
    #[serde(default)]
    pub repo_name: String,
    /// Absolute icon URL (extension-store indexes).
    #[serde(default)]
    pub icon_url: Option<String>,
    /// Absolute jar URL (extension-store indexes); currently unused.
    #[serde(default)]
    pub jar_url: Option<String>,
}

impl RepoExtensionEntry {
    #[must_use]
    pub fn apk_download_url(&self) -> String {
        if self.apk.starts_with("http://") || self.apk.starts_with("https://") {
            return self.apk.clone();
        }
        format!(
            "{}/apk/{}",
            self.repo_base_url.trim_end_matches('/'),
            self.apk.trim_start_matches('/')
        )
    }

    /// File name to save the APK under (last path segment of the APK URL).
    #[must_use]
    pub fn apk_file_name(&self) -> String {
        let last = self
            .apk
            .split(['?', '#'])
            .next()
            .and_then(|p| p.rsplit('/').next())
            .unwrap_or_default();
        if last.is_empty() {
            format!("{}-{}.apk", self.pkg, self.code)
        } else {
            last.to_owned()
        }
    }

    #[must_use]
    pub fn display_name(&self) -> &str {
        self.name
            .strip_prefix("Tachiyomi: ")
            .or_else(|| self.name.strip_prefix("Mihon: "))
            .unwrap_or(&self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoSourceEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub base_url: String,
}

/// Installed or loaded extension reported by the JVM sidecar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionInfo {
    pub package_name: String,
    pub label: String,
    pub version_name: String,
    pub version_code: i64,
    #[serde(default)]
    pub apk_path: Option<String>,
    #[serde(default)]
    pub loaded: bool,
    #[serde(default)]
    pub is_nsfw: bool,
    /// Part of the sidecar itself: nothing to trust, load or uninstall.
    #[serde(default)]
    pub built_in: bool,
    #[serde(default)]
    pub sources: Vec<SourceInfo>,
}

impl ExtensionInfo {
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.label
            .strip_prefix("Tachiyomi: ")
            .or_else(|| self.label.strip_prefix("Mihon: "))
            .unwrap_or(&self.label)
    }
}

/// A catalogue source exposed by a loaded extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub lang: String,
    #[serde(default)]
    pub supports_latest: bool,
    #[serde(default)]
    pub is_configurable: bool,
    #[serde(default)]
    pub home_url: Option<String>,
}

/// Manga summary or detailed entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaItem {
    pub package_name: String,
    pub source_id: String,
    pub source_name: String,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub status: i32,
    #[serde(default)]
    pub category_ids: Vec<u64>,
    #[serde(default)]
    pub added_at_ms: u64,
    /// Source data that must go back with every request about this title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memo: Option<serde_json::Value>,
}

impl MangaItem {
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}|{}|{}", self.package_name, self.source_id, self.url)
    }

    #[must_use]
    pub fn status_label(&self) -> &'static str {
        match self.status {
            1 => "Ongoing",
            2 => "Completed",
            3 => "Licensed",
            4 => "Publishing finished",
            5 => "Cancelled",
            6 => "On hiatus",
            _ => "Unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangasPage {
    #[serde(default)]
    pub has_next_page: bool,
    #[serde(default)]
    pub mangas: Vec<MangaItem>,
}

/// Package name of the sidecar's built-in local source.
pub const LOCAL_PACKAGE: &str = "rie_zel.komakit.local";

/// Where the local source reads its titles from.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDir {
    pub path: String,
    #[serde(default)]
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterItem {
    pub url: String,
    pub name: String,
    #[serde(default)]
    pub date_upload: i64,
    #[serde(default)]
    pub chapter_number: f64,
    #[serde(default)]
    pub scanlator: Option<String>,
    #[serde(default)]
    pub memo: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageItem {
    pub index: i32,
    #[serde(default)]
    pub url: String,
    /// Empty if the source has to look it up when the page is fetched.
    pub image_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingProgress {
    pub manga_key: String,
    pub chapter_url: String,
    pub chapter_name: String,
    pub page_index: usize,
    pub page_count: usize,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub updated_at_ms: u64,
    /// Cached manga snapshot so History can resume non-library titles too.
    #[serde(default)]
    pub manga_snapshot: Option<MangaItem>,
    /// Cached chapter memo so extensions like Asura Scans can resume directly.
    #[serde(default)]
    pub chapter_memo: Option<serde_json::Value>,
}

impl ReadingProgress {
    #[must_use]
    pub fn key(manga_key: &str, chapter_url: &str) -> String {
        format!("{manga_key}::{chapter_url}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReaderMode {
    #[default]
    Auto,
    Webtoon,
    SinglePage,
    DoublePage,
}

impl ReaderMode {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Webtoon => "Webtoon",
            Self::SinglePage => "Single page",
            Self::DoublePage => "Two-page spread",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReadingDirection {
    #[default]
    LeftToRight,
    RightToLeft,
}

impl ReadingDirection {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::LeftToRight => "L → R",
            Self::RightToLeft => "R → L",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReaderScale {
    #[default]
    FitWidth,
    FitHeight,
    FitPage,
    Original,
}

impl ReaderScale {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::FitWidth => "Fit width",
            Self::FitHeight => "Fit height",
            Self::FitPage => "Fit page",
            Self::Original => "Original size",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LibrarySort {
    #[default]
    AddedDesc,
    LastReadDesc,
    TitleAsc,
    TitleDesc,
}

impl LibrarySort {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::AddedDesc => "Recently added",
            Self::LastReadDesc => "Last read",
            Self::TitleAsc => "Title (A–Z)",
            Self::TitleDesc => "Title (Z–A)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppPrefs {
    #[serde(default = "default_true")]
    pub dark_theme: bool,
    #[serde(default)]
    pub reader_mode: ReaderMode,
    #[serde(default)]
    pub reading_direction: ReadingDirection,
    #[serde(default)]
    pub reader_scale: ReaderScale,
    #[serde(default)]
    pub library_sort: LibrarySort,
    #[serde(default)]
    pub default_category_id: Option<u64>,
    #[serde(default = "default_true")]
    pub show_nsfw_in_repos: bool,
    #[serde(default)]
    pub sidecar_cmd: Option<String>,
    #[serde(default)]
    pub spike_apks_dir: Option<String>,
}

const fn default_true() -> bool {
    true
}

impl Default for AppPrefs {
    fn default() -> Self {
        Self {
            dark_theme: true,
            reader_mode: ReaderMode::Auto,
            reading_direction: ReadingDirection::LeftToRight,
            reader_scale: ReaderScale::FitWidth,
            library_sort: LibrarySort::AddedDesc,
            default_category_id: None,
            show_nsfw_in_repos: true,
            sidecar_cmd: None,
            spike_apks_dir: None,
        }
    }
}

/// Plugin metadata cached after running `plugin.describe`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPlugin {
    pub package_name: String,
    pub apk_path: String,
    pub api_version: i32,
    pub describe_json: String,
}

/// Filter entry returned by `ext.filters` and patched back into `ext.search`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceFilter {
    pub index: usize,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub checked: Option<bool>,
    #[serde(default)]
    pub tri_state: Option<i32>,
    #[serde(default)]
    pub selected: Option<usize>,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default)]
    pub sort_index: Option<usize>,
    #[serde(default)]
    pub sort_asc: Option<bool>,
    #[serde(default)]
    pub children: Vec<SourceFilter>,
    #[serde(default)]
    pub selected_values: Vec<String>,
}

/// Source preference entry returned by `ext.prefs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcePrefItem {
    #[serde(default)]
    pub key: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub bool_value: Option<bool>,
    #[serde(default)]
    pub string_value: Option<String>,
    #[serde(default)]
    pub string_set: Vec<String>,
    #[serde(default)]
    pub entries: Vec<String>,
    #[serde(default)]
    pub entry_values: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcePrefsReply {
    #[serde(default)]
    pub configurable: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub prefs: Vec<SourcePrefItem>,
}

/// Status of an offline chapter download entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DownloadStatus {
    #[default]
    Queued,
    Downloading,
    Done,
    Failed,
}

impl DownloadStatus {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Downloading => "Downloading",
            Self::Done => "Downloaded",
            Self::Failed => "Failed",
        }
    }
}

/// Persistent offline chapter download record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadEntry {
    pub key: String,
    pub manga_key: String,
    pub manga_title: String,
    pub package_name: String,
    pub source_id: String,
    pub chapter_url: String,
    pub chapter_name: String,
    #[serde(default)]
    pub chapter_memo: Option<serde_json::Value>,
    #[serde(default)]
    pub page_count: usize,
    #[serde(default)]
    pub downloaded_pages: usize,
    #[serde(default)]
    pub status: DownloadStatus,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub added_at_ms: u64,
}

/// Root persistent state owned natively by the Rust GTK4 frontend.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppStateData {
    #[serde(default)]
    pub next_category_id: u64,
    #[serde(default)]
    pub categories: Vec<Category>,
    #[serde(default)]
    pub repos: Vec<ExtensionRepo>,
    #[serde(default)]
    pub repo_cache: BTreeMap<String, Vec<RepoExtensionEntry>>,
    #[serde(default)]
    pub library: Vec<MangaItem>,
    #[serde(default)]
    pub progress: BTreeMap<String, ReadingProgress>,
    #[serde(default)]
    pub downloads: Vec<DownloadEntry>,
    #[serde(default)]
    pub plugins: Vec<SavedPlugin>,
    #[serde(default)]
    pub trusted_packages: BTreeSet<String>,
    #[serde(default)]
    pub prefs: AppPrefs,
}

/// Sidecar ping reply.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidecarPing {
    pub version: String,
    pub java_version: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchImageReply {
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginDescribeReply {
    pub package_name: String,
    pub api_version: i32,
    pub load_time_ms: i64,
    pub describe_json: String,
}

/// Kind of browser check a source asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChallengeKind {
    Cloudflare,
    AwsWaf,
    AwsWafCaptcha,
    #[serde(other)]
    Unknown,
}

/// Details of a browser check requested by a source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Challenge {
    pub url: String,
    pub host: String,
    pub kind: ChallengeKind,
}

/// A Chromium-based browser executable found for interactive checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserInfo {
    pub name: String,
    pub path: String,
}

/// Lifecycle state of a browser session in the sidecar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Running,
    Solved,
    Done,
    Cancelled,
    TimedOut,
    Failed,
    #[serde(other)]
    Unknown,
}

/// Purpose of a browser session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserPurpose {
    Challenge,
    Site,
}

/// Active or recently finished browser session reported by the sidecar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSession {
    pub id: u64,
    pub state: SessionState,
    pub url: String,
    pub host: String,
    pub purpose: BrowserPurpose,
    #[serde(default)]
    pub finishes_itself: bool,
    #[serde(default)]
    pub error: Option<String>,
}

/// Browser detection status and current session returned by `browser.status` / `browser.set_path`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserStatus {
    #[serde(default)]
    pub browser: Option<BrowserInfo>,
    #[serde(default)]
    pub configured_path: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub session: Option<BrowserSession>,
}

#[cfg(test)]
mod browser_model_tests {
    use super::*;

    #[test]
    fn parses_every_session_state_and_unknown() {
        let cases = [
            ("running", SessionState::Running),
            ("solved", SessionState::Solved),
            ("done", SessionState::Done),
            ("cancelled", SessionState::Cancelled),
            ("timed_out", SessionState::TimedOut),
            ("failed", SessionState::Failed),
            ("some_future_state", SessionState::Unknown),
        ];
        for (raw, expected) in cases {
            let parsed: SessionState =
                serde_json::from_value(serde_json::json!(raw)).expect("parse state");
            assert_eq!(parsed, expected, "raw={raw}");
        }
    }

    #[test]
    fn parses_unknown_challenge_kind() {
        let parsed: ChallengeKind =
            serde_json::from_value(serde_json::json!("new_waf")).expect("parse kind");
        assert_eq!(parsed, ChallengeKind::Unknown);
    }

    #[test]
    fn parses_browser_status_without_browser() {
        let raw = serde_json::json!({
            "browser": null,
            "configuredPath": null,
            "error": "No Chromium-based browser found",
            "session": null
        });
        let status: BrowserStatus = serde_json::from_value(raw).expect("parse status");
        assert!(status.browser.is_none());
        assert!(status.configured_path.is_none());
        assert_eq!(
            status.error.as_deref(),
            Some("No Chromium-based browser found")
        );
        assert!(status.session.is_none());
    }
}
