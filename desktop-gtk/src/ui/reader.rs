//! Inline right-pane (and optional pop-out) GTK4 reader with Auto Webtoon/Paged detection,
//! L→R / R→L reading direction, and image fit/scale modes.

use crate::app::{AppCtx, ReaderTarget, apply_decoded_image, decode_image_file, plural, spawn_bg};
use crate::model::{PageItem, ReaderMode, ReaderScale, ReadingDirection, ReadingProgress};
use crate::store::{now_ms, save_progress};
use gtk4::gdk;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Opens the reader inside the right-hand inline pane (two-pane layout).
pub fn open_reader_window(ctx: &AppCtx, target: ReaderTarget) {
    let widget = build_reader_widget(ctx, target, false);
    ctx.show_reader_pane(&widget);
}

/// Opens the reader in a dedicated standalone window (triggered by Pop-out button).
fn open_reader_popout(ctx: &AppCtx, target: ReaderTarget) {
    let win = adw::Window::builder()
        .title(&target.manga.title)
        .default_width(1100)
        .default_height(840)
        .transient_for(&ctx.window)
        .build();
    let widget = build_reader_widget(ctx, target, true);
    win.set_content(Some(&widget));

    let key_ctrl = gtk4::EventControllerKey::new();
    let win_c = win.clone();
    key_ctrl.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            win_c.close();
            gtk4::glib::Propagation::Stop
        } else {
            gtk4::glib::Propagation::Proceed
        }
    });
    win.add_controller(key_ctrl);
    win.present();
}

