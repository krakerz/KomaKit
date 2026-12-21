//! Settings view with Categories CRUD, Appearance, Reader defaults, and Sidecar controls.

use crate::app::{AppCtx, RefreshSlot, spawn_bg};
use crate::model::{ReaderMode, ReaderScale, ReadingDirection};
use crate::store::{add_category, delete_category, move_category, rename_category};
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

pub fn build_settings_view(ctx: &AppCtx) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();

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
    page.add(&appearance);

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
    page.add(&reader_group);

    // Categories management group (matches Android KomaKit categories settings)
    let cats_group = adw::PreferencesGroup::builder()
        .title("Library Categories")
        .description(
            "Create, reorder, rename, or delete categories and choose a default for new manga.",
        )
        .build();

    let add_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let add_entry = gtk4::Entry::builder()
        .placeholder_text("New category name…")
        .width_chars(12)
        .hexpand(true)
        .build();
    let add_btn = gtk4::Button::builder()
        .label("Add")
        .css_classes(["suggested-action"])
        .build();
    add_box.append(&add_entry);
    add_box.append(&add_btn);
    let add_row = adw::ActionRow::builder().title("Add category").build();
    add_row.add_suffix(&add_box);
    cats_group.add(&add_row);

    let cats_list = gtk4::ListBox::new();
    cats_list.add_css_class("boxed-list");
    cats_list.set_selection_mode(gtk4::SelectionMode::None);
    cats_group.add(&cats_list);
    page.add(&cats_group);

    let render_ref: RefreshSlot = Rc::new(RefCell::new(None));
    let render_cats: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let cats_list = cats_list.clone();
        let self_ref = Rc::clone(&render_ref);
        Rc::new(move || {
            while let Some(c) = cats_list.first_child() {
                cats_list.remove(&c);
            }
            let data = ctx_c.data.borrow();
            let default_id = data.prefs.default_category_id;
            let cats = data.categories.clone();
            drop(data);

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

                let up = gtk4::Button::from_icon_name("go-up-symbolic");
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

                let down = gtk4::Button::from_icon_name("go-down-symbolic");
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

                let ren = gtk4::Button::from_icon_name("document-edit-symbolic");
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

                let del = gtk4::Button::from_icon_name("user-trash-symbolic");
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
        .build();
    let clear_btn = gtk4::Button::with_label("Clear");
    clear_btn.set_valign(gtk4::Align::Center);
    {
        let ctx_c = ctx.clone();
        clear_btn.connect_clicked(move |_| {
            let sc = ctx_c.sidecar_client();
            let ctx_d = ctx_c.clone();
            spawn_bg(
                move || sc.clear_cache(),
                move |res| match res {
                    Ok(v) => {
                        let bytes = v.get("removedBytes").and_then(|x| x.as_u64()).unwrap_or(0);
                        ctx_d.toast(&format!("Cleared {} KB", bytes / 1024));
                    }
                    Err(err) => ctx_d.toast(&format!("Clear cache failed: {err}")),
                },
            );
        });
    }
    cache_row.add_suffix(&clear_btn);
    sys_group.add(&cache_row);
    page.add(&sys_group);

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
    page.add(&backup_group);

    page
}
