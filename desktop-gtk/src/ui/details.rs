//! Inline right-pane manga details with library toggle, categories, and chapter list.

use crate::app::{AppCtx, ReaderTarget, load_cover_async, spawn_bg};
use crate::model::{ChapterItem, DownloadStatus, MangaItem, ReadingProgress};
use crate::sidecar::MangaRef;
use crate::store::{
    now_ms, remove_library_manga, resume_page, save_progress, upsert_library_manga,
};
use crate::ui::browser_session;
use crate::ui::cover_grid::cover_frame;
use crate::ui::downloads::{chapter_download_status, enqueue_chapters};
use crate::ui::wrap_row;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub fn show_manga_details(ctx: &AppCtx, initial: MangaItem) {
    let toolbar_view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    // In the collapsed layout it would add a second way back to the sidebar.
    header.set_show_back_button(false);
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    header.set_title_widget(Some(&adw::WindowTitle::new(
        &initial.title,
        &initial.source_name,
    )));
    let close_btn = gtk4::Button::builder()
        .icon_name("kk-close-symbolic")
        .css_classes(["flat"])
        .tooltip_text("Close details pane")
        .build();
    {
        let ctx_cl = ctx.clone();
        close_btn.connect_clicked(move |_| ctx_cl.close_right_pane());
    }
    header.pack_end(&close_btn);
    toolbar_view.add_top_bar(&header);

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_margin_top(12);
    content.set_margin_bottom(20);
    scroll.set_child(Some(&content));
    toolbar_view.set_content(Some(&scroll));

    let current_manga = Rc::new(RefCell::new(
        ctx.data
            .borrow()
            .library
            .iter()
            .find(|m| m.key() == initial.key())
            .cloned()
            .unwrap_or(initial.clone()),
    ));

    // Top summary row
    let hero = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    let (frame, cover) = cover_frame();
    frame.set_halign(gtk4::Align::Start);
    frame.set_valign(gtk4::Align::Start);
    load_cover_async(ctx, &initial, &cover);
    hero.append(&frame);

    let meta = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    meta.set_hexpand(true);

    let title_lbl = gtk4::Label::new(Some(&initial.title));
    title_lbl.set_xalign(0.0);
    title_lbl.set_wrap(true);
    title_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    title_lbl.add_css_class("title-2");
    meta.append(&title_lbl);

    let sub_lbl = gtk4::Label::new(Some(&format!(
        "{} • {}",
        initial.source_name,
        initial.status_label()
    )));
    sub_lbl.set_xalign(0.0);
    sub_lbl.set_wrap(true);
    sub_lbl.add_css_class("dim-label");
    meta.append(&sub_lbl);

    let author_lbl = gtk4::Label::new(None);
    author_lbl.set_xalign(0.0);
    author_lbl.set_wrap(true);
    author_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    meta.append(&author_lbl);

    let lib_btn = gtk4::Button::new();
    let update_lib_btn = {
        let ctx_c = ctx.clone();
        let lib_btn_c = lib_btn.clone();
        let m_rc = Rc::clone(&current_manga);
        Rc::new(move || {
            let m = m_rc.borrow();
            if ctx_c
                .data
                .borrow()
                .library
                .iter()
                .any(|x| x.key() == m.key())
            {
                lib_btn_c.set_label("In Library");
                lib_btn_c.remove_css_class("suggested-action");
            } else {
                lib_btn_c.set_label("Add to Library");
                lib_btn_c.add_css_class("suggested-action");
            }
        })
    };
    update_lib_btn();

    let cat_btn = gtk4::Button::builder()
        .label("Categories")
        .icon_name("kk-categories-symbolic")
        .build();

    let read_btn = gtk4::Button::builder()
        .label("Start Reading")
        .css_classes(["accent"])
        .sensitive(false)
        .build();

    let actions = wrap_row(&[
        lib_btn.upcast_ref(),
        cat_btn.upcast_ref(),
        read_btn.upcast_ref(),
    ]);
    actions.set_margin_top(6);
    meta.append(&actions);
    hero.append(&meta);
    content.append(&hero);

    let desc_lbl = gtk4::Label::new(None);
    desc_lbl.set_xalign(0.0);
    desc_lbl.set_wrap(true);
    desc_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    desc_lbl.set_selectable(true);
    content.append(&desc_lbl);

    // Genre tags below description, sized to fit each tag's text.
    let genre_box = gtk4::FlowBox::new();
    genre_box.set_selection_mode(gtk4::SelectionMode::None);
    genre_box.set_homogeneous(false);
    genre_box.set_halign(gtk4::Align::Start);
    genre_box.set_valign(gtk4::Align::Start);
    genre_box.set_max_children_per_line(24);
    genre_box.set_row_spacing(6);
    genre_box.set_column_spacing(6);
    content.append(&genre_box);

    // Chapter header
    let ch_header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let ch_title = gtk4::Label::new(Some("Chapters"));
    ch_title.add_css_class("title-4");
    ch_title.set_xalign(0.0);
    ch_title.set_hexpand(true);
    ch_header.append(&ch_title);

    let dl_unread_btn = gtk4::Button::builder()
        .label("Download unread")
        .tooltip_text("Queue all unread chapters for offline reading")
        .build();

    let reverse_btn = gtk4::ToggleButton::with_label("Reverse order");
    let ch_actions = wrap_row(&[dl_unread_btn.upcast_ref(), reverse_btn.upcast_ref()]);
    ch_actions.set_halign(gtk4::Align::End);
    ch_header.append(&ch_actions);
    content.append(&ch_header);

    let ch_spinner = gtk4::Spinner::new();
    ch_spinner.start();
    content.append(&ch_spinner);

    let ch_list = gtk4::ListBox::new();
    ch_list.add_css_class("boxed-list");
    ch_list.set_selection_mode(gtk4::SelectionMode::None);
    content.append(&ch_list);

    let populate_meta = {
        let ctx_g = ctx.clone();
        let author_lbl = author_lbl.clone();
        let genre_box = genre_box.clone();
        let desc_lbl = desc_lbl.clone();
        let sub_lbl = sub_lbl.clone();
        move |m: &MangaItem| {
            let mut who = Vec::new();
            if let Some(a) = m.author.as_deref().filter(|s| !s.is_empty()) {
                who.push(format!("Author: {a}"));
            }
            if let Some(ar) = m.artist.as_deref().filter(|s| !s.is_empty()) {
                who.push(format!("Artist: {ar}"));
            }
            author_lbl.set_text(&who.join("  •  "));
            author_lbl.set_visible(!who.is_empty());
            sub_lbl.set_text(&format!("{} • {}", m.source_name, m.status_label()));
            let desc = m.description.as_deref().unwrap_or("").trim();
            desc_lbl.set_text(desc);
            desc_lbl.set_visible(!desc.is_empty());

            while let Some(c) = genre_box.first_child() {
                genre_box.remove(&c);
            }
            let mut has_genres = false;
            if let Some(genres) = m.genre.as_deref() {
                for g in genres.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    has_genres = true;
                    let pill = gtk4::Button::builder()
                        .label(g)
                        .halign(gtk4::Align::Start)
                        .valign(gtk4::Align::Center)
                        .tooltip_text(format!("Search \"{g}\" across loaded sources"))
                        .css_classes(["flat", "genre-pill"])
                        .build();
                    let ctx_s = ctx_g.clone();
                    let q = g.to_owned();
                    pill.connect_clicked(move |_| ctx_s.open_global_search(Some(q.clone())));
                    let cell = gtk4::FlowBoxChild::new();
                    cell.set_halign(gtk4::Align::Start);
                    cell.set_valign(gtk4::Align::Start);
                    cell.set_focusable(false);
                    cell.set_child(Some(&pill));
                    genre_box.insert(&cell, -1);
                }
            }
            genre_box.set_visible(has_genres);
        }
    };
    populate_meta(&current_manga.borrow());

    // Library toggle
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let upd = Rc::clone(&update_lib_btn);
        lib_btn.connect_clicked(move |_| {
            let m = m_rc.borrow().clone();
            let exists = ctx_c
                .data
                .borrow()
                .library
                .iter()
                .any(|x| x.key() == m.key());
            if exists {
                remove_library_manga(&mut ctx_c.data.borrow_mut(), &m.key());
                ctx_c.toast("Removed from library");
            } else {
                upsert_library_manga(&mut ctx_c.data.borrow_mut(), m);
                ctx_c.toast("Added to library");
            }
            ctx_c.persist();
            upd();
            ctx_c.refresh_library();
        });
    }

    // Categories assignment dialog
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let upd = Rc::clone(&update_lib_btn);
        let parent_win = ctx.window.clone();
        cat_btn.connect_clicked(move |_| {
            let cats = ctx_c.data.borrow().categories.clone();
            if cats.is_empty() {
                ctx_c.toast("No categories yet. Add them in Settings → Categories.");
                return;
            }
            let cat_dlg = adw::Dialog::builder()
                .title("Assign Categories")
                .content_width(360)
                .content_height(360)
                .build();
            let tv = adw::ToolbarView::new();
            tv.add_top_bar(&adw::HeaderBar::new());
            let box_v = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
            box_v.set_margin_start(16);
            box_v.set_margin_end(16);
            box_v.set_margin_top(12);
            box_v.set_margin_bottom(16);

            let current_ids = m_rc.borrow().category_ids.clone();
            let checks: Rc<RefCell<Vec<(u64, gtk4::CheckButton)>>> =
                Rc::new(RefCell::new(Vec::new()));
            for cat in &cats {
                let cb = gtk4::CheckButton::with_label(&cat.name);
                cb.set_active(current_ids.contains(&cat.id));
                box_v.append(&cb);
                checks.borrow_mut().push((cat.id, cb));
            }

            let save_btn = gtk4::Button::builder()
                .label("Save Categories")
                .css_classes(["suggested-action"])
                .margin_top(8)
                .build();
            let ctx_s = ctx_c.clone();
            let m_s = Rc::clone(&m_rc);
            let upd_s = Rc::clone(&upd);
            let dlg_s = cat_dlg.clone();
            save_btn.connect_clicked(move |_| {
                let ids: Vec<u64> = checks
                    .borrow()
                    .iter()
                    .filter(|(_, cb)| cb.is_active())
                    .map(|(id, _)| *id)
                    .collect();
                {
                    let mut m = m_s.borrow_mut();
                    m.category_ids = ids;
                }
                let updated = m_s.borrow().clone();
                upsert_library_manga(&mut ctx_s.data.borrow_mut(), updated);
                ctx_s.persist();
                upd_s();
                ctx_s.refresh_library();
                dlg_s.close();
            });
            box_v.append(&save_btn);
            tv.set_content(Some(&box_v));
            cat_dlg.set_child(Some(&tv));
            cat_dlg.present(Some(&parent_win));
        });
    }

    // Chapters state + rendering
    let chapters_rc: Rc<RefCell<Vec<ChapterItem>>> = Rc::new(RefCell::new(Vec::new()));
    let reversed_rc = Rc::new(Cell::new(false));
    let render_slot: crate::app::RefreshSlot = Rc::new(RefCell::new(None));
    let render_chapters: Rc<dyn Fn()> = {
        let ch_list = ch_list.clone();
        let ch_title = ch_title.clone();
        let read_btn = read_btn.clone();
        let chapters_rc = Rc::clone(&chapters_rc);
        let reversed_rc = Rc::clone(&reversed_rc);
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let self_slot = Rc::clone(&render_slot);
        Rc::new(move || {
            while let Some(c) = ch_list.first_child() {
                ch_list.remove(&c);
            }
            let list = chapters_rc.borrow();
            ch_title.set_text(&format!("Chapters ({})", list.len()));
            let manga_key = m_rc.borrow().key();

            let has_progress = list.iter().any(|ch| {
                ctx_c
                    .data
                    .borrow()
                    .progress
                    .contains_key(&ReadingProgress::key(&manga_key, &ch.url))
            });
            read_btn.set_label(if has_progress {
                "Resume"
            } else {
                "Start Reading"
            });

            let indices: Vec<usize> = if reversed_rc.get() {
                (0..list.len()).rev().collect()
            } else {
                (0..list.len()).collect()
            };
            let now = glib::DateTime::now_local().ok();
            for idx in indices {
                let ch = &list[idx];
                let progress = ctx_c
                    .data
                    .borrow()
                    .progress
                    .get(&ReadingProgress::key(&manga_key, &ch.url))
                    .cloned();
                let is_completed = progress.as_ref().is_some_and(|p| p.completed);
                let subtitle = match progress {
                    Some(ref p) if p.completed => "Read".to_owned(),
                    Some(ref p) => format!("Page {} / {}", p.page_index + 1, p.page_count.max(1)),
                    None => ch.scanlator.clone().unwrap_or_default(),
                };
                let released = now
                    .as_ref()
                    .and_then(|now| release_date(ch.date_upload, now));
                let subtitle = match &released {
                    Some((date, _)) if subtitle.is_empty() => date.clone(),
                    Some((date, _)) => format!("{subtitle} · {date}"),
                    None => subtitle,
                };
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&ch.name))
                    .subtitle(glib::markup_escape_text(&subtitle))
                    .activatable(true)
                    .build();
                if let Some((_, full)) = &released {
                    row.set_tooltip_text(Some(full));
                }

                let dl_status = chapter_download_status(&ctx_c, &manga_key, &ch.url);
                let (dl_icon, dl_tip) = match dl_status {
                    Some(DownloadStatus::Done) => {
                        ("kk-downloaded-symbolic", "Downloaded (offline)")
                    }
                    Some(DownloadStatus::Queued | DownloadStatus::Downloading) => {
                        ("kk-downloading-symbolic", "Download in progress…")
                    }
                    Some(DownloadStatus::Failed) => ("kk-retry-symbolic", "Retry download"),
                    None => (
                        "kk-download-symbolic",
                        "Download chapter for offline reading",
                    ),
                };
                let dl_btn = gtk4::Button::builder()
                    .icon_name(dl_icon)
                    .css_classes(["flat"])
                    .valign(gtk4::Align::Center)
                    .tooltip_text(dl_tip)
                    .build();
                {
                    let ctx_dl = ctx_c.clone();
                    let m_dl = m_rc.borrow().clone();
                    let ch_dl = ch.clone();
                    let self_dl = Rc::clone(&self_slot);
                    dl_btn.connect_clicked(move |_| {
                        if dl_status == Some(DownloadStatus::Done) {
                            ctx_dl.toast("Chapter is already available offline");
                            return;
                        }
                        enqueue_chapters(&ctx_dl, &m_dl, std::slice::from_ref(&ch_dl));
                        if let Some(f) = self_dl.borrow().as_ref() {
                            f();
                        }
                    });
                }
                row.add_suffix(&dl_btn);

                let mark_btn = gtk4::Button::builder()
                    .icon_name(if is_completed {
                        "kk-read-symbolic"
                    } else {
                        "kk-unread-symbolic"
                    })
                    .css_classes(["flat"])
                    .valign(gtk4::Align::Center)
                    .tooltip_text(if is_completed {
                        "Mark unread"
                    } else {
                        "Mark read"
                    })
                    .build();
                {
                    let ctx_m = ctx_c.clone();
                    let m_m = m_rc.borrow().clone();
                    let ch_m = ch.clone();
                    let self_m = Rc::clone(&self_slot);
                    mark_btn.connect_clicked(move |_| {
                        let pkey = ReadingProgress::key(&m_m.key(), &ch_m.url);
                        if is_completed {
                            ctx_m.data.borrow_mut().progress.remove(&pkey);
                        } else {
                            save_progress(
                                &mut ctx_m.data.borrow_mut(),
                                ReadingProgress {
                                    manga_key: m_m.key(),
                                    chapter_url: ch_m.url.clone(),
                                    chapter_name: ch_m.name.clone(),
                                    page_index: 0,
                                    page_count: 1,
                                    completed: true,
                                    updated_at_ms: now_ms(),
                                    manga_snapshot: Some(m_m.clone()),
                                    chapter_memo: ch_m.memo.clone(),
                                },
                            );
                        }
                        ctx_m.persist();
                        if let Some(f) = self_m.borrow().as_ref() {
                            f();
                        }
                    });
                }
                row.add_suffix(&mark_btn);

                let ctx_open = ctx_c.clone();
                let m_open = m_rc.borrow().clone();
                let chs_open = list.clone();
                row.connect_activated(move |_| {
                    let mode = ctx_open.data.borrow().prefs.reader_mode;
                    let init_page = chs_open.get(idx).map_or(0, |ch| {
                        resume_page(&ctx_open.data.borrow(), &m_open.key(), &ch.url)
                    });
                    ctx_open.open_reader(ReaderTarget {
                        manga: m_open.clone(),
                        chapters: chs_open.clone(),
                        chapter_index: idx,
                        initial_page: init_page,
                        mode,
                    });
                });
                ch_list.append(&row);
            }
        })
    };
    *render_slot.borrow_mut() = Some(Rc::clone(&render_chapters));
    {
        // Back from the reader: show the progress made there.
        let render = Rc::downgrade(&render_chapters);
        let chapters_rc = Rc::clone(&chapters_rc);
        ch_list.connect_map(move |_| {
            if chapters_rc.borrow().is_empty() {
                return;
            }
            // Idle: rebuilding the rows while they are being mapped is not safe.
            let render = render.clone();
            glib::idle_add_local_once(move || {
                if let Some(render) = render.upgrade() {
                    render();
                }
            });
        });
    }

    {
        let rev = Rc::clone(&reversed_rc);
        let render = Rc::clone(&render_chapters);
        reverse_btn.connect_toggled(move |b| {
            rev.set(b.is_active());
            render();
        });
    }
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let chs_rc = Rc::clone(&chapters_rc);
        let render = Rc::clone(&render_chapters);
        dl_unread_btn.connect_clicked(move |_| {
            let manga = m_rc.borrow().clone();
            let manga_key = manga.key();
            let unread: Vec<ChapterItem> = {
                let data = ctx_c.data.borrow();
                chs_rc
                    .borrow()
                    .iter()
                    .filter(|ch| {
                        let pkey = ReadingProgress::key(&manga_key, &ch.url);
                        !data.progress.get(&pkey).is_some_and(|p| p.completed)
                    })
                    .cloned()
                    .collect()
            };
            if unread.is_empty() {
                ctx_c.toast("No unread chapters to download");
                return;
            }
            enqueue_chapters(&ctx_c, &manga, &unread);
            render();
        });
    }

    // Start Reading / Resume button opens latest-read chapter (or oldest if unread).
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let chs_rc = Rc::clone(&chapters_rc);
        read_btn.connect_clicked(move |_| {
            let list = chs_rc.borrow().clone();
            if list.is_empty() {
                return;
            }
            let manga = m_rc.borrow().clone();
            let manga_key = manga.key();
            let mode = ctx_c.data.borrow().prefs.reader_mode;
            let resume = {
                let data = ctx_c.data.borrow();
                list.iter()
                    .enumerate()
                    .filter_map(|(i, ch)| {
                        data.progress
                            .get(&ReadingProgress::key(&manga_key, &ch.url))
                            .map(|p| (i, p.clone()))
                    })
                    .max_by_key(|(_, p)| p.updated_at_ms)
            };
            let (idx, initial_page) = match resume {
                Some((i, p)) if !p.completed => (i, p.page_index),
                Some((i, _)) if i > 0 => (i - 1, 0),
                Some((i, _)) => (i, 0),
                None => (list.len() - 1, 0),
            };
            ctx_c.open_reader(ReaderTarget {
                manga,
                chapters: list,
                chapter_index: idx,
                initial_page,
                mode,
            });
        });
    }

    // Show cached details + chapters immediately while refreshing in the background.
    if let Some((cached_manga, cached_chapters)) = ctx.cache.load_details(&initial.key()) {
        let merged = {
            let mut cur = current_manga.borrow().clone();
            if cached_manga
                .author
                .as_deref()
                .is_some_and(|s| !s.is_empty())
            {
                cur.author = cached_manga.author;
            }
            if cached_manga
                .artist
                .as_deref()
                .is_some_and(|s| !s.is_empty())
            {
                cur.artist = cached_manga.artist;
            }
            if cached_manga
                .description
                .as_deref()
                .is_some_and(|s| !s.is_empty())
            {
                cur.description = cached_manga.description;
            }
            if cached_manga.genre.as_deref().is_some_and(|s| !s.is_empty()) {
                cur.genre = cached_manga.genre;
            }
            if cached_manga
                .thumbnail_url
                .as_deref()
                .is_some_and(|s| !s.is_empty())
            {
                cur.thumbnail_url = cached_manga.thumbnail_url;
            }
            if cached_manga.status != 0 {
                cur.status = cached_manga.status;
            }
            if cur.memo.is_none() {
                cur.memo = cached_manga.memo;
            }
            cur
        };
        populate_meta(&merged);
        *current_manga.borrow_mut() = merged;
        if !cached_chapters.is_empty() {
            read_btn.set_sensitive(true);
            *chapters_rc.borrow_mut() = cached_chapters;
            render_chapters();
        }
    }

    // Fetch details + chapters from JVM sidecar in background
    {
        let sidecar = ctx.sidecar_client();
        let pkg = initial.package_name.clone();
        let src_id = initial.source_id.clone();
        let mut manga = initial.clone();
        let ctx_done = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let chs_rc = Rc::clone(&chapters_rc);
        let render = Rc::clone(&render_chapters);
        let ch_spinner_c = ch_spinner.clone();
        let read_btn_c = read_btn.clone();
        let pane_weak = toolbar_view.downgrade();
        let retry_manga = initial.clone();

        spawn_bg(
            move || {
                let mut det = sidecar.details(&pkg, &src_id, MangaRef::from(&manga));
                if let Ok(det) = &mut det {
                    det.memo = det.memo.take().or_else(|| manga.memo.take());
                    manga.memo.clone_from(&det.memo);
                }
                let chs = sidecar.chapters(&pkg, &src_id, MangaRef::from(&manga));
                (det, chs)
            },
            move |(det_res, ch_res)| {
                ch_spinner_c.stop();
                ch_spinner_c.set_visible(false);
                if let Ok(mut det) = det_res {
                    let prev_cats = m_rc.borrow().category_ids.clone();
                    det.category_ids = prev_cats;
                    populate_meta(&det);
                    ctx_done.remember_memo(&det);
                    *m_rc.borrow_mut() = det;
                }
                match ch_res {
                    Ok(chs) => {
                        let saved_manga = m_rc.borrow().clone();
                        ctx_done.cache.save_details(&saved_manga, &chs);
                        read_btn_c.set_sensitive(!chs.is_empty());
                        if chs != *chs_rc.borrow() {
                            *chs_rc.borrow_mut() = chs;
                            render();
                        }
                    }
                    Err(err) => {
                        let ctx_retry = ctx_done.clone();
                        let pane_weak = pane_weak.clone();
                        let retry_manga = retry_manga.clone();
                        browser_session::report_source_error(
                            &ctx_done,
                            "Chapters failed",
                            &err,
                            move || {
                                if pane_weak.upgrade().is_some_and(|p| p.parent().is_some()) {
                                    ctx_retry.open_details(retry_manga.clone());
                                }
                            },
                        );
                    }
                }
            },
        );
    }

    ctx.show_details_pane(&toolbar_view);
}

