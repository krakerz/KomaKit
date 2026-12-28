//! Plugins manager view: install/uninstall APKs, trust review with signer SHA-256
//! fingerprint, GitHub release updates, full GFM changelogs, and declarative settings.

use crate::app::{AppCtx, spawn_bg};
use crate::model::{
    Category, PluginInfo, PluginReleaseCheck, PluginSettingsPayload, SettingItem, SettingValue,
};
use crate::store::{
    UNCATEGORIZED_CATEGORY_ID, plugin_auto_enable_category_ids, set_plugin_auto_enable_categories,
};
use crate::ui::markdown::render_gfm;
use crate::ui::wrap_row;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

type PendingTextSave = Rc<dyn Fn()>;
type RefreshFn = Rc<dyn Fn()>;
type RenderFn = Rc<dyn Fn()>;

const SLIDER_DEBOUNCE_MS: u64 = 200;

/// Builds the Plugins manager view shown in the Browse -> Plugins tab.
fn sync_plugins_update_badge(
    ctx: &AppCtx,
    updates_cache: &RefCell<BTreeMap<String, PluginReleaseCheck>>,
) {
    let available = updates_cache
        .borrow()
        .values()
        .filter(|c| c.has_update)
        .count();
    ctx.set_plugins_update_count(available);
}

pub fn build_plugins_view(ctx: &AppCtx) -> gtk4::Box {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    root.set_margin_start(16);
    root.set_margin_end(16);
    root.set_margin_top(12);
    root.set_margin_bottom(16);

    let install_btn = gtk4::Button::builder()
        .label("Install Plugin APK…")
        .css_classes(["kk-cta"])
        .build();
    let check_updates_btn = gtk4::Button::new();
    let check_content = adw::ButtonContent::builder()
        .icon_name("kk-refresh-symbolic")
        .label("Check Updates")
        .build();
    check_updates_btn.set_child(Some(&check_content));
    let clear_caches_btn = gtk4::Button::builder().label("Clear All Caches").build();
    let bar = wrap_row(&[
        install_btn.upcast_ref(),
        check_updates_btn.upcast_ref(),
        clear_caches_btn.upcast_ref(),
    ]);
    root.append(&bar);

    let list = gtk4::ListBox::new();
    list.add_css_class("kk-flat-list");
    list.set_selection_mode(gtk4::SelectionMode::None);
    root.append(&list);

    let plugins_state: Rc<RefCell<Vec<PluginInfo>>> = Rc::new(RefCell::new(Vec::new()));
    let updates_cache: Rc<RefCell<BTreeMap<String, PluginReleaseCheck>>> =
        Rc::new(RefCell::new(BTreeMap::new()));
    let loading = Rc::new(Cell::new(false));
    let loaded_once = Rc::new(Cell::new(false));

    let refresh_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
    let render_slot: Rc<RefCell<Option<RenderFn>>> = Rc::new(RefCell::new(None));

    let render: RenderFn = {
        let ctx_c = ctx.clone();
        let list = list.clone();
        let plugins_state = Rc::clone(&plugins_state);
        let updates_cache = Rc::clone(&updates_cache);
        let loading = Rc::clone(&loading);
        let loaded_once = Rc::clone(&loaded_once);
        let refresh_slot = Rc::clone(&refresh_slot);
        let render_slot = Rc::clone(&render_slot);
        Rc::new(move || {
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }

            let plugins = plugins_state.borrow().clone();
            if loaded_once.get() {
                ctx_c.sync_overlay_plugin_state(&plugins);
            }
            if plugins.is_empty() {
                if loading.get() && !loaded_once.get() {
                    list.append(&adw::ActionRow::builder().title("Loading plugins…").build());
                } else {
                    list.append(
                        &adw::ActionRow::builder()
                            .title("No plugins installed")
                            .subtitle(
                                "Install a signed KomaKit plugin APK (such as Fukidashi) to add live translation and reader tools.",
                            )
                            .build(),
                    );
                }
                return;
            }

            let updates = updates_cache.borrow().clone();
            for plugin in plugins {
                let release_check = updates.get(&plugin.package_name).cloned();
                let row = build_plugin_row(
                    &ctx_c,
                    &plugin,
                    release_check,
                    &plugins_state,
                    &updates_cache,
                    &refresh_slot,
                    &render_slot,
                );
                list.append(&row);
            }
        })
    };
    *render_slot.borrow_mut() = Some(Rc::clone(&render));

    let refresh: RefreshFn = {
        let ctx_c = ctx.clone();
        let plugins_state = Rc::clone(&plugins_state);
        let loading = Rc::clone(&loading);
        let loaded_once = Rc::clone(&loaded_once);
        let render = Rc::clone(&render);
        Rc::new(move || {
            if loading.get() {
                return;
            }
            loading.set(true);
            if !loaded_once.get() {
                render();
            }
            let sc = ctx_c.sidecar_client();
            let ctx_done = ctx_c.clone();
            let plugins_state = Rc::clone(&plugins_state);
            let loading = Rc::clone(&loading);
            let loaded_once = Rc::clone(&loaded_once);
            let render = Rc::clone(&render);
            spawn_bg(
                move || sc.plugin_list(),
                move |res| {
                    loading.set(false);
                    loaded_once.set(true);
                    match res {
                        Ok(list) => *plugins_state.borrow_mut() = list,
                        Err(err) => ctx_done.toast(&format!("Failed to load plugins: {err}")),
                    }
                    render();
                },
            );
        })
    };
    *refresh_slot.borrow_mut() = Some(Rc::clone(&refresh));

    {
        let ctx_c = ctx.clone();
        let refresh = Rc::clone(&refresh);
        install_btn.connect_clicked(move |_| {
            let filters = gio::ListStore::new::<gtk4::FileFilter>();
            let apk_filter = gtk4::FileFilter::new();
            apk_filter.set_name(Some("Android Package (*.apk)"));
            apk_filter.add_suffix("apk");
            filters.append(&apk_filter);
            let all_filter = gtk4::FileFilter::new();
            all_filter.set_name(Some("All files"));
            all_filter.add_pattern("*");
            filters.append(&all_filter);

            let dlg = gtk4::FileDialog::builder()
                .title("Select KomaKit Plugin APK")
                .filters(&filters)
                .default_filter(&apk_filter)
                .build();
            let ctx_d = ctx_c.clone();
            let refresh_d = Rc::clone(&refresh);
            dlg.open(Some(&ctx_c.window), gio::Cancellable::NONE, move |res| {
                let Some(path): Option<PathBuf> = res.ok().and_then(|file| file.path()) else {
                    return;
                };
                let sc = ctx_d.sidecar_client();
                let ctx_p = ctx_d.clone();
                let refresh_p = Rc::clone(&refresh_d);
                spawn_bg(
                    move || sc.plugin_install(&path),
                    move |res| match res {
                        Ok(info) => {
                            ctx_p.toast(&format!("Installed {}", info.name));
                            refresh_p();
                            if !info.trusted {
                                let refresh_t = Rc::clone(&refresh_p);
                                open_trust_dialog(&ctx_p, &info, Rc::new(move || refresh_t()));
                            }
                        }
                        Err(err) => ctx_p.toast(&format!("Install failed: {err}")),
                    },
                );
            });
        });
    }

    {
        let ctx_c = ctx.clone();
        let updates_cache = Rc::clone(&updates_cache);
        let render = Rc::clone(&render);
        let btn = check_updates_btn.clone();
        check_updates_btn.connect_clicked(move |_| {
            btn.set_sensitive(false);
            let sc = ctx_c.sidecar_client();
            let ctx_d = ctx_c.clone();
            let updates_cache = Rc::clone(&updates_cache);
            let render = Rc::clone(&render);
            let btn_done = btn.clone();
            spawn_bg(
                move || {
                    let plugins = sc.plugin_list()?;
                    let updatable: Vec<PluginInfo> =
                        plugins.into_iter().filter(|p| p.updatable).collect();
                    let total_updatable = updatable.len();
                    let mut checks = BTreeMap::new();
                    let mut errors = Vec::new();
                    for plugin in updatable {
                        match sc.plugin_check_update(&plugin.package_name) {
                            Ok(check) => {
                                checks.insert(plugin.package_name, check);
                            }
                            Err(err) => errors.push(format!("{}: {err}", plugin.name)),
                        }
                    }
                    Ok::<_, anyhow::Error>((total_updatable, checks, errors))
                },
                move |res| {
                    btn_done.set_sensitive(true);
                    match res {
                        Ok((total_updatable, checks, errors)) => {
                            let available = checks.values().filter(|c| c.has_update).count();
                            {
                                let mut cache = updates_cache.borrow_mut();
                                for (pkg, check) in checks {
                                    cache.insert(pkg, check);
                                }
                            }
                            sync_plugins_update_badge(&ctx_d, &updates_cache);
                            render();
                            if !errors.is_empty() {
                                ctx_d.toast(&format!("Update check errors: {}", errors.join("; ")));
                            } else if total_updatable == 0 {
                                ctx_d.toast("No updatable plugins installed");
                            } else if available > 0 {
                                ctx_d.toast(&format!("{available} plugin update(s) available"));
                            } else {
                                ctx_d.toast("All plugins are up to date");
                            }
                        }
                        Err(err) => ctx_d.toast(&format!("Update check failed: {err}")),
                    }
                },
            );
        });
    }

    {
        let ctx_c = ctx.clone();
        clear_caches_btn.connect_clicked(move |_| {
            let dlg = adw::AlertDialog::builder()
                .heading("Clear all plugin caches?")
                .body("Cached data from all installed plugins will be removed.")
                .build();
            dlg.add_response("cancel", "Cancel");
            dlg.add_response("clear", "Clear");
            dlg.set_response_appearance("clear", adw::ResponseAppearance::Destructive);
            let ctx_d = ctx_c.clone();
            dlg.connect_response(None, move |_, resp| {
                if resp != "clear" {
                    return;
                }
                let sc = ctx_d.sidecar_client();
                let ctx_done = ctx_d.clone();
                spawn_bg(
                    move || sc.plugin_clear_cache(None),
                    move |res| match res {
                        Ok(_) => ctx_done.toast("Cleared plugin caches"),
                        Err(err) => ctx_done.toast(&format!("Failed to clear caches: {err}")),
                    },
                );
            });
            dlg.present(Some(&ctx_c.window));
        });
    }

    {
        let refresh_map = Rc::clone(&refresh);
        root.connect_map(move |_| refresh_map());
    }

    refresh();
    root
}

