//! Offline chapter download queue, local storage, and Downloads sidebar view.

use crate::app::{AppCtx, RefreshSlot, plural};
use crate::model::{ChapterItem, DownloadEntry, DownloadStatus, MangaItem};
use crate::store::{default_home_dir, now_ms};
use gtk4::glib;
use gtk4::prelude::*;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;

pub struct DownloadsView {
    pub widget: gtk4::Box,
    pub refresh: Rc<dyn Fn()>,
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

#[must_use]
pub fn download_key(manga_key: &str, chapter_url: &str) -> String {
    format!("{manga_key}::{chapter_url}")
}

fn dir_hash(key: &str) -> String {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

#[must_use]
pub fn downloads_root_dir() -> PathBuf {
    default_home_dir().join("downloads")
}

#[must_use]
pub fn chapter_download_dir(manga_key: &str, chapter_url: &str) -> PathBuf {
    downloads_root_dir().join(dir_hash(&download_key(manga_key, chapter_url)))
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
    {
        let mut data = ctx.data.borrow_mut();
        for ch in chapters {
            if offline_page_paths(&manga_key, &ch.url).is_some() {
                continue;
            }
            let key = download_key(&manga_key, &ch.url);
            if let Some(existing) = data.downloads.iter_mut().find(|d| d.key == key) {
                if existing.status == DownloadStatus::Failed {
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
    let dir = downloads_root_dir().join(dir_hash(key));
    if dir.is_dir() {
        let _ = fs::remove_dir_all(&dir);
    }
    ctx.data.borrow_mut().downloads.retain(|d| d.key != key);
    ctx.persist();
    ctx.refresh_downloads();
}

pub fn pump_queue(ctx: &AppCtx) {
    if *ctx.downloads_running.borrow() {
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
    *ctx.downloads_running.borrow_mut() = true;
    ctx.persist();
    ctx.refresh_downloads();

    let sidecar = ctx.sidecar_client();
    let (tx, rx) = mpsc::channel::<DownloadEvent>();
    let target_dir = chapter_download_dir(&next.manga_key, &next.chapter_url);
    let manga_url = next
        .manga_key
        .split('|')
        .nth(2)
        .unwrap_or_default()
        .to_owned();

    thread::spawn(move || {
        let work = (|| -> anyhow::Result<usize> {
            fs::create_dir_all(&target_dir)?;
            let pages = match sidecar.pages(
                &next.package_name,
                &next.source_id,
                &next.chapter_url,
                next.chapter_memo.as_ref(),
            ) {
                Ok(p) if !p.is_empty() => p,
                Ok(_) | Err(_) if !manga_url.is_empty() => {
                    let refreshed = sidecar.chapters(
                        &next.package_name,
                        &next.source_id,
                        &manga_url,
                        &next.manga_title,
                    )?;
                    let memo = refreshed
                        .into_iter()
                        .find(|c| c.url == next.chapter_url)
                        .and_then(|c| c.memo);
                    sidecar.pages(
                        &next.package_name,
                        &next.source_id,
                        &next.chapter_url,
                        memo.as_ref(),
                    )?
                }
                Ok(p) => p,
                Err(err) => return Err(err),
            };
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
                let cache_key = format!("dl_{}_{idx}", dir_hash(&next.key));
                let reply = sidecar.fetch_image(
                    &next.package_name,
                    &next.source_id,
                    &page.image_url,
                    &cache_key,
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
        let mut finished = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                DownloadEvent::PagesKnown { key, total } => {
                    if let Some(d) = ctx_c
                        .data
                        .borrow_mut()
                        .downloads
                        .iter_mut()
                        .find(|d| d.key == key)
                    {
                        d.page_count = total;
                    }
                    ctx_c.refresh_downloads();
                }
                DownloadEvent::PageSaved { key, done, total } => {
                    if let Some(d) = ctx_c
                        .data
                        .borrow_mut()
                        .downloads
                        .iter_mut()
                        .find(|d| d.key == key)
                    {
                        d.downloaded_pages = done;
                        d.page_count = total;
                    }
                    ctx_c.refresh_downloads();
                }
                DownloadEvent::Finished { key, total } => {
                    if let Some(d) = ctx_c
                        .data
                        .borrow_mut()
                        .downloads
                        .iter_mut()
                        .find(|d| d.key == key)
                    {
                        d.status = DownloadStatus::Done;
                        d.downloaded_pages = total;
                        d.page_count = total;
                        d.error = None;
                    }
                    ctx_c.persist();
                    ctx_c.refresh_downloads();
                    finished = true;
                }
                DownloadEvent::Failed { key, error } => {
                    if let Some(d) = ctx_c
                        .data
                        .borrow_mut()
                        .downloads
                        .iter_mut()
                        .find(|d| d.key == key)
                    {
                        d.status = DownloadStatus::Failed;
                        d.error = Some(error);
                    }
                    ctx_c.persist();
                    ctx_c.refresh_downloads();
                    finished = true;
                }
            }
        }
        if finished {
            *ctx_c.downloads_running.borrow_mut() = false;
            pump_queue(&ctx_c);
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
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
    summary_lbl.set_xalign(0.0);
    summary_lbl.add_css_class("dim-label");

    let retry_btn = gtk4::Button::with_label("Retry failed");
    let clear_btn = gtk4::Button::with_label("Clear done");
    toolbar.append(&summary_lbl);
    toolbar.append(&retry_btn);
    toolbar.append(&clear_btn);
    root.append(&toolbar);

    let list_box = gtk4::ListBox::new();
    list_box.set_selection_mode(gtk4::SelectionMode::None);
    list_box.add_css_class("boxed-list");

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
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                row.set_margin_start(12);
                row.set_margin_end(12);
                row.set_margin_top(8);
                row.set_margin_bottom(8);

                let text_col = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                text_col.set_hexpand(true);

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
                                "Downloading {}/{} pages",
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
                text_col.append(&sub);

                if matches!(
                    entry.status,
                    DownloadStatus::Downloading | DownloadStatus::Queued
                ) {
                    let bar = gtk4::ProgressBar::new();
                    if entry.page_count > 0 {
                        bar.set_fraction(entry.downloaded_pages as f64 / entry.page_count as f64);
                    } else if entry.status == DownloadStatus::Downloading {
                        bar.set_fraction(0.05);
                    }
                    text_col.append(&bar);
                }

                row.append(&text_col);

                let status_pill = gtk4::Label::new(Some(entry.status.label()));
                status_pill.add_css_class("badge-pill");
                row.append(&status_pill);

                if entry.status == DownloadStatus::Failed {
                    let retry = gtk4::Button::from_icon_name("view-refresh-symbolic");
                    retry.set_tooltip_text(Some("Retry download"));
                    retry.add_css_class("flat");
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

                let del_btn = gtk4::Button::from_icon_name("user-trash-symbolic");
                del_btn.set_tooltip_text(Some("Remove download"));
                del_btn.add_css_class("flat");
                let ctx_d = ctx_c.clone();
                let key_d = entry.key.clone();
                del_btn.connect_clicked(move |_| remove_download(&ctx_d, &key_d));
                row.append(&del_btn);

                list_c.append(&row);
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
                let dir = downloads_root_dir().join(dir_hash(&k));
                if dir.is_dir() {
                    let _ = fs::remove_dir_all(&dir);
                }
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
