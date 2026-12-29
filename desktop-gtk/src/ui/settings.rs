//! Settings view with Categories CRUD, Appearance, Reader defaults, and Sidecar controls.

use crate::app::{AppCtx, RefreshSlot, spawn_bg};
use crate::model::{
    BrowserStatus, LibraryAutoUpdate, LocalDir, ReaderBackground, ReaderMode, ReaderScale,
    ReadingDirection, WEBTOON_SIDE_PADDING_OPTIONS, webtoon_side_padding_from_index,
    webtoon_side_padding_index,
};
use crate::shortcuts::{self, KeyCombo, ShortcutAction};
use crate::store::{add_category, delete_category, move_category, rename_category};
use crate::ui::{open_folder, wrap_row};
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub fn build_settings_view(ctx: &AppCtx) -> gtk4::ScrolledWindow {
    let scroller = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .hexpand(true)
        .build();
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 24);
    page.set_hexpand(true);
    page.set_margin_start(20);
    page.set_margin_end(20);
    page.set_margin_top(20);
    page.set_margin_bottom(24);
    scroller.set_child(Some(&page));

    // Appearance group
    let appearance = adw::PreferencesGroup::builder().title("Appearance").build();
    let dark_row = adw::SwitchRow::builder()
        .title("Dark theme")
        .active(ctx.data.borrow().prefs.dark_theme)
        .build();
    {
        let ctx_c = ctx.clone();
        dark_row.connect_active_notify(move |r| {
            let dark = r.is_active();
            ctx_c.data.borrow_mut().prefs.dark_theme = dark;
            ctx_c.persist();
            adw::StyleManager::default().set_color_scheme(if dark {
                adw::ColorScheme::ForceDark
            } else {
                adw::ColorScheme::ForceLight
            });
            if dark {
                ctx_c.window.add_css_class("kk-dark");
            } else {
                ctx_c.window.remove_css_class("kk-dark");
            }
        });
    }
    appearance.add(&dark_row);

    let nsfw_row = adw::SwitchRow::builder()
        .title("Show NSFW extensions in Repos")
        .active(ctx.data.borrow().prefs.show_nsfw_in_repos)
        .build();
    {
        let ctx_c = ctx.clone();
        nsfw_row.connect_active_notify(move |r| {
            ctx_c.data.borrow_mut().prefs.show_nsfw_in_repos = r.is_active();
            ctx_c.persist();
        });
    }
    appearance.add(&nsfw_row);
    page.append(&appearance);

    // Reader group
    let reader_group = adw::PreferencesGroup::builder().title("Reader").build();
    let mode_model = gtk4::StringList::new(&[
        ReaderMode::Auto.label(),
        ReaderMode::Webtoon.label(),
        ReaderMode::SinglePage.label(),
        ReaderMode::DoublePage.label(),
    ]);
    let mode_row = adw::ComboRow::builder()
        .title("Default reading mode")
        .subtitle("Auto detects Webtoon vs Single page from sample chapter pages")
        .model(&mode_model)
        .selected(match ctx.data.borrow().prefs.reader_mode {
            ReaderMode::Auto => 0,
            ReaderMode::Webtoon => 1,
            ReaderMode::SinglePage => 2,
            ReaderMode::DoublePage => 3,
        })
        .build();
    {
        let ctx_c = ctx.clone();
        mode_row.connect_selected_notify(move |r| {
            let mode = match r.selected() {
                1 => ReaderMode::Webtoon,
                2 => ReaderMode::SinglePage,
                3 => ReaderMode::DoublePage,
                _ => ReaderMode::Auto,
            };
            ctx_c.data.borrow_mut().prefs.reader_mode = mode;
            ctx_c.persist();
        });
    }
    reader_group.add(&mode_row);

    let dir_model = gtk4::StringList::new(&[
        ReadingDirection::LeftToRight.label(),
        ReadingDirection::RightToLeft.label(),
    ]);
    let dir_row = adw::ComboRow::builder()
        .title("Paged reading direction")
        .subtitle("Applies to Single page and Two-page spread modes")
        .model(&dir_model)
        .selected(match ctx.data.borrow().prefs.reading_direction {
            ReadingDirection::LeftToRight => 0,
            ReadingDirection::RightToLeft => 1,
        })
        .build();
    {
        let ctx_c = ctx.clone();
        dir_row.connect_selected_notify(move |r| {
            let dir = match r.selected() {
                1 => ReadingDirection::RightToLeft,
                _ => ReadingDirection::LeftToRight,
            };
            ctx_c.data.borrow_mut().prefs.reading_direction = dir;
            ctx_c.persist();
        });
    }
    reader_group.add(&dir_row);

    let scale_model = gtk4::StringList::new(&[
        ReaderScale::FitWidth.label(),
        ReaderScale::FitHeight.label(),
        ReaderScale::FitPage.label(),
        ReaderScale::Original.label(),
    ]);
    let scale_row = adw::ComboRow::builder()
        .title("Image scaling")
        .subtitle("Fit to pane width/height, fit full page, or retain original pixel size")
        .model(&scale_model)
        .selected(match ctx.data.borrow().prefs.reader_scale {
            ReaderScale::FitWidth => 0,
            ReaderScale::FitHeight => 1,
            ReaderScale::FitPage => 2,
            ReaderScale::Original => 3,
        })
        .build();
    {
        let ctx_c = ctx.clone();
        scale_row.connect_selected_notify(move |r| {
            let scale = match r.selected() {
                1 => ReaderScale::FitHeight,
                2 => ReaderScale::FitPage,
                3 => ReaderScale::Original,
                _ => ReaderScale::FitWidth,
            };
            ctx_c.data.borrow_mut().prefs.reader_scale = scale;
            ctx_c.persist();
        });
    }
    reader_group.add(&scale_row);

    let borders_row = adw::SwitchRow::builder()
        .title("Show plugin overlay borders")
        .subtitle("Draw subtle cyan borders around translated speech bubbles")
        .active(ctx.data.borrow().prefs.show_plugin_overlay_borders)
        .build();
    {
        let ctx_c = ctx.clone();
        borders_row.connect_active_notify(move |r| {
            ctx_c.data.borrow_mut().prefs.show_plugin_overlay_borders = r.is_active();
            ctx_c.persist();
        });
    }
    reader_group.add(&borders_row);

    let bg_labels: Vec<&str> = ReaderBackground::ALL.iter().map(|bg| bg.label()).collect();
    let bg_model = gtk4::StringList::new(&bg_labels);
    let bg_row = adw::ComboRow::builder()
        .title("Reader background")
        .model(&bg_model)
        .selected(ctx.data.borrow().prefs.reader_background.to_index() as u32)
        .build();
    {
        let ctx_c = ctx.clone();
        bg_row.connect_selected_notify(move |r| {
            let bg = ReaderBackground::from_index(r.selected() as usize);
            ctx_c.data.borrow_mut().prefs.reader_background = bg;
            ctx_c.persist();
        });
    }
    reader_group.add(&bg_row);

    let pad_labels: Vec<String> = WEBTOON_SIDE_PADDING_OPTIONS
        .iter()
        .map(|pct| format!("{pct}%"))
        .collect();
    let pad_label_refs: Vec<&str> = pad_labels.iter().map(String::as_str).collect();
    let pad_model = gtk4::StringList::new(&pad_label_refs);
    let pad_row = adw::ComboRow::builder()
        .title("Webtoon side padding")
        .model(&pad_model)
        .selected(webtoon_side_padding_index(ctx.data.borrow().prefs.webtoon_side_padding) as u32)
        .build();
    pad_row.add_css_class("kk-tnum");
    {
        let ctx_c = ctx.clone();
        pad_row.connect_selected_notify(move |r| {
            let pct = webtoon_side_padding_from_index(r.selected() as usize);
            ctx_c.data.borrow_mut().prefs.webtoon_side_padding = pct;
            ctx_c.persist();
        });
    }
    reader_group.add(&pad_row);

    page.append(&reader_group);
    page.append(&shortcuts_group(ctx));
    page.append(&local_source_group(ctx));
    page.append(&browser_group(ctx));

    // Library Updates schedule group
    let updates_group = adw::PreferencesGroup::builder()
        .title("Library Updates")
        .build();
    let auto_labels: Vec<&str> = LibraryAutoUpdate::ALL.iter().map(|v| v.label()).collect();
    let auto_model = gtk4::StringList::new(&auto_labels);
    let auto_row = adw::ComboRow::builder()
        .title("Automatic library updates")
        .subtitle("Checks your library for new chapters in the background")
        .model(&auto_model)
        .selected(ctx.data.borrow().prefs.library_auto_update.to_index() as u32)
        .build();
    {
        let ctx_c = ctx.clone();
        auto_row.connect_selected_notify(move |r| {
            let schedule = LibraryAutoUpdate::from_index(r.selected() as usize);
            ctx_c.data.borrow_mut().prefs.library_auto_update = schedule;
            ctx_c.persist();
        });
    }
    updates_group.add(&auto_row);

    let last_ms = ctx.data.borrow().prefs.last_library_update_ms;
    let last_str = if last_ms == 0 {
        "Never".to_owned()
    } else {
        glib::DateTime::from_unix_utc((last_ms / 1000) as i64)
            .and_then(|dt| dt.to_local())
            .and_then(|dt| dt.format("%Y-%m-%d %H:%M"))
            .map(|s| s.to_string())
            .unwrap_or_else(|_| "Never".to_owned())
    };
    let last_row = adw::ActionRow::builder()
        .title("Last update check")
        .subtitle(last_str)
        .build();
    last_row.add_css_class("kk-tnum");
    updates_group.add(&last_row);
    page.append(&updates_group);

    let ext_plugin_updates_group = adw::PreferencesGroup::builder()
        .title("Extension &amp; Plugin Updates")
        .description(
            "Automatically check for updates in the background and show counts in the sidebar.",
        )
        .build();
    let auto_ext_row = adw::SwitchRow::builder()
        .title("Auto-check extension updates on startup")
        .active(ctx.data.borrow().prefs.auto_check_extension_updates)
        .build();
    {
        let ctx_c = ctx.clone();
        auto_ext_row.connect_active_notify(move |r| {
            ctx_c.data.borrow_mut().prefs.auto_check_extension_updates = r.is_active();
            ctx_c.persist();
        });
    }
    ext_plugin_updates_group.add(&auto_ext_row);

    let auto_plugin_row = adw::SwitchRow::builder()
        .title("Auto-check plugin updates on startup")
        .active(ctx.data.borrow().prefs.auto_check_plugin_updates)
        .build();
    {
        let ctx_c = ctx.clone();
        auto_plugin_row.connect_active_notify(move |r| {
            ctx_c.data.borrow_mut().prefs.auto_check_plugin_updates = r.is_active();
            ctx_c.persist();
        });
    }
    ext_plugin_updates_group.add(&auto_plugin_row);
    page.append(&ext_plugin_updates_group);

    // Categories management group (matches Android KomaKit categories settings)
    let cats_group = adw::PreferencesGroup::builder()
        .title("Library Categories")
        .description(
            "Create, reorder, rename, or delete categories and choose a default for new manga.",
        )
        .build();

    let hide_default_row = adw::SwitchRow::builder()
        .title("Hide Default category")
        .subtitle("Hide the Default (uncategorized) tab in Library")
        .active(ctx.data.borrow().prefs.hide_default_category)
        .build();
    {
        let ctx_c = ctx.clone();
        hide_default_row.connect_active_notify(move |r| {
            ctx_c.data.borrow_mut().prefs.hide_default_category = r.is_active();
            ctx_c.persist();
            ctx_c.refresh_library();
        });
    }
    cats_group.add(&hide_default_row);

    let default_cat_row = adw::ComboRow::builder()
        .title("Default category for new titles")
        .subtitle("Automatically assign newly added manga to this category")
        .model(&gtk4::StringList::new(&["Default (None)"]))
        .build();
    cats_group.add(&default_cat_row);

    let add_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let add_entry = gtk4::Entry::builder()
        .placeholder_text("New category name…")
        .width_chars(12)
        .hexpand(true)
        .build();
    let add_btn = gtk4::Button::builder()
        .label("Add")
        .css_classes(["kk-cta"])
        .build();
    add_box.append(&add_entry);
    add_box.append(&add_btn);
    let add_row = adw::ActionRow::builder().title("Add category").build();
    add_row.add_suffix(&add_box);
    cats_group.add(&add_row);

    let cats_list = gtk4::ListBox::new();
    cats_list.add_css_class("kk-flat-list");
    cats_list.set_selection_mode(gtk4::SelectionMode::None);
    cats_group.add(&cats_list);
    page.append(&cats_group);

    let updating_default_combo = Rc::new(Cell::new(false));
    let skip_combo_rebuild = Rc::new(Cell::new(false));
    let render_ref: RefreshSlot = Rc::new(RefCell::new(None));
    {
        let ctx_c = ctx.clone();
        let guard = Rc::clone(&updating_default_combo);
        let skip = Rc::clone(&skip_combo_rebuild);
        let self_ref = Rc::clone(&render_ref);
        default_cat_row.connect_selected_notify(move |r| {
            if guard.get() {
                return;
            }
            let selected = r.selected() as usize;
            {
                let mut data = ctx_c.data.borrow_mut();
                data.prefs.default_category_id = if selected == 0 {
                    None
                } else {
                    data.categories.get(selected - 1).map(|c| c.id)
                };
            }
            ctx_c.persist();
            skip.set(true);
            if let Some(f) = self_ref.borrow().as_ref() {
                f();
            }
        });
    }

    let render_cats: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let cats_list = cats_list.clone();
        let default_cat_row = default_cat_row.clone();
        let guard = Rc::clone(&updating_default_combo);
        let skip = Rc::clone(&skip_combo_rebuild);
        let self_ref = Rc::clone(&render_ref);
        Rc::new(move || {
            while let Some(c) = cats_list.first_child() {
                cats_list.remove(&c);
            }
            let data = ctx_c.data.borrow();
            let default_id = data.prefs.default_category_id;
            let cats = data.categories.clone();
            drop(data);

            if !skip.replace(false) {
                guard.set(true);
                let mut combo_labels: Vec<&str> = Vec::with_capacity(cats.len() + 1);
                combo_labels.push("Default (None)");
                combo_labels.extend(cats.iter().map(|c| c.name.as_str()));
                default_cat_row.set_model(Some(&gtk4::StringList::new(&combo_labels)));
                let sel_idx = default_id
                    .and_then(|id| cats.iter().position(|c| c.id == id))
                    .map_or(0, |i| (i + 1) as u32);
                default_cat_row.set_selected(sel_idx);
                guard.set(false);
            }

            if cats.is_empty() {
                cats_list.append(
                    &adw::ActionRow::builder()
                        .title("No categories yet")
                        .subtitle("All manga stay in Default until you add a category.")
                        .build(),
                );
                return;
            }
            for cat in cats {
                let is_default = default_id == Some(cat.id);
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&cat.name))
                    .subtitle(if is_default { "Default category" } else { "" })
                    .build();

                let def_btn = gtk4::Button::with_label(if is_default {
                    "Unset Default"
                } else {
                    "Default"
                });
                def_btn.add_css_class("flat");
                def_btn.set_valign(gtk4::Align::Center);
                let ctx_df = ctx_c.clone();
                let cid = cat.id;
                let self_df = Rc::clone(&self_ref);
                def_btn.connect_clicked(move |_| {
                    {
                        let mut d = ctx_df.data.borrow_mut();
                        d.prefs.default_category_id = if d.prefs.default_category_id == Some(cid) {
                            None
                        } else {
                            Some(cid)
                        };
                    }
                    ctx_df.persist();
                    if let Some(f) = self_df.borrow().as_ref() {
                        f();
                    }
                });
                row.add_suffix(&def_btn);

                let up = gtk4::Button::from_icon_name("kk-move-up-symbolic");
                up.add_css_class("flat");
                up.set_valign(gtk4::Align::Center);
                let ctx_u = ctx_c.clone();
                let self_u = Rc::clone(&self_ref);
                up.connect_clicked(move |_| {
                    move_category(&mut ctx_u.data.borrow_mut(), cid, -1);
                    ctx_u.persist();
                    ctx_u.refresh_library();
                    if let Some(f) = self_u.borrow().as_ref() {
                        f();
                    }
                });
                row.add_suffix(&up);

                let down = gtk4::Button::from_icon_name("kk-move-down-symbolic");
                down.add_css_class("flat");
                down.set_valign(gtk4::Align::Center);
                let ctx_dn = ctx_c.clone();
                let self_dn = Rc::clone(&self_ref);
                down.connect_clicked(move |_| {
                    move_category(&mut ctx_dn.data.borrow_mut(), cid, 1);
                    ctx_dn.persist();
                    ctx_dn.refresh_library();
                    if let Some(f) = self_dn.borrow().as_ref() {
                        f();
                    }
                });
                row.add_suffix(&down);

                let ren = gtk4::Button::from_icon_name("kk-edit-symbolic");
                ren.add_css_class("flat");
                ren.set_valign(gtk4::Align::Center);
                let ctx_rn = ctx_c.clone();
                let self_rn = Rc::clone(&self_ref);
                let old_name = cat.name.clone();
                ren.connect_clicked(move |_| {
                    let dlg = adw::AlertDialog::builder()
                        .heading("Rename Category")
                        .build();
                    let entry = gtk4::Entry::builder().text(&old_name).build();
                    dlg.set_extra_child(Some(&entry));
                    dlg.add_response("cancel", "Cancel");
                    dlg.add_response("save", "Save");
                    dlg.set_response_appearance("save", adw::ResponseAppearance::Suggested);
                    let ctx_s = ctx_rn.clone();
                    let self_s = Rc::clone(&self_rn);
                    dlg.connect_response(None, move |_, resp| {
                        if resp == "save"
                            && rename_category(&mut ctx_s.data.borrow_mut(), cid, &entry.text())
                        {
                            ctx_s.persist();
                            ctx_s.refresh_library();
                            if let Some(f) = self_s.borrow().as_ref() {
                                f();
                            }
                        }
                    });
                    dlg.present(Some(&ctx_rn.window));
                });
                row.add_suffix(&ren);

                let del = gtk4::Button::from_icon_name("kk-delete-symbolic");
                del.add_css_class("flat");
                del.set_valign(gtk4::Align::Center);
                let ctx_dl = ctx_c.clone();
                let self_dl = Rc::clone(&self_ref);
                del.connect_clicked(move |_| {
                    delete_category(&mut ctx_dl.data.borrow_mut(), cid);
                    ctx_dl.persist();
                    ctx_dl.refresh_library();
                    if let Some(f) = self_dl.borrow().as_ref() {
                        f();
                    }
                });
                row.add_suffix(&del);

                cats_list.append(&row);
            }
        })
    };
    *render_ref.borrow_mut() = Some(Rc::clone(&render_cats));

    {
        let ctx_c = ctx.clone();
        let entry = add_entry.clone();
        let r = Rc::clone(&render_cats);
        let do_add = Rc::new(move || {
            let name = entry.text().to_string();
            if add_category(&mut ctx_c.data.borrow_mut(), &name).is_some() {
                ctx_c.persist();
                entry.set_text("");
                ctx_c.refresh_library();
                r();
            } else {
                ctx_c.toast("Category name is empty or already exists");
            }
        });
        let do_add_btn = Rc::clone(&do_add);
        add_btn.connect_clicked(move |_| do_add_btn());
        add_entry.connect_activate(move |_| do_add());
    }
    render_cats();

    // JVM Sidecar & Cache group
    let sys_group = adw::PreferencesGroup::builder()
        .title("JVM Extension Sidecar")
        .description(
            "Extensions run in an isolated JVM process so crashes cannot close this window.",
        )
        .build();
    let bin_path = ctx.sidecar_client().binary_path().display().to_string();
    let status_row = adw::ActionRow::builder()
        .title("Sidecar binary")
        .subtitle(glib::markup_escape_text(&bin_path))
        .build();
    let restart_btn = gtk4::Button::with_label("Restart Sidecar");
    restart_btn.set_valign(gtk4::Align::Center);
    {
        let ctx_c = ctx.clone();
        restart_btn.connect_clicked(move |b| {
            b.set_sensitive(false);
            let sc = ctx_c.sidecar_client();
            let ctx_d = ctx_c.clone();
            let bc = b.clone();
            spawn_bg(
                move || sc.restart(),
                move |res| {
                    bc.set_sensitive(true);
                    match res {
                        Ok(p) => {
                            ctx_d.set_status(&format!("Sidecar ready (Java {})", p.java_version));
                            ctx_d.toast(&format!(
                                "Sidecar restarted (v{}, Java {})",
                                p.version, p.java_version
                            ));
                        }
                        Err(err) => ctx_d.toast(&format!("Sidecar restart failed: {err}")),
                    }
                },
            );
        });
    }
    status_row.add_suffix(&restart_btn);
    sys_group.add(&status_row);

    let cache_row = adw::ActionRow::builder()
        .title("Clear cover and page cache")
        .subtitle("Covers, pages, and cached chapter metadata")
        .build();
    let clear_btn = gtk4::Button::with_label("Clear");
    clear_btn.set_valign(gtk4::Align::Center);
    {
        let ctx_c = ctx.clone();
        clear_btn.connect_clicked(move |_| {
            let sc = ctx_c.sidecar_client();
            let cache = ctx_c.cache.clone();
            let ctx_d = ctx_c.clone();
            spawn_bg(
                move || {
                    let gtk_bytes = cache.clear_all();
                    let sc_res = sc.clear_cache();
                    let _ = sc.plugin_clear_cache(None);
                    (sc_res, gtk_bytes)
                },
                move |(res, gtk_bytes)| match res {
                    Ok(v) => {
                        let sc_bytes = v.get("removedBytes").and_then(|x| x.as_u64()).unwrap_or(0);
                        ctx_d.toast(&format!("Cleared {} KB", (sc_bytes + gtk_bytes) / 1024));
                    }
                    Err(err) => ctx_d.toast(&format!(
                        "Cleared {} KB local cache; sidecar clear failed: {err}",
                        gtk_bytes / 1024
                    )),
                },
            );
        });
    }
    cache_row.add_suffix(&clear_btn);
    sys_group.add(&cache_row);
    page.append(&sys_group);

    page.append(&crate::ui::app_updates::build_updates_group(ctx));

    let logs_group = adw::PreferencesGroup::builder()
        .title("Troubleshooting")
        .build();
    let logs_row = adw::ActionRow::builder()
        .title("Log files")
        .subtitle("Attach the newest one when you report a problem")
        .build();
    let logs_btn = gtk4::Button::with_label("Open folder");
    logs_btn.set_valign(gtk4::Align::Center);
    {
        let ctx = ctx.clone();
        logs_btn.connect_clicked(move |_| {
            let dir = crate::logging::log_dir(&crate::store::default_home_dir());
            open_folder(&ctx, &dir.to_string_lossy());
        });
    }
    logs_row.add_suffix(&logs_btn);
    logs_group.add(&logs_row);
    page.append(&logs_group);

    // Backup & Restore group
    let backup_group = adw::PreferencesGroup::builder()
        .title("Backup &amp; Restore")
        .description("Export or restore your library, categories, repos, progress, and settings.")
        .build();
    let backup_row = adw::ActionRow::builder()
        .title("Backup state JSON")
        .subtitle("Saves a copy of gtk-state.json")
        .build();
    let export_btn = gtk4::Button::with_label("Export…");
    export_btn.set_valign(gtk4::Align::Center);
    {
        let ctx_c = ctx.clone();
        export_btn.connect_clicked(move |_| {
            let dlg = gtk4::FileDialog::builder()
                .title("Export KomaKit Backup")
                .initial_name("komakit-backup.json")
                .build();
            let ctx_d = ctx_c.clone();
            dlg.save(
                Some(&ctx_c.window),
                gtk4::gio::Cancellable::NONE,
                move |res| {
                    let Ok(file) = res else { return };
                    let Some(path) = file.path() else { return };
                    let snapshot = ctx_d.data.borrow().clone();
                    match serde_json::to_string_pretty(&snapshot)
                        .map_err(|e| e.to_string())
                        .and_then(|json| std::fs::write(&path, json).map_err(|e| e.to_string()))
                    {
                        Ok(()) => ctx_d.toast(&format!("Backup saved to {}", path.display())),
                        Err(err) => ctx_d.toast(&format!("Export failed: {err}")),
                    }
                },
            );
        });
    }
    let import_btn = gtk4::Button::with_label("Restore…");
    import_btn.set_valign(gtk4::Align::Center);
    {
        let ctx_c = ctx.clone();
        import_btn.connect_clicked(move |_| {
            let dlg = gtk4::FileDialog::builder()
                .title("Restore KomaKit Backup")
                .build();
            let ctx_d = ctx_c.clone();
            dlg.open(
                Some(&ctx_c.window),
                gtk4::gio::Cancellable::NONE,
                move |res| {
                    let Ok(file) = res else { return };
                    let Some(path) = file.path() else { return };
                    match std::fs::read_to_string(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|raw| {
                            serde_json::from_str::<crate::model::AppStateData>(&raw)
                                .map_err(|e| e.to_string())
                        }) {
                        Ok(restored) => {
                            *ctx_d.data.borrow_mut() = restored;
                            ctx_d.persist();
                            ctx_d.refresh_library();
                            ctx_d.refresh_browse();
                            ctx_d.toast("Backup restored");
                        }
                        Err(err) => ctx_d.toast(&format!("Restore failed: {err}")),
                    }
                },
            );
        });
    }
    let backup_btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    backup_btns.set_valign(gtk4::Align::Center);
    backup_btns.append(&export_btn);
    backup_btns.append(&import_btn);
    backup_row.add_suffix(&backup_btns);
    backup_group.add(&backup_row);
    page.append(&backup_group);

    scroller
}