fn build_plugin_row(
    ctx: &AppCtx,
    plugin: &PluginInfo,
    release_check: Option<PluginReleaseCheck>,
    plugins_state: &Rc<RefCell<Vec<PluginInfo>>>,
    updates_cache: &Rc<RefCell<BTreeMap<String, PluginReleaseCheck>>>,
    refresh_slot: &Rc<RefCell<Option<RefreshFn>>>,
    render_slot: &Rc<RefCell<Option<RenderFn>>>,
) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::builder()
        .activatable(false)
        .selectable(false)
        .css_classes(["kk-flat-row"])
        .build();

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    card.set_margin_start(14);
    card.set_margin_end(14);
    card.set_margin_top(12);
    card.set_margin_bottom(12);

    // Header row: name + version + status pill + enable switch
    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let title_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    title_box.set_hexpand(true);

    let title_line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let name_label = gtk4::Label::new(Some(&plugin.name));
    name_label.set_xalign(0.0);
    name_label.add_css_class("heading");
    title_line.append(&name_label);

    let version_text = plugin_version_label(plugin);
    let version_label = gtk4::Label::new(Some(&version_text));
    version_label.add_css_class("dim-label");
    version_label.add_css_class("caption");
    version_label.add_css_class("kk-tnum");
    version_label.set_valign(gtk4::Align::Center);
    title_line.append(&version_label);

    let status_pill = build_status_pill(plugin);
    title_line.append(&status_pill);
    title_box.append(&title_line);

    let pkg_label = gtk4::Label::new(Some(&plugin.package_name));
    pkg_label.set_xalign(0.0);
    pkg_label.add_css_class("dim-label");
    pkg_label.add_css_class("caption");
    pkg_label.add_css_class("monospace");
    title_box.append(&pkg_label);

    header.append(&title_box);

    let switch = gtk4::Switch::new();
    switch.set_valign(gtk4::Align::Center);
    let updating = Rc::new(Cell::new(true));
    switch.set_active(plugin.enabled && plugin.trusted && plugin.api_compatible);
    updating.set(false);
    let can_enable = plugin.trusted && plugin.api_compatible;
    switch.set_sensitive(can_enable);
    let tooltip = if !plugin.trusted {
        "Trust this plugin first to enable it"
    } else if !plugin.api_compatible {
        "Incompatible plugin API version"
    } else {
        "Enable plugin"
    };
    switch.set_tooltip_text(Some(tooltip));

    {
        let ctx_c = ctx.clone();
        let pkg = plugin.package_name.clone();
        let name = plugin.name.clone();
        let plugins_state = Rc::clone(plugins_state);
        let refresh_slot = Rc::clone(refresh_slot);
        let render_slot = Rc::clone(render_slot);
        let updating = Rc::clone(&updating);
        switch.connect_state_set(move |sw, desired| {
            if updating.get() {
                return glib::Propagation::Proceed;
            }
            sw.set_sensitive(false);
            let sc = ctx_c.sidecar_client();
            let ctx_done = ctx_c.clone();
            let pkg_req = pkg.clone();
            let pkg_match = pkg.clone();
            let name_err = name.clone();
            let plugins_state = Rc::clone(&plugins_state);
            let refresh_slot = Rc::clone(&refresh_slot);
            let render_slot = Rc::clone(&render_slot);
            spawn_bg(
                move || sc.plugin_set_enabled(&pkg_req, desired),
                move |res| match res {
                    Ok(updated) => {
                        {
                            let mut list = plugins_state.borrow_mut();
                            if let Some(slot) =
                                list.iter_mut().find(|p| p.package_name == pkg_match)
                            {
                                *slot = updated;
                            }
                        }
                        if let Some(render) = render_slot.borrow().as_ref() {
                            render();
                        }
                    }
                    Err(err) => {
                        ctx_done.toast(&format!("Failed to toggle {name_err}: {err}"));
                        if let Some(refresh) = refresh_slot.borrow().as_ref() {
                            refresh();
                        }
                    }
                },
            );
            glib::Propagation::Stop
        });
    }
    header.append(&switch);
    card.append(&header);

    // Description
    if !plugin.description.trim().is_empty() {
        let desc = gtk4::Label::new(Some(plugin.description.trim()));
        desc.set_xalign(0.0);
        desc.set_wrap(true);
        desc.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        card.append(&desc);
    }

    // Platform / API / load error warnings
    if !plugin.supports_desktop() {
        let warn_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let icon = gtk4::Image::from_icon_name("kk-shield-alert-symbolic");
        icon.add_css_class("warning");
        warn_box.append(&icon);
        let msg = gtk4::Label::new(Some(
            "Not declared for desktop — manifest omits desktop platform; some Android-only features may fail.",
        ));
        msg.set_xalign(0.0);
        msg.set_wrap(true);
        msg.add_css_class("warning");
        warn_box.append(&msg);
        card.append(&warn_box);
    }

    if !plugin.api_compatible {
        let err = gtk4::Label::new(Some("Incompatible plugin API version (requires API 1)"));
        err.set_xalign(0.0);
        err.set_wrap(true);
        err.add_css_class("error");
        card.append(&err);
    }

    if let Some(load_error) = plugin.load_error.as_deref().filter(|e| !e.is_empty()) {
        let err = gtk4::Label::new(Some(&format!("Failed to load: {load_error}")));
        err.set_xalign(0.0);
        err.set_wrap(true);
        err.add_css_class("error");
        card.append(&err);
    }

    // Capability pills
    if !plugin.capabilities.is_empty() {
        let caps = gtk4::FlowBox::builder()
            .selection_mode(gtk4::SelectionMode::None)
            .column_spacing(6)
            .row_spacing(6)
            .halign(gtk4::Align::Start)
            .build();
        for cap in &plugin.capabilities {
            let pill = gtk4::Label::new(Some(capability_label(cap)));
            pill.add_css_class("kk-tag");
            pill.set_halign(gtk4::Align::Start);
            let child = gtk4::FlowBoxChild::builder()
                .child(&pill)
                .focusable(false)
                .build();
            caps.insert(&child, -1);
        }
        card.append(&caps);
    }

    // Action buttons
    let mut actions: Vec<gtk4::Widget> = Vec::new();

    if plugin.trusted {
        let revoke_btn = gtk4::Button::new();
        let content = adw::ButtonContent::builder()
            .icon_name("kk-trust-symbolic")
            .label("Revoke Trust")
            .build();
        revoke_btn.set_child(Some(&content));
        revoke_btn.add_css_class("flat");
        let ctx_c = ctx.clone();
        let plugin_c = plugin.clone();
        let refresh_slot = Rc::clone(refresh_slot);
        revoke_btn.connect_clicked(move |_| {
            let refresh_slot = Rc::clone(&refresh_slot);
            open_revoke_trust_dialog(
                &ctx_c,
                &plugin_c,
                Rc::new(move || {
                    if let Some(refresh) = refresh_slot.borrow().as_ref() {
                        refresh();
                    }
                }),
            );
        });
        actions.push(revoke_btn.upcast());
    } else {
        let trust_btn = gtk4::Button::new();
        let content = adw::ButtonContent::builder()
            .icon_name("kk-shield-alert-symbolic")
            .label("Trust…")
            .build();
        trust_btn.set_child(Some(&content));
        trust_btn.add_css_class("kk-cta");
        let ctx_c = ctx.clone();
        let plugin_c = plugin.clone();
        let refresh_slot = Rc::clone(refresh_slot);
        trust_btn.connect_clicked(move |_| {
            let refresh_slot = Rc::clone(&refresh_slot);
            open_trust_dialog(
                &ctx_c,
                &plugin_c,
                Rc::new(move || {
                    if let Some(refresh) = refresh_slot.borrow().as_ref() {
                        refresh();
                    }
                }),
            );
        });
        actions.push(trust_btn.upcast());
    }

    if plugin.has_capability("settings") || plugin.has_capability("reader_overlay") {
        let settings_btn = gtk4::Button::new();
        let content = adw::ButtonContent::builder()
            .icon_name("kk-settings-symbolic")
            .label("Settings")
            .build();
        settings_btn.set_child(Some(&content));
        settings_btn.set_sensitive(plugin.trusted);
        if !plugin.trusted {
            settings_btn.set_tooltip_text(Some("Trust plugin to configure settings"));
        }
        let ctx_c = ctx.clone();
        let plugin_c = plugin.clone();
        settings_btn.connect_clicked(move |_| {
            show_plugin_settings_pane(&ctx_c, &plugin_c);
        });
        actions.push(settings_btn.upcast());
    }

    if let Some(check) = release_check.as_ref()
        && check.has_update
        && let Some(download_url) = check.download_url.clone()
    {
        let update_btn = gtk4::Button::new();
        let label_text = format!("Update to v{}", check.latest_version);
        let content = adw::ButtonContent::builder()
            .icon_name("kk-download-symbolic")
            .label(&label_text)
            .build();
        update_btn.set_child(Some(&content));
        update_btn.add_css_class("kk-cta");
        let ctx_c = ctx.clone();
        let pkg = plugin.package_name.clone();
        let updates_cache = Rc::clone(updates_cache);
        let refresh_slot = Rc::clone(refresh_slot);
        let render_slot = Rc::clone(render_slot);
        let btn_c = update_btn.clone();
        update_btn.connect_clicked(move |_| {
            btn_c.set_sensitive(false);
            let updating_content = adw::ButtonContent::builder()
                .icon_name("kk-download-symbolic")
                .label("Updating…")
                .build();
            btn_c.set_child(Some(&updating_content));
            let sc = ctx_c.sidecar_client();
            let ctx_done = ctx_c.clone();
            let pkg_req = pkg.clone();
            let pkg_rm = pkg.clone();
            let url = download_url.clone();
            let updates_cache = Rc::clone(&updates_cache);
            let refresh_slot = Rc::clone(&refresh_slot);
            let render_slot = Rc::clone(&render_slot);
            spawn_bg(
                move || sc.plugin_install_url(&pkg_req, &url),
                move |res| match res {
                    Ok(updated) => {
                        updates_cache.borrow_mut().remove(&pkg_rm);
                        sync_plugins_update_badge(&ctx_done, &updates_cache);
                        ctx_done.toast(&format!(
                            "Updated {} to v{}",
                            updated.name, updated.version_name
                        ));
                        if let Some(refresh) = refresh_slot.borrow().as_ref() {
                            refresh();
                        }
                    }
                    Err(err) => {
                        ctx_done.toast(&format!("Update failed: {err}"));
                        if let Some(render) = render_slot.borrow().as_ref() {
                            render();
                        }
                    }
                },
            );
        });
        actions.push(update_btn.upcast());
    }

    let show_changelog = plugin.updatable || release_check.as_ref().is_some_and(|c| c.supported);
    if show_changelog {
        let changelog_btn = gtk4::Button::builder().label("Changelog").build();
        let ctx_c = ctx.clone();
        let plugin_c = plugin.clone();
        let cached = release_check;
        let updates_cache = Rc::clone(updates_cache);
        let refresh_slot = Rc::clone(refresh_slot);
        changelog_btn.connect_clicked(move |btn| {
            if let Some(check) = cached.clone() {
                let updates_cache = Rc::clone(&updates_cache);
                let refresh_slot = Rc::clone(&refresh_slot);
                let ctx_cb = ctx_c.clone();
                let pkg = plugin_c.package_name.clone();
                open_changelog_dialog(
                    &ctx_c,
                    &plugin_c,
                    check,
                    Rc::new(move || {
                        updates_cache.borrow_mut().remove(&pkg);
                        sync_plugins_update_badge(&ctx_cb, &updates_cache);
                        if let Some(refresh) = refresh_slot.borrow().as_ref() {
                            refresh();
                        }
                    }),
                );
                return;
            }
            btn.set_sensitive(false);
            let sc = ctx_c.sidecar_client();
            let ctx_done = ctx_c.clone();
            let plugin_done = plugin_c.clone();
            let pkg = plugin_c.package_name.clone();
            let updates_cache = Rc::clone(&updates_cache);
            let refresh_slot = Rc::clone(&refresh_slot);
            let btn_done = btn.clone();
            spawn_bg(
                move || sc.plugin_check_update(&pkg),
                move |res| {
                    btn_done.set_sensitive(true);
                    match res {
                        Ok(check) => {
                            updates_cache
                                .borrow_mut()
                                .insert(plugin_done.package_name.clone(), check.clone());
                            sync_plugins_update_badge(&ctx_done, &updates_cache);
                            let pkg_rm = plugin_done.package_name.clone();
                            let updates_cache = Rc::clone(&updates_cache);
                            let refresh_slot = Rc::clone(&refresh_slot);
                            let ctx_cb = ctx_done.clone();
                            open_changelog_dialog(
                                &ctx_done,
                                &plugin_done,
                                check,
                                Rc::new(move || {
                                    updates_cache.borrow_mut().remove(&pkg_rm);
                                    sync_plugins_update_badge(&ctx_cb, &updates_cache);
                                    if let Some(refresh) = refresh_slot.borrow().as_ref() {
                                        refresh();
                                    }
                                }),
                            );
                        }
                        Err(err) => {
                            ctx_done.toast(&format!("Failed to fetch changelog: {err}"));
                        }
                    }
                },
            );
        });
        actions.push(changelog_btn.upcast());
    }

    let uninstall_btn = gtk4::Button::builder()
        .icon_name("kk-delete-symbolic")
        .css_classes(["flat"])
        .tooltip_text("Uninstall plugin")
        .build();
    {
        let ctx_c = ctx.clone();
        let pkg = plugin.package_name.clone();
        let plugin_id = plugin.id.clone();
        let name = plugin.name.clone();
        let updates_cache = Rc::clone(updates_cache);
        let refresh_slot = Rc::clone(refresh_slot);
        uninstall_btn.connect_clicked(move |_| {
            let dlg = adw::AlertDialog::builder()
                .heading(format!("Uninstall {name}?"))
                .body("The plugin APK and its registration will be removed.")
                .build();
            dlg.add_response("cancel", "Cancel");
            dlg.add_response("uninstall", "Uninstall");
            dlg.set_response_appearance("uninstall", adw::ResponseAppearance::Destructive);
            let ctx_d = ctx_c.clone();
            let pkg_d = pkg.clone();
            let id_d = plugin_id.clone();
            let updates_cache = Rc::clone(&updates_cache);
            let refresh_slot = Rc::clone(&refresh_slot);
            dlg.connect_response(None, move |_, resp| {
                if resp != "uninstall" {
                    return;
                }
                let sc = ctx_d.sidecar_client();
                let ctx_done = ctx_d.clone();
                let pkg_req = pkg_d.clone();
                let pkg_rm = pkg_d.clone();
                let id_rm = id_d.clone();
                let updates_cache = Rc::clone(&updates_cache);
                let refresh_slot = Rc::clone(&refresh_slot);
                spawn_bg(
                    move || sc.plugin_uninstall(&pkg_req),
                    move |res| match res {
                        Ok(_) => {
                            {
                                let mut data = ctx_done.data.borrow_mut();
                                data.plugin_auto_enable_categories.remove(&id_rm);
                                data.plugin_auto_enable_categories.remove(&pkg_rm);
                            }
                            ctx_done.persist();
                            updates_cache.borrow_mut().remove(&pkg_rm);
                            sync_plugins_update_badge(&ctx_done, &updates_cache);
                            ctx_done.toast("Plugin uninstalled");
                            if let Some(refresh) = refresh_slot.borrow().as_ref() {
                                refresh();
                            }
                        }
                        Err(err) => ctx_done.toast(&format!("Uninstall failed: {err}")),
                    },
                );
            });
            dlg.present(Some(&ctx_c.window));
        });
    }
    actions.push(uninstall_btn.upcast());

    let action_refs: Vec<&gtk4::Widget> = actions.iter().collect();
    card.append(&wrap_row(&action_refs));

    row.set_child(Some(&card));
    row
}

