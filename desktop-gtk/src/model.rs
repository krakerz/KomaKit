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
pub enum ReaderBackground {
    #[default]
    Dark,
    Black,
    Gray,
    White,
}

impl ReaderBackground {
    pub const ALL: [Self; 4] = [Self::Dark, Self::Black, Self::Gray, Self::White];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Black => "Black",
            Self::Gray => "Gray",
            Self::White => "White",
        }
    }

    #[must_use]
    pub fn css_class(self) -> Option<&'static str> {
        match self {
            Self::Dark => None,
            Self::Black => Some("reader-bg-black"),
            Self::Gray => Some("reader-bg-gray"),
            Self::White => Some("reader-bg-white"),
        }
    }

    #[must_use]
    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Self::Dark)
    }

    #[must_use]
    pub fn to_index(self) -> usize {
        match self {
            Self::Dark => 0,
            Self::Black => 1,
            Self::Gray => 2,
            Self::White => 3,
        }
    }
}

pub const WEBTOON_SIDE_PADDING_OPTIONS: [u8; 6] = [0, 5, 10, 15, 20, 25];

#[must_use]
pub fn webtoon_side_padding_index(pct: u8) -> usize {
    WEBTOON_SIDE_PADDING_OPTIONS
        .iter()
        .enumerate()
        .min_by_key(|(_, opt)| (**opt).abs_diff(pct))
        .map_or(0, |(idx, _)| idx)
}