/// The row text and tooltip for a chapter uploaded at `uploaded_ms` (unix
/// milliseconds), in the time zone of `now`. `None` when the source gave no
/// date (0) or one more than two days ahead.
fn release_date(uploaded_ms: i64, now: &glib::DateTime) -> Option<(String, String)> {
    /// Clock and time zone slack before a future date counts as wrong.
    const FUTURE_SLACK_SECS: i64 = 2 * 86_400;

    let secs = uploaded_ms / 1000;
    if uploaded_ms <= 0 || secs > now.to_unix() + FUTURE_SLACK_SECS {
        return None;
    }
    let uploaded = glib::DateTime::from_unix_utc(secs)
        .ok()?
        .to_timezone(&now.timezone())
        .ok()?;
    let short = match day_number(now)? - day_number(&uploaded)? {
        i64::MIN..=0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        days @ 2..=7 => format!("{days} days ago"),
        _ => uploaded.format("%-d %b %Y").ok()?.to_string(),
    };
    let full = uploaded.format("%-d %B %Y, %H:%M").ok()?.to_string();
    Some((short, full))
}

/// Counts calendar days, so "yesterday" follows midnight and not 24 hours.
fn day_number(date: &glib::DateTime) -> Option<i64> {
    let (year, month, day) = date.ymd();
    let midnight = glib::DateTime::from_utc(year, month, day, 0, 0, 0.0).ok()?;
    Some(midnight.to_unix().div_euclid(86_400))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(year: i32, month: i32, day: i32, hour: i32) -> glib::DateTime {
        glib::DateTime::from_utc(year, month, day, hour, 0, 0.0).expect("a valid test date")
    }

    #[test]
    fn release_date_wording() {
        let now = utc(2026, 12, 22, 1);
        let short = |date: glib::DateTime| release_date(date.to_unix() * 1000, &now).map(|d| d.0);

        assert_eq!(short(utc(2026, 12, 22, 0)).as_deref(), Some("today"));
        assert_eq!(short(utc(2026, 12, 23, 0)).as_deref(), Some("today"));
        // Two hours earlier, but on the previous calendar day.
        assert_eq!(short(utc(2026, 12, 21, 23)).as_deref(), Some("yesterday"));
        assert_eq!(short(utc(2026, 12, 20, 12)).as_deref(), Some("2 days ago"));
        assert_eq!(short(utc(2026, 12, 15, 0)).as_deref(), Some("7 days ago"));
        assert_eq!(short(utc(2026, 12, 14, 23)).as_deref(), Some("14 Dec 2026"));
        assert_eq!(short(utc(2025, 1, 3, 0)).as_deref(), Some("3 Jan 2025"));
        assert_eq!(short(utc(2027, 1, 1, 0)), None);
        assert_eq!(release_date(0, &now), None);
        assert_eq!(release_date(-1, &now), None);
        assert_eq!(release_date(i64::MAX, &now), None);
    }

    #[test]
    fn release_date_tooltip_has_date_and_time() {
        let full = release_date(
            utc(2026, 12, 21, 14).to_unix() * 1000,
            &utc(2026, 12, 22, 1),
        )
        .map(|d| d.1);
        assert_eq!(full.as_deref(), Some("21 December 2026, 14:00"));
    }
}