/// The folder the built-in local source reads, and what to put in it.
fn local_source_group(ctx: &AppCtx) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Local source")
        .build();
    let row = adw::ActionRow::builder()
        .title("Local source folder")
        .subtitle("Loading…")
        .subtitle_selectable(true)
        .build();
    group.add(&row);

    let choose_btn = gtk4::Button::with_label("Choose folder…");
    let open_btn = gtk4::Button::with_label("Open folder");
    let default_btn = gtk4::Button::with_label("Use default");
    open_btn.set_sensitive(false);
    default_btn.set_sensitive(false);
    let actions = wrap_row(&[
        choose_btn.upcast_ref(),
        open_btn.upcast_ref(),
        default_btn.upcast_ref(),
    ]);
    actions.set_margin_top(8);
    group.add(&actions);

    let layout = gtk4::Label::builder()
        .label("Title / Chapter folder or .cbz / images")
        .xalign(0.0)
        .wrap(true)
        .margin_top(8)
        .css_classes(["dim-label", "caption"])
        .build();
    group.add(&layout);

    // The folder as last reported, for "Open folder".
    let current: Rc<RefCell<Option<String>>> = Rc::default();
    let show: Rc<dyn Fn(anyhow::Result<LocalDir>)> = {
        let row = row.clone();
        let open_btn = open_btn.clone();
        let default_btn = default_btn.clone();
        let current = Rc::clone(&current);
        Rc::new(move |res| {
            let (text, path, is_default) = match res {
                Ok(dir) => (dir.path.clone(), Some(dir.path), dir.is_default),
                Err(err) => (format!("Folder unavailable: {err:#}"), None, false),
            };
            row.set_subtitle(&glib::markup_escape_text(&text));
            open_btn.set_sensitive(path.is_some());
            default_btn.set_sensitive(path.is_some() && !is_default);
            current.replace(path);
        })
    };

    // Asked again each time the page is shown, so a restarted sidecar is picked up.
    {
        let ctx = ctx.clone();
        let show = Rc::clone(&show);
        row.connect_map(move |_| {
            let sidecar = ctx.sidecar_client();
            let show = Rc::clone(&show);
            spawn_bg(move || sidecar.local_dir(), move |res| show(res));
        });
    }

    let set_dir: Rc<dyn Fn(Option<String>)> = {
        let ctx = ctx.clone();
        Rc::new(move |path| {
            let sidecar = ctx.sidecar_client();
            let ctx_done = ctx.clone();
            let show = Rc::clone(&show);
            spawn_bg(
                move || sidecar.set_local_dir(path.as_deref()),
                move |res| {
                    let changed = res.is_ok();
                    show(res);
                    if changed {
                        ctx_done.refresh_browse();
                    }
                },
            );
        })
    };

    {
        let window = ctx.window.clone();
        let set_dir = Rc::clone(&set_dir);
        choose_btn.connect_clicked(move |_| {
            let set_dir = Rc::clone(&set_dir);
            gtk4::FileDialog::builder()
                .title("Local Source Folder")
                .build()
                .select_folder(
                    Some(&window),
                    gtk4::gio::Cancellable::NONE,
                    // An error here means the dialog was dismissed.
                    move |res| {
                        if let Some(path) = res.ok().and_then(|folder| folder.path()) {
                            set_dir(Some(path.to_string_lossy().into_owned()));
                        }
                    },
                );
        });
    }
    default_btn.connect_clicked(move |_| set_dir(None));
    {
        let ctx = ctx.clone();
        open_btn.connect_clicked(move |_| {
            if let Some(path) = current.borrow().as_deref() {
                open_folder(&ctx, path);
            }
        });
    }
    group
}