fn build_reader_widget(ctx: &AppCtx, target: ReaderTarget, is_popout: bool) -> adw::ToolbarView {
    let tv = adw::ToolbarView::new();
    tv.set_vexpand(true);
    tv.set_hexpand(true);

    let header = adw::HeaderBar::new();
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(is_popout);

    if !is_popout {
        let back_btn = gtk4::Button::builder()
            .icon_name("go-previous-symbolic")
            .css_classes(["flat"])
            .tooltip_text("Back to details")
            .build();
        let ctx_bk = ctx.clone();
        back_btn.connect_clicked(move |_| ctx_bk.back_to_details_pane());
        header.pack_start(&back_btn);
    }

    let title_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    title_box.set_halign(gtk4::Align::Start);
    title_box.set_valign(gtk4::Align::Center);
    title_box.set_margin_start(6);
    let manga_lbl = gtk4::Label::new(Some(&target.manga.title));
    manga_lbl.add_css_class("heading");
    manga_lbl.set_xalign(0.0);
    manga_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let ch_lbl = gtk4::Label::new(None);
    ch_lbl.add_css_class("caption");
    ch_lbl.add_css_class("dim-label");
    ch_lbl.set_xalign(0.0);
    ch_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    title_box.append(&manga_lbl);
    title_box.append(&ch_lbl);
    header.pack_start(&title_box);
    // Keep title_widget empty so AdwHeaderBar does not center-float the window title.
    header.set_title_widget(Some(&gtk4::Box::new(gtk4::Orientation::Horizontal, 0)));

    let mode_dd = gtk4::DropDown::new(
        Some(gtk4::StringList::new(&[
            ReaderMode::Auto.label(),
            ReaderMode::Webtoon.label(),
            ReaderMode::SinglePage.label(),
            ReaderMode::DoublePage.label(),
        ])),
        gtk4::Expression::NONE,
    );
    mode_dd.set_selected(match target.mode {
        ReaderMode::Auto => 0,
        ReaderMode::Webtoon => 1,
        ReaderMode::SinglePage => 2,
        ReaderMode::DoublePage => 3,
    });
    mode_dd.set_tooltip_text(Some("Reading mode"));

    let initial_dir = ctx.data.borrow().prefs.reading_direction;
    let dir_dd = gtk4::DropDown::new(
        Some(gtk4::StringList::new(&[
            ReadingDirection::LeftToRight.label(),
            ReadingDirection::RightToLeft.label(),
        ])),
        gtk4::Expression::NONE,
    );
    dir_dd.set_selected(match initial_dir {
        ReadingDirection::LeftToRight => 0,
        ReadingDirection::RightToLeft => 1,
    });
    dir_dd.set_tooltip_text(Some("Paged reading direction"));

    let initial_scale = ctx.data.borrow().prefs.reader_scale;
    let scale_dd = gtk4::DropDown::new(
        Some(gtk4::StringList::new(&[
            ReaderScale::FitWidth.label(),
            ReaderScale::FitHeight.label(),
            ReaderScale::FitPage.label(),
            ReaderScale::Original.label(),
        ])),
        gtk4::Expression::NONE,
    );
    scale_dd.set_selected(match initial_scale {
        ReaderScale::FitWidth => 0,
        ReaderScale::FitHeight => 1,
        ReaderScale::FitPage => 2,
        ReaderScale::Original => 3,
    });
    scale_dd.set_tooltip_text(Some("Image scaling / fit"));

    if !is_popout {
        let close_btn = gtk4::Button::builder()
            .icon_name("window-close-symbolic")
            .css_classes(["flat"])
            .tooltip_text("Close pane")
            .build();
        let ctx_cl = ctx.clone();
        close_btn.connect_clicked(move |_| ctx_cl.close_right_pane());
        header.pack_end(&close_btn);
    }

    let popout_btn = gtk4::Button::builder()
        .icon_name("window-new-symbolic")
        .css_classes(["flat"])
        .tooltip_text("Open in separate window")
        .visible(!is_popout)
        .build();
    header.pack_end(&popout_btn);
    header.pack_end(&scale_dd);
    header.pack_end(&dir_dd);
    header.pack_end(&mode_dd);
    tv.add_top_bar(&header);

    // Bottom navigation bar
    let bottom = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    bottom.set_margin_start(12);
    bottom.set_margin_end(12);
    bottom.set_margin_top(6);
    bottom.set_margin_bottom(6);

    let prev_ch_btn = gtk4::Button::with_label("Prev Ch");
    let prev_pg_btn = gtk4::Button::with_label("← Prev");
    let page_lbl = gtk4::Label::new(Some("Loading…"));
    page_lbl.set_hexpand(true);
    let next_pg_btn = gtk4::Button::with_label("Next →");
    let next_ch_btn = gtk4::Button::with_label("Next Ch");

    bottom.append(&prev_ch_btn);
    bottom.append(&prev_pg_btn);
    bottom.append(&page_lbl);
    bottom.append(&next_pg_btn);
    bottom.append(&next_ch_btn);
    tv.add_bottom_bar(&bottom);

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .css_classes(["reader-canvas"])
        .build();
    let container = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    container.set_halign(gtk4::Align::Center);
    container.set_valign(gtk4::Align::Start);
    scroll.set_child(Some(&container));
    tv.set_content(Some(&scroll));

    let ch_idx = Rc::new(Cell::new(target.chapter_index));
    let cur_page = Rc::new(Cell::new(target.initial_page));
    let mode_rc = Rc::new(Cell::new(target.mode));
    let detected_mode_rc = Rc::new(Cell::new(ReaderMode::Webtoon));
    let dir_rc = Rc::new(Cell::new(initial_dir));
    let scale_rc = Rc::new(Cell::new(initial_scale));
    let pages_rc: Rc<RefCell<Vec<PageItem>>> = Rc::new(RefCell::new(Vec::new()));
    let chapters = target.chapters;
    let manga = target.manga;

    let effective_mode = {
        let mode_rc = Rc::clone(&mode_rc);
        let det_rc = Rc::clone(&detected_mode_rc);
        Rc::new(move || match mode_rc.get() {
            ReaderMode::Auto => det_rc.get(),
            other => other,
        })
    };

    let update_dir_controls = {
        let dir_dd = dir_dd.clone();
        let dir_rc = Rc::clone(&dir_rc);
        let prev_pg_btn = prev_pg_btn.clone();
        let next_pg_btn = next_pg_btn.clone();
        let eff = Rc::clone(&effective_mode);
        Rc::new(move || {
            let paged = eff() != ReaderMode::Webtoon;
            dir_dd.set_visible(paged);
            if paged && dir_rc.get() == ReadingDirection::RightToLeft {
                prev_pg_btn.set_label("← Next");
                next_pg_btn.set_label("Prev →");
            } else {
                prev_pg_btn.set_label("← Prev");
                next_pg_btn.set_label("Next →");
            }
        })
    };

    let persist_prog = {
        let ctx_c = ctx.clone();
        let manga_c = manga.clone();
        let chs = chapters.clone();
        let ch_idx = Rc::clone(&ch_idx);
        let cur_page = Rc::clone(&cur_page);
        let pages_rc = Rc::clone(&pages_rc);
        Rc::new(move || {
            let total = pages_rc.borrow().len();
            if total == 0 {
                return;
            }
            let Some(ch) = chs.get(ch_idx.get()) else {
                return;
            };
            let idx = cur_page.get().min(total - 1);
            save_progress(
                &mut ctx_c.data.borrow_mut(),
                ReadingProgress {
                    manga_key: manga_c.key(),
                    chapter_url: ch.url.clone(),
                    chapter_name: ch.name.clone(),
                    page_index: idx,
                    page_count: total,
                    completed: idx + 1 >= total,
                    updated_at_ms: now_ms(),
                    manga_snapshot: Some(manga_c.clone()),
                    chapter_memo: ch.memo.clone(),
                },
            );
            ctx_c.persist();
        })
    };

    let render_pages = {
        let container = container.clone();
        let page_lbl = page_lbl.clone();
        let pages_rc = Rc::clone(&pages_rc);
        let cur_page = Rc::clone(&cur_page);
        let mode_rc = Rc::clone(&mode_rc);
        let dir_rc = Rc::clone(&dir_rc);
        let scale_rc = Rc::clone(&scale_rc);
        let eff = Rc::clone(&effective_mode);
        let update_dir = Rc::clone(&update_dir_controls);
        let ctx_c = ctx.clone();
        let manga_c = manga.clone();
        let persist = Rc::clone(&persist_prog);
        let scroll_c = scroll.clone();

        Rc::new(move || {
            while let Some(c) = container.first_child() {
                container.remove(&c);
            }
            update_dir();
            let pages = pages_rc.borrow().clone();
            if pages.is_empty() {
                page_lbl.set_text("No pages");
                return;
            }
            let chosen = mode_rc.get();
            let mode = eff();
            let scale = scale_rc.get();
            let dir = dir_rc.get();
            let idx = cur_page.get().min(pages.len() - 1);
            cur_page.set(idx);
            let pkg = manga_c.package_name.clone();
            let src_id = manga_c.source_id.clone();

            let pane_w = if scroll_c.width() > 240 {
                scroll_c.width()
            } else {
                900
            };
            let pane_h = if scroll_c.height() > 240 {
                scroll_c.height()
            } else {
                720
            };

            let load_pic = |page: &PageItem, target_w: i32, target_h: i32| -> gtk4::Picture {
                let pic = gtk4::Picture::new();
                let is_original = scale == ReaderScale::Original;
                pic.set_can_shrink(!is_original);
                pic.set_hexpand(false);
                pic.set_halign(gtk4::Align::Center);
                let is_webtoon = mode == ReaderMode::Webtoon;
                // Keep each page at its own width in a vertical Webtoon box so one wider
                // sibling (e.g. a banner) cannot stretch narrower pages across the container.
                pic.set_content_fit(if is_webtoon && !is_original {
                    gtk4::ContentFit::Fill
                } else if is_original {
                    gtk4::ContentFit::ScaleDown
                } else {
                    gtk4::ContentFit::Contain
                });
                if is_webtoon {
                    pic.set_valign(gtk4::Align::Start);
                }
                if scale == ReaderScale::FitPage && !is_webtoon {
                    pic.set_vexpand(true);
                    pic.set_hexpand(true);
                }
                let sidecar = ctx_c.sidecar_client();
                let url = page.image_url.clone();
                let p_pkg = pkg.clone();
                let p_src = src_id.clone();
                let cache_key = format!(
                    "page_{}_{}_{:016x}",
                    manga_c.source_id,
                    page.index,
                    fnv1a_hash(&url)
                );
                let pic_weak = pic.downgrade();
                spawn_bg(
                    move || {
                        if let Some(local_path) = url.strip_prefix("file://") {
                            return decode_image_file(local_path);
                        }
                        let reply = sidecar.fetch_image(&p_pkg, &p_src, &url, &cache_key)?;
                        decode_image_file(&reply.path)
                    },
                    move |res| {
                        if let Ok(img) = res
                            && let Some(p) = pic_weak.upgrade()
                        {
                            if img.width > 0 && img.height > 0 {
                                let (w, h) = match scale {
                                    ReaderScale::Original => (img.width, img.height),
                                    ReaderScale::FitWidth => {
                                        let sh = ((target_w as f64) * (img.height as f64)
                                            / (img.width as f64))
                                            .round()
                                            as i32;
                                        (target_w, sh.max(1))
                                    }
                                    ReaderScale::FitHeight => {
                                        let sw = ((target_h as f64) * (img.width as f64)
                                            / (img.height as f64))
                                            .round()
                                            as i32;
                                        (sw.max(1), target_h)
                                    }
                                    ReaderScale::FitPage => {
                                        if is_webtoon {
                                            let sh = ((target_w as f64) * (img.height as f64)
                                                / (img.width as f64))
                                                .round()
                                                as i32;
                                            (target_w, sh.max(1))
                                        } else {
                                            (target_w, target_h)
                                        }
                                    }
                                };
                                p.set_size_request(w, h);
                            }
                            apply_decoded_image(&p, img);
                        }
                    },
                );
                pic
            };

            let auto_tag = if chosen == ReaderMode::Auto {
                format!("Auto → {}", mode.label())
            } else {
                mode.label().to_owned()
            };

            match mode {
                ReaderMode::Webtoon | ReaderMode::Auto => {
                    container.set_orientation(gtk4::Orientation::Vertical);
                    container.set_spacing(0);
                    let w = pane_w.clamp(360, 1100);
                    for page in &pages {
                        container.append(&load_pic(page, w, pane_h));
                    }
                    page_lbl.set_text(&format!("{} ({auto_tag})", plural(pages.len(), "page")));
                }
                ReaderMode::SinglePage => {
                    container.set_orientation(gtk4::Orientation::Vertical);
                    container.set_spacing(0);
                    let w = (pane_w - 16).max(320);
                    let h = (pane_h - 16).max(320);
                    container.append(&load_pic(&pages[idx], w, h));
                    page_lbl.set_text(&format!("Page {} / {} ({auto_tag})", idx + 1, pages.len()));
                    scroll_c.vadjustment().set_value(0.0);
                }
                ReaderMode::DoublePage => {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    row.set_halign(gtk4::Align::Center);
                    row.set_valign(gtk4::Align::Center);
                    let half_w = ((pane_w - 32) / 2).max(240);
                    let h = (pane_h - 16).max(320);
                    if idx + 1 < pages.len() {
                        let (left, right) = if dir == ReadingDirection::RightToLeft {
                            (&pages[idx + 1], &pages[idx])
                        } else {
                            (&pages[idx], &pages[idx + 1])
                        };
                        let lp = load_pic(left, half_w, h);
                        lp.set_valign(gtk4::Align::Center);
                        let rp = load_pic(right, half_w, h);
                        rp.set_valign(gtk4::Align::Center);
                        row.append(&lp);
                        row.append(&rp);
                        page_lbl.set_text(&format!(
                            "Pages {}–{} / {} ({auto_tag})",
                            idx + 1,
                            idx + 2,
                            pages.len()
                        ));
                    } else {
                        let sp = load_pic(&pages[idx], half_w, h);
                        sp.set_valign(gtk4::Align::Center);
                        row.append(&sp);
                        page_lbl.set_text(&format!(
                            "Page {} / {} ({auto_tag})",
                            idx + 1,
                            pages.len()
                        ));
                    }
                    container.append(&row);
                    scroll_c.vadjustment().set_value(0.0);
                }
            }
            persist();
        })
    };

    let load_chapter = {
        let ch_idx = Rc::clone(&ch_idx);
        let cur_page = Rc::clone(&cur_page);
        let pages_rc = Rc::clone(&pages_rc);
        let mode_rc = Rc::clone(&mode_rc);
        let detected_mode_rc = Rc::clone(&detected_mode_rc);
        let ch_lbl = ch_lbl.clone();
        let page_lbl = page_lbl.clone();
        let chs = chapters.clone();
        let ctx_c = ctx.clone();
        let manga_c = manga.clone();
        let render = Rc::clone(&render_pages);
        Rc::new(move |new_idx: usize, start_page: usize| {
            let Some(ch) = chs.get(new_idx).cloned() else {
                return;
            };
            ch_idx.set(new_idx);
            cur_page.set(start_page);
            ch_lbl.set_text(&ch.name);
            page_lbl.set_text("Loading pages…");
            let sidecar = ctx_c.sidecar_client();
            let pkg = manga_c.package_name.clone();
            let src_id = manga_c.source_id.clone();
            let pages_rc = Rc::clone(&pages_rc);
            let render = Rc::clone(&render);
            let ctx_err = ctx_c.clone();
            let want_auto = mode_rc.get() == ReaderMode::Auto;
            let det_rc = Rc::clone(&detected_mode_rc);
            let ch_url = ch.url.clone();
            let ch_memo = ch.memo.clone();
            let manga_url = manga_c.url.clone();
            let manga_title = manga_c.title.clone();

            let manga_key = manga_c.key();
            let offline_paths = crate::ui::downloads::offline_page_paths(&manga_key, &ch_url);

            if let Some(paths) = offline_paths {
                ch_lbl.set_text(&format!("{} • Offline", ch.name));
                let pages: Vec<PageItem> = paths
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| PageItem {
                        index: i as i32,
                        url: String::new(),
                        image_url: format!("file://{p}"),
                    })
                    .collect();
                *pages_rc.borrow_mut() = pages;
                render();
                return;
            }

            spawn_bg(
                move || {
                    let pages = match sidecar.pages(&pkg, &src_id, &ch_url, ch_memo.as_ref()) {
                        Ok(p) => p,
                        Err(first_err) => {
                            let msg = first_err.to_string();
                            if msg.contains("Refresh Chapter List") || ch_memo.is_none() {
                                let fresh_memo = sidecar
                                    .chapters(&pkg, &src_id, &manga_url, &manga_title)
                                    .ok()
                                    .and_then(|list| {
                                        list.into_iter()
                                            .find(|c| c.url == ch_url)
                                            .and_then(|c| c.memo)
                                    });
                                if fresh_memo.is_some() {
                                    sidecar.pages(&pkg, &src_id, &ch_url, fresh_memo.as_ref())?
                                } else {
                                    return Err(first_err);
                                }
                            } else {
                                return Err(first_err);
                            }
                        }
                    };
                    let detected = if want_auto {
                        detect_reading_mode(&sidecar, &pkg, &src_id, &pages)
                    } else {
                        ReaderMode::Webtoon
                    };
                    Ok::<_, anyhow::Error>((pages, detected))
                },
                move |res| match res {
                    Ok((pages, detected)) => {
                        if want_auto {
                            det_rc.set(detected);
                        }
                        *pages_rc.borrow_mut() = pages;
                        render();
                    }
                    Err(err) => {
                        ctx_err.toast(&format!("Failed to load pages: {err}"));
                    }
                },
            );
        })
    };

    {
        let ctx_c = ctx.clone();
        let mode_rc = Rc::clone(&mode_rc);
        let render = Rc::clone(&render_pages);
        mode_dd.connect_selected_notify(move |dd| {
            let m = match dd.selected() {
                1 => ReaderMode::Webtoon,
                2 => ReaderMode::SinglePage,
                3 => ReaderMode::DoublePage,
                _ => ReaderMode::Auto,
            };
            mode_rc.set(m);
            ctx_c.data.borrow_mut().prefs.reader_mode = m;
            ctx_c.persist();
            render();
        });
    }
    {
        let ctx_c = ctx.clone();
        let dir_rc = Rc::clone(&dir_rc);
        let render = Rc::clone(&render_pages);
        dir_dd.connect_selected_notify(move |dd| {
            let d = match dd.selected() {
                1 => ReadingDirection::RightToLeft,
                _ => ReadingDirection::LeftToRight,
            };
            dir_rc.set(d);
            ctx_c.data.borrow_mut().prefs.reading_direction = d;
            ctx_c.persist();
            render();
        });
    }
    {
        let ctx_c = ctx.clone();
        let scale_rc = Rc::clone(&scale_rc);
        let render = Rc::clone(&render_pages);
        scale_dd.connect_selected_notify(move |dd| {
            let s = match dd.selected() {
                1 => ReaderScale::FitHeight,
                2 => ReaderScale::FitPage,
                3 => ReaderScale::Original,
                _ => ReaderScale::FitWidth,
            };
            scale_rc.set(s);
            ctx_c.data.borrow_mut().prefs.reader_scale = s;
            ctx_c.persist();
            render();
        });
    }
    {
        let ctx_p = ctx.clone();
        let manga_p = manga.clone();
        let chs_p = chapters.clone();
        let ci = Rc::clone(&ch_idx);
        let cp = Rc::clone(&cur_page);
        let m_rc = Rc::clone(&mode_rc);
        popout_btn.connect_clicked(move |_| {
            open_reader_popout(
                &ctx_p,
                ReaderTarget {
                    manga: manga_p.clone(),
                    chapters: chs_p.clone(),
                    chapter_index: ci.get(),
                    initial_page: cp.get(),
                    mode: m_rc.get(),
                },
            );
        });
    }

    let step_page = {
        let cur_page = Rc::clone(&cur_page);
        let pages_rc = Rc::clone(&pages_rc);
        let eff = Rc::clone(&effective_mode);
        let render = Rc::clone(&render_pages);
        Rc::new(move |dir: isize| {
            let len = pages_rc.borrow().len();
            if len == 0 {
                return;
            }
            let step = if eff() == ReaderMode::DoublePage {
                2
            } else {
                1
            };
            let next = (cur_page.get() as isize + dir * step).clamp(0, (len - 1) as isize) as usize;
            cur_page.set(next);
            render();
        })
    };

    // Left/Right buttons respect ReadingDirection when in paged mode.
    {
        let s = Rc::clone(&step_page);
        let dir_rc = Rc::clone(&dir_rc);
        let eff = Rc::clone(&effective_mode);
        prev_pg_btn.connect_clicked(move |_| {
            let delta =
                if eff() != ReaderMode::Webtoon && dir_rc.get() == ReadingDirection::RightToLeft {
                    1
                } else {
                    -1
                };
            s(delta);
        });
    }
    {
        let s = Rc::clone(&step_page);
        let dir_rc = Rc::clone(&dir_rc);
        let eff = Rc::clone(&effective_mode);
        next_pg_btn.connect_clicked(move |_| {
            let delta =
                if eff() != ReaderMode::Webtoon && dir_rc.get() == ReadingDirection::RightToLeft {
                    -1
                } else {
                    1
                };
            s(delta);
        });
    }
    {
        let lc = Rc::clone(&load_chapter);
        let ci = Rc::clone(&ch_idx);
        let total = chapters.len();
        prev_ch_btn.connect_clicked(move |_| {
            let idx = ci.get();
            if idx + 1 < total {
                lc(idx + 1, 0);
            }
        });
    }
    {
        let lc = Rc::clone(&load_chapter);
        let ci = Rc::clone(&ch_idx);
        next_ch_btn.connect_clicked(move |_| {
            let idx = ci.get();
            if idx > 0 {
                lc(idx - 1, 0);
            }
        });
    }

    let key_ctrl = gtk4::EventControllerKey::new();
    let s_key = Rc::clone(&step_page);
    let dir_key = Rc::clone(&dir_rc);
    let eff_key = Rc::clone(&effective_mode);
    let lc_key = Rc::clone(&load_chapter);
    let ci_key = Rc::clone(&ch_idx);
    let ch_total = chapters.len();
    let ctx_esc = ctx.clone();
    key_ctrl.connect_key_pressed(move |_, key, _, _| {
        let rtl =
            eff_key() != ReaderMode::Webtoon && dir_key.get() == ReadingDirection::RightToLeft;
        match key {
            gdk::Key::Right => {
                s_key(if rtl { -1 } else { 1 });
                gtk4::glib::Propagation::Stop
            }
            gdk::Key::Left => {
                s_key(if rtl { 1 } else { -1 });
                gtk4::glib::Propagation::Stop
            }
            gdk::Key::Page_Down | gdk::Key::space => {
                s_key(1);
                gtk4::glib::Propagation::Stop
            }
            gdk::Key::Page_Up => {
                s_key(-1);
                gtk4::glib::Propagation::Stop
            }
            gdk::Key::bracketleft => {
                let idx = ci_key.get();
                if idx + 1 < ch_total {
                    lc_key(idx + 1, 0);
                }
                gtk4::glib::Propagation::Stop
            }
            gdk::Key::bracketright => {
                let idx = ci_key.get();
                if idx > 0 {
                    lc_key(idx - 1, 0);
                }
                gtk4::glib::Propagation::Stop
            }
            gdk::Key::Escape if !is_popout => {
                ctx_esc.back_to_details_pane();
                gtk4::glib::Propagation::Stop
            }
            _ => gtk4::glib::Propagation::Proceed,
        }
    });
    tv.add_controller(key_ctrl);

    load_chapter(target.chapter_index, target.initial_page);
    tv
}

