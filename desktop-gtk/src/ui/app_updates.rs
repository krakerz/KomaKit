//! App Updates UI: startup toast check, full-GFM update dialog, and Settings group.

use crate::app::{AppCtx, spawn_bg};
use crate::ui::markdown::render_gfm;
use crate::update::{self, InstallKind, Progress, UpdateInfo};
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Checks for updates silently on startup when running from an installed bundle.
pub fn check_on_startup(ctx: &AppCtx) {
    let kind = update::install_kind();
    if !kind.is_installed() {
        return;
    }
    if !ctx.data.borrow().prefs.check_updates_on_start {
        return;
    }

    let ctx_done = ctx.clone();
    let kind_bg = kind.clone();
    spawn_bg(
        move || update::check_sync(&kind_bg),
        move |res| {
            if let Ok(Some(info)) = res {
                let toast = adw::Toast::builder()
                    .title(format!("KomaKit Desktop {} is available", info.version))
                    .button_label("View")
                    .timeout(10)
                    .build();
                let ctx_btn = ctx_done.clone();
                let kind_btn = kind.clone();
                let info_btn = info.clone();
                toast.connect_button_clicked(move |_| {
                    open_update_dialog(&ctx_btn, kind_btn.clone(), info_btn.clone());
                });
                ctx_done.toast_overlay.add_toast(toast);
            }
        },
    );
}

/// Opens the update dialog showing full GFM release notes, progress bar, and install/restart actions.
pub fn open_update_dialog(ctx: &AppCtx, kind: InstallKind, info: UpdateInfo) {
    let dialog = adw::Dialog::builder()
        .title("Update Available")
        .content_width(520)
        .content_height(460)
        .build();

    let header = adw::HeaderBar::new();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(18);
    body.set_margin_end(18);

    let title = gtk4::Label::new(Some(&format!(
        "KomaKit Desktop {} → {}",
        update::CURRENT,
        info.version
    )));
    title.set_xalign(0.0);
    title.add_css_class("title-2");
    title.add_css_class("kk-tnum");
    body.append(&title);

    let scrolled = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    let notes_widget = render_gfm(&info.release_notes);
    notes_widget.set_margin_top(4);
    notes_widget.set_margin_bottom(4);
    scrolled.set_child(Some(&notes_widget));
    body.append(&scrolled);

    let progress_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    progress_box.set_visible(false);
    let progress_bar = gtk4::ProgressBar::new();
    let status_label = gtk4::Label::new(None);
    status_label.set_xalign(0.0);
    status_label.set_wrap(true);
    status_label.add_css_class("dim-label");
    status_label.add_css_class("kk-tnum");
    progress_box.append(&progress_bar);
    progress_box.append(&status_label);
    body.append(&progress_box);

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    actions.set_halign(gtk4::Align::End);

    let close_btn = gtk4::Button::with_label("Later");
    let primary_btn = gtk4::Button::with_label("Update now");
    primary_btn.add_css_class("kk-cta");

    actions.append(&close_btn);
    actions.append(&primary_btn);
    body.append(&actions);

    toolbar.set_content(Some(&body));
    dialog.set_child(Some(&toolbar));

    let dialog_close = dialog.clone();
    close_btn.connect_clicked(move |_| {
        dialog_close.close();
    });

    let ready_to_restart = Rc::new(RefCell::new(false));
    let ctx_c = ctx.clone();
    let dialog_c = dialog.clone();
    primary_btn.clone().connect_clicked(move |btn| {
        if *ready_to_restart.borrow() {
            if let Err(err) = update::schedule_relaunch(&kind) {
                status_label.set_text(&format!("Couldn't schedule restart: {err}"));
                return;
            }
            if let Some(app) = ctx_c.window.application() {
                app.quit();
            }
            return;
        }

        btn.set_sensitive(false);
        btn.set_label("Updating…");
        close_btn.set_sensitive(false);
        progress_box.set_visible(true);
        status_label.set_text("Starting download…");
        progress_bar.set_fraction(0.0);

        let progress = Arc::new(Progress::new());
        let done_flag = Rc::new(RefCell::new(false));

        let timer_progress = Arc::clone(&progress);
        let timer_done = Rc::clone(&done_flag);
        let timer_bar = progress_bar.clone();
        let timer_label = status_label.clone();
        glib::timeout_add_local(Duration::from_millis(150), move || {
            if *timer_done.borrow() {
                return glib::ControlFlow::Break;
            }
            match timer_progress.fraction() {
                Some(f) => timer_bar.set_fraction(f),
                None => timer_bar.pulse(),
            }
            timer_label.set_text(&timer_progress.describe());
            glib::ControlFlow::Continue
        });

        let kind_bg = kind.clone();
        let info_bg = info.clone();
        let progress_bg = Arc::clone(&progress);
        let sidecar_bg = ctx_c.sidecar_client();
        let btn_done = btn.clone();
        let close_done = close_btn.clone();
        let bar_done = progress_bar.clone();
        let label_done = status_label.clone();
        let restart_flag = Rc::clone(&ready_to_restart);
        let done_flag_cb = Rc::clone(&done_flag);
        let ctx_done = ctx_c.clone();
        let kind_toast = kind.clone();
        let version = info.version.clone();
        let dialog_done = dialog_c.clone();

        spawn_bg(
            move || {
                update::apply_sync_with_swap_guard(&kind_bg, &info_bg, &progress_bg, |swap| {
                    sidecar_bg.with_stopped(swap)
                })
            },
            move |res| {
                *done_flag_cb.borrow_mut() = true;
                close_done.set_sensitive(true);
                match res {
                    Ok(()) => {
                        *restart_flag.borrow_mut() = true;
                        bar_done.set_fraction(1.0);
                        label_done.set_text("Update installed. Restart to finish.");
                        btn_done.set_label("Restart now");
                        btn_done.set_sensitive(true);
                        close_done.set_label("Close");

                        let toast = adw::Toast::builder()
                            .title(format!("Updated to {version}"))
                            .button_label("Restart")
                            .timeout(0)
                            .build();
                        let ctx_r = ctx_done.clone();
                        let kind_r = kind_toast.clone();
                        toast.connect_button_clicked(move |_| {
                            if update::schedule_relaunch(&kind_r).is_ok()
                                && let Some(app) = ctx_r.window.application()
                            {
                                app.quit();
                            }
                        });
                        ctx_done.toast_overlay.add_toast(toast);
                        let _ = &dialog_done;
                    }
                    Err(err) => {
                        label_done.set_text(&format!("Update failed: {err}"));
                        btn_done.set_label("Retry");
                        btn_done.set_sensitive(true);
                    }
                }
            },
        );
    });

    dialog.present(Some(&ctx.window));
}

