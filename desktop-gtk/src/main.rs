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
mod shortcuts;
mod sidecar;
mod store;
mod ui;
mod update;

use crate::app::{AppCtx, Route, spawn_bg, start_extension_loader};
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

/// Prepared environment values for launching from a macOS `.app` bundle.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, PartialEq, Eq)]
struct MacBundleEnv {
    xdg_data_dirs: String,
    gsettings_schema_dir: std::path::PathBuf,
    gdk_pixbuf_module_file: Option<std::path::PathBuf>,
}

/// Computes bundle-local GTK environment paths when `exe` lives inside a
/// `*.app/Contents/MacOS/` bundle with compiled GSettings schemas under `Resources/`.
#[cfg(any(target_os = "macos", test))]
fn prepare_macos_bundle_env(
    exe: &std::path::Path,
    cache_root: &std::path::Path,
    existing_xdg_data_dirs: Option<&str>,
) -> Option<MacBundleEnv> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let contents = exe.parent()?.parent()?;
    let res = contents.join("Resources");
    let schemas = res.join("share/glib-2.0/schemas");
    if !schemas.is_dir() {
        return None;
    }

    let share = res.join("share");
    let xdg_data_dirs = match existing_xdg_data_dirs {
        Some(existing) if !existing.is_empty() => format!("{}:{existing}", share.display()),
        _ => format!("{}:/usr/local/share:/usr/share", share.display()),
    };

    let loaders_dir = res.join("lib/gdk-pixbuf-2.0/2.10.0");
    let template = loaders_dir.join("loaders.cache.in");
    let gdk_pixbuf_module_file = if template.is_file() {
        let mut hasher = DefaultHasher::new();
        contents.hash(&mut hasher);
        env!("CARGO_PKG_VERSION").hash(&mut hasher);
        let cache_file = cache_root.join(format!("loaders-{:016x}.cache", hasher.finish()));
        if !cache_file.is_file()
            && let Ok(content) = std::fs::read_to_string(&template)
        {
            let loaders_path = loaders_dir.join("loaders");
            let rendered = content.replace("@LOADERS@", &loaders_path.to_string_lossy());
            let _ = std::fs::create_dir_all(cache_root);
            let _ = std::fs::write(&cache_file, rendered);
        }
        cache_file.is_file().then_some(cache_file)
    } else {
        None
    };

    Some(MacBundleEnv {
        xdg_data_dirs,
        gsettings_schema_dir: schemas,
        gdk_pixbuf_module_file,
    })
}

/// Points GTK, GSettings, and gdk-pixbuf at the bundled `Contents/Resources/` tree
/// when launched from `KomaKit.app`. Must run before any GLib/GTK call.
#[cfg(target_os = "macos")]
fn configure_macos_bundle_env() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let cache_root = std::env::var_os("HOME").map_or_else(
        || std::env::temp_dir().join("KomaKit"),
        |home| std::path::PathBuf::from(home).join("Library/Caches/KomaKit"),
    );
    let existing_xdg = std::env::var("XDG_DATA_DIRS").ok();
    let Some(env_cfg) = prepare_macos_bundle_env(&exe, &cache_root, existing_xdg.as_deref()) else {
        return;
    };
    // SAFETY: called first thing in main, while single-threaded.
    unsafe {
        std::env::set_var("XDG_DATA_DIRS", &env_cfg.xdg_data_dirs);
        std::env::set_var("GSETTINGS_SCHEMA_DIR", &env_cfg.gsettings_schema_dir);
        if let Some(module_file) = &env_cfg.gdk_pixbuf_module_file {
            std::env::set_var("GDK_PIXBUF_MODULE_FILE", module_file);
        }
    }
}