/// Samples content pages (indices 1, 2, 3 to skip scanlator credit banners on page 0)
/// and picks Webtoon when a majority are tall vertical strips (`height / width >= 2.0`).
fn detect_reading_mode(
    sidecar: &crate::sidecar::SidecarClient,
    pkg: &str,
    src_id: &str,
    pages: &[PageItem],
) -> ReaderMode {
    let mut sample_indices: Vec<usize> =
        [1, 2, 3].into_iter().filter(|&i| i < pages.len()).collect();
    if sample_indices.is_empty() && !pages.is_empty() {
        sample_indices.push(0);
    }

    let mut tall = 0usize;
    let mut total = 0usize;
    for idx in sample_indices {
        let page = &pages[idx];
        let cache_key = format!(
            "page_{}_{}_{:016x}",
            src_id,
            page.index,
            fnv1a_hash(&page.image_url)
        );
        let Ok(reply) = sidecar.fetch_image(pkg, src_id, &page.image_url, &cache_key) else {
            continue;
        };
        let Ok(reader) =
            image::ImageReader::open(&reply.path).and_then(|r| r.with_guessed_format())
        else {
            continue;
        };
        let Ok((w, h)) = reader.into_dimensions() else {
            continue;
        };
        if w > 0 {
            total += 1;
            if (h as f64) / (w as f64) >= 2.0 {
                tall += 1;
            }
        }
    }

    if total > 0 && tall * 2 >= total {
        ReaderMode::Webtoon
    } else {
        ReaderMode::SinglePage
    }
}

fn fnv1a_hash(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in s.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