/// Builds the "App Updates" preferences group for the Settings view.
#[must_use]
pub fn build_updates_group(ctx: &AppCtx) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("App Updates")
        .build();
    let kind = update::install_kind();
    let is_bundle = kind.is_installed();
    let can_check = is_bundle || update::has_url_override();

    let subtitle = if is_bundle {
        kind.label().to_owned()
    } else {
        format!("{} — updates are for installed builds", kind.label())
    };

    let version_row = adw::ActionRow::builder()
        .title(format!("KomaKit Desktop {}", update::CURRENT))
        .subtitle(subtitle)
        .build();
    version_row.add_css_class("kk-tnum");

    let check_btn = gtk4::Button::with_label("Check for updates");
    check_btn.add_css_class("kk-cta");
    check_btn.set_valign(gtk4::Align::Center);
    check_btn.set_sensitive(can_check);
    version_row.add_suffix(&check_btn);
    group.add(&version_row);

    let pending_info: Rc<RefCell<Option<UpdateInfo>>> = Rc::new(RefCell::new(None));
    {
        let ctx_c = ctx.clone();
        let row_c = version_row.clone();
        let kind_c = kind.clone();
        let pending_c = Rc::clone(&pending_info);
        check_btn.connect_clicked(move |btn| {
            if let Some(info) = pending_c.borrow().clone() {
                open_update_dialog(&ctx_c, kind_c.clone(), info);
                return;
            }

            btn.set_sensitive(false);
            row_c.set_subtitle("Checking for updates…");

            let kind_bg = kind_c.clone();
            let btn_done = btn.clone();
            let row_done = row_c.clone();
            let ctx_done = ctx_c.clone();
            let kind_open = kind_c.clone();
            let pending_done = Rc::clone(&pending_c);

            spawn_bg(
                move || update::check_sync(&kind_bg),
                move |res| {
                    btn_done.set_sensitive(true);
                    match res {
                        Ok(None) => {
                            *pending_done.borrow_mut() = None;
                            row_done.set_subtitle("Up to date");
                            btn_done.set_label("Check for updates");
                        }
                        Ok(Some(info)) => {
                            row_done.set_subtitle(&format!("Version {} available", info.version));
                            btn_done.set_label(&format!("Update to {}", info.version));
                            *pending_done.borrow_mut() = Some(info.clone());
                            open_update_dialog(&ctx_done, kind_open, info);
                        }
                        Err(err) => {
                            *pending_done.borrow_mut() = None;
                            row_done.set_subtitle(&format!("Couldn't check: {err}"));
                            btn_done.set_label("Check for updates");
                        }
                    }
                },
            );
        });
    }

    let auto_row = adw::SwitchRow::builder()
        .title("Check for updates at startup")
        .active(ctx.data.borrow().prefs.check_updates_on_start)
        .sensitive(is_bundle)
        .build();
    {
        let ctx_c = ctx.clone();
        auto_row.connect_active_notify(move |r| {
            ctx_c.data.borrow_mut().prefs.check_updates_on_start = r.is_active();
            ctx_c.persist();
        });
    }
    group.add(&auto_row);

    group
}
