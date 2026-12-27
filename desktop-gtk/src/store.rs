//! Atomic JSON persistence for KomaKit GTK state (`~/.komakit-desktop/gtk-state.json`).

use crate::model::{
    AppStateData, Category, ExtensionRepo, MangaItem, ReadingProgress, RepoExtensionEntry,
};
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::fmt;
use std::fs;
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
    data.library.retain(|m| m.key() != key);
    data.progress
        .retain(|k, _| !k.starts_with(&format!("{key}::")));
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
}
