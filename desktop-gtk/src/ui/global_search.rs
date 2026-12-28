//! Dedicated top-level Global Search view across all loaded sources.

use crate::app::{AppCtx, Route, SourceLine, build_manga_card, plural};
use crate::model::{MangaItem, SourceInfo};
use crate::sidecar::challenge_of;
use crate::ui::browser_session;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};
use std::sync::mpsc;
use std::thread;

pub struct GlobalSearchView {
    pub widget: gtk4::Box,
    pub refresh: Rc<dyn Fn()>,
}

enum SourceSearchMsg {
    SourceDone {
        generation: u64,
        source_name: String,
        source_lang: String,
        result: anyhow::Result<Vec<MangaItem>>,
    },
    Finished {
        generation: u64,
        total: usize,
        hits: usize,
        errors: usize,
    },
}

pub fn build_global_search_view(ctx: &AppCtx) -> GlobalSearchView {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    root.set_vexpand(true);
    root.set_hexpand(true);

    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    bar.add_css_class("kk-surface");
    bar.set_margin_start(16);
    bar.set_margin_end(16);
    bar.set_margin_top(12);
    bar.set_margin_bottom(8);

    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Search across all loaded sources…"));
    search.set_width_chars(4);
    search.set_hexpand(true);
    bar.append(&search);

    let lang_dd = gtk4::DropDown::new(
        Some(gtk4::StringList::new(&["All languages"])),
        gtk4::Expression::NONE,
    );
    lang_dd.set_size_request(116, -1);
    bar.append(&lang_dd);

    let search_btn = gtk4::Button::builder()
        .label("Search")
        .css_classes(["kk-cta"])
        .build();
    bar.append(&search_btn);
    root.append(&bar);

    let progress_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    progress_row.set_margin_start(16);
    progress_row.set_margin_end(16);
    progress_row.set_margin_bottom(6);
    progress_row.set_visible(false);
    let spinner = gtk4::Spinner::new();
    let progress_lbl = gtk4::Label::new(None);
    progress_lbl.add_css_class("dim-label");
    progress_lbl.add_css_class("kk-tnum");
    progress_row.append(&spinner);
    progress_row.append(&progress_lbl);
    root.append(&progress_row);

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .build();
    let results_box = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
    results_box.set_margin_start(16);
    results_box.set_margin_end(16);
    results_box.set_margin_bottom(16);
    scroll.set_child(Some(&results_box));

    let prompt_empty = adw::StatusPage::builder()
        .icon_name("kk-search-symbolic")
        .title("Global Search")
        .description("Enter a title above to search every loaded source at once.")
        .vexpand(true)
        .build();

    let no_sources_empty = adw::StatusPage::builder()
        .icon_name("kk-extension-symbolic")
        .title("No sources loaded")
        .description("Load one or more extensions first to run a global search.")
        .vexpand(true)
        .build();
    let open_ext_btn = gtk4::Button::builder()
        .label("Open Extensions")
        .css_classes(["kk-cta"])
        .halign(gtk4::Align::Center)
        .build();
    let ctx_ext = ctx.clone();
    open_ext_btn.connect_clicked(move |_| ctx_ext.navigate(Route::Extensions));
    no_sources_empty.set_child(Some(&open_ext_btn));

    let stack = gtk4::Stack::new();
    stack.add_named(&scroll, Some("results"));
    stack.add_named(&prompt_empty, Some("prompt"));
    stack.add_named(&no_sources_empty, Some("no_sources"));
    root.append(&stack);

    let langs_rc: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let generation_rc = Rc::new(Cell::new(0_u64));
    type WeakSearchRunner = Weak<dyn Fn()>;
    let run_search_self: Rc<RefCell<Option<WeakSearchRunner>>> = Rc::new(RefCell::new(None));

    let run_search: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let search = search.clone();
        let lang_dd = lang_dd.clone();
        let langs_rc = Rc::clone(&langs_rc);
        let results_box = results_box.clone();
        let stack = stack.clone();
        let progress_row = progress_row.clone();
        let spinner = spinner.clone();
        let progress_lbl = progress_lbl.clone();
        let generation_rc = Rc::clone(&generation_rc);
        let run_search_self = Rc::clone(&run_search_self);

        Rc::new(move || {
            let query = search.text().trim().to_owned();
            if query.is_empty() {
                ctx_c.toast("Enter a search query");
                return;
            }

            let selected_lang = {
                let idx = lang_dd.selected() as usize;
                if idx == 0 {
                    None
                } else {
                    langs_rc.borrow().get(idx - 1).cloned()
                }
            };

            let disabled = ctx_c.data.borrow().disabled_sources.clone();
            let sources: Vec<(String, SourceInfo)> = ctx_c
                .extensions
                .borrow()
                .iter()
                .flat_map(|ext| {
                    ext.sources
                        .iter()
                        .filter(|s| {
                            !disabled.contains(&s.id)
                                && selected_lang.as_ref().is_none_or(|l| l == &s.lang)
                        })
                        .map(|s| (ext.package_name.clone(), s.clone()))
                })
                .collect();

            if sources.is_empty() {
                stack.set_visible_child_name("no_sources");
                return;
            }

            while let Some(c) = results_box.first_child() {
                results_box.remove(&c);
            }
            stack.set_visible_child_name("results");

            let gen_id = generation_rc.get().wrapping_add(1);
            generation_rc.set(gen_id);
            let total = sources.len();
            progress_row.set_visible(true);
            spinner.start();
            progress_lbl.set_text(&format!("Searching 0/{}…", plural(total, "source")));

            let (tx, rx) = mpsc::channel::<SourceSearchMsg>();
            let sidecar = ctx_c.sidecar_client();
            let q_bg = query.clone();
            thread::spawn(move || {
                let mut hits = 0usize;
                let mut errors = 0usize;
                for (pkg, src) in sources {
                    let result = sidecar
                        .search(&pkg, &src.id, &q_bg, 1)
                        .map(|mp| mp.mangas.into_iter().take(12).collect::<Vec<_>>());
                    match &result {
                        Ok(list) => hits += list.len(),
                        Err(_) => errors += 1,
                    }
                    if tx
                        .send(SourceSearchMsg::SourceDone {
                            generation: gen_id,
                            source_name: src.name,
                            source_lang: src.lang,
                            result,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = tx.send(SourceSearchMsg::Finished {
                    generation: gen_id,
                    total,
                    hits,
                    errors,
                });
            });

            let done_count = Rc::new(Cell::new(0usize));
            let gen_watch = Rc::clone(&generation_rc);
            let results_c = results_box.clone();
            let ctx_done = ctx_c.clone();
            let progress_row_c = progress_row.clone();
            let spinner_c = spinner.clone();
            let progress_lbl_c = progress_lbl.clone();
            let retry_weak = run_search_self.borrow().clone();

            glib::timeout_add_local(std::time::Duration::from_millis(24), move || {
                if gen_watch.get() != gen_id {
                    return glib::ControlFlow::Break;
                }
                loop {
                    match rx.try_recv() {
                        Ok(SourceSearchMsg::SourceDone {
                            generation,
                            source_name,
                            source_lang,
                            result,
                        }) => {
                            if generation != gen_id {
                                continue;
                            }
                            let done = done_count.get() + 1;
                            done_count.set(done);
                            progress_lbl_c.set_text(&format!(
                                "Searching {done}/{}…",
                                plural(total, "source")
                            ));
                            append_source_section(
                                &ctx_done,
                                &results_c,
                                &source_name,
                                &source_lang,
                                result,
                                &retry_weak,
                            );
                        }
                        Ok(SourceSearchMsg::Finished {
                            generation,
                            total,
                            hits,
                            errors,
                        }) => {
                            if generation != gen_id {
                                return glib::ControlFlow::Break;
                            }
                            spinner_c.stop();
                            progress_row_c.set_visible(false);
                            ctx_done.set_status(&format!(
                                "Global search: {} across {} ({})",
                                plural(hits, "hit"),
                                plural(total, "source"),
                                plural(errors, "error")
                            ));
                            return glib::ControlFlow::Break;
                        }
                        Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            spinner_c.stop();
                            progress_row_c.set_visible(false);
                            return glib::ControlFlow::Break;
                        }
                    }
                }
            });
        })
    };
    *run_search_self.borrow_mut() = Some(Rc::downgrade(&run_search));

    let refresh_fn: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let lang_dd = lang_dd.clone();
        let langs_rc = Rc::clone(&langs_rc);
        let stack = stack.clone();
        let no_sources_empty = no_sources_empty.clone();
        let search = search.clone();
        let run_search = Rc::clone(&run_search);

        Rc::new(move || {
            let mut lang_set = BTreeSet::new();
            let mut source_count = 0usize;
            let installed_count = ctx_c.extensions.borrow().len();
            let disabled = ctx_c.data.borrow().disabled_sources.clone();
            for ext in ctx_c.extensions.borrow().iter() {
                for src in &ext.sources {
                    if disabled.contains(&src.id) {
                        continue;
                    }
                    source_count += 1;
                    lang_set.insert(src.lang.clone());
                }
            }
            if source_count == 0 {
                let desc = if installed_count > 0 {
                    "Trust and load your installed extensions once so they auto-load on every startup."
                } else {
                    "Install and trust one or more extensions first to run a global search."
                };
                no_sources_empty.set_description(Some(desc));
            }
            let langs: Vec<String> = lang_set.into_iter().collect();
            let mut labels = vec!["All languages".to_owned()];
            labels.extend(langs.iter().map(|l| l.to_uppercase()));
            let str_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            lang_dd.set_model(Some(&gtk4::StringList::new(&str_refs)));
            *langs_rc.borrow_mut() = langs;

            let pending = ctx_c.pending_global_query.borrow_mut().take();
            if let Some(q) = pending {
                search.set_text(&q);
                if source_count > 0 {
                    run_search();
                } else {
                    stack.set_visible_child_name("no_sources");
                }
            } else if source_count == 0 {
                stack.set_visible_child_name("no_sources");
            } else if stack.visible_child_name().as_deref() == Some("no_sources") {
                stack.set_visible_child_name("prompt");
            }
        })
    };

    {
        let r = Rc::clone(&run_search);
        search_btn.connect_clicked(move |_| r());
    }
    {
        let r = Rc::clone(&run_search);
        search.connect_activate(move |_| r());
    }

    refresh_fn();
    GlobalSearchView {
        widget: root,
        refresh: refresh_fn,
    }
}

