//! Offline chapter download queue, local storage, and Downloads sidebar view.

use crate::app::{AppCtx, RefreshSlot, plural};
use crate::model::{ChapterItem, DownloadEntry, DownloadStatus, MangaItem};
use crate::sidecar::{CancelToken, ChapterRef, MangaRef};
use crate::store::{default_home_dir, now_ms};
use gtk4::glib;
use gtk4::prelude::*;
use siphasher::sip::SipHasher13;
use std::fs;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

pub struct DownloadsView {
    pub widget: gtk4::Box,
    pub refresh: Rc<dyn Fn()>,
}

/// The download whose worker thread has not ended yet.
pub struct ActiveDownload {
    pub key: String,
    pub token: CancelToken,
}

enum DownloadEvent {
    PagesKnown {
        key: String,
        total: usize,
    },
    PageSaved {
        key: String,
        done: usize,
        total: usize,
    },
    Finished {
        key: String,
        total: usize,
    },
    Failed {
        key: String,
        error: String,
    },
}

impl DownloadEvent {
    fn is_terminal(&self) -> bool {
        matches!(self, Self::Finished { .. } | Self::Failed { .. })
    }
}

fn apply_event(entries: &mut [DownloadEntry], event: DownloadEvent) {
    let (DownloadEvent::PagesKnown { key, .. }
    | DownloadEvent::PageSaved { key, .. }
    | DownloadEvent::Finished { key, .. }
    | DownloadEvent::Failed { key, .. }) = &event;
    let Some(entry) = entries.iter_mut().find(|d| &d.key == key) else {
        return;
    };
    match event {
        DownloadEvent::PagesKnown { total, .. } => entry.page_count = total,
        DownloadEvent::PageSaved { done, total, .. } => {
            entry.downloaded_pages = done;
            entry.page_count = total;
        }
        DownloadEvent::Finished { total, .. } => {
            entry.status = DownloadStatus::Done;
            entry.downloaded_pages = total;
            entry.page_count = total;
            entry.error = None;
        }
        DownloadEvent::Failed { error, .. } => {
            entry.status = DownloadStatus::Failed;
            entry.error = Some(error);
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Drained {
    changed: bool,
    ended: bool,
}

/// Applies the worker's pending events. Once `token` is cancelled they are only consumed,
/// because the list may already hold a new entry under the same key.
fn drain_events(
    rx: &Receiver<DownloadEvent>,
    key: &str,
    token: &CancelToken,
    entries: &mut [DownloadEntry],
) -> Drained {
    let mut drained = Drained::default();
    while !drained.ended {
        let event = match rx.try_recv() {
            Ok(event) => event,
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => DownloadEvent::Failed {
                key: key.to_owned(),
                error: "Download worker stopped unexpectedly".to_owned(),
            },
        };
        drained.ended = event.is_terminal();
        if !token.is_cancelled() {
            apply_event(entries, event);
            drained.changed = true;
        }
    }
    drained
}

fn requeue_interrupted(entries: &mut [DownloadEntry]) -> bool {
    let mut changed = false;
    for entry in entries {
        if entry.status == DownloadStatus::Downloading {
            entry.status = DownloadStatus::Queued;
            entry.downloaded_pages = 0;
            entry.error = None;
            changed = true;
        }
    }
    changed
}

/// Requeues downloads cut off by the app closing, then starts the queue.
pub fn resume_downloads(ctx: &AppCtx) {
    let changed = requeue_interrupted(&mut ctx.data.borrow_mut().downloads);
    if changed {
        ctx.persist();
    }
    ctx.refresh_downloads();
    pump_queue(ctx);
}

#[must_use]
pub fn download_key(manga_key: &str, chapter_url: &str) -> String {
    format!("{manga_key}::{chapter_url}")
}

/// SipHash-1-3 with zero keys over the bytes and a 0xff terminator. These are the names std's
/// `DefaultHasher` gave a `str`, pinned here because download directories are stored on disk.
#[must_use]
pub fn stable_hash(key: &str) -> String {
    let mut hasher = SipHasher13::new();
    hasher.write(key.as_bytes());
    hasher.write_u8(0xff);
    format!("{:016x}", hasher.finish())
}

/// The manga URL inside a [`MangaItem::key`], which may itself contain `|`.
fn manga_url_from_key(manga_key: &str) -> &str {
    manga_key.splitn(3, '|').nth(2).unwrap_or_default()
}

fn delete_download_dir(key: &str) {
    let dir = downloads_root_dir().join(stable_hash(key));
    if dir.is_dir() {
        let _ = fs::remove_dir_all(&dir);
    }
}

#[must_use]
pub fn downloads_root_dir() -> PathBuf {
    default_home_dir().join("downloads")
}

#[must_use]
pub fn chapter_download_dir(manga_key: &str, chapter_url: &str) -> PathBuf {
    downloads_root_dir().join(stable_hash(&download_key(manga_key, chapter_url)))
}

#[must_use]
pub fn offline_page_paths(manga_key: &str, chapter_url: &str) -> Option<Vec<String>> {
    let dir = chapter_download_dir(manga_key, chapter_url);
    let manifest_path = dir.join("pages.json");
    let raw = fs::read_to_string(&manifest_path).ok()?;
    let paths: Vec<String> = serde_json::from_str(&raw).ok()?;
    if paths.is_empty() {
        return None;
    }
    if paths.iter().all(|p| Path::new(p).is_file()) {
        Some(paths)
    } else {
        None
    }
}

#[must_use]
pub fn chapter_download_status(
    ctx: &AppCtx,
    manga_key: &str,
    chapter_url: &str,
) -> Option<DownloadStatus> {
    if offline_page_paths(manga_key, chapter_url).is_some() {
        return Some(DownloadStatus::Done);
    }
    let key = download_key(manga_key, chapter_url);
    ctx.data
        .borrow()
        .downloads
        .iter()
        .find(|d| d.key == key)
        .map(|d| d.status)
}

pub fn enqueue_chapters(ctx: &AppCtx, manga: &MangaItem, chapters: &[ChapterItem]) {
    let manga_key = manga.key();
    let mut added = 0usize;
    let cancelled_key = ctx
        .active_download
        .borrow()
        .as_ref()
        .filter(|active| active.token.is_cancelled())
        .map(|active| active.key.clone());
    {
        let mut data = ctx.data.borrow_mut();
        for ch in chapters {
            let key = download_key(&manga_key, &ch.url);
            // A cancelled worker's files are about to be deleted, so they don't count as offline.
            if cancelled_key.as_ref() != Some(&key)
                && offline_page_paths(&manga_key, &ch.url).is_some()
            {
                continue;
            }
            if let Some(existing) = data.downloads.iter_mut().find(|d| d.key == key) {
                if matches!(
                    existing.status,
                    DownloadStatus::Failed | DownloadStatus::Done
                ) {
                    existing.status = DownloadStatus::Queued;
                    existing.error = None;
                    existing.downloaded_pages = 0;
                    added += 1;
                }
                continue;
            }
            data.downloads.push(DownloadEntry {
                key,
                manga_key: manga_key.clone(),
                manga_title: manga.title.clone(),
                package_name: manga.package_name.clone(),
                source_id: manga.source_id.clone(),
                chapter_url: ch.url.clone(),
                chapter_name: ch.name.clone(),
                chapter_memo: ch.memo.clone(),
                page_count: 0,
                downloaded_pages: 0,
                status: DownloadStatus::Queued,
                error: None,
                added_at_ms: now_ms(),
            });
            added += 1;
        }
    }
    if added == 0 {
        ctx.toast("Selected chapters are already downloaded or queued");
        return;
    }
    ctx.persist();
    ctx.refresh_downloads();
    ctx.toast(&format!("Queued {} for download", plural(added, "chapter")));
    pump_queue(ctx);
}

pub fn remove_download(ctx: &AppCtx, key: &str) {
    match ctx.active_download.borrow().as_ref() {
        // Its worker may still be writing: the poll closure deletes the directory when it ends.
        Some(active) if active.key == key => active.token.cancel(),
        _ => delete_download_dir(key),
    }
    ctx.data.borrow_mut().downloads.retain(|d| d.key != key);
    ctx.persist();
    ctx.refresh_downloads();
}

pub fn pump_queue(ctx: &AppCtx) {
    if ctx.active_download.borrow().is_some() {
        return;
    }
    let next = {
        let mut data = ctx.data.borrow_mut();
        let Some(entry) = data
            .downloads
            .iter_mut()
            .find(|d| d.status == DownloadStatus::Queued)
        else {
            return;
        };
        entry.status = DownloadStatus::Downloading;
        entry.error = None;
        entry.clone()
    };
    let token = CancelToken::new();
    *ctx.active_download.borrow_mut() = Some(ActiveDownload {
        key: next.key.clone(),
        token: token.clone(),
    });
    ctx.persist();
    ctx.refresh_downloads();

    let manga_memo = {
        let data = ctx.data.borrow();
        let manga = data.library.iter().find(|m| m.key() == next.manga_key);
        manga.and_then(|m| m.memo.clone())
    };
    let sidecar = ctx.sidecar_client();
    let (tx, rx) = mpsc::channel::<DownloadEvent>();
    let target_dir = chapter_download_dir(&next.manga_key, &next.chapter_url);
    let key = next.key.clone();
    let worker_token = token.clone();

    thread::spawn(move || {
        let work = (|| -> anyhow::Result<usize> {
            fs::create_dir_all(&target_dir)?;
            let pages = sidecar.pages_with_memo_refresh(
                &next.package_name,
                &next.source_id,
                ChapterRef {
                    url: &next.chapter_url,
                    name: &next.chapter_name,
                    memo: next.chapter_memo.as_ref(),
                },
                MangaRef {
                    url: manga_url_from_key(&next.manga_key),
                    title: &next.manga_title,
                    memo: manga_memo.as_ref(),
                },
            )?;
            if pages.is_empty() {
                anyhow::bail!("Source returned no pages for this chapter");
            }
            let total = pages.len();
            let _ = tx.send(DownloadEvent::PagesKnown {
                key: next.key.clone(),
                total,
            });
            let mut local_paths = Vec::with_capacity(total);
            for (idx, page) in pages.iter().enumerate() {
                if worker_token.is_cancelled() {
                    anyhow::bail!("Download cancelled");
                }
                let cache_key = format!("dl_{}_{idx}", stable_hash(&next.key));
                let reply = sidecar.fetch_page_cancellable(
                    &next.package_name,
                    &next.source_id,
                    page,
                    &cache_key,
                    &worker_token,
                )?;
                let src_path = Path::new(&reply.path);
                let ext = src_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .filter(|e| !e.is_empty() && e.len() <= 5)
                    .unwrap_or("img");
                let dest = target_dir.join(format!("{idx:04}.{ext}"));
                fs::copy(src_path, &dest)?;
                local_paths.push(dest.to_string_lossy().into_owned());
                let _ = tx.send(DownloadEvent::PageSaved {
                    key: next.key.clone(),
                    done: idx + 1,
                    total,
                });
            }
            let manifest = serde_json::to_string_pretty(&local_paths)?;
            fs::write(target_dir.join("pages.json"), manifest)?;
            Ok(total)
        })();

        match work {
            Ok(total) => {
                let _ = tx.send(DownloadEvent::Finished {
                    key: next.key,
                    total,
                });
            }
            Err(err) => {
                let _ = tx.send(DownloadEvent::Failed {
                    key: next.key,
                    error: err.to_string(),
                });
            }
        }
    });

    let ctx_c = ctx.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
        let drained = drain_events(&rx, &key, &token, &mut ctx_c.data.borrow_mut().downloads);
        if !drained.ended {
            if drained.changed {
                ctx_c.refresh_downloads();
            }
            return glib::ControlFlow::Continue;
        }
        if token.is_cancelled() {
            delete_download_dir(&key);
        }
        *ctx_c.active_download.borrow_mut() = None;
        ctx_c.persist();
        ctx_c.refresh_downloads();
        pump_queue(&ctx_c);
        glib::ControlFlow::Break
    });
}

pub fn build_downloads_view(ctx: &AppCtx) -> DownloadsView {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    root.set_margin_start(16);
    root.set_margin_end(16);
    root.set_margin_top(12);
    root.set_margin_bottom(12);

    let toolbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let summary_lbl = gtk4::Label::new(Some("0 downloads"));
    summary_lbl.set_hexpand(true);
    summary_lbl.set_wrap(true);
    summary_lbl.set_width_chars(14);
    summary_lbl.set_xalign(0.0);
    summary_lbl.add_css_class("dim-label");
    summary_lbl.add_css_class("kk-tnum");

    let retry_btn = gtk4::Button::with_label("Retry failed");
    retry_btn.add_css_class("kk-raised");
    let clear_btn = gtk4::Button::with_label("Clear done");
    clear_btn.add_css_class("flat");
    retry_btn.set_valign(gtk4::Align::Center);
    clear_btn.set_valign(gtk4::Align::Center);
    toolbar.append(&summary_lbl);
    toolbar.append(&retry_btn);
    toolbar.append(&clear_btn);
    root.append(&toolbar);

    let list_box = gtk4::ListBox::new();
    list_box.set_selection_mode(gtk4::SelectionMode::None);
    list_box.add_css_class("kk-flat-list");

    let scroller = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&list_box)
        .build();
    root.append(&scroller);

    let refresh_slot: RefreshSlot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let refresh: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let list_c = list_box.clone();
        let sum_c = summary_lbl.clone();
        let retry_c = retry_btn.clone();
        let clear_c = clear_btn.clone();
        Rc::new(move || {
            while let Some(child) = list_c.first_child() {
                list_c.remove(&child);
            }
            let entries = ctx_c.data.borrow().downloads.clone();
            let done_count = entries
                .iter()
                .filter(|d| d.status == DownloadStatus::Done)
                .count();
            let active_count = entries
                .iter()
                .filter(|d| {
                    matches!(
                        d.status,
                        DownloadStatus::Queued | DownloadStatus::Downloading
                    )
                })
                .count();
            let failed_count = entries
                .iter()
                .filter(|d| d.status == DownloadStatus::Failed)
                .count();
            sum_c.set_text(&format!(
                "{} • {active_count} active • {done_count} offline • {failed_count} failed",
                plural(entries.len(), "download")
            ));
            retry_c.set_sensitive(failed_count > 0);
            clear_c.set_sensitive(done_count > 0);

            if entries.is_empty() {
                let empty = gtk4::Label::new(Some(
                    "No offline chapters yet.\nUse the download button on any chapter in Details.",
                ));
                empty.set_justify(gtk4::Justification::Center);
                empty.add_css_class("dim-label");
                empty.set_margin_top(48);
                empty.set_margin_bottom(48);
                list_c.append(&empty);
                return;
            }

            for entry in entries.iter().rev() {
                let lb_row = gtk4::ListBoxRow::builder()
                    .activatable(false)
                    .focusable(true)
                    .build();

                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
                row.set_height_request(58);
                row.set_margin_start(12);
                row.set_margin_end(12);
                row.set_margin_top(6);
                row.set_margin_bottom(6);

                let text_col = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                text_col.set_hexpand(true);
                text_col.set_valign(gtk4::Align::Center);

                let title = gtk4::Label::new(Some(&format!(
                    "{} — {}",
                    entry.manga_title, entry.chapter_name
                )));
                title.set_xalign(0.0);
                title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                title.add_css_class("heading");
                text_col.append(&title);

                let detail_text = match entry.status {
                    DownloadStatus::Queued => "Queued".to_owned(),
                    DownloadStatus::Downloading => {
                        if entry.page_count > 0 {
                            format!(
                                "Downloading {} / {}",
                                entry.downloaded_pages, entry.page_count
                            )
                        } else {
                            "Fetching page list…".to_owned()
                        }
                    }
                    DownloadStatus::Done => {
                        format!("Offline ({})", plural(entry.page_count, "page"))
                    }
                    DownloadStatus::Failed => entry
                        .error
                        .clone()
                        .unwrap_or_else(|| "Download failed".to_owned()),
                };
                let sub = gtk4::Label::new(Some(&detail_text));
                sub.set_xalign(0.0);
                sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                sub.add_css_class("dim-label");
                sub.add_css_class("caption");
                sub.add_css_class("kk-tnum");
                text_col.append(&sub);

                if matches!(
                    entry.status,
                    DownloadStatus::Downloading | DownloadStatus::Queued
                ) {
                    let bar = gtk4::ProgressBar::new();
                    bar.set_height_request(4);
                    if entry.page_count > 0 {
                        bar.set_fraction(entry.downloaded_pages as f64 / entry.page_count as f64);
                    } else if entry.status == DownloadStatus::Downloading {
                        bar.set_fraction(0.05);
                    }
                    text_col.append(&bar);
                }

                row.append(&text_col);

                let count_text = if entry.page_count > 0 {
                    format!("{} / {}", entry.downloaded_pages, entry.page_count)
                } else {
                    String::new()
                };
                if !count_text.is_empty() {
                    let count_lbl = gtk4::Label::new(Some(&count_text));
                    count_lbl.add_css_class("dim-label");
                    count_lbl.add_css_class("caption");
                    count_lbl.add_css_class("kk-tnum");
                    count_lbl.set_valign(gtk4::Align::Center);
                    row.append(&count_lbl);
                }

                if entry.status != DownloadStatus::Done {
                    let status_tag = gtk4::Label::new(Some(entry.status.label()));
                    status_tag.add_css_class("kk-toolbar-tag");
                    status_tag.add_css_class("kk-raised");
                    status_tag.set_valign(gtk4::Align::Center);
                    row.append(&status_tag);
                }

                if entry.status == DownloadStatus::Failed {
                    let retry = gtk4::Button::from_icon_name("kk-retry-symbolic");
                    retry.set_tooltip_text(Some("Retry download"));
                    retry.add_css_class("flat");
                    retry.set_valign(gtk4::Align::Center);
                    let ctx_r = ctx_c.clone();
                    let key_r = entry.key.clone();
                    retry.connect_clicked(move |_| {
                        if let Some(d) = ctx_r
                            .data
                            .borrow_mut()
                            .downloads
                            .iter_mut()
                            .find(|d| d.key == key_r)
                        {
                            d.status = DownloadStatus::Queued;
                            d.error = None;
                            d.downloaded_pages = 0;
                        }
                        ctx_r.persist();
                        ctx_r.refresh_downloads();
                        pump_queue(&ctx_r);
                    });
                    row.append(&retry);
                }

                let del_btn = gtk4::Button::from_icon_name("kk-delete-symbolic");
                del_btn.set_tooltip_text(Some(match entry.status {
                    DownloadStatus::Queued | DownloadStatus::Downloading => "Cancel download",
                    DownloadStatus::Done | DownloadStatus::Failed => "Remove download",
                }));
                del_btn.add_css_class("flat");
                del_btn.set_valign(gtk4::Align::Center);
                let ctx_d = ctx_c.clone();
                let key_d = entry.key.clone();
                del_btn.connect_clicked(move |_| remove_download(&ctx_d, &key_d));
                row.append(&del_btn);

                lb_row.set_child(Some(&row));
                list_c.append(&lb_row);
            }
        })
    };
    *refresh_slot.borrow_mut() = Some(Rc::clone(&refresh));

    {
        let ctx_c = ctx.clone();
        retry_btn.connect_clicked(move |_| {
            let mut changed = false;
            for d in &mut ctx_c.data.borrow_mut().downloads {
                if d.status == DownloadStatus::Failed {
                    d.status = DownloadStatus::Queued;
                    d.error = None;
                    d.downloaded_pages = 0;
                    changed = true;
                }
            }
            if changed {
                ctx_c.persist();
                ctx_c.refresh_downloads();
                pump_queue(&ctx_c);
            }
        });
    }
    {
        let ctx_c = ctx.clone();
        clear_btn.connect_clicked(move |_| {
            let done_keys: Vec<String> = ctx_c
                .data
                .borrow()
                .downloads
                .iter()
                .filter(|d| d.status == DownloadStatus::Done)
                .map(|d| d.key.clone())
                .collect();
            for k in done_keys {
                delete_download_dir(&k);
            }
            ctx_c
                .data
                .borrow_mut()
                .downloads
                .retain(|d| d.status != DownloadStatus::Done);
            ctx_c.persist();
            ctx_c.refresh_downloads();
        });
    }

    refresh();
    DownloadsView {
        widget: root,
        refresh,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, status: DownloadStatus) -> DownloadEntry {
        DownloadEntry {
            key: key.to_owned(),
            manga_key: "pkg|1|/m".to_owned(),
            manga_title: "Manga".to_owned(),
            package_name: "pkg".to_owned(),
            source_id: "1".to_owned(),
            chapter_url: "/c".to_owned(),
            chapter_name: "Chapter".to_owned(),
            chapter_memo: None,
            page_count: 4,
            downloaded_pages: 2,
            status,
            error: Some("old".to_owned()),
            added_at_ms: 0,
        }
    }

    fn failed(key: &str) -> DownloadEvent {
        DownloadEvent::Failed {
            key: key.to_owned(),
            error: "boom".to_owned(),
        }
    }

    #[test]
    fn only_interrupted_downloads_are_requeued() {
        let mut entries = [
            entry("a", DownloadStatus::Downloading),
            entry("b", DownloadStatus::Failed),
            entry("c", DownloadStatus::Done),
        ];
        assert!(requeue_interrupted(&mut entries));
        assert_eq!(entries[0].status, DownloadStatus::Queued);
        assert_eq!(entries[0].downloaded_pages, 0);
        assert_eq!(entries[0].error, None);
        assert_eq!(entries[1], entry("b", DownloadStatus::Failed));
        assert_eq!(entries[2], entry("c", DownloadStatus::Done));
        assert!(!requeue_interrupted(&mut entries));
    }

    #[test]
    fn events_update_only_their_own_entry() {
        let other = entry("b", DownloadStatus::Queued);
        let mut entries = [entry("a", DownloadStatus::Downloading), other.clone()];
        let key = || "a".to_owned();

        apply_event(
            &mut entries,
            DownloadEvent::PageSaved {
                key: key(),
                done: 3,
                total: 5,
            },
        );
        assert_eq!((entries[0].downloaded_pages, entries[0].page_count), (3, 5));

        apply_event(&mut entries, failed("a"));
        assert_eq!(entries[0].status, DownloadStatus::Failed);
        assert_eq!(entries[0].error.as_deref(), Some("boom"));

        apply_event(
            &mut entries,
            DownloadEvent::Finished {
                key: key(),
                total: 5,
            },
        );
        assert_eq!(entries[0].status, DownloadStatus::Done);
        assert_eq!(entries[0].error, None);

        let before = entries.clone();
        apply_event(&mut entries, failed("missing"));
        assert_eq!(entries, before);
        assert_eq!(entries[1], other);
    }

    #[test]
    fn a_vanished_worker_fails_the_download() {
        let (tx, rx) = mpsc::channel();
        let token = CancelToken::new();
        let mut entries = [entry("a", DownloadStatus::Downloading)];
        assert_eq!(
            drain_events(&rx, "a", &token, &mut entries),
            Drained::default()
        );

        drop(tx);
        let drained = drain_events(&rx, "a", &token, &mut entries);
        assert!(drained.ended && drained.changed);
        assert_eq!(entries[0].status, DownloadStatus::Failed);
        assert_eq!(
            entries[0].error.as_deref(),
            Some("Download worker stopped unexpectedly")
        );
    }

    #[test]
    fn a_cancelled_worker_leaves_a_requeued_entry_alone() {
        let (tx, rx) = mpsc::channel();
        let token = CancelToken::new();
        token.cancel();
        let requeued = entry("a", DownloadStatus::Queued);
        let mut entries = [requeued.clone()];
        tx.send(failed("a")).expect("send");

        let drained = drain_events(&rx, "a", &token, &mut entries);
        assert!(drained.ended && !drained.changed);
        assert_eq!(entries[0], requeued);
    }

    /// Recorded from std's `DefaultHasher`, which named the directories already on disk.
    #[test]
    fn stable_hash_keeps_existing_directory_names() {
        assert_eq!(stable_hash(""), "30406ea523c53def");
        assert_eq!(stable_hash("pkg|1|/manga/a::/ch/1"), "ced4e0dfda55169c");
        assert_eq!(
            stable_hash("eu.kanade.tachiyomi.extension.en.x|42|/m?id=1|b::/c/é"),
            "208a508244375f4c"
        );
    }

    #[test]
    fn manga_url_keeps_its_pipes() {
        assert_eq!(manga_url_from_key("pkg|1|/m?id=1|b|c"), "/m?id=1|b|c");
        assert_eq!(manga_url_from_key("pkg|1"), "");
    }
}
