//! Source migration dialog — search other sources and transfer library state.

use crate::app::AppCtx;
use crate::model::{AppStateData, ChapterItem, MangaItem, ReadingProgress};
use crate::sidecar::MangaRef;
use crate::store;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;

const CHAPTER_NUM_EPS: f64 = 1e-4;

type ChosenTarget = (MangaItem, Vec<ChapterItem>);

enum SearchMsg {
    SourceHits {
        generation: u64,
        source_lang: String,
        mangas: Vec<MangaItem>,
    },
    Done {
        generation: u64,
    },
}

struct TransferPreview {
    categories: usize,
    read: usize,
    bookmarks: usize,
}

fn preview_transfer(
    data: &AppStateData,
    old_manga_key: &str,
    old_chapters: &[ChapterItem],
    new_chapters: &[ChapterItem],
) -> TransferPreview {
    let categories = data
        .library
        .iter()
        .find(|m| m.key() == old_manga_key)
        .map_or(0, |m| m.category_ids.len());

    let read_nums: Vec<f64> = old_chapters
        .iter()
        .filter(|ch| ch.chapter_number >= 0.0)
        .filter(|ch| {
            data.progress
                .get(&ReadingProgress::key(old_manga_key, &ch.url))
                .is_some_and(|p| p.completed)
        })
        .map(|ch| ch.chapter_number)
        .collect();
    let max_read_num = read_nums.iter().copied().reduce(f64::max);

    let read = new_chapters
        .iter()
        .filter(|ch| ch.chapter_number >= 0.0)
        .filter(|ch| {
            let exact = read_nums
                .iter()
                .any(|old_num| (ch.chapter_number - old_num).abs() < CHAPTER_NUM_EPS);
            let below_max =
                max_read_num.is_some_and(|max| ch.chapter_number <= max + CHAPTER_NUM_EPS);
            exact || below_max
        })
        .count();

    let bookmark_nums: Vec<f64> = old_chapters
        .iter()
        .filter(|ch| ch.chapter_number >= 0.0)
        .filter(|ch| store::is_chapter_bookmarked(data, old_manga_key, &ch.url))
        .map(|ch| ch.chapter_number)
        .collect();

    let bookmarks = new_chapters
        .iter()
        .filter(|ch| ch.chapter_number >= 0.0)
        .filter(|ch| {
            bookmark_nums
                .iter()
                .any(|old_num| (ch.chapter_number - old_num).abs() < CHAPTER_NUM_EPS)
        })
        .count();

    TransferPreview {
        categories,
        read,
        bookmarks,
    }
}