#[must_use]
pub fn webtoon_side_padding_from_index(idx: usize) -> u8 {
    WEBTOON_SIDE_PADDING_OPTIONS
        .get(idx)
        .copied()
        .unwrap_or(WEBTOON_SIDE_PADDING_OPTIONS[WEBTOON_SIDE_PADDING_OPTIONS.len() - 1])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LibrarySort {
    #[default]
    AddedDesc,
    LastReadDesc,
    TitleAsc,
    TitleDesc,
    UnreadDesc,
    LatestChapterDesc,
}

impl LibrarySort {
    pub const ALL: &'static [Self] = &[
        Self::AddedDesc,
        Self::LastReadDesc,
        Self::TitleAsc,
        Self::TitleDesc,
        Self::UnreadDesc,
        Self::LatestChapterDesc,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::AddedDesc => "Recently added",
            Self::LastReadDesc => "Last read",
            Self::TitleAsc => "Title (A–Z)",
            Self::TitleDesc => "Title (Z–A)",
            Self::UnreadDesc => "Unread count",
            Self::LatestChapterDesc => "Latest chapter",
        }
    }

    #[must_use]
    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }

    #[must_use]
    pub fn to_index(self) -> usize {
        match self {
            Self::AddedDesc => 0,
            Self::LastReadDesc => 1,
            Self::TitleAsc => 2,
            Self::TitleDesc => 3,
            Self::UnreadDesc => 4,
            Self::LatestChapterDesc => 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LibraryFilter {
    #[serde(default)]
    pub unread_only: bool,
    #[serde(default)]
    pub downloaded_only: bool,
    #[serde(default)]
    pub completed_only: bool,
}

impl LibraryFilter {
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.unread_only || self.downloaded_only || self.completed_only
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LibraryAutoUpdate {
    #[default]
    Off,
    OnStartup,
    Every6Hours,
    Every12Hours,
    Every24Hours,
}

impl LibraryAutoUpdate {
    pub const ALL: &'static [Self] = &[
        Self::Off,
        Self::OnStartup,
        Self::Every6Hours,
        Self::Every12Hours,
        Self::Every24Hours,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::OnStartup => "On startup",
            Self::Every6Hours => "Every 6 hours",
            Self::Every12Hours => "Every 12 hours",
            Self::Every24Hours => "Every 24 hours",
        }
    }

    #[must_use]
    pub fn interval_ms(self) -> Option<u64> {
        const HOUR_MS: u64 = 60 * 60 * 1000;
        match self {
            Self::Off | Self::OnStartup => None,
            Self::Every6Hours => Some(6 * HOUR_MS),
            Self::Every12Hours => Some(12 * HOUR_MS),
            Self::Every24Hours => Some(24 * HOUR_MS),
        }
    }

    #[must_use]
    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }

    #[must_use]
    pub fn to_index(self) -> usize {
        match self {
            Self::Off => 0,
            Self::OnStartup => 1,
            Self::Every6Hours => 2,
            Self::Every12Hours => 3,
            Self::Every24Hours => 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MangaReaderOverrides {
    #[serde(default)]
    pub mode: Option<ReaderMode>,
    #[serde(default)]
    pub direction: Option<ReadingDirection>,
    #[serde(default)]
    pub scale: Option<ReaderScale>,
}

impl MangaReaderOverrides {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mode.is_none() && self.direction.is_none() && self.scale.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MangaChapterStats {
    #[serde(default)]
    pub chapter_urls: Vec<String>,
    #[serde(default)]
    pub latest_upload_ms: u64,
    #[serde(default)]
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentUpdateEntry {
    pub manga_key: String,
    pub manga_title: String,
    pub source_name: String,
    pub chapter: ChapterItem,
    #[serde(default)]
    pub found_at_ms: u64,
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
    pub reader_background: ReaderBackground,
    #[serde(default)]
    pub webtoon_side_padding: u8,
    #[serde(default)]
    pub library_sort: LibrarySort,
    #[serde(default)]
    pub library_filter: LibraryFilter,
    #[serde(default)]
    pub library_auto_update: LibraryAutoUpdate,
    #[serde(default)]
    pub last_library_update_ms: u64,
    #[serde(default)]
    pub default_category_id: Option<u64>,
    #[serde(default)]
    pub hide_default_category: bool,
    #[serde(default = "default_true")]
    pub show_nsfw_in_repos: bool,
    #[serde(default)]
    pub show_plugin_overlay_borders: bool,
    #[serde(default = "default_true")]
    pub check_updates_on_start: bool,
    #[serde(default = "default_true")]
    pub auto_check_extension_updates: bool,
    #[serde(default = "default_true")]
    pub auto_check_plugin_updates: bool,
    #[serde(default)]
    pub sidecar_cmd: Option<String>,
    #[serde(default)]
    pub spike_apks_dir: Option<String>,
    #[serde(default)]
    pub shortcuts: BTreeMap<crate::shortcuts::ShortcutAction, Option<String>>,
}

const fn default_true() -> bool {
    true
}

fn default_png_mime() -> String {
    "image/png".to_owned()
}

const fn default_one_f32() -> f32 {
    1.0
}

const fn default_neg_one_f64() -> f64 {
    -1.0
}

impl Default for AppPrefs {
    fn default() -> Self {
        Self {
            dark_theme: true,
            reader_mode: ReaderMode::Auto,
            reading_direction: ReadingDirection::LeftToRight,
            reader_scale: ReaderScale::FitWidth,
            reader_background: ReaderBackground::Dark,
            webtoon_side_padding: 0,
            library_sort: LibrarySort::AddedDesc,
            library_filter: LibraryFilter::default(),
            library_auto_update: LibraryAutoUpdate::Off,
            last_library_update_ms: 0,
            default_category_id: None,
            hide_default_category: false,
            show_nsfw_in_repos: true,
            show_plugin_overlay_borders: false,
            check_updates_on_start: true,
            auto_check_extension_updates: true,
            auto_check_plugin_updates: true,
            sidecar_cmd: None,
            spike_apks_dir: None,
            shortcuts: BTreeMap::new(),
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
    #[serde(default)]
    pub clickable: bool,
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
    pub chapter_stats: BTreeMap<String, MangaChapterStats>,
    #[serde(default)]
    pub bookmarked_chapters: BTreeSet<String>,
    #[serde(default)]
    pub reader_overrides: BTreeMap<String, MangaReaderOverrides>,
    #[serde(default)]
    pub custom_covers: BTreeMap<String, String>,
    #[serde(default)]
    pub recent_updates: Vec<RecentUpdateEntry>,
    #[serde(default)]
    pub downloads: Vec<DownloadEntry>,
    #[serde(default)]
    pub plugins: Vec<SavedPlugin>,
    #[serde(default)]
    pub trusted_packages: BTreeSet<String>,
    /// Source IDs explicitly disabled by the user (hidden from Browse, Global Search, Migrate).
    #[serde(default)]
    pub disabled_sources: BTreeSet<String>,
    /// Per-plugin allowed category IDs ("0" = Uncategorized) for reader auto-enable; empty set = all categories.
    #[serde(default)]
    pub plugin_auto_enable_categories: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    pub prefs: AppPrefs,
}

/// Map common Mihon ISO language codes to readable display names.
#[must_use]
pub fn language_display_name(code: &str) -> String {
    match code.trim().to_ascii_lowercase().as_str() {
        "en" => "English".to_owned(),
        "ja" => "Japanese".to_owned(),
        "id" => "Bahasa Indonesia".to_owned(),
        "ms" => "Bahasa Melayu".to_owned(),
        "es" => "Español".to_owned(),
        "es-419" => "Español (Latin America)".to_owned(),
        "pt" => "Português".to_owned(),
        "pt-br" => "Português (Brasil)".to_owned(),
        "fr" => "Français".to_owned(),
        "de" => "Deutsch".to_owned(),
        "it" => "Italiano".to_owned(),
        "ru" => "Русский".to_owned(),
        "ko" => "한국어".to_owned(),
        "zh" => "中文".to_owned(),
        "zh-hans" => "中文 (简体)".to_owned(),
        "zh-hant" => "中文 (繁體)".to_owned(),
        "th" => "ไทย".to_owned(),
        "vi" => "Tiếng Việt".to_owned(),
        "ar" => "العربية".to_owned(),
        "tr" => "Türkçe".to_owned(),
        "pl" => "Polski".to_owned(),
        "nl" => "Nederlands".to_owned(),
        "uk" => "Українська".to_owned(),
        "all" => "Multi / All".to_owned(),
        "other" => "Other".to_owned(),
        _ => code.to_uppercase(),
    }
}

/// Plugin metadata reported by the host/manager `plugin.*` RPCs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    pub package_name: String,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version_name: String,
    #[serde(default)]
    pub version_code: i64,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub service_name: String,
    #[serde(default)]
    pub api_version: Option<i32>,
    #[serde(default)]
    pub api_compatible: bool,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub content_types: Vec<String>,
    #[serde(default)]
    pub platforms: Vec<String>,
    #[serde(default)]
    pub prefetch_chapter_pages: bool,
    #[serde(default)]
    pub signer_sha256: String,
    #[serde(default)]
    pub trusted: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub updatable: bool,
    #[serde(default)]
    pub load_error: Option<String>,
}

impl PluginInfo {
    #[must_use]
    pub fn has_capability(&self, cap: &str) -> bool {
        self.capabilities.iter().any(|c| c == cap)
    }

    #[must_use]
    pub fn supports_desktop(&self) -> bool {
        self.platforms.iter().any(|p| p == "desktop")
    }

    #[must_use]
    pub fn supports_content_type(&self, ct: &str) -> bool {
        self.content_types.iter().any(|c| c == ct)
    }
}

/// Result of `plugin.check_update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginReleaseCheck {
    pub supported: bool,
    #[serde(default)]
    pub latest_version: String,
    #[serde(default)]
    pub changelog: String,
    #[serde(default)]
    pub release_url: String,
    #[serde(default)]
    pub has_update: bool,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub asset_name: Option<String>,
}

/// Result of `plugin.clear_cache`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginClearCacheResult {
    pub cleared: bool,
    #[serde(default)]
    pub not_supported: bool,
}

/// Result of managed `plugin.call`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManagedCallResult {
    pub result_json: String,
    #[serde(default)]
    pub payload_path: Option<String>,
}

/// Option entry for a [`SettingItem::Choice`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingOption {
    pub value: String,
    pub label: String,
}

/// Declarative plugin setting schema item (`rie_zel.komakit.plugin.api.model.Settings`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SettingItem {
    Toggle {
        key: String,
        title: String,
        #[serde(default)]
        summary: Option<String>,
        default: bool,
    },
    Text {
        key: String,
        title: String,
        #[serde(default)]
        summary: Option<String>,
        #[serde(default)]
        default: String,
        #[serde(default)]
        secret: bool,
    },
    Choice {
        key: String,
        title: String,
        #[serde(default)]
        summary: Option<String>,
        options: Vec<SettingOption>,
        default: String,
    },
    Slider {
        key: String,
        title: String,
        #[serde(default)]
        summary: Option<String>,
        min: f32,
        max: f32,
        step: f32,
        default: f32,
    },
    Header {
        title: String,
        #[serde(default)]
        summary: Option<String>,
        #[serde(default)]
        key: String,
    },
}

/// Schema returned by a plugin for its declarative settings UI.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PluginSettingsSchema {
    #[serde(default)]
    pub items: Vec<SettingItem>,
}