fn build_status_pill(plugin: &PluginInfo) -> gtk4::Label {
    let (label, extra_class) = if plugin.active {
        ("Active", Some("success"))
    } else if plugin.trusted {
        ("Trusted", None)
    } else {
        ("Untrusted", Some("warning"))
    };
    let pill = gtk4::Label::new(Some(label));
    pill.add_css_class("kk-tag");
    pill.add_css_class("kk-tnum");
    if let Some(class) = extra_class {
        pill.add_css_class(class);
    }
    pill.set_valign(gtk4::Align::Center);
    pill
}

fn plugin_version_label(plugin: &PluginInfo) -> String {
    if !plugin.version_name.trim().is_empty() {
        format!("v{}", plugin.version_name.trim())
    } else {
        format!("#{}", plugin.version_code)
    }
}

/// Opens the trust review dialog displaying signer SHA-256 and requested capabilities.
pub fn open_trust_dialog(ctx: &AppCtx, plugin: &PluginInfo, on_done: RefreshFn) {
    let dlg = adw::Dialog::builder()
        .title(format!("Trust {}?", plugin.name))
        .content_width(540)
        .content_height(520)
        .build();

    let tv = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    tv.add_top_bar(&header);

    let scroller = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .build();
    let clamp = adw::Clamp::builder().maximum_size(520).build();
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_top(12);
    body.set_margin_bottom(16);

    let meta_group = adw::PreferencesGroup::new();
    meta_group.add(
        &adw::ActionRow::builder()
            .title("Plugin")
            .subtitle(format!(
                "{} ({})",
                plugin.name,
                plugin_version_label(plugin)
            ))
            .use_markup(false)
            .build(),
    );
    meta_group.add(
        &adw::ActionRow::builder()
            .title("Package")
            .subtitle(&plugin.package_name)
            .use_markup(false)
            .build(),
    );
    body.append(&meta_group);

    // Signer SHA-256 fingerprint
    let signer_group = adw::PreferencesGroup::builder()
        .title("Signer SHA-256 Fingerprint")
        .build();
    let signer_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    signer_box.set_margin_start(12);
    signer_box.set_margin_end(12);
    signer_box.set_margin_top(10);
    signer_box.set_margin_bottom(10);

    let formatted_sha = format_sha256_fingerprint(&plugin.signer_sha256);
    let sha_label = gtk4::Label::new(Some(&formatted_sha));
    sha_label.set_xalign(0.0);
    sha_label.set_wrap(true);
    sha_label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    sha_label.set_selectable(true);
    sha_label.set_hexpand(true);
    sha_label.add_css_class("monospace");
    signer_box.append(&sha_label);

    let copy_btn = gtk4::Button::builder()
        .icon_name("kk-copy-symbolic")
        .css_classes(["flat"])
        .valign(gtk4::Align::Center)
        .tooltip_text("Copy SHA-256")
        .build();
    {
        let raw = plugin.signer_sha256.clone();
        let ctx_c = ctx.clone();
        copy_btn.connect_clicked(move |btn| {
            btn.clipboard().set_text(&raw);
            ctx_c.toast("Copied SHA-256 fingerprint");
        });
    }
    signer_box.append(&copy_btn);

    let signer_row = gtk4::ListBoxRow::builder()
        .activatable(false)
        .selectable(false)
        .child(&signer_box)
        .build();
    signer_group.add(&signer_row);
    body.append(&signer_group);

    if !plugin.supports_desktop() {
        let warn = gtk4::Label::new(Some(
            "Warning: This plugin's manifest does not declare desktop platform support. Some Android-only features may fail.",
        ));
        warn.set_xalign(0.0);
        warn.set_wrap(true);
        warn.add_css_class("warning");
        body.append(&warn);
    }

    // Requested capabilities
    let cap_group = adw::PreferencesGroup::builder()
        .title("Requested Capabilities")
        .build();
    if plugin.capabilities.is_empty() {
        cap_group.add(
            &adw::ActionRow::builder()
                .title("No special capabilities declared")
                .build(),
        );
    } else {
        for cap in &plugin.capabilities {
            cap_group.add(
                &adw::ActionRow::builder()
                    .title(capability_label(cap))
                    .subtitle(capability_description(cap))
                    .use_markup(false)
                    .build(),
            );
        }
    }
    body.append(&cap_group);

    let security_note = gtk4::Label::new(Some(
        "Trusted plugins execute JVM/DEX bytecode inside the KomaKit Desktop sidecar process. Only trust APKs from authors you verify.",
    ));
    security_note.set_xalign(0.0);
    security_note.set_wrap(true);
    security_note.add_css_class("dim-label");
    security_note.add_css_class("caption");
    body.append(&security_note);

    clamp.set_child(Some(&body));
    scroller.set_child(Some(&clamp));
    tv.set_content(Some(&scroller));

    let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    footer.set_halign(gtk4::Align::End);
    footer.set_margin_start(16);
    footer.set_margin_end(16);
    footer.set_margin_top(10);
    footer.set_margin_bottom(12);

    let cancel_btn = gtk4::Button::builder().label("Cancel").build();
    let trust_btn = gtk4::Button::builder()
        .label("Trust Plugin")
        .css_classes(["kk-cta"])
        .build();
    footer.append(&cancel_btn);
    footer.append(&trust_btn);
    tv.add_bottom_bar(&footer);

    {
        let dlg_c = dlg.clone();
        cancel_btn.connect_clicked(move |_| {
            dlg_c.close();
        });
    }
    {
        let ctx_c = ctx.clone();
        let pkg = plugin.package_name.clone();
        let name = plugin.name.clone();
        let dlg_c = dlg.clone();
        let btn_c = trust_btn.clone();
        trust_btn.connect_clicked(move |_| {
            btn_c.set_sensitive(false);
            let sc = ctx_c.sidecar_client();
            let ctx_done = ctx_c.clone();
            let dlg_done = dlg_c.clone();
            let btn_done = btn_c.clone();
            let pkg_req = pkg.clone();
            let name_ok = name.clone();
            let on_done = Rc::clone(&on_done);
            spawn_bg(
                move || sc.plugin_set_trust(&pkg_req, true),
                move |res| match res {
                    Ok(_) => {
                        ctx_done.toast(&format!("Trusted {name_ok}"));
                        dlg_done.close();
                        on_done();
                    }
                    Err(err) => {
                        btn_done.set_sensitive(true);
                        ctx_done.toast(&format!("Failed to trust plugin: {err}"));
                    }
                },
            );
        });
    }

    dlg.set_child(Some(&tv));
    dlg.present(Some(&ctx.window));
}

