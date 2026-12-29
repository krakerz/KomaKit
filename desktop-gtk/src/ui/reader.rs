//! Inline right-pane (and optional pop-out) GTK4 reader with Auto Webtoon/Paged detection,
//! L→R / R→L reading direction, and image fit/scale modes.

use crate::app::{
    AppCtx, ReaderTarget, apply_decoded_image, decode_image_file_with_render, spawn_bg,
    spawn_image_job,
};
use crate::model::{
    ChapterItem, MangaItem, PageItem, PluginContentType, ReaderBackground, ReaderMode,
    ReaderRenderConfig, ReaderScale, ReadingDirection, ReadingProgress,
    WEBTOON_SIDE_PADDING_OPTIONS, webtoon_side_padding_from_index, webtoon_side_padding_index,
};
use crate::shortcuts::{self, KeyCombo, ShortcutAction, ShortcutScope};
use crate::sidecar::{CancelToken, ChapterRef, MangaRef, SidecarClient};
use crate::store::{now_ms, save_progress};
use crate::ui::browser_session;
use crate::ui::plugin_overlay::{ReaderPluginCoordinator, ReaderRenderHook};
use crate::ui::webtoon::{Opening, Strip, display_size};
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::{Rc, Weak};
use std::time::Duration;

/// Opens the reader inside the right-hand inline pane (two-pane layout).
/// Narrowest reader pane: the page buttons in one line. The window's minimum width leaves room for it.
const NARROW_MIN_WIDTH: i32 = 384;
/// Widest reader pane that still uses the narrow layout.
const NARROW_MAX_WIDTH: f64 = 560.0;
/// Widest reader pane in which the plugin buttons get a line of their own.
const PLUGIN_LINE_MAX_WIDTH: f64 = 440.0;