/// The Chromium-family browser used for site checks, logins and WebView extensions.
fn browser_group(ctx: &AppCtx) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Browser")
        .description(
            "Used for site checks, logins and extensions that need a web page. \
             It keeps its own profile, apart from yours.",
        )
        .build();
    let row = adw::ActionRow::builder()
        .title("Loading…")
        .subtitle_selectable(true)
        .title_lines(1)
        .build();
    group.add(&row);

    let choose_btn = gtk4::Button::with_label("Choose…");
    let auto_btn = gtk4::Button::with_label("Automatic");
    auto_btn.set_sensitive(false);
    let actions = wrap_row(&[choose_btn.upcast_ref(), auto_btn.upcast_ref()]);
    actions.set_margin_top(8);
    group.add(&actions);

    let show: Rc<dyn Fn(anyhow::Result<BrowserStatus>)> = {
        let row = row.clone();
        let auto_btn = auto_btn.clone();
        Rc::new(move |res| match res {
            Ok(status) => {
                if let Some(browser) = status.browser {
                    row.set_title(&glib::markup_escape_text(&browser.name));
                    row.set_subtitle_lines(1);
                    row.set_subtitle(&glib::markup_escape_text(&browser.path));
                    row.set_tooltip_text(Some(&browser.path));
                } else {
                    let msg = status
                        .error
                        .unwrap_or_else(|| "No supported browser found.".to_owned());
                    row.set_title("No browser found");
                    row.set_subtitle_lines(0);
                    row.set_subtitle(&glib::markup_escape_text(&msg));
                    row.set_tooltip_text(None);
                }
                auto_btn.set_sensitive(status.configured_path.is_some());
            }
            Err(err) => {
                let msg = format!("{err:#}");
                row.set_title("Browser unavailable");
                row.set_subtitle_lines(0);
                row.set_subtitle(&glib::markup_escape_text(&msg));
                row.set_tooltip_text(None);
                auto_btn.set_sensitive(false);
            }
        })
    };

    {
        let ctx = ctx.clone();
        let show = Rc::clone(&show);
        row.connect_map(move |_| {
            let sidecar = ctx.sidecar_client();
            let show = Rc::clone(&show);
            spawn_bg(move || sidecar.browser_status(), move |res| show(res));
        });
    }

    let set_path: Rc<dyn Fn(Option<String>)> = {
        let ctx = ctx.clone();
        let show = Rc::clone(&show);
        Rc::new(move |path| {
            let sidecar = ctx.sidecar_client();
            let ctx_done = ctx.clone();
            let show = Rc::clone(&show);
            spawn_bg(
                move || sidecar.set_browser_path(path.as_deref()),
                move |res| match res {
                    Ok(status) => show(Ok(status)),
                    Err(err) => ctx_done.toast(&format!("Browser path failed: {err}")),
                },
            );
        })
    };

    {
        let window = ctx.window.clone();
        let set_path = Rc::clone(&set_path);
        choose_btn.connect_clicked(move |_| {
            let set_path = Rc::clone(&set_path);
            gtk4::FileDialog::builder()
                .title("Browser Executable")
                .build()
                .open(Some(&window), gtk4::gio::Cancellable::NONE, move |res| {
                    if let Some(path) = res.ok().and_then(|file| file.path()) {
                        set_path(Some(path.to_string_lossy().into_owned()));
                    }
                });
        });
    }
    auto_btn.connect_clicked(move |_| set_path(None));

    group
}