fn open_revoke_trust_dialog(ctx: &AppCtx, plugin: &PluginInfo, on_done: RefreshFn) {
    let dlg = adw::AlertDialog::builder()
        .heading(format!("Revoke trust for {}?", plugin.name))
        .body("Revoking trust immediately disables and unloads this plugin.")
        .build();
    dlg.add_response("cancel", "Cancel");
    dlg.add_response("revoke", "Revoke Trust");
    dlg.set_response_appearance("revoke", adw::ResponseAppearance::Destructive);

    let ctx_d = ctx.clone();
    let pkg = plugin.package_name.clone();
    let name = plugin.name.clone();
    dlg.connect_response(None, move |_, resp| {
        if resp != "revoke" {
            return;
        }
        let sc = ctx_d.sidecar_client();
        let ctx_done = ctx_d.clone();
        let pkg_req = pkg.clone();
        let name_ok = name.clone();
        let on_done = Rc::clone(&on_done);
        spawn_bg(
            move || sc.plugin_set_trust(&pkg_req, false),
            move |res| match res {
                Ok(_) => {
                    ctx_done.toast(&format!("Revoked trust for {name_ok}"));
                    on_done();
                }
                Err(err) => ctx_done.toast(&format!("Failed to revoke trust: {err}")),
            },
        );
    });
    dlg.present(Some(&ctx.window));
}

