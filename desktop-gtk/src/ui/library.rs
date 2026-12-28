//! Library view with category filter tabs, search, filters, sorting, multi-select, and cover grid.

use crate::app::{
    AppCtx, LibraryCardOptions, RefreshSlot, Route, build_library_manga_card, plural,
};
use crate::model::{LibrarySort, MangaItem, ReadingProgress};
use crate::store;
use crate::ui::cover_grid::cover_grid;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::{AdwDialogExt, AlertDialogExt};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

pub struct LibraryView {
    pub widget: gtk4::Box,
    pub refresh: Rc<dyn Fn()>,
}

pub fn build_library_view(ctx: &AppCtx) -> LibraryView {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    root.set_vexpand(true);
    root.set_hexpand(true);

    let toolbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    toolbar.set_margin_start(16);
    toolbar.set_margin_end(16);
    toolbar.set_margin_top(12);
    toolbar.set_margin_bottom(8);

    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Filter library…"));
    search.set_width_chars(4);
    search.set_hexpand(true);
    search.set_valign(gtk4::Align::Center);
    toolbar.append(&search);

    let sort_labels_vec: Vec<&str> = LibrarySort::ALL.iter().map(|s| s.label()).collect();
    let sort_labels = gtk4::StringList::new(&sort_labels_vec);
    let sort_dropdown = gtk4::DropDown::new(Some(sort_labels), gtk4::Expression::NONE);
    let initial_sort = ctx.data.borrow().prefs.library_sort.to_index() as u32;
    sort_dropdown.set_selected(initial_sort);

    // Filter popover button.
    let filter_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    filter_box.set_margin_start(10);
    filter_box.set_margin_end(10);
    filter_box.set_margin_top(10);
    filter_box.set_margin_bottom(10);

    let unread_chk = gtk4::CheckButton::with_label("Unread");
    let downloaded_chk = gtk4::CheckButton::with_label("Downloaded");
    let completed_chk = gtk4::CheckButton::with_label("Completed");
    let filter_sep = gtk4::Separator::new(gtk4::Orientation::Horizontal);
    let clear_filters_btn = gtk4::Button::builder()
        .label("Clear filters")
        .css_classes(["flat"])
        .halign(gtk4::Align::Fill)
        .build();

    filter_box.append(&unread_chk);
    filter_box.append(&downloaded_chk);
    filter_box.append(&completed_chk);
    filter_box.append(&filter_sep);
    filter_box.append(&clear_filters_btn);

    let filter_popover = gtk4::Popover::builder().child(&filter_box).build();
    let filter_btn = gtk4::MenuButton::builder()
        .label("Filter")
        .tooltip_text("Filter library")
        .popover(&filter_popover)
        .build();

    // Multi-select mode toggle button.
    let select_btn = gtk4::ToggleButton::builder()
        .label("Select")
        .tooltip_text("Select multiple titles for bulk actions")
        .build();

    let cats_btn = gtk4::Button::builder()
        .icon_name("kk-categories-symbolic")
        .tooltip_text("Manage categories")
        .build();
    let ctx_cats = ctx.clone();
    cats_btn.connect_clicked(move |_| ctx_cats.navigate(Route::Settings));

    let toolbar_actions = crate::ui::wrap_row(&[
        sort_dropdown.upcast_ref(),
        filter_btn.upcast_ref(),
        select_btn.upcast_ref(),
        cats_btn.upcast_ref(),
    ]);
    toolbar_actions.set_halign(gtk4::Align::End);
    toolbar.append(&toolbar_actions);

    root.append(&toolbar);

    // Category filter bar (All / Default / user categories).
    let cat_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Automatic)
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    let cat_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    cat_bar.set_margin_start(16);
    cat_bar.set_margin_end(16);
    cat_bar.set_margin_bottom(8);
    cat_scroll.set_child(Some(&cat_bar));
    root.append(&cat_scroll);

    let (grid_scroll, grid) = cover_grid();

    let empty = adw::StatusPage::builder()
        .icon_name("kk-library-symbolic")
        .title("Your library is empty")
        .description("Browse sources or add an extension repository to start reading.")
        .vexpand(true)
        .build();
    let browse_btn = gtk4::Button::builder()
        .label("Open Browse")
        .css_classes(["suggested-action", "kk-cta"])
        .halign(gtk4::Align::Center)
        .build();
    let ctx_browse = ctx.clone();
    browse_btn.connect_clicked(move |_| ctx_browse.navigate(Route::Browse));
    empty.set_child(Some(&browse_btn));

    let no_matches = adw::StatusPage::builder()
        .icon_name("kk-library-symbolic")
        .title("No matching titles")
        .description("Try clearing your search or filters.")
        .vexpand(true)
        .build();
    let reset_filters_btn = gtk4::Button::builder()
        .label("Reset Filters")
        .css_classes(["suggested-action", "kk-cta"])
        .halign(gtk4::Align::Center)
        .build();
    no_matches.set_child(Some(&reset_filters_btn));

    let stack = gtk4::Stack::new();
    stack.set_vexpand(true);
    stack.add_named(&grid_scroll, Some("grid"));
    stack.add_named(&empty, Some("empty"));
    stack.add_named(&no_matches, Some("no_matches"));
    root.append(&stack);

    // Bottom bulk action bar (revealed in multi-select mode).
    let bulk_bar = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    bulk_bar.add_css_class("library-bulk-bar");
    bulk_bar.set_valign(gtk4::Align::Center);

    let bulk_top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let bulk_count_lbl = gtk4::Label::new(Some("0 selected"));
    bulk_count_lbl.add_css_class("heading");
    bulk_count_lbl.add_css_class("kk-tnum");
    bulk_count_lbl.set_xalign(0.0);
    bulk_count_lbl.set_hexpand(true);
    bulk_top.append(&bulk_count_lbl);

    let done_btn = gtk4::Button::builder()
        .label("Done")
        .css_classes(["suggested-action"])
        .build();
    bulk_top.append(&done_btn);
    bulk_bar.append(&bulk_top);

    let select_all_btn = gtk4::Button::with_label("Select All");
    let bulk_cats_btn = gtk4::Button::with_label("Categories");
    let mark_read_btn = gtk4::Button::with_label("Mark Read");
    let mark_unread_btn = gtk4::Button::with_label("Mark Unread");
    let download_unread_btn = gtk4::Button::with_label("Download Unread");
    let remove_btn = gtk4::Button::builder()
        .label("Remove")
        .css_classes(["destructive-action"])
        .build();

    let bulk_actions = crate::ui::wrap_row(&[
        select_all_btn.upcast_ref(),
        bulk_cats_btn.upcast_ref(),
        mark_read_btn.upcast_ref(),
        mark_unread_btn.upcast_ref(),
        download_unread_btn.upcast_ref(),
        remove_btn.upcast_ref(),
    ]);
    bulk_actions.set_halign(gtk4::Align::Fill);
    bulk_actions.set_hexpand(true);
    bulk_bar.append(&bulk_actions);

    let bulk_revealer = gtk4::Revealer::builder()
        .transition_type(gtk4::RevealerTransitionType::SlideUp)
        .reveal_child(false)
        .child(&bulk_bar)
        .build();
    root.append(&bulk_revealer);

    // Selected category: None = All, Some(0) = Default (uncategorized), Some(id) = Category id
    let selected_cat: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let query_rc: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
    let select_mode: Rc<Cell<bool>> = Rc::new(Cell::new(false));
    let selected_keys: Rc<RefCell<BTreeSet<String>>> = Rc::new(RefCell::new(BTreeSet::new()));
    let visible_keys: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let syncing_filters: Rc<Cell<bool>> = Rc::new(Cell::new(false));
    let syncing_select: Rc<Cell<bool>> = Rc::new(Cell::new(false));

    let refresh_impl: RefreshSlot = Rc::new(RefCell::new(None));
    let ctx_r = ctx.clone();
    let cat_bar_r = cat_bar.clone();
    let grid_r = grid.clone();
    let stack_r = stack.clone();
    let filter_btn_r = filter_btn.clone();
    let unread_chk_r = unread_chk.clone();
    let downloaded_chk_r = downloaded_chk.clone();
    let completed_chk_r = completed_chk.clone();
    let clear_filters_btn_r = clear_filters_btn.clone();
    let select_btn_r = select_btn.clone();
    let bulk_revealer_r = bulk_revealer.clone();
    let bulk_count_lbl_r = bulk_count_lbl.clone();
    let select_all_btn_r = select_all_btn.clone();
    let bulk_cats_btn_r = bulk_cats_btn.clone();
    let mark_read_btn_r = mark_read_btn.clone();
    let mark_unread_btn_r = mark_unread_btn.clone();
    let download_unread_btn_r = download_unread_btn.clone();
    let remove_btn_r = remove_btn.clone();
    let selected_cat_r = Rc::clone(&selected_cat);
    let query_r = Rc::clone(&query_rc);
    let select_mode_r = Rc::clone(&select_mode);
    let selected_keys_r = Rc::clone(&selected_keys);
    let visible_keys_r = Rc::clone(&visible_keys);
    let syncing_filters_r = Rc::clone(&syncing_filters);
    let syncing_select_r = Rc::clone(&syncing_select);
    let refresh_self = Rc::clone(&refresh_impl);

    let refresh_fn: Rc<dyn Fn()> = Rc::new(move || {
        // Rebuild category chips.
        while let Some(child) = cat_bar_r.first_child() {
            cat_bar_r.remove(&child);
        }
        let data = ctx_r.data.borrow();
        let hide_default = data.prefs.hide_default_category;
        let mut active_cat = selected_cat_r.get();
        if hide_default && active_cat == Some(0) {
            selected_cat_r.set(None);
            active_cat = None;
        }
        let total_library_len = data.library.len();
        let filter = data.prefs.library_filter;

        // Sync filter UI controls without triggering recursive updates.
        syncing_filters_r.set(true);
        unread_chk_r.set_active(filter.unread_only);
        downloaded_chk_r.set_active(filter.downloaded_only);
        completed_chk_r.set_active(filter.completed_only);
        syncing_filters_r.set(false);
        let filter_active = filter.is_active();
        if filter_active {
            filter_btn_r.add_css_class("suggested-action");
        } else {
            filter_btn_r.remove_css_class("suggested-action");
        }
        clear_filters_btn_r.set_sensitive(filter_active);

        // Prune selected_keys to titles still in the library.
        let valid_keys: BTreeSet<String> = data.library.iter().map(MangaItem::key).collect();
        selected_keys_r
            .borrow_mut()
            .retain(|k| valid_keys.contains(k));

        let make_chip = |label: String, value: Option<u64>| {
            let btn = gtk4::ToggleButton::with_label(&label);
            btn.set_active(active_cat == value);
            btn.add_css_class("kk-cat-tab");
            btn.add_css_class("kk-tnum");
            let sel = Rc::clone(&selected_cat_r);
            let r = Rc::clone(&refresh_self);
            btn.connect_clicked(move |_| {
                sel.set(value);
                if let Some(f) = r.borrow().as_ref() {
                    f();
                }
            });
            btn
        };

        cat_bar_r.append(&make_chip(format!("All ({total_library_len})"), None));
        if !hide_default {
            let uncat_count = data
                .library
                .iter()
                .filter(|m| m.category_ids.is_empty())
                .count();
            cat_bar_r.append(&make_chip(format!("Default ({uncat_count})"), Some(0)));
        }
        for cat in &data.categories {
            let count = data
                .library
                .iter()
                .filter(|m| m.category_ids.contains(&cat.id))
                .count();
            cat_bar_r.append(&make_chip(format!("{} ({count})", cat.name), Some(cat.id)));
        }

        // Precompute counts per manga key for filtering, sorting, and badges.
        let counts_map: HashMap<String, (usize, usize)> = data
            .library
            .iter()
            .map(|m| {
                let k = m.key();
                let unread = store::unread_count(&data, &k);
                let downloaded = store::downloaded_count(&data, &k);
                (k, (unread, downloaded))
            })
            .collect();

        // Filter and sort manga.
        let q = query_r.borrow().to_lowercase();
        let sort = data.prefs.library_sort;
        let last_read_map: HashMap<String, u64> = if sort == LibrarySort::LastReadDesc {
            let mut m = HashMap::new();
            for p in data.progress.values() {
                let entry = m.entry(p.manga_key.clone()).or_insert(0_u64);
                if p.updated_at_ms > *entry {
                    *entry = p.updated_at_ms;
                }
            }
            m
        } else {
            HashMap::new()
        };
        let latest_upload_map: HashMap<String, u64> = if sort == LibrarySort::LatestChapterDesc {
            data.library
                .iter()
                .map(|m| {
                    let k = m.key();
                    let ts = data.chapter_stats.get(&k).map_or(0, |s| s.latest_upload_ms);
                    (k, ts)
                })
                .collect()
        } else {
            HashMap::new()
        };

        let mut items: Vec<MangaItem> = data
            .library
            .iter()
            .filter(|m| match active_cat {
                None => true,
                Some(0) => m.category_ids.is_empty(),
                Some(cid) => m.category_ids.contains(&cid),
            })
            .filter(|m| {
                q.is_empty()
                    || m.title.to_lowercase().contains(&q)
                    || m.source_name.to_lowercase().contains(&q)
            })
            .filter(|m| {
                let (unread, downloaded) = counts_map.get(&m.key()).copied().unwrap_or((0, 0));
                if filter.unread_only && unread == 0 {
                    return false;
                }
                if filter.downloaded_only && downloaded == 0 {
                    return false;
                }
                if filter.completed_only && m.status != 2 {
                    return false;
                }
                true
            })
            .cloned()
            .collect();
        drop(data);

        match sort {
            LibrarySort::AddedDesc => items.sort_by_key(|a| std::cmp::Reverse(a.added_at_ms)),
            LibrarySort::LastReadDesc => items.sort_by_key(|a| {
                std::cmp::Reverse(last_read_map.get(&a.key()).copied().unwrap_or(0))
            }),
            LibrarySort::TitleAsc => items.sort_by_key(|a| a.title.to_lowercase()),
            LibrarySort::TitleDesc => {
                items.sort_by_key(|a| std::cmp::Reverse(a.title.to_lowercase()))
            }
            LibrarySort::UnreadDesc => items
                .sort_by_key(|a| std::cmp::Reverse(counts_map.get(&a.key()).map_or(0, |c| c.0))),
            LibrarySort::LatestChapterDesc => items.sort_by_key(|a| {
                std::cmp::Reverse(latest_upload_map.get(&a.key()).copied().unwrap_or(0))
            }),
        }

        let vis: Vec<String> = items.iter().map(MangaItem::key).collect();
        *visible_keys_r.borrow_mut() = vis.clone();

        // Sync multi-select controls and bulk action bar.
        let in_select = select_mode_r.get();
        if select_btn_r.is_active() != in_select {
            syncing_select_r.set(true);
            select_btn_r.set_active(in_select);
            syncing_select_r.set(false);
        }
        bulk_revealer_r.set_reveal_child(in_select);

        let sel_count = selected_keys_r.borrow().len();
        bulk_count_lbl_r.set_text(&format!("{sel_count} selected"));
        let has_sel = sel_count > 0;
        bulk_cats_btn_r.set_sensitive(has_sel);
        mark_read_btn_r.set_sensitive(has_sel);
        mark_unread_btn_r.set_sensitive(has_sel);
        download_unread_btn_r.set_sensitive(has_sel);
        remove_btn_r.set_sensitive(has_sel);

        let all_visible_selected = !vis.is_empty() && {
            let sel = selected_keys_r.borrow();
            vis.iter().all(|k| sel.contains(k))
        };
        select_all_btn_r.set_label(if all_visible_selected {
            "Deselect All"
        } else {
            "Select All"
        });
        select_all_btn_r.set_sensitive(!vis.is_empty());

        while let Some(child) = grid_r.first_child() {
            grid_r.remove(&child);
        }
        if items.is_empty() {
            if total_library_len == 0 {
                stack_r.set_visible_child_name("empty");
            } else {
                stack_r.set_visible_child_name("no_matches");
            }
        } else {
            stack_r.set_visible_child_name("grid");
            let sel_snapshot = selected_keys_r.borrow().clone();
            for manga in &items {
                let key = manga.key();
                let (unread_count, downloaded_count) =
                    counts_map.get(&key).copied().unwrap_or((0, 0));
                let opts = LibraryCardOptions {
                    unread_count,
                    downloaded_count,
                    select_mode: in_select,
                    selected: in_select && sel_snapshot.contains(&key),
                };
                let ctx_card = ctx_r.clone();
                let manga_card = manga.clone();
                let sm = Rc::clone(&select_mode_r);
                let sk = Rc::clone(&selected_keys_r);
                let r_card = Rc::clone(&refresh_self);
                let on_activate: Rc<dyn Fn(bool)> = Rc::new(move |ctrl_held| {
                    if sm.get() || ctrl_held {
                        if ctrl_held && !sm.get() {
                            sm.set(true);
                        }
                        {
                            let mut set = sk.borrow_mut();
                            let k = manga_card.key();
                            if !set.remove(&k) {
                                set.insert(k);
                            }
                        }
                        if let Some(f) = r_card.borrow().as_ref() {
                            f();
                        }
                    } else {
                        ctx_card.open_details(manga_card.clone());
                    }
                });
                grid_r.append(&build_library_manga_card(&ctx_r, manga, opts, on_activate));
            }
        }
    });

    *refresh_impl.borrow_mut() = Some(Rc::clone(&refresh_fn));

    // Search handler.
    let r_search = Rc::clone(&refresh_fn);
    let q_search = Rc::clone(&query_rc);
    search.connect_search_changed(move |entry| {
        *q_search.borrow_mut() = entry.text().to_string();
        r_search();
    });

    // Sort handler.
    let ctx_sort = ctx.clone();
    let r_sort = Rc::clone(&refresh_fn);
    sort_dropdown.connect_selected_notify(move |dd| {
        let sort = LibrarySort::from_index(dd.selected() as usize);
        ctx_sort.data.borrow_mut().prefs.library_sort = sort;
        ctx_sort.persist();
        r_sort();
    });

    // Filter popover handlers.
    let wire_filter = |chk: &gtk4::CheckButton, kind: FilterKind| {
        let ctx_f = ctx.clone();
        let r_f = Rc::clone(&refresh_fn);
        let sync_f = Rc::clone(&syncing_filters);
        chk.connect_toggled(move |btn| {
            if sync_f.get() {
                return;
            }
            let active = btn.is_active();
            {
                let mut data = ctx_f.data.borrow_mut();
                match kind {
                    FilterKind::Unread => data.prefs.library_filter.unread_only = active,
                    FilterKind::Downloaded => data.prefs.library_filter.downloaded_only = active,
                    FilterKind::Completed => data.prefs.library_filter.completed_only = active,
                }
            }
            ctx_f.persist();
            r_f();
        });
    };
    wire_filter(&unread_chk, FilterKind::Unread);
    wire_filter(&downloaded_chk, FilterKind::Downloaded);
    wire_filter(&completed_chk, FilterKind::Completed);

    {
        let ctx_c = ctx.clone();
        let r_c = Rc::clone(&refresh_fn);
        clear_filters_btn.connect_clicked(move |_| {
            ctx_c.data.borrow_mut().prefs.library_filter.clear();
            ctx_c.persist();
            r_c();
        });
    }

    // "Reset Filters" button in the no_matches status page.
    {
        let ctx_c = ctx.clone();
        let r_c = Rc::clone(&refresh_fn);
        let search_c = search.clone();
        let q_c = Rc::clone(&query_rc);
        let sel_cat_c = Rc::clone(&selected_cat);
        reset_filters_btn.connect_clicked(move |_| {
            q_c.borrow_mut().clear();
            search_c.set_text("");
            sel_cat_c.set(None);
            ctx_c.data.borrow_mut().prefs.library_filter.clear();
            ctx_c.persist();
            r_c();
        });
    }

    // Select toggle button.
    {
        let sm = Rc::clone(&select_mode);
        let sk = Rc::clone(&selected_keys);
        let sync_s = Rc::clone(&syncing_select);
        let r_s = Rc::clone(&refresh_fn);
        select_btn.connect_toggled(move |btn| {
            if sync_s.get() {
                return;
            }
            let active = btn.is_active();
            sm.set(active);
            if !active {
                sk.borrow_mut().clear();
            }
            r_s();
        });
    }

    // Bulk bar: Select All / Deselect All.
    {
        let sk = Rc::clone(&selected_keys);
        let vk = Rc::clone(&visible_keys);
        let r_sa = Rc::clone(&refresh_fn);
        select_all_btn.connect_clicked(move |_| {
            let vis = vk.borrow().clone();
            if vis.is_empty() {
                return;
            }
            let mut sel = sk.borrow_mut();
            let all_selected = vis.iter().all(|k| sel.contains(k));
            if all_selected {
                for k in &vis {
                    sel.remove(k);
                }
            } else {
                for k in vis {
                    sel.insert(k);
                }
            }
            drop(sel);
            r_sa();
        });
    }

    // Bulk bar: Categories dialog.
    {
        let ctx_c = ctx.clone();
        let sk = Rc::clone(&selected_keys);
        let r_c = Rc::clone(&refresh_fn);
        bulk_cats_btn.connect_clicked(move |_| {
            let keys: Vec<String> = sk.borrow().iter().cloned().collect();
            if keys.is_empty() {
                return;
            }
            open_bulk_categories_dialog(&ctx_c, keys, Rc::clone(&r_c));
        });
    }

    // Bulk bar: Mark Read.
    {
        let ctx_c = ctx.clone();
        let sk = Rc::clone(&selected_keys);
        let r_c = Rc::clone(&refresh_fn);
        mark_read_btn.connect_clicked(move |_| {
            let keys: BTreeSet<String> = sk.borrow().clone();
            if keys.is_empty() {
                return;
            }
            let targets: Vec<MangaItem> = ctx_c
                .data
                .borrow()
                .library
                .iter()
                .filter(|m| keys.contains(&m.key()))
                .cloned()
                .collect();
            let mut data = ctx_c.data.borrow_mut();
            let now = store::now_ms();
            for manga in &targets {
                let key = manga.key();
                if let Some((_, chapters)) = ctx_c.cache.load_details(&key) {
                    store::mark_chapters_read(&mut data, manga, &chapters, true);
                }
                if let Some(stats) = data.chapter_stats.get(&key).cloned() {
                    for url in stats.chapter_urls {
                        let pkey = ReadingProgress::key(&key, &url);
                        let entry = data
                            .progress
                            .entry(pkey)
                            .or_insert_with(|| ReadingProgress {
                                manga_key: key.clone(),
                                chapter_url: url,
                                chapter_name: String::new(),
                                page_index: 0,
                                page_count: 0,
                                completed: true,
                                updated_at_ms: now,
                                manga_snapshot: Some(manga.clone()),
                                chapter_memo: None,
                            });
                        entry.completed = true;
                        entry.updated_at_ms = now;
                        if entry.manga_snapshot.is_none() {
                            entry.manga_snapshot = Some(manga.clone());
                        }
                    }
                }
            }
            drop(data);
            ctx_c.persist();
            r_c();
            ctx_c.refresh_history();
            ctx_c.toast(&format!(
                "Marked {} as read",
                plural(targets.len(), "title")
            ));
        });
    }

    // Bulk bar: Mark Unread.
    {
        let ctx_c = ctx.clone();
        let sk = Rc::clone(&selected_keys);
        let r_c = Rc::clone(&refresh_fn);
        mark_unread_btn.connect_clicked(move |_| {
            let keys: BTreeSet<String> = sk.borrow().clone();
            if keys.is_empty() {
                return;
            }
            let prefixes: Vec<String> = keys.iter().map(|k| format!("{k}::")).collect();
            ctx_c
                .data
                .borrow_mut()
                .progress
                .retain(|k, _| !prefixes.iter().any(|p| k.starts_with(p)));
            ctx_c.persist();
            r_c();
            ctx_c.refresh_history();
            ctx_c.toast(&format!("Marked {} as unread", plural(keys.len(), "title")));
        });
    }

    // Bulk bar: Download Unread.
    {
        let ctx_c = ctx.clone();
        let sk = Rc::clone(&selected_keys);
        let r_c = Rc::clone(&refresh_fn);
        download_unread_btn.connect_clicked(move |_| {
            let keys: BTreeSet<String> = sk.borrow().clone();
            if keys.is_empty() {
                return;
            }
            let targets: Vec<MangaItem> = ctx_c
                .data
                .borrow()
                .library
                .iter()
                .filter(|m| keys.contains(&m.key()))
                .cloned()
                .collect();
            let mut queued_total = 0usize;
            let mut uncached_titles = 0usize;
            for manga in &targets {
                let key = manga.key();
                let Some((_, chapters)) = ctx_c.cache.load_details(&key) else {
                    uncached_titles += 1;
                    continue;
                };
                let unread: Vec<_> = {
                    let data = ctx_c.data.borrow();
                    chapters
                        .into_iter()
                        .filter(|ch| {
                            !data
                                .progress
                                .get(&ReadingProgress::key(&key, &ch.url))
                                .is_some_and(|p| p.completed)
                        })
                        .collect()
                };
                if !unread.is_empty() {
                    queued_total += unread.len();
                    crate::ui::downloads::enqueue_chapters(&ctx_c, manga, &unread);
                }
            }
            r_c();
            let msg = if uncached_titles > 0 {
                format!(
                    "Queued {} ({} without cached chapters)",
                    plural(queued_total, "chapter"),
                    plural(uncached_titles, "title")
                )
            } else {
                format!("Queued {} for download", plural(queued_total, "chapter"))
            };
            ctx_c.toast(&msg);
        });
    }

    // Bulk bar: Remove with confirmation dialog.
    {
        let ctx_c = ctx.clone();
        let sm = Rc::clone(&select_mode);
        let sk = Rc::clone(&selected_keys);
        let r_c = Rc::clone(&refresh_fn);
        remove_btn.connect_clicked(move |_| {
            let keys: Vec<String> = sk.borrow().iter().cloned().collect();
            if keys.is_empty() {
                return;
            }
            let count = keys.len();
            let dlg = adw::AlertDialog::builder()
                .heading(format!("Remove {}?", plural(count, "title")))
                .body("This removes the selected titles from your library along with their reading progress, bookmarks, and custom covers.")
                .build();
            dlg.add_response("cancel", "Cancel");
            dlg.add_response("remove", "Remove");
            dlg.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
            let ctx_d = ctx_c.clone();
            let sm_d = Rc::clone(&sm);
            let sk_d = Rc::clone(&sk);
            let r_d = Rc::clone(&r_c);
            dlg.connect_response(None, move |_, resp| {
                if resp == "remove" {
                    {
                        let mut data = ctx_d.data.borrow_mut();
                        for key in &keys {
                            store::remove_library_manga(&mut data, key);
                        }
                    }
                    ctx_d.persist();
                    sk_d.borrow_mut().clear();
                    sm_d.set(false);
                    r_d();
                    ctx_d.refresh_history();
                    ctx_d.toast(&format!("Removed {}", plural(count, "title")));
                }
            });
            dlg.present(Some(&ctx_c.window));
        });
    }

    // Bulk bar: Done.
    {
        let sm = Rc::clone(&select_mode);
        let sk = Rc::clone(&selected_keys);
        let r_d = Rc::clone(&refresh_fn);
        done_btn.connect_clicked(move |_| {
            sk.borrow_mut().clear();
            sm.set(false);
            r_d();
        });
    }

    refresh_fn();
    LibraryView {
        widget: root,
        refresh: refresh_fn,
    }
}

