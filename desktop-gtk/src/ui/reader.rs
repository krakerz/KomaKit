//! Inline right-pane (and optional pop-out) GTK4 reader with Auto Webtoon/Paged detection,
//! L→R / R→L reading direction, and image fit/scale modes.

use crate::app::{
    AppCtx, ReaderTarget, apply_decoded_image, decode_image_file_with_render, spawn_bg,
    spawn_image_job,
};
use crate::model::{
    ChapterItem, MangaItem, PageItem, PluginContentType, ReaderMode, ReaderRenderConfig,
    ReaderScale, ReadingDirection, ReadingProgress,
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
    plugin_bar: &gtk4::Box,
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
                dropdowns.prepend(&plugin_bar);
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
    header.pack_end(&popout_btn);
    let dropdowns = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    dropdowns.set_halign(gtk4::Align::Center);
    let plugin_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    plugin_bar.set_visible(false);
    plugin_bar.set_halign(gtk4::Align::Center);
    dropdowns.append(&plugin_bar);
    dropdowns.append(&mode_dd);
    dropdowns.append(&dir_dd);
    dropdowns.append(&scale_dd);
    header.pack_end(&dropdowns);
    tv.add_top_bar(&header);
    // Holds the dropdowns in a narrow pane.
    let second_bar = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    second_bar.set_margin_bottom(6);
    second_bar.set_visible(false);
    tv.add_top_bar(&second_bar);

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
    page_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    page_lbl.set_width_chars(13);
    // Takes over from `page_lbl` in a narrow pane, on its own line above the buttons.
    let narrow_page_lbl = gtk4::Label::new(None);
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
    tv.add_bottom_bar(&narrow_page_lbl);
    tv.add_bottom_bar(&bottom);
    let bin = adaptive_bin(
        &tv,
        &header,
        &dropdowns,
        &plugin_bar,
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
    let container = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    container.set_halign(gtk4::Align::Center);
    container.set_valign(gtk4::Align::Start);
    scroll.set_child(Some(&container));
    tv.set_content(Some(&scroll));
    scroll.connect_map(|s| {
        s.grab_focus();
    });
    let click = gtk4::GestureClick::new();
    click.connect_pressed(|g, _, _, _| {
        if let Some(w) = g.widget() {
            w.grab_focus();
        }
    });
    scroll.add_controller(click);

    let initial_ct = if target.mode == ReaderMode::Webtoon {
        PluginContentType::Webtoon
    } else {
        PluginContentType::Manga
    };
    let plugins = ReaderPluginCoordinator::new(ctx, target.manga.clone(), plugin_bar, initial_ct);

    let reader = Rc::new(Reader {
        ctx: ctx.clone(),
        manga: target.manga,
        chapters: target.chapters,
        ch_lbl,
        page_lbl,
        dir_dd: dir_dd.clone(),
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
        pages: RefCell::new(Vec::new()),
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
    popout_btn.connect_clicked(move |_| {
        with(&weak, |r| {
            open_reader_popout(
                &r.ctx,
                ReaderTarget {
                    manga: r.manga.clone(),
                    chapters: r.chapters.clone(),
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
    prev_ch_btn.connect_clicked(move |_| with(&weak, |r| r.older_chapter()));
    let weak = Rc::downgrade(&reader);
    next_ch_btn.connect_clicked(move |_| with(&weak, |r| r.newer_chapter()));

    let weak = Rc::downgrade(&reader);
    let on_key = Rc::new(move |key: gdk::Key, state: gdk::ModifierType| {
        let Some(r) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let Some(combo) = KeyCombo::from_gdk(key, state) else {
            return glib::Propagation::Proceed;
        };
        let (action, claimed) = {
            let data = r.ctx.data.borrow();
            let shortcuts = &data.prefs.shortcuts;
            (
                shortcuts::lookup(shortcuts, &combo, ShortcutScope::Reader),
                shortcuts::is_claimed(shortcuts, &combo),
            )
        };
        let forward = if r.right_to_left() { -1 } else { 1 };
        match action {
            Some(ShortcutAction::PrevPage) => r.step_page(-forward),
            Some(ShortcutAction::NextPage) => r.step_page(forward),
            Some(ShortcutAction::PrevChapter) => r.older_chapter(),
            Some(ShortcutAction::NextChapter) => r.newer_chapter(),
            Some(ShortcutAction::RetranslatePage) => r.plugins.retranslate_current_page(),
            Some(ShortcutAction::ToggleOverlay) => r.plugins.toggle_overlays(),
            Some(ShortcutAction::CloseReader) if !is_popout => r.ctx.back_to_details_pane(),
            Some(ShortcutAction::CloseReader) => return glib::Propagation::Proceed,
            Some(_) => return glib::Propagation::Proceed,
            None if combo.has_no_modifiers() && !claimed => match key {
                gdk::Key::Page_Down | gdk::Key::space => r.advance(1),
                gdk::Key::Page_Up => r.advance(-1),
                gdk::Key::bracketleft => r.older_chapter(),
                gdk::Key::bracketright => r.newer_chapter(),
                _ => return glib::Propagation::Proceed,
            },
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

fn webtoon_target((width, height): (i32, i32)) -> (i32, i32) {
    (width.clamp(240, 1100), height)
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
    chapters: Vec<ChapterItem>,
    ch_lbl: gtk4::Label,
    page_lbl: gtk4::Label,
    dir_dd: gtk4::DropDown,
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
    pages: RefCell<Vec<PageItem>>,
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
        if self.right_to_left() {
            self.prev_pg_btn.set_label("← Next");
            self.next_pg_btn.set_label("Prev →");
        } else {
            self.prev_pg_btn.set_label("← Prev");
            self.next_pg_btn.set_label("Next →");
        }
    }

    fn save(&self, chapter: usize, page: usize, total: usize) {
        if total == 0 {
            return;
        }
        let Some(ch) = self.chapters.get(chapter) else {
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
                strip.set_target(webtoon_target(size));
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
                self.page_lbl
                    .set_text(&format!("Page {} / {total} ({auto_tag})", idx + 1));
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
                        target: webtoon_target((pane_w, pane_h)),
                        page: idx,
                    },
                    move |page| with(&weak, |r| r.webtoon_page(page)),
                );
                self.strip.replace(Some(strip));
                return;
            }
            ReaderMode::SinglePage => {
                let w = (pane_w - 16).max(320);
                let h = (pane_h - 16).max(320);
                self.container
                    .append(&self.paged_picture(&pages[idx], total, (w, h), &token));
                self.plugins.update_visible_window(&[idx]);
                self.page_lbl
                    .set_text(&format!("Page {} / {total} ({auto_tag})", idx + 1));
                self.scroll.vadjustment().set_value(0.0);
            }
            ReaderMode::DoublePage => {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                row.set_halign(gtk4::Align::Center);
                row.set_valign(gtk4::Align::Center);
                let half_w = ((pane_w - 32) / 2).max(240);
                let h = (pane_h - 16).max(320);
                let picture = |page: &PageItem| {
                    let pic = self.paged_picture(page, total, (half_w, h), &token);
                    pic.set_valign(gtk4::Align::Center);
                    pic
                };
                if idx + 1 < total {
                    let (left, right) = if self.dir.get() == ReadingDirection::RightToLeft {
                        (&pages[idx + 1], &pages[idx])
                    } else {
                        (&pages[idx], &pages[idx + 1])
                    };
                    row.append(&picture(left));
                    row.append(&picture(right));
                    self.plugins.update_visible_window(&[idx, idx + 1]);
                    self.page_lbl.set_text(&format!(
                        "Pages {}–{} / {total} ({auto_tag})",
                        idx + 1,
                        idx + 2,
                    ));
                } else {
                    row.append(&picture(&pages[idx]));
                    self.plugins.update_visible_window(&[idx]);
                    self.page_lbl
                        .set_text(&format!("Page {} / {total} ({auto_tag})", idx + 1));
                }
                self.container.append(&row);
                self.scroll.vadjustment().set_value(0.0);
            }
        }
        self.save(self.ch_idx.get(), idx, total);
    }

    /// A paged-mode picture wrapped with a plugin overlay canvas that fills in once decoded.
    fn paged_picture(
        &self,
        page: &PageItem,
        total_pages: usize,
        target: (i32, i32),
        token: &CancelToken,
    ) -> gtk4::Widget {
        let scale = self.scale.get();
        let pic = gtk4::Picture::new();
        let is_original = scale == ReaderScale::Original;
        pic.set_can_shrink(!is_original);
        pic.set_hexpand(false);
        pic.set_halign(gtk4::Align::Center);
        pic.set_content_fit(if is_original {
            gtk4::ContentFit::ScaleDown
        } else {
            gtk4::ContentFit::Contain
        });
        if scale == ReaderScale::FitPage {
            pic.set_vexpand(true);
            pic.set_hexpand(true);
        }

        let page_index = page.index.max(0) as usize;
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
        overlay.set_child(Some(&pic));
        overlay.add_overlay(&canvas);

        let source = self.page_source();
        let page_c = page.clone();
        let image_url = page.image_url.clone();
        let pic_weak = pic.downgrade();
        let canvas_weak = canvas.downgrade();
        let plugins_done = Rc::downgrade(&self.plugins);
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
                    let (img_w, img_h) = (img.width.unsigned_abs(), img.height.unsigned_abs());
                    if img.width > 0 && img.height > 0 {
                        let (w, h) = if scale == ReaderScale::FitPage {
                            target
                        } else {
                            display_size(scale, target, (img_w, img_h))
                        };
                        p.set_size_request(w, h);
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
        overlay.upcast()
    }

    fn step_page(self: &Rc<Self>, dir: isize) {
        let strip = self.strip.borrow().clone();
        if let Some(strip) = strip {
            strip.step(dir);
            return;
        }
        let len = self.pages.borrow().len();
        if len == 0 {
            return;
        }
        let step = if self.effective_mode() == ReaderMode::DoublePage {
            2
        } else {
            1
        };
        let next =
            (self.cur_page.get() as isize + dir * step).clamp(0, (len - 1) as isize) as usize;
        let prev = self.cur_page.replace(next);
        if prev != next {
            self.plugins.on_page_changed(next, len);
        }
        self.render();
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
        if idx + 1 < self.chapters.len() {
            self.load_chapter(idx + 1, 0);
        }
    }

    fn newer_chapter(self: &Rc<Self>) {
        let idx = self.ch_idx.get();
        if idx > 0 {
            self.load_chapter(idx - 1, 0);
        }
    }

    fn load_chapter(self: &Rc<Self>, new_idx: usize, start_page: usize) {
        let Some(ch) = self.chapters.get(new_idx).cloned() else {
            return;
        };
        self.flush();
        let token = CancelToken::new();
        self.chapter_token.replace(token.clone()).cancel();
        self.ch_idx.set(new_idx);
        self.cur_page.set(start_page);
        self.ch_lbl.set_text(&ch.name);
        self.pages.borrow_mut().clear();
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
                        if let Some(ch) = r.chapters.get(new_idx) {
                            r.plugins.on_chapter_loaded(
                                ch,
                                &pages,
                                r.content_type(),
                                token.clone(),
                            );
                        }
                        r.pages.replace(pages);
                        r.render();
                        // Best-effort preload of the next chapter (descending order: new_idx - 1).
                        if new_idx > 0
                            && let Some(next_ch) = r.chapters.get(new_idx - 1).cloned()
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