fn open_changelog_dialog(
    ctx: &AppCtx,
    plugin: &PluginInfo,
    check: PluginReleaseCheck,
    on_updated: RefreshFn,
) {
    let title = if check.latest_version.is_empty() {
        format!("{} — Release Notes", plugin.name)
    } else {
        format!("{} — v{} Release Notes", plugin.name, check.latest_version)
    };
    let dlg = adw::Dialog::builder()
        .title(&title)
        .content_width(640)
        .content_height(540)
        .build();

    let tv = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    if !check.release_url.trim().is_empty() {
        let open_btn = gtk4::Button::new();
        let content = adw::ButtonContent::builder()
            .icon_name("kk-pop-out-symbolic")
            .label("View Release")
            .build();
        open_btn.set_child(Some(&content));
        let url = check.release_url.clone();
        let ctx_c = ctx.clone();
        open_btn.connect_clicked(move |_| {
            if let Err(err) =
                gio::AppInfo::launch_default_for_uri(&url, None::<&gio::AppLaunchContext>)
            {
                ctx_c.toast(&format!("Couldn't open release URL: {err}"));
            }
        });
        header.pack_end(&open_btn);
    }
    tv.add_top_bar(&header);

    let scroller = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .build();
    let clamp = adw::Clamp::builder().maximum_size(600).build();
    let md_widget = render_gfm(&check.changelog);
    md_widget.set_margin_start(16);
    md_widget.set_margin_end(16);
    md_widget.set_margin_top(16);
    md_widget.set_margin_bottom(16);
    clamp.set_child(Some(&md_widget));
    scroller.set_child(Some(&clamp));
    tv.set_content(Some(&scroller));

    if check.has_update
        && let Some(download_url) = check.download_url.clone()
    {
        let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        footer.set_halign(gtk4::Align::End);
        footer.set_margin_start(16);
        footer.set_margin_end(16);
        footer.set_margin_top(10);
        footer.set_margin_bottom(12);

        let update_btn = gtk4::Button::builder()
            .label(format!("Update to v{}", check.latest_version))
            .css_classes(["kk-cta"])
            .build();
        let ctx_c = ctx.clone();
        let pkg = plugin.package_name.clone();
        let dlg_c = dlg.clone();
        let btn_c = update_btn.clone();
        update_btn.connect_clicked(move |_| {
            btn_c.set_sensitive(false);
            btn_c.set_label("Updating…");
            let sc = ctx_c.sidecar_client();
            let ctx_done = ctx_c.clone();
            let dlg_done = dlg_c.clone();
            let btn_done = btn_c.clone();
            let pkg_req = pkg.clone();
            let url = download_url.clone();
            let on_updated = Rc::clone(&on_updated);
            spawn_bg(
                move || sc.plugin_install_url(&pkg_req, &url),
                move |res| match res {
                    Ok(updated) => {
                        ctx_done.toast(&format!(
                            "Updated {} to v{}",
                            updated.name, updated.version_name
                        ));
                        dlg_done.close();
                        on_updated();
                    }
                    Err(err) => {
                        btn_done.set_sensitive(true);
                        btn_done.set_label("Retry Update");
                        ctx_done.toast(&format!("Update failed: {err}"));
                    }
                },
            );
        });
        footer.append(&update_btn);
        tv.add_bottom_bar(&footer);
    }

    dlg.set_child(Some(&tv));
    dlg.present(Some(&ctx.window));
}