/// Stored value for a plugin setting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SettingValue {
    Bool { value: bool },
    Str { value: String },
    Num { value: f64 },
}

/// Combined schema and values payload returned by `plugin.settings_schema`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PluginSettingsPayload {
    pub schema: PluginSettingsSchema,
    #[serde(default)]
    pub values: BTreeMap<String, SettingValue>,
}

/// Content type sent to reader plugins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginContentType {
    Manga,
    Webtoon,
    Novel,
}

impl PluginContentType {
    #[must_use]
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Manga => "manga",
            Self::Webtoon => "webtoon",
            Self::Novel => "novel",
        }
    }
}

/// Rectangle in normalized `0.0..=1.0` page coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl NormalizedRect {
    #[must_use]
    pub fn clamped(&self) -> Self {
        Self {
            left: self.left.clamp(0.0, 1.0),
            top: self.top.clamp(0.0, 1.0),
            right: self.right.clamp(0.0, 1.0),
            bottom: self.bottom.clamp(0.0, 1.0),
        }
    }
}

/// Slice reference into a plugin call's binary payload file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlobRef {
    pub offset: u64,
    pub length: usize,
    #[serde(default = "default_png_mime")]
    pub mime_type: String,
}

/// Text styling metadata for a rendered [`OverlayBox`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoxTextStyle {
    #[serde(default)]
    pub vertical: bool,
    #[serde(default = "default_one_f32")]
    pub font_scale: f32,
    #[serde(default)]
    pub text_color: Option<i32>,
    #[serde(default)]
    pub background_color: Option<i32>,
    #[serde(default = "default_true")]
    pub draw_text: bool,
}