fn append_source_section(
    ctx: &AppCtx,
    container: &gtk4::Box,
    source_name: &str,
    source_lang: &str,
    result: anyhow::Result<Vec<MangaItem>>,
    retry: &Option<Weak<dyn Fn()>>,
) {
    let section = gtk4::Box::new(gtk4::Orientation::Vertical, 6);

    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let title = gtk4::Label::new(Some(&format!(
        "{source_name} [{}]",
        source_lang.to_uppercase()
    )));
    title.add_css_class("heading");
    title.set_xalign(0.0);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    header.append(&title);

    match result {
        Ok(items) if items.is_empty() => {
            let empty_lbl = gtk4::Label::new(Some("No results"));
            empty_lbl.add_css_class("dim-label");
            empty_lbl.add_css_class("caption");
            header.append(&empty_lbl);
            section.append(&header);
        }
        Ok(items) => {
            let count_lbl = gtk4::Label::new(Some(&plural(items.len(), "hit")));
            count_lbl.add_css_class("kk-tag");
            count_lbl.add_css_class("kk-tnum");
            header.append(&count_lbl);
            section.append(&header);

            let row_scroll = gtk4::ScrolledWindow::builder()
                .hscrollbar_policy(gtk4::PolicyType::Automatic)
                .vscrollbar_policy(gtk4::PolicyType::Never)
                .build();
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            row.set_margin_bottom(4);
            for manga in &items {
                row.append(&build_manga_card(ctx, manga, SourceLine::Hidden));
            }
            row_scroll.set_child(Some(&row));
            section.append(&row_scroll);
        }
        Err(err) => {
            if let Some(challenge) = challenge_of(&err).cloned() {
                section.append(&header);

                let err_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let msg = err.to_string();
                let err_lbl = gtk4::Label::new(Some(&msg));
                err_lbl.add_css_class("error");
                err_lbl.add_css_class("caption");
                err_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                err_lbl.set_xalign(0.0);
                err_lbl.set_valign(gtk4::Align::Center);
                err_lbl.set_tooltip_text(Some(&msg));
                err_row.append(&err_lbl);

                let solve_btn = gtk4::Button::builder()
                    .label("Solve in browser")
                    .css_classes(["kk-cta"])
                    .valign(gtk4::Align::Center)
                    .build();
                let ctx_btn = ctx.clone();
                let retry_c = retry.clone();
                solve_btn.connect_clicked(move |_| {
                    let retry_done = retry_c.clone();
                    browser_session::solve(&ctx_btn, challenge.clone(), move || {
                        if let Some(run) = retry_done.as_ref().and_then(Weak::upgrade) {
                            run();
                        }
                    });
                });
                err_row.append(&solve_btn);
                section.append(&err_row);
            } else {
                let err_lbl = gtk4::Label::new(Some(&format!("Error: {err}")));
                err_lbl.add_css_class("error");
                err_lbl.add_css_class("caption");
                err_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                err_lbl.set_hexpand(true);
                err_lbl.set_xalign(0.0);
                header.append(&err_lbl);
                section.append(&header);
            }
        }
    }

    container.append(&section);
}
