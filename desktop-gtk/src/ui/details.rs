//! Inline right-pane manga details with library toggle, categories, and chapter list.

use crate::app::{AppCtx, ReaderTarget, load_cover_async, spawn_bg};
use crate::model::{ChapterItem, DownloadStatus, MangaItem, ReadingProgress};
use crate::store::{now_ms, remove_library_manga, save_progress, upsert_library_manga};
use crate::ui::downloads::{chapter_download_status, enqueue_chapters};
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub fn show_manga_details(ctx: &AppCtx, initial: MangaItem) {
    let toolbar_view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    header.set_title_widget(Some(&adw::WindowTitle::new(
        &initial.title,
        &initial.source_name,
    )));
    let close_btn = gtk4::Button::builder()
        .icon_name("window-close-symbolic")
        .css_classes(["flat"])
        .tooltip_text("Close details pane")
        .build();
    {
        let ctx_cl = ctx.clone();
        close_btn.connect_clicked(move |_| ctx_cl.close_right_pane());
    }
    header.pack_end(&close_btn);
    toolbar_view.add_top_bar(&header);

    let scroll = gtk4::ScrolledWindow::builder().vexpand(true).build();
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
    let cover_frame = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    cover_frame.set_size_request(156, 212);
    cover_frame.set_hexpand(false);
    cover_frame.set_vexpand(false);
    cover_frame.set_halign(gtk4::Align::Start);
    cover_frame.set_valign(gtk4::Align::Start);
    cover_frame.set_overflow(gtk4::Overflow::Hidden);
    cover_frame.add_css_class("manga-cover-frame");

    let cover = gtk4::Picture::new();
    cover.set_size_request(156, 212);
    cover.set_content_fit(gtk4::ContentFit::Cover);
    cover.set_can_shrink(true);
    cover.add_css_class("manga-cover");
    load_cover_async(ctx, &initial, &cover);
    cover_frame.append(&cover);
    hero.append(&cover_frame);

    let meta = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    meta.set_hexpand(true);

    let title_lbl = gtk4::Label::new(Some(&initial.title));
    title_lbl.set_xalign(0.0);
    title_lbl.set_wrap(true);
    title_lbl.add_css_class("title-2");
    meta.append(&title_lbl);

    let sub_lbl = gtk4::Label::new(Some(&format!(
        "{} • {}",
        initial.source_name,
        initial.status_label()
    )));
    sub_lbl.set_xalign(0.0);
    sub_lbl.add_css_class("dim-label");
    meta.append(&sub_lbl);

    let author_lbl = gtk4::Label::new(None);
    author_lbl.set_xalign(0.0);
    author_lbl.set_wrap(true);
    meta.append(&author_lbl);

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    actions.set_margin_top(6);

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
    actions.append(&lib_btn);

    let cat_btn = gtk4::Button::builder()
        .label("Categories")
        .icon_name("folder-symbolic")
        .build();
    actions.append(&cat_btn);

    let read_btn = gtk4::Button::builder()
        .label("Start Reading")
        .css_classes(["accent"])
        .sensitive(false)
        .build();
    actions.append(&read_btn);

    meta.append(&actions);
    hero.append(&meta);
    content.append(&hero);

    let desc_lbl = gtk4::Label::new(None);
    desc_lbl.set_xalign(0.0);
    desc_lbl.set_wrap(true);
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
    ch_header.append(&dl_unread_btn);

    let reverse_btn = gtk4::ToggleButton::with_label("Reverse order");
    ch_header.append(&reverse_btn);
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
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&ch.name))
                    .subtitle(glib::markup_escape_text(&subtitle))
                    .activatable(true)
                    .build();

                let dl_status = chapter_download_status(&ctx_c, &manga_key, &ch.url);
                let (dl_icon, dl_tip) = match dl_status {
                    Some(DownloadStatus::Done) => ("emblem-ok-symbolic", "Downloaded (offline)"),
                    Some(DownloadStatus::Queued | DownloadStatus::Downloading) => {
                        ("folder-download-symbolic", "Download in progress…")
                    }
                    Some(DownloadStatus::Failed) => ("view-refresh-symbolic", "Retry download"),
                    None => (
                        "folder-download-symbolic",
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
                        "object-select-symbolic"
                    } else {
                        "checkbox-symbolic"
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
                let init_page = progress
                    .filter(|p| !p.completed)
                    .map(|p| p.page_index)
                    .unwrap_or(0);
                row.connect_activated(move |_| {
                    let mode = ctx_open.data.borrow().prefs.reader_mode;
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

    // Fetch details + chapters from JVM sidecar in background
    {
        let sidecar = ctx.sidecar_client();
        let pkg = initial.package_name.clone();
        let src_id = initial.source_id.clone();
        let url = initial.url.clone();
        let title = initial.title.clone();
        let ctx_done = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let chs_rc = Rc::clone(&chapters_rc);
        let render = Rc::clone(&render_chapters);
        let ch_spinner_c = ch_spinner.clone();
        let read_btn_c = read_btn.clone();

        spawn_bg(
            move || {
                let det = sidecar.details(&pkg, &src_id, &url, &title);
                let chs = sidecar.chapters(&pkg, &src_id, &url, &title);
                (det, chs)
            },
            move |(det_res, ch_res)| {
                ch_spinner_c.stop();
                ch_spinner_c.set_visible(false);
                if let Ok(mut det) = det_res {
                    let prev_cats = m_rc.borrow().category_ids.clone();
                    det.category_ids = prev_cats;
                    populate_meta(&det);
                    *m_rc.borrow_mut() = det;
                }
                match ch_res {
                    Ok(chs) => {
                        read_btn_c.set_sensitive(!chs.is_empty());
                        *chs_rc.borrow_mut() = chs;
                        render();
                    }
                    Err(err) => {
                        ctx_done.toast(&format!("Chapters failed: {err}"));
                    }
                }
            },
        );
    }

    ctx.show_details_pane(&toolbar_view);
}