fn show_plugin_settings_pane(ctx: &AppCtx, plugin: &PluginInfo) {
    let tv = adw::ToolbarView::new();
    tv.set_hexpand(true);
    tv.set_vexpand(true);

    let header = adw::HeaderBar::new();
    header.add_css_class("kk-headerbar");
    header.set_show_back_button(false);
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    header.set_title_widget(Some(&adw::WindowTitle::new(
        &format!("{} Settings", plugin.name),
        &plugin.package_name,
    )));
    let close_btn = gtk4::Button::builder()
        .icon_name("kk-close-symbolic")
        .css_classes(["flat"])
        .tooltip_text("Close plugin settings")
        .build();
    {
        let ctx_cl = ctx.clone();
        close_btn.connect_clicked(move |_| ctx_cl.close_right_pane());
    }
    header.pack_end(&close_btn);
    tv.add_top_bar(&header);

    let scroller = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .build();
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
    body.set_hexpand(true);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_top(12);
    body.set_margin_bottom(16);

    let remote_box = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
    body.append(&remote_box);

    let pending_text_saves: Rc<RefCell<Vec<PendingTextSave>>> = Rc::new(RefCell::new(Vec::new()));
    tv.connect_unmap({
        let pending_text_saves = Rc::clone(&pending_text_saves);
        move |_| {
            let savers = pending_text_saves.borrow().clone();
            for save in savers {
                save();
            }
        }
    });

    if plugin.has_capability("reader_overlay") {
        body.append(&build_auto_enable_categories_group(ctx, plugin));
    }

    body.append(&build_plugin_cache_group(ctx, &plugin.package_name));

    scroller.set_child(Some(&body));
    tv.set_content(Some(&scroller));

    if plugin.has_capability("settings") {
        let load_slot: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
        let load_schema: RefreshFn = {
            let ctx_c = ctx.clone();
            let pkg = plugin.package_name.clone();
            let remote_box = remote_box.clone();
            let pending_text_saves = Rc::clone(&pending_text_saves);
            let load_slot = Rc::clone(&load_slot);
            Rc::new(move || {
                clear_box(&remote_box);
                pending_text_saves.borrow_mut().clear();
                let loading = gtk4::Label::new(Some("Loading settings…"));
                loading.set_xalign(0.0);
                loading.add_css_class("dim-label");
                remote_box.append(&loading);

                let sc = ctx_c.sidecar_client();
                let ctx_done = ctx_c.clone();
                let pkg_req = pkg.clone();
                let pkg_render = pkg.clone();
                let remote_box_done = remote_box.clone();
                let pending_done = Rc::clone(&pending_text_saves);
                let load_slot_done = Rc::clone(&load_slot);
                spawn_bg(
                    move || sc.plugin_settings_schema(&pkg_req),
                    move |res| {
                        clear_box(&remote_box_done);
                        match res {
                            Ok(payload) => render_plugin_settings(
                                &ctx_done,
                                &pkg_render,
                                &payload,
                                &remote_box_done,
                                &pending_done,
                            ),
                            Err(err) => {
                                let err_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                                let err_label = gtk4::Label::new(Some(&format!(
                                    "Failed to load settings: {err}"
                                )));
                                err_label.set_xalign(0.0);
                                err_label.set_wrap(true);
                                err_label.set_hexpand(true);
                                err_label.add_css_class("error");
                                err_box.append(&err_label);

                                let retry_btn = gtk4::Button::builder().label("Retry").build();
                                let load_slot_r = Rc::clone(&load_slot_done);
                                retry_btn.connect_clicked(move |_| {
                                    if let Some(f) = load_slot_r.borrow().as_ref() {
                                        f();
                                    }
                                });
                                err_box.append(&retry_btn);
                                remote_box_done.append(&err_box);
                            }
                        }
                    },
                );
            })
        };
        *load_slot.borrow_mut() = Some(Rc::clone(&load_schema));
        load_schema();
    }

    ctx.show_details_pane(&tv);
}

fn render_plugin_settings(
    ctx: &AppCtx,
    package_name: &str,
    payload: &PluginSettingsPayload,
    container: &gtk4::Box,
    pending_text_saves: &Rc<RefCell<Vec<PendingTextSave>>>,
) {
    let mut current_group: Option<adw::PreferencesGroup> = None;

    for item in &payload.schema.items {
        if let SettingItem::Header { title, summary, .. } = item {
            let group = adw::PreferencesGroup::builder().title(title).build();
            if let Some(desc) = summary.as_deref().filter(|s| !s.trim().is_empty()) {
                group.set_description(Some(desc));
            }
            container.append(&group);
            current_group = Some(group);
            continue;
        }

        let group = match &current_group {
            Some(g) => g.clone(),
            None => {
                let g = adw::PreferencesGroup::new();
                container.append(&g);
                current_group = Some(g.clone());
                g
            }
        };

        match item {
            SettingItem::Toggle {
                key,
                title,
                summary,
                default,
            } => {
                let row = adw::SwitchRow::builder()
                    .title(title.as_str())
                    .subtitle(summary.as_deref().unwrap_or(""))
                    .use_markup(false)
                    .build();
                let init = initial_bool_value(&payload.values, key, *default);
                let guard = Rc::new(Cell::new(true));
                row.set_active(init);
                guard.set(false);

                let ctx_c = ctx.clone();
                let pkg = package_name.to_owned();
                let key_c = key.clone();
                let guard_c = Rc::clone(&guard);
                row.connect_active_notify(move |r| {
                    if guard_c.get() {
                        return;
                    }
                    let val = SettingValue::Bool {
                        value: r.is_active(),
                    };
                    persist_plugin_setting(&ctx_c, &pkg, &key_c, val);
                });
                group.add(&row);
            }
            SettingItem::Text {
                key,
                title,
                summary,
                default,
                secret,
            } => {
                let init = initial_str_value(&payload.values, key, default);
                let last_saved = Rc::new(RefCell::new(init.clone()));
                if *secret {
                    let row = adw::PasswordEntryRow::builder()
                        .title(title.as_str())
                        .use_markup(false)
                        .show_apply_button(true)
                        .build();
                    row.set_text(&init);
                    if let Some(tip) = summary.as_deref().filter(|s| !s.trim().is_empty()) {
                        row.set_tooltip_text(Some(tip));
                    }
                    let commit: PendingTextSave = {
                        let ctx_c = ctx.clone();
                        let pkg = package_name.to_owned();
                        let key_c = key.clone();
                        let row_c = row.clone();
                        let last_saved = Rc::clone(&last_saved);
                        Rc::new(move || {
                            let text = row_c.text().to_string();
                            if *last_saved.borrow() == text {
                                return;
                            }
                            *last_saved.borrow_mut() = text.clone();
                            persist_plugin_setting(
                                &ctx_c,
                                &pkg,
                                &key_c,
                                SettingValue::Str { value: text },
                            );
                        })
                    };
                    let commit_apply = Rc::clone(&commit);
                    row.connect_apply(move |_| commit_apply());
                    pending_text_saves.borrow_mut().push(commit);
                    group.add(&row);
                } else {
                    let row = adw::EntryRow::builder()
                        .title(title.as_str())
                        .use_markup(false)
                        .show_apply_button(true)
                        .build();
                    row.set_text(&init);
                    if let Some(tip) = summary.as_deref().filter(|s| !s.trim().is_empty()) {
                        row.set_tooltip_text(Some(tip));
                    }
                    let commit: PendingTextSave = {
                        let ctx_c = ctx.clone();
                        let pkg = package_name.to_owned();
                        let key_c = key.clone();
                        let row_c = row.clone();
                        let last_saved = Rc::clone(&last_saved);
                        Rc::new(move || {
                            let text = row_c.text().to_string();
                            if *last_saved.borrow() == text {
                                return;
                            }
                            *last_saved.borrow_mut() = text.clone();
                            persist_plugin_setting(
                                &ctx_c,
                                &pkg,
                                &key_c,
                                SettingValue::Str { value: text },
                            );
                        })
                    };
                    let commit_apply = Rc::clone(&commit);
                    row.connect_apply(move |_| commit_apply());
                    pending_text_saves.borrow_mut().push(commit);
                    group.add(&row);
                }
            }
            SettingItem::Choice {
                key,
                title,
                summary,
                options,
                default,
            } => {
                let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
                let model = gtk4::StringList::new(&labels);
                let row = adw::ComboRow::builder()
                    .title(title.as_str())
                    .subtitle(summary.as_deref().unwrap_or(""))
                    .use_markup(false)
                    .model(&model)
                    .build();
                let init_val = initial_str_value(&payload.values, key, default);
                let init_idx = options
                    .iter()
                    .position(|o| o.value == init_val)
                    .unwrap_or(0);
                let guard = Rc::new(Cell::new(true));
                row.set_selected(init_idx as u32);
                guard.set(false);

                let ctx_c = ctx.clone();
                let pkg = package_name.to_owned();
                let key_c = key.clone();
                let opts = options.clone();
                let guard_c = Rc::clone(&guard);
                row.connect_selected_notify(move |r| {
                    if guard_c.get() {
                        return;
                    }
                    if let Some(opt) = opts.get(r.selected() as usize) {
                        persist_plugin_setting(
                            &ctx_c,
                            &pkg,
                            &key_c,
                            SettingValue::Str {
                                value: opt.value.clone(),
                            },
                        );
                    }
                });
                group.add(&row);
            }
            SettingItem::Slider {
                key,
                title,
                summary,
                min,
                max,
                step,
                default,
            } => {
                let row = adw::ActionRow::builder()
                    .title(title.as_str())
                    .subtitle(summary.as_deref().unwrap_or(""))
                    .use_markup(false)
                    .build();
                let step_f = f64::from(*step).max(0.001);
                let adj = gtk4::Adjustment::new(
                    initial_num_value(&payload.values, key, *default),
                    f64::from(*min),
                    f64::from(*max),
                    step_f,
                    step_f * 5.0,
                    0.0,
                );
                let scale = gtk4::Scale::builder()
                    .orientation(gtk4::Orientation::Horizontal)
                    .adjustment(&adj)
                    .draw_value(true)
                    .digits(slider_digits(*step))
                    .width_request(190)
                    .valign(gtk4::Align::Center)
                    .build();

                let generation = Rc::new(Cell::new(0u64));
                let ctx_c = ctx.clone();
                let pkg = package_name.to_owned();
                let key_c = key.clone();
                let gen_c = Rc::clone(&generation);
                scale.connect_value_changed(move |sc| {
                    let next_gen = gen_c.get().wrapping_add(1);
                    gen_c.set(next_gen);
                    let value = sc.value();
                    let ctx_t = ctx_c.clone();
                    let pkg_t = pkg.clone();
                    let key_t = key_c.clone();
                    let gen_t = Rc::clone(&gen_c);
                    glib::timeout_add_local_once(
                        Duration::from_millis(SLIDER_DEBOUNCE_MS),
                        move || {
                            if gen_t.get() == next_gen {
                                persist_plugin_setting(
                                    &ctx_t,
                                    &pkg_t,
                                    &key_t,
                                    SettingValue::Num { value },
                                );
                            }
                        },
                    );
                });
                row.add_suffix(&scale);
                group.add(&row);
            }
            SettingItem::Header { .. } => {}
        }
    }
}