pub fn open_migrate_dialog(ctx: &AppCtx, old_manga: MangaItem, old_chapters: Vec<ChapterItem>) {
    let dialog = adw::Dialog::builder()
        .title("Migrate Source")
        .content_width(680)
        .content_height(600)
        .build();

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let stack = gtk4::Stack::new();
    stack.set_vexpand(true);
    stack.set_hexpand(true);

    // --- Page 1: Search ---
    let search_page = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    search_page.set_margin_start(16);
    search_page.set_margin_end(16);
    search_page.set_margin_top(12);
    search_page.set_margin_bottom(16);

    let top_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    top_bar.add_css_class("kk-surface");
    let search_entry = gtk4::SearchEntry::builder()
        .hexpand(true)
        .text(&old_manga.title)
        .placeholder_text("Search other sources…")
        .build();
    let search_btn = gtk4::Button::builder()
        .label("Search")
        .css_classes(["kk-cta"])
        .build();
    let search_spinner = gtk4::Spinner::new();
    search_spinner.set_visible(false);
    top_bar.append(&search_entry);
    top_bar.append(&search_btn);
    top_bar.append(&search_spinner);
    search_page.append(&top_bar);

    let status_lbl = gtk4::Label::new(None);
    status_lbl.set_xalign(0.0);
    status_lbl.add_css_class("dim-label");
    status_lbl.add_css_class("kk-tnum");
    search_page.append(&status_lbl);

    let results_stack = gtk4::Stack::new();
    results_stack.set_vexpand(true);

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .build();
    let list_box = gtk4::ListBox::new();
    list_box.add_css_class("kk-flat-list");
    list_box.set_selection_mode(gtk4::SelectionMode::None);
    list_box.set_valign(gtk4::Align::Start);
    scroll.set_child(Some(&list_box));

    let empty_status = adw::StatusPage::builder()
        .icon_name("kk-search-symbolic")
        .title("No candidates found")
        .description("Try a shorter title or load more extensions.")
        .vexpand(true)
        .build();

    results_stack.add_named(&scroll, Some("list"));
    results_stack.add_named(&empty_status, Some("empty"));
    results_stack.set_visible_child_name("list");
    search_page.append(&results_stack);

    // --- Page 2: Preview ---
    let preview_page = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    preview_page.set_margin_start(16);
    preview_page.set_margin_end(16);
    preview_page.set_margin_top(12);
    preview_page.set_margin_bottom(16);

    let preview_stack = gtk4::Stack::new();
    preview_stack.set_vexpand(true);

    let loading_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .halign(gtk4::Align::Center)
        .valign(gtk4::Align::Center)
        .build();
    let preview_spinner = gtk4::Spinner::new();
    preview_spinner.set_size_request(32, 32);
    let loading_lbl = gtk4::Label::new(Some("Loading target chapters…"));
    loading_lbl.add_css_class("dim-label");
    loading_box.append(&preview_spinner);
    loading_box.append(&loading_lbl);

    let ready_box = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    let preview_group = adw::PreferencesGroup::builder()
        .title("Migration Summary")
        .build();
    let from_row = adw::ActionRow::builder()
        .title("From")
        .subtitle(glib::markup_escape_text(&format!(
            "{} ({} chapters)",
            old_manga.source_name,
            old_chapters.len()
        )))
        .build();
    let to_row = adw::ActionRow::builder().title("To").build();
    let transfer_row = adw::ActionRow::builder().title("Transfer").build();
    preview_group.add(&from_row);
    preview_group.add(&to_row);
    preview_group.add(&transfer_row);
    ready_box.append(&preview_group);

    let keep_old_check = gtk4::CheckButton::builder()
        .label("Keep old entry in library")
        .active(false)
        .build();
    ready_box.append(&keep_old_check);

    let error_status = adw::StatusPage::builder()
        .icon_name("kk-error-symbolic")
        .title("Failed to load chapters")
        .vexpand(true)
        .build();

    preview_stack.add_named(&loading_box, Some("loading"));
    preview_stack.add_named(&ready_box, Some("ready"));
    preview_stack.add_named(&error_status, Some("error"));
    preview_page.append(&preview_stack);

    let btn_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    btn_bar.set_halign(gtk4::Align::End);
    let back_btn = gtk4::Button::with_label("Back");
    let migrate_btn = gtk4::Button::builder()
        .label("Migrate")
        .css_classes(["kk-cta"])
        .sensitive(false)
        .build();
    btn_bar.append(&back_btn);
    btn_bar.append(&migrate_btn);
    preview_page.append(&btn_bar);

    stack.add_named(&search_page, Some("search"));
    stack.add_named(&preview_page, Some("preview"));
    stack.set_visible_child_name("search");
    toolbar.set_content(Some(&stack));
    dialog.set_child(Some(&toolbar));

    let chosen_state: Rc<RefCell<Option<ChosenTarget>>> = Rc::new(RefCell::new(None));
    let preview_gen = Rc::new(Cell::new(0u64));

    let open_preview: Rc<dyn Fn(MangaItem)> = {
        let ctx_c = ctx.clone();
        let stack_c = stack.clone();
        let p_stack = preview_stack.clone();
        let p_spin = preview_spinner.clone();
        let to_row_c = to_row.clone();
        let transfer_row_c = transfer_row.clone();
        let err_c = error_status.clone();
        let mig_btn_c = migrate_btn.clone();
        let chosen_c = Rc::clone(&chosen_state);
        let pgen_c = Rc::clone(&preview_gen);
        let old_key = old_manga.key();
        let old_chs = old_chapters.clone();

        Rc::new(move |target: MangaItem| {
            let gen_id = pgen_c.get().wrapping_add(1);
            pgen_c.set(gen_id);
            *chosen_c.borrow_mut() = None;
            mig_btn_c.set_sensitive(false);
            p_spin.start();
            p_stack.set_visible_child_name("loading");
            stack_c.set_visible_child_name("preview");

            let (tx, rx) = mpsc::channel();
            let sidecar = ctx_c.sidecar_client();
            let target_bg = target.clone();
            thread::spawn(move || {
                let res = sidecar
                    .chapters(
                        &target_bg.package_name,
                        &target_bg.source_id,
                        MangaRef::from(&target_bg),
                    )
                    .map_err(|e| e.to_string());
                let _ = tx.send(res);
            });

            let pgen_watch = Rc::clone(&pgen_c);
            let p_stack_d = p_stack.clone();
            let p_spin_d = p_spin.clone();
            let to_row_d = to_row_c.clone();
            let transfer_row_d = transfer_row_c.clone();
            let err_d = err_c.clone();
            let mig_btn_d = mig_btn_c.clone();
            let chosen_d = Rc::clone(&chosen_c);
            let ctx_d = ctx_c.clone();
            let old_key_d = old_key.clone();
            let old_chs_d = old_chs.clone();

            glib::timeout_add_local(std::time::Duration::from_millis(24), move || {
                if pgen_watch.get() != gen_id {
                    return glib::ControlFlow::Break;
                }
                match rx.try_recv() {
                    Ok(Ok(target_chs)) => {
                        p_spin_d.stop();
                        let pv = preview_transfer(
                            &ctx_d.data.borrow(),
                            &old_key_d,
                            &old_chs_d,
                            &target_chs,
                        );
                        to_row_d.set_subtitle(&glib::markup_escape_text(&format!(
                            "{} — {} ({} chapters)",
                            target.source_name,
                            target.title,
                            target_chs.len()
                        )));
                        transfer_row_d.set_subtitle(&glib::markup_escape_text(&format!(
                            "{} categories, {} read chapters, {} bookmarks",
                            pv.categories, pv.read, pv.bookmarks
                        )));
                        *chosen_d.borrow_mut() = Some((target.clone(), target_chs));
                        mig_btn_d.set_sensitive(true);
                        p_stack_d.set_visible_child_name("ready");
                        glib::ControlFlow::Break
                    }
                    Ok(Err(err)) => {
                        p_spin_d.stop();
                        err_d.set_description(Some(&err));
                        p_stack_d.set_visible_child_name("error");
                        glib::ControlFlow::Break
                    }
                    Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        p_spin_d.stop();
                        err_d.set_description(Some("Worker disconnected."));
                        p_stack_d.set_visible_child_name("error");
                        glib::ControlFlow::Break
                    }
                }
            });
        })
    };

    {
        let stack_c = stack.clone();
        let pgen_c = Rc::clone(&preview_gen);
        back_btn.connect_clicked(move |_| {
            pgen_c.set(pgen_c.get().wrapping_add(1));
            stack_c.set_visible_child_name("search");
        });
    }

    {
        let ctx_c = ctx.clone();
        let dlg_c = dialog.clone();
        let keep_c = keep_old_check.clone();
        let chosen_c = Rc::clone(&chosen_state);
        let old_key = old_manga.key();
        let old_chs = old_chapters;
        migrate_btn.connect_clicked(move |_| {
            let Some((target, target_chs)) = chosen_c.borrow().clone() else {
                return;
            };
            let keep_old = keep_c.is_active();
            let summary = store::migrate_library_manga(
                &mut ctx_c.data.borrow_mut(),
                &old_key,
                &old_chs,
                target.clone(),
                &target_chs,
                keep_old,
            );
            ctx_c.cache.save_details(&target, &target_chs);
            ctx_c.persist();
            ctx_c.refresh_library();
            ctx_c.refresh_history();
            dlg_c.close();
            ctx_c.toast(&format!(
                "Migrated to {} ({} read, {} bookmarks transferred)",
                target.source_name, summary.transferred_read, summary.transferred_bookmarks
            ));
            ctx_c.open_details(target);
        });
    }

    let search_gen = Rc::new(Cell::new(0u64));
    let run_search: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let entry_c = search_entry.clone();
        let spin_c = search_spinner.clone();
        let status_c = status_lbl.clone();
        let list_c = list_box.clone();
        let rstack_c = results_stack.clone();
        let empty_c = empty_status.clone();
        let open_pv = Rc::clone(&open_preview);
        let gen_rc = Rc::clone(&search_gen);
        let old_pkg = old_manga.package_name.clone();
        let old_src_id = old_manga.source_id.clone();

        Rc::new(move || {
            let query = entry_c.text().trim().to_owned();
            if query.is_empty() {
                status_c.set_text("Enter a title to search.");
                return;
            }
            let disabled = ctx_c.data.borrow().disabled_sources.clone();
            let sources: Vec<(String, String, String)> = ctx_c
                .extensions
                .borrow()
                .iter()
                .flat_map(|ext| {
                    ext.sources
                        .iter()
                        .filter(|s| {
                            !disabled.contains(&s.id)
                                && !(ext.package_name == old_pkg && s.id == old_src_id)
                        })
                        .map(|s| (ext.package_name.clone(), s.id.clone(), s.lang.clone()))
                        .collect::<Vec<_>>()
                })
                .collect();

            while let Some(c) = list_c.first_child() {
                list_c.remove(&c);
            }

            if sources.is_empty() {
                status_c.set_text("");
                empty_c.set_title("No other sources loaded");
                empty_c
                    .set_description(Some("Load another extension source to migrate this manga."));
                rstack_c.set_visible_child_name("empty");
                return;
            }

            let gen_id = gen_rc.get().wrapping_add(1);
            gen_rc.set(gen_id);
            let total = sources.len();
            spin_c.set_visible(true);
            spin_c.start();
            status_c.set_text(&format!("Searching 0/{total} sources…"));
            rstack_c.set_visible_child_name("list");

            let (tx, rx) = mpsc::channel::<SearchMsg>();
            let sidecar = ctx_c.sidecar_client();
            let q_bg = query.clone();
            thread::spawn(move || {
                for (pkg, src_id, lang) in sources {
                    let mangas = sidecar
                        .search(&pkg, &src_id, &q_bg, 1)
                        .map(|mp| mp.mangas.into_iter().take(6).collect())
                        .unwrap_or_default();
                    if tx
                        .send(SearchMsg::SourceHits {
                            generation: gen_id,
                            source_lang: lang,
                            mangas,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = tx.send(SearchMsg::Done { generation: gen_id });
            });

            let done = Rc::new(Cell::new(0usize));
            let hits = Rc::new(Cell::new(0usize));
            let gen_watch = Rc::clone(&gen_rc);
            let spin_d = spin_c.clone();
            let status_d = status_c.clone();
            let list_d = list_c.clone();
            let rstack_d = rstack_c.clone();
            let empty_d = empty_c.clone();
            let open_pv_d = Rc::clone(&open_pv);

            glib::timeout_add_local(std::time::Duration::from_millis(24), move || {
                if gen_watch.get() != gen_id {
                    return glib::ControlFlow::Break;
                }
                loop {
                    match rx.try_recv() {
                        Ok(SearchMsg::SourceHits {
                            generation,
                            source_lang,
                            mangas,
                        }) => {
                            if generation != gen_id {
                                continue;
                            }
                            let n = done.get() + 1;
                            done.set(n);
                            hits.set(hits.get() + mangas.len());
                            status_d.set_text(&format!("Searching {n}/{total} sources…"));
                            for candidate in mangas {
                                let row = adw::ActionRow::builder()
                                    .title(glib::markup_escape_text(&candidate.title))
                                    .subtitle(glib::markup_escape_text(&format!(
                                        "{} ({})",
                                        candidate.source_name,
                                        source_lang.to_uppercase()
                                    )))
                                    .css_classes(["kk-flat-row"])
                                    .activatable(true)
                                    .build();
                                let sel_btn = gtk4::Button::builder()
                                    .label("Select")
                                    .css_classes(["flat"])
                                    .valign(gtk4::Align::Center)
                                    .build();
                                let pv1 = Rc::clone(&open_pv_d);
                                let c1 = candidate.clone();
                                sel_btn.connect_clicked(move |_| pv1(c1.clone()));
                                let pv2 = Rc::clone(&open_pv_d);
                                let c2 = candidate;
                                row.connect_activated(move |_| pv2(c2.clone()));
                                row.add_suffix(&sel_btn);
                                list_d.append(&row);
                            }
                        }
                        Ok(SearchMsg::Done { generation }) => {
                            if generation != gen_id {
                                return glib::ControlFlow::Break;
                            }
                            spin_d.stop();
                            spin_d.set_visible(false);
                            let h = hits.get();
                            status_d
                                .set_text(&format!("Found {h} candidates across {total} sources."));
                            if h == 0 {
                                empty_d.set_title("No candidates found");
                                empty_d.set_description(Some(
                                    "Try a shorter title or load more extensions.",
                                ));
                                rstack_d.set_visible_child_name("empty");
                            }
                            return glib::ControlFlow::Break;
                        }
                        Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            spin_d.stop();
                            spin_d.set_visible(false);
                            return glib::ControlFlow::Break;
                        }
                    }
                }
            });
        })
    };

    {
        let r = Rc::clone(&run_search);
        search_btn.connect_clicked(move |_| r());
    }
    {
        let r = Rc::clone(&run_search);
        search_entry.connect_activate(move |_| r());
    }

    dialog.present(Some(&ctx.window));
    run_search();
}