impl Default for BoxTextStyle {
    fn default() -> Self {
        Self {
            vertical: false,
            font_scale: 1.0,
            text_color: None,
            background_color: None,
            draw_text: true,
        }
    }
}

/// Single detected/translated overlay box on a reader page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayBox {
    pub id: String,
    pub rect: NormalizedRect,
    pub original_text: String,
    #[serde(default)]
    pub translated_text: Option<String>,
    #[serde(default)]
    pub mask: Option<BlobRef>,
    #[serde(default)]
    pub patch: Option<BlobRef>,
    #[serde(default)]
    pub patch_rect: Option<NormalizedRect>,
    #[serde(default)]
    pub style: BoxTextStyle,
}

/// Result returned by a reader overlay plugin for a single page.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayResult {
    #[serde(default)]
    pub boxes: Vec<OverlayBox>,
    #[serde(default)]
    pub partial: bool,
}

/// Page context passed to reader plugins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginPageContext {
    pub content_type: PluginContentType,
    pub manga_id: i64,
    pub chapter_id: i64,
    pub source_id: i64,
    pub page_index: i32,
    #[serde(default)]
    pub page_count: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    #[serde(default)]
    pub image_width: i32,
    #[serde(default)]
    pub image_height: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_language: Option<String>,
    #[serde(default)]
    pub force_refresh: bool,
}

