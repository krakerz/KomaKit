//! KomaKit Desktop — native Rust GTK4/Libadwaita frontend over a crash-isolated JVM sidecar.

// Without this, Windows opens a terminal next to the app. Debug builds keep it for their log.
#![cfg_attr(
    all(windows, not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]

mod app;
mod cache;
mod logging;
mod model;
mod repos;
mod sidecar;
mod store;
mod ui;

use crate::app::{AppCtx, Route, start_extension_loader};
use crate::sidecar::SidecarClient;
use crate::store::{StateStore, default_home_dir};
use crate::ui::browse::{
    build_browse_view, build_extensions_view, build_plugins_view, build_repos_view,
};
use crate::ui::details::show_manga_details;
use crate::ui::downloads::{build_downloads_view, resume_downloads};
use crate::ui::global_search::build_global_search_view;
use crate::ui::history::build_history_view;
use crate::ui::library::build_library_view;
use crate::ui::reader::open_reader_window;
use crate::ui::settings::build_settings_view;
use crate::ui::stats::build_stats_view;
use crate::ui::updates::build_updates_view;
use gtk4::gdk;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::AdwApplicationWindowExt;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const APP_ID: &str = "rie_zel.komakit.desktop";

/// Up to this window width the sidebar is a page of its own instead of a column.
const SIDEBAR_COLLAPSE_WIDTH: f64 = 700.0;
/// Up to this window width the list and the details/reader pane don't fit side by side.
const SINGLE_PANE_WIDTH: f64 = 1060.0;

/// Draws in software on Windows, unless the user chose a renderer. GTK 4.24 ends up there anyway:
/// OpenGL and Vulkan need Direct Composition, which it leaves off. But it starts Vulkan first,
/// and that crashes on some PCs (Intel UHD + NVIDIA laptop, desktop 0.1.1).
#[cfg(windows)]
fn skip_gpu_renderers() {
    let settings = [("GSK_RENDERER", "cairo"), ("GDK_DISABLE", "vulkan")];
    if settings
        .iter()
        .any(|(name, _)| std::env::var_os(name).is_some())
    {
        return;
    }
    for (name, value) in settings {
        // SAFETY: called first thing in main, while single-threaded.
        unsafe { std::env::set_var(name, value) };
    }
}

fn main() -> gtk4::glib::ExitCode {
    #[cfg(windows)]
    skip_gpu_renderers();

    logging::init(&default_home_dir());
    logging::crash_if_asked();

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    let code = app.run();
    tracing::info!("KomaKit closed");
    code
}

fn load_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(include_str!("ui/style.css"));
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

