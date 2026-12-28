//! Atomic JSON persistence for KomaKit GTK state (`~/.komakit-desktop/gtk-state.json`).

use crate::model::{
    AppStateData, Category, ChapterItem, DownloadStatus, ExtensionRepo, MangaChapterStats,
    MangaItem, MangaReaderOverrides, ReaderMode, ReaderScale, ReadingDirection, ReadingProgress,
    RecentUpdateEntry, RepoExtensionEntry,
};
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Current unix timestamp in milliseconds.
#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Returns `~/.komakit-desktop` (or `%APPDATA%\KomaKit` on Windows).
#[must_use]
pub fn default_home_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(app_data) = std::env::var_os("APPDATA") {
            return PathBuf::from(app_data).join("KomaKit");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".komakit-desktop");
    }
    PathBuf::from(".komakit-desktop")
}

/// Persistent store backed by a single atomic JSON file owned by the Rust UI.
#[derive(Debug, Clone)]
pub struct StateStore {
    state_path: PathBuf,
    /// Set when a damaged state file could not be preserved, so it must not be overwritten.
    read_only: Arc<AtomicBool>,
}

/// What [`StateStore::load`] had to do about a damaged state file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recovery {
    RestoredFromBackup,
    StartedFresh {
        kept_as: String,
    },
    /// The damaged file could be neither renamed nor copied; saving is disabled.
    NotPreserved,
}

impl fmt::Display for Recovery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RestoredFromBackup => f.write_str("State file was damaged, restored from backup"),
            Self::StartedFresh { kept_as } => write!(
                f,
                "State file was damaged, started fresh; the damaged file was kept as {kept_as}"
            ),
            Self::NotPreserved => f.write_str(
                "State file is damaged and could not be copied aside; changes will not be saved",
            ),
        }
    }
}

enum ReadState {
    Good(Box<AppStateData>, Vec<u8>),
    Missing,
    Damaged,
}

fn read_state(path: &Path) -> ReadState {
    let raw = match fs::read(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return ReadState::Missing,
        Err(err) => {
            tracing::error!("reading {}: {err}", path.display());
            return ReadState::Damaged;
        }
    };
    match serde_json::from_slice(&raw) {
        Ok(data) => ReadState::Good(Box::new(data), raw),
        Err(err) => {
            tracing::error!("parsing {}: {err}", path.display());
            ReadState::Damaged
        }
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Moves a damaged file out of the way (copying if it can't be renamed) and returns its new name.
fn set_aside(path: &Path) -> io::Result<String> {
    let target = with_suffix(path, &format!(".corrupt-{}", now_ms()));
    if let Err(err) = fs::rename(path, &target) {
        tracing::warn!("renaming {}: {err}; copying instead", path.display());
        fs::copy(path, &target)?;
    }
    Ok(target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default())
}

/// Replaces `path` durably: temp file, fsync, rename.
fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = with_suffix(path, ".tmp");
    let mut file = fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&tmp, path)
}

impl StateStore {
    #[must_use]
    pub fn new(home_dir: &Path) -> Self {
        Self {
            state_path: home_dir.join("gtk-state.json"),
            read_only: Arc::default(),
        }
    }

    /// Directory containing the state file and related app data (e.g. custom covers).
    #[must_use]
    pub fn home_dir(&self) -> &Path {
        self.state_path.parent().unwrap_or_else(|| Path::new("."))
    }

    /// Reads the state, falling back to the last good backup if the file is damaged. A damaged
    /// file is kept under a `.corrupt-<unix ms>` name.
    #[must_use]
    pub fn load(&self) -> (AppStateData, Option<Recovery>) {
        let backup = with_suffix(&self.state_path, ".bak");
        match read_state(&self.state_path) {
            ReadState::Good(data, raw) => {
                if let Err(err) = write_synced(&backup, &raw) {
                    tracing::warn!("refreshing {}: {err}", backup.display());
                }
                (seed_defaults(*data), None)
            }
            ReadState::Missing => (seed_defaults(AppStateData::default()), None),
            ReadState::Damaged => {
                let kept = set_aside(&self.state_path);
                let restored = match read_state(&backup) {
                    ReadState::Good(data, raw) => Some((*data, raw)),
                    ReadState::Missing => None,
                    ReadState::Damaged => {
                        if let Err(err) = set_aside(&backup) {
                            tracing::error!("preserving {}: {err}", backup.display());
                        }
                        None
                    }
                };
                let recovery = match &kept {
                    Err(err) => {
                        tracing::error!("preserving {}: {err}", self.state_path.display());
                        self.read_only.store(true, Ordering::Release);
                        Recovery::NotPreserved
                    }
                    Ok(_) if restored.is_some() => Recovery::RestoredFromBackup,
                    Ok(name) => Recovery::StartedFresh {
                        kept_as: name.clone(),
                    },
                };
                let data = match restored {
                    Some((data, raw)) => {
                        // Put the main file back now: if nothing gets saved this session, the
                        // next start would otherwise see no state and later overwrite the backup.
                        if kept.is_ok()
                            && let Err(err) = write_synced(&self.state_path, &raw)
                        {
                            tracing::error!("restoring {}: {err}", self.state_path.display());
                        }
                        data
                    }
                    None => AppStateData::default(),
                };
                (seed_defaults(data), Some(recovery))
            }
        }
    }

    /// Writes state atomically via temp file + rename.
    ///
    /// # Errors
    /// Returns an error if creating the directory, serializing JSON, or writing fails.
    pub fn save(&self, data: &AppStateData) -> Result<()> {
        if self.read_only.load(Ordering::Acquire) {
            bail!("the damaged state file could not be preserved, not overwriting it");
        }
        if let Some(parent) = self.state_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("creating state dir {}", parent.display()))?;
        }
        let encoded = serde_json::to_string_pretty(data).context("serializing gtk-state.json")?;
        let tmp = self.state_path.with_extension("json.tmp");
        fs::write(&tmp, encoded).with_context(|| format!("writing {}", tmp.display()))?;
        fs::rename(&tmp, &self.state_path).with_context(|| {
            format!(
                "renaming {} -> {}",
                tmp.display(),
                self.state_path.display()
            )
        })?;
        Ok(())
    }
}