/// Reading session context passed to reader plugins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSessionContext {
    pub content_type: PluginContentType,
    pub manga_id: i64,
    pub chapter_id: i64,
    pub source_id: i64,
    pub manga_title: String,
    pub chapter_name: String,
    #[serde(default = "default_neg_one_f64")]
    pub chapter_number: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub incognito: bool,
}

/// Behavior kind for a plugin-contributed reader toolbar action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ReaderActionKind {
    #[default]
    Toggle,
    Button,
}

/// Action descriptor contributed by a plugin to the reader toolbar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReaderAction {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub kind: ReaderActionKind,
    #[serde(default)]
    pub initial_state: bool,
}

/// Rendering adjustments contributed by a reader plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReaderRenderConfig {
    #[serde(default)]
    pub invert_colors: bool,
    #[serde(default)]
    pub grayscale: bool,
    #[serde(default = "default_one_f32")]
    pub contrast: f32,
    #[serde(default)]
    pub brightness: f32,
    #[serde(default)]
    pub crop_borders: bool,
    #[serde(default)]
    pub custom_css: Option<String>,
}

impl Default for ReaderRenderConfig {
    fn default() -> Self {
        Self {
            invert_colors: false,
            grayscale: false,
            contrast: 1.0,
            brightness: 0.0,
            crop_borders: false,
            custom_css: None,
        }
    }
}

/// Metadata returned when a plugin transforms a page image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageTransformResult {
    #[serde(default = "default_png_mime")]
    pub mime_type: String,
}

/// Wrapper for nullable plugin contract return values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NullableWireResult<T> {
    #[serde(default = "default_none")]
    pub value: Option<T>,
}

const fn default_none<T>() -> Option<T> {
    None
}

/// Reading session lifecycle events emitted to interested plugins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ReadingSessionEvent {
    ChapterOpened {
        session: PluginSessionContext,
    },
    PageChanged {
        session: PluginSessionContext,
        #[serde(rename = "pageIndex")]
        page_index: i32,
        #[serde(rename = "pageCount")]
        page_count: i32,
    },
    ChapterClosed {
        session: PluginSessionContext,
    },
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

#[allow(dead_code)]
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

#[cfg(test)]
mod plugin_model_tests {
    use super::*;

    #[test]
    fn setting_item_and_value_round_trip() {
        let items = vec![
            SettingItem::Toggle {
                key: "enabled".into(),
                title: "Enabled".into(),
                summary: Some("Turn on".into()),
                default: true,
            },
            SettingItem::Text {
                key: "api_key".into(),
                title: "API Key".into(),
                summary: None,
                default: String::new(),
                secret: true,
            },
            SettingItem::Choice {
                key: "lang".into(),
                title: "Language".into(),
                summary: None,
                options: vec![SettingOption {
                    value: "en".into(),
                    label: "English".into(),
                }],
                default: "en".into(),
            },
            SettingItem::Slider {
                key: "scale".into(),
                title: "Scale".into(),
                summary: None,
                min: 0.5,
                max: 2.0,
                step: 0.1,
                default: 1.0,
            },
            SettingItem::Header {
                title: "General".into(),
                summary: None,
                key: String::new(),
            },
        ];
        let payload = PluginSettingsPayload {
            schema: PluginSettingsSchema { items },
            values: BTreeMap::from([
                ("enabled".into(), SettingValue::Bool { value: false }),
                (
                    "api_key".into(),
                    SettingValue::Str {
                        value: "secret".into(),
                    },
                ),
                ("scale".into(), SettingValue::Num { value: 1.5 }),
            ]),
        };
        let encoded = serde_json::to_string(&payload).expect("serialize settings");
        let decoded: PluginSettingsPayload =
            serde_json::from_str(&encoded).expect("deserialize settings");
        assert_eq!(decoded, payload);
    }

