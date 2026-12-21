//! Reading Statistics view summarizing library composition and reading progress.

use crate::app::{AppCtx, plural};
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::collections::BTreeMap;
use std::rc::Rc;

pub struct StatsView {
    pub widget: adw::PreferencesPage,
    pub refresh: Rc<dyn Fn()>,
}

pub fn build_stats_view(ctx: &AppCtx) -> StatsView {
    let page = adw::PreferencesPage::new();

    let overview_group = adw::PreferencesGroup::builder()
        .title("Overview")
        .description("Live summary of your library and reading progress.")
        .build();
    page.add(&overview_group);

    let sources_group = adw::PreferencesGroup::builder()
        .title("Library by Source")
        .build();
    page.add(&sources_group);

    let genres_group = adw::PreferencesGroup::builder()
        .title("Top Genres")
        .description("Click any genre to search across loaded sources.")
        .build();
    let genre_flow = gtk4::FlowBox::new();
    genre_flow.set_selection_mode(gtk4::SelectionMode::None);
    genre_flow.set_homogeneous(false);
    genre_flow.set_halign(gtk4::Align::Start);
    genre_flow.set_valign(gtk4::Align::Start);
    genre_flow.set_max_children_per_line(24);
    genre_flow.set_row_spacing(6);
    genre_flow.set_column_spacing(6);
    genres_group.add(&genre_flow);
    page.add(&genres_group);

    let overview_rows: Rc<std::cell::RefCell<Vec<adw::ActionRow>>> =
        Rc::new(std::cell::RefCell::new(Vec::new()));
    let source_rows: Rc<std::cell::RefCell<Vec<adw::ActionRow>>> =
        Rc::new(std::cell::RefCell::new(Vec::new()));

    let refresh_fn: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let overview_group = overview_group.clone();
        let sources_group = sources_group.clone();
        let genre_flow = genre_flow.clone();
        let overview_rows = Rc::clone(&overview_rows);
        let source_rows = Rc::clone(&source_rows);
        Rc::new(move || {
            for r in overview_rows.borrow_mut().drain(..) {
                overview_group.remove(&r);
            }
            for r in source_rows.borrow_mut().drain(..) {
                sources_group.remove(&r);
            }
            while let Some(c) = genre_flow.first_child() {
                genre_flow.remove(&c);
            }

            let data = ctx_c.data.borrow();
            let total_manga = data.library.len();
            let ongoing = data.library.iter().filter(|m| m.status == 1).count();
            let completed = data.library.iter().filter(|m| m.status == 2).count();
            let total_cats = data.categories.len();
            let chapters_read = data.progress.values().filter(|p| p.completed).count();
            let chapters_in_prog = data.progress.values().filter(|p| !p.completed).count();
            let pages_read: usize = data
                .progress
                .values()
                .map(|p| {
                    if p.completed {
                        p.page_count
                    } else {
                        p.page_index + 1
                    }
                })
                .sum();

            let mut by_source: BTreeMap<String, usize> = BTreeMap::new();
            let mut by_genre: BTreeMap<String, usize> = BTreeMap::new();
            for m in &data.library {
                *by_source.entry(m.source_name.clone()).or_insert(0) += 1;
                if let Some(gs) = m.genre.as_deref() {
                    for g in gs.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        *by_genre.entry(g.to_owned()).or_insert(0) += 1;
                    }
                }
            }
            drop(data);

            let stats = [
                ("Library entries", total_manga.to_string()),
                ("Ongoing", ongoing.to_string()),
                ("Completed", completed.to_string()),
                ("Categories", total_cats.to_string()),
                ("Chapters read", chapters_read.to_string()),
                ("Chapters in progress", chapters_in_prog.to_string()),
                ("Pages read", pages_read.to_string()),
            ];
            for (title, val) in stats {
                let row = adw::ActionRow::builder().title(title).build();
                let lbl = gtk4::Label::new(Some(&val));
                lbl.add_css_class("heading");
                lbl.set_valign(gtk4::Align::Center);
                row.add_suffix(&lbl);
                overview_group.add(&row);
                overview_rows.borrow_mut().push(row);
            }

            if by_source.is_empty() {
                let row = adw::ActionRow::builder()
                    .title("No library entries yet")
                    .build();
                sources_group.add(&row);
                source_rows.borrow_mut().push(row);
            } else {
                let mut sorted: Vec<_> = by_source.into_iter().collect();
                sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                for (src, count) in sorted {
                    let row = adw::ActionRow::builder()
                        .title(glib::markup_escape_text(&src))
                        .build();
                    let lbl = gtk4::Label::new(Some(&plural(count, "title")));
                    lbl.add_css_class("dim-label");
                    lbl.set_valign(gtk4::Align::Center);
                    row.add_suffix(&lbl);
                    sources_group.add(&row);
                    source_rows.borrow_mut().push(row);
                }
            }

            let mut genres: Vec<_> = by_genre.into_iter().collect();
            genres.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            for (g, count) in genres.into_iter().take(24) {
                let btn = gtk4::Button::builder()
                    .label(format!("{g} ({count})"))
                    .halign(gtk4::Align::Start)
                    .valign(gtk4::Align::Center)
                    .css_classes(["flat", "genre-pill"])
                    .build();
                let ctx_s = ctx_c.clone();
                let q = g.clone();
                btn.connect_clicked(move |_| ctx_s.open_global_search(Some(q.clone())));
                let cell = gtk4::FlowBoxChild::new();
                cell.set_halign(gtk4::Align::Start);
                cell.set_valign(gtk4::Align::Start);
                cell.set_focusable(false);
                cell.set_child(Some(&btn));
                genre_flow.insert(&cell, -1);
            }
        })
    };

    refresh_fn();
    StatsView {
        widget: page,
        refresh: refresh_fn,
    }
}
