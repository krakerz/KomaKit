//! Reading History view backed by persisted `ReadingProgress` entries.

use crate::app::{AppCtx, ReaderTarget, RefreshSlot, relative_time};
use crate::model::{ChapterItem, ReadingProgress};
use crate::store::resume_page;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

pub struct HistoryView {
    pub widget: gtk4::Box,
    pub refresh: Rc<dyn Fn()>,
}

pub fn build_history_view(ctx: &AppCtx) -> HistoryView {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    root.set_vexpand(true);
    root.set_hexpand(true);

    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    bar.set_margin_start(16);
    bar.set_margin_end(16);
    bar.set_margin_top(12);
    bar.set_margin_bottom(8);

    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Filter history…"));
    search.set_width_chars(10);
    search.set_hexpand(true);
    bar.append(&search);

    let clear_btn = gtk4::Button::builder()
        .label("Clear History")
        .css_classes(["destructive-action"])
        .build();
    bar.append(&clear_btn);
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
        .icon_name("kk-history-symbolic")
        .title("No reading history")
        .description("Chapters you open in the reader will appear here.")
        .vexpand(true)
        .build();

    let stack = gtk4::Stack::new();
    stack.add_named(&scroll, Some("list"));
    stack.add_named(&empty, Some("empty"));
    root.append(&stack);

    let query_rc = Rc::new(RefCell::new(String::new()));
    let refresh_slot: RefreshSlot = Rc::new(RefCell::new(None));

    let refresh_fn: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let list_box = list_box.clone();
        let stack = stack.clone();
        let empty = empty.clone();
        let query_rc = Rc::clone(&query_rc);
        let self_slot = Rc::clone(&refresh_slot);

        Rc::new(move || {
            while let Some(c) = list_box.first_child() {
                list_box.remove(&c);
            }
            let q = query_rc.borrow().to_lowercase();
            let data = ctx_c.data.borrow();
            let mut entries: Vec<(String, ReadingProgress)> = data
                .progress
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let lib_map: std::collections::HashMap<_, _> =
                data.library.iter().map(|m| (m.key(), m.clone())).collect();
            drop(data);

            entries.sort_by_key(|(_, p)| std::cmp::Reverse(p.updated_at_ms));
            entries.retain(|(_, p)| {
                if q.is_empty() {
                    return true;
                }
                let title_match = lib_map
                    .get(&p.manga_key)
                    .is_some_and(|m| m.title.to_lowercase().contains(&q));
                title_match || p.chapter_name.to_lowercase().contains(&q)
            });

            if entries.is_empty() {
                if q.is_empty() {
                    empty.set_title("No reading history");
                    empty
                        .set_description(Some("Chapters you open in the reader will appear here."));
                } else {
                    empty.set_title("No matching history");
                    empty.set_description(Some("Try a different search term."));
                }
                stack.set_visible_child_name("empty");
                return;
            }
            stack.set_visible_child_name("list");

            for (key, prog) in entries {
                let manga_opt = lib_map
                    .get(&prog.manga_key)
                    .cloned()
                    .or_else(|| prog.manga_snapshot.clone());
                let title = manga_opt
                    .as_ref()
                    .map(|m| m.title.clone())
                    .unwrap_or_else(|| {
                        prog.manga_key
                            .split('|')
                            .nth(2)
                            .unwrap_or(&prog.manga_key)
                            .to_owned()
                    });
                let base_sub = if prog.completed {
                    format!(
                        "{} • Completed ({} pages)",
                        prog.chapter_name, prog.page_count
                    )
                } else {
                    format!(
                        "{} • Page {} / {}",
                        prog.chapter_name,
                        prog.page_index + 1,
                        prog.page_count
                    )
                };
                let ago = relative_time(prog.updated_at_ms);
                let subtitle = if ago.is_empty() {
                    base_sub
                } else {
                    format!("{base_sub} • {ago}")
                };

                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&title))
                    .subtitle(glib::markup_escape_text(&subtitle))
                    .activatable(manga_opt.is_some())
                    .build();

                if let Some(manga) = manga_opt {
                    let open_action = {
                        let ctx_r = ctx_c.clone();
                        let prog_c = prog.clone();
                        let manga_c = manga.clone();
                        Rc::new(move || {
                            let initial_page = resume_page(
                                &ctx_r.data.borrow(),
                                &prog_c.manga_key,
                                &prog_c.chapter_url,
                            );
                            let ch = ChapterItem {
                                url: prog_c.chapter_url.clone(),
                                name: prog_c.chapter_name.clone(),
                                date_upload: 0,
                                chapter_number: 0.0,
                                scanlator: None,
                                memo: prog_c.chapter_memo.clone(),
                            };
                            let mode = crate::store::effective_reader_prefs(
                                &ctx_r.data.borrow(),
                                &manga_c.key(),
                            )
                            .0;
                            ctx_r.open_reader(ReaderTarget {
                                manga: manga_c.clone(),
                                chapters: vec![ch],
                                chapter_index: 0,
                                initial_page,
                                mode,
                            });
                        })
                    };

                    {
                        let act = Rc::clone(&open_action);
                        row.connect_activated(move |_| act());
                    }

                    let read_btn = gtk4::Button::builder()
                        .label(if prog.completed {
                            "Re-read"
                        } else {
                            "Continue"
                        })
                        .valign(gtk4::Align::Center)
                        .css_classes(["suggested-action"])
                        .build();
                    {
                        let act = Rc::clone(&open_action);
                        read_btn.connect_clicked(move |_| act());
                    }
                    row.add_suffix(&read_btn);
                }

                let del_btn = gtk4::Button::from_icon_name("kk-delete-symbolic");
                del_btn.add_css_class("flat");
                del_btn.set_valign(gtk4::Align::Center);
                let ctx_d = ctx_c.clone();
                let self_d = Rc::clone(&self_slot);
                del_btn.connect_clicked(move |_| {
                    ctx_d.data.borrow_mut().progress.remove(&key);
                    ctx_d.persist();
                    if let Some(f) = self_d.borrow().as_ref() {
                        f();
                    }
                });
                row.add_suffix(&del_btn);

                list_box.append(&row);
            }
        })
    };
    *refresh_slot.borrow_mut() = Some(Rc::clone(&refresh_fn));

    {
        let q_rc = Rc::clone(&query_rc);
        let r = Rc::clone(&refresh_fn);
        search.connect_search_changed(move |entry| {
            *q_rc.borrow_mut() = entry.text().to_string();
            r();
        });
    }
    {
        let ctx_c = ctx.clone();
        let r = Rc::clone(&refresh_fn);
        clear_btn.connect_clicked(move |_| {
            let dlg = adw::AlertDialog::builder()
                .heading("Clear Reading History?")
                .body("This removes all saved chapter reading progress.")
                .build();
            dlg.add_response("cancel", "Cancel");
            dlg.add_response("clear", "Clear");
            dlg.set_response_appearance("clear", adw::ResponseAppearance::Destructive);
            let ctx_d = ctx_c.clone();
            let r_d = Rc::clone(&r);
            dlg.connect_response(None, move |_, resp| {
                if resp == "clear" {
                    ctx_d.data.borrow_mut().progress.clear();
                    ctx_d.persist();
                    r_d();
                }
            });
            dlg.present(Some(&ctx_c.window));
        });
    }

    refresh_fn();
    HistoryView {
        widget: root,
        refresh: refresh_fn,
    }
}
