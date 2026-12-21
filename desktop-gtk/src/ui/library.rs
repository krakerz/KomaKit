//! Library view with category filter tabs, search, sorting, and cover grid.

use crate::app::{AppCtx, RefreshSlot, Route, build_manga_card};
use crate::model::LibrarySort;
use gtk4::prelude::*;
use libadwaita as adw;
use std::cell::{Cell, RefCell};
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
    search.set_width_chars(8);
    search.set_hexpand(true);
    toolbar.append(&search);

    let sort_labels = gtk4::StringList::new(&[
        LibrarySort::AddedDesc.label(),
        LibrarySort::LastReadDesc.label(),
        LibrarySort::TitleAsc.label(),
        LibrarySort::TitleDesc.label(),
    ]);
    let sort_dropdown = gtk4::DropDown::new(Some(sort_labels), gtk4::Expression::NONE);
    let initial_sort = match ctx.data.borrow().prefs.library_sort {
        LibrarySort::AddedDesc => 0,
        LibrarySort::LastReadDesc => 1,
        LibrarySort::TitleAsc => 2,
        LibrarySort::TitleDesc => 3,
    };
    sort_dropdown.set_selected(initial_sort);
    toolbar.append(&sort_dropdown);

    let cats_btn = gtk4::Button::builder()
        .icon_name("folder-symbolic")
        .tooltip_text("Manage categories")
        .build();
    let ctx_cats = ctx.clone();
    cats_btn.connect_clicked(move |_| ctx_cats.navigate(Route::Settings));
    toolbar.append(&cats_btn);

    root.append(&toolbar);

    // Category filter bar (All / Uncategorized / user categories).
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

    let grid_scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .build();
    let flow = gtk4::FlowBox::new();
    flow.set_selection_mode(gtk4::SelectionMode::None);
    flow.set_homogeneous(false);
    flow.set_activate_on_single_click(false);
    flow.set_row_spacing(12);
    flow.set_column_spacing(12);
    flow.set_margin_start(16);
    flow.set_margin_end(16);
    flow.set_margin_bottom(16);
    flow.set_halign(gtk4::Align::Start);
    flow.set_valign(gtk4::Align::Start);
    flow.set_min_children_per_line(1);
    flow.set_max_children_per_line(12);

    let empty = adw::StatusPage::builder()
        .icon_name("user-bookmarks-symbolic")
        .title("Your library is empty")
        .description("Browse sources or add an extension repository to start reading.")
        .vexpand(true)
        .build();
    let browse_btn = gtk4::Button::builder()
        .label("Open Browse")
        .css_classes(["suggested-action", "pill"])
        .halign(gtk4::Align::Center)
        .build();
    let ctx_browse = ctx.clone();
    browse_btn.connect_clicked(move |_| ctx_browse.navigate(Route::Browse));
    empty.set_child(Some(&browse_btn));

    let stack = gtk4::Stack::new();
    stack.add_named(&grid_scroll, Some("grid"));
    stack.add_named(&empty, Some("empty"));
    grid_scroll.set_child(Some(&flow));
    root.append(&stack);

    // Selected category: None = All, Some(0) = Uncategorized, Some(id) = Category id
    let selected_cat: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let query_rc: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));

    let refresh_impl: RefreshSlot = Rc::new(RefCell::new(None));
    let ctx_r = ctx.clone();
    let cat_bar_r = cat_bar.clone();
    let flow_r = flow.clone();
    let stack_r = stack.clone();
    let selected_cat_r = Rc::clone(&selected_cat);
    let query_r = Rc::clone(&query_rc);
    let refresh_self = Rc::clone(&refresh_impl);

    let refresh_fn: Rc<dyn Fn()> = Rc::new(move || {
        // Rebuild category chips.
        while let Some(child) = cat_bar_r.first_child() {
            cat_bar_r.remove(&child);
        }
        let data = ctx_r.data.borrow();
        let active_cat = selected_cat_r.get();

        let make_chip = |label: String, value: Option<u64>| {
            let btn = gtk4::ToggleButton::with_label(&label);
            btn.set_active(active_cat == value);
            if active_cat == value {
                btn.add_css_class("suggested-action");
            }
            btn.add_css_class("pill");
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

        cat_bar_r.append(&make_chip(format!("All ({})", data.library.len()), None));
        let uncat_count = data
            .library
            .iter()
            .filter(|m| m.category_ids.is_empty())
            .count();
        cat_bar_r.append(&make_chip(format!("Default ({uncat_count})"), Some(0)));
        for cat in &data.categories {
            let count = data
                .library
                .iter()
                .filter(|m| m.category_ids.contains(&cat.id))
                .count();
            cat_bar_r.append(&make_chip(format!("{} ({count})", cat.name), Some(cat.id)));
        }

        // Filter and sort manga.
        let q = query_r.borrow().to_lowercase();
        let sort = data.prefs.library_sort;
        let last_read_map: std::collections::HashMap<String, u64> =
            if sort == LibrarySort::LastReadDesc {
                let mut m = std::collections::HashMap::new();
                for p in data.progress.values() {
                    let entry = m.entry(p.manga_key.clone()).or_insert(0_u64);
                    if p.updated_at_ms > *entry {
                        *entry = p.updated_at_ms;
                    }
                }
                m
            } else {
                std::collections::HashMap::new()
            };
        let mut items: Vec<_> = data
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
        }

        while let Some(child) = flow_r.first_child() {
            flow_r.remove(&child);
        }
        if items.is_empty() {
            stack_r.set_visible_child_name("empty");
        } else {
            stack_r.set_visible_child_name("grid");
            for manga in &items {
                let card = build_manga_card(&ctx_r, manga);
                let cell = gtk4::FlowBoxChild::new();
                cell.set_halign(gtk4::Align::Start);
                cell.set_valign(gtk4::Align::Start);
                cell.set_child(Some(&card));
                flow_r.insert(&cell, -1);
            }
        }
    });

    *refresh_impl.borrow_mut() = Some(Rc::clone(&refresh_fn));

    let r_search = Rc::clone(&refresh_fn);
    let q_search = Rc::clone(&query_rc);
    search.connect_search_changed(move |entry| {
        *q_search.borrow_mut() = entry.text().to_string();
        r_search();
    });

    let ctx_sort = ctx.clone();
    let r_sort = Rc::clone(&refresh_fn);
    sort_dropdown.connect_selected_notify(move |dd| {
        let sort = match dd.selected() {
            1 => LibrarySort::LastReadDesc,
            2 => LibrarySort::TitleAsc,
            3 => LibrarySort::TitleDesc,
            _ => LibrarySort::AddedDesc,
        };
        ctx_sort.data.borrow_mut().prefs.library_sort = sort;
        ctx_sort.persist();
        r_sort();
    });

    refresh_fn();
    LibraryView {
        widget: root,
        refresh: refresh_fn,
    }
}