fn seed_defaults(mut data: AppStateData) -> AppStateData {
    if data.next_category_id == 0 {
        let max_id = data.categories.iter().map(|c| c.id).max().unwrap_or(0);
        data.next_category_id = max_id + 1;
    }
    if data.prefs.spike_apks_dir.is_none()
        && let Some(home) = std::env::var_os("HOME")
    {
        let candidate =
            PathBuf::from(home).join("Projects/docker-storage/KomaKit/desktop-spike/apks");
        if candidate.is_dir() {
            data.prefs.spike_apks_dir = Some(candidate.display().to_string());
        }
    }
    data
}

// Pure state mutation helpers (keep tests easy and UI handlers concise).

pub fn add_category(data: &mut AppStateData, name: &str) -> Option<Category> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if data
        .categories
        .iter()
        .any(|c| c.name.eq_ignore_ascii_case(trimmed))
    {
        return None;
    }
    let id = data.next_category_id.max(1);
    data.next_category_id = id + 1;
    let order = data.categories.len() as u32;
    let cat = Category {
        id,
        name: trimmed.to_owned(),
        order,
    };
    data.categories.push(cat.clone());
    normalize_category_order(data);
    Some(cat)
}

pub fn rename_category(data: &mut AppStateData, id: u64, new_name: &str) -> bool {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(cat) = data.categories.iter_mut().find(|c| c.id == id) {
        cat.name = trimmed.to_owned();
        return true;
    }
    false
}

/// Category ID representing uncategorized library items for plugin auto-enable rules.
pub const UNCATEGORIZED_CATEGORY_ID: &str = "0";

pub fn delete_category(data: &mut AppStateData, id: u64) {
    data.categories.retain(|c| c.id != id);
    for manga in &mut data.library {
        manga.category_ids.retain(|cid| *cid != id);
    }
    let id_str = id.to_string();
    for allowed in data.plugin_auto_enable_categories.values_mut() {
        allowed.remove(&id_str);
    }
    data.plugin_auto_enable_categories
        .retain(|_, allowed| !allowed.is_empty());
    if data.prefs.default_category_id == Some(id) {
        data.prefs.default_category_id = None;
    }
    normalize_category_order(data);
}

fn is_valid_auto_enable_category_id(data: &AppStateData, id: &str) -> bool {
    id == UNCATEGORIZED_CATEGORY_ID || data.categories.iter().any(|c| c.id.to_string() == id)
}