fn build_ui(app: &adw::Application) {
    load_css();

    let home = default_home_dir();
    ui::icons::install(&home);
    let store = StateStore::new(&home);
    let cache = crate::cache::DesktopCache::new(&home);
    let (initial, recovery) = store.load();
    let sidecar = SidecarClient::new(initial.prefs.sidecar_cmd.clone());

    adw::StyleManager::default().set_color_scheme(if initial.prefs.dark_theme {
        adw::ColorScheme::ForceDark
    } else {
        adw::ColorScheme::ForceLight
    });

    let toast_overlay = adw::ToastOverlay::new();
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("KomaKit")
        .default_width(1280)
        .default_height(820)
        // Breakpoints need a minimum size; the reader's narrow layout sets the width.
        .width_request(400)
        .height_request(320)
        .content(&toast_overlay)
        .build();

    let status_label = gtk4::Label::new(Some("Sidecar idle"));
    status_label.set_xalign(0.0);
    status_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    status_label.add_css_class("status-pill");
    status_label.set_margin_start(10);
    status_label.set_margin_end(10);
    status_label.set_margin_bottom(10);

    // Right-hand inline detail/reader pane inside a draggable Paned split.
    let details_slot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    details_slot.set_hexpand(true);
    details_slot.set_vexpand(true);
    let reader_slot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    reader_slot.set_hexpand(true);
    reader_slot.set_vexpand(true);

    let right_stack = gtk4::Stack::new();
    right_stack.add_named(&details_slot, Some("details"));
    right_stack.add_named(&reader_slot, Some("reader"));
    right_stack.set_hexpand(true);
    right_stack.set_vexpand(true);
    right_stack.set_visible(false);
    right_stack.add_css_class("right-pane");
    right_stack.set_hhomogeneous(false);

    let content_stack = gtk4::Stack::new();
    content_stack.set_hexpand(true);
    content_stack.set_vexpand(true);
    // Only the visible view may set the minimum width, or the widest one is clipped beside the pane.
    content_stack.set_hhomogeneous(false);

    let paned = gtk4::Paned::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .start_child(&content_stack)
        .end_child(&right_stack)
        .resize_start_child(true)
        .resize_end_child(true)
        .shrink_start_child(true)
        .shrink_end_child(true)
        .wide_handle(false)
        .hexpand(true)
        .vexpand(true)
        .build();
    // A window resize moves the divider proportionally, which can cut off either side.
    paned.connect_max_position_notify(|paned| {
        let paned = paned.downgrade();
        gtk4::glib::idle_add_local_once(move || {
            if let Some(paned) = paned.upgrade() {
                fit_panes(&paned);
            }
        });
    });

    content_stack.connect_visible_child_notify({
        let paned = paned.downgrade();
        move |_| {
            if let Some(paned) = paned.upgrade() {
                fit_panes(&paned);
            }
        }
    });

    let browser_banner = adw::Banner::new("");
    let ctx = AppCtx {
        store,
        cache,
        data: Rc::new(RefCell::new(initial)),
        sidecar: Rc::new(RefCell::new(sidecar)),
        extensions: Rc::new(RefCell::new(Vec::new())),
        toast_overlay: toast_overlay.clone(),
        window: window.clone(),
        status_label: status_label.clone(),
        browser_banner: browser_banner.clone(),
        paned: paned.clone(),
        right_stack: right_stack.clone(),
        details_slot,
        reader_slot,
        navigate_cb: Rc::new(RefCell::new(None)),
        open_details_cb: Rc::new(RefCell::new(None)),
        open_reader_cb: Rc::new(RefCell::new(None)),
        refresh_library_cb: Rc::new(RefCell::new(None)),
        refresh_history_cb: Rc::new(RefCell::new(None)),
        refresh_browse_cb: Rc::new(RefCell::new(None)),
        refresh_global_search_cb: Rc::new(RefCell::new(None)),
        refresh_downloads_cb: Rc::new(RefCell::new(None)),
        active_download: Rc::new(RefCell::new(None)),
        pending_global_query: Rc::new(RefCell::new(None)),
    };

    // Content stack
    let library = build_library_view(&ctx);
    let updates = build_updates_view(&ctx);
    let history = build_history_view(&ctx);
    let downloads = build_downloads_view(&ctx);
    let browse = build_browse_view(&ctx);
    let global_search = build_global_search_view(&ctx);
    let extensions = build_extensions_view(&ctx);
    let repos = build_repos_view(&ctx);
    let plugins = build_plugins_view(&ctx);
    let stats = build_stats_view(&ctx);
    let settings = build_settings_view(&ctx);

    content_stack.add_named(&library.widget, Some("library"));
    content_stack.add_named(&updates, Some("updates"));
    content_stack.add_named(&history.widget, Some("history"));
    content_stack.add_named(&downloads.widget, Some("downloads"));
    content_stack.add_named(&browse.widget, Some("browse"));
    content_stack.add_named(&global_search.widget, Some("global_search"));
    content_stack.add_named(&extensions.widget, Some("extensions"));
    content_stack.add_named(&repos, Some("repos"));
    content_stack.add_named(&plugins, Some("plugins"));
    content_stack.add_named(&stats.widget, Some("stats"));
    content_stack.add_named(&settings, Some("settings"));
    content_stack.set_visible_child_name("library");

    let content_header = adw::HeaderBar::new();
    let content_title = adw::WindowTitle::new("Library", "KomaKit Desktop");
    content_header.set_title_widget(Some(&content_title));

    let content_tv = adw::ToolbarView::new();
    content_tv.add_top_bar(&content_header);
    content_tv.add_top_bar(&browser_banner);
    content_tv.set_content(Some(&paned));

    // Sidebar navigation
    let sidebar_tv = adw::ToolbarView::new();
    let sidebar_header = adw::HeaderBar::new();
    sidebar_header.set_title_widget(Some(&adw::WindowTitle::new("KomaKit", "")));
    sidebar_tv.add_top_bar(&sidebar_header);

    let sidebar_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let nav_list = gtk4::ListBox::new();
    nav_list.add_css_class("navigation-sidebar");
    nav_list.set_vexpand(true);

    let items = [
        ("library", "Library", "kk-library-symbolic"),
        ("updates", "Updates", "kk-updates-symbolic"),
        ("history", "History", "kk-history-symbolic"),
        ("downloads", "Downloads", "kk-download-symbolic"),
        ("browse", "Browse", "kk-browse-symbolic"),
        ("global_search", "Global Search", "kk-search-symbolic"),
        ("extensions", "Extensions", "kk-extension-symbolic"),
        ("repos", "Extension Repos", "kk-repo-symbolic"),
        ("plugins", "Plugins", "kk-plugin-symbolic"),
        ("stats", "Statistics", "kk-stats-symbolic"),
        ("settings", "Settings", "kk-settings-symbolic"),
    ];
    for (_, label, icon) in items {
        let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        row_box.set_margin_start(6);
        row_box.set_margin_end(6);
        row_box.set_margin_top(6);
        row_box.set_margin_bottom(6);
        row_box.append(&gtk4::Image::from_icon_name(icon));
        row_box.append(&gtk4::Label::new(Some(label)));
        nav_list.append(&row_box);
    }
    if let Some(first) = nav_list.row_at_index(0) {
        nav_list.select_row(Some(&first));
    }

    sidebar_box.append(&nav_list);
    sidebar_box.append(&status_label);
    sidebar_tv.set_content(Some(&sidebar_box));

    let split = adw::NavigationSplitView::builder()
        .sidebar(&adw::NavigationPage::new(&sidebar_tv, "KomaKit"))
        .content(&adw::NavigationPage::new(&content_tv, "Library"))
        .min_sidebar_width(200.0)
        .max_sidebar_width(240.0)
        // Shrinking the window keeps the open view in sight, not the sidebar.
        .show_content(true)
        .build();
    toast_overlay.set_child(Some(&split));
    let pinned_row = Rc::new(RefCell::new(None));
    let single_pane = add_breakpoints(
        &window,
        &split,
        &nav_list,
        &pinned_row,
        &content_stack,
        &right_stack,
    );
    // Brings the chosen view to the front when the sidebar or the right pane covers it.
    let reveal_content = {
        let ctx = ctx.clone();
        let split = split.clone();
        move || {
            if single_pane.get() && ctx.right_stack.get_visible() {
                ctx.close_right_pane();
            }
            split.set_show_content(true);
        }
    };

    // Wire callbacks
    {
        let stack = content_stack.clone();
        let title = content_title.clone();
        let nav = nav_list.clone();
        let hist_refresh = Rc::clone(&history.refresh);
        let dl_refresh = Rc::clone(&downloads.refresh);
        let ext_refresh = Rc::clone(&extensions.refresh);
        let stats_refresh = Rc::clone(&stats.refresh);
        nav_list.connect_row_selected(move |list, row| {
            let Some(row) = row else {
                return;
            };
            let pinned = pinned_row.borrow().clone();
            if let Some(pinned) = pinned {
                if *row != pinned {
                    list.select_row(Some(&pinned));
                }
                return;
            }
            let idx = row.index() as usize;
            if let Some((name, label, _)) = items.get(idx) {
                stack.set_visible_child_name(name);
                title.set_title(label);
                if *name == "history" {
                    hist_refresh();
                } else if *name == "downloads" {
                    dl_refresh();
                } else if *name == "extensions" {
                    ext_refresh();
                } else if *name == "stats" {
                    stats_refresh();
                }
            }
        });
        nav_list.connect_row_activated({
            let reveal_content = reveal_content.clone();
            move |_, _| reveal_content()
        });
        *ctx.navigate_cb.borrow_mut() = Some(Box::new(move |route| {
            let target = match route {
                Route::Browse => "browse",
                Route::GlobalSearch => "global_search",
                Route::Extensions => "extensions",
                Route::Settings => "settings",
            };
            if let Some(idx) = items.iter().position(|(name, _, _)| *name == target)
                && let Some(row) = nav.row_at_index(idx as i32)
            {
                nav.select_row(Some(&row));
                reveal_content();
            }
        }));
    }
    {
        let ctx_c = ctx.clone();
        *ctx.open_details_cb.borrow_mut() = Some(Box::new(move |m| show_manga_details(&ctx_c, m)));
    }
    {
        let ctx_c = ctx.clone();
        *ctx.open_reader_cb.borrow_mut() = Some(Box::new(move |t| open_reader_window(&ctx_c, t)));
    }
    {
        let r = Rc::clone(&library.refresh);
        *ctx.refresh_library_cb.borrow_mut() = Some(Box::new(move || r()));
    }
    {
        let r = Rc::clone(&history.refresh);
        *ctx.refresh_history_cb.borrow_mut() = Some(Box::new(move || r()));
    }
    {
        let r = Rc::clone(&browse.refresh);
        let rg = Rc::clone(&global_search.refresh);
        *ctx.refresh_browse_cb.borrow_mut() = Some(Box::new(move || {
            r();
            rg();
        }));
    }
    {
        let r = Rc::clone(&global_search.refresh);
        *ctx.refresh_global_search_cb.borrow_mut() = Some(Box::new(move || r()));
    }
    {
        let r = Rc::clone(&downloads.refresh);
        *ctx.refresh_downloads_cb.borrow_mut() = Some(Box::new(move || r()));
    }

    start_extension_loader(&ctx);
    resume_downloads(&ctx);

    window.present();
    let renderer = window.renderer().map(|renderer| renderer.type_().name());
    tracing::info!("renderer: {}", renderer.unwrap_or("none"));
    if let Some(recovery) = recovery {
        // No timeout: a notice about lost data must not vanish unseen.
        let toast = adw::Toast::builder()
            .title(recovery.to_string())
            .timeout(0)
            .build();
        toast_overlay.add_toast(toast);
    }
}