fn shortcuts_group(ctx: &AppCtx) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Keyboard Shortcuts")
        .build();

    let badges: Rc<Vec<(ShortcutAction, adw::ActionRow, gtk4::Button)>> = Rc::new(
        ShortcutAction::ALL
            .iter()
            .copied()
            .map(|action| {
                let btn = gtk4::Button::builder()
                    .css_classes(["flat", "monospace", "kk-raised", "kk-tag", "kk-tnum"])
                    .valign(gtk4::Align::Center)
                    .build();
                let mut builder = adw::ActionRow::builder()
                    .title(action.label())
                    .activatable(true);
                if let Some(sub) = action.subtitle() {
                    builder = builder.subtitle(sub);
                }
                let row = builder.build();
                row.add_suffix(&btn);
                row.set_activatable_widget(Some(&btn));
                (action, row, btn)
            })
            .collect(),
    );

    let refresh_badges: Rc<dyn Fn()> = {
        let ctx = ctx.clone();
        let badges = Rc::clone(&badges);
        Rc::new(move || {
            let has_overlay = ctx.has_overlay_plugin.get();
            let data = ctx.data.borrow();
            let overrides = &data.prefs.shortcuts;
            for (action, row, btn) in badges.iter() {
                row.set_visible(!action.requires_overlay_plugin() || has_overlay);
                if let Some(combo) = shortcuts::binding(overrides, *action) {
                    btn.set_label(&combo.display_label());
                    btn.remove_css_class("dim-label");
                } else {
                    btn.set_label("Unset");
                    btn.add_css_class("dim-label");
                }
            }
        })
    };
    refresh_badges();
    *ctx.refresh_shortcuts_cb.borrow_mut() = Some(Box::new({
        let refresh = Rc::clone(&refresh_badges);
        move || refresh()
    }));

    let reset_all_btn = gtk4::Button::builder()
        .label("Reset defaults")
        .css_classes(["flat"])
        .valign(gtk4::Align::Center)
        .build();
    {
        let ctx = ctx.clone();
        let refresh = Rc::clone(&refresh_badges);
        reset_all_btn.connect_clicked(move |_| {
            shortcuts::reset_all(&mut ctx.data.borrow_mut().prefs.shortcuts);
            ctx.persist();
            refresh();
            ctx.toast("Shortcuts reset to defaults");
        });
    }
    group.set_header_suffix(Some(&reset_all_btn));

    for (action, row, badge_btn) in badges.iter() {
        let action = *action;
        let ctx_c = ctx.clone();
        let refresh = Rc::clone(&refresh_badges);
        badge_btn.connect_clicked(move |_| {
            open_shortcut_dialog(&ctx_c, action, Rc::clone(&refresh));
        });
        group.add(row);
    }

    group
}

