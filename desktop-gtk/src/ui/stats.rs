//! Reading Statistics view summarizing library composition and reading progress.

use crate::app::{AppCtx, plural};
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::collections::BTreeMap;
use std::rc::Rc;

pub struct StatsView {
    pub widget: gtk4::ScrolledWindow,
    pub refresh: Rc<dyn Fn()>,
}

fn flat_stat_row(label: &str, value: &str) -> gtk4::ListBoxRow {
    let lb_row = gtk4::ListBoxRow::builder()
        .activatable(false)
        .focusable(false)
        .build();
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    row.set_height_request(44);
    row.set_margin_start(14);
    row.set_margin_end(14);
    row.set_margin_top(2);
    row.set_margin_bottom(2);

    let title_lbl = gtk4::Label::new(Some(label));
    title_lbl.set_xalign(0.0);
    title_lbl.set_hexpand(true);
    title_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    row.append(&title_lbl);

    let val_lbl = gtk4::Label::new(Some(value));
    val_lbl.add_css_class("kk-tnum");
    val_lbl.add_css_class("dim-label");
    val_lbl.set_valign(gtk4::Align::Center);
    row.append(&val_lbl);

    lb_row.set_child(Some(&row));
    lb_row
}

fn summary_tile(label: &str, value: usize) -> gtk4::Box {
    let tile = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    tile.add_css_class("kk-surface");
    tile.set_hexpand(true);
    tile.set_vexpand(false);
    tile.set_valign(gtk4::Align::Start);
    tile.set_height_request(84);

    let inner = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    inner.set_valign(gtk4::Align::Center);
    inner.set_margin_start(14);
    inner.set_margin_end(14);
    inner.set_margin_top(10);
    inner.set_margin_bottom(10);

    let val_lbl = gtk4::Label::new(Some(&value.to_string()));
    val_lbl.set_xalign(0.0);
    val_lbl.add_css_class("title-1");
    val_lbl.add_css_class("kk-tnum");
    inner.append(&val_lbl);

    let caption = gtk4::Label::new(Some(label));
    caption.set_xalign(0.0);
    caption.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    caption.add_css_class("dim-label");
    caption.add_css_class("caption");
    inner.append(&caption);

    tile.append(&inner);
    tile
}

pub fn build_stats_view(ctx: &AppCtx) -> StatsView {
    let scroller = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .hexpand(true)
        .build();
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 24);
    page.set_hexpand(true);
    page.set_margin_start(20);
    page.set_margin_end(20);
    page.set_margin_top(20);
    page.set_margin_bottom(24);
    scroller.set_child(Some(&page));

    let overview_group = adw::PreferencesGroup::builder()
        .title("Overview")
        .description("Live summary of your library and reading progress.")
        .build();
    let summary_strip = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    summary_strip.set_homogeneous(true);
    summary_strip.set_vexpand(false);
    summary_strip.set_valign(gtk4::Align::Start);
    overview_group.add(&summary_strip);
    page.append(&overview_group);

    let breakdown_group = adw::PreferencesGroup::builder()
        .title("Library Breakdown")
        .build();
    let breakdown_list = gtk4::ListBox::new();
    breakdown_list.set_selection_mode(gtk4::SelectionMode::None);
    breakdown_list.add_css_class("kk-flat-list");
    breakdown_group.add(&breakdown_list);
    page.append(&breakdown_group);

    let sources_group = adw::PreferencesGroup::builder()
        .title("Library by Source")
        .build();
    let sources_list = gtk4::ListBox::new();
    sources_list.set_selection_mode(gtk4::SelectionMode::None);
    sources_list.add_css_class("kk-flat-list");
    sources_group.add(&sources_list);
    page.append(&sources_group);

    let genres_group = adw::PreferencesGroup::builder()
        .title("Top Genres")
        .description("Click any genre to search across loaded sources.")
        .build();
    let genre_flow = gtk4::FlowBox::new();
    genre_flow.set_selection_mode(gtk4::SelectionMode::None);
    genre_flow.set_homogeneous(false);
    genre_flow.set_halign(gtk4::Align::Start);
    genre_flow.set_valign(gtk4::Align::Start);
    genre_flow.set_max_children_per_line(20);
    genre_flow.set_row_spacing(6);
    genre_flow.set_column_spacing(6);
    genres_group.add(&genre_flow);
    page.append(&genres_group);

    let refresh_fn: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let summary_strip = summary_strip.clone();
        let breakdown_list = breakdown_list.clone();
        let sources_list = sources_list.clone();
        let genre_flow = genre_flow.clone();
        Rc::new(move || {
            while let Some(c) = summary_strip.first_child() {
                summary_strip.remove(&c);
            }
            while let Some(c) = breakdown_list.first_child() {
                breakdown_list.remove(&c);
            }
            while let Some(c) = sources_list.first_child() {
                sources_list.remove(&c);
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

            for (label, value) in [
                ("Library entries", total_manga),
                ("Chapters read", chapters_read),
                ("In progress", chapters_in_prog),
                ("Pages read", pages_read),
            ] {
                summary_strip.append(&summary_tile(label, value));
            }

            for (label, value) in [
                ("Ongoing", ongoing.to_string()),
                ("Completed", completed.to_string()),
                ("Categories", total_cats.to_string()),
            ] {
                breakdown_list.append(&flat_stat_row(label, &value));
            }

            if by_source.is_empty() {
                sources_list.append(&flat_stat_row("No library entries yet", "0"));
            } else {
                let mut sorted: Vec<_> = by_source.into_iter().collect();
                sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                for (src, count) in sorted {
                    sources_list.append(&flat_stat_row(&src, &plural(count, "title")));
                }
            }

            let mut genres: Vec<_> = by_genre.into_iter().collect();
            genres.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            for (g, count) in genres.into_iter().take(24) {
                let btn = gtk4::Button::builder()
                    .label(format!("{g} ({count})"))
                    .halign(gtk4::Align::Start)
                    .valign(gtk4::Align::Center)
                    .css_classes(["flat", "kk-tag", "kk-raised", "kk-tnum"])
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
        widget: scroller,
        refresh: refresh_fn,
    }
}