#[derive(Clone, Copy)]
enum FilterKind {
    Unread,
    Downloaded,
    Completed,
}

fn open_bulk_categories_dialog(ctx: &AppCtx, keys: Vec<String>, on_done: Rc<dyn Fn()>) {
    let win = gtk4::Window::builder()
        .title(format!("Categories ({})", plural(keys.len(), "title")))
        .transient_for(&ctx.window)
        .modal(true)
        .default_width(320)
        .default_height(260)
        .build();

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_margin_top(16);
    content.set_margin_bottom(16);

    let (categories, initial_checked): (Vec<_>, BTreeSet<u64>) = {
        let data = ctx.data.borrow();
        let key_set: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
        let selected_manga: Vec<&MangaItem> = data
            .library
            .iter()
            .filter(|m| key_set.contains(m.key().as_str()))
            .collect();
        let checked = data
            .categories
            .iter()
            .filter(|cat| {
                !selected_manga.is_empty()
                    && selected_manga
                        .iter()
                        .all(|m| m.category_ids.contains(&cat.id))
            })
            .map(|cat| cat.id)
            .collect();
        (data.categories.clone(), checked)
    };

    let checks: Vec<(u64, gtk4::CheckButton)> = if categories.is_empty() {
        let empty = gtk4::Label::new(Some("No categories yet. Add them in Settings."));
        empty.add_css_class("dim-label");
        empty.set_wrap(true);
        empty.set_vexpand(true);
        content.append(&empty);
        Vec::new()
    } else {
        let list = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        let mut out = Vec::with_capacity(categories.len());
        for cat in &categories {
            let chk = gtk4::CheckButton::with_label(&cat.name);
            chk.set_active(initial_checked.contains(&cat.id));
            list.append(&chk);
            out.push((cat.id, chk));
        }
        let scroller = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vexpand(true)
            .child(&list)
            .build();
        content.append(&scroller);
        out
    };

    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    buttons.set_halign(gtk4::Align::End);
    let cancel_btn = gtk4::Button::with_label("Cancel");
    let apply_btn = gtk4::Button::builder()
        .label("Apply")
        .css_classes(["suggested-action"])
        .sensitive(!checks.is_empty())
        .build();
    buttons.append(&cancel_btn);
    buttons.append(&apply_btn);
    content.append(&buttons);

    win.set_child(Some(&content));

    let win_cancel = win.clone();
    cancel_btn.connect_clicked(move |_| win_cancel.close());

    let ctx_apply = ctx.clone();
    let win_apply = win.clone();
    apply_btn.connect_clicked(move |_| {
        let chosen: Vec<u64> = checks
            .iter()
            .filter_map(|(id, chk)| chk.is_active().then_some(*id))
            .collect();
        let key_set: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
        {
            let mut data = ctx_apply.data.borrow_mut();
            for manga in &mut data.library {
                if key_set.contains(manga.key().as_str()) {
                    manga.category_ids.clone_from(&chosen);
                }
            }
        }
        ctx_apply.persist();
        win_apply.close();
        on_done();
        ctx_apply.toast("Updated categories");
    });

    win.present();
}