fn main() -> gtk4::glib::ExitCode {
    #[cfg(target_os = "macos")]
    configure_macos_bundle_env();
    #[cfg(windows)]
    skip_gpu_renderers();

    logging::init(&default_home_dir());
    logging::crash_if_asked();
    update::clean_up_previous();

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        build_ui(app);
    });
    let code = app.run();
    update::spawn_pending_relaunch();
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
    if initial.prefs.dark_theme {
        window.add_css_class("kk-dark");
    }

    let status_label = gtk4::Label::new(Some("Sidecar idle"));
    status_label.set_xalign(0.0);
    status_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    status_label.add_css_class("kk-sidebar-status");
    status_label.set_margin_start(8);
    status_label.set_margin_end(8);
    status_label.set_margin_top(6);
    status_label.set_margin_bottom(8);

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
        toggle_sidebar_cb: Rc::new(RefCell::new(None)),
        sync_layout_cb: Rc::new(RefCell::new(None)),
        set_extensions_badge_cb: Rc::new(RefCell::new(None)),
        set_plugins_badge_cb: Rc::new(RefCell::new(None)),
        refresh_shortcuts_cb: Rc::new(RefCell::new(None)),
        has_overlay_plugin: Rc::new(Cell::new(false)),
        reader_title: Rc::new(RefCell::new(None)),
        active_download: Rc::new(RefCell::new(None)),
        pending_global_query: Rc::new(RefCell::new(None)),
        capturing_shortcut: Rc::new(Cell::new(false)),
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
    content_stack.add_named(&updates.widget, Some("updates"));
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
    content_header.add_css_class("kk-headerbar");
    content_header.set_show_start_title_buttons(false);
    let content_title = adw::WindowTitle::new("Library", "KomaKit Desktop");
    content_header.set_title_widget(Some(&content_title));

    let sidebar_btn = gtk4::ToggleButton::builder()
        .icon_name("kk-sidebar-symbolic")
        .css_classes(["flat"])
        .tooltip_text("Toggle sidebar")
        .active(true)
        .build();
    content_header.pack_start(&sidebar_btn);

    let return_reader_content = adw::ButtonContent::builder()
        .icon_name("kk-reader-symbolic")
        .label("Reader")
        .build();
    let return_reader_btn = gtk4::Button::builder()
        .child(&return_reader_content)
        .css_classes(["suggested-action"])
        .tooltip_text("Return to reader")
        .visible(false)
        .build();
    {
        let ctx_c = ctx.clone();
        return_reader_btn.connect_clicked(move |_| ctx_c.resume_reader_pane());
    }
    content_header.pack_end(&return_reader_btn);

    let content_tv = adw::ToolbarView::new();
    content_tv.add_top_bar(&content_header);
    content_tv.add_top_bar(&browser_banner);
    content_tv.set_content(Some(&paned));

    // Sidebar navigation
    let sidebar_tv = adw::ToolbarView::new();
    sidebar_tv.add_css_class("kk-sidebar");
    let sidebar_header = adw::HeaderBar::new();
    sidebar_header.add_css_class("kk-headerbar");
    sidebar_header.add_css_class("kk-sidebar-header");
    sidebar_header.set_show_end_title_buttons(false);
    sidebar_header.set_title_widget(Some(&adw::WindowTitle::new("KomaKit", "")));
    sidebar_tv.add_top_bar(&sidebar_header);

    let sidebar_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    sidebar_box.add_css_class("kk-sidebar");
    let nav_list = gtk4::ListBox::new();
    nav_list.add_css_class("navigation-sidebar");
    nav_list.add_css_class("kk-nav-list");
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
    for (id, label, icon) in items {
        let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        row_box.set_valign(gtk4::Align::Center);
        let bar = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        bar.set_size_request(3, 18);
        bar.set_valign(gtk4::Align::Center);
        bar.add_css_class("kk-nav-row-bar");
        row_box.append(&bar);

        let img = gtk4::Image::from_icon_name(icon);
        img.set_pixel_size(16);
        img.set_margin_end(10);
        row_box.append(&img);

        let lbl = gtk4::Label::new(Some(label));
        lbl.set_xalign(0.0);
        lbl.set_hexpand(true);
        lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        row_box.append(&lbl);

        if matches!(id, "extensions" | "plugins") {
            let badge = gtk4::Label::builder()
                .css_classes(["kk-nav-badge", "kk-tnum"])
                .valign(gtk4::Align::Center)
                .visible(false)
                .build();
            row_box.append(&badge);
            let slot = if id == "extensions" {
                &ctx.set_extensions_badge_cb
            } else {
                &ctx.set_plugins_badge_cb
            };
            *slot.borrow_mut() = Some(Box::new(move |count: usize| {
                if count > 0 {
                    badge.set_label(&count.to_string());
                    badge.set_visible(true);
                } else {
                    badge.set_visible(false);
                }
            }));
        }

        let row = gtk4::ListBoxRow::builder().child(&row_box).build();
        row.add_css_class("kk-nav-row");
        if matches!(id, "browse" | "plugins") {
            row.add_css_class("kk-nav-group-start");
        }
        nav_list.append(&row);
    }
    if let Some(first) = nav_list.row_at_index(0) {
        nav_list.select_row(Some(&first));
    }

    sidebar_box.append(&nav_list);
    sidebar_box.append(&status_label);
    sidebar_tv.set_content(Some(&sidebar_box));

    let split = adw::OverlaySplitView::builder()
        .sidebar(&sidebar_tv)
        .content(&content_tv)
        .min_sidebar_width(220.0)
        .max_sidebar_width(220.0)
        .pin_sidebar(false)
        .show_sidebar(true)
        .build();
    split
        .bind_property("show-sidebar", &sidebar_btn, "active")
        .bidirectional()
        .sync_create()
        .build();
    toast_overlay.set_child(Some(&split));

    let user_sidebar_open = Rc::new(Cell::new(true));
    let syncing_layout = Rc::new(Cell::new(false));
    let prev_collapsed = Rc::new(Cell::new(false));
    {
        let user_sidebar_open = Rc::clone(&user_sidebar_open);
        let syncing_layout = Rc::clone(&syncing_layout);
        split.connect_show_sidebar_notify(move |s| {
            if !syncing_layout.get() && !s.is_collapsed() {
                user_sidebar_open.set(s.shows_sidebar());
            }
        });
    }

    let pinned_row = Rc::new(RefCell::new(None));
    let narrow_sidebar = Rc::new(Cell::new(false));
    let single_pane = Rc::new(Cell::new(false));
    let current_nav_title = Rc::new(RefCell::new(String::from("Library")));
    let prev_reader_showing = Rc::new(Cell::new(false));

    let sync_layout: Rc<dyn Fn()> = {
        let narrow_sidebar = Rc::clone(&narrow_sidebar);
        let single_pane = Rc::clone(&single_pane);
        let right_stack = right_stack.clone();
        let reader_slot = ctx.reader_slot.clone();
        let content_stack = content_stack.clone();
        let content_title = content_title.clone();
        let current_nav_title = Rc::clone(&current_nav_title);
        let return_reader_btn = return_reader_btn.clone();
        let reader_title = Rc::clone(&ctx.reader_title);
        let split = split.clone();
        let user_sidebar_open = Rc::clone(&user_sidebar_open);
        let syncing_layout = Rc::clone(&syncing_layout);
        let prev_collapsed = Rc::clone(&prev_collapsed);
        let prev_reader_showing = Rc::clone(&prev_reader_showing);
        Rc::new(move || {
            let right_visible = right_stack.is_visible();
            let reader_showing =
                right_visible && right_stack.visible_child_name().as_deref() == Some("reader");
            let has_reader = reader_slot.first_child().is_some();
            let state = compute_layout(LayoutInput {
                narrow_sidebar: narrow_sidebar.get(),
                single_pane: single_pane.get(),
                right_visible,
                reader_showing,
                has_reader,
                user_sidebar_open: user_sidebar_open.get(),
            });

            content_stack.set_visible(state.content_visible);
            return_reader_btn.set_visible(state.return_reader_visible);
            if reader_showing {
                let title_text = reader_title
                    .borrow()
                    .as_deref()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or("Reader")
                    .to_owned();
                content_title.set_title(&title_text);
            } else {
                content_title.set_title(&current_nav_title.borrow());
            }
            if state.return_reader_visible {
                let tooltip = reader_title
                    .borrow()
                    .as_deref()
                    .filter(|t| !t.trim().is_empty())
                    .map_or_else(
                        || "Return to reader".to_owned(),
                        |t| format!("Return to {t}"),
                    );
                return_reader_btn.set_tooltip_text(Some(&tooltip));
            }

            let was_collapsed = prev_collapsed.replace(state.sidebar_collapsed);
            let was_reader_showing = prev_reader_showing.replace(reader_showing);
            if state.sidebar_collapsed != was_collapsed {
                syncing_layout.set(true);
                split.set_collapsed(state.sidebar_collapsed);
                split.set_show_sidebar(state.sidebar_open_on_transition);
                syncing_layout.set(false);
            } else if reader_showing && !was_reader_showing && split.shows_sidebar() {
                syncing_layout.set(true);
                split.set_show_sidebar(false);
                syncing_layout.set(false);
            }
        })
    };

    {
        let sync = Rc::clone(&sync_layout);
        *ctx.sync_layout_cb.borrow_mut() = Some(Box::new(move || sync()));
    }
    {
        let split = split.clone();
        *ctx.toggle_sidebar_cb.borrow_mut() = Some(Box::new(move || {
            split.set_show_sidebar(!split.shows_sidebar());
        }));
    }

    {
        let key_ctrl = gtk4::EventControllerKey::new();
        key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let ctx_c = ctx.clone();
        let win_weak = window.downgrade();
        key_ctrl.connect_key_pressed(move |_, key, _, state| {
            let Some(win) = win_weak.upgrade() else {
                return gtk4::glib::Propagation::Proceed;
            };
            if ctx_c.capturing_shortcut.get() {
                return gtk4::glib::Propagation::Proceed;
            }
            let Some(combo) = shortcuts::KeyCombo::from_gdk(key, state) else {
                return gtk4::glib::Propagation::Proceed;
            };
            if let Some(focus) = gtk4::prelude::GtkWindowExt::focus(&win)
                && (focus.is::<gtk4::Editable>() || focus.is::<gtk4::TextView>())
                && !combo.ctrl
                && !combo.alt
                && !combo.is_function_key()
            {
                return gtk4::glib::Propagation::Proceed;
            }
            let action = {
                let data = ctx_c.data.borrow();
                shortcuts::lookup(
                    &data.prefs.shortcuts,
                    &combo,
                    shortcuts::ShortcutScope::Window,
                )
            };
            match action {
                Some(shortcuts::ShortcutAction::ToggleSidebar) => ctx_c.toggle_sidebar(),
                Some(shortcuts::ShortcutAction::ToggleFullscreen) => {
                    if win.is_fullscreen() {
                        win.unfullscreen();
                    } else {
                        win.fullscreen();
                    }
                }
                _ => return gtk4::glib::Propagation::Proceed,
            }
            gtk4::glib::Propagation::Stop
        });
        window.add_controller(key_ctrl);
    }

    add_breakpoints(
        &window,
        &split,
        &nav_list,
        &pinned_row,
        &narrow_sidebar,
        &single_pane,
        &right_stack,
        &sync_layout,
    );

    // Brings the chosen view to the front, parking any open reader instead of destroying it.
    let reveal_content = {
        let ctx = ctx.clone();
        let split = split.clone();
        let single_pane = Rc::clone(&single_pane);
        move || {
            if ctx.right_stack.is_visible() {
                if ctx.right_stack.visible_child_name().as_deref() == Some("reader") {
                    ctx.park_reader_pane();
                } else if single_pane.get() {
                    if ctx.reader_slot.first_child().is_some() {
                        ctx.right_stack.set_visible(false);
                        ctx.sync_layout();
                    } else {
                        ctx.close_right_pane();
                    }
                }
            }
            if split.is_collapsed() {
                split.set_show_sidebar(false);
            }
        }
    };

    // Wire callbacks
    {
        let stack = content_stack.clone();
        let title = content_title.clone();
        let current_nav_title = Rc::clone(&current_nav_title);
        let right_stack_for_nav = right_stack.clone();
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
                *current_nav_title.borrow_mut() = (*label).to_owned();
                let reader_showing = right_stack_for_nav.is_visible()
                    && right_stack_for_nav.visible_child_name().as_deref() == Some("reader");
                if !reader_showing {
                    title.set_title(label);
                }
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
    start_update_badge_checks(&ctx);
    resume_downloads(&ctx);

    {
        let ctx_auto = ctx.clone();
        let trigger = Rc::clone(&updates.trigger_check);
        gtk4::glib::timeout_add_seconds_local_once(6, move || {
            let (schedule, last_ms) = {
                let d = ctx_auto.data.borrow();
                (d.prefs.library_auto_update, d.prefs.last_library_update_ms)
            };
            let due = match schedule {
                crate::model::LibraryAutoUpdate::Off => false,
                crate::model::LibraryAutoUpdate::OnStartup => true,
                other => other.interval_ms().is_some_and(|interval| {
                    crate::store::now_ms().saturating_sub(last_ms) >= interval
                }),
            };
            if due {
                trigger(true);
            }
        });
    }
    {
        let ctx_auto = ctx.clone();
        let trigger = Rc::clone(&updates.trigger_check);
        gtk4::glib::timeout_add_seconds_local(300, move || {
            let (schedule, last_ms) = {
                let d = ctx_auto.data.borrow();
                (d.prefs.library_auto_update, d.prefs.last_library_update_ms)
            };
            if schedule
                .interval_ms()
                .is_some_and(|interval| crate::store::now_ms().saturating_sub(last_ms) >= interval)
            {
                trigger(true);
            }
            gtk4::glib::ControlFlow::Continue
        });
    }

    window.present();
    #[cfg(debug_assertions)]
    if let Ok(view) = std::env::var("KOMAKIT_QA_VIEW") {
        let ctx_qa = ctx.clone();
        let nav_qa = nav_list.clone();
        gtk4::glib::idle_add_local_once(move || match view.as_str() {
            "details" => {
                if let Some(m) = ctx_qa.data.borrow().library.first().cloned() {
                    ctx_qa.open_details(m);
                }
            }
            "updates" => nav_qa.select_row(nav_qa.row_at_index(1).as_ref()),
            "history" => nav_qa.select_row(nav_qa.row_at_index(2).as_ref()),
            "downloads" => nav_qa.select_row(nav_qa.row_at_index(3).as_ref()),
            "browse" => nav_qa.select_row(nav_qa.row_at_index(4).as_ref()),
            "plugins" => nav_qa.select_row(nav_qa.row_at_index(8).as_ref()),
            "stats" => nav_qa.select_row(nav_qa.row_at_index(9).as_ref()),
            "settings" => nav_qa.select_row(nav_qa.row_at_index(10).as_ref()),
            _ => {}
        });
    }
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
    crate::ui::app_updates::check_on_startup(&ctx);
}

