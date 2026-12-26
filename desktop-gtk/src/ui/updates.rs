//! Library Updates view — checks library entries against loaded sources for recent chapters.

use crate::app::{AppCtx, ReaderTarget};
use crate::model::{ChapterItem, MangaItem};
use crate::sidecar::MangaRef;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;

enum UpdateMsg {
    Checked {
        manga: Box<MangaItem>,
        latest: Result<Option<ChapterItem>, String>,
    },
    Done {
        total: usize,
        errors: usize,
    },
}

pub fn build_updates_view(ctx: &AppCtx) -> gtk4::Box {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    root.set_vexpand(true);
    root.set_hexpand(true);

    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    bar.set_margin_start(16);
    bar.set_margin_end(16);
    bar.set_margin_top(12);
    bar.set_margin_bottom(8);

    let summary_lbl = gtk4::Label::new(Some("Check your library for the latest chapters."));
    summary_lbl.set_xalign(0.0);
    summary_lbl.set_hexpand(true);
    summary_lbl.set_wrap(true);
    summary_lbl.add_css_class("dim-label");
    bar.append(&summary_lbl);

    let spinner = gtk4::Spinner::new();
    spinner.set_visible(false);
    bar.append(&spinner);

    let check_btn = gtk4::Button::builder()
        .label("Check for Updates")
        .css_classes(["suggested-action"])
        .build();
    bar.append(&check_btn);
    root.append(&bar);

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .build();
    let list_box = gtk4::ListBox::new();
    list_box.add_css_class("boxed-list");
    list_box.set_selection_mode(gtk4::SelectionMode::None);
    list_box.set_margin_start(16);
    list_box.set_margin_end(16);
    list_box.set_margin_bottom(16);
    list_box.set_valign(gtk4::Align::Start);
    scroll.set_child(Some(&list_box));

    let empty = adw::StatusPage::builder()
        .icon_name("kk-refresh-symbolic")
        .title("No updates checked yet")
        .description("Click Check for Updates to fetch the latest chapter for each library entry.")
        .vexpand(true)
        .build();

    let stack = gtk4::Stack::new();
    stack.add_named(&scroll, Some("list"));
    stack.add_named(&empty, Some("empty"));
    stack.set_visible_child_name("empty");
    root.append(&stack);

    let ctx_c = ctx.clone();
    check_btn.connect_clicked(move |btn| {
        let library = ctx_c.data.borrow().library.clone();
        if library.is_empty() {
            ctx_c.toast("Your library is empty");
            return;
        }
        while let Some(c) = list_box.first_child() {
            list_box.remove(&c);
        }
        stack.set_visible_child_name("list");
        btn.set_sensitive(false);
        spinner.set_visible(true);
        spinner.start();
        let total = library.len();
        summary_lbl.set_text(&format!("Checking 0/{total} titles…"));

        let (tx, rx) = mpsc::channel::<UpdateMsg>();
        let sidecar = ctx_c.sidecar_client();
        thread::spawn(move || {
            let mut errors = 0usize;
            for manga in library {
                let latest = sidecar
                    .chapters(
                        &manga.package_name,
                        &manga.source_id,
                        MangaRef::from(&manga),
                    )
                    .map(|chs| chs.into_iter().next())
                    .map_err(|e| e.to_string());
                if latest.is_err() {
                    errors += 1;
                }
                if tx
                    .send(UpdateMsg::Checked {
                        manga: Box::new(manga),
                        latest,
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = tx.send(UpdateMsg::Done { total, errors });
        });

        let checked = Rc::new(std::cell::Cell::new(0usize));
        let btn_c = btn.clone();
        let sp_c = spinner.clone();
        let sum_c = summary_lbl.clone();
        let list_c = list_box.clone();
        let ctx_done = ctx_c.clone();

        glib::timeout_add_local(std::time::Duration::from_millis(24), move || {
            loop {
                match rx.try_recv() {
                    Ok(UpdateMsg::Checked { manga, latest }) => {
                        let manga = *manga;
                        let done = checked.get() + 1;
                        checked.set(done);
                        sum_c.set_text(&format!("Checking {done}/{total} titles…"));
                        match latest {
                            Ok(Some(ch)) => {
                                let row = adw::ActionRow::builder()
                                    .title(glib::markup_escape_text(&manga.title))
                                    .subtitle(glib::markup_escape_text(&format!(
                                        "{} • {}",
                                        manga.source_name, ch.name
                                    )))
                                    .activatable(true)
                                    .build();
                                let open_btn = gtk4::Button::with_label("Details");
                                open_btn.add_css_class("flat");
                                open_btn.set_valign(gtk4::Align::Center);
                                let ctx_o = ctx_done.clone();
                                let m_o = manga.clone();
                                open_btn.connect_clicked(move |_| ctx_o.open_details(m_o.clone()));
                                row.add_suffix(&open_btn);

                                let read_action = {
                                    let ctx_r = ctx_done.clone();
                                    let m_r = manga.clone();
                                    let ch_r = ch.clone();
                                    Rc::new(move || {
                                        let mode = ctx_r.data.borrow().prefs.reader_mode;
                                        ctx_r.open_reader(ReaderTarget {
                                            manga: m_r.clone(),
                                            chapters: vec![ch_r.clone()],
                                            chapter_index: 0,
                                            initial_page: 0,
                                            mode,
                                        });
                                    })
                                };
                                {
                                    let act = Rc::clone(&read_action);
                                    row.connect_activated(move |_| act());
                                }
                                let read_btn = gtk4::Button::builder()
                                    .label("Read")
                                    .css_classes(["suggested-action"])
                                    .valign(gtk4::Align::Center)
                                    .build();
                                {
                                    let act = Rc::clone(&read_action);
                                    read_btn.connect_clicked(move |_| act());
                                }
                                row.add_suffix(&read_btn);
                                list_c.append(&row);
                            }
                            Ok(None) => {}
                            Err(err) => {
                                let row = adw::ActionRow::builder()
                                    .title(glib::markup_escape_text(&manga.title))
                                    .subtitle(glib::markup_escape_text(&format!("Error: {err}")))
                                    .build();
                                row.add_css_class("error");
                                list_c.append(&row);
                            }
                        }
                    }
                    Ok(UpdateMsg::Done { total, errors }) => {
                        btn_c.set_sensitive(true);
                        sp_c.stop();
                        sp_c.set_visible(false);
                        sum_c.set_text(&format!("Checked {total} titles ({errors} errors)."));
                        return glib::ControlFlow::Break;
                    }
                    Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        btn_c.set_sensitive(true);
                        sp_c.stop();
                        sp_c.set_visible(false);
                        return glib::ControlFlow::Break;
                    }
                }
            }
        });
    });

    root
}