/// Adapts the window to narrow widths: first the right pane takes the list's place, then the
/// sidebar becomes its own page. The returned flag is set while only one pane is shown;
/// `pinned_row` holds the selected row during a layout change, when GTK moves the focus and
/// would select another one.
fn add_breakpoints(
    window: &adw::ApplicationWindow,
    split: &adw::NavigationSplitView,
    nav_list: &gtk4::ListBox,
    pinned_row: &Rc<RefCell<Option<gtk4::ListBoxRow>>>,
    content_stack: &gtk4::Stack,
    right_stack: &gtk4::Stack,
) -> Rc<Cell<bool>> {
    let single_pane = Rc::new(Cell::new(false));
    let sync = {
        let single_pane = Rc::clone(&single_pane);
        let content_stack = content_stack.clone();
        move |right: &gtk4::Stack| {
            content_stack.set_visible(!(single_pane.get() && right.get_visible()));
        }
    };
    right_stack.connect_visible_notify(sync.clone());

    // The last matching breakpoint wins, so the narrowest comes last.
    for (width, collapse) in [(SINGLE_PANE_WIDTH, false), (SIDEBAR_COLLAPSE_WIDTH, true)] {
        let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            width,
            adw::LengthUnit::Px,
        ));
        let set_narrow = {
            let split = split.clone();
            let nav_list = nav_list.clone();
            let pinned_row = Rc::clone(pinned_row);
            let single_pane = Rc::clone(&single_pane);
            let right_stack = right_stack.clone();
            let sync = sync.clone();
            move |narrow: bool| {
                if pinned_row.borrow().is_none() {
                    pinned_row.replace(nav_list.selected_row());
                    // The focus moves within the next frames.
                    let pinned_row = Rc::clone(&pinned_row);
                    let frames = Cell::new(0);
                    split.add_tick_callback(move |_, _| {
                        frames.set(frames.get() + 1);
                        if frames.get() < 6 {
                            return gtk4::glib::ControlFlow::Continue;
                        }
                        pinned_row.replace(None);
                        gtk4::glib::ControlFlow::Break
                    });
                }
                single_pane.set(narrow);
                sync(&right_stack);
                if collapse {
                    split.set_collapsed(narrow);
                }
            }
        };
        breakpoint.connect_apply({
            let set_narrow = set_narrow.clone();
            move |_| set_narrow(true)
        });
        breakpoint.connect_unapply(move |_| set_narrow(false));
        window.add_breakpoint(breakpoint);
    }
    single_pane
}

/// Moves the divider so neither side of the split is narrower than it can be, when both can fit.
fn fit_panes(paned: &gtk4::Paned) {
    let (Some(start), Some(end)) = (paned.start_child(), paned.end_child()) else {
        return;
    };
    if !start.get_visible() || !end.is_visible() {
        return;
    }
    let min_width = |widget: &gtk4::Widget| widget.measure(gtk4::Orientation::Horizontal, -1).0;
    let low = min_width(&start);
    // One pixel for the handle.
    let high = paned.width() - min_width(&end) - 1;
    if low <= high {
        paned.set_position(paned.position().clamp(low, high));
    }
}