    #[test]
    fn overlay_result_round_trip_and_rect_clamp() {
        let rect = NormalizedRect {
            left: -0.1,
            top: 0.2,
            right: 1.4,
            bottom: 0.8,
        };
        assert_eq!(
            rect.clamped(),
            NormalizedRect {
                left: 0.0,
                top: 0.2,
                right: 1.0,
                bottom: 0.8,
            }
        );

        let raw = serde_json::json!({
            "boxes": [{
                "id": "b1",
                "rect": { "left": 0.1, "top": 0.2, "right": 0.5, "bottom": 0.6 },
                "originalText": "こんにちは",
                "translatedText": "Hello",
                "mask": { "offset": 0, "length": 128 },
                "style": {}
            }]
        });
        let res: OverlayResult = serde_json::from_value(raw).expect("parse overlay");
        assert_eq!(res.boxes.len(), 1);
        assert!(!res.partial);
        assert_eq!(res.boxes[0].style, BoxTextStyle::default());
        assert_eq!(
            res.boxes[0].mask.as_ref().map(|m| m.mime_type.as_str()),
            Some("image/png")
        );
        let back = serde_json::to_string(&res).expect("re-serialize overlay");
        let parsed: OverlayResult = serde_json::from_str(&back).expect("re-parse overlay");
        assert_eq!(parsed, res);

        let partial_raw = serde_json::json!({
            "boxes": [],
            "partial": true
        });
        let partial_res: OverlayResult =
            serde_json::from_value(partial_raw).expect("parse partial overlay");
        assert!(partial_res.partial);
        let partial_back = serde_json::to_string(&partial_res).expect("re-serialize partial");
        let partial_parsed: OverlayResult =
            serde_json::from_str(&partial_back).expect("re-parse partial");
        assert_eq!(partial_parsed, partial_res);
    }

    #[test]
    fn reader_action_uses_uppercase_kind() {
        let toggle = ReaderAction {
            id: "overlay".into(),
            title: "Overlay".into(),
            icon: Some("eye".into()),
            kind: ReaderActionKind::Toggle,
            initial_state: true,
        };
        let v = serde_json::to_value(&toggle).expect("serialize action");
        assert_eq!(v["kind"], "TOGGLE");

        let btn: ReaderAction = serde_json::from_value(serde_json::json!({
            "id": "refresh",
            "title": "Refresh",
            "kind": "BUTTON"
        }))
        .expect("parse button");
        assert_eq!(btn.kind, ReaderActionKind::Button);
    }

    #[test]
    fn reading_session_event_wire_format() {
        let session = PluginSessionContext {
            content_type: PluginContentType::Manga,
            manga_id: 1,
            chapter_id: 2,
            source_id: 3,
            manga_title: "Test".into(),
            chapter_name: "Ch. 1".into(),
            chapter_number: 1.0,
            cover_url: None,
            incognito: false,
        };
        let event = ReadingSessionEvent::PageChanged {
            session,
            page_index: 4,
            page_count: 20,
        };
        let v = serde_json::to_value(&event).expect("serialize event");
        assert_eq!(v["type"], "page_changed");
        assert_eq!(v["pageIndex"], 4);
        assert_eq!(v["pageCount"], 20);
        let back: ReadingSessionEvent = serde_json::from_value(v).expect("parse event");
        assert_eq!(back, event);
    }

    #[test]
    fn plugin_info_helpers_and_round_trip() {
        let raw = serde_json::json!({
            "packageName": "rie_zel.komakit.plugin.sample",
            "id": "sample",
            "name": "Sample",
            "capabilities": ["reader_overlay"],
            "contentTypes": ["manga", "webtoon"],
            "platforms": ["desktop"],
            "enabled": true
        });
        let info: PluginInfo = serde_json::from_value(raw).expect("parse plugin info");
        assert!(info.has_capability("reader_overlay"));
        assert!(!info.has_capability("tts"));
        assert!(info.supports_desktop());
        assert!(info.supports_content_type("manga"));
        assert!(!info.supports_content_type("novel"));
    }