pub fn open_reader_window(ctx: &AppCtx, target: ReaderTarget) {
    let title = target.manga.title.clone();
    let widget = build_reader_widget(ctx, target, false);
    ctx.set_reader_title(Some(title));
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
    let win_weak = win.downgrade();
    let ctx_c = ctx.clone();
    key_ctrl.connect_key_pressed(move |_, key, _, state| {
        let Some(combo) = KeyCombo::from_gdk(key, state) else {
            return glib::Propagation::Proceed;
        };
        let Some(win) = win_weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let (close_hit, fullscreen_hit) = {
            let data = ctx_c.data.borrow();
            let shortcuts = &data.prefs.shortcuts;
            (
                shortcuts::binding(shortcuts, ShortcutAction::CloseReader).as_ref() == Some(&combo),
                shortcuts::binding(shortcuts, ShortcutAction::ToggleFullscreen).as_ref()
                    == Some(&combo),
            )
        };
        if close_hit {
            win.close();
            glib::Propagation::Stop
        } else if fullscreen_hit {
            if win.is_fullscreen() {
                win.unfullscreen();
            } else {
                win.fullscreen();
            }
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    win.add_controller(key_ctrl);
    win.present();
}

/// Puts the reader into a bin that gives the dropdowns and the page number their own lines when
/// the pane is too narrow for them inline.
fn adaptive_bin(
    tv: &adw::ToolbarView,
    header: &adw::HeaderBar,
    dropdowns: &gtk4::Box,
    (chapters_btn, plugin_bar): (&gtk4::MenuButton, &gtk4::Box),
    second_bar: &gtk4::Box,
    bottom: &gtk4::Box,
    (page_lbl, narrow_page_lbl): (&gtk4::Label, &gtk4::Label),
) -> adw::BreakpointBin {
    let bin = adw::BreakpointBin::new();
    bin.set_child(Some(tv));
    // The bin reports this instead of its child's minimum: the narrow layout has to fit in it.
    bin.set_size_request(NARROW_MIN_WIDTH, 240);
    let apply = {
        let header = header.clone();
        let dropdowns = dropdowns.clone();
        let chapters_btn = chapters_btn.clone();
        let plugin_bar = plugin_bar.clone();
        let second_bar = second_bar.clone();
        let bottom = bottom.clone();
        let page_lbl = page_lbl.clone();
        let narrow_page_lbl = narrow_page_lbl.clone();
        move |narrow: bool, plugin_line: bool| {
            if narrow {
                header.remove(&dropdowns);
                second_bar.append(&dropdowns);
            } else {
                second_bar.remove(&dropdowns);
                header.pack_end(&dropdowns);
            }
            if narrow && plugin_line {
                dropdowns.remove(&plugin_bar);
                second_bar.prepend(&plugin_bar);
            } else if plugin_bar.parent().as_ref() == Some(second_bar.upcast_ref()) {
                second_bar.remove(&plugin_bar);
                dropdowns.insert_child_after(&plugin_bar, Some(&chapters_btn));
            }
            second_bar.set_visible(narrow);
            narrow_page_lbl.set_visible(narrow);
            page_lbl.set_visible(!narrow);
            bottom.set_halign(if narrow {
                gtk4::Align::Center
            } else {
                gtk4::Align::Fill
            });
            bottom.set_spacing(if narrow { 4 } else { 8 });
            let margin = if narrow { 8 } else { 12 };
            bottom.set_margin_start(margin);
            bottom.set_margin_end(margin);
        }
    };
    // The last matching breakpoint wins, so the narrowest comes last.
    for (width, plugin_line) in [(NARROW_MAX_WIDTH, false), (PLUGIN_LINE_MAX_WIDTH, true)] {
        let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            width,
            adw::LengthUnit::Px,
        ));
        breakpoint.connect_apply({
            let apply = apply.clone();
            move |_| apply(true, plugin_line)
        });
        breakpoint.connect_unapply({
            let apply = apply.clone();
            move |_| apply(false, plugin_line)
        });
        bin.add_breakpoint(breakpoint);
    }
    bin
}

fn build_reader_widget(ctx: &AppCtx, target: ReaderTarget, is_popout: bool) -> adw::BreakpointBin {
    let tv = adw::ToolbarView::new();
    tv.set_vexpand(true);
    tv.set_hexpand(true);

    let header = adw::HeaderBar::new();
    header.add_css_class("kk-headerbar");
    // In the collapsed layout it would add a second way back to the sidebar.
    header.set_show_back_button(false);
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(is_popout);

    if !is_popout {
        let back_btn = gtk4::Button::builder()
            .icon_name("kk-back-symbolic")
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
    let chapters_popover = gtk4::Popover::new();
    chapters_popover.set_has_arrow(false);
    chapters_popover.set_offset(0, 4);
    chapters_popover.add_css_class("chapters-popover");
    let chapters_btn = gtk4::MenuButton::builder()
        .label("Chapters")
        .popover(&chapters_popover)
        .focus_on_click(false)
        .tooltip_text("Jump to chapter")
        .css_classes(["flat", "chapters-menu-btn"])
        .build();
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

    let (_eff_mode, initial_dir, initial_scale) =
        crate::store::effective_reader_prefs(&ctx.data.borrow(), &target.manga.key());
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
            .icon_name("kk-close-symbolic")
            .css_classes(["flat"])
            .tooltip_text("Close pane")
            .build();
        let ctx_cl = ctx.clone();
        close_btn.connect_clicked(move |_| ctx_cl.close_right_pane());
        header.pack_end(&close_btn);
    }

    let popout_btn = gtk4::Button::builder()
        .icon_name("kk-pop-out-symbolic")
        .css_classes(["flat"])
        .tooltip_text("Open in separate window")
        .visible(!is_popout)
        .build();
    let actions_popover = gtk4::Popover::new();
    actions_popover.add_css_class("kk-reader-popover");
    let actions_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    actions_box.set_margin_top(8);
    actions_box.set_margin_bottom(8);
    actions_box.set_margin_start(8);
    actions_box.set_margin_end(8);
    let save_page_btn = gtk4::Button::builder()
        .label("Save current page…")
        .css_classes(["flat"])
        .halign(gtk4::Align::Fill)
        .build();
    let copy_page_btn = gtk4::Button::builder()
        .label("Copy current page")
        .css_classes(["flat"])
        .halign(gtk4::Align::Fill)
        .build();
    let (initial_bg, initial_side_padding) = {
        let data = ctx.data.borrow();
        (
            data.prefs.reader_background,
            data.prefs.webtoon_side_padding,
        )
    };
    let zoom_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let zoom_lbl = gtk4::Label::builder()
        .label("Zoom")
        .hexpand(true)
        .xalign(0.0)
        .build();
    let zoom_controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    zoom_controls.add_css_class("linked");
    let zoom_out_btn = gtk4::Button::builder()
        .label("−")
        .focus_on_click(false)
        .tooltip_text("Zoom out")
        .build();
    let zoom_reset_btn = gtk4::Button::builder()
        .label("100%")
        .focus_on_click(false)
        .tooltip_text("Reset zoom")
        .build();
    let zoom_in_btn = gtk4::Button::builder()
        .label("+")
        .focus_on_click(false)
        .tooltip_text("Zoom in")
        .build();
    zoom_controls.append(&zoom_out_btn);
    zoom_controls.append(&zoom_reset_btn);
    zoom_controls.append(&zoom_in_btn);
    zoom_row.append(&zoom_lbl);
    zoom_row.append(&zoom_controls);

    let bg_labels: Vec<&str> = ReaderBackground::ALL.iter().map(|bg| bg.label()).collect();
    let bg_dd = gtk4::DropDown::from_strings(&bg_labels);
    bg_dd.set_selected(initial_bg.to_index() as u32);
    let bg_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let bg_lbl = gtk4::Label::builder()
        .label("Background")
        .hexpand(true)
        .xalign(0.0)
        .build();
    bg_row.append(&bg_lbl);
    bg_row.append(&bg_dd);

    let pad_labels: Vec<String> = WEBTOON_SIDE_PADDING_OPTIONS
        .iter()
        .map(|pct| format!("{pct}%"))
        .collect();
    let pad_label_refs: Vec<&str> = pad_labels.iter().map(String::as_str).collect();
    let pad_dd = gtk4::DropDown::from_strings(&pad_label_refs);
    pad_dd.set_selected(webtoon_side_padding_index(initial_side_padding) as u32);
    let pad_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let pad_lbl = gtk4::Label::builder()
        .label("Side padding")
        .hexpand(true)
        .xalign(0.0)
        .build();
    pad_row.append(&pad_lbl);
    pad_row.append(&pad_dd);

    actions_box.append(&save_page_btn);
    actions_box.append(&copy_page_btn);
    actions_box.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    actions_box.append(&zoom_row);
    actions_box.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    actions_box.append(&bg_row);
    actions_box.append(&pad_row);
    actions_popover.set_child(Some(&actions_box));
    let actions_btn = gtk4::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .popover(&actions_popover)
        .css_classes(["flat"])
        .focus_on_click(false)
        .tooltip_text("Page & reader actions")
        .build();
    header.pack_end(&actions_btn);
    header.pack_end(&popout_btn);
    let spread_offset_btn = gtk4::ToggleButton::builder()
        .label("Offset")
        .tooltip_text("Shift two-page spread by 1 page (keep page 1 as single cover)")
        .focus_on_click(false)
        .visible(false)
        .build();
    let dropdowns = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    dropdowns.set_halign(gtk4::Align::Center);
    let plugin_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    plugin_bar.set_visible(false);
    plugin_bar.set_halign(gtk4::Align::Center);
    dropdowns.append(&chapters_btn);
    dropdowns.append(&plugin_bar);
    dropdowns.append(&mode_dd);
    dropdowns.append(&dir_dd);
    dropdowns.append(&spread_offset_btn);
    dropdowns.append(&scale_dd);
    header.pack_end(&dropdowns);
    tv.add_top_bar(&header);
    // Holds the dropdowns in a narrow pane.
    let second_bar = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    second_bar.set_margin_bottom(6);
    second_bar.set_visible(false);
    tv.add_top_bar(&second_bar);

    // Bottom navigation bar
    let scrubber = gtk4::Scale::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .draw_value(false)
        .hexpand(true)
        .focus_on_click(false)
        .css_classes(["reader-scrubber"])
        .margin_start(12)
        .margin_end(12)
        .margin_top(4)
        .build();
    scrubber.set_range(1.0, 1.0);
    scrubber.set_increments(1.0, 1.0);
    scrubber.set_sensitive(false);

    let bottom = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    bottom.add_css_class("reader-bottom-bar");
    bottom.set_margin_start(12);
    bottom.set_margin_end(12);
    bottom.set_margin_top(6);
    bottom.set_margin_bottom(6);

    let prev_ch_btn = gtk4::Button::with_label("Prev Ch");
    let prev_pg_btn = gtk4::Button::with_label("← Prev");
    let page_lbl = gtk4::Label::new(Some("Loading…"));
    page_lbl.add_css_class("kk-tnum");
    page_lbl.set_hexpand(true);
    page_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    page_lbl.set_width_chars(13);
    // Takes over from `page_lbl` in a narrow pane, on its own line above the buttons.
    let narrow_page_lbl = gtk4::Label::new(None);
    narrow_page_lbl.add_css_class("kk-tnum");
    narrow_page_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    narrow_page_lbl.set_margin_top(6);
    narrow_page_lbl.set_visible(false);
    page_lbl
        .bind_property("label", &narrow_page_lbl, "label")
        .sync_create()
        .build();
    page_lbl
        .bind_property("label", &page_lbl, "tooltip-text")
        .sync_create()
        .build();
    let next_pg_btn = gtk4::Button::with_label("Next →");
    let next_ch_btn = gtk4::Button::with_label("Next Ch");

    bottom.append(&prev_ch_btn);
    bottom.append(&prev_pg_btn);
    bottom.append(&page_lbl);
    bottom.append(&next_pg_btn);
    bottom.append(&next_ch_btn);
    tv.add_bottom_bar(&scrubber);
    tv.add_bottom_bar(&narrow_page_lbl);
    tv.add_bottom_bar(&bottom);
    let bin = adaptive_bin(
        &tv,
        &header,
        &dropdowns,
        (&chapters_btn, &plugin_bar),
        &second_bar,
        &bottom,
        (&page_lbl, &narrow_page_lbl),
    );

    // Otherwise Space would press the last clicked button again instead of scrolling.
    for btn in [
        &popout_btn,
        &prev_ch_btn,
        &prev_pg_btn,
        &next_pg_btn,
        &next_ch_btn,
    ] {
        btn.set_focus_on_click(false);
    }

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .focusable(true)
        .css_classes(["reader-canvas"])
        .build();
    apply_reader_background(&scroll, initial_bg);
    let container = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    container.set_halign(gtk4::Align::Center);
    container.set_valign(gtk4::Align::Start);
    scroll.set_child(Some(&container));
    tv.set_content(Some(&scroll));
    scroll.connect_map(|s| {
        s.grab_focus();
    });

    let initial_ct = if target.mode == ReaderMode::Webtoon {
        PluginContentType::Webtoon
    } else {
        PluginContentType::Manga
    };
    let plugins = ReaderPluginCoordinator::new(ctx, target.manga.clone(), plugin_bar, initial_ct);

    let reader = Rc::new(Reader {
        ctx: ctx.clone(),
        manga: target.manga,
        chapters: RefCell::new(target.chapters),
        ch_lbl,
        page_lbl,
        dir_dd: dir_dd.clone(),
        spread_offset_btn: spread_offset_btn.clone(),
        scrubber: scrubber.clone(),
        syncing_scrubber: Cell::new(false),
        prev_ch_btn: prev_ch_btn.clone(),
        next_ch_btn: next_ch_btn.clone(),
        prev_pg_btn: prev_pg_btn.clone(),
        next_pg_btn: next_pg_btn.clone(),
        scroll: scroll.clone(),
        container,
        plugins: Rc::clone(&plugins),
        ch_idx: Cell::new(target.chapter_index),
        cur_page: Cell::new(target.initial_page),
        mode: Cell::new(target.mode),
        detected: Cell::new(ReaderMode::Webtoon),
        dir: Cell::new(initial_dir),
        scale: Cell::new(initial_scale),
        zoom: Cell::new(1.0),
        zoom_reset_btn: zoom_reset_btn.clone(),
        side_padding: Cell::new(initial_side_padding),
        spread_offset: Cell::new(false),
        pages: RefCell::new(Vec::new()),
        loaded_page_paths: Rc::new(RefCell::new(HashMap::new())),
        status: Cell::new(NO_PAGES),
        chapter_token: RefCell::new(CancelToken::new()),
        render_token: RefCell::new(CancelToken::new()),
        strip: RefCell::new(None),
        rendered_for: Cell::new(None),
        refit_timer: RefCell::new(None),
        resize_handlers: RefCell::new(Vec::new()),
        saved_page: Cell::new(None),
        pending: Cell::new(None),
        save_timer: RefCell::new(None),
    });

    {
        let weak = Rc::downgrade(&reader);
        plugins.set_on_render_changed(move || {
            with(&weak, |r| {
                if !r.pages.borrow().is_empty() {
                    r.render();
                }
            });
        });
    }

    // Signal handlers below hold weak references only; this one is what keeps the reader alive,
    // and it goes away with the widget.
    let weak = Rc::downgrade(&reader);
    tv.connect_unrealize(move |_| with(&weak, |r| r.flush()));
    {
        let reader = Rc::clone(&reader);
        tv.connect_destroy(move |_| reader.shutdown());
    }

    for adj in [scroll.hadjustment(), scroll.vadjustment()] {
        let weak = Rc::downgrade(&reader);
        let id = adj.connect_page_size_notify(move |_| with(&weak, |r| r.schedule_refit()));
        reader.resize_handlers.borrow_mut().push((adj, id));
    }

    let weak = Rc::downgrade(&reader);
    mode_dd.connect_selected_notify(move |dd| {
        let m = match dd.selected() {
            1 => ReaderMode::Webtoon,
            2 => ReaderMode::SinglePage,
            3 => ReaderMode::DoublePage,
            _ => ReaderMode::Auto,
        };
        with(&weak, |r| {
            r.mode.set(m);
            r.ctx.data.borrow_mut().prefs.reader_mode = m;
            r.ctx.persist();
            r.render();
            if m == ReaderMode::Auto && !r.pages.borrow().is_empty() {
                let source = r.page_source();
                let pages = r.pages.borrow().clone();
                let token = r.chapter_token.borrow().clone();
                let weak_det = weak.clone();
                spawn_bg(
                    move || detect_reading_mode(&source, &pages, &token),
                    move |detected| {
                        with(&weak_det, |r| {
                            if r.mode.get() == ReaderMode::Auto && r.detected.get() != detected {
                                r.detected.set(detected);
                                r.render();
                            }
                        });
                    },
                );
            }
        });
    });
    let weak = Rc::downgrade(&reader);
    dir_dd.connect_selected_notify(move |dd| {
        let d = match dd.selected() {
            1 => ReadingDirection::RightToLeft,
            _ => ReadingDirection::LeftToRight,
        };
        with(&weak, |r| {
            r.dir.set(d);
            r.ctx.data.borrow_mut().prefs.reading_direction = d;
            r.ctx.persist();
            r.render();
        });
    });
    let weak = Rc::downgrade(&reader);
    scale_dd.connect_selected_notify(move |dd| {
        let s = match dd.selected() {
            1 => ReaderScale::FitHeight,
            2 => ReaderScale::FitPage,
            3 => ReaderScale::Original,
            _ => ReaderScale::FitWidth,
        };
        with(&weak, |r| {
            r.scale.set(s);
            r.ctx.data.borrow_mut().prefs.reader_scale = s;
            r.ctx.persist();
            r.render();
        });
    });
    let weak = Rc::downgrade(&reader);
    zoom_out_btn.connect_clicked(move |_| with(&weak, |r| r.set_zoom(r.zoom.get() - ZOOM_STEP)));
    let weak = Rc::downgrade(&reader);
    zoom_in_btn.connect_clicked(move |_| with(&weak, |r| r.set_zoom(r.zoom.get() + ZOOM_STEP)));
    let weak = Rc::downgrade(&reader);
    zoom_reset_btn.connect_clicked(move |_| with(&weak, |r| r.set_zoom(1.0)));
    let weak = Rc::downgrade(&reader);
    bg_dd.connect_selected_notify(move |dd| {
        let bg = ReaderBackground::from_index(dd.selected() as usize);
        with(&weak, |r| {
            r.ctx.data.borrow_mut().prefs.reader_background = bg;
            r.ctx.persist();
            apply_reader_background(&r.scroll, bg);
        });
    });
    let weak = Rc::downgrade(&reader);
    pad_dd.connect_selected_notify(move |dd| {
        let pct = webtoon_side_padding_from_index(dd.selected() as usize);
        with(&weak, |r| {
            r.side_padding.set(pct);
            r.ctx.data.borrow_mut().prefs.webtoon_side_padding = pct;
            r.ctx.persist();
            if let Some(strip) = r.strip.borrow().clone() {
                let pane = r.pane_size().unwrap_or(FALLBACK_PANE);
                let z = r.zoom.get();
                strip.set_target(scale_target(webtoon_target(pane, pct), z), z);
            }
        });
    });

    let click = gtk4::GestureClick::new();
    let weak = Rc::downgrade(&reader);
    click.connect_pressed(move |g, n_press, _, _| {
        if n_press == 1 {
            if let Some(w) = g.widget() {
                w.grab_focus();
            }
        } else if n_press == 2 {
            with(&weak, |r| {
                let next = if (r.zoom.get() - 1.0).abs() < 0.05 {
                    DOUBLE_CLICK_ZOOM
                } else {
                    1.0
                };
                r.set_zoom(next);
            });
        }
    });
    scroll.add_controller(click);

    let scroll_zoom = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
    scroll_zoom.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let weak = Rc::downgrade(&reader);
    scroll_zoom.connect_scroll(move |ctrl, _, dy| {
        if ctrl
            .current_event_state()
            .contains(gdk::ModifierType::CONTROL_MASK)
            && dy != 0.0
        {
            let delta = if dy < 0.0 { ZOOM_STEP } else { -ZOOM_STEP };
            with(&weak, |r| r.set_zoom(r.zoom.get() + delta));
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    scroll.add_controller(scroll_zoom);

    let drag_pan = gtk4::GestureDrag::builder().button(1).build();
    let drag_start = Rc::new(Cell::new((0.0_f64, 0.0_f64)));
    let scroll_begin = scroll.clone();
    let drag_start_begin = Rc::clone(&drag_start);
    drag_pan.connect_drag_begin(move |_, _, _| {
        drag_start_begin.set((
            scroll_begin.hadjustment().value(),
            scroll_begin.vadjustment().value(),
        ));
    });
    let weak = Rc::downgrade(&reader);
    drag_pan.connect_drag_update(move |_, ox, oy| {
        let (start_h, start_v) = drag_start.get();
        with(&weak, |r| {
            let hadj = r.scroll.hadjustment();
            let vadj = r.scroll.vadjustment();
            if r.zoom.get() > 1.01 || hadj.upper() > hadj.page_size() + 1.0 {
                hadj.set_value(start_h - ox);
                vadj.set_value(start_v - oy);
            }
        });
    });
    scroll.add_controller(drag_pan);

    let weak = Rc::downgrade(&reader);
    spread_offset_btn.connect_toggled(move |btn| {
        with(&weak, |r| {
            r.spread_offset.set(btn.is_active());
            r.render();
        });
    });
    let weak = Rc::downgrade(&reader);
    scrubber.connect_value_changed(move |s| {
        with(&weak, |r| {
            if r.syncing_scrubber.get() {
                return;
            }
            let total = r.pages.borrow().len();
            if total == 0 {
                return;
            }
            let target = (s.value().round() as usize)
                .saturating_sub(1)
                .min(total - 1);
            if r.effective_mode() == ReaderMode::Webtoon {
                if let Some(strip) = r.strip.borrow().clone() {
                    strip.scroll_to_page(target);
                }
                r.cur_page.set(target);
                r.page_lbl
                    .set_text(&format!("Page {} / {total} ({})", target + 1, r.auto_tag()));
                return;
            }
            let prev = r.cur_page.replace(target);
            if prev != target {
                r.plugins.on_page_changed(target, total);
            }
            r.render();
        });
    });
    let weak = Rc::downgrade(&reader);
    chapters_popover.connect_show(move |pop| {
        let Some(r) = weak.upgrade() else {
            return;
        };
        let active_idx = r.ch_idx.get();
        let manga_key = r.manga.key();

        let panel = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .width_request(320)
            .css_classes(["chapters-panel"])
            .build();

        let header_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(8)
            .css_classes(["chapters-header"])
            .build();
        let header_title = gtk4::Label::builder()
            .label("Chapters")
            .hexpand(true)
            .xalign(0.0)
            .css_classes(["chapters-header-title"])
            .build();
        let chapters = r.chapters.borrow();
        let count_text = if chapters.is_empty() {
            "0".to_string()
        } else {
            format!("{} / {}", active_idx + 1, chapters.len())
        };
        let header_count = gtk4::Label::builder()
            .label(&count_text)
            .xalign(1.0)
            .css_classes(["chapters-header-count"])
            .build();
        header_box.append(&header_title);
        header_box.append(&header_count);
        panel.append(&header_box);

        let search = gtk4::SearchEntry::builder()
            .placeholder_text("Filter chapters…")
            .css_classes(["chapters-search"])
            .build();
        let search_wrap = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .css_classes(["chapters-search-wrap"])
            .build();
        search_wrap.append(&search);
        panel.append(&search_wrap);

        let list = gtk4::ListBox::builder()
            .selection_mode(gtk4::SelectionMode::None)
            .css_classes(["chapters-list"])
            .build();
        let mut names_lower = Vec::with_capacity(chapters.len());
        let mut active_row: Option<gtk4::ListBoxRow> = None;
        {
            let data = r.ctx.data.borrow();
            for (idx, ch) in chapters.iter().enumerate() {
                let is_current = idx == active_idx;
                let is_bookmarked = crate::store::is_chapter_bookmarked(&data, &manga_key, &ch.url);
                let is_completed = data
                    .progress
                    .get(&ReadingProgress::key(&manga_key, &ch.url))
                    .is_some_and(|p| p.completed);
                names_lower.push(ch.name.to_lowercase());

                let row_box = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Horizontal)
                    .spacing(8)
                    .margin_start(6)
                    .margin_end(10)
                    .valign(gtk4::Align::Center)
                    .build();

                let bar = gtk4::Box::builder()
                    .width_request(3)
                    .height_request(18)
                    .valign(gtk4::Align::Center)
                    .css_classes(["chapters-row-bar"])
                    .build();
                if is_current {
                    bar.add_css_class("chapters-row-bar-active");
                }
                row_box.append(&bar);

                let title = gtk4::Label::builder()
                    .label(&ch.name)
                    .hexpand(true)
                    .xalign(0.0)
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .css_classes(["chapters-row-title"])
                    .build();
                row_box.append(&title);

                if is_bookmarked {
                    let star = gtk4::Image::builder()
                        .icon_name("starred-symbolic")
                        .pixel_size(13)
                        .valign(gtk4::Align::Center)
                        .tooltip_text("Bookmarked")
                        .css_classes(["chapters-row-bookmark"])
                        .build();
                    row_box.append(&star);
                }

                if is_current {
                    let tag = gtk4::Label::builder()
                        .label("Current")
                        .valign(gtk4::Align::Center)
                        .css_classes(["chapters-current-tag"])
                        .build();
                    row_box.append(&tag);
                } else if is_completed {
                    let check = gtk4::Image::builder()
                        .icon_name("object-select-symbolic")
                        .pixel_size(13)
                        .valign(gtk4::Align::Center)
                        .tooltip_text("Read")
                        .css_classes(["chapters-row-read-icon"])
                        .build();
                    row_box.append(&check);
                }

                let row = gtk4::ListBoxRow::builder()
                    .activatable(true)
                    .css_classes(["chapters-row"])
                    .child(&row_box)
                    .build();
                if is_current {
                    row.add_css_class("chapters-row-current");
                    active_row = Some(row.clone());
                } else if is_completed {
                    row.add_css_class("chapters-row-read");
                }
                list.append(&row);
            }
        }

        let weak_act = Rc::downgrade(&r);
        let pop_c = pop.clone();
        list.connect_row_activated(move |_, row| {
            pop_c.popdown();
            let idx = row.index();
            if idx < 0 {
                return;
            }
            let idx = idx as usize;
            with(&weak_act, |r| {
                let Some(ch_url) = r.chapters.borrow().get(idx).map(|c| c.url.clone()) else {
                    return;
                };
                let start_page =
                    crate::store::resume_page(&r.ctx.data.borrow(), &r.manga.key(), &ch_url);
                r.load_chapter(idx, start_page);
            });
        });

        let sc = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .max_content_height(380)
            .propagate_natural_height(true)
            .child(&list)
            .build();

        let empty = gtk4::Label::builder()
            .label("No matching chapters")
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Center)
            .css_classes(["chapters-empty"])
            .build();

        let stack = gtk4::Stack::new();
        stack.add_named(&sc, Some("list"));
        stack.add_named(&empty, Some("empty"));
        stack.set_visible_child_name(if chapters.is_empty() { "empty" } else { "list" });
        drop(chapters);
        panel.append(&stack);

        let query: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
        let names = Rc::new(names_lower);
        {
            let query = Rc::clone(&query);
            let names = Rc::clone(&names);
            list.set_filter_func(move |row| {
                let q = query.borrow();
                if q.is_empty() {
                    return true;
                }
                let Ok(idx) = usize::try_from(row.index()) else {
                    return false;
                };
                names.get(idx).is_some_and(|n| n.contains(q.as_str()))
            });
        }
        {
            let list = list.clone();
            let stack = stack.clone();
            let query = Rc::clone(&query);
            let names = Rc::clone(&names);
            search.connect_search_changed(move |entry| {
                let q = entry.text().trim().to_lowercase();
                let has_match = if q.is_empty() {
                    !names.is_empty()
                } else {
                    names.iter().any(|n| n.contains(&q))
                };
                *query.borrow_mut() = q;
                list.invalidate_filter();
                stack.set_visible_child_name(if has_match { "list" } else { "empty" });
            });
        }
        {
            let pop_esc = pop.clone();
            search.connect_stop_search(move |entry| {
                if entry.text().is_empty() {
                    pop_esc.popdown();
                } else {
                    entry.set_text("");
                }
            });
        }

        pop.set_child(Some(&panel));

        if let Some(active_row) = active_row {
            let list_c = list.clone();
            let sc_c = sc.clone();
            glib::idle_add_local_once(move || {
                let Some(bounds) = active_row.compute_bounds(&list_c) else {
                    return;
                };
                let vadj = sc_c.vadjustment();
                let page_size = vadj.page_size();
                let max_val = (vadj.upper() - page_size).max(0.0);
                let center = f64::from(bounds.y()) + f64::from(bounds.height()) / 2.0;
                let target = (center - page_size / 2.0).clamp(0.0, max_val);
                vadj.set_value(target);
            });
        }
    });
    let weak = Rc::downgrade(&reader);
    let actions_pop_save = actions_popover.clone();
    save_page_btn.connect_clicked(move |_| {
        actions_pop_save.popdown();
        with(&weak, |r| {
            let page_idx = r.cur_page.get();
            resolve_current_page_path(r, move |r, res| match res {
                Ok(src_path) => {
                    let ext = Path::new(&src_path)
                        .extension()
                        .and_then(|e| e.to_str())
                        .filter(|e| !e.is_empty())
                        .unwrap_or("png");
                    let default_name = format!("page-{:03}.{ext}", page_idx + 1);
                    let dialog = gtk4::FileDialog::builder()
                        .title("Save current page")
                        .initial_name(&default_name)
                        .build();
                    let ctx = r.ctx.clone();
                    dialog.save(
                        Some(&r.ctx.window),
                        gtk4::gio::Cancellable::NONE,
                        move |choice| {
                            let Ok(file) = choice else {
                                return;
                            };
                            let Some(dest) = file.path() else {
                                return;
                            };
                            match std::fs::copy(&src_path, &dest) {
                                Ok(_) => {
                                    let name =
                                        dest.file_name().and_then(|n| n.to_str()).unwrap_or("file");
                                    ctx.toast(&format!("Saved page to {name}"));
                                }
                                Err(err) => {
                                    ctx.toast(&format!("Failed to save page: {err}"));
                                }
                            }
                        },
                    );
                }
                Err(err) => r.ctx.toast(&format!("Failed to get page image: {err}")),
            });
        });
    });
    let weak = Rc::downgrade(&reader);
    let actions_pop_copy = actions_popover.clone();
    copy_page_btn.connect_clicked(move |_| {
        actions_pop_copy.popdown();
        with(&weak, |r| {
            resolve_current_page_path(r, |r, res| match res {
                Ok(path) => match gdk::Texture::from_file(&gtk4::gio::File::for_path(&path)) {
                    Ok(texture) => {
                        r.ctx.window.clipboard().set_texture(&texture);
                        r.ctx.toast("Copied page to clipboard");
                    }
                    Err(err) => r.ctx.toast(&format!("Failed to copy page: {err}")),
                },
                Err(err) => r.ctx.toast(&format!("Failed to get page image: {err}")),
            });
        });
    });
    let weak = Rc::downgrade(&reader);
    popout_btn.connect_clicked(move |_| {
        with(&weak, |r| {
            open_reader_popout(
                &r.ctx,
                ReaderTarget {
                    manga: r.manga.clone(),
                    chapters: r.chapters.borrow().clone(),
                    chapter_index: r.ch_idx.get(),
                    initial_page: r.cur_page.get(),
                    mode: r.mode.get(),
                },
            );
        });
    });

    // Left/Right buttons respect ReadingDirection when in paged mode.
    let weak = Rc::downgrade(&reader);
    prev_pg_btn.connect_clicked(move |_| {
        with(&weak, |r| {
            r.step_page(if r.right_to_left() { 1 } else { -1 })
        });
    });
    let weak = Rc::downgrade(&reader);
    next_pg_btn.connect_clicked(move |_| {
        with(&weak, |r| {
            r.step_page(if r.right_to_left() { -1 } else { 1 })
        });
    });
    let weak = Rc::downgrade(&reader);
    prev_ch_btn.connect_clicked(move |_| {
        with(&weak, |r| {
            if r.right_to_left() {
                r.newer_chapter();
            } else {
                r.older_chapter();
            }
        });
    });
    let weak = Rc::downgrade(&reader);
    next_ch_btn.connect_clicked(move |_| {
        with(&weak, |r| {
            if r.right_to_left() {
                r.older_chapter();
            } else {
                r.newer_chapter();
            }
        });
    });

    let weak = Rc::downgrade(&reader);
    let on_key = Rc::new(move |key: gdk::Key, state: gdk::ModifierType| {
        let Some(r) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let Some(combo) = KeyCombo::from_gdk(key, state) else {
            return glib::Propagation::Proceed;
        };
        let overlay_avail = r.plugins.has_loaded_overlay_plugins();
        let (action, claimed) = {
            let data = r.ctx.data.borrow();
            let shortcuts = &data.prefs.shortcuts;
            (
                shortcuts::lookup_for_scope(
                    shortcuts,
                    &combo,
                    ShortcutScope::Reader,
                    overlay_avail,
                ),
                shortcuts::is_claimed_with(shortcuts, &combo, overlay_avail),
            )
        };
        let forward = if r.right_to_left() { -1 } else { 1 };
        match action {
            Some(ShortcutAction::PrevPage) => r.step_page(-forward),
            Some(ShortcutAction::NextPage) => r.step_page(forward),
            Some(ShortcutAction::PrevChapter) => r.older_chapter(),
            Some(ShortcutAction::NextChapter) => r.newer_chapter(),
            Some(ShortcutAction::RetranslatePage) => r.plugins.retranslate_current_page(),
            Some(ShortcutAction::RetranslateAll) => r.plugins.retranslate_all_pages(),
            Some(ShortcutAction::RetranslateFailed) => r.plugins.retranslate_failed_pages(),
            Some(ShortcutAction::ToggleOverlay) => r.plugins.toggle_overlays(),
            Some(ShortcutAction::CloseReader) if !is_popout => r.ctx.back_to_details_pane(),
            Some(ShortcutAction::CloseReader) => return glib::Propagation::Proceed,
            Some(_) => return glib::Propagation::Proceed,
            None if (combo.has_no_modifiers() || state == gdk::ModifierType::CONTROL_MASK)
                && !claimed =>
            {
                match key {
                    gdk::Key::Page_Down | gdk::Key::space if combo.has_no_modifiers() => {
                        r.advance(1)
                    }
                    gdk::Key::Page_Up if combo.has_no_modifiers() => r.advance(-1),
                    gdk::Key::bracketleft if combo.has_no_modifiers() => r.older_chapter(),
                    gdk::Key::bracketright if combo.has_no_modifiers() => r.newer_chapter(),
                    gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => {
                        r.set_zoom(r.zoom.get() + ZOOM_STEP)
                    }
                    gdk::Key::minus | gdk::Key::KP_Subtract => r.set_zoom(r.zoom.get() - ZOOM_STEP),
                    gdk::Key::_0 | gdk::Key::KP_0 => r.set_zoom(1.0),
                    _ => return glib::Propagation::Proceed,
                }
            }
            None => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    // Captured on the pages, whose own scroll bindings would otherwise take the page keys;
    // bubbled on the whole view, so that a focused button or open menu sees its keys first.
    for (widget, phase) in [
        (
            scroll.upcast_ref::<gtk4::Widget>(),
            gtk4::PropagationPhase::Capture,
        ),
        (tv.upcast_ref(), gtk4::PropagationPhase::Bubble),
    ] {
        let key_ctrl = gtk4::EventControllerKey::new();
        key_ctrl.set_propagation_phase(phase);
        let on_key = Rc::clone(&on_key);
        key_ctrl.connect_key_pressed(move |_, key, _, state| on_key(key, state));
        widget.add_controller(key_ctrl);
    }

    reader.load_chapter(target.chapter_index, target.initial_page);
    reader.hydrate_chapters_if_needed();
    bin
}

const NO_PAGES: &str = "No pages";
const LOADING_PAGES: &str = "Loading pages…";
const LOAD_FAILED: &str = "Failed to load pages";
/// How long the webtoon page must rest before its progress is written.
const SAVE_DELAY: Duration = Duration::from_millis(500);
/// Fraction of the viewport that Space and the page keys scroll in webtoon mode.
const KEY_SCROLL: f64 = 0.9;
/// Pane size assumed for a layout made before the scroller has one.
const FALLBACK_PANE: (i32, i32) = (900, 720);
/// How long the pane size must rest before the pages are re-fitted to it.
const REFIT_DELAY: Duration = Duration::from_millis(150);
const ZOOM_MIN: f64 = 0.5;
const ZOOM_MAX: f64 = 3.0;
const ZOOM_STEP: f64 = 0.25;
const DOUBLE_CLICK_ZOOM: f64 = 1.75;

fn clamp_zoom(zoom: f64) -> f64 {
    ((zoom * 100.0).round() / 100.0).clamp(ZOOM_MIN, ZOOM_MAX)
}

fn scale_target((w, h): (i32, i32), zoom: f64) -> (i32, i32) {
    let z = clamp_zoom(zoom);
    (
        ((f64::from(w) * z).round() as i32).max(160),
        ((f64::from(h) * z).round() as i32).max(160),
    )
}

fn webtoon_target((width, height): (i32, i32), side_padding_pct: u8) -> (i32, i32) {
    if side_padding_pct == 0 {
        return (width.clamp(240, 1100), height);
    }
    let pct = f64::from(side_padding_pct.min(25)) / 100.0;
    let padded_w = (f64::from(width) * (1.0 - 2.0 * pct)).round() as i32;
    (padded_w.clamp(200, 1100), height)
}

fn apply_reader_background(scroll: &gtk4::ScrolledWindow, bg: ReaderBackground) {
    for cls in ["reader-bg-black", "reader-bg-gray", "reader-bg-white"] {
        scroll.remove_css_class(cls);
    }
    if let Some(cls) = bg.css_class() {
        scroll.add_css_class(cls);
    }
}

fn with(reader: &Weak<Reader>, f: impl FnOnce(&Rc<Reader>)) {
    if let Some(reader) = reader.upgrade() {
        f(&reader);
    }
}

/// Where a reader's page images come from.
#[derive(Clone)]
pub(super) struct PageSource {
    sidecar: SidecarClient,
    pkg: String,
    src_id: String,
    render_hook: Option<ReaderRenderHook>,
}

impl PageSource {
    /// Returns the page's image file, fetching it through the sidecar unless it is offline.
    ///
    /// # Errors
    /// Returns an error if cancelled, or if the sidecar request fails.
    pub(super) fn local_path(
        &self,
        page: &PageItem,
        token: &CancelToken,
    ) -> anyhow::Result<String> {
        if let Some(path) = page.image_url.strip_prefix("file://") {
            return Ok(path.to_owned());
        }
        let address = if page.image_url.is_empty() {
            &page.url
        } else {
            &page.image_url
        };
        let cache_key = format!(
            "page_{}_{}_{:016x}",
            self.src_id,
            page.index,
            fnv1a_hash(address)
        );
        let reply = self.sidecar.fetch_page_cancellable(
            &self.pkg,
            &self.src_id,
            page,
            &cache_key,
            token,
        )?;
        Ok(reply.path)
    }

    /// Returns `(resolved_image_path, optional_render_config)`, invoking active
    /// `READER_RENDER` plugins' `transformPage` hook when present.
    pub(super) fn resolved_page_path(
        &self,
        page: &PageItem,
        total_pages: usize,
        token: &CancelToken,
    ) -> anyhow::Result<(String, Option<ReaderRenderConfig>)> {
        let raw_path = self.local_path(page, token)?;
        let Some(hook) = &self.render_hook else {
            return Ok((raw_path, None));
        };
        let transformed =
            hook.transform_page_path(&raw_path, page.index, total_pages, &page.image_url);
        Ok((transformed, hook.render_config.clone()))
    }
}

/// State of one reader view. Holds no reference to the view's root widget.
struct Reader {
    ctx: AppCtx,
    manga: MangaItem,
    chapters: RefCell<Vec<ChapterItem>>,
    ch_lbl: gtk4::Label,
    page_lbl: gtk4::Label,
    dir_dd: gtk4::DropDown,
    spread_offset_btn: gtk4::ToggleButton,
    scrubber: gtk4::Scale,
    syncing_scrubber: Cell<bool>,
    prev_ch_btn: gtk4::Button,
    next_ch_btn: gtk4::Button,
    prev_pg_btn: gtk4::Button,
    next_pg_btn: gtk4::Button,
    scroll: gtk4::ScrolledWindow,
    container: gtk4::Box,
    plugins: Rc<ReaderPluginCoordinator>,
    ch_idx: Cell<usize>,
    cur_page: Cell<usize>,
    mode: Cell<ReaderMode>,
    detected: Cell<ReaderMode>,
    dir: Cell<ReadingDirection>,
    scale: Cell<ReaderScale>,
    zoom: Cell<f64>,
    zoom_reset_btn: gtk4::Button,
    side_padding: Cell<u8>,
    spread_offset: Cell<bool>,
    pages: RefCell<Vec<PageItem>>,
    loaded_page_paths: Rc<RefCell<HashMap<usize, String>>>,
    /// Shown in place of a page number while there are no pages.
    status: Cell<&'static str>,
    /// Cancelled when its chapter is left; stale page lists and errors are ignored.
    chapter_token: RefCell<CancelToken>,
    /// Cancels the paged images of the previous render.
    render_token: RefCell<CancelToken>,
    strip: RefCell<Option<Rc<Strip>>>,
    /// Pane size the pages are laid out for; `None` if it was the fallback.
    rendered_for: Cell<Option<(i32, i32)>>,
    refit_timer: RefCell<Option<glib::SourceId>>,
    resize_handlers: RefCell<Vec<(gtk4::Adjustment, glib::SignalHandlerId)>>,
    /// Webtoon page last written, to skip saves that change nothing.
    saved_page: Cell<Option<usize>>,
    /// Unwritten webtoon progress as `(chapter index, page, page count)`.
    pending: Cell<Option<(usize, usize, usize)>>,
    save_timer: RefCell<Option<glib::SourceId>>,
}

impl Reader {
    fn effective_mode(&self) -> ReaderMode {
        match self.mode.get() {
            ReaderMode::Auto => self.detected.get(),
            other => other,
        }
    }

    fn right_to_left(&self) -> bool {
        self.effective_mode() != ReaderMode::Webtoon
            && self.dir.get() == ReadingDirection::RightToLeft
    }

    fn auto_tag(&self) -> String {
        let mode = self.effective_mode().label();
        if self.mode.get() == ReaderMode::Auto {
            format!("Auto → {mode}")
        } else {
            mode.to_owned()
        }
    }

    fn page_source(&self) -> PageSource {
        PageSource {
            sidecar: self.ctx.sidecar_client(),
            pkg: self.manga.package_name.clone(),
            src_id: self.manga.source_id.clone(),
            render_hook: self.plugins.render_hook(),
        }
    }

    fn content_type(&self) -> PluginContentType {
        if self.effective_mode() == ReaderMode::Webtoon {
            PluginContentType::Webtoon
        } else {
            PluginContentType::Manga
        }
    }

    fn update_dir_controls(&self) {
        self.dir_dd
            .set_visible(self.effective_mode() != ReaderMode::Webtoon);
        self.spread_offset_btn
            .set_visible(self.effective_mode() == ReaderMode::DoublePage);
        if self.right_to_left() {
            self.prev_pg_btn.set_label("← Next");
            self.next_pg_btn.set_label("Prev →");
        } else {
            self.prev_pg_btn.set_label("← Prev");
            self.next_pg_btn.set_label("Next →");
        }
        self.update_chapter_nav_buttons();
    }

    fn sync_scrubber(&self, page: usize, total: usize) {
        self.syncing_scrubber.set(true);
        let max = total.max(1) as f64;
        self.scrubber.set_range(1.0, max);
        self.scrubber
            .set_value((page.min(total.saturating_sub(1)) + 1) as f64);
        self.scrubber.set_inverted(self.right_to_left());
        self.scrubber.set_sensitive(total > 1);
        self.syncing_scrubber.set(false);
    }

    fn update_chapter_nav_buttons(&self) {
        let idx = self.ch_idx.get();
        let len = self.chapters.borrow().len();
        let ((left_label, left_sens), (right_label, right_sens)) =
            chapter_nav_state(idx, len, self.right_to_left());
        self.prev_ch_btn.set_label(left_label);
        self.prev_ch_btn.set_sensitive(left_sens);
        self.next_ch_btn.set_label(right_label);
        self.next_ch_btn.set_sensitive(right_sens);
    }

    fn current_page_path(&self) -> Option<String> {
        let idx = self.cur_page.get();
        if let Some(path) = self.loaded_page_paths.borrow().get(&idx) {
            return Some(path.clone());
        }
        if let Some(path) = self
            .strip
            .borrow()
            .as_ref()
            .and_then(|s| s.loaded_path(idx))
        {
            return Some(path);
        }
        if let Some(path) = self
            .pages
            .borrow()
            .get(idx)
            .and_then(|p| p.image_url.strip_prefix("file://"))
        {
            return Some(path.to_owned());
        }
        let ch_url = self.chapters.borrow().get(self.ch_idx.get())?.url.clone();
        let paths = crate::ui::downloads::offline_page_paths(&self.manga.key(), &ch_url)?;
        paths.get(idx).cloned()
    }

    fn save(&self, chapter: usize, page: usize, total: usize) {
        if total == 0 {
            return;
        }
        let Some(ch) = self.chapters.borrow().get(chapter).cloned() else {
            return;
        };
        let idx = page.min(total - 1);
        save_progress(
            &mut self.ctx.data.borrow_mut(),
            ReadingProgress {
                manga_key: self.manga.key(),
                chapter_url: ch.url.clone(),
                chapter_name: ch.name.clone(),
                page_index: idx,
                page_count: total,
                completed: idx + 1 >= total,
                updated_at_ms: now_ms(),
                manga_snapshot: Some(self.manga.clone()),
                chapter_memo: ch.memo.clone(),
            },
        );
        self.ctx.persist();
    }

    /// Writes pending webtoon progress now.
    fn flush(&self) {
        if let Some(timer) = self.save_timer.take() {
            timer.remove();
        }
        if let Some((chapter, page, total)) = self.pending.take() {
            self.saved_page.set(Some(page));
            self.save(chapter, page, total);
        }
    }

    /// The webtoon strip reports the page being read.
    fn webtoon_page(self: &Rc<Self>, page: usize) {
        let total = self.pages.borrow().len();
        if total == 0 {
            return;
        }
        let prev_page = self.cur_page.replace(page);
        if prev_page != page {
            self.plugins.on_page_changed(page, total);
        }
        self.page_lbl.set_text(&format!(
            "Page {} / {total} ({})",
            page + 1,
            self.auto_tag()
        ));
        self.sync_scrubber(page, total);
        if self.pending.get().is_some_and(|(_, p, _)| p == page) {
            return;
        }
        if let Some(timer) = self.save_timer.take() {
            timer.remove();
        }
        if self.saved_page.get() == Some(page) {
            self.pending.set(None);
            return;
        }
        self.pending.set(Some((self.ch_idx.get(), page, total)));
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(SAVE_DELAY, move || {
            with(&weak, |r| {
                // Already fired: removing it again would panic.
                r.save_timer.take();
                r.flush();
            });
        });
        self.save_timer.replace(Some(timer));
    }

    fn shutdown(&self) {
        self.flush();
        self.plugins.shutdown();
        self.chapter_token.borrow().cancel();
        self.render_token.borrow().cancel();
        self.strip.take();
        for (adj, id) in self.resize_handlers.take() {
            adj.disconnect(id);
        }
        if let Some(timer) = self.refit_timer.take() {
            timer.remove();
        }
    }

    /// The scroller's size, or `None` while it is not allocated yet.
    fn pane_size(&self) -> Option<(i32, i32)> {
        let (width, height) = (self.scroll.width(), self.scroll.height());
        (width > 0 && height > 0).then_some((width, height))
    }

    /// Runs [`Self::refit`] later: the pane size is reported during allocation, where nothing may
    /// be laid out.
    fn schedule_refit(self: &Rc<Self>) {
        if let Some(timer) = self.refit_timer.take() {
            timer.remove();
        }
        let weak = Rc::downgrade(self);
        let run = move || {
            with(&weak, |r| {
                // Already fired: removing it again would panic.
                r.refit_timer.take();
                r.refit();
            });
        };
        let timer = if self.rendered_for.get().is_none() {
            glib::idle_add_local_once(run)
        } else {
            glib::timeout_add_local_once(REFIT_DELAY, run)
        };
        self.refit_timer.replace(Some(timer));
    }

    fn set_zoom(self: &Rc<Self>, next: f64) {
        let z = clamp_zoom(next);
        if (self.zoom.get() - z).abs() < 0.001 {
            return;
        }
        self.zoom.set(z);
        self.zoom_reset_btn
            .set_label(&format!("{}%", (z * 100.0).round() as i32));
        if let Some(strip) = self.strip.borrow().clone() {
            let pane = self.pane_size().unwrap_or(FALLBACK_PANE);
            strip.set_target(
                scale_target(webtoon_target(pane, self.side_padding.get()), z),
                z,
            );
        } else {
            self.render();
        }
    }

    fn refit(self: &Rc<Self>) {
        let Some(size) = self.pane_size() else {
            return;
        };
        if self.rendered_for.get() == Some(size) || self.pages.borrow().is_empty() {
            return;
        }
        let strip = self.strip.borrow().clone();
        match strip {
            Some(strip) => {
                self.rendered_for.set(Some(size));
                let z = self.zoom.get();
                strip.set_target(
                    scale_target(webtoon_target(size, self.side_padding.get()), z),
                    z,
                );
            }
            None if self.scale.get() != ReaderScale::Original => self.render(),
            None => {}
        }
    }

    fn render(self: &Rc<Self>) {
        self.flush();
        self.saved_page.set(None);
        let token = CancelToken::new();
        self.render_token.replace(token.clone()).cancel();
        self.strip.take();
        while let Some(c) = self.container.first_child() {
            self.container.remove(&c);
        }
        self.update_dir_controls();

        let pages = self.pages.borrow().clone();
        if pages.is_empty() {
            self.page_lbl.set_text(self.status.get());
            self.sync_scrubber(0, 0);
            return;
        }
        let total = pages.len();
        let mode = self.effective_mode();
        let idx = self.cur_page.get().min(total - 1);
        self.cur_page.set(idx);
        let auto_tag = self.auto_tag();

        let pane = self.pane_size();
        self.rendered_for.set(pane);
        let (pane_w, pane_h) = pane.unwrap_or(FALLBACK_PANE);

        self.container.set_orientation(gtk4::Orientation::Vertical);
        self.container.set_spacing(0);
        self.plugins.set_content_type(self.content_type());
        match mode {
            ReaderMode::Webtoon | ReaderMode::Auto => {
                self.container.set_valign(gtk4::Align::Start);
                self.page_lbl
                    .set_text(&format!("Page {} / {total} ({auto_tag})", idx + 1));
                self.sync_scrubber(idx, total);
                let weak = Rc::downgrade(self);
                // Progress is saved once the strip reports, after the pages are really shown.
                let strip = Strip::new(
                    &self.scroll,
                    &self.container,
                    self.page_source(),
                    Rc::clone(&self.plugins),
                    pages,
                    Opening {
                        scale: self.scale.get(),
                        target: scale_target(
                            webtoon_target((pane_w, pane_h), self.side_padding.get()),
                            self.zoom.get(),
                        ),
                        zoom: self.zoom.get(),
                        page: idx,
                    },
                    move |page| with(&weak, |r| r.webtoon_page(page)),
                );
                self.strip.replace(Some(strip));
                return;
            }
            ReaderMode::SinglePage => {
                self.container.set_valign(gtk4::Align::Center);
                let target = scale_target(
                    ((pane_w - 16).max(320), (pane_h - 16).max(320)),
                    self.zoom.get(),
                );
                self.container
                    .append(&self.paged_picture(idx, &pages[idx], total, target, &token));
                self.plugins.update_visible_window(&[idx]);
                self.page_lbl
                    .set_text(&format!("Page {} / {total} ({auto_tag})", idx + 1));
                self.sync_scrubber(idx, total);
                self.scroll.vadjustment().set_value(0.0);
            }
            ReaderMode::DoublePage => {
                self.container.set_valign(gtk4::Align::Center);
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                row.set_halign(gtk4::Align::Center);
                row.set_valign(gtk4::Align::Center);
                row.set_vexpand(true);
                let target =
                    scale_target(((pane_w / 2).max(240), pane_h.max(320)), self.zoom.get());
                let picture = |page_index: usize, page: &PageItem| {
                    let pic = self.paged_picture(page_index, page, total, target, &token);
                    pic.set_valign(gtk4::Align::Center);
                    pic
                };
                let (first, second) = spread_pages(idx, total, self.spread_offset.get());
                self.cur_page.set(first);
                if let Some(second) = second {
                    let ((left_idx, left), (right_idx, right)) =
                        if self.dir.get() == ReadingDirection::RightToLeft {
                            ((second, &pages[second]), (first, &pages[first]))
                        } else {
                            ((first, &pages[first]), (second, &pages[second]))
                        };
                    row.append(&picture(left_idx, left));
                    row.append(&picture(right_idx, right));
                    self.plugins.update_visible_window(&[first, second]);
                    self.page_lbl.set_text(&format!(
                        "Pages {}–{} / {total} ({auto_tag})",
                        first + 1,
                        second + 1,
                    ));
                } else {
                    row.append(&picture(first, &pages[first]));
                    self.plugins.update_visible_window(&[first]);
                    self.page_lbl
                        .set_text(&format!("Page {} / {total} ({auto_tag})", first + 1));
                }
                self.sync_scrubber(first, total);
                self.container.append(&row);
                self.scroll.vadjustment().set_value(0.0);
                self.save(self.ch_idx.get(), first, total);
                return;
            }
        }
        self.save(self.ch_idx.get(), idx, total);
    }

    /// A paged-mode picture wrapped with a plugin overlay canvas that fills in once decoded.
    fn paged_picture(
        &self,
        page_index: usize,
        page: &PageItem,
        total_pages: usize,
        target: (i32, i32),
        token: &CancelToken,
    ) -> gtk4::Widget {
        let scale = self.scale.get();
        let zoom = self.zoom.get();
        let zoomed = zoom > 1.01;
        let pic = gtk4::Picture::new();
        let is_original = scale == ReaderScale::Original;
        pic.set_can_shrink(!is_original && !zoomed);
        pic.set_hexpand(false);
        pic.set_vexpand(false);
        pic.set_halign(gtk4::Align::Center);
        pic.set_valign(gtk4::Align::Center);
        pic.set_content_fit(if is_original {
            gtk4::ContentFit::ScaleDown
        } else {
            gtk4::ContentFit::Contain
        });

        let canvas = gtk4::DrawingArea::new();
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        let plugins_draw = Rc::clone(&self.plugins);
        canvas.set_draw_func(move |area, cr, w, h| {
            plugins_draw.draw_page_overlay(area, cr, w, h, page_index, is_original, false);
        });
        let click = gtk4::GestureClick::builder().button(1).build();
        let plugins_click = Rc::clone(&self.plugins);
        click.connect_pressed(move |g, n_press, x, y| {
            if n_press == 1 && plugins_click.handle_canvas_click(page_index, x, y) {
                g.set_state(gtk4::EventSequenceState::Claimed);
            }
        });
        canvas.add_controller(click);

        let overlay = gtk4::Overlay::new();
        overlay.set_halign(gtk4::Align::Center);
        overlay.set_valign(gtk4::Align::Center);
        overlay.set_child(Some(&pic));
        overlay.add_overlay(&canvas);

        // Clamp natural width/height to the computed display size so high-res textures do not
        // inflate the parent box's natural size and shift centered spreads off-center.
        let h_clamp = adw::Clamp::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Center)
            .child(&overlay)
            .build();
        let v_clamp = adw::Clamp::builder()
            .orientation(gtk4::Orientation::Vertical)
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Center)
            .child(&h_clamp)
            .build();

        let source = self.page_source();
        let page_c = page.clone();
        let image_url = page.image_url.clone();
        let pic_weak = pic.downgrade();
        let h_clamp_weak = h_clamp.downgrade();
        let v_clamp_weak = v_clamp.downgrade();
        let canvas_weak = canvas.downgrade();
        let plugins_done = Rc::downgrade(&self.plugins);
        let loaded_paths = Rc::clone(&self.loaded_page_paths);
        spawn_image_job(
            token,
            move |token| {
                let (raw_path, render_cfg) =
                    source.resolved_page_path(&page_c, total_pages, token)?;
                let img = decode_image_file_with_render(&raw_path, render_cfg.as_ref())?;
                Ok::<_, anyhow::Error>((raw_path, img))
            },
            move |res| {
                if let Ok((raw_path, img)) = res
                    && let Some(p) = pic_weak.upgrade()
                {
                    loaded_paths
                        .borrow_mut()
                        .insert(page_index, raw_path.clone());
                    let (img_w, img_h) = (img.width.unsigned_abs(), img.height.unsigned_abs());
                    if img.width > 0 && img.height > 0 {
                        let (w, h) = if scale == ReaderScale::Original {
                            if (zoom - 1.0).abs() < 0.001 {
                                display_size(scale, target, (img_w, img_h))
                            } else {
                                scale_target((img.width, img.height), zoom)
                            }
                        } else if scale == ReaderScale::FitPage {
                            fit_page_size(target, (img_w, img_h))
                        } else {
                            display_size(scale, target, (img_w, img_h))
                        };
                        p.set_size_request(w, h);
                        if let Some(hc) = h_clamp_weak.upgrade() {
                            hc.set_maximum_size(w);
                            hc.set_tightening_threshold(w);
                        }
                        if let Some(vc) = v_clamp_weak.upgrade() {
                            vc.set_maximum_size(h);
                            vc.set_tightening_threshold(h);
                        }
                    }
                    apply_decoded_image(&p, img);
                    if let Some(plugins) = plugins_done.upgrade()
                        && let Some(c) = canvas_weak.upgrade()
                    {
                        plugins.on_page_image_ready(
                            page_index,
                            &raw_path,
                            (img_w, img_h),
                            total_pages,
                            &image_url,
                            &c,
                        );
                    }
                }
            },
        );
        v_clamp.upcast()
    }

    fn step_page(self: &Rc<Self>, dir: isize) {
        let strip = self.strip.borrow().clone();
        if let Some(strip) = strip {
            if !strip.step(dir) {
                if dir > 0 {
                    self.newer_chapter();
                } else {
                    self.older_chapter();
                }
            }
            return;
        }
        let len = self.pages.borrow().len();
        if len == 0 {
            return;
        }
        let next = if self.effective_mode() == ReaderMode::DoublePage {
            step_spread_page(self.cur_page.get(), len, self.spread_offset.get(), dir)
        } else {
            step_single_page(self.cur_page.get(), len, dir)
        };
        match next {
            Some(next) => {
                let prev = self.cur_page.replace(next);
                if prev != next {
                    self.plugins.on_page_changed(next, len);
                }
                self.render();
            }
            None if dir > 0 => self.newer_chapter(),
            None => self.older_chapter(),
        }
    }

    /// Space and the page keys: scroll in webtoon mode, turn the page otherwise.
    fn advance(self: &Rc<Self>, dir: isize) {
        let strip = self.strip.borrow().clone();
        match strip {
            Some(strip) => strip.scroll_by(KEY_SCROLL * dir as f64),
            None => self.step_page(dir),
        }
    }

    fn older_chapter(self: &Rc<Self>) {
        let idx = self.ch_idx.get();
        if idx + 1 < self.chapters.borrow().len() {
            self.load_chapter(idx + 1, 0);
        }
    }

    fn newer_chapter(self: &Rc<Self>) {
        let idx = self.ch_idx.get();
        if idx > 0 {
            self.load_chapter(idx - 1, 0);
        }
    }

    /// Fetches the full chapter list when opened with at most one chapter (e.g. resuming
    /// from History or Updates with a cold cache), then updates chapter navigation.
    fn hydrate_chapters_if_needed(self: &Rc<Self>) {
        if self.chapters.borrow().len() > 1 {
            return;
        }
        let manga = self.manga.clone();
        let sc = self.ctx.sidecar_client();
        let weak = Rc::downgrade(self);
        spawn_bg(
            move || {
                sc.chapters(
                    &manga.package_name,
                    &manga.source_id,
                    MangaRef::from(&manga),
                )
            },
            move |res| {
                let Ok(list) = res else {
                    return;
                };
                if list.len() <= 1 {
                    return;
                }
                with(&weak, |r| {
                    r.ctx.cache.save_details(&r.manga, &list);
                    let cur_url = r
                        .chapters
                        .borrow()
                        .get(r.ch_idx.get())
                        .map(|c| c.url.clone());
                    let Some(cur_url) = cur_url else {
                        return;
                    };
                    if let Some(new_idx) = list.iter().position(|c| c.url == cur_url) {
                        *r.chapters.borrow_mut() = list;
                        r.ch_idx.set(new_idx);
                        r.update_chapter_nav_buttons();
                    }
                });
            },
        );
    }

    fn load_chapter(self: &Rc<Self>, new_idx: usize, start_page: usize) {
        let Some(ch) = self.chapters.borrow().get(new_idx).cloned() else {
            return;
        };
        self.flush();
        let token = CancelToken::new();
        self.chapter_token.replace(token.clone()).cancel();
        self.ch_idx.set(new_idx);
        self.update_chapter_nav_buttons();
        self.cur_page.set(start_page);
        self.ch_lbl.set_text(&ch.name);
        self.pages.borrow_mut().clear();
        self.loaded_page_paths.borrow_mut().clear();
        self.status.set(LOADING_PAGES);
        self.render();

        let manga_key = self.manga.key();
        if let Some(paths) = crate::ui::downloads::offline_page_paths(&manga_key, &ch.url) {
            self.ch_lbl.set_text(&format!("{} • Offline", ch.name));
            let pages: Vec<PageItem> = paths
                .into_iter()
                .enumerate()
                .map(|(i, p)| PageItem {
                    index: i as i32,
                    url: String::new(),
                    image_url: format!("file://{p}"),
                })
                .collect();
            self.status.set(NO_PAGES);
            self.plugins.set_page_source(self.page_source());
            self.plugins
                .on_chapter_loaded(&ch, &pages, self.content_type(), token.clone());
            self.pages.replace(pages);
            self.render();
            return;
        }

        let source = self.page_source();
        let want_auto = self.mode.get() == ReaderMode::Auto;
        let ch_url = ch.url;
        let ch_name = ch.name;
        let ch_memo = ch.memo;
        let manga = self.manga.clone();
        let cache = self.ctx.cache.clone();
        let manga_key_bg = manga_key.clone();
        let job_token = token.clone();
        let weak = Rc::downgrade(self);
        spawn_bg(
            move || {
                let PageSource {
                    sidecar,
                    pkg,
                    src_id,
                    ..
                } = &source;
                let pages = if let Some(cached_pages) = cache.load_pages(&manga_key_bg, &ch_url)
                    && !cached_pages.is_empty()
                {
                    if source.local_path(&cached_pages[0], &job_token).is_ok() {
                        cached_pages
                    } else if job_token.is_cancelled() {
                        return Err(anyhow::anyhow!("cancelled"));
                    } else {
                        cache.invalidate_pages(&manga_key_bg, &ch_url);
                        let fresh = sidecar.pages_with_memo_refresh(
                            pkg,
                            src_id,
                            ChapterRef {
                                url: &ch_url,
                                name: &ch_name,
                                memo: ch_memo.as_ref(),
                            },
                            MangaRef::from(&manga),
                        )?;
                        cache.save_pages(&manga_key_bg, &ch_url, &fresh);
                        fresh
                    }
                } else {
                    let fresh = sidecar.pages_with_memo_refresh(
                        pkg,
                        src_id,
                        ChapterRef {
                            url: &ch_url,
                            name: &ch_name,
                            memo: ch_memo.as_ref(),
                        },
                        MangaRef::from(&manga),
                    )?;
                    cache.save_pages(&manga_key_bg, &ch_url, &fresh);
                    fresh
                };
                let detected = if want_auto {
                    detect_reading_mode(&source, &pages, &job_token)
                } else {
                    ReaderMode::Webtoon
                };
                Ok::<_, anyhow::Error>((pages, detected))
            },
            move |res| {
                if token.is_cancelled() {
                    return;
                }
                with(&weak, |r| match res {
                    Ok((pages, detected)) => {
                        if want_auto {
                            r.detected.set(detected);
                        }
                        r.status.set(NO_PAGES);
                        let active_idx = r.ch_idx.get();
                        if let Some(ch) = r.chapters.borrow().get(active_idx).cloned() {
                            r.plugins.set_page_source(r.page_source());
                            r.plugins.on_chapter_loaded(
                                &ch,
                                &pages,
                                r.content_type(),
                                token.clone(),
                            );
                        }
                        r.pages.replace(pages);
                        r.render();
                        // Best-effort preload of the next chapter (descending order: active_idx - 1).
                        if active_idx > 0
                            && let Some(next_ch) = r.chapters.borrow().get(active_idx - 1).cloned()
                            && crate::ui::downloads::offline_page_paths(&manga_key, &next_ch.url)
                                .is_none()
                        {
                            let preload_token = token.clone();
                            let preload_source = r.page_source();
                            let preload_cache = r.ctx.cache.clone();
                            let preload_manga = r.manga.clone();
                            let preload_manga_key = manga_key.clone();
                            let _ = std::thread::Builder::new()
                                .name("reader-preload".into())
                                .spawn(move || {
                                    if preload_token.is_cancelled() {
                                        return;
                                    }
                                    let next_pages = if let Some(cached) =
                                        preload_cache.load_pages(&preload_manga_key, &next_ch.url)
                                    {
                                        cached
                                    } else {
                                        let Ok(fresh) =
                                            preload_source.sidecar.pages_with_memo_refresh(
                                                &preload_source.pkg,
                                                &preload_source.src_id,
                                                ChapterRef {
                                                    url: &next_ch.url,
                                                    name: &next_ch.name,
                                                    memo: next_ch.memo.as_ref(),
                                                },
                                                MangaRef::from(&preload_manga),
                                            )
                                        else {
                                            return;
                                        };
                                        preload_cache.save_pages(
                                            &preload_manga_key,
                                            &next_ch.url,
                                            &fresh,
                                        );
                                        fresh
                                    };
                                    for page in next_pages.iter().take(3) {
                                        if preload_token.is_cancelled() {
                                            return;
                                        }
                                        let _ = preload_source.local_path(page, &preload_token);
                                    }
                                });
                        }
                    }
                    Err(err) => {
                        r.status.set(LOAD_FAILED);
                        r.page_lbl.set_text(LOAD_FAILED);
                        let weak_retry = weak.clone();
                        browser_session::report_source_error(
                            &r.ctx,
                            LOAD_FAILED,
                            &err,
                            move || {
                                with(&weak_retry, |r| {
                                    if r.ch_idx.get() == new_idx {
                                        r.load_chapter(new_idx, start_page);
                                    }
                                });
                            },
                        );
                    }
                });
            },
        );
    }
}

/// Samples content pages (indices 1, 2, 3 to skip scanlator credit banners on page 0)
/// and picks Webtoon when a majority are tall vertical strips (`height / width >= 2.0`).
fn detect_reading_mode(source: &PageSource, pages: &[PageItem], token: &CancelToken) -> ReaderMode {
    let mut sample_indices: Vec<usize> =
        [1, 2, 3].into_iter().filter(|&i| i < pages.len()).collect();
    if sample_indices.is_empty() && !pages.is_empty() {
        sample_indices.push(0);
    }

    let mut tall = 0usize;
    let mut total = 0usize;
    for idx in sample_indices {
        if token.is_cancelled() {
            break;
        }
        let Ok(path) = source.local_path(&pages[idx], token) else {
            continue;
        };
        let Ok(reader) = image::ImageReader::open(&path).and_then(|r| r.with_guessed_format())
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

fn resolve_current_page_path(
    reader: &Rc<Reader>,
    on_done: impl FnOnce(&Rc<Reader>, anyhow::Result<String>) + 'static,
) {
    if let Some(path) = reader.current_page_path() {
        on_done(reader, Ok(path));
        return;
    }
    let idx = reader.cur_page.get();
    let Some(page) = reader.pages.borrow().get(idx).cloned() else {
        on_done(reader, Err(anyhow::anyhow!("no current page")));
        return;
    };
    let source = reader.page_source();
    let weak = Rc::downgrade(reader);
    spawn_bg(
        move || source.local_path(&page, &CancelToken::new()),
        move |res| {
            with(&weak, |r| {
                if let Ok(ref path) = res {
                    r.loaded_page_paths.borrow_mut().insert(idx, path.clone());
                }
                on_done(r, res);
            });
        },
    );
}

/// Computes the next page index when stepping a single-page view by `delta` (`> 0` forward,
/// `< 0` backward). Returns `None` when already at the start or end of the chapter.
pub(crate) fn step_single_page(cur_page: usize, total: usize, delta: isize) -> Option<usize> {
    if total == 0 || delta == 0 {
        return None;
    }
    let next = cur_page as isize + delta;
    if next < 0 || next >= total as isize {
        None
    } else {
        Some(next as usize)
    }
}

/// Returns `(left_button, right_button)` as `(label, sensitive)` for the bottom chapter buttons.
/// Chapters are ordered newest-first: older is `ch_idx + 1`, newer is `ch_idx - 1`.
pub(crate) fn chapter_nav_state(
    ch_idx: usize,
    ch_len: usize,
    rtl: bool,
) -> ((&'static str, bool), (&'static str, bool)) {
    let has_older = ch_idx + 1 < ch_len;
    let has_newer = ch_idx > 0;
    if rtl {
        (("Next Ch", has_newer), ("Prev Ch", has_older))
    } else {
        (("Prev Ch", has_older), ("Next Ch", has_newer))
    }
}

/// Returns the page index pair `(first, second)` for a double-page spread.
/// When `offset` is `false`, pages pair as `(0, 1)`, `(2, 3)`, `(4, 5)`…
/// When `offset` is `true`, page `0` stands alone as `(0, None)` and subsequent pages pair
/// as `(1, 2)`, `(3, 4)`, `(5, 6)`….
pub(crate) fn spread_pages(cur_page: usize, total: usize, offset: bool) -> (usize, Option<usize>) {
    if total == 0 {
        return (0, None);
    }
    let clamped = cur_page.min(total - 1);
    if offset {
        if clamped == 0 {
            return (0, None);
        }
        let first = if clamped % 2 == 1 {
            clamped
        } else {
            clamped - 1
        };
        let second = (first + 1 < total).then_some(first + 1);
        (first, second)
    } else {
        let first = clamped - (clamped % 2);
        let second = (first + 1 < total).then_some(first + 1);
        (first, second)
    }
}

/// Computes the next starting page when stepping a double-page spread by `delta` (`> 0` forward,
/// `< 0` backward). Returns `None` when already at the start or end spread.
pub(crate) fn step_spread_page(
    cur_page: usize,
    total: usize,
    offset: bool,
    delta: isize,
) -> Option<usize> {
    if total == 0 || delta == 0 {
        return None;
    }
    let (first, second) = spread_pages(cur_page, total, offset);
    if delta > 0 {
        let next = second.map_or(first + 1, |s| s + 1);
        (next < total).then_some(next)
    } else if first == 0 {
        None
    } else if offset && first == 1 {
        Some(0)
    } else {
        Some(first.saturating_sub(2))
    }
}

/// Exact aspect-preserving size that fits `source` inside `target` without letterboxing.
fn fit_page_size(target: (i32, i32), source: (u32, u32)) -> (i32, i32) {
    let tw = f64::from(target.0.max(1));
    let th = f64::from(target.1.max(1));
    let sw = f64::from(source.0.max(1));
    let sh = f64::from(source.1.max(1));
    let scale = (tw / sw).min(th / sh);
    (
        ((sw * scale).round() as i32).max(1),
        ((sh * scale).round() as i32).max(1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AppPrefs;

    #[test]
    fn default_plugin_overlay_borders_is_off() {
        assert!(!AppPrefs::default().show_plugin_overlay_borders);
    }

    #[test]
    fn spread_pages_without_offset() {
        assert_eq!(spread_pages(0, 0, false), (0, None));
        assert_eq!(spread_pages(0, 1, false), (0, None));
        assert_eq!(spread_pages(0, 2, false), (0, Some(1)));
        assert_eq!(spread_pages(1, 2, false), (0, Some(1)));
        assert_eq!(spread_pages(0, 5, false), (0, Some(1)));
        assert_eq!(spread_pages(2, 5, false), (2, Some(3)));
        assert_eq!(spread_pages(3, 5, false), (2, Some(3)));
        assert_eq!(spread_pages(4, 5, false), (4, None));
        assert_eq!(spread_pages(9, 5, false), (4, None));
    }

    #[test]
    fn spread_pages_with_offset() {
        assert_eq!(spread_pages(0, 0, true), (0, None));
        assert_eq!(spread_pages(0, 1, true), (0, None));
        assert_eq!(spread_pages(0, 2, true), (0, None));
        assert_eq!(spread_pages(1, 2, true), (1, None));
        assert_eq!(spread_pages(0, 5, true), (0, None));
        assert_eq!(spread_pages(1, 5, true), (1, Some(2)));
        assert_eq!(spread_pages(2, 5, true), (1, Some(2)));
        assert_eq!(spread_pages(3, 5, true), (3, Some(4)));
        assert_eq!(spread_pages(4, 5, true), (3, Some(4)));
        assert_eq!(spread_pages(5, 6, true), (5, None));
        assert_eq!(spread_pages(9, 6, true), (5, None));
    }

    #[test]
    fn step_spread_page_without_offset() {
        assert_eq!(step_spread_page(0, 0, false, 1), None);
        assert_eq!(step_spread_page(0, 0, false, -1), None);
        assert_eq!(step_spread_page(0, 1, false, 1), None);
        assert_eq!(step_spread_page(0, 1, false, -1), None);
        assert_eq!(step_spread_page(0, 2, false, 1), None);
        assert_eq!(step_spread_page(0, 2, false, -1), None);
        assert_eq!(step_spread_page(0, 5, false, 1), Some(2));
        assert_eq!(step_spread_page(1, 5, false, 1), Some(2));
        assert_eq!(step_spread_page(0, 5, false, -1), None);
        assert_eq!(step_spread_page(2, 5, false, 1), Some(4));
        assert_eq!(step_spread_page(2, 5, false, -1), Some(0));
        assert_eq!(step_spread_page(4, 5, false, 1), None);
        assert_eq!(step_spread_page(4, 5, false, -1), Some(2));
    }

    #[test]
    fn step_spread_page_with_offset() {
        assert_eq!(step_spread_page(0, 0, true, 1), None);
        assert_eq!(step_spread_page(0, 0, true, -1), None);
        assert_eq!(step_spread_page(0, 1, true, 1), None);
        assert_eq!(step_spread_page(0, 1, true, -1), None);
        assert_eq!(step_spread_page(0, 2, true, 1), Some(1));
        assert_eq!(step_spread_page(1, 2, true, 1), None);
        assert_eq!(step_spread_page(1, 2, true, -1), Some(0));
        assert_eq!(step_spread_page(0, 5, true, 1), Some(1));
        assert_eq!(step_spread_page(0, 5, true, -1), None);
        assert_eq!(step_spread_page(1, 5, true, 1), Some(3));
        assert_eq!(step_spread_page(2, 5, true, -1), Some(0));
        assert_eq!(step_spread_page(3, 5, true, 1), None);
        assert_eq!(step_spread_page(3, 5, true, -1), Some(1));
        assert_eq!(step_spread_page(3, 6, true, 1), Some(5));
        assert_eq!(step_spread_page(5, 6, true, 1), None);
        assert_eq!(step_spread_page(5, 6, true, -1), Some(3));
    }

    #[test]
    fn zoom_and_padding_helpers() {
        assert_eq!(clamp_zoom(0.1), ZOOM_MIN);
        assert_eq!(clamp_zoom(5.0), ZOOM_MAX);
        assert_eq!(clamp_zoom(1.337), 1.34);

        assert_eq!(scale_target((800, 600), 1.0), (800, 600));
        assert_eq!(scale_target((800, 600), 1.5), (1200, 900));
        assert_eq!(scale_target((200, 100), 0.5), (160, 160));

        assert_eq!(webtoon_target((1000, 720), 0), (1000, 720));
        assert_eq!(webtoon_target((1400, 720), 0), (1100, 720));
        assert_eq!(webtoon_target((200, 720), 0), (240, 720));

        assert_eq!(webtoon_target((1000, 720), 10), (800, 720));
        assert_eq!(webtoon_target((1000, 720), 25), (500, 720));
        assert_eq!(webtoon_target((300, 720), 25), (200, 720));
        assert_eq!(webtoon_target((2600, 720), 10), (1100, 720));

        // Portrait page inside half of an ultrawide viewport fits by height with no horizontal gap.
        assert_eq!(fit_page_size((1720, 1300), (1000, 1400)), (929, 1300));
        // Landscape page fits by width.
        assert_eq!(fit_page_size((800, 1200), (1600, 800)), (800, 400));
    }

    #[test]
    fn step_single_page_transitions_at_chapter_bounds() {
        assert_eq!(step_single_page(0, 0, 1), None);
        assert_eq!(step_single_page(0, 0, -1), None);
        assert_eq!(step_single_page(0, 1, 1), None);
        assert_eq!(step_single_page(0, 1, -1), None);
        assert_eq!(step_single_page(0, 3, 0), None);
        assert_eq!(step_single_page(0, 3, -1), None);
        assert_eq!(step_single_page(0, 3, 1), Some(1));
        assert_eq!(step_single_page(1, 3, -1), Some(0));
        assert_eq!(step_single_page(1, 3, 1), Some(2));
        assert_eq!(step_single_page(2, 3, 1), None);
        assert_eq!(step_single_page(2, 3, -1), Some(1));
    }

    #[test]
    fn chapter_nav_state_respects_reading_direction() {
        // Chapters are newest-first: idx 0 = newest (no newer), idx 2 = oldest (no older).
        assert_eq!(
            chapter_nav_state(1, 3, false),
            (("Prev Ch", true), ("Next Ch", true))
        );
        assert_eq!(
            chapter_nav_state(1, 3, true),
            (("Next Ch", true), ("Prev Ch", true))
        );
        assert_eq!(
            chapter_nav_state(0, 3, false),
            (("Prev Ch", true), ("Next Ch", false))
        );
        assert_eq!(
            chapter_nav_state(0, 3, true),
            (("Next Ch", false), ("Prev Ch", true))
        );
        assert_eq!(
            chapter_nav_state(2, 3, false),
            (("Prev Ch", false), ("Next Ch", true))
        );
        assert_eq!(
            chapter_nav_state(2, 3, true),
            (("Next Ch", true), ("Prev Ch", false))
        );
    }
}
