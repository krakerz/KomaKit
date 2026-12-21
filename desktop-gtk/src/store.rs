//! Atomic JSON persistence for KomaKit GTK state (`~/.komakit-desktop/gtk-state.json`).

use crate::model::{
    AppStateData, Category, ExtensionRepo, MangaItem, ReadingProgress, RepoExtensionEntry,
};
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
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
}

impl StateStore {
    #[must_use]
    pub fn new(home_dir: &Path) -> Self {
        Self {
            state_path: home_dir.join("gtk-state.json"),
        }
    }

    pub fn load(&self) -> AppStateData {
        let Ok(raw) = fs::read_to_string(&self.state_path) else {
            return seed_defaults(AppStateData::default());
        };
        let parsed = serde_json::from_str::<AppStateData>(&raw).unwrap_or_default();
        seed_defaults(parsed)
    }

    /// Writes state atomically via temp file + rename.
    ///
    /// # Errors
    /// Returns an error if creating the directory, serializing JSON, or writing fails.
    pub fn save(&self, data: &AppStateData) -> Result<()> {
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

pub fn delete_category(data: &mut AppStateData, id: u64) {
    data.categories.retain(|c| c.id != id);
    for manga in &mut data.library {
        manga.category_ids.retain(|cid| *cid != id);
    }
    if data.prefs.default_category_id == Some(id) {
        data.prefs.default_category_id = None;
    }
    normalize_category_order(data);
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
        });

        delete_category(&mut data, a.id);
        assert_eq!(data.prefs.default_category_id, None);
        assert_eq!(data.library[0].category_ids, vec![b.id]);
    }
}