fn persist_plugin_setting(ctx: &AppCtx, package_name: &str, key: &str, value: SettingValue) {
    let sc = ctx.sidecar_client();
    let ctx_done = ctx.clone();
    let pkg = package_name.to_owned();
    let key_owned = key.to_owned();
    spawn_bg(
        move || sc.plugin_set_setting(&pkg, &key_owned, &value),
        move |res| {
            if let Err(err) = res {
                ctx_done.toast(&format!("Failed to save setting: {err}"));
            }
        },
    );
}

fn build_auto_enable_categories_group(ctx: &AppCtx, plugin: &PluginInfo) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Reader")
        .description("Categories where this plugin auto-enables on chapter open. Leave all unchecked for all categories.")
        .build();

    let plugin_key = plugin.id.clone();
    let mut categories = ctx.data.borrow().categories.clone();
    categories.sort_by_key(|c| c.order);

    let selected = Rc::new(RefCell::new(plugin_auto_enable_category_ids(
        &ctx.data.borrow(),
        &plugin_key,
    )));

    let summary_row = adw::ActionRow::builder()
        .title("Auto-enable categories")
        .subtitle(auto_enable_summary_label(&selected.borrow(), &categories))
        .use_markup(false)
        .build();
    let reset_btn = gtk4::Button::builder()
        .label("All categories")
        .valign(gtk4::Align::Center)
        .sensitive(!selected.borrow().is_empty())
        .build();
    summary_row.add_suffix(&reset_btn);
    group.add(&summary_row);

    let checkboxes: Rc<RefCell<Vec<(String, gtk4::CheckButton)>>> =
        Rc::new(RefCell::new(Vec::new()));
    let updating = Rc::new(Cell::new(false));

    let update_summary: Rc<dyn Fn()> = {
        let selected = Rc::clone(&selected);
        let categories = categories.clone();
        let summary_row = summary_row.clone();
        let reset_btn = reset_btn.clone();
        Rc::new(move || {
            let sel = selected.borrow();
            summary_row.set_subtitle(&auto_enable_summary_label(&sel, &categories));
            reset_btn.set_sensitive(!sel.is_empty());
        })
    };

    let entries: Vec<(String, String)> = std::iter::once((
        UNCATEGORIZED_CATEGORY_ID.to_owned(),
        "Uncategorized".to_owned(),
    ))
    .chain(
        categories
            .iter()
            .map(|c| (c.id.to_string(), c.name.clone())),
    )
    .collect();

    for (cat_id, cat_name) in entries {
        let row = adw::ActionRow::builder()
            .title(&cat_name)
            .use_markup(false)
            .build();
        let check = gtk4::CheckButton::new();
        check.set_valign(gtk4::Align::Center);
        check.set_active(selected.borrow().contains(&cat_id));
        row.add_suffix(&check);
        row.set_activatable_widget(Some(&check));

        let ctx_c = ctx.clone();
        let plugin_key_c = plugin_key.clone();
        let selected_c = Rc::clone(&selected);
        let updating_c = Rc::clone(&updating);
        let update_summary_c = Rc::clone(&update_summary);
        let cat_id_c = cat_id.clone();
        check.connect_toggled(move |cb| {
            if updating_c.get() {
                return;
            }
            {
                let mut sel = selected_c.borrow_mut();
                if cb.is_active() {
                    sel.insert(cat_id_c.clone());
                } else {
                    sel.remove(&cat_id_c);
                }
            }
            set_plugin_auto_enable_categories(
                &mut ctx_c.data.borrow_mut(),
                &plugin_key_c,
                selected_c.borrow().clone(),
            );
            ctx_c.persist();
            update_summary_c();
        });

        checkboxes.borrow_mut().push((cat_id, check));
        group.add(&row);
    }

    {
        let ctx_c = ctx.clone();
        let plugin_key_c = plugin_key;
        let selected_c = Rc::clone(&selected);
        let checkboxes_c = Rc::clone(&checkboxes);
        let updating_c = Rc::clone(&updating);
        let update_summary_c = Rc::clone(&update_summary);
        reset_btn.connect_clicked(move |_| {
            updating_c.set(true);
            for (_, cb) in checkboxes_c.borrow().iter() {
                cb.set_active(false);
            }
            updating_c.set(false);
            selected_c.borrow_mut().clear();
            set_plugin_auto_enable_categories(
                &mut ctx_c.data.borrow_mut(),
                &plugin_key_c,
                BTreeSet::new(),
            );
            ctx_c.persist();
            update_summary_c();
        });
    }

    group
}

fn build_plugin_cache_group(ctx: &AppCtx, package_name: &str) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    let row = adw::ActionRow::builder()
        .title("Clear plugin cache")
        .subtitle("Removes cached data stored by this plugin.")
        .build();
    let btn = gtk4::Button::builder()
        .label("Clear")
        .valign(gtk4::Align::Center)
        .build();
    let ctx_c = ctx.clone();
    let pkg = package_name.to_owned();
    btn.connect_clicked(move |b| {
        b.set_sensitive(false);
        let sc = ctx_c.sidecar_client();
        let ctx_done = ctx_c.clone();
        let pkg_req = pkg.clone();
        let b_done = b.clone();
        spawn_bg(
            move || sc.plugin_clear_cache(Some(&pkg_req)),
            move |res| {
                b_done.set_sensitive(true);
                match res {
                    Ok(result) if result.not_supported => {
                        ctx_done.toast("This plugin doesn't support clearing cache");
                    }
                    Ok(_) => ctx_done.toast("Plugin cache cleared"),
                    Err(err) => ctx_done.toast(&format!("Failed to clear cache: {err}")),
                }
            },
        );
    });
    row.add_suffix(&btn);
    group.add(&row);
    group
}

