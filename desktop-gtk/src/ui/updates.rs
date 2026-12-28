//! Library Updates view — checks library entries against loaded sources for new chapters.

use crate::app::{AppCtx, ReaderTarget};
use crate::model::{ChapterItem, MangaItem};
use crate::sidecar::MangaRef;
use crate::store;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;

pub struct UpdatesView {
    pub widget: gtk4::Box,
    pub trigger_check: Rc<dyn Fn(bool)>,
}

enum UpdateMsg {
    Checked {
        manga: Box<MangaItem>,
        chapters: Result<Vec<ChapterItem>, String>,
    },
    Done {
        total: usize,
        errors: usize,
    },
}

pub fn build_updates_view(ctx: &AppCtx) -> UpdatesView {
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

    let clear_btn = gtk4::Button::builder()
        .label("Clear")
        .css_classes(["flat"])
        .sensitive(!ctx.data.borrow().recent_updates.is_empty())
        .build();
    bar.append(&clear_btn);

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
        .title("No updates yet")
        .description("Click Check for Updates to fetch the latest chapters for your library.")
        .vexpand(true)
        .build();

    let stack = gtk4::Stack::new();
    stack.add_named(&scroll, Some("list"));
    stack.add_named(&empty, Some("empty"));
    root.append(&stack);

    let render_updates: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let list_c = list_box.clone();
        let stack_c = stack.clone();
        let clear_c = clear_btn.clone();
        Rc::new(move || {
            while let Some(c) = list_c.first_child() {
                list_c.remove(&c);
            }
            let entries = ctx_c.data.borrow().recent_updates.clone();
            let has_entries = !entries.is_empty();
            clear_c.set_sensitive(has_entries);
            if !has_entries {
                stack_c.set_visible_child_name("empty");
                return;
            }
            stack_c.set_visible_child_name("list");

            for entry in entries {
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&entry.manga_title))
                    .subtitle(glib::markup_escape_text(&format!(
                        "{} • {}",
                        entry.source_name, entry.chapter.name
                    )))
                    .activatable(true)
                    .build();

                let details_btn = gtk4::Button::with_label("Details");
                details_btn.add_css_class("flat");
                details_btn.set_valign(gtk4::Align::Center);
                {
                    let ctx_o = ctx_c.clone();
                    let manga_key = entry.manga_key.clone();
                    details_btn.connect_clicked(move |_| {
                        let found = ctx_o
                            .data
                            .borrow()
                            .library
                            .iter()
                            .find(|m| m.key() == manga_key)
                            .cloned();
                        if let Some(m) = found {
                            ctx_o.open_details(m);
                        } else {
                            ctx_o.toast("Manga is no longer in library");
                        }
                    });
                }
                row.add_suffix(&details_btn);

                let read_action = {
                    let ctx_r = ctx_c.clone();
                    let entry_r = entry.clone();
                    Rc::new(move || {
                        let manga = ctx_r
                            .data
                            .borrow()
                            .library
                            .iter()
                            .find(|m| m.key() == entry_r.manga_key)
                            .cloned();
                        let Some(manga) = manga else {
                            ctx_r.toast("Manga is no longer in library");
                            return;
                        };
                        let (chapters, chapter_index) =
                            match ctx_r.cache.load_details(&entry_r.manga_key) {
                                Some((_, cached_chs)) if !cached_chs.is_empty() => {
                                    if let Some(idx) =
                                        cached_chs.iter().position(|c| c.url == entry_r.chapter.url)
                                    {
                                        (cached_chs, idx)
                                    } else {
                                        (vec![entry_r.chapter.clone()], 0)
                                    }
                                }
                                _ => (vec![entry_r.chapter.clone()], 0),
                            };
                        let mode =
                            store::effective_reader_prefs(&ctx_r.data.borrow(), &entry_r.manga_key)
                                .0;
                        ctx_r.open_reader(ReaderTarget {
                            manga,
                            chapters,
                            chapter_index,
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
        })
    };

    render_updates();

    {
        let ctx_c = ctx.clone();
        let render = Rc::clone(&render_updates);
        let sum_c = summary_lbl.clone();
        clear_btn.connect_clicked(move |_| {
            ctx_c.data.borrow_mut().recent_updates.clear();
            ctx_c.persist();
            render();
            sum_c.set_text("Updates list cleared.");
        });
    }

    let running = Rc::new(Cell::new(false));
    let trigger_check: Rc<dyn Fn(bool)> = {
        let ctx_c = ctx.clone();
        let check_btn_c = check_btn.clone();
        let spinner_c = spinner.clone();
        let summary_c = summary_lbl.clone();
        let empty_c = empty.clone();
        let render_c = Rc::clone(&render_updates);
        let running_c = Rc::clone(&running);

        Rc::new(move |silent_if_empty: bool| {
            if running_c.get() {
                if !silent_if_empty {
                    ctx_c.toast("Update check already in progress");
                }
                return;
            }
            let library = ctx_c.data.borrow().library.clone();
            if library.is_empty() {
                if !silent_if_empty {
                    ctx_c.toast("Your library is empty");
                }
                return;
            }

            running_c.set(true);
            check_btn_c.set_sensitive(false);
            spinner_c.set_visible(true);
            spinner_c.start();
            let total = library.len();
            summary_c.set_text(&format!("Checking 0/{total} titles…"));

            let (tx, rx) = mpsc::channel::<UpdateMsg>();
            let sidecar = ctx_c.sidecar_client();
            thread::spawn(move || {
                let mut errors = 0usize;
                for manga in library {
                    let chapters = sidecar
                        .chapters(
                            &manga.package_name,
                            &manga.source_id,
                            MangaRef::from(&manga),
                        )
                        .map_err(|e| e.to_string());
                    if chapters.is_err() {
                        errors += 1;
                    }
                    if tx
                        .send(UpdateMsg::Checked {
                            manga: Box::new(manga),
                            chapters,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = tx.send(UpdateMsg::Done { total, errors });
            });

            let checked = Rc::new(Cell::new(0usize));
            let new_total = Rc::new(Cell::new(0usize));
            let btn_done = check_btn_c.clone();
            let sp_done = spinner_c.clone();
            let sum_done = summary_c.clone();
            let empty_done = empty_c.clone();
            let render_done = Rc::clone(&render_c);
            let run_done = Rc::clone(&running_c);
            let ctx_done = ctx_c.clone();

            glib::timeout_add_local(std::time::Duration::from_millis(24), move || {
                loop {
                    match rx.try_recv() {
                        Ok(UpdateMsg::Checked { manga, chapters }) => {
                            let manga = *manga;
                            let done = checked.get() + 1;
                            checked.set(done);
                            if let Ok(chs) = chapters {
                                ctx_done.cache.save_details(&manga, &chs);
                                let mut data = ctx_done.data.borrow_mut();
                                let new_chs =
                                    store::update_chapter_stats(&mut data, &manga.key(), &chs);
                                if !new_chs.is_empty() {
                                    store::record_recent_updates(&mut data, &manga, &new_chs);
                                    new_total.set(new_total.get() + new_chs.len());
                                }
                            }
                            sum_done.set_text(&format!("Checking {done}/{total} titles…"));
                        }
                        Ok(UpdateMsg::Done { total, errors }) => {
                            run_done.set(false);
                            btn_done.set_sensitive(true);
                            sp_done.stop();
                            sp_done.set_visible(false);

                            {
                                let mut data = ctx_done.data.borrow_mut();
                                data.prefs.last_library_update_ms = store::now_ms();
                            }
                            ctx_done.persist();
                            render_done();
                            ctx_done.refresh_library();

                            let found = new_total.get();
                            let msg = if errors == 0 {
                                format!("Checked {total} titles • {found} new chapters.")
                            } else {
                                format!(
                                    "Checked {total} titles • {found} new chapters ({errors} errors)."
                                )
                            };
                            sum_done.set_text(&msg);

                            if found > 0 {
                                ctx_done.toast(&format!(
                                    "Found {found} new chapter{} in library",
                                    if found == 1 { "" } else { "s" }
                                ));
                            } else if !silent_if_empty
                                && ctx_done.data.borrow().recent_updates.is_empty()
                            {
                                empty_done.set_description(Some("No new chapters found."));
                            }
                            return glib::ControlFlow::Break;
                        }
                        Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            run_done.set(false);
                            btn_done.set_sensitive(true);
                            sp_done.stop();
                            sp_done.set_visible(false);
                            return glib::ControlFlow::Break;
                        }
                    }
                }
            });
        })
    };

    {
        let trigger = Rc::clone(&trigger_check);
        check_btn.connect_clicked(move |_| trigger(false));
    }

    UpdatesView {
        widget: root,
        trigger_check,
    }
}
