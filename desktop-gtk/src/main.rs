//! KomaKit Desktop — native Rust GTK4/Libadwaita frontend over a crash-isolated JVM sidecar.

mod app;
mod model;
mod repos;
mod sidecar;
mod store;
mod ui;

use crate::app::{AppCtx, Route, spawn_bg};
use crate::sidecar::SidecarClient;
use crate::store::{StateStore, default_home_dir};
use crate::ui::browse::{
    build_browse_view, build_extensions_view, build_plugins_view, build_repos_view,
};
use crate::ui::details::show_manga_details;
use crate::ui::downloads::build_downloads_view;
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
use std::cell::RefCell;
use std::rc::Rc;

const APP_ID: &str = "rie_zel.komakit.desktop";

fn main() -> gtk4::glib::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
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
    let store = StateStore::new(&home);
    let initial = store.load();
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

    let content_stack = gtk4::Stack::new();
    content_stack.set_hexpand(true);
    content_stack.set_vexpand(true);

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

    let ctx = AppCtx {
        store,
        data: Rc::new(RefCell::new(initial)),
        sidecar: Rc::new(RefCell::new(sidecar)),
        extensions: Rc::new(RefCell::new(Vec::new())),
        toast_overlay: toast_overlay.clone(),
        window: window.clone(),
        status_label: status_label.clone(),
        paned: paned.clone(),
        right_stack: right_stack.clone(),
        details_slot,
        reader_slot,
        navigate_cb: Rc::new(RefCell::new(None)),
        open_details_cb: Rc::new(RefCell::new(None)),
        open_reader_cb: Rc::new(RefCell::new(None)),
        refresh_library_cb: Rc::new(RefCell::new(None)),
        refresh_browse_cb: Rc::new(RefCell::new(None)),
        refresh_global_search_cb: Rc::new(RefCell::new(None)),
        refresh_downloads_cb: Rc::new(RefCell::new(None)),
        downloads_running: Rc::new(RefCell::new(false)),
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
        ("library", "Library", "user-bookmarks-symbolic"),
        ("updates", "Updates", "view-refresh-symbolic"),
        ("history", "History", "document-open-recent-symbolic"),
        ("downloads", "Downloads", "folder-download-symbolic"),
        ("browse", "Browse", "folder-publicshare-symbolic"),
        ("global_search", "Global Search", "system-search-symbolic"),
        ("extensions", "Extensions", "package-x-generic-symbolic"),
        ("repos", "Extension Repos", "network-server-symbolic"),
        ("plugins", "Plugins", "preferences-other-symbolic"),
        ("stats", "Statistics", "utilities-system-monitor-symbolic"),
        ("settings", "Settings", "emblem-system-symbolic"),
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
        .build();
    toast_overlay.set_child(Some(&split));

    // Wire callbacks
    {
        let stack = content_stack.clone();
        let title = content_title.clone();
        let nav = nav_list.clone();
        let hist_refresh = Rc::clone(&history.refresh);
        let dl_refresh = Rc::clone(&downloads.refresh);
        let ext_refresh = Rc::clone(&extensions.refresh);
        let stats_refresh = Rc::clone(&stats.refresh);
        nav_list.connect_row_selected(move |_, row| {
            let Some(row) = row else {
                return;
            };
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

    // Ping sidecar, then auto-load trusted extensions in the background.
    {
        let sc = ctx.sidecar_client();
        let trusted = ctx.data.borrow().trusted_packages.clone();
        let ctx_c = ctx.clone();
        spawn_bg(
            move || {
                let ping = sc.ping()?;
                let mut exts = sc.list_extensions().unwrap_or_default();
                let to_load: Vec<String> = exts
                    .iter()
                    .filter(|e| !e.loaded && trusted.contains(&e.package_name))
                    .map(|e| e.package_name.clone())
                    .collect();
                let mut failed = 0usize;
                for pkg in &to_load {
                    if sc.load_extension_pkg(pkg).is_err() {
                        failed += 1;
                    }
                }
                if !to_load.is_empty()
                    && let Ok(refreshed) = sc.list_extensions()
                {
                    exts = refreshed;
                }
                Ok::<_, anyhow::Error>((ping, exts, to_load.len(), failed))
            },
            move |res| match res {
                Ok((p, exts, auto_count, failed)) => {
                    let loaded_count = exts.iter().filter(|e| e.loaded).count();
                    let total = exts.len();
                    *ctx_c.extensions.borrow_mut() = exts;
                    ctx_c.refresh_browse();
                    if auto_count == 0 {
                        ctx_c.set_status(&format!("Sidecar ready (Java {})", p.java_version));
                    } else if failed == 0 {
                        ctx_c.set_status(&format!(
                            "Sidecar ready (Java {}) • {loaded_count}/{total} loaded",
                            p.java_version
                        ));
                    } else {
                        ctx_c.set_status(&format!(
                            "Sidecar ready (Java {}) • {loaded_count}/{total} loaded ({failed} failed)",
                            p.java_version
                        ));
                    }
                }
                Err(err) => ctx_c.set_status(&format!("Sidecar: {err}")),
            },
        );
    }

    window.present();
}