/// Refreshes the sidebar update badges for installed extensions and plugins after startup.
fn start_update_badge_checks(ctx: &AppCtx) {
    let ctx_wait = ctx.clone();
    let attempts = Cell::new(0u32);
    gtk4::glib::timeout_add_seconds_local(1, move || {
        attempts.set(attempts.get() + 1);
        let ready = ctx_wait.sidecar_client().spawn_generation() > 0
            && ctx_wait.status_label.text().starts_with("Sidecar ready");
        if !ready {
            return if attempts.get() >= 60 {
                gtk4::glib::ControlFlow::Break
            } else {
                gtk4::glib::ControlFlow::Continue
            };
        }

        ctx_wait.recompute_extension_update_count();

        let auto_check_plugins = ctx_wait.data.borrow().prefs.auto_check_plugin_updates;
        let sc = ctx_wait.sidecar_client();
        let ctx_p = ctx_wait.clone();
        spawn_bg(
            move || match sc.plugin_list() {
                Ok(plugins) => {
                    let count = if auto_check_plugins {
                        Some(
                            plugins
                                .iter()
                                .filter(|p| p.updatable)
                                .filter(|p| {
                                    sc.plugin_check_update(&p.package_name)
                                        .is_ok_and(|check| check.has_update)
                                })
                                .count(),
                        )
                    } else {
                        None
                    };
                    Some((plugins, count))
                }
                Err(_) => None,
            },
            move |res| {
                if let Some((plugins, count)) = res {
                    ctx_p.sync_overlay_plugin_state(&plugins);
                    if let Some(count) = count {
                        ctx_p.set_plugins_update_count(count);
                    }
                }
            },
        );

        gtk4::glib::ControlFlow::Break
    });

    let (auto_ext, urls) = {
        let d = ctx.data.borrow();
        let urls: Vec<String> = d.repos.iter().map(|r| r.index_url.clone()).collect();
        (d.prefs.auto_check_extension_updates, urls)
    };
    if auto_ext && !urls.is_empty() {
        let ctx_ext = ctx.clone();
        spawn_bg(
            move || {
                urls.into_iter()
                    .map(|u| crate::repos::fetch_repo(&u))
                    .collect::<Vec<_>>()
            },
            move |results| {
                let mut any_ok = false;
                for (repo, entries) in results.into_iter().flatten() {
                    crate::store::add_or_update_repo(&mut ctx_ext.data.borrow_mut(), repo, entries);
                    any_ok = true;
                }
                if any_ok {
                    ctx_ext.persist();
                }
                ctx_ext.recompute_extension_update_count();
            },
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LayoutInput {
    narrow_sidebar: bool,
    single_pane: bool,
    right_visible: bool,
    reader_showing: bool,
    has_reader: bool,
    user_sidebar_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LayoutState {
    content_visible: bool,
    return_reader_visible: bool,
    sidebar_collapsed: bool,
    sidebar_open_on_transition: bool,
}

#[must_use]
fn compute_layout(input: LayoutInput) -> LayoutState {
    let sidebar_collapsed = input.narrow_sidebar || input.reader_showing;
    let content_visible = !input.reader_showing && !(input.single_pane && input.right_visible);
    let return_reader_visible = input.has_reader && !input.reader_showing;
    let sidebar_open_on_transition = if sidebar_collapsed {
        false
    } else {
        input.user_sidebar_open
    };
    LayoutState {
        content_visible,
        return_reader_visible,
        sidebar_collapsed,
        sidebar_open_on_transition,
    }
}

/// Computes the next active breakpoint level (0 = wide, 1 = single pane, 2 = narrow sidebar).
#[must_use]
fn apply_breakpoint(active_bp: u8, bp: u8, applying: bool) -> u8 {
    if applying {
        bp
    } else if active_bp == bp {
        0
    } else {
        active_bp
    }
}

/// Returns `(single_pane, narrow_sidebar)` flags for the given active breakpoint level.
#[must_use]
fn breakpoint_flags(active_bp: u8) -> (bool, bool) {
    (active_bp >= 1, active_bp >= 2)
}

/// Adapts the window to narrow widths: first the right pane takes the list's place, then the
/// sidebar collapses into an overlay drawer. `pinned_row` holds the selected row during a layout
/// change, when GTK moves the focus and would select another one.
#[allow(clippy::too_many_arguments)]
fn add_breakpoints(
    window: &adw::ApplicationWindow,
    split: &adw::OverlaySplitView,
    nav_list: &gtk4::ListBox,
    pinned_row: &Rc<RefCell<Option<gtk4::ListBoxRow>>>,
    narrow_sidebar: &Rc<Cell<bool>>,
    single_pane: &Rc<Cell<bool>>,
    right_stack: &gtk4::Stack,
    sync_layout: &Rc<dyn Fn()>,
) {
    right_stack.connect_visible_notify({
        let sync = Rc::clone(sync_layout);
        move |_| sync()
    });
    right_stack.connect_visible_child_name_notify({
        let sync = Rc::clone(sync_layout);
        move |_| sync()
    });

    // Libadwaita only keeps the last matching breakpoint active, so track a single level.
    let active_bp = Rc::new(Cell::new(0u8));
    for (width, bp_level) in [(SINGLE_PANE_WIDTH, 1u8), (SIDEBAR_COLLAPSE_WIDTH, 2u8)] {
        let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            width,
            adw::LengthUnit::Px,
        ));
        let set_bp = {
            let split = split.clone();
            let nav_list = nav_list.clone();
            let pinned_row = Rc::clone(pinned_row);
            let active_bp = Rc::clone(&active_bp);
            let narrow_sidebar = Rc::clone(narrow_sidebar);
            let single_pane = Rc::clone(single_pane);
            let sync = Rc::clone(sync_layout);
            move |applying: bool| {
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
                let next = apply_breakpoint(active_bp.get(), bp_level, applying);
                active_bp.set(next);
                let (sp, ns) = breakpoint_flags(next);
                single_pane.set(sp);
                narrow_sidebar.set(ns);
                sync();
            }
        };
        breakpoint.connect_apply({
            let set_bp = set_bp.clone();
            move |_| set_bp(true)
        });
        breakpoint.connect_unapply(move |_| set_bp(false));
        window.add_breakpoint(breakpoint);
    }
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

#[cfg(test)]
mod tests {
    use super::{
        LayoutInput, LayoutState, apply_breakpoint, breakpoint_flags, compute_layout,
        prepare_macos_bundle_env,
    };

    #[test]
    fn breakpoint_transitions_keep_single_pane_while_narrow() {
        assert_eq!(breakpoint_flags(0), (false, false));
        assert_eq!(breakpoint_flags(1), (true, false));
        assert_eq!(breakpoint_flags(2), (true, true));

        // Wide -> single pane -> narrow (apply before unapply)
        let bp = apply_breakpoint(0, 1, true);
        assert_eq!(breakpoint_flags(bp), (true, false));
        let bp = apply_breakpoint(bp, 2, true);
        assert_eq!(breakpoint_flags(bp), (true, true));
        let bp = apply_breakpoint(bp, 1, false);
        assert_eq!(breakpoint_flags(bp), (true, true));

        // Narrow -> single pane (apply before unapply)
        let bp = apply_breakpoint(2, 1, true);
        assert_eq!(breakpoint_flags(bp), (true, false));
        let bp = apply_breakpoint(bp, 2, false);
        assert_eq!(breakpoint_flags(bp), (true, false));

        // Narrow -> single pane (unapply before apply)
        let bp = apply_breakpoint(2, 2, false);
        assert_eq!(breakpoint_flags(bp), (false, false));
        let bp = apply_breakpoint(bp, 1, true);
        assert_eq!(breakpoint_flags(bp), (true, false));

        // Narrow -> wide directly
        let bp = apply_breakpoint(2, 2, false);
        assert_eq!(breakpoint_flags(bp), (false, false));

        // Wide -> narrow directly
        let bp = apply_breakpoint(0, 2, true);
        assert_eq!(breakpoint_flags(bp), (true, true));
    }

    #[test]
    fn wide_browsing_respects_user_sidebar_open() {
        assert_eq!(
            compute_layout(LayoutInput {
                narrow_sidebar: false,
                single_pane: false,
                right_visible: false,
                reader_showing: false,
                has_reader: false,
                user_sidebar_open: true,
            }),
            LayoutState {
                content_visible: true,
                return_reader_visible: false,
                sidebar_collapsed: false,
                sidebar_open_on_transition: true,
            }
        );

        assert_eq!(
            compute_layout(LayoutInput {
                narrow_sidebar: false,
                single_pane: false,
                right_visible: false,
                reader_showing: false,
                has_reader: false,
                user_sidebar_open: false,
            }),
            LayoutState {
                content_visible: true,
                return_reader_visible: false,
                sidebar_collapsed: false,
                sidebar_open_on_transition: false,
            }
        );
    }

    #[test]
    fn wide_details_keeps_two_pane_layout() {
        assert_eq!(
            compute_layout(LayoutInput {
                narrow_sidebar: false,
                single_pane: false,
                right_visible: true,
                reader_showing: false,
                has_reader: false,
                user_sidebar_open: true,
            }),
            LayoutState {
                content_visible: true,
                return_reader_visible: false,
                sidebar_collapsed: false,
                sidebar_open_on_transition: true,
            }
        );
    }

    #[test]
    fn wide_reader_collapses_sidebar_and_hides_content() {
        assert_eq!(
            compute_layout(LayoutInput {
                narrow_sidebar: false,
                single_pane: false,
                right_visible: true,
                reader_showing: true,
                has_reader: true,
                user_sidebar_open: true,
            }),
            LayoutState {
                content_visible: false,
                return_reader_visible: false,
                sidebar_collapsed: true,
                sidebar_open_on_transition: false,
            }
        );
    }

    #[test]
    fn wide_parked_reader_restores_sidebar_and_shows_return_button() {
        assert_eq!(
            compute_layout(LayoutInput {
                narrow_sidebar: false,
                single_pane: false,
                right_visible: false,
                reader_showing: false,
                has_reader: true,
                user_sidebar_open: true,
            }),
            LayoutState {
                content_visible: true,
                return_reader_visible: true,
                sidebar_collapsed: false,
                sidebar_open_on_transition: true,
            }
        );
    }

    #[test]
    fn wide_parked_reader_with_details_open_keeps_two_pane_and_return_button() {
        assert_eq!(
            compute_layout(LayoutInput {
                narrow_sidebar: false,
                single_pane: false,
                right_visible: true,
                reader_showing: false,
                has_reader: true,
                user_sidebar_open: true,
            }),
            LayoutState {
                content_visible: true,
                return_reader_visible: true,
                sidebar_collapsed: false,
                sidebar_open_on_transition: true,
            }
        );
    }

    #[test]
    fn narrow_single_pane_with_details_hides_content() {
        assert_eq!(
            compute_layout(LayoutInput {
                narrow_sidebar: false,
                single_pane: true,
                right_visible: true,
                reader_showing: false,
                has_reader: false,
                user_sidebar_open: true,
            }),
            LayoutState {
                content_visible: false,
                return_reader_visible: false,
                sidebar_collapsed: false,
                sidebar_open_on_transition: true,
            }
        );
    }

    #[test]
    fn narrow_sidebar_collapses_while_browsing() {
        assert_eq!(
            compute_layout(LayoutInput {
                narrow_sidebar: true,
                single_pane: true,
                right_visible: false,
                reader_showing: false,
                has_reader: false,
                user_sidebar_open: true,
            }),
            LayoutState {
                content_visible: true,
                return_reader_visible: false,
                sidebar_collapsed: true,
                sidebar_open_on_transition: false,
            }
        );
    }

    #[test]
    fn macos_bundle_env_returns_none_outside_bundle() {
        let base =
            std::env::temp_dir().join(format!("komakit_mac_env_none_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let exe = base.join("target/debug/komakit-gtk");
        let cache = base.join("cache");
        std::fs::create_dir_all(exe.parent().expect("exe parent")).expect("create exe dir");
        std::fs::write(&exe, b"").expect("write exe");

        assert_eq!(prepare_macos_bundle_env(&exe, &cache, None), None);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn macos_bundle_env_prepares_paths_and_loader_cache() {
        let base = std::env::temp_dir().join(format!("komakit_mac_env_ok_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let contents = base.join("KomaKit.app/Contents");
        let exe = contents.join("MacOS/komakit-gtk");
        let schemas = contents.join("Resources/share/glib-2.0/schemas");
        let loaders_dir = contents.join("Resources/lib/gdk-pixbuf-2.0/2.10.0");
        let cache = base.join("cache");

        std::fs::create_dir_all(exe.parent().expect("exe parent")).expect("create macos dir");
        std::fs::create_dir_all(&schemas).expect("create schemas dir");
        std::fs::create_dir_all(&loaders_dir).expect("create loaders dir");
        std::fs::write(&exe, b"").expect("write exe");
        std::fs::write(
            loaders_dir.join("loaders.cache.in"),
            "\"@LOADERS@/libpixbufloader_svg.so\"\n",
        )
        .expect("write template");

        let env_cfg = prepare_macos_bundle_env(&exe, &cache, Some("/custom/share"))
            .expect("bundle env should be detected");
        assert_eq!(
            env_cfg.xdg_data_dirs,
            format!(
                "{}:/custom/share",
                contents.join("Resources/share").display()
            )
        );
        assert_eq!(env_cfg.gsettings_schema_dir, schemas);

        let cache_file = env_cfg
            .gdk_pixbuf_module_file
            .expect("loader cache file should be generated");
        let name = cache_file
            .file_name()
            .and_then(|n| n.to_str())
            .expect("utf-8 filename");
        assert!(name.starts_with("loaders-") && name.ends_with(".cache"));
        let rendered = std::fs::read_to_string(&cache_file).expect("read cache");
        assert_eq!(
            rendered,
            format!(
                "\"{}/libpixbufloader_svg.so\"\n",
                loaders_dir.join("loaders").display()
            )
        );

        let env_default_xdg = prepare_macos_bundle_env(&exe, &cache, None)
            .expect("bundle env with default XDG_DATA_DIRS");
        assert_eq!(
            env_default_xdg.xdg_data_dirs,
            format!(
                "{}:/usr/local/share:/usr/share",
                contents.join("Resources/share").display()
            )
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