fn open_shortcut_dialog(ctx: &AppCtx, action: ShortcutAction, refresh: Rc<dyn Fn()>) {
    let dialog = adw::Dialog::builder()
        .title(format!("Shortcut: {}", action.label()))
        .content_width(360)
        .build();

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let body = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();

    let instructions = gtk4::Label::builder()
        .label("Press any key combination to bind.\nPress Escape to cancel.")
        .justify(gtk4::Justification::Center)
        .wrap(true)
        .build();
    body.append(&instructions);

    let current_text = {
        let data = ctx.data.borrow();
        shortcuts::binding(&data.prefs.shortcuts, action)
            .map_or_else(|| "Unset".to_owned(), |c| c.display_label())
    };
    let current_lbl = gtk4::Label::builder()
        .label(format!("Current: {current_text}"))
        .css_classes(["dim-label", "monospace", "kk-tnum"])
        .justify(gtk4::Justification::Center)
        .build();
    body.append(&current_lbl);

    let btn_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk4::Align::Center)
        .margin_top(8)
        .build();

    let clear_btn = gtk4::Button::builder().label("Clear").build();
    let reset_btn = gtk4::Button::builder().label("Reset").build();
    let cancel_btn = gtk4::Button::builder().label("Cancel").build();
    btn_row.append(&clear_btn);
    btn_row.append(&reset_btn);
    btn_row.append(&cancel_btn);
    body.append(&btn_row);

    toolbar.set_content(Some(&body));
    dialog.set_child(Some(&toolbar));

    {
        let ctx = ctx.clone();
        let refresh = Rc::clone(&refresh);
        let dlg = dialog.clone();
        clear_btn.connect_clicked(move |_| {
            shortcuts::set_binding(&mut ctx.data.borrow_mut().prefs.shortcuts, action, None);
            ctx.persist();
            refresh();
            dlg.close();
        });
    }
    {
        let ctx = ctx.clone();
        let refresh = Rc::clone(&refresh);
        let dlg = dialog.clone();
        reset_btn.connect_clicked(move |_| {
            let conflict =
                shortcuts::reset_action(&mut ctx.data.borrow_mut().prefs.shortcuts, action);
            ctx.persist();
            refresh();
            if let Some(other) = conflict {
                ctx.toast(&format!("Reassigned from {}", other.label()));
            }
            dlg.close();
        });
    }
    {
        let dlg = dialog.clone();
        cancel_btn.connect_clicked(move |_| {
            dlg.close();
        });
    }

    let key_ctrl = gtk4::EventControllerKey::new();
    key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
    {
        let ctx = ctx.clone();
        let refresh = Rc::clone(&refresh);
        let dlg = dialog.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, state| {
            let mods = state
                & (gtk4::gdk::ModifierType::CONTROL_MASK
                    | gtk4::gdk::ModifierType::ALT_MASK
                    | gtk4::gdk::ModifierType::SHIFT_MASK);
            if key == gtk4::gdk::Key::Escape && mods.is_empty() {
                dlg.close();
                return glib::Propagation::Stop;
            }
            if let Some(combo) = KeyCombo::from_gdk(key, state) {
                let conflict = shortcuts::set_binding(
                    &mut ctx.data.borrow_mut().prefs.shortcuts,
                    action,
                    Some(combo),
                );
                ctx.persist();
                refresh();
                if let Some(other) = conflict {
                    ctx.toast(&format!("Reassigned from {}", other.label()));
                }
                dlg.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    dialog.add_controller(key_ctrl);

    ctx.capturing_shortcut.set(true);
    dialog.connect_closed({
        let capturing = Rc::clone(&ctx.capturing_shortcut);
        move |_| capturing.set(false)
    });

    dialog.present(Some(&ctx.window));
}
