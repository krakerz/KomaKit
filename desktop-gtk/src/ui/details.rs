//! Inline right-pane manga details with library toggle, categories, and chapter list.

use crate::app::{AppCtx, ReaderTarget, load_cover_async, spawn_bg};
use crate::model::{
    ChapterItem, DownloadStatus, MangaItem, MangaReaderOverrides, ReaderMode, ReaderScale,
    ReadingDirection, ReadingProgress,
};
use crate::sidecar::MangaRef;
use crate::store::{
    effective_reader_prefs, install_custom_cover, is_chapter_bookmarked, mark_chapters_read,
    now_ms, remove_custom_cover, remove_library_manga, resume_page, save_progress,
    set_reader_overrides, toggle_chapter_bookmark, update_chapter_stats, upsert_library_manga,
};
use crate::ui::browser_session;
use crate::ui::cover_grid::cover_frame;
use crate::ui::downloads::{
    chapter_download_status, download_key, enqueue_chapters, remove_download,
};
use crate::ui::wrap_row;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

pub fn show_manga_details(ctx: &AppCtx, initial: MangaItem) {
    let toolbar_view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.add_css_class("kk-headerbar");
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

    // Top spotlight header
    let (frame, cover) = cover_frame();
    frame.add_css_class("kk-spotlight-cover");
    frame.set_halign(gtk4::Align::Start);
    frame.set_valign(gtk4::Align::Start);
    load_cover_async(ctx, &initial, &cover);

    let spotlight = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .css_classes(["kk-spotlight"])
        .build();

    let hero = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    hero.add_css_class("kk-spotlight-hero");
    hero.append(&frame);

    let meta = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    meta.set_hexpand(true);
    meta.set_valign(gtk4::Align::Start);

    let title_lbl = gtk4::Label::new(Some(&initial.title));
    title_lbl.set_xalign(0.0);
    title_lbl.set_wrap(true);
    title_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    title_lbl.add_css_class("kk-spotlight-title");
    meta.append(&title_lbl);

    let sub_lbl = gtk4::Label::new(Some(&format!(
        "{} • {}",
        initial.source_name,
        initial.status_label()
    )));
    sub_lbl.set_xalign(0.0);
    sub_lbl.set_wrap(true);
    sub_lbl.add_css_class("kk-spotlight-meta");
    meta.append(&sub_lbl);

    let author_lbl = gtk4::Label::new(None);
    author_lbl.set_xalign(0.0);
    author_lbl.set_wrap(true);
    author_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    author_lbl.add_css_class("kk-spotlight-author");
    meta.append(&author_lbl);

    // Genre tags inside the spotlight, sized to fit each tag's text.
    let genre_box = gtk4::FlowBox::new();
    genre_box.set_selection_mode(gtk4::SelectionMode::None);
    genre_box.set_homogeneous(false);
    genre_box.set_halign(gtk4::Align::Start);
    genre_box.set_valign(gtk4::Align::Start);
    genre_box.set_max_children_per_line(24);
    genre_box.set_row_spacing(6);
    genre_box.set_column_spacing(6);
    meta.append(&genre_box);

    let lib_btn = gtk4::Button::builder()
        .css_classes(["kk-secondary-btn"])
        .build();
    let migrate_btn = gtk4::Button::builder()
        .label("Migrate")
        .css_classes(["kk-secondary-btn"])
        .tooltip_text("Move this library entry to another source")
        .build();
    let update_lib_btn = {
        let ctx_c = ctx.clone();
        let lib_btn_c = lib_btn.clone();
        let migrate_btn_c = migrate_btn.clone();
        let m_rc = Rc::clone(&current_manga);
        Rc::new(move || {
            let m = m_rc.borrow();
            let in_library = ctx_c
                .data
                .borrow()
                .library
                .iter()
                .any(|x| x.key() == m.key());
            migrate_btn_c.set_visible(in_library);
            if in_library {
                lib_btn_c.set_label("In Library");
            } else {
                lib_btn_c.set_label("Add to Library");
            }
        })
    };
    update_lib_btn();

    let cat_btn = gtk4::Button::builder()
        .label("Categories")
        .icon_name("kk-categories-symbolic")
        .css_classes(["kk-secondary-btn"])
        .build();

    let read_btn = gtk4::Button::builder()
        .label("Read")
        .css_classes(["kk-cta"])
        .sensitive(false)
        .build();

    let reader_settings_btn = gtk4::Button::builder()
        .label("Reader Settings")
        .css_classes(["kk-secondary-btn"])
        .tooltip_text("Per-manga reading mode, direction, and image scaling")
        .build();

    let cover_menu_btn = gtk4::MenuButton::builder()
        .label("Cover")
        .css_classes(["kk-secondary-btn"])
        .tooltip_text("Change or reset custom cover")
        .build();
    let cover_popover = gtk4::Popover::new();
    let cover_pop_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    cover_pop_box.set_margin_start(6);
    cover_pop_box.set_margin_end(6);
    cover_pop_box.set_margin_top(6);
    cover_pop_box.set_margin_bottom(6);
    let change_cover_btn = gtk4::Button::builder()
        .label("Change Cover…")
        .css_classes(["flat"])
        .halign(gtk4::Align::Fill)
        .build();
    let reset_cover_btn = gtk4::Button::builder()
        .label("Reset Cover")
        .css_classes(["flat"])
        .halign(gtk4::Align::Fill)
        .sensitive(
            ctx.data
                .borrow()
                .custom_covers
                .contains_key(&current_manga.borrow().key()),
        )
        .build();
    cover_pop_box.append(&change_cover_btn);
    cover_pop_box.append(&reset_cover_btn);
    cover_popover.set_child(Some(&cover_pop_box));
    cover_menu_btn.set_popover(Some(&cover_popover));

    let actions = wrap_row(&[
        read_btn.upcast_ref(),
        lib_btn.upcast_ref(),
        cat_btn.upcast_ref(),
        reader_settings_btn.upcast_ref(),
        migrate_btn.upcast_ref(),
        cover_menu_btn.upcast_ref(),
    ]);
    actions.set_margin_top(4);
    meta.append(&actions);
    hero.append(&meta);
    spotlight.append(&hero);
    content.append(&spotlight);

    let desc_lbl = gtk4::Label::new(None);
    desc_lbl.set_xalign(0.0);
    desc_lbl.set_wrap(true);
    desc_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    desc_lbl.set_selectable(true);
    content.append(&desc_lbl);

    // Chapter header
    let ch_header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let ch_title = gtk4::Label::new(Some("Chapters"));
    ch_title.add_css_class("title-4");
    ch_title.add_css_class("kk-tnum");
    ch_title.set_xalign(0.0);
    ch_title.set_hexpand(true);
    ch_header.append(&ch_title);

    let filter_btn = gtk4::MenuButton::builder()
        .label("Filter")
        .tooltip_text("Filter chapters")
        .build();
    let filter_pop = gtk4::Popover::new();
    let filter_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    filter_box.set_margin_start(10);
    filter_box.set_margin_end(10);
    filter_box.set_margin_top(10);
    filter_box.set_margin_bottom(10);
    let filter_unread_cb = gtk4::CheckButton::with_label("Unread");
    let filter_downloaded_cb = gtk4::CheckButton::with_label("Downloaded");
    let filter_bookmarked_cb = gtk4::CheckButton::with_label("Bookmarked");
    let scanlator_lbl = gtk4::Label::new(Some("Scanlator"));
    scanlator_lbl.set_xalign(0.0);
    scanlator_lbl.add_css_class("dim-label");
    scanlator_lbl.add_css_class("caption");
    let scanlator_dd = gtk4::DropDown::new(
        Some(gtk4::StringList::new(&["All scanlators"])),
        gtk4::Expression::NONE,
    );
    let clear_filters_btn = gtk4::Button::builder()
        .label("Clear filters")
        .css_classes(["flat"])
        .halign(gtk4::Align::Start)
        .build();
    filter_box.append(&filter_unread_cb);
    filter_box.append(&filter_downloaded_cb);
    filter_box.append(&filter_bookmarked_cb);
    filter_box.append(&scanlator_lbl);
    filter_box.append(&scanlator_dd);
    filter_box.append(&clear_filters_btn);
    filter_pop.set_child(Some(&filter_box));
    filter_btn.set_popover(Some(&filter_pop));

    let select_toggle_btn = gtk4::ToggleButton::with_label("Select");
    select_toggle_btn.set_tooltip_text(Some("Select multiple chapters for bulk actions"));

    let dl_unread_btn = gtk4::Button::builder()
        .label("Download unread")
        .tooltip_text("Queue all unread chapters for offline reading")
        .build();

    let reverse_btn = gtk4::ToggleButton::with_label("Reverse order");
    let ch_actions = wrap_row(&[
        filter_btn.upcast_ref(),
        select_toggle_btn.upcast_ref(),
        dl_unread_btn.upcast_ref(),
        reverse_btn.upcast_ref(),
    ]);
    ch_actions.set_halign(gtk4::Align::End);
    ch_header.append(&ch_actions);
    content.append(&ch_header);

    // Chapter bulk action bar (revealed when multi-select mode is active).
    let ch_bulk_revealer = gtk4::Revealer::builder()
        .transition_type(gtk4::RevealerTransitionType::SlideDown)
        .reveal_child(false)
        .build();
    let ch_bulk_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    ch_bulk_bar.add_css_class("library-bulk-bar");
    ch_bulk_bar.set_valign(gtk4::Align::Center);
    let ch_bulk_count_lbl = gtk4::Label::new(Some("0 selected"));
    ch_bulk_count_lbl.add_css_class("heading");
    ch_bulk_count_lbl.add_css_class("kk-tnum");
    ch_bulk_count_lbl.set_xalign(0.0);
    ch_bulk_count_lbl.set_hexpand(true);
    ch_bulk_bar.append(&ch_bulk_count_lbl);
    let bulk_select_all_btn = gtk4::Button::with_label("Select All");
    let bulk_mark_read_btn = gtk4::Button::with_label("Mark Read");
    let bulk_mark_unread_btn = gtk4::Button::with_label("Mark Unread");
    let bulk_download_btn = gtk4::Button::with_label("Download");
    let bulk_delete_dl_btn = gtk4::Button::with_label("Delete Downloads");
    let bulk_done_btn = gtk4::Button::builder()
        .label("Done")
        .css_classes(["suggested-action"])
        .build();
    let ch_bulk_actions = wrap_row(&[
        bulk_select_all_btn.upcast_ref(),
        bulk_mark_read_btn.upcast_ref(),
        bulk_mark_unread_btn.upcast_ref(),
        bulk_download_btn.upcast_ref(),
        bulk_delete_dl_btn.upcast_ref(),
        bulk_done_btn.upcast_ref(),
    ]);
    ch_bulk_actions.set_halign(gtk4::Align::End);
    ch_bulk_bar.append(&ch_bulk_actions);
    ch_bulk_revealer.set_child(Some(&ch_bulk_bar));
    content.append(&ch_bulk_revealer);

    let ch_spinner = gtk4::Spinner::new();
    ch_spinner.start();
    content.append(&ch_spinner);

    let ch_list = gtk4::ListBox::new();
    ch_list.add_css_class("kk-chapter-list");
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
                        .css_classes(["flat", "kk-tag", "genre-pill"])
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
                let key = m.key();
                let saved_cat_ids = {
                    let mut data = ctx_c.data.borrow_mut();
                    upsert_library_manga(&mut data, m);
                    data.library
                        .iter()
                        .find(|x| x.key() == key)
                        .map(|x| x.category_ids.clone())
                };
                if let Some(cat_ids) = saved_cat_ids {
                    m_rc.borrow_mut().category_ids = cat_ids;
                }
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

    // Per-manga reader settings dialog
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        reader_settings_btn.connect_clicked(move |_| {
            let key = m_rc.borrow().key();
            open_reader_settings_dialog(&ctx_c, &key);
        });
    }

    // Custom cover picker / reset
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let cover_c = cover.clone();
        let pop_c = cover_popover.clone();
        let reset_c = reset_cover_btn.clone();
        change_cover_btn.connect_clicked(move |_| {
            pop_c.popdown();
            let filter = gtk4::FileFilter::new();
            filter.set_name(Some("Images (PNG, JPEG, WebP)"));
            filter.add_pattern("*.png");
            filter.add_pattern("*.jpg");
            filter.add_pattern("*.jpeg");
            filter.add_pattern("*.webp");
            let filters = gtk4::gio::ListStore::new::<gtk4::FileFilter>();
            filters.append(&filter);
            let dialog = gtk4::FileDialog::builder()
                .title("Choose Custom Cover")
                .filters(&filters)
                .default_filter(&filter)
                .modal(true)
                .build();
            let ctx_d = ctx_c.clone();
            let m_d = m_rc.borrow().clone();
            let cover_d = cover_c.clone();
            let reset_d = reset_c.clone();
            let parent_win = ctx_c.window.clone();
            dialog.open(
                Some(&parent_win),
                gtk4::gio::Cancellable::NONE,
                move |res| {
                    let Ok(file) = res else {
                        return;
                    };
                    let Some(path) = file.path() else {
                        return;
                    };
                    let key = m_d.key();
                    let installed = {
                        let mut data = ctx_d.data.borrow_mut();
                        install_custom_cover(ctx_d.store.home_dir(), &mut data, &key, &path)
                    };
                    match installed {
                        Ok(_) => {
                            ctx_d.persist();
                            load_cover_async(&ctx_d, &m_d, &cover_d);
                            ctx_d.refresh_library();
                            reset_d.set_sensitive(true);
                            ctx_d.toast("Cover updated");
                        }
                        Err(err) => {
                            ctx_d.toast(&format!("Failed to set cover: {err}"));
                        }
                    }
                },
            );
        });
    }
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let cover_c = cover.clone();
        let pop_c = cover_popover.clone();
        let reset_c = reset_cover_btn.clone();
        reset_cover_btn.connect_clicked(move |_| {
            pop_c.popdown();
            let m = m_rc.borrow().clone();
            remove_custom_cover(&mut ctx_c.data.borrow_mut(), &m.key());
            ctx_c.persist();
            load_cover_async(&ctx_c, &m, &cover_c);
            ctx_c.refresh_library();
            reset_c.set_sensitive(false);
            ctx_c.toast("Cover reset");
        });
    }

    // Chapters state + rendering
    let chapters_rc: Rc<RefCell<Vec<ChapterItem>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let chs_rc = Rc::clone(&chapters_rc);
        migrate_btn.connect_clicked(move |_| {
            crate::ui::migrate::open_migrate_dialog(
                &ctx_c,
                m_rc.borrow().clone(),
                chs_rc.borrow().clone(),
            );
        });
    }
    let reversed_rc = Rc::new(Cell::new(false));
    let filter_rc: Rc<RefCell<ChapterFilter>> = Rc::new(RefCell::new(ChapterFilter::default()));
    let updating_scanlator = Rc::new(Cell::new(false));
    let updating_filters = Rc::new(Cell::new(false));
    let select_mode_rc = Rc::new(Cell::new(false));
    let selected_urls_rc: Rc<RefCell<BTreeSet<String>>> = Rc::new(RefCell::new(BTreeSet::new()));
    let visible_urls_rc: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let render_slot: crate::app::RefreshSlot = Rc::new(RefCell::new(None));

    let update_bulk_bar = {
        let ch_bulk_count_lbl = ch_bulk_count_lbl.clone();
        let bulk_select_all_btn = bulk_select_all_btn.clone();
        let selected_urls_rc = Rc::clone(&selected_urls_rc);
        let visible_urls_rc = Rc::clone(&visible_urls_rc);
        let bulk_mark_read_btn = bulk_mark_read_btn.clone();
        let bulk_mark_unread_btn = bulk_mark_unread_btn.clone();
        let bulk_download_btn = bulk_download_btn.clone();
        let bulk_delete_dl_btn = bulk_delete_dl_btn.clone();
        Rc::new(move || {
            let sel = selected_urls_rc.borrow();
            let vis = visible_urls_rc.borrow();
            let count = sel.len();
            ch_bulk_count_lbl.set_text(&format!("{count} selected"));
            let has_sel = count > 0;
            bulk_mark_read_btn.set_sensitive(has_sel);
            bulk_mark_unread_btn.set_sensitive(has_sel);
            bulk_download_btn.set_sensitive(has_sel);
            bulk_delete_dl_btn.set_sensitive(has_sel);
            let all_visible_selected = !vis.is_empty() && vis.iter().all(|u| sel.contains(u));
            bulk_select_all_btn.set_label(if all_visible_selected {
                "Deselect All"
            } else {
                "Select All"
            });
        })
    };

    let render_chapters: Rc<dyn Fn()> = {
        let ch_list = ch_list.clone();
        let ch_title = ch_title.clone();
        let filter_btn = filter_btn.clone();
        let read_btn = read_btn.clone();
        let chapters_rc = Rc::clone(&chapters_rc);
        let reversed_rc = Rc::clone(&reversed_rc);
        let filter_rc = Rc::clone(&filter_rc);
        let select_mode_rc = Rc::clone(&select_mode_rc);
        let selected_urls_rc = Rc::clone(&selected_urls_rc);
        let visible_urls_rc = Rc::clone(&visible_urls_rc);
        let update_bulk_bar = Rc::clone(&update_bulk_bar);
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let self_slot = Rc::clone(&render_slot);
        Rc::new(move || {
            while let Some(c) = ch_list.first_child() {
                ch_list.remove(&c);
            }
            let list = chapters_rc.borrow();
            let manga_key = m_rc.borrow().key();
            let filter = filter_rc.borrow().clone();
            let filter_active = filter.is_active();
            if filter_active {
                filter_btn.add_css_class("suggested-action");
            } else {
                filter_btn.remove_css_class("suggested-action");
            }

            let last_read_url: Option<String> = {
                let data = ctx_c.data.borrow();
                list.iter()
                    .filter_map(|ch| {
                        data.progress
                            .get(&ReadingProgress::key(&manga_key, &ch.url))
                            .map(|p| (p.updated_at_ms, &ch.url))
                    })
                    .max_by_key(|(ts, _)| *ts)
                    .map(|(_, url)| url.clone())
            };
            let resume_url: Option<String> = {
                let data = ctx_c.data.borrow();
                list.iter()
                    .filter_map(|ch| {
                        data.progress
                            .get(&ReadingProgress::key(&manga_key, &ch.url))
                            .filter(|p| !p.completed)
                            .map(|p| (p.updated_at_ms, &ch.url))
                    })
                    .max_by_key(|(ts, _)| *ts)
                    .map(|(_, url)| url.clone())
            };
            read_btn.set_label(if last_read_url.is_some() {
                "Continue"
            } else {
                "Read"
            });

            let base_indices: Vec<usize> = if reversed_rc.get() {
                (0..list.len()).rev().collect()
            } else {
                (0..list.len()).collect()
            };
            let indices: Vec<usize> = base_indices
                .into_iter()
                .filter(|&idx| chapter_matches_filter(&ctx_c, &manga_key, &list[idx], &filter))
                .collect();

            if filter_active {
                ch_title.set_text(&format!("Chapters ({} / {})", indices.len(), list.len()));
            } else {
                ch_title.set_text(&format!("Chapters ({})", list.len()));
            }

            {
                let mut vis = visible_urls_rc.borrow_mut();
                vis.clear();
                vis.extend(indices.iter().map(|&idx| list[idx].url.clone()));
            }
            update_bulk_bar();

            let select_mode = select_mode_rc.get();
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
                let is_resume = resume_url.as_deref() == Some(ch.url.as_str());
                let is_bookmarked =
                    is_chapter_bookmarked(&ctx_c.data.borrow(), &manga_key, &ch.url);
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

                let row_box = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Horizontal)
                    .spacing(8)
                    .margin_start(6)
                    .margin_end(8)
                    .margin_top(6)
                    .margin_bottom(6)
                    .valign(gtk4::Align::Center)
                    .build();

                let bar = gtk4::Box::builder()
                    .width_request(3)
                    .height_request(20)
                    .valign(gtk4::Align::Center)
                    .css_classes(["kk-chapter-bar"])
                    .build();
                if is_resume {
                    bar.add_css_class("kk-chapter-bar-active");
                }
                row_box.append(&bar);

                if select_mode {
                    let cb = gtk4::CheckButton::new();
                    cb.set_valign(gtk4::Align::Center);
                    cb.set_active(selected_urls_rc.borrow().contains(&ch.url));
                    let sel_rc = Rc::clone(&selected_urls_rc);
                    let upd_bar = Rc::clone(&update_bulk_bar);
                    let url = ch.url.clone();
                    cb.connect_toggled(move |btn| {
                        let mut sel = sel_rc.borrow_mut();
                        if btn.is_active() {
                            sel.insert(url.clone());
                        } else {
                            sel.remove(&url);
                        }
                        drop(sel);
                        upd_bar();
                    });
                    row_box.append(&cb);
                }

                let text_col = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Vertical)
                    .spacing(1)
                    .hexpand(true)
                    .valign(gtk4::Align::Center)
                    .build();
                let title = gtk4::Label::builder()
                    .label(&ch.name)
                    .xalign(0.0)
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .css_classes(["kk-chapter-title", "kk-tnum"])
                    .build();
                text_col.append(&title);
                if !subtitle.is_empty() {
                    let sub = gtk4::Label::builder()
                        .label(&subtitle)
                        .xalign(0.0)
                        .ellipsize(gtk4::pango::EllipsizeMode::End)
                        .css_classes(["kk-chapter-sub", "kk-tnum"])
                        .build();
                    text_col.append(&sub);
                }
                row_box.append(&text_col);

                let bookmark_btn = gtk4::Button::builder()
                    .icon_name(if is_bookmarked {
                        "starred-symbolic"
                    } else {
                        "non-starred-symbolic"
                    })
                    .css_classes(if is_bookmarked {
                        vec!["flat", "kk-chapter-bookmark", "is-bookmarked"]
                    } else {
                        vec!["flat", "kk-chapter-bookmark"]
                    })
                    .valign(gtk4::Align::Center)
                    .tooltip_text(if is_bookmarked {
                        "Remove bookmark"
                    } else {
                        "Bookmark chapter"
                    })
                    .build();
                {
                    let ctx_b = ctx_c.clone();
                    let mk = manga_key.clone();
                    let ch_url = ch.url.clone();
                    let self_b = Rc::clone(&self_slot);
                    bookmark_btn.connect_clicked(move |_| {
                        toggle_chapter_bookmark(&mut ctx_b.data.borrow_mut(), &mk, &ch_url);
                        ctx_b.persist();
                        if let Some(f) = self_b.borrow().as_ref() {
                            f();
                        }
                    });
                }
                row_box.append(&bookmark_btn);

                let dl_status = chapter_download_status(&ctx_c, &manga_key, &ch.url);
                let (dl_icon, dl_tip, dl_state_class) = match dl_status {
                    Some(DownloadStatus::Done) => (
                        "kk-downloaded-symbolic",
                        "Downloaded (offline)",
                        Some("is-downloaded"),
                    ),
                    Some(DownloadStatus::Queued | DownloadStatus::Downloading) => (
                        "kk-downloading-symbolic",
                        "Download in progress…",
                        Some("is-active"),
                    ),
                    Some(DownloadStatus::Failed) => {
                        ("kk-retry-symbolic", "Retry download", Some("is-failed"))
                    }
                    None => (
                        "kk-download-symbolic",
                        "Download chapter for offline reading",
                        None,
                    ),
                };
                let mut dl_classes = vec!["flat", "kk-chapter-dl"];
                if let Some(cls) = dl_state_class {
                    dl_classes.push(cls);
                }
                let dl_btn = gtk4::Button::builder()
                    .icon_name(dl_icon)
                    .css_classes(dl_classes)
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
                        ctx_dl.refresh_library();
                        if let Some(f) = self_dl.borrow().as_ref() {
                            f();
                        }
                    });
                }
                row_box.append(&dl_btn);

                let mark_btn = gtk4::Button::builder()
                    .icon_name(if is_completed {
                        "kk-read-symbolic"
                    } else {
                        "kk-unread-symbolic"
                    })
                    .css_classes(if is_completed {
                        vec!["flat", "kk-chapter-read-btn", "is-read"]
                    } else {
                        vec!["flat", "kk-chapter-read-btn"]
                    })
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
                        ctx_m.refresh_library();
                        if let Some(f) = self_m.borrow().as_ref() {
                            f();
                        }
                    });
                }
                row_box.append(&mark_btn);

                let more_btn = gtk4::MenuButton::builder()
                    .label("…")
                    .css_classes(["flat", "kk-chapter-more"])
                    .valign(gtk4::Align::Center)
                    .tooltip_text("More chapter actions")
                    .build();
                let more_pop = gtk4::Popover::new();
                let more_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                more_box.set_margin_start(6);
                more_box.set_margin_end(6);
                more_box.set_margin_top(6);
                more_box.set_margin_bottom(6);

                let has_prev = idx + 1 < list.len();
                let mark_prev_read_btn = gtk4::Button::builder()
                    .label("Mark previous as read")
                    .css_classes(["flat"])
                    .halign(gtk4::Align::Fill)
                    .sensitive(has_prev)
                    .build();
                {
                    let ctx_p = ctx_c.clone();
                    let m_p = m_rc.borrow().clone();
                    let chs_p = Rc::clone(&chapters_rc);
                    let self_p = Rc::clone(&self_slot);
                    let pop_p = more_pop.clone();
                    mark_prev_read_btn.connect_clicked(move |_| {
                        pop_p.popdown();
                        let list_p = chs_p.borrow();
                        if idx + 1 < list_p.len() {
                            let prev = &list_p[(idx + 1)..];
                            mark_chapters_read(&mut ctx_p.data.borrow_mut(), &m_p, prev, true);
                            ctx_p.persist();
                            ctx_p.refresh_library();
                        }
                        drop(list_p);
                        if let Some(f) = self_p.borrow().as_ref() {
                            f();
                        }
                    });
                }
                more_box.append(&mark_prev_read_btn);

                let mark_prev_unread_btn = gtk4::Button::builder()
                    .label("Mark previous as unread")
                    .css_classes(["flat"])
                    .halign(gtk4::Align::Fill)
                    .sensitive(has_prev)
                    .build();
                {
                    let ctx_p = ctx_c.clone();
                    let m_p = m_rc.borrow().clone();
                    let chs_p = Rc::clone(&chapters_rc);
                    let self_p = Rc::clone(&self_slot);
                    let pop_p = more_pop.clone();
                    mark_prev_unread_btn.connect_clicked(move |_| {
                        pop_p.popdown();
                        let list_p = chs_p.borrow();
                        if idx + 1 < list_p.len() {
                            let prev = &list_p[(idx + 1)..];
                            mark_chapters_read(&mut ctx_p.data.borrow_mut(), &m_p, prev, false);
                            ctx_p.persist();
                            ctx_p.refresh_library();
                        }
                        drop(list_p);
                        if let Some(f) = self_p.borrow().as_ref() {
                            f();
                        }
                    });
                }
                more_box.append(&mark_prev_unread_btn);

                let del_dl_btn = gtk4::Button::builder()
                    .label("Delete download")
                    .css_classes(["flat"])
                    .halign(gtk4::Align::Fill)
                    .sensitive(dl_status == Some(DownloadStatus::Done))
                    .build();
                {
                    let ctx_d = ctx_c.clone();
                    let mk = manga_key.clone();
                    let ch_url = ch.url.clone();
                    let self_d = Rc::clone(&self_slot);
                    let pop_d = more_pop.clone();
                    del_dl_btn.connect_clicked(move |_| {
                        pop_d.popdown();
                        remove_download(&ctx_d, &download_key(&mk, &ch_url));
                        ctx_d.refresh_library();
                        if let Some(f) = self_d.borrow().as_ref() {
                            f();
                        }
                    });
                }
                more_box.append(&del_dl_btn);
                more_pop.set_child(Some(&more_box));
                more_btn.set_popover(Some(&more_pop));
                row_box.append(&more_btn);

                let row = gtk4::ListBoxRow::builder()
                    .activatable(true)
                    .css_classes(["kk-chapter-row"])
                    .child(&row_box)
                    .build();
                if is_completed {
                    row.add_css_class("kk-chapter-row-read");
                }
                if let Some((_, full)) = &released {
                    row.set_tooltip_text(Some(full));
                }
                ch_list.append(&row);
            }
        })
    };
    *render_slot.borrow_mut() = Some(Rc::clone(&render_chapters));

    {
        let ctx_open = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let chs_rc = Rc::clone(&chapters_rc);
        let vis_rc = Rc::clone(&visible_urls_rc);
        let select_mode_open = Rc::clone(&select_mode_rc);
        let sel_open = Rc::clone(&selected_urls_rc);
        let self_open = Rc::clone(&render_slot);
        ch_list.connect_row_activated(move |_, row| {
            let row_pos = usize::try_from(row.index()).ok();
            let Some(ch_url) = row_pos.and_then(|i| vis_rc.borrow().get(i).cloned()) else {
                return;
            };
            if select_mode_open.get() {
                {
                    let mut sel = sel_open.borrow_mut();
                    if !sel.remove(&ch_url) {
                        sel.insert(ch_url);
                    }
                }
                if let Some(f) = self_open.borrow().as_ref() {
                    f();
                }
                return;
            }
            let chs_open = chs_rc.borrow().clone();
            let Some(idx) = chs_open.iter().position(|c| c.url == ch_url) else {
                return;
            };
            let m_open = m_rc.borrow().clone();
            let mode = effective_reader_prefs(&ctx_open.data.borrow(), &m_open.key()).0;
            let init_page = chs_open.get(idx).map_or(0, |ch| {
                resume_page(&ctx_open.data.borrow(), &m_open.key(), &ch.url)
            });
            ctx_open.open_reader(ReaderTarget {
                manga: m_open,
                chapters: chs_open,
                chapter_index: idx,
                initial_page: init_page,
                mode,
            });
        });
    }

    // Filter controls wiring
    {
        let f_rc = Rc::clone(&filter_rc);
        let upd = Rc::clone(&updating_filters);
        let render = Rc::clone(&render_chapters);
        filter_unread_cb.connect_toggled(move |b| {
            if upd.get() {
                return;
            }
            f_rc.borrow_mut().unread_only = b.is_active();
            render();
        });
    }
    {
        let f_rc = Rc::clone(&filter_rc);
        let upd = Rc::clone(&updating_filters);
        let render = Rc::clone(&render_chapters);
        filter_downloaded_cb.connect_toggled(move |b| {
            if upd.get() {
                return;
            }
            f_rc.borrow_mut().downloaded_only = b.is_active();
            render();
        });
    }
    {
        let f_rc = Rc::clone(&filter_rc);
        let upd = Rc::clone(&updating_filters);
        let render = Rc::clone(&render_chapters);
        filter_bookmarked_cb.connect_toggled(move |b| {
            if upd.get() {
                return;
            }
            f_rc.borrow_mut().bookmarked_only = b.is_active();
            render();
        });
    }
    {
        let f_rc = Rc::clone(&filter_rc);
        let upd_s = Rc::clone(&updating_scanlator);
        let upd_f = Rc::clone(&updating_filters);
        let render = Rc::clone(&render_chapters);
        scanlator_dd.connect_selected_notify(move |dd| {
            if upd_s.get() || upd_f.get() {
                return;
            }
            let selected = dd.selected();
            let scanlator = if selected == 0 {
                None
            } else {
                dd.selected_item()
                    .and_then(|obj| obj.downcast::<gtk4::StringObject>().ok())
                    .map(|s| s.string().to_string())
            };
            f_rc.borrow_mut().scanlator = scanlator;
            render();
        });
    }
    {
        let f_rc = Rc::clone(&filter_rc);
        let upd_f = Rc::clone(&updating_filters);
        let u_cb = filter_unread_cb.clone();
        let d_cb = filter_downloaded_cb.clone();
        let b_cb = filter_bookmarked_cb.clone();
        let s_dd = scanlator_dd.clone();
        let render = Rc::clone(&render_chapters);
        clear_filters_btn.connect_clicked(move |_| {
            upd_f.set(true);
            u_cb.set_active(false);
            d_cb.set_active(false);
            b_cb.set_active(false);
            s_dd.set_selected(0);
            *f_rc.borrow_mut() = ChapterFilter::default();
            upd_f.set(false);
            render();
        });
    }

    // Chapter select mode & bulk bar wiring
    {
        let sel_mode = Rc::clone(&select_mode_rc);
        let sel_urls = Rc::clone(&selected_urls_rc);
        let revealer = ch_bulk_revealer.clone();
        let render = Rc::clone(&render_chapters);
        select_toggle_btn.connect_toggled(move |b| {
            let active = b.is_active();
            sel_mode.set(active);
            if !active {
                sel_urls.borrow_mut().clear();
            }
            revealer.set_reveal_child(active);
            render();
        });
    }
    {
        let sel_toggle = select_toggle_btn.clone();
        bulk_done_btn.connect_clicked(move |_| {
            sel_toggle.set_active(false);
        });
    }
    {
        let sel_urls = Rc::clone(&selected_urls_rc);
        let vis_urls = Rc::clone(&visible_urls_rc);
        let render = Rc::clone(&render_chapters);
        bulk_select_all_btn.connect_clicked(move |_| {
            let vis = vis_urls.borrow();
            let mut sel = sel_urls.borrow_mut();
            let all_selected = !vis.is_empty() && vis.iter().all(|u| sel.contains(u));
            if all_selected {
                for u in vis.iter() {
                    sel.remove(u);
                }
            } else {
                for u in vis.iter() {
                    sel.insert(u.clone());
                }
            }
            drop(sel);
            drop(vis);
            render();
        });
    }
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let chs_rc = Rc::clone(&chapters_rc);
        let sel_urls = Rc::clone(&selected_urls_rc);
        let render = Rc::clone(&render_chapters);
        bulk_mark_read_btn.connect_clicked(move |_| {
            let manga = m_rc.borrow().clone();
            let sel = sel_urls.borrow();
            let chosen: Vec<ChapterItem> = chs_rc
                .borrow()
                .iter()
                .filter(|ch| sel.contains(&ch.url))
                .cloned()
                .collect();
            drop(sel);
            if !chosen.is_empty() {
                mark_chapters_read(&mut ctx_c.data.borrow_mut(), &manga, &chosen, true);
                ctx_c.persist();
                ctx_c.refresh_library();
                render();
            }
        });
    }
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let chs_rc = Rc::clone(&chapters_rc);
        let sel_urls = Rc::clone(&selected_urls_rc);
        let render = Rc::clone(&render_chapters);
        bulk_mark_unread_btn.connect_clicked(move |_| {
            let manga = m_rc.borrow().clone();
            let sel = sel_urls.borrow();
            let chosen: Vec<ChapterItem> = chs_rc
                .borrow()
                .iter()
                .filter(|ch| sel.contains(&ch.url))
                .cloned()
                .collect();
            drop(sel);
            if !chosen.is_empty() {
                mark_chapters_read(&mut ctx_c.data.borrow_mut(), &manga, &chosen, false);
                ctx_c.persist();
                ctx_c.refresh_library();
                render();
            }
        });
    }
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let chs_rc = Rc::clone(&chapters_rc);
        let sel_urls = Rc::clone(&selected_urls_rc);
        let render = Rc::clone(&render_chapters);
        bulk_download_btn.connect_clicked(move |_| {
            let manga = m_rc.borrow().clone();
            let sel = sel_urls.borrow();
            let chosen: Vec<ChapterItem> = chs_rc
                .borrow()
                .iter()
                .filter(|ch| sel.contains(&ch.url))
                .cloned()
                .collect();
            drop(sel);
            if !chosen.is_empty() {
                enqueue_chapters(&ctx_c, &manga, &chosen);
                ctx_c.refresh_library();
                render();
            }
        });
    }
    {
        let ctx_c = ctx.clone();
        let m_rc = Rc::clone(&current_manga);
        let sel_urls = Rc::clone(&selected_urls_rc);
        let render = Rc::clone(&render_chapters);
        bulk_delete_dl_btn.connect_clicked(move |_| {
            let mk = m_rc.borrow().key();
            let urls: Vec<String> = sel_urls.borrow().iter().cloned().collect();
            let mut removed = 0usize;
            for url in urls {
                if chapter_download_status(&ctx_c, &mk, &url) == Some(DownloadStatus::Done) {
                    remove_download(&ctx_c, &download_key(&mk, &url));
                    removed += 1;
                }
            }
            if removed > 0 {
                ctx_c.refresh_library();
                render();
            }
        });
    }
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
            ctx_c.refresh_library();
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
            let mode = effective_reader_prefs(&ctx_c.data.borrow(), &manga_key).0;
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
            sync_scanlator_dropdown(
                &scanlator_dd,
                &cached_chapters,
                &filter_rc,
                &updating_scanlator,
            );
            sync_chapter_stats_if_in_library(ctx, &initial.key(), &cached_chapters);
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
        let scanlator_dd_c = scanlator_dd.clone();
        let filter_rc_c = Rc::clone(&filter_rc);
        let updating_scanlator_c = Rc::clone(&updating_scanlator);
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
                        sync_chapter_stats_if_in_library(&ctx_done, &saved_manga.key(), &chs);
                        if chs != *chs_rc.borrow() {
                            sync_scanlator_dropdown(
                                &scanlator_dd_c,
                                &chs,
                                &filter_rc_c,
                                &updating_scanlator_c,
                            );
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

#[derive(Debug, Clone, Default)]
struct ChapterFilter {
    unread_only: bool,
    downloaded_only: bool,
    bookmarked_only: bool,
    scanlator: Option<String>,
}

impl ChapterFilter {
    fn is_active(&self) -> bool {
        self.unread_only || self.downloaded_only || self.bookmarked_only || self.scanlator.is_some()
    }
}

fn chapter_matches_filter(
    ctx: &AppCtx,
    manga_key: &str,
    ch: &ChapterItem,
    filter: &ChapterFilter,
) -> bool {
    if filter.unread_only {
        let pkey = ReadingProgress::key(manga_key, &ch.url);
        let completed = ctx
            .data
            .borrow()
            .progress
            .get(&pkey)
            .is_some_and(|p| p.completed);
        if completed {
            return false;
        }
    }
    if filter.downloaded_only
        && chapter_download_status(ctx, manga_key, &ch.url) != Some(DownloadStatus::Done)
    {
        return false;
    }
    if filter.bookmarked_only && !is_chapter_bookmarked(&ctx.data.borrow(), manga_key, &ch.url) {
        return false;
    }
    if let Some(ref want) = filter.scanlator {
        let got = ch.scanlator.as_deref().unwrap_or("").trim();
        if got != want {
            return false;
        }
    }
    true
}

fn sync_scanlator_dropdown(
    dd: &gtk4::DropDown,
    chapters: &[ChapterItem],
    filter_rc: &RefCell<ChapterFilter>,
    updating: &Cell<bool>,
) {
    let unique: BTreeSet<&str> = chapters
        .iter()
        .filter_map(|ch| ch.scanlator.as_deref().map(str::trim))
        .filter(|s| !s.is_empty())
        .collect();
    let mut items = Vec::with_capacity(unique.len() + 1);
    items.push("All scanlators");
    items.extend(unique.iter().copied());

    let current = filter_rc.borrow().scanlator.clone();
    let selected_idx = current
        .as_deref()
        .and_then(|want| unique.iter().position(|&s| s == want))
        .map_or(0, |pos| (pos + 1) as u32);
    if selected_idx == 0 && current.is_some() {
        filter_rc.borrow_mut().scanlator = None;
    }

    updating.set(true);
    dd.set_model(Some(&gtk4::StringList::new(&items)));
    dd.set_selected(selected_idx);
    updating.set(false);
}

fn sync_chapter_stats_if_in_library(ctx: &AppCtx, manga_key: &str, chapters: &[ChapterItem]) {
    let in_library = ctx
        .data
        .borrow()
        .library
        .iter()
        .any(|m| m.key() == manga_key);
    if !in_library {
        return;
    }
    update_chapter_stats(&mut ctx.data.borrow_mut(), manga_key, chapters);
    ctx.persist();
    ctx.refresh_library();
}

fn open_reader_settings_dialog(ctx: &AppCtx, manga_key: &str) {
    let dlg = adw::Dialog::builder()
        .title("Reader Settings")
        .content_width(380)
        .content_height(340)
        .build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_margin_top(12);
    content.set_margin_bottom(16);

    let (global_mode, global_dir, global_scale, initial_ov) = {
        let data = ctx.data.borrow();
        (
            data.prefs.reader_mode,
            data.prefs.reading_direction,
            data.prefs.reader_scale,
            data.reader_overrides
                .get(manga_key)
                .cloned()
                .unwrap_or_default(),
        )
    };

    let group = adw::PreferencesGroup::new();

    let mode_default = format!("Default ({})", global_mode.label());
    let mode_row = adw::ComboRow::builder()
        .title("Reading mode")
        .model(&gtk4::StringList::new(&[
            mode_default.as_str(),
            ReaderMode::Auto.label(),
            ReaderMode::Webtoon.label(),
            ReaderMode::SinglePage.label(),
            ReaderMode::DoublePage.label(),
        ]))
        .build();
    mode_row.set_selected(match initial_ov.mode {
        None => 0,
        Some(ReaderMode::Auto) => 1,
        Some(ReaderMode::Webtoon) => 2,
        Some(ReaderMode::SinglePage) => 3,
        Some(ReaderMode::DoublePage) => 4,
    });
    group.add(&mode_row);

    let dir_default = format!("Default ({})", global_dir.label());
    let dir_row = adw::ComboRow::builder()
        .title("Paged reading direction")
        .model(&gtk4::StringList::new(&[
            dir_default.as_str(),
            ReadingDirection::LeftToRight.label(),
            ReadingDirection::RightToLeft.label(),
        ]))
        .build();
    dir_row.set_selected(match initial_ov.direction {
        None => 0,
        Some(ReadingDirection::LeftToRight) => 1,
        Some(ReadingDirection::RightToLeft) => 2,
    });
    group.add(&dir_row);

    let scale_default = format!("Default ({})", global_scale.label());
    let scale_row = adw::ComboRow::builder()
        .title("Image scaling")
        .model(&gtk4::StringList::new(&[
            scale_default.as_str(),
            ReaderScale::FitWidth.label(),
            ReaderScale::FitHeight.label(),
            ReaderScale::FitPage.label(),
            ReaderScale::Original.label(),
        ]))
        .build();
    scale_row.set_selected(match initial_ov.scale {
        None => 0,
        Some(ReaderScale::FitWidth) => 1,
        Some(ReaderScale::FitHeight) => 2,
        Some(ReaderScale::FitPage) => 3,
        Some(ReaderScale::Original) => 4,
    });
    group.add(&scale_row);
    content.append(&group);

    let ov_rc = Rc::new(RefCell::new(initial_ov));
    let resetting = Rc::new(Cell::new(false));
    let key_owned = manga_key.to_owned();

    let save_ov = {
        let ctx_s = ctx.clone();
        let key_s = key_owned.clone();
        let ov_s = Rc::clone(&ov_rc);
        Rc::new(move || {
            set_reader_overrides(&mut ctx_s.data.borrow_mut(), &key_s, ov_s.borrow().clone());
            ctx_s.persist();
        })
    };

    {
        let ov_m = Rc::clone(&ov_rc);
        let save_m = Rc::clone(&save_ov);
        let r = Rc::clone(&resetting);
        mode_row.connect_selected_notify(move |row| {
            if r.get() {
                return;
            }
            ov_m.borrow_mut().mode = match row.selected() {
                1 => Some(ReaderMode::Auto),
                2 => Some(ReaderMode::Webtoon),
                3 => Some(ReaderMode::SinglePage),
                4 => Some(ReaderMode::DoublePage),
                _ => None,
            };
            save_m();
        });
    }
    {
        let ov_d = Rc::clone(&ov_rc);
        let save_d = Rc::clone(&save_ov);
        let r = Rc::clone(&resetting);
        dir_row.connect_selected_notify(move |row| {
            if r.get() {
                return;
            }
            ov_d.borrow_mut().direction = match row.selected() {
                1 => Some(ReadingDirection::LeftToRight),
                2 => Some(ReadingDirection::RightToLeft),
                _ => None,
            };
            save_d();
        });
    }
    {
        let ov_s = Rc::clone(&ov_rc);
        let save_s = Rc::clone(&save_ov);
        let r = Rc::clone(&resetting);
        scale_row.connect_selected_notify(move |row| {
            if r.get() {
                return;
            }
            ov_s.borrow_mut().scale = match row.selected() {
                1 => Some(ReaderScale::FitWidth),
                2 => Some(ReaderScale::FitHeight),
                3 => Some(ReaderScale::FitPage),
                4 => Some(ReaderScale::Original),
                _ => None,
            };
            save_s();
        });
    }

    let reset_btn = gtk4::Button::builder()
        .label("Reset to Defaults")
        .halign(gtk4::Align::End)
        .margin_top(4)
        .build();
    {
        let ov_r = Rc::clone(&ov_rc);
        let save_r = Rc::clone(&save_ov);
        let r = Rc::clone(&resetting);
        let m_row = mode_row.clone();
        let d_row = dir_row.clone();
        let s_row = scale_row.clone();
        reset_btn.connect_clicked(move |_| {
            r.set(true);
            m_row.set_selected(0);
            d_row.set_selected(0);
            s_row.set_selected(0);
            r.set(false);
            *ov_r.borrow_mut() = MangaReaderOverrides::default();
            save_r();
        });
    }
    content.append(&reset_btn);

    tv.set_content(Some(&content));
    dlg.set_child(Some(&tv));
    dlg.present(Some(&ctx.window));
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