    #[test]
    fn reader_background_helpers_and_serde() {
        for (idx, (bg, expected_json, expected_css)) in [
            (ReaderBackground::Dark, "\"DARK\"", None),
            (
                ReaderBackground::Black,
                "\"BLACK\"",
                Some("reader-bg-black"),
            ),
            (ReaderBackground::Gray, "\"GRAY\"", Some("reader-bg-gray")),
            (
                ReaderBackground::White,
                "\"WHITE\"",
                Some("reader-bg-white"),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                serde_json::to_string(&bg).expect("serialize background"),
                expected_json
            );
            let parsed: ReaderBackground =
                serde_json::from_str(expected_json).expect("deserialize background");
            assert_eq!(parsed, bg);
            assert_eq!(bg.to_index(), idx);
            assert_eq!(ReaderBackground::from_index(idx), bg);
            assert_eq!(bg.css_class(), expected_css);
        }
        assert_eq!(ReaderBackground::from_index(99), ReaderBackground::Dark);
    }

    #[test]
    fn webtoon_side_padding_helpers() {
        for (idx, pct) in WEBTOON_SIDE_PADDING_OPTIONS.into_iter().enumerate() {
            assert_eq!(webtoon_side_padding_index(pct), idx);
            assert_eq!(webtoon_side_padding_from_index(idx), pct);
        }
        assert_eq!(webtoon_side_padding_index(2), 0);
        assert_eq!(webtoon_side_padding_index(3), 1);
        assert_eq!(webtoon_side_padding_index(7), 1);
        assert_eq!(webtoon_side_padding_index(8), 2);
        assert_eq!(webtoon_side_padding_index(255), 5);
        assert_eq!(webtoon_side_padding_from_index(99), 25);
    }

    #[test]
    fn source_pref_item_serde_multi_select_and_info() {
        let multi: SourcePrefItem = serde_json::from_str(
            r#"{
                "key": "langs",
                "type": "MULTI_SELECT",
                "title": "Languages",
                "summary": "Pick languages",
                "enabled": true,
                "stringSet": ["en", "ja"],
                "entries": ["English", "Japanese", "French"],
                "entryValues": ["en", "ja", "fr"]
            }"#,
        )
        .expect("deserialize multi select");
        assert_eq!(multi.kind, "MULTI_SELECT");
        assert_eq!(multi.string_set, vec!["en", "ja"]);
        assert_eq!(multi.entries, vec!["English", "Japanese", "French"]);
        assert_eq!(multi.entry_values, vec!["en", "ja", "fr"]);
        assert!(!multi.clickable);

        let info_click: SourcePrefItem = serde_json::from_str(
            r#"{
                "key": "clear",
                "type": "INFO",
                "title": "Clear cookies",
                "clickable": true
            }"#,
        )
        .expect("deserialize clickable info");
        assert_eq!(info_click.kind, "INFO");
        assert!(info_click.enabled);
        assert!(info_click.clickable);

        let info_plain: SourcePrefItem = serde_json::from_str(
            r#"{
                "key": "note",
                "type": "INFO",
                "title": "Note"
            }"#,
        )
        .expect("deserialize plain info");
        assert!(!info_plain.clickable);
    }

    #[test]
    fn disabled_sources_defaults_empty_and_round_trips() {
        let empty: AppStateData = serde_json::from_str("{}").expect("deserialize empty state");
        assert!(empty.disabled_sources.is_empty());

        let mut state = AppStateData::default();
        state.disabled_sources.insert("src-1".to_owned());
        state.disabled_sources.insert("src-2".to_owned());
        let json = serde_json::to_string(&state).expect("serialize state");
        let parsed: AppStateData = serde_json::from_str(&json).expect("deserialize state");
        assert_eq!(parsed.disabled_sources, state.disabled_sources);
    }

    #[test]
    fn language_display_name_maps_common_and_fallback() {
        assert_eq!(language_display_name("en"), "English");
        assert_eq!(language_display_name("ja"), "Japanese");
        assert_eq!(language_display_name("pt-BR"), "Português (Brasil)");
        assert_eq!(language_display_name("zh-Hans"), "中文 (简体)");
        assert_eq!(language_display_name("all"), "Multi / All");
        assert_eq!(language_display_name("other"), "Other");
        assert_eq!(language_display_name("xx"), "XX");
    }
}
