//! Three-layer local cache for faster Browse, Details, and Reader loads.
//!
//! 1. Title details + chapter list cache on disk (`<home>/cache/metadata/`) + bounded memory LRU.
//! 2. Chapter page-list cache on disk (`<home>/cache/pages/`) + bounded memory LRU with a 1-hour TTL.
//! 3. Session-only in-memory Browse page LRU.

use crate::model::{ChapterItem, MangaItem, MangasPage, PageItem};
use serde::{Deserialize, Serialize};
use siphasher::sip128::{Hasher128, SipHasher13};
use std::collections::VecDeque;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum number of title details entries kept in memory.
const DETAILS_MEM_CAP: usize = 64;

/// Maximum number of chapter page-list entries kept in memory.
const PAGES_MEM_CAP: usize = 64;

/// Maximum number of browse listing pages kept in memory for the session.
const BROWSE_MEM_CAP: usize = 128;

/// TTL for cached chapter page lists (1 hour), since sources may return expiring signed CDN URLs.
const PAGES_TTL_MS: u64 = 3_600_000;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Key identifying one paginated Browse listing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BrowseKey {
    pub package_name: String,
    pub source_id: String,
    pub is_latest: bool,
    pub query: String,
    pub filters_json: String,
    pub page: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DetailsCacheEntry {
    manga_key: String,
    manga: MangaItem,
    chapters: Vec<ChapterItem>,
    saved_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PagesCacheEntry {
    manga_key: String,
    chapter_url: String,
    pages: Vec<PageItem>,
    saved_at_ms: u64,
}

#[derive(Default)]
struct MemCache {
    details: VecDeque<(String, DetailsCacheEntry)>,
    pages: VecDeque<(String, String, PagesCacheEntry)>,
    browse: VecDeque<(BrowseKey, MangasPage)>,
}

struct Inner {
    metadata_dir: PathBuf,
    pages_dir: PathBuf,
    mem: Mutex<MemCache>,
}

/// Thread-safe, cheaply cloneable cache shared across the GTK UI and background workers.
#[derive(Clone)]
pub struct DesktopCache(Arc<Inner>);

impl DesktopCache {
    /// Creates a cache rooted at `<home_dir>/cache`.
    #[must_use]
    pub fn new(home_dir: &Path) -> Self {
        let root = home_dir.join("cache");
        Self(Arc::new(Inner {
            metadata_dir: root.join("metadata"),
            pages_dir: root.join("pages"),
            mem: Mutex::new(MemCache::default()),
        }))
    }

    /// Loads cached details and chapters for `manga_key`, checking memory before disk.
    #[must_use]
    pub fn load_details(&self, manga_key: &str) -> Option<(MangaItem, Vec<ChapterItem>)> {
        {
            let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
            if let Some(pos) = mem.details.iter().position(|(k, _)| k == manga_key)
                && let Some((k, entry)) = mem.details.remove(pos)
            {
                let out = (entry.manga.clone(), entry.chapters.clone());
                mem.details.push_front((k, entry));
                return Some(out);
            }
        }

        let path = self.details_path(manga_key);
        let bytes = fs::read(path).ok()?;
        let entry: DetailsCacheEntry = serde_json::from_slice(&bytes).ok()?;
        if entry.manga_key != manga_key {
            return None;
        }
        let out = (entry.manga.clone(), entry.chapters.clone());
        let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
        insert_lru_details(&mut mem.details, manga_key.to_owned(), entry);
        Some(out)
    }

    /// Saves details and chapters for `manga` to memory and atomically to disk.
    pub fn save_details(&self, manga: &MangaItem, chapters: &[ChapterItem]) {
        let manga_key = manga.key();
        let entry = DetailsCacheEntry {
            manga_key: manga_key.clone(),
            manga: manga.clone(),
            chapters: chapters.to_vec(),
            saved_at_ms: now_ms(),
        };
        {
            let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
            insert_lru_details(&mut mem.details, manga_key.clone(), entry.clone());
        }
        if let Ok(bytes) = serde_json::to_vec(&entry) {
            write_atomic(&self.details_path(&manga_key), &bytes);
        }
    }

    /// Loads cached pages for `(manga_key, chapter_url)` if present and within the 1-hour TTL.
    #[must_use]
    pub fn load_pages(&self, manga_key: &str, chapter_url: &str) -> Option<Vec<PageItem>> {
        self.load_pages_at(manga_key, chapter_url, now_ms())
    }

    fn load_pages_at(&self, manga_key: &str, chapter_url: &str, now: u64) -> Option<Vec<PageItem>> {
        {
            let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
            if let Some(pos) = mem
                .pages
                .iter()
                .position(|(m, c, _)| m == manga_key && c == chapter_url)
                && let Some((m, c, entry)) = mem.pages.remove(pos)
                && is_fresh(entry.saved_at_ms, now, PAGES_TTL_MS)
                && !entry.pages.is_empty()
            {
                let out = entry.pages.clone();
                mem.pages.push_front((m, c, entry));
                return Some(out);
            }
        }

        let path = self.pages_path(manga_key, chapter_url);
        let bytes = fs::read(&path).ok()?;
        let entry: PagesCacheEntry = serde_json::from_slice(&bytes).ok()?;
        if entry.manga_key != manga_key || entry.chapter_url != chapter_url {
            return None;
        }
        if entry.pages.is_empty() || !is_fresh(entry.saved_at_ms, now, PAGES_TTL_MS) {
            let _ = fs::remove_file(&path);
            return None;
        }
        let out = entry.pages.clone();
        let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
        insert_lru_pages(
            &mut mem.pages,
            manga_key.to_owned(),
            chapter_url.to_owned(),
            entry,
        );
        Some(out)
    }

    /// Saves a non-empty chapter page list to memory and atomically to disk.
    pub fn save_pages(&self, manga_key: &str, chapter_url: &str, pages: &[PageItem]) {
        if pages.is_empty() {
            return;
        }
        self.save_pages_at(manga_key, chapter_url, pages, now_ms());
    }

    fn save_pages_at(&self, manga_key: &str, chapter_url: &str, pages: &[PageItem], saved_at: u64) {
        let entry = PagesCacheEntry {
            manga_key: manga_key.to_owned(),
            chapter_url: chapter_url.to_owned(),
            pages: pages.to_vec(),
            saved_at_ms: saved_at,
        };
        {
            let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
            insert_lru_pages(
                &mut mem.pages,
                manga_key.to_owned(),
                chapter_url.to_owned(),
                entry.clone(),
            );
        }
        if let Ok(bytes) = serde_json::to_vec(&entry) {
            write_atomic(&self.pages_path(manga_key, chapter_url), &bytes);
        }
    }

    /// Removes any cached page list for `(manga_key, chapter_url)` from memory and disk.
    pub fn invalidate_pages(&self, manga_key: &str, chapter_url: &str) {
        {
            let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
            mem.pages
                .retain(|(m, c, _)| !(m == manga_key && c == chapter_url));
        }
        let _ = fs::remove_file(self.pages_path(manga_key, chapter_url));
    }

    /// Returns a cached browse listing for `key`, promoting it in the LRU.
    #[must_use]
    pub fn get_browse(&self, key: &BrowseKey) -> Option<MangasPage> {
        let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
        let pos = mem.browse.iter().position(|(k, _)| k == key)?;
        let (k, page) = mem.browse.remove(pos)?;
        let out = page.clone();
        mem.browse.push_front((k, page));
        Some(out)
    }

    /// Inserts a browse listing into the bounded in-memory session LRU.
    pub fn put_browse(&self, key: BrowseKey, page: MangasPage) {
        let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
        mem.browse.retain(|(k, _)| k != &key);
        mem.browse.push_front((key, page));
        while mem.browse.len() > BROWSE_MEM_CAP {
            mem.browse.pop_back();
        }
    }

    /// Drops all cached browse pages for a specific source.
    pub fn invalidate_browse_source(&self, package_name: &str, source_id: &str) {
        let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
        mem.browse
            .retain(|(k, _)| !(k.package_name == package_name && k.source_id == source_id));
    }

    /// Clears all in-memory caches and deletes cached metadata and page-list files on disk.
    ///
    /// Returns the total number of bytes removed from disk.
    pub fn clear_all(&self) -> u64 {
        {
            let mut mem = self.0.mem.lock().expect("desktop cache lock poisoned");
            mem.details.clear();
            mem.pages.clear();
            mem.browse.clear();
        }
        clear_dir_files(&self.0.metadata_dir) + clear_dir_files(&self.0.pages_dir)
    }

    fn details_path(&self, manga_key: &str) -> PathBuf {
        self.0
            .metadata_dir
            .join(format!("{}.json", hash_key(manga_key)))
    }

    fn pages_path(&self, manga_key: &str, chapter_url: &str) -> PathBuf {
        let combined = format!("{manga_key}\0{chapter_url}");
        self.0
            .pages_dir
            .join(format!("{}.json", hash_key(&combined)))
    }
}

fn insert_lru_details(
    deque: &mut VecDeque<(String, DetailsCacheEntry)>,
    key: String,
    entry: DetailsCacheEntry,
) {
    deque.retain(|(k, _)| k != &key);
    deque.push_front((key, entry));
    while deque.len() > DETAILS_MEM_CAP {
        deque.pop_back();
    }
}

fn insert_lru_pages(
    deque: &mut VecDeque<(String, String, PagesCacheEntry)>,
    manga_key: String,
    chapter_url: String,
    entry: PagesCacheEntry,
) {
    deque.retain(|(m, c, _)| !(m == &manga_key && c == &chapter_url));
    deque.push_front((manga_key, chapter_url, entry));
    while deque.len() > PAGES_MEM_CAP {
        deque.pop_back();
    }
}

fn hash_key(input: &str) -> String {
    let mut hasher = SipHasher13::new();
    hasher.write(input.as_bytes());
    hasher.write_u8(0xff);
    format!("{:032x}", hasher.finish128().as_u128())
}

fn is_fresh(saved_at_ms: u64, now_ms: u64, ttl_ms: u64) -> bool {
    now_ms.saturating_sub(saved_at_ms) < ttl_ms
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn write_atomic(path: &Path, bytes: &[u8]) {
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
    if fs::write(&tmp, bytes).is_err() {
        let _ = fs::remove_file(&tmp);
        return;
    }
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn clear_dir_files(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0_u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let len = fs::metadata(&path).map_or(0, |m| m.len());
            if fs::remove_file(&path).is_ok() {
                removed = removed.saturating_add(len);
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "komakit_cache_test_{name}_{}_{}",
            std::process::id(),
            TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp home");
        dir
    }

    fn sample_manga(url: &str) -> MangaItem {
        MangaItem {
            package_name: "eu.kanade.test".to_owned(),
            source_id: "123".to_owned(),
            source_name: "Test Source".to_owned(),
            url: url.to_owned(),
            title: "Sample Title".to_owned(),
            thumbnail_url: Some("https://example.com/cover.jpg".to_owned()),
            author: Some("Author".to_owned()),
            artist: None,
            description: Some("Desc".to_owned()),
            genre: Some("Action, Drama".to_owned()),
            status: 1,
            category_ids: vec![],
            added_at_ms: 0,
            memo: None,
        }
    }

    fn sample_chapter(url: &str, name: &str) -> ChapterItem {
        ChapterItem {
            url: url.to_owned(),
            name: name.to_owned(),
            date_upload: 1_700_000_000_000,
            chapter_number: 1.0,
            scanlator: None,
            memo: None,
        }
    }

    fn sample_page(index: i32) -> PageItem {
        PageItem {
            index,
            url: format!("https://example.com/p{index}"),
            image_url: format!("https://cdn.example.com/{index}.jpg"),
        }
    }

    #[test]
    fn details_round_trip_across_fresh_instance() {
        let home = temp_home("details");
        let manga = sample_manga("/manga/1");
        let chapters = vec![
            sample_chapter("/ch/2", "Ch 2"),
            sample_chapter("/ch/1", "Ch 1"),
        ];

        let cache = DesktopCache::new(&home);
        cache.save_details(&manga, &chapters);

        // Fresh instance reads from disk.
        let fresh = DesktopCache::new(&home);
        let (loaded_manga, loaded_chapters) =
            fresh.load_details(&manga.key()).expect("details loaded");
        assert_eq!(loaded_manga, manga);
        assert_eq!(loaded_chapters, chapters);

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn details_rejects_key_mismatch_on_disk() {
        let home = temp_home("mismatch");
        let cache = DesktopCache::new(&home);
        let manga = sample_manga("/manga/1");
        let wrong = sample_manga("/manga/2");

        let bogus = DetailsCacheEntry {
            manga_key: wrong.key(),
            manga: wrong,
            chapters: vec![sample_chapter("/ch/1", "Ch 1")],
            saved_at_ms: now_ms(),
        };
        let bytes = serde_json::to_vec(&bogus).expect("serialize");
        write_atomic(&cache.details_path(&manga.key()), &bytes);

        assert!(cache.load_details(&manga.key()).is_none());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn pages_respect_ttl_and_ignore_empty() {
        let home = temp_home("pages");
        let cache = DesktopCache::new(&home);
        let key = "pkg|1|/m/1";
        let ch = "/ch/1";

        cache.save_pages(key, ch, &[]);
        assert!(cache.load_pages(key, ch).is_none());

        let pages = vec![sample_page(0), sample_page(1)];
        let t0 = 1_000_000;
        cache.save_pages_at(key, ch, &pages, t0);
        assert_eq!(
            cache.load_pages_at(key, ch, t0 + PAGES_TTL_MS - 1),
            Some(pages.clone())
        );
        assert!(cache.load_pages_at(key, ch, t0 + PAGES_TTL_MS).is_none());

        // Also check expiry on disk with a fresh instance.
        let t1 = 2_000_000;
        cache.save_pages_at(key, ch, &pages, t1);
        let fresh = DesktopCache::new(&home);
        assert!(fresh.load_pages_at(key, ch, t1 + PAGES_TTL_MS).is_none());
        assert!(!fresh.pages_path(key, ch).exists());

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn browse_lru_evicts_oldest_and_invalidates_source() {
        let home = temp_home("browse");
        let cache = DesktopCache::new(&home);
        let make_key = |pkg: &str, src: &str, page: i32| BrowseKey {
            package_name: pkg.to_owned(),
            source_id: src.to_owned(),
            is_latest: false,
            query: String::new(),
            filters_json: String::new(),
            page,
        };
        let empty_page = MangasPage {
            has_next_page: true,
            mangas: vec![],
        };

        for page in 1..=BROWSE_MEM_CAP as i32 {
            cache.put_browse(make_key("p1", "s1", page), empty_page.clone());
        }
        // Touch page 1 so page 2 becomes the least recently used.
        assert!(cache.get_browse(&make_key("p1", "s1", 1)).is_some());
        cache.put_browse(make_key("p2", "s2", 1), empty_page);

        assert!(cache.get_browse(&make_key("p1", "s1", 1)).is_some());
        assert!(cache.get_browse(&make_key("p1", "s1", 2)).is_none());
        assert!(cache.get_browse(&make_key("p2", "s2", 1)).is_some());

        cache.invalidate_browse_source("p1", "s1");
        assert!(cache.get_browse(&make_key("p1", "s1", 1)).is_none());
        assert!(cache.get_browse(&make_key("p2", "s2", 1)).is_some());

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn clear_all_removes_disk_and_memory_entries() {
        let home = temp_home("clear");
        let cache = DesktopCache::new(&home);
        let manga = sample_manga("/manga/1");
        cache.save_details(&manga, &[sample_chapter("/ch/1", "Ch 1")]);
        cache.save_pages(&manga.key(), "/ch/1", &[sample_page(0)]);
        cache.put_browse(
            BrowseKey {
                package_name: "p".to_owned(),
                source_id: "s".to_owned(),
                is_latest: false,
                query: String::new(),
                filters_json: String::new(),
                page: 1,
            },
            MangasPage {
                has_next_page: false,
                mangas: vec![],
            },
        );

        let removed = cache.clear_all();
        assert!(removed > 0, "expected bytes removed > 0");
        assert!(cache.load_details(&manga.key()).is_none());
        assert!(cache.load_pages(&manga.key(), "/ch/1").is_none());
        assert!(
            cache
                .get_browse(&BrowseKey {
                    package_name: "p".to_owned(),
                    source_id: "s".to_owned(),
                    is_latest: false,
                    query: String::new(),
                    filters_json: String::new(),
                    page: 1,
                })
                .is_none()
        );

        let _ = fs::remove_dir_all(&home);
    }
}