fn clear_box(container: &gtk4::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

/// Human-friendly label for a plugin capability wire name.
#[must_use]
pub(crate) fn capability_label(cap: &str) -> &str {
    match cap {
        "reader_overlay" => "Reader Overlay",
        "reader_action" => "Reader Actions",
        "reading_session" => "Reading Session",
        "reader_render" => "Reader Render",
        "settings" => "Settings",
        "translation" => "Translation",
        "tracker" => "Tracker",
        "browse_feature" => "Browse",
        "metadata" => "Metadata",
        "novel_reader" => "Novel Reader",
        other => other,
    }
}

fn capability_description(cap: &str) -> &str {
    match cap {
        "reader_overlay" => "Receives chapter page images and draws translated overlays",
        "reader_action" => "Adds custom action buttons to the reader toolbar",
        "reading_session" => "Receives reading session events such as chapter open and page change",
        "reader_render" => "Customizes how reader pages are rendered",
        "settings" => "Stores and reads plugin settings",
        "translation" => "Translates text or chapter content",
        "tracker" => "Syncs reading progress with an external tracking service",
        "browse_feature" => "Adds discovery or browsing features",
        "metadata" => "Provides extra title or chapter metadata",
        "novel_reader" => "Adds light novel reading features",
        _ => "Declared plugin capability",
    }
}

/// Formats a SHA-256 hex digest into uppercase 8-character blocks separated by spaces.
#[must_use]
pub(crate) fn format_sha256_fingerprint(hex: &str) -> String {
    let clean: String = hex
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if clean.is_empty() {
        return hex.trim().to_owned();
    }
    clean
        .as_bytes()
        .chunks(8)
        .filter_map(|chunk| std::str::from_utf8(chunk).ok())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Formats the live summary label for host-managed auto-enable categories.
#[must_use]
pub(crate) fn auto_enable_summary_label(
    selected: &BTreeSet<String>,
    categories: &[Category],
) -> String {
    if selected.is_empty() {
        return "All categories".to_owned();
    }
    let mut names = Vec::new();
    if selected.contains(UNCATEGORIZED_CATEGORY_ID) {
        names.push("Uncategorized");
    }
    let mut sorted: Vec<&Category> = categories.iter().collect();
    sorted.sort_by_key(|c| c.order);
    for cat in sorted {
        if selected.contains(&cat.id.to_string()) {
            names.push(cat.name.as_str());
        }
    }
    if names.is_empty() {
        "All categories".to_owned()
    } else {
        names.join(", ")
    }
}

/// Computes decimal precision for a `gtk4::Scale` from the slider step increment.
#[must_use]
pub(crate) fn slider_digits(step: f32) -> i32 {
    if !step.is_finite() || step <= 0.0 {
        return 0;
    }
    let formatted = format!("{step:.4}");
    let trimmed = formatted.trim_end_matches('0');
    match trimmed.split_once('.') {
        Some((_, frac)) => frac.len() as i32,
        None => 0,
    }
}

#[must_use]
pub(crate) fn initial_bool_value(
    values: &BTreeMap<String, SettingValue>,
    key: &str,
    default: bool,
) -> bool {
    match values.get(key) {
        Some(SettingValue::Bool { value }) => *value,
        _ => default,
    }
}

#[must_use]
pub(crate) fn initial_str_value(
    values: &BTreeMap<String, SettingValue>,
    key: &str,
    default: &str,
) -> String {
    match values.get(key) {
        Some(SettingValue::Str { value }) => value.clone(),
        _ => default.to_owned(),
    }
}

#[must_use]
pub(crate) fn initial_num_value(
    values: &BTreeMap<String, SettingValue>,
    key: &str,
    default: f32,
) -> f64 {
    match values.get(key) {
        Some(SettingValue::Num { value }) => *value,
        _ => f64::from(default),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(id: u64, name: &str, order: u32) -> Category {
        Category {
            id,
            name: name.to_owned(),
            order,
        }
    }

    #[test]
    fn capability_label_maps_known_and_unknown() {
        assert_eq!(capability_label("reader_overlay"), "Reader Overlay");
        assert_eq!(capability_label("reader_action"), "Reader Actions");
        assert_eq!(capability_label("reading_session"), "Reading Session");
        assert_eq!(capability_label("reader_render"), "Reader Render");
        assert_eq!(capability_label("settings"), "Settings");
        assert_eq!(capability_label("translation"), "Translation");
        assert_eq!(capability_label("tracker"), "Tracker");
        assert_eq!(capability_label("browse_feature"), "Browse");
        assert_eq!(capability_label("metadata"), "Metadata");
        assert_eq!(capability_label("novel_reader"), "Novel Reader");
        assert_eq!(capability_label("custom_cap"), "custom_cap");
    }

    #[test]
    fn format_sha256_fingerprint_groups_blocks() {
        let raw = "aa:bb:cc:dd:ee:ff:00:11:22:33:44:55:66:77:88:99";
        assert_eq!(
            format_sha256_fingerprint(raw),
            "AABBCCDD EEFF0011 22334455 66778899"
        );
        assert_eq!(format_sha256_fingerprint("  "), "");
    }

    #[test]
    fn auto_enable_summary_label_formats_and_ignores_stale() {
        let cats = vec![cat(2, "Manga", 1), cat(1, "Webtoon", 2)];
        assert_eq!(
            auto_enable_summary_label(&BTreeSet::new(), &cats),
            "All categories"
        );
        assert_eq!(
            auto_enable_summary_label(&BTreeSet::from(["0".to_owned()]), &cats),
            "Uncategorized"
        );
        assert_eq!(
            auto_enable_summary_label(&BTreeSet::from(["0".to_owned(), "2".to_owned()]), &cats),
            "Uncategorized, Manga"
        );
        assert_eq!(
            auto_enable_summary_label(&BTreeSet::from(["999".to_owned()]), &cats),
            "All categories"
        );
    }

    #[test]
    fn slider_digits_computes_precision() {
        assert_eq!(slider_digits(1.0), 0);
        assert_eq!(slider_digits(0.5), 1);
        assert_eq!(slider_digits(0.05), 2);
        assert_eq!(slider_digits(0.0), 0);
    }

    #[test]
    fn initial_setting_values_fall_back_to_defaults() {
        let mut values = BTreeMap::new();
        values.insert("flag".to_owned(), SettingValue::Bool { value: true });
        values.insert(
            "lang".to_owned(),
            SettingValue::Str {
                value: "en".to_owned(),
            },
        );
        values.insert("scale".to_owned(), SettingValue::Num { value: 1.5 });

        assert!(initial_bool_value(&values, "flag", false));
        assert!(!initial_bool_value(&values, "missing", false));
        assert!(initial_bool_value(&values, "lang", true));

        assert_eq!(initial_str_value(&values, "lang", "ja"), "en");
        assert_eq!(initial_str_value(&values, "missing", "ja"), "ja");
        assert_eq!(initial_str_value(&values, "flag", "ja"), "ja");

        assert_eq!(initial_num_value(&values, "scale", 0.5), 1.5);
        assert_eq!(initial_num_value(&values, "missing", 0.5), 0.5);
        assert_eq!(initial_num_value(&values, "flag", 0.5), 0.5);
    }
}
