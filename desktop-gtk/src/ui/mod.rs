use crate::app::AppCtx;
use gtk4::prelude::*;

pub mod app_updates;
pub mod browse;
pub mod browser_session;
pub mod cover_grid;
pub mod details;
pub mod downloads;
pub mod global_search;
pub mod history;
pub mod icons;
pub mod library;
#[allow(dead_code)]
pub mod markdown;
pub mod migrate;
pub mod plugin_overlay;
pub mod plugins;
pub mod reader;
pub mod settings;
pub mod stats;
pub mod updates;
mod webtoon;

/// A row of buttons that wraps onto further lines when its pane is too narrow for one.
fn wrap_row(buttons: &[&gtk4::Widget]) -> gtk4::FlowBox {
    let row = gtk4::FlowBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .column_spacing(8)
        .row_spacing(8)
        .min_children_per_line(1)
        .max_children_per_line(buttons.len() as u32)
        .halign(gtk4::Align::Start)
        .valign(gtk4::Align::Center)
        .css_classes(["wrap-row"])
        .build();
    for button in buttons {
        let cell = gtk4::FlowBoxChild::builder()
            .child(*button)
            .focusable(false)
            .build();
        row.insert(&cell, -1);
    }
    row
}

/// The "18+" tag for adult extensions.
pub fn adult_pill() -> gtk4::Label {
    let pill = gtk4::Label::new(Some("18+"));
    pill.add_css_class("badge-pill");
    pill.add_css_class("adult");
    pill.set_valign(gtk4::Align::Center);
    pill.set_tooltip_text(Some("Adult content"));
    pill
}

/// Shows `path` in the system's file manager.
pub fn open_folder(ctx: &AppCtx, path: &str) {
    let folder = gtk4::gio::File::for_path(path);
    let ctx_done = ctx.clone();
    gtk4::FileLauncher::new(Some(&folder)).launch(
        Some(&ctx.window),
        gtk4::gio::Cancellable::NONE,
        move |res| {
            if let Err(err) = res {
                ctx_done.toast(&format!("Couldn't open the folder: {err}"));
            }
        },
    );
}