/// Returns stored auto-enable category IDs for `plugin_key`, pruned to valid IDs.
#[must_use]
pub fn plugin_auto_enable_category_ids(data: &AppStateData, plugin_key: &str) -> BTreeSet<String> {
    data.plugin_auto_enable_categories
        .get(plugin_key)
        .map(|set| {
            set.iter()
                .filter(|id| is_valid_auto_enable_category_id(data, id))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Sets auto-enable category IDs for `plugin_key`, removing stale IDs and empty entries.
pub fn set_plugin_auto_enable_categories(
    data: &mut AppStateData,
    plugin_key: &str,
    ids: BTreeSet<String>,
) {
    let filtered: BTreeSet<String> = ids
        .into_iter()
        .filter(|id| is_valid_auto_enable_category_id(data, id))
        .collect();
    if filtered.is_empty() {
        data.plugin_auto_enable_categories.remove(plugin_key);
    } else {
        data.plugin_auto_enable_categories
            .insert(plugin_key.to_owned(), filtered);
    }
}

/// Returns whether a plugin should auto-enable in the reader for a title's categories.
/// An empty stored selection means auto-enable in all categories.
#[must_use]
pub fn should_plugin_auto_enable(
    data: &AppStateData,
    plugin_key: &str,
    manga_category_ids: &[u64],
) -> bool {
    let allowed = plugin_auto_enable_category_ids(data, plugin_key);
    if allowed.is_empty() {
        return true;
    }
    if manga_category_ids.is_empty() {
        allowed.contains(UNCATEGORIZED_CATEGORY_ID)
    } else {
        manga_category_ids
            .iter()
            .any(|id| allowed.contains(&id.to_string()))
    }
}

pub fn move_category(data: &mut AppStateData, id: u64, delta: isize) {
    let Some(idx) = data.categories.iter().position(|c| c.id == id) else {
        return;
    };
    let target = idx as isize + delta;
    if target < 0 || target >= data.categories.len() as isize {
        return;
    }
    data.categories.swap(idx, target as usize);
    normalize_category_order(data);
}

fn normalize_category_order(data: &mut AppStateData) {
    for (idx, cat) in data.categories.iter_mut().enumerate() {
        cat.order = idx as u32;
    }
}

pub fn upsert_library_manga(data: &mut AppStateData, mut item: MangaItem) {
    let key = item.key();
    if let Some(existing) = data.library.iter().find(|m| m.key() == key) {
        if item.category_ids.is_empty() {
            item.category_ids = existing.category_ids.clone();
        }
        item.added_at_ms = existing.added_at_ms;
        data.library.retain(|m| m.key() != key);
    } else {
        item.added_at_ms = now_ms();
        if item.category_ids.is_empty()
            && let Some(default_cat) = data.prefs.default_category_id
        {
            item.category_ids.push(default_cat);
        }
    }
    data.library.insert(0, item);
}

pub fn remove_library_manga(data: &mut AppStateData, key: &str) {
    let prefix = format!("{key}::");
    data.library.retain(|m| m.key() != key);
    data.progress.retain(|k, _| !k.starts_with(&prefix));
    data.chapter_stats.remove(key);
    data.bookmarked_chapters.retain(|k| !k.starts_with(&prefix));
    data.reader_overrides.remove(key);
    remove_custom_cover(data, key);
    data.recent_updates.retain(|u| u.manga_key != key);
}

const MAX_RECENT_UPDATES: usize = 200;
const CHAPTER_NUM_EPS: f64 = 1e-4;

/// Updates cached chapter metadata for `manga_key` and returns newly discovered chapters.
///
/// Returns an empty `Vec` on the first fetch (when no prior stats existed) so initial loads
/// do not report the entire catalog as new.
pub fn update_chapter_stats(
    data: &mut AppStateData,
    manga_key: &str,
    chapters: &[ChapterItem],
) -> Vec<ChapterItem> {
    let prev = data.chapter_stats.get(manga_key);
    let (new_chapters, prev_latest_upload_ms) = if let Some(existing) = prev {
        let seen: BTreeSet<&str> = existing.chapter_urls.iter().map(String::as_str).collect();
        let added = chapters
            .iter()
            .filter(|ch| !seen.contains(ch.url.as_str()))
            .cloned()
            .collect();
        (added, existing.latest_upload_ms)
    } else {
        (Vec::new(), 0)
    };

    let latest_upload_ms = chapters
        .iter()
        .filter_map(|c| (c.date_upload > 0).then_some(c.date_upload as u64))
        .max()
        .unwrap_or(prev_latest_upload_ms);

    let stats = MangaChapterStats {
        chapter_urls: chapters.iter().map(|c| c.url.clone()).collect(),
        latest_upload_ms,
        updated_at_ms: now_ms(),
    };
    data.chapter_stats.insert(manga_key.to_owned(), stats);
    new_chapters
}

/// Number of cached chapters for `manga_key` that are not marked completed.
#[must_use]
pub fn unread_count(data: &AppStateData, manga_key: &str) -> usize {
    let Some(stats) = data.chapter_stats.get(manga_key) else {
        return 0;
    };
    stats
        .chapter_urls
        .iter()
        .filter(|url| {
            !data
                .progress
                .get(&ReadingProgress::key(manga_key, url))
                .is_some_and(|p| p.completed)
        })
        .count()
}

/// Number of completed offline chapter downloads for `manga_key`.
#[must_use]
pub fn downloaded_count(data: &AppStateData, manga_key: &str) -> usize {
    data.downloads
        .iter()
        .filter(|d| d.manga_key == manga_key && d.status == DownloadStatus::Done)
        .count()
}

#[must_use]
pub fn is_chapter_bookmarked(data: &AppStateData, manga_key: &str, chapter_url: &str) -> bool {
    data.bookmarked_chapters
        .contains(&ReadingProgress::key(manga_key, chapter_url))
}

/// Toggles a chapter bookmark and returns its new state (`true` if now bookmarked).
pub fn toggle_chapter_bookmark(
    data: &mut AppStateData,
    manga_key: &str,
    chapter_url: &str,
) -> bool {
    let key = ReadingProgress::key(manga_key, chapter_url);
    if data.bookmarked_chapters.remove(&key) {
        false
    } else {
        data.bookmarked_chapters.insert(key);
        true
    }
}

/// Marks a single chapter as read or unread.
pub fn set_chapter_read(
    data: &mut AppStateData,
    manga: &MangaItem,
    chapter: &ChapterItem,
    read: bool,
) {
    let manga_key = manga.key();
    let key = ReadingProgress::key(&manga_key, &chapter.url);
    if read {
        let now = now_ms();
        let entry = data.progress.entry(key).or_insert_with(|| ReadingProgress {
            manga_key,
            chapter_url: chapter.url.clone(),
            chapter_name: chapter.name.clone(),
            page_index: 0,
            page_count: 0,
            completed: true,
            updated_at_ms: now,
            manga_snapshot: Some(manga.clone()),
            chapter_memo: chapter.memo.clone(),
        });
        entry.completed = true;
        entry.updated_at_ms = now;
        if entry.manga_snapshot.is_none() {
            entry.manga_snapshot = Some(manga.clone());
        }
        if entry.chapter_memo.is_none() {
            entry.chapter_memo = chapter.memo.clone();
        }
    } else {
        data.progress.remove(&key);
    }
}

/// Marks a slice of chapters as read or unread.
pub fn mark_chapters_read(
    data: &mut AppStateData,
    manga: &MangaItem,
    chapters: &[ChapterItem],
    read: bool,
) {
    for chapter in chapters {
        set_chapter_read(data, manga, chapter, read);
    }
}

/// Effective reader settings for `manga_key`, falling back to global preferences.
#[must_use]
pub fn effective_reader_prefs(
    data: &AppStateData,
    manga_key: &str,
) -> (ReaderMode, ReadingDirection, ReaderScale) {
    let ov = data.reader_overrides.get(manga_key);
    (
        ov.and_then(|o| o.mode).unwrap_or(data.prefs.reader_mode),
        ov.and_then(|o| o.direction)
            .unwrap_or(data.prefs.reading_direction),
        ov.and_then(|o| o.scale).unwrap_or(data.prefs.reader_scale),
    )
}

/// Stores per-manga reader overrides, removing the entry when all overrides are empty.
pub fn set_reader_overrides(
    data: &mut AppStateData,
    manga_key: &str,
    overrides: MangaReaderOverrides,
) {
    if overrides.is_empty() {
        data.reader_overrides.remove(manga_key);
    } else {
        data.reader_overrides
            .insert(manga_key.to_owned(), overrides);
    }
}

/// Copies `source_file` into `<home_dir>/custom-covers/` and records it for `manga_key`.
///
/// # Errors
/// Returns an error if `source_file` does not exist or creating/copying the file fails.
pub fn install_custom_cover(
    home_dir: &Path,
    data: &mut AppStateData,
    manga_key: &str,
    source_file: &Path,
) -> Result<PathBuf> {
    if !source_file.is_file() {
        bail!("custom cover file not found: {}", source_file.display());
    }
    let covers_dir = home_dir.join("custom-covers");
    fs::create_dir_all(&covers_dir)
        .with_context(|| format!("creating custom covers dir {}", covers_dir.display()))?;

    let mut hasher = DefaultHasher::new();
    manga_key.hash(&mut hasher);
    let hash = hasher.finish();
    let ext = source_file
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| "img".to_owned());
    let dest = covers_dir.join(format!("{hash:016x}.{ext}"));

    fs::copy(source_file, &dest).with_context(|| {
        format!(
            "copying custom cover {} -> {}",
            source_file.display(),
            dest.display()
        )
    })?;

    if let Some(old_path) = data
        .custom_covers
        .insert(manga_key.to_owned(), dest.to_string_lossy().into_owned())
        && Path::new(&old_path) != dest.as_path()
    {
        let _ = fs::remove_file(old_path);
    }
    Ok(dest)
}

/// Removes the custom cover entry for `manga_key` and best-effort deletes the file.
pub fn remove_custom_cover(data: &mut AppStateData, manga_key: &str) {
    if let Some(path) = data.custom_covers.remove(manga_key) {
        let _ = fs::remove_file(path);
    }
}

/// Prepends newly discovered chapters to `recent_updates`, deduplicating and capping length.
pub fn record_recent_updates(
    data: &mut AppStateData,
    manga: &MangaItem,
    new_chapters: &[ChapterItem],
) {
    if new_chapters.is_empty() {
        return;
    }
    let manga_key = manga.key();
    let new_urls: BTreeSet<&str> = new_chapters.iter().map(|c| c.url.as_str()).collect();
    data.recent_updates
        .retain(|u| !(u.manga_key == manga_key && new_urls.contains(u.chapter.url.as_str())));

    let found_at_ms = now_ms();
    let mut entries: Vec<RecentUpdateEntry> = new_chapters
        .iter()
        .map(|ch| RecentUpdateEntry {
            manga_key: manga_key.clone(),
            manga_title: manga.title.clone(),
            source_name: manga.source_name.clone(),
            chapter: ch.clone(),
            found_at_ms,
        })
        .collect();
    entries.append(&mut data.recent_updates);
    entries.truncate(MAX_RECENT_UPDATES);
    data.recent_updates = entries;
}

/// Summary of state transferred when migrating a library entry to another source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MigrationSummary {
    pub transferred_read: usize,
    pub transferred_bookmarks: usize,
    pub transferred_categories: usize,
}

/// Migrates categories, overrides, custom cover, read progress, and bookmarks to `new_manga`.
pub fn migrate_library_manga(
    data: &mut AppStateData,
    old_manga_key: &str,
    old_chapters: &[ChapterItem],
    mut new_manga: MangaItem,
    new_chapters: &[ChapterItem],
    keep_old: bool,
) -> MigrationSummary {
    let old_categories = data
        .library
        .iter()
        .find(|m| m.key() == old_manga_key)
        .map(|m| m.category_ids.clone())
        .unwrap_or_default();
    let transferred_categories = old_categories.len();
    if !old_categories.is_empty() {
        new_manga.category_ids = old_categories;
    }
    let new_key = new_manga.key();
    let new_manga_ref = new_manga.clone();
    upsert_library_manga(data, new_manga);

    let old_overrides = if keep_old {
        data.reader_overrides.get(old_manga_key).cloned()
    } else {
        data.reader_overrides.remove(old_manga_key)
    };
    if let Some(ov) = old_overrides {
        data.reader_overrides.insert(new_key.clone(), ov);
    }

    let old_cover = if keep_old {
        data.custom_covers.get(old_manga_key).cloned()
    } else {
        data.custom_covers.remove(old_manga_key)
    };
    if let Some(path) = old_cover {
        data.custom_covers.insert(new_key.clone(), path);
    }

    let read_nums: Vec<f64> = old_chapters
        .iter()
        .filter(|ch| ch.chapter_number >= 0.0)
        .filter(|ch| {
            data.progress
                .get(&ReadingProgress::key(old_manga_key, &ch.url))
                .is_some_and(|p| p.completed)
        })
        .map(|ch| ch.chapter_number)
        .collect();
    let max_read_num = read_nums.iter().copied().reduce(f64::max);

    let mut transferred_read = 0;
    for new_ch in new_chapters {
        if new_ch.chapter_number < 0.0 {
            continue;
        }
        let exact_match = read_nums
            .iter()
            .any(|old_num| (new_ch.chapter_number - old_num).abs() < CHAPTER_NUM_EPS);
        let below_max =
            max_read_num.is_some_and(|max| new_ch.chapter_number <= max + CHAPTER_NUM_EPS);
        if exact_match || below_max {
            set_chapter_read(data, &new_manga_ref, new_ch, true);
            transferred_read += 1;
        }
    }

    let bookmark_nums: Vec<f64> = old_chapters
        .iter()
        .filter(|ch| ch.chapter_number >= 0.0)
        .filter(|ch| is_chapter_bookmarked(data, old_manga_key, &ch.url))
        .map(|ch| ch.chapter_number)
        .collect();

    let mut transferred_bookmarks = 0;
    for new_ch in new_chapters {
        if new_ch.chapter_number >= 0.0
            && bookmark_nums
                .iter()
                .any(|old_num| (new_ch.chapter_number - old_num).abs() < CHAPTER_NUM_EPS)
        {
            data.bookmarked_chapters
                .insert(ReadingProgress::key(&new_key, &new_ch.url));
            transferred_bookmarks += 1;
        }
    }

    let _ = update_chapter_stats(data, &new_key, new_chapters);

    if !keep_old {
        remove_library_manga(data, old_manga_key);
    }

    MigrationSummary {
        transferred_read,
        transferred_bookmarks,
        transferred_categories,
    }
}

/// Page to reopen a chapter at: the last one read, or the start if it is unread or finished.
#[must_use]
pub fn resume_page(data: &AppStateData, manga_key: &str, chapter_url: &str) -> usize {
    data.progress
        .get(&ReadingProgress::key(manga_key, chapter_url))
        .filter(|p| !p.completed)
        .map_or(0, |p| p.page_index)
}

pub fn save_progress(data: &mut AppStateData, progress: ReadingProgress) {
    let key = ReadingProgress::key(&progress.manga_key, &progress.chapter_url);
    data.progress.insert(key, progress);
}

pub fn add_or_update_repo(
    data: &mut AppStateData,
    repo: ExtensionRepo,
    entries: Vec<RepoExtensionEntry>,
) {
    data.repos.retain(|r| r.index_url != repo.index_url);
    data.repo_cache.insert(repo.index_url.clone(), entries);
    data.repos.push(repo);
    data.repos.sort_by_key(|a| a.name.to_lowercase());
}

pub fn remove_repo(data: &mut AppStateData, index_url: &str) {
    data.repos.retain(|r| r.index_url != index_url);
    data.repo_cache.remove(index_url);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_crud_and_cleanup() {
        let mut data = AppStateData::default();
        let a = add_category(&mut data, "Reading").expect("adds Reading");
        let b = add_category(&mut data, "Favorites").expect("adds Favorites");
        assert!(
            add_category(&mut data, "reading").is_none(),
            "case-insensitive dedupe"
        );
        data.prefs.default_category_id = Some(a.id);

        move_category(&mut data, b.id, -1);
        assert_eq!(data.categories[0].id, b.id);
        assert_eq!(data.categories[0].order, 0);

        assert!(rename_category(&mut data, a.id, "Active"));
        assert_eq!(data.categories[1].name, "Active");

        data.library.push(MangaItem {
            package_name: "en.test".into(),
            source_id: "1".into(),
            source_name: "Test".into(),
            url: "/m/1".into(),
            title: "Manga".into(),
            thumbnail_url: None,
            author: None,
            artist: None,
            description: None,
            genre: None,
            status: 1,
            category_ids: vec![a.id, b.id],
            added_at_ms: 1,
            memo: None,
        });

        delete_category(&mut data, a.id);
        assert_eq!(data.prefs.default_category_id, None);
        assert_eq!(data.library[0].category_ids, vec![b.id]);
    }

    /// A store in a fresh temp directory, removed on drop.
    struct TempHome(PathBuf);

    impl TempHome {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "komakit-store-{name}-{}-{}",
                std::process::id(),
                now_ms()
            ));
            fs::create_dir_all(&dir).expect("temp dir");
            Self(dir)
        }

        fn write(&self, file: &str, bytes: &[u8]) {
            fs::write(self.0.join(file), bytes).expect("write");
        }

        fn read(&self, file: &str) -> Vec<u8> {
            fs::read(self.0.join(file)).expect("read")
        }

        fn corrupt_copies(&self, of: &str) -> Vec<Vec<u8>> {
            let prefix = format!("{of}.corrupt-");
            fs::read_dir(&self.0)
                .expect("read dir")
                .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with(&prefix))
                .map(|n| self.read(&n))
                .collect()
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const MAIN: &str = "gtk-state.json";
    const BAK: &str = "gtk-state.json.bak";
    const GOOD: &[u8] = br#"{"trusted_packages":["en.kept"]}"#;

    #[test]
    fn normal_load_refreshes_the_backup() {
        let home = TempHome::new("normal");
        home.write(MAIN, GOOD);
        home.write(BAK, b"{}");
        let (data, recovery) = StateStore::new(&home.0).load();
        assert_eq!(recovery, None);
        assert!(data.trusted_packages.contains("en.kept"));
        assert_eq!(home.read(BAK), GOOD);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let home = TempHome::new("missing");
        let (data, recovery) = StateStore::new(&home.0).load();
        assert_eq!(recovery, None);
        assert!(data.trusted_packages.is_empty());
    }

    #[test]
    fn damaged_file_is_restored_from_backup() {
        for (name, damaged) in [("corrupt", &b"{\"libr"[..]), ("empty", &b""[..])] {
            let home = TempHome::new(name);
            home.write(MAIN, damaged);
            home.write(BAK, GOOD);
            let store = StateStore::new(&home.0);
            let (data, recovery) = store.load();
            assert_eq!(recovery, Some(Recovery::RestoredFromBackup), "{name}");
            assert!(data.trusted_packages.contains("en.kept"), "{name}");
            assert_eq!(home.corrupt_copies(MAIN), vec![damaged.to_vec()], "{name}");
            // Restored even if the session never saves.
            assert_eq!(store.load().1, None, "{name}");
            assert_eq!(home.read(BAK), GOOD, "{name}");
        }
    }

    #[test]
    fn both_damaged_starts_fresh_and_keeps_the_bytes() {
        let home = TempHome::new("both");
        home.write(MAIN, b"not json");
        home.write(BAK, b"also not json");
        let (data, recovery) = StateStore::new(&home.0).load();
        assert!(data.trusted_packages.is_empty());
        let Some(Recovery::StartedFresh { kept_as }) = recovery else {
            panic!("unexpected {recovery:?}");
        };
        assert_eq!(home.read(&kept_as), b"not json");
        assert_eq!(home.corrupt_copies(BAK), vec![b"also not json".to_vec()]);
    }

    #[test]
    fn plugin_auto_enable_category_rules_and_pruning() {
        let mut data = AppStateData::default();
        let a = add_category(&mut data, "Manga").expect("adds Manga");
        let b = add_category(&mut data, "Raw").expect("adds Raw");
        let key = "rie_zel.komakit.plugin.ocr";

        // Empty selection means enabled everywhere.
        assert!(should_plugin_auto_enable(&data, key, &[]));
        assert!(should_plugin_auto_enable(&data, key, &[a.id]));

        // Stale IDs are filtered out on set.
        set_plugin_auto_enable_categories(
            &mut data,
            key,
            BTreeSet::from([
                UNCATEGORIZED_CATEGORY_ID.to_owned(),
                b.id.to_string(),
                "999".to_owned(),
            ]),
        );
        assert_eq!(
            plugin_auto_enable_category_ids(&data, key),
            BTreeSet::from([UNCATEGORIZED_CATEGORY_ID.to_owned(), b.id.to_string()])
        );
        assert!(should_plugin_auto_enable(&data, key, &[]));
        assert!(should_plugin_auto_enable(&data, key, &[b.id]));
        assert!(!should_plugin_auto_enable(&data, key, &[a.id]));

        // Raw stale entry in map is pruned on read.
        data.plugin_auto_enable_categories
            .insert("other".into(), BTreeSet::from(["777".to_owned()]));
        assert!(plugin_auto_enable_category_ids(&data, "other").is_empty());

        // delete_category prunes the removed ID from plugin sets and drops empty map entries.
        delete_category(&mut data, b.id);
        assert_eq!(
            plugin_auto_enable_category_ids(&data, key),
            BTreeSet::from([UNCATEGORIZED_CATEGORY_ID.to_owned()])
        );
        set_plugin_auto_enable_categories(&mut data, key, BTreeSet::from([a.id.to_string()]));
        delete_category(&mut data, a.id);
        assert!(!data.plugin_auto_enable_categories.contains_key(key));
    }

    fn sample_manga(pkg: &str, url: &str, title: &str) -> MangaItem {
        MangaItem {
            package_name: pkg.into(),
            source_id: "1".into(),
            source_name: format!("Src {pkg}"),
            url: url.into(),
            title: title.into(),
            thumbnail_url: None,
            author: None,
            artist: None,
            description: None,
            genre: None,
            status: 1,
            category_ids: Vec::new(),
            added_at_ms: 1,
            memo: None,
        }
    }

    fn sample_chapter(url: &str, name: &str, num: f64, date_upload: i64) -> ChapterItem {
        ChapterItem {
            url: url.into(),
            name: name.into(),
            date_upload,
            chapter_number: num,
            scanlator: None,
            memo: None,
        }
    }

    #[test]
    fn chapter_stats_unread_and_downloaded_counts() {
        let mut data = AppStateData::default();
        let manga = sample_manga("en.a", "/m/1", "Alpha");
        let key = manga.key();
        let ch1 = sample_chapter("/c/1", "Ch 1", 1.0, 1000);
        let ch2 = sample_chapter("/c/2", "Ch 2", 2.0, 2000);
        let ch3 = sample_chapter("/c/3", "Ch 3", 3.0, 3000);

        assert_eq!(unread_count(&data, &key), 0);
        assert_eq!(downloaded_count(&data, &key), 0);

        // First fetch returns empty vec so initial load doesn't report all chapters as new.
        let first_new = update_chapter_stats(&mut data, &key, &[ch1.clone(), ch2.clone()]);
        assert!(first_new.is_empty());
        assert_eq!(data.chapter_stats[&key].latest_upload_ms, 2000);
        assert_eq!(unread_count(&data, &key), 2);

        set_chapter_read(&mut data, &manga, &ch1, true);
        assert_eq!(unread_count(&data, &key), 1);

        // Subsequent fetch reports only newly added chapters.
        let second_new = update_chapter_stats(&mut data, &key, &[ch1, ch2, ch3]);
        assert_eq!(second_new.len(), 1);
        assert_eq!(second_new[0].url, "/c/3");
        assert_eq!(data.chapter_stats[&key].latest_upload_ms, 3000);
        assert_eq!(unread_count(&data, &key), 2);

        data.downloads.push(crate::model::DownloadEntry {
            key: format!("{key}::/c/1"),
            manga_key: key.clone(),
            manga_title: manga.title.clone(),
            package_name: manga.package_name.clone(),
            source_id: manga.source_id.clone(),
            chapter_url: "/c/1".into(),
            chapter_name: "Ch 1".into(),
            chapter_memo: None,
            page_count: 10,
            downloaded_pages: 10,
            status: DownloadStatus::Done,
            error: None,
            added_at_ms: 1,
        });
        data.downloads.push(crate::model::DownloadEntry {
            key: format!("{key}::/c/2"),
            manga_key: key.clone(),
            manga_title: manga.title.clone(),
            package_name: manga.package_name.clone(),
            source_id: manga.source_id.clone(),
            chapter_url: "/c/2".into(),
            chapter_name: "Ch 2".into(),
            chapter_memo: None,
            page_count: 10,
            downloaded_pages: 5,
            status: DownloadStatus::Downloading,
            error: None,
            added_at_ms: 2,
        });
        assert_eq!(downloaded_count(&data, &key), 1);
    }

    #[test]
    fn bookmarks_and_bulk_read_helpers() {
        let mut data = AppStateData::default();
        let manga = sample_manga("en.a", "/m/1", "Alpha");
        let key = manga.key();
        let chapters = vec![
            sample_chapter("/c/1", "Ch 1", 1.0, 100),
            sample_chapter("/c/2", "Ch 2", 2.0, 200),
        ];
        update_chapter_stats(&mut data, &key, &chapters);

        assert!(!is_chapter_bookmarked(&data, &key, "/c/1"));
        assert!(toggle_chapter_bookmark(&mut data, &key, "/c/1"));
        assert!(is_chapter_bookmarked(&data, &key, "/c/1"));
        assert!(!toggle_chapter_bookmark(&mut data, &key, "/c/1"));
        assert!(!is_chapter_bookmarked(&data, &key, "/c/1"));

        mark_chapters_read(&mut data, &manga, &chapters, true);
        assert_eq!(unread_count(&data, &key), 0);
        mark_chapters_read(&mut data, &manga, &chapters, false);
        assert_eq!(unread_count(&data, &key), 2);
    }

    #[test]
    fn reader_overrides_fallback_and_cleanup() {
        let mut data = AppStateData::default();
        let key = "en.a|1|/m/1";
        assert_eq!(
            effective_reader_prefs(&data, key),
            (
                ReaderMode::Auto,
                ReadingDirection::LeftToRight,
                ReaderScale::FitWidth
            )
        );
        set_reader_overrides(
            &mut data,
            key,
            MangaReaderOverrides {
                mode: Some(ReaderMode::Webtoon),
                direction: None,
                scale: Some(ReaderScale::FitHeight),
            },
        );
        assert_eq!(
            effective_reader_prefs(&data, key),
            (
                ReaderMode::Webtoon,
                ReadingDirection::LeftToRight,
                ReaderScale::FitHeight
            )
        );
        set_reader_overrides(&mut data, key, MangaReaderOverrides::default());
        assert!(!data.reader_overrides.contains_key(key));
    }

    #[test]
    fn custom_cover_install_and_remove() {
        let home = TempHome::new("covers");
        let src = home.0.join("picked.png");
        fs::write(&src, b"fake-png-bytes").expect("write source cover");

        let mut data = AppStateData::default();
        let key = "en.a|1|/m/1";
        let dest = install_custom_cover(&home.0, &mut data, key, &src).expect("install cover");
        assert!(dest.is_file());
        assert_eq!(fs::read(&dest).expect("read dest"), b"fake-png-bytes");
        assert_eq!(data.custom_covers[key], dest.to_string_lossy().into_owned());

        remove_custom_cover(&mut data, key);
        assert!(!data.custom_covers.contains_key(key));
        assert!(!dest.exists());
    }

    #[test]
    fn migrate_library_manga_replace_and_keep_old() {
        let home = TempHome::new("migrate");
        let src_cover = home.0.join("cover.jpg");
        fs::write(&src_cover, b"cover-data").expect("write cover");

        // Replace old (keep_old = false)
        let mut data = AppStateData::default();
        let cat = add_category(&mut data, "Reading").expect("category");
        let mut old_manga = sample_manga("en.old", "/old/1", "Title");
        old_manga.category_ids.push(cat.id);
        let old_key = old_manga.key();
        upsert_library_manga(&mut data, old_manga.clone());

        let old_chapters = vec![
            sample_chapter("/old/c1", "Ch 1", 1.0, 100),
            sample_chapter("/old/c2", "Ch 2", 2.0, 200),
            sample_chapter("/old/c3", "Ch 3", 3.0, 300),
        ];
        set_chapter_read(&mut data, &old_manga, &old_chapters[1], true);
        toggle_chapter_bookmark(&mut data, &old_key, "/old/c2");
        set_reader_overrides(
            &mut data,
            &old_key,
            MangaReaderOverrides {
                mode: Some(ReaderMode::DoublePage),
                direction: Some(ReadingDirection::RightToLeft),
                scale: None,
            },
        );
        let cover_path =
            install_custom_cover(&home.0, &mut data, &old_key, &src_cover).expect("cover");

        let new_manga = sample_manga("en.new", "/new/1", "Title");
        let new_key = new_manga.key();
        let new_chapters = vec![
            sample_chapter("/new/c1", "Ch 1", 1.0, 110),
            sample_chapter("/new/c2", "Ch 2", 2.0, 210),
            sample_chapter("/new/c3", "Ch 3", 3.0, 310),
        ];

        let summary = migrate_library_manga(
            &mut data,
            &old_key,
            &old_chapters,
            new_manga.clone(),
            &new_chapters,
            false,
        );
        assert_eq!(summary.transferred_categories, 1);
        assert_eq!(summary.transferred_read, 2); // Ch 1 (<= max 2.0) and Ch 2
        assert_eq!(summary.transferred_bookmarks, 1);
        assert!(data.library.iter().all(|m| m.key() != old_key));
        assert!(
            data.library
                .iter()
                .any(|m| m.key() == new_key && m.category_ids == vec![cat.id])
        );
        assert!(is_chapter_bookmarked(&data, &new_key, "/new/c2"));
        assert!(!is_chapter_bookmarked(&data, &old_key, "/old/c2"));
        assert_eq!(unread_count(&data, &new_key), 1);
        assert!(
            cover_path.is_file(),
            "moved cover must survive old entry removal"
        );
        assert_eq!(
            data.custom_covers[&new_key],
            cover_path.to_string_lossy().into_owned()
        );
        assert_eq!(
            effective_reader_prefs(&data, &new_key).0,
            ReaderMode::DoublePage
        );

        // Keep old (keep_old = true)
        let third_manga = sample_manga("en.third", "/third/1", "Title");
        let third_key = third_manga.key();
        let third_chapters = vec![
            sample_chapter("/t/c1", "Ch 1", 1.0, 120),
            sample_chapter("/t/c2", "Ch 2", 2.0, 220),
        ];
        let summary2 = migrate_library_manga(
            &mut data,
            &new_key,
            &new_chapters,
            third_manga,
            &third_chapters,
            true,
        );
        assert_eq!(summary2.transferred_read, 2);
        assert_eq!(summary2.transferred_bookmarks, 1);
        assert!(data.library.iter().any(|m| m.key() == new_key));
        assert!(data.library.iter().any(|m| m.key() == third_key));
    }

    #[test]
    fn old_state_json_deserializes_with_defaults() {
        let raw = r#"{"trusted_packages":["en.kept"],"prefs":{"dark_theme":false}}"#;
        let data: AppStateData = serde_json::from_str(raw).expect("deserialize old state");
        assert!(data.chapter_stats.is_empty());
        assert!(data.bookmarked_chapters.is_empty());
        assert!(data.reader_overrides.is_empty());
        assert!(data.custom_covers.is_empty());
        assert!(data.recent_updates.is_empty());
        assert!(!data.prefs.library_filter.is_active());
        assert_eq!(
            data.prefs.library_auto_update,
            crate::model::LibraryAutoUpdate::Off
        );
        assert_eq!(data.prefs.last_library_update_ms, 0);
        assert!(!data.prefs.dark_theme);
    }
}
