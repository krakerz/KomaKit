//! Browse, Installed Extensions, and Extension Repos views.

use crate::app::{AppCtx, RefreshSlot, SourceLine, build_manga_card, plural, spawn_bg};
use crate::cache::BrowseKey;
use crate::model::{
    ExtensionInfo, LOCAL_PACKAGE, MangasPage, RepoExtensionEntry, SourceFilter, SourceInfo,
    language_display_name,
};
use crate::repos::fetch_repo;
use crate::sidecar::challenge_of;
use crate::store::{add_or_update_repo, remove_repo};
use crate::ui::browser_session;
use crate::ui::cover_grid::cover_grid;
use crate::ui::{adult_pill, open_folder, wrap_row};
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};

pub struct BrowseView {
    pub widget: gtk4::Box,
    pub refresh: Rc<dyn Fn()>,
}

/// Source browse view with Popular, Latest, Search, pagination, and Global Search.
/// Cuts off a long selected item so the dropdown can shrink; the popup list keeps full names.
fn ellipsize_selected(dropdown: &gtk4::DropDown) {
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk4::ListItem>() {
            let label = gtk4::Label::builder()
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .width_chars(3)
                .build();
            item.set_child(Some(&label));
        }
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
            return;
        };
        if let Some(label) = item.child().and_downcast::<gtk4::Label>()
            && let Some(text) = item.item().and_downcast::<gtk4::StringObject>()
        {
            label.set_label(&text.string());
            label.set_tooltip_text(Some(&text.string()));
        }
    });
    dropdown.set_list_factory(dropdown.factory().as_ref());
    dropdown.set_factory(Some(&factory));
}

pub fn build_browse_view(ctx: &AppCtx) -> BrowseView {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    root.set_vexpand(true);

    let toolbar = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    toolbar.set_margin_start(16);
    toolbar.set_margin_end(16);
    toolbar.set_margin_top(12);
    toolbar.set_margin_bottom(8);

    let row1 = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let source_dd = gtk4::DropDown::new(Some(gtk4::StringList::new(&[])), gtk4::Expression::NONE);
    source_dd.set_hexpand(true);
    source_dd.set_enable_search(true);
    // Without an expression the search field is shown but filters nothing.
    source_dd.set_expression(Some(gtk4::PropertyExpression::new(
        gtk4::StringObject::static_type(),
        gtk4::Expression::NONE,
        "string",
    )));
    source_dd.set_search_match_mode(gtk4::StringFilterMatchMode::Substring);
    ellipsize_selected(&source_dd);
    row1.append(&source_dd);
    let source_adult = adult_pill();
    source_adult.add_css_class("kk-toolbar-tag");
    source_adult.set_valign(gtk4::Align::Fill);
    source_adult.set_visible(false);
    row1.append(&source_adult);

    let mode_dd = gtk4::DropDown::new(
        Some(gtk4::StringList::new(&["Popular", "Latest"])),
        gtk4::Expression::NONE,
    );
    row1.append(&mode_dd);

    let refresh_btn = gtk4::Button::builder()
        .icon_name("kk-refresh-symbolic")
        .tooltip_text("Refresh source")
        .build();
    row1.append(&refresh_btn);

    let src_settings_btn = gtk4::Button::builder()
        .icon_name("kk-settings-symbolic")
        .tooltip_text("Source settings")
        .sensitive(false)
        .build();
    row1.append(&src_settings_btn);

    let site_btn = gtk4::Button::builder()
        .icon_name("kk-open-site-symbolic")
        .tooltip_text("Open site in browser")
        .sensitive(false)
        .build();
    row1.append(&site_btn);
    toolbar.append(&row1);

    let row2 = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Search source…"));
    search.set_width_chars(4);
    search.set_hexpand(true);
    row2.append(&search);

    let search_btn = gtk4::Button::builder()
        .label("Search")
        .css_classes(["kk-cta"])
        .build();
    row2.append(&search_btn);

    let filters_btn = gtk4::Button::builder()
        .label("Filters")
        .tooltip_text("Source filters")
        .sensitive(false)
        .build();
    row2.append(&filters_btn);

    let global_btn = gtk4::Button::builder()
        .label("Global")
        .tooltip_text("Search across all loaded sources")
        .build();
    row2.append(&global_btn);
    toolbar.append(&row2);

    root.append(&toolbar);

    let spinner = gtk4::Spinner::new();
    spinner.set_visible(false);
    spinner.set_margin_bottom(4);
    root.append(&spinner);

    let (scroll, grid) = cover_grid();

    let empty = adw::StatusPage::builder()
        .icon_name("kk-search-symbolic")
        .title("No source loaded")
        .description(
            "Open Extensions to load an installed APK, or Repos to add a Mihon repository.",
        )
        .vexpand(true)
        .margin_start(12)
        .margin_end(12)
        .build();

    let stack = gtk4::Stack::new();
    stack.add_named(&scroll, Some("grid"));
    stack.add_named(&empty, Some("empty"));
    root.append(&stack);

    let pager = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    pager.set_halign(gtk4::Align::Center);
    pager.set_margin_top(10);
    pager.set_margin_bottom(10);
    pager.set_margin_start(12);
    pager.set_margin_end(12);
    let prev_btn = gtk4::Button::builder()
        .label("← Prev Page")
        .sensitive(false)
        .build();
    let page_lbl = gtk4::Label::new(Some("Page 1"));
    let next_btn = gtk4::Button::builder()
        .label("Next Page →")
        .sensitive(false)
        .build();
    pager.append(&prev_btn);
    pager.append(&page_lbl);
    pager.append(&next_btn);
    root.append(&pager);

    let sources_rc: Rc<RefCell<Vec<(String, SourceInfo)>>> = Rc::new(RefCell::new(Vec::new()));
    let filters_rc: Rc<RefCell<Vec<SourceFilter>>> = Rc::new(RefCell::new(Vec::new()));
    let active_filters_rc = Rc::new(Cell::new(false));
    let page_rc = Rc::new(Cell::new(1_i32));
    // Number of the latest page request, and what the grid shows: the query and its page.
    let request_rc = Rc::new(Cell::new(0_u64));
    let shown_rc = Rc::new(RefCell::new((String::new(), 1_i32)));
    let has_next_rc = Rc::new(Cell::new(false));
    let updating_sources = Rc::new(Cell::new(false));

    let sync_source_buttons = {
        let sources_rc = Rc::clone(&sources_rc);
        let source_dd = source_dd.clone();
        let filters_btn = filters_btn.clone();
        let src_settings_btn = src_settings_btn.clone();
        let site_btn = site_btn.clone();
        let ctx_c = ctx.clone();
        Rc::new(move || {
            let list = sources_rc.borrow();
            let sel = source_dd.selected() as usize;
            let current = list.get(sel);
            filters_btn.set_sensitive(current.is_some());
            src_settings_btn.set_sensitive(current.is_some_and(|(_, s)| s.is_configurable));
            site_btn.set_sensitive(current.is_some_and(|(_, s)| s.home_url.is_some()));
            source_adult.set_visible(current.is_some_and(|(pkg, _)| {
                ctx_c
                    .extensions
                    .borrow()
                    .iter()
                    .any(|ext| ext.package_name == *pkg && ext.is_nsfw)
            }));
        })
    };

    type WeakPageLoader = Weak<dyn Fn(i32, bool)>;
    let load_page_self: Rc<RefCell<Option<WeakPageLoader>>> = Rc::new(RefCell::new(None));
    let render_page = {
        let ctx_r = ctx.clone();
        let grid_r = grid.clone();
        let stack_r = stack.clone();
        let empty_r = empty.clone();
        let has_next_r = Rc::clone(&has_next_rc);
        let next_btn_r = next_btn.clone();
        let shown_r = Rc::clone(&shown_rc);
        Rc::new(
            move |mp: &MangasPage,
                  query_key: String,
                  page_num: i32,
                  listing_local: bool,
                  cached: bool| {
                shown_r.replace((query_key, page_num));
                has_next_r.set(mp.has_next_page);
                next_btn_r.set_sensitive(mp.has_next_page);
                while let Some(c) = grid_r.first_child() {
                    grid_r.remove(&c);
                }
                if mp.mangas.is_empty() {
                    empty_r.set_icon_name(Some("kk-search-symbolic"));
                    empty_r.set_child(gtk4::Widget::NONE);
                    if listing_local && page_num == 1 {
                        empty_r.set_title("No local titles yet");
                        empty_r.set_description(Some(
                            "Put your files in the local source folder as \
                             Title / Chapter folder or .cbz / images. \
                             Settings shows and changes the folder.",
                        ));
                    } else {
                        empty_r.set_title("No results found");
                        empty_r
                            .set_description(Some("Try a different search term, mode, or source."));
                    }
                    stack_r.set_visible_child_name("empty");
                } else {
                    stack_r.set_visible_child_name("grid");
                    for m in &mp.mangas {
                        grid_r.append(&build_manga_card(&ctx_r, m, SourceLine::Hidden));
                    }
                }
                let suffix = if cached { " (cached)" } else { "" };
                ctx_r.set_status(&format!(
                    "Loaded {}{suffix}",
                    plural(mp.mangas.len(), "item")
                ));
            },
        )
    };
    let load_page_inner: Rc<dyn Fn(i32, bool)> = {
        let ctx_c = ctx.clone();
        let sources_rc = Rc::clone(&sources_rc);
        let filters_rc = Rc::clone(&filters_rc);
        let active_filters_rc = Rc::clone(&active_filters_rc);
        let source_dd = source_dd.clone();
        let mode_dd = mode_dd.clone();
        let search = search.clone();
        let stack = stack.clone();
        let empty = empty.clone();
        let spinner = spinner.clone();
        let page_rc = Rc::clone(&page_rc);
        let has_next_rc = Rc::clone(&has_next_rc);
        let page_lbl = page_lbl.clone();
        let prev_btn = prev_btn.clone();
        let next_btn = next_btn.clone();
        let load_page_self = Rc::clone(&load_page_self);
        let render_page = Rc::clone(&render_page);

        Rc::new(move |target_page: i32, force_refresh: bool| {
            let list = sources_rc.borrow();
            let sel = source_dd.selected() as usize;
            let Some((pkg, src)) = list.get(sel).cloned() else {
                empty.set_icon_name(Some("kk-search-symbolic"));
                empty.set_title("No source loaded");
                empty.set_description(Some(
                    "Open Extensions to load an installed APK, or Repos to add a Mihon repository.",
                ));
                empty.set_child(gtk4::Widget::NONE);
                stack.set_visible_child_name("empty");
                prev_btn.set_sensitive(false);
                next_btn.set_sensitive(false);
                return;
            };
            drop(list);
            let q = search.text().trim().to_owned();
            let is_latest = mode_dd.selected() == 1;
            let use_filters = active_filters_rc.get() && !filters_rc.borrow().is_empty();
            let filter_snapshot = if use_filters {
                Some(filters_rc.borrow().clone())
            } else {
                None
            };
            let filters_json = filter_snapshot
                .as_ref()
                .and_then(|f| serde_json::to_string(f).ok())
                .unwrap_or_default();
            let page_num = target_page.max(1);
            let query_key = format!("{pkg}\n{}\n{is_latest}\n{use_filters}\n{q}", src.id);
            let listing_local = pkg == LOCAL_PACKAGE && q.is_empty() && filter_snapshot.is_none();
            let browse_key = BrowseKey {
                package_name: pkg.clone(),
                source_id: src.id.clone(),
                is_latest,
                query: q.clone(),
                filters_json,
                page: page_num,
            };

            let request = request_rc.get() + 1;
            request_rc.set(request);
            page_rc.set(page_num);
            page_lbl.set_text(&format!("Page {page_num}"));
            prev_btn.set_sensitive(page_num > 1);

            if !force_refresh
                && !listing_local
                && let Some(cached) = ctx_c.cache.get_browse(&browse_key)
            {
                spinner.stop();
                spinner.set_visible(false);
                render_page(&cached, query_key, page_num, listing_local, true);
                return;
            }

            let sidecar = ctx_c.sidecar_client();
            let pkg_c = pkg.clone();
            let src_id = src.id.clone();
            let src_home_url = src.home_url.clone();

            spinner.set_visible(true);
            spinner.start();
            next_btn.set_sensitive(false);
            ctx_c.set_status(&format!("Loading {}…", src.name));

            let ctx_done = ctx_c.clone();
            let stack_c = stack.clone();
            let empty_c = empty.clone();
            let spinner_c = spinner.clone();
            let has_next_c = Rc::clone(&has_next_rc);
            let next_btn_c = next_btn.clone();
            let request_c = Rc::clone(&request_rc);
            let page_c = Rc::clone(&page_rc);
            let shown_c = Rc::clone(&shown_rc);
            let page_lbl_c = page_lbl.clone();
            let prev_btn_c = prev_btn.clone();
            let lp_self_c = Rc::clone(&load_page_self);
            let sources_check = Rc::clone(&sources_rc);
            let source_dd_check = source_dd.clone();
            let mode_dd_check = mode_dd.clone();
            let search_check = search.clone();
            let active_filters_check = Rc::clone(&active_filters_rc);
            let filters_check = Rc::clone(&filters_rc);
            let render_done = Rc::clone(&render_page);
            spawn_bg(
                move || {
                    if !q.is_empty() || filter_snapshot.is_some() {
                        sidecar.search_with_filters(
                            &pkg_c,
                            &src_id,
                            &q,
                            page_num,
                            filter_snapshot.as_deref(),
                        )
                    } else if is_latest {
                        sidecar.latest(&pkg_c, &src_id, page_num)
                    } else {
                        sidecar.popular(&pkg_c, &src_id, page_num)
                    }
                },
                move |res| {
                    // A newer request owns the grid, the spinner and the page buttons.
                    if request_c.get() != request {
                        return;
                    }
                    spinner_c.stop();
                    spinner_c.set_visible(false);
                    match res {
                        Ok(mp) => {
                            if !listing_local {
                                ctx_done.cache.put_browse(browse_key, mp.clone());
                            }
                            render_done(&mp, query_key, page_num, listing_local, false);
                        }
                        Err(err) => {
                            let same_listing = {
                                let expected = query_key.clone();
                                Rc::new(move || {
                                    let list = sources_check.borrow();
                                    let Some((cur_pkg, cur_src)) =
                                        list.get(source_dd_check.selected() as usize)
                                    else {
                                        return false;
                                    };
                                    let cur_q = search_check.text().trim().to_owned();
                                    let cur_latest = mode_dd_check.selected() == 1;
                                    let cur_filters = active_filters_check.get()
                                        && !filters_check.borrow().is_empty();
                                    format!(
                                        "{cur_pkg}\n{}\n{cur_latest}\n{cur_filters}\n{cur_q}",
                                        cur_src.id
                                    ) == expected
                                })
                            };

                            if let Some(challenge) = challenge_of(&err).cloned() {
                                empty_c.set_icon_name(Some("kk-open-site-symbolic"));
                                empty_c.set_title(&format!(
                                    "{} wants to check your browser",
                                    challenge.host
                                ));
                                empty_c.set_description(Some(
                                    "Pass the check in a browser window. KomaKit then loads the page again.",
                                ));
                                let solve_btn = gtk4::Button::builder()
                                    .label("Solve in browser")
                                    .css_classes(["kk-cta"])
                                    .halign(gtk4::Align::Center)
                                    .build();
                                let ctx_btn = ctx_done.clone();
                                let lp_weak = Rc::clone(&lp_self_c);
                                solve_btn.connect_clicked(move |_| {
                                    let lp_weak = Rc::clone(&lp_weak);
                                    let same = Rc::clone(&same_listing);
                                    browser_session::solve(
                                        &ctx_btn,
                                        challenge.clone(),
                                        move || {
                                            if same()
                                                && let Some(lp) = lp_weak
                                                    .borrow()
                                                    .as_ref()
                                                    .and_then(Weak::upgrade)
                                            {
                                                lp(page_num, true);
                                            }
                                        },
                                    );
                                });
                                empty_c.set_child(Some(&solve_btn));
                                stack_c.set_visible_child_name("empty");
                                prev_btn_c.set_sensitive(false);
                                next_btn_c.set_sensitive(false);
                                ctx_done.set_status("Browser check required");
                                return;
                            }

                            if err.to_string().to_ascii_lowercase().contains("webview")
                                && let Some(home_url) = src_home_url
                            {
                                empty_c.set_icon_name(Some("kk-open-site-symbolic"));
                                empty_c.set_title("This source needs its website");
                                empty_c.set_description(Some(
                                    "Open the site in a browser window, then press Done. KomaKit then loads the page again.",
                                ));
                                let open_btn = gtk4::Button::builder()
                                    .label("Open site in browser")
                                    .css_classes(["kk-cta"])
                                    .halign(gtk4::Align::Center)
                                    .build();
                                let ctx_btn = ctx_done.clone();
                                let lp_weak = Rc::clone(&lp_self_c);
                                open_btn.connect_clicked(move |_| {
                                    let lp_weak = Rc::clone(&lp_weak);
                                    let same = Rc::clone(&same_listing);
                                    browser_session::open_site(&ctx_btn, &home_url, move || {
                                        if same()
                                            && let Some(lp) =
                                                lp_weak.borrow().as_ref().and_then(Weak::upgrade)
                                        {
                                            lp(page_num, true);
                                        }
                                    });
                                });
                                empty_c.set_child(Some(&open_btn));
                                stack_c.set_visible_child_name("empty");
                                prev_btn_c.set_sensitive(false);
                                next_btn_c.set_sensitive(false);
                                ctx_done.set_status("Website sign-in required");
                                return;
                            }

                            ctx_done.toast(&format!("Browse error: {err}"));
                            ctx_done.set_status("Browse failed");
                            // A failed page turn leaves the old page showing; for a new source
                            // or search the old page number means nothing.
                            let (shown_key, shown_page) = shown_c.borrow().clone();
                            if shown_key == query_key {
                                page_c.set(shown_page);
                                page_lbl_c.set_text(&format!("Page {}", page_c.get()));
                                prev_btn_c.set_sensitive(page_c.get() > 1);
                                next_btn_c.set_sensitive(has_next_c.get());
                            }
                        }
                    }
                },
            );
        })
    };
    *load_page_self.borrow_mut() = Some(Rc::downgrade(&load_page_inner));
    let load_page: Rc<dyn Fn(i32)> = {
        let inner = Rc::clone(&load_page_inner);
        Rc::new(move |page| inner(page, false))
    };

    // Jump straight to the dedicated Global Search view (carrying any typed query).
    {
        let ctx_c = ctx.clone();
        let search = search.clone();
        global_btn.connect_clicked(move |_| {
            let q = search.text().trim().to_owned();
            let opt = (!q.is_empty()).then_some(q);
            ctx_c.open_global_search(opt);
        });
    }

    let reset_filters: Rc<dyn Fn()> = {
        let filters_c = Rc::clone(&filters_rc);
        let active_c = Rc::clone(&active_filters_rc);
        let filters_btn = filters_btn.clone();
        Rc::new(move || {
            filters_c.borrow_mut().clear();
            active_c.set(false);
            filters_btn.set_label("Filters");
            filters_btn.remove_css_class("suggested-action");
        })
    };

    // Package and source id. Kept while the list is empty, so the choice survives a sidecar restart.
    let selected_source: Rc<RefCell<Option<(String, String)>>> = Rc::new(RefCell::new(None));

    let refresh_fn: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let sources_rc = Rc::clone(&sources_rc);
        let selected_source = Rc::clone(&selected_source);
        let source_dd = source_dd.clone();
        let stack = stack.clone();
        let empty = empty.clone();
        let page_rc = Rc::clone(&page_rc);
        let updating = Rc::clone(&updating_sources);
        let sync_btns = Rc::clone(&sync_source_buttons);
        let reset_filters = Rc::clone(&reset_filters);
        let lp = Rc::clone(&load_page);
        Rc::new(move || {
            let was_empty = sources_rc.borrow().is_empty();
            let mut list = Vec::new();
            let mut labels = Vec::new();
            let disabled = ctx_c.data.borrow().disabled_sources.clone();
            for ext in ctx_c.extensions.borrow().iter() {
                for src in &ext.sources {
                    if disabled.contains(&src.id) {
                        continue;
                    }
                    labels.push(format!("{} [{}]", src.name, src.lang));
                    list.push((ext.package_name.clone(), src.clone()));
                }
            }
            let str_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            let kept = selected_source
                .borrow()
                .as_ref()
                .and_then(|(pkg, id)| list.iter().position(|(p, src)| p == pkg && src.id == *id));
            // The local source is listed first and always there, so it is only the
            // default until an extension has loaded.
            let selected = kept.or_else(|| {
                list.iter()
                    .position(|(pkg, _)| pkg != LOCAL_PACKAGE)
                    .or((!list.is_empty()).then_some(0))
            });
            updating.set(true);
            // A new model resets the selection to the first source.
            source_dd.set_model(Some(&gtk4::StringList::new(&str_refs)));
            if let Some(idx) = selected {
                source_dd.set_selected(idx as u32);
            }
            updating.set(false);
            let shown = selected.map(|idx| (list[idx].0.clone(), list[idx].1.id.clone()));
            *sources_rc.borrow_mut() = list;
            let Some(shown) = shown else {
                empty.set_icon_name(Some("kk-search-symbolic"));
                empty.set_title("No source loaded");
                empty.set_description(Some(
                    "Open Extensions to load an installed APK, or Repos to add a Mihon repository.",
                ));
                empty.set_child(gtk4::Widget::NONE);
                stack.set_visible_child_name("empty");
                sync_btns();
                return;
            };
            // Its folder may have changed, and listing it again is cheap.
            let is_local = shown.0 == LOCAL_PACKAGE;
            if kept.is_none() {
                selected_source.replace((!is_local).then_some(shown));
                reset_filters();
            }
            sync_btns();
            if kept.is_none()
                || is_local
                || was_empty
                || stack.visible_child_name().as_deref() == Some("empty")
            {
                lp(if kept.is_some() { page_rc.get() } else { 1 });
            }
        })
    };

    {
        let lp = Rc::clone(&load_page);
        search_btn.connect_clicked(move |_| lp(1));
    }
    {
        let lp = Rc::clone(&load_page);
        search.connect_activate(move |_| lp(1));
    }
    {
        let lp = Rc::clone(&load_page_inner);
        let ctx_r = ctx.clone();
        let sources_r = Rc::clone(&sources_rc);
        let source_dd_r = source_dd.clone();
        refresh_btn.connect_clicked(move |_| {
            if let Some((pkg, src)) = sources_r
                .borrow()
                .get(source_dd_r.selected() as usize)
                .cloned()
            {
                ctx_r.cache.invalidate_browse_source(&pkg, &src.id);
            }
            lp(1, true);
        });
    }
    {
        let lp = Rc::clone(&load_page);
        mode_dd.connect_selected_notify(move |_| lp(1));
    }
    {
        let lp = Rc::clone(&load_page);
        let sources_c = Rc::clone(&sources_rc);
        let sync_btns = Rc::clone(&sync_source_buttons);
        let updating = Rc::clone(&updating_sources);
        source_dd.connect_selected_notify(move |dd| {
            if updating.get() {
                return;
            }
            let picked = sources_c
                .borrow()
                .get(dd.selected() as usize)
                .map(|(pkg, src)| (pkg.clone(), src.id.clone()));
            if picked.is_some() {
                selected_source.replace(picked);
                reset_filters();
                sync_btns();
                lp(1);
            }
        });
    }
    {
        let ctx_c = ctx.clone();
        let sources_c = Rc::clone(&sources_rc);
        let source_dd_c = source_dd.clone();
        let filters_c = Rc::clone(&filters_rc);
        let active_c = Rc::clone(&active_filters_rc);
        let filters_btn_c = filters_btn.clone();
        let lp = Rc::clone(&load_page);
        filters_btn.connect_clicked(move |_| {
            let Some((pkg, src)) = sources_c
                .borrow()
                .get(source_dd_c.selected() as usize)
                .cloned()
            else {
                return;
            };
            let existing = filters_c.borrow().clone();
            if !existing.is_empty() {
                open_filters_dialog(
                    &ctx_c,
                    &src.name,
                    existing,
                    Rc::clone(&filters_c),
                    Rc::clone(&active_c),
                    filters_btn_c.clone(),
                    Rc::clone(&lp),
                );
                return;
            }
            let sc = ctx_c.sidecar_client();
            let ctx_done = ctx_c.clone();
            let filters_done = Rc::clone(&filters_c);
            let active_done = Rc::clone(&active_c);
            let btn_done = filters_btn_c.clone();
            let lp_done = Rc::clone(&lp);
            let src_name = src.name.clone();
            let asked = (pkg.clone(), src.id.clone());
            let sources_done = Rc::clone(&sources_c);
            let source_dd_done = source_dd_c.clone();
            spawn_bg(
                move || sc.filters(&pkg, &src.id),
                move |res| {
                    let still_selected = sources_done
                        .borrow()
                        .get(source_dd_done.selected() as usize)
                        .is_some_and(|(pkg, src)| *pkg == asked.0 && src.id == asked.1);
                    // Another source was picked meanwhile, or a second click already got here.
                    if !still_selected || !filters_done.borrow().is_empty() {
                        return;
                    }
                    match res {
                        Ok(list) if !list.is_empty() => {
                            *filters_done.borrow_mut() = list.clone();
                            open_filters_dialog(
                                &ctx_done,
                                &src_name,
                                list,
                                filters_done,
                                active_done,
                                btn_done,
                                lp_done,
                            );
                        }
                        Ok(_) => ctx_done.toast(&format!("{src_name} exposes no filters")),
                        Err(err) => ctx_done.toast(&format!("Failed to load filters: {err}")),
                    }
                },
            );
        });
    }
    {
        let ctx_c = ctx.clone();
        let sources_c = Rc::clone(&sources_rc);
        let source_dd_c = source_dd.clone();
        src_settings_btn.connect_clicked(move |_| {
            let Some((pkg, src)) = sources_c
                .borrow()
                .get(source_dd_c.selected() as usize)
                .cloned()
            else {
                return;
            };
            show_source_settings_pane(&ctx_c, pkg, src);
        });
    }
    {
        let ctx_c = ctx.clone();
        let sources_c = Rc::clone(&sources_rc);
        let source_dd_c = source_dd.clone();
        let lp_weak = Rc::downgrade(&load_page);
        site_btn.connect_clicked(move |_| {
            let Some((pkg, src)) = sources_c
                .borrow()
                .get(source_dd_c.selected() as usize)
                .cloned()
            else {
                return;
            };
            let Some(url) = src.home_url.as_deref() else {
                return;
            };
            let sources_done = Rc::clone(&sources_c);
            let source_dd_done = source_dd_c.clone();
            let lp_weak = lp_weak.clone();
            let src_id = src.id;
            browser_session::open_site(&ctx_c, url, move || {
                let still_shown = sources_done
                    .borrow()
                    .get(source_dd_done.selected() as usize)
                    .is_some_and(|(p, s)| *p == pkg && s.id == src_id);
                if still_shown && let Some(lp) = lp_weak.upgrade() {
                    lp(1);
                }
            });
        });
    }
    {
        let lp = Rc::clone(&load_page);
        let p = Rc::clone(&page_rc);
        prev_btn.connect_clicked(move |_| {
            let cur = p.get();
            if cur > 1 {
                lp(cur - 1);
            }
        });
    }
    {
        let lp = Rc::clone(&load_page);
        let p = Rc::clone(&page_rc);
        let hn = Rc::clone(&has_next_rc);
        next_btn.connect_clicked(move |_| {
            if hn.get() {
                lp(p.get() + 1);
            }
        });
    }

    refresh_fn();
    BrowseView {
        widget: root,
        refresh: refresh_fn,
    }
}

fn open_filters_dialog(
    ctx: &AppCtx,
    source_name: &str,
    filters: Vec<SourceFilter>,
    filters_rc: Rc<RefCell<Vec<SourceFilter>>>,
    active_rc: Rc<Cell<bool>>,
    filters_btn: gtk4::Button,
    load_page: Rc<dyn Fn(i32)>,
) {
    let win = gtk4::Window::builder()
        .title(format!("Filters — {source_name}"))
        .transient_for(&ctx.window)
        .modal(true)
        .default_width(440)
        .default_height(560)
        .build();

    let draft = Rc::new(RefCell::new(filters));
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let header = adw::HeaderBar::new();
    let reset_btn = gtk4::Button::with_label("Reset");
    let apply_btn = gtk4::Button::builder()
        .label("Apply")
        .css_classes(["suggested-action"])
        .build();
    header.pack_start(&reset_btn);
    header.pack_end(&apply_btn);
    root.append(&header);

    let list_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    list_box.set_margin_start(16);
    list_box.set_margin_end(16);
    list_box.set_margin_top(12);
    list_box.set_margin_bottom(12);

    let len = draft.borrow().len();
    for i in 0..len {
        let f = draft.borrow()[i].clone();
        append_filter_widget(&list_box, &f, Rc::clone(&draft), vec![i]);
    }

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&list_box)
        .build();
    root.append(&scroll);
    win.set_child(Some(&root));

    {
        let win_c = win.clone();
        let filters_c = Rc::clone(&filters_rc);
        let active_c = Rc::clone(&active_rc);
        let btn_c = filters_btn.clone();
        let lp = Rc::clone(&load_page);
        reset_btn.connect_clicked(move |_| {
            filters_c.borrow_mut().clear();
            active_c.set(false);
            btn_c.set_label("Filters");
            btn_c.remove_css_class("suggested-action");
            win_c.close();
            lp(1);
        });
    }
    {
        let win_c = win.clone();
        let draft_c = Rc::clone(&draft);
        let filters_c = Rc::clone(&filters_rc);
        let active_c = Rc::clone(&active_rc);
        let btn_c = filters_btn;
        let lp = load_page;
        apply_btn.connect_clicked(move |_| {
            *filters_c.borrow_mut() = draft_c.borrow().clone();
            active_c.set(true);
            btn_c.set_label("Filters •");
            btn_c.add_css_class("suggested-action");
            win_c.close();
            lp(1);
        });
    }

    win.present();
}

fn filter_at_mut<'a>(
    filters: &'a mut [SourceFilter],
    path: &[usize],
) -> Option<&'a mut SourceFilter> {
    let (&first, rest) = path.split_first()?;
    let item = filters.get_mut(first)?;
    if rest.is_empty() {
        Some(item)
    } else {
        filter_at_mut(&mut item.children, rest)
    }
}

fn append_filter_widget(
    container: &gtk4::Box,
    filter: &SourceFilter,
    draft: Rc<RefCell<Vec<SourceFilter>>>,
    path: Vec<usize>,
) {
    match filter.kind.as_str() {
        "HEADER" => {
            let lbl = gtk4::Label::new(Some(&filter.name));
            lbl.set_xalign(0.0);
            lbl.add_css_class("heading");
            lbl.set_margin_top(6);
            container.append(&lbl);
        }
        "SEPARATOR" => {
            container.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
        }
        "TEXT" => {
            let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            let lbl = gtk4::Label::new(Some(&filter.name));
            lbl.set_xalign(0.0);
            lbl.add_css_class("caption");
            lbl.add_css_class("dim-label");
            let entry = gtk4::Entry::new();
            entry.set_text(filter.text.as_deref().unwrap_or_default());
            entry.connect_changed(move |e| {
                if let Some(f) = filter_at_mut(&mut draft.borrow_mut(), &path) {
                    f.text = Some(e.text().to_string());
                }
            });
            row.append(&lbl);
            row.append(&entry);
            container.append(&row);
        }
        "CHECKBOX" => {
            let cb = gtk4::CheckButton::with_label(&filter.name);
            cb.set_active(filter.checked.unwrap_or(false));
            cb.connect_toggled(move |c| {
                if let Some(f) = filter_at_mut(&mut draft.borrow_mut(), &path) {
                    f.checked = Some(c.is_active());
                }
            });
            container.append(&cb);
        }
        "TRISTATE" => {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let lbl = gtk4::Label::new(Some(&filter.name));
            lbl.set_xalign(0.0);
            lbl.set_hexpand(true);
            let dd = gtk4::DropDown::new(
                Some(gtk4::StringList::new(&["Any", "Include", "Exclude"])),
                gtk4::Expression::NONE,
            );
            dd.set_selected(filter.tri_state.unwrap_or(0).clamp(0, 2) as u32);
            dd.connect_selected_notify(move |d| {
                if let Some(f) = filter_at_mut(&mut draft.borrow_mut(), &path) {
                    f.tri_state = Some(d.selected() as i32);
                }
            });
            row.append(&lbl);
            row.append(&dd);
            container.append(&row);
        }
        "SELECT" => {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let lbl = gtk4::Label::new(Some(&filter.name));
            lbl.set_xalign(0.0);
            lbl.set_hexpand(true);
            let refs: Vec<&str> = filter.values.iter().map(String::as_str).collect();
            let dd =
                gtk4::DropDown::new(Some(gtk4::StringList::new(&refs)), gtk4::Expression::NONE);
            dd.set_selected(filter.selected.unwrap_or(0) as u32);
            dd.connect_selected_notify(move |d| {
                if let Some(f) = filter_at_mut(&mut draft.borrow_mut(), &path) {
                    f.selected = Some(d.selected() as usize);
                }
            });
            row.append(&lbl);
            row.append(&dd);
            container.append(&row);
        }
        "SORT" => {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let lbl = gtk4::Label::new(Some(&filter.name));
            lbl.set_xalign(0.0);
            lbl.set_hexpand(true);
            let refs: Vec<&str> = filter.values.iter().map(String::as_str).collect();
            let dd =
                gtk4::DropDown::new(Some(gtk4::StringList::new(&refs)), gtk4::Expression::NONE);
            if let Some(idx) = filter.sort_index {
                dd.set_selected(idx as u32);
            }
            let asc_btn = gtk4::ToggleButton::with_label(if filter.sort_asc.unwrap_or(false) {
                "Asc"
            } else {
                "Desc"
            });
            asc_btn.set_active(filter.sort_asc.unwrap_or(false));
            let draft_dd = Rc::clone(&draft);
            let path_dd = path.clone();
            let asc_for_dd = asc_btn.clone();
            dd.connect_selected_notify(move |d| {
                if let Some(f) = filter_at_mut(&mut draft_dd.borrow_mut(), &path_dd) {
                    f.sort_index = Some(d.selected() as usize);
                    f.sort_asc = Some(asc_for_dd.is_active());
                }
            });
            let dd_for_asc = dd.clone();
            asc_btn.connect_toggled(move |b| {
                b.set_label(if b.is_active() { "Asc" } else { "Desc" });
                if let Some(f) = filter_at_mut(&mut draft.borrow_mut(), &path) {
                    f.sort_index = Some(dd_for_asc.selected() as usize);
                    f.sort_asc = Some(b.is_active());
                }
            });
            row.append(&lbl);
            row.append(&dd);
            row.append(&asc_btn);
            container.append(&row);
        }
        "GROUP" => {
            let exp = gtk4::Expander::new(Some(&filter.name));
            let inner = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            inner.set_margin_start(12);
            inner.set_margin_top(4);
            for (child_idx, child) in filter.children.iter().enumerate() {
                let mut child_path = path.clone();
                child_path.push(child_idx);
                append_filter_widget(&inner, child, Rc::clone(&draft), child_path);
            }
            exp.set_child(Some(&inner));
            container.append(&exp);
        }
        _ => {}
    }
}

fn format_multi_select_summary(
    selected: &BTreeSet<String>,
    entries: &[String],
    entry_values: &[String],
    fallback_summary: Option<&str>,
) -> String {
    let base = if selected.is_empty() {
        "None selected".to_owned()
    } else {
        let labels: Vec<&str> = selected
            .iter()
            .map(|val| {
                entry_values
                    .iter()
                    .position(|v| v == val)
                    .and_then(|idx| entries.get(idx))
                    .map_or(val.as_str(), String::as_str)
            })
            .collect();
        if labels.len() <= 3 {
            labels.join(", ")
        } else {
            format!("{}, + {} more", labels[..3].join(", "), labels.len() - 3)
        }
    };
    match fallback_summary
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains("%s"))
    {
        Some(extra) => format!("{base} • {extra}"),
        None => base,
    }
}

fn clear_box(container: &gtk4::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn show_source_settings_pane(ctx: &AppCtx, pkg: String, src: SourceInfo) {
    let ext_name = src.name.clone();
    show_extension_settings_pane(ctx, ext_name, pkg, vec![src]);
}

/// Extension Info pane with per-source (per-language) enable/disable toggles and settings.
fn show_extension_info_pane(ctx: &AppCtx, ext: ExtensionInfo, on_closed: Option<Rc<dyn Fn()>>) {
    let nav = adw::NavigationView::new();
    nav.set_hexpand(true);
    nav.set_vexpand(true);

    let tv = adw::ToolbarView::new();
    tv.set_hexpand(true);
    tv.set_vexpand(true);

    let header = adw::HeaderBar::new();
    header.add_css_class("kk-headerbar");
    header.set_show_back_button(false);
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    header.set_title_widget(Some(&adw::WindowTitle::new(
        "Extension info",
        &ext.package_name,
    )));
    let close_btn = gtk4::Button::builder()
        .icon_name("kk-close-symbolic")
        .css_classes(["flat"])
        .tooltip_text("Close extension info")
        .build();
    {
        let ctx_cl = ctx.clone();
        close_btn.connect_clicked(move |_| ctx_cl.close_right_pane());
    }
    header.pack_end(&close_btn);
    tv.add_top_bar(&header);

    let scroller = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .build();
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
    body.set_hexpand(true);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_top(16);
    body.set_margin_bottom(16);

    let total = ext.sources.len();
    let unique_langs: BTreeSet<&str> = ext.sources.iter().map(|s| s.lang.as_str()).collect();
    let lang_label = if unique_langs.len() > 1 {
        "Multi".to_owned()
    } else if let Some(first) = ext.sources.first() {
        language_display_name(&first.lang)
    } else {
        "Unknown".to_owned()
    };

    let format_meta = {
        let ver = ext.version_name.clone();
        let lang_label = lang_label.clone();
        move |enabled: usize| -> String {
            format!("v{ver} • {lang_label} • {enabled}/{total} sources enabled")
        }
    };

    let initial_enabled = {
        let disabled = &ctx.data.borrow().disabled_sources;
        ext.sources
            .iter()
            .filter(|s| !disabled.contains(&s.id))
            .count()
    };

    // Header summary card
    let header_list = gtk4::ListBox::new();
    header_list.add_css_class("kk-flat-list");
    header_list.set_selection_mode(gtk4::SelectionMode::None);
    let header_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    header_box.set_margin_start(16);
    header_box.set_margin_end(16);
    header_box.set_margin_top(14);
    header_box.set_margin_bottom(14);

    let title_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let title_lbl = gtk4::Label::builder()
        .label(ext.display_name())
        .css_classes(["title-2"])
        .xalign(0.0)
        .wrap(true)
        .hexpand(true)
        .build();
    title_row.append(&title_lbl);
    if ext.is_nsfw {
        title_row.append(&adult_pill());
    }
    header_box.append(&title_row);

    let pkg_lbl = gtk4::Label::builder()
        .label(&ext.package_name)
        .css_classes(["dim-label", "caption"])
        .xalign(0.0)
        .selectable(true)
        .build();
    header_box.append(&pkg_lbl);

    let meta_lbl = Rc::new(
        gtk4::Label::builder()
            .label(format_meta(initial_enabled))
            .css_classes(["dim-label", "kk-tnum"])
            .xalign(0.0)
            .wrap(true)
            .build(),
    );
    header_box.append(meta_lbl.as_ref());
    header_list.append(&header_box);
    body.append(&header_list);

    let source_ids: Vec<String> = ext.sources.iter().map(|s| s.id.clone()).collect();
    let count_enabled = {
        let ctx_c = ctx.clone();
        let ids = source_ids.clone();
        let meta_lbl = Rc::clone(&meta_lbl);
        let fmt_meta = format_meta;
        Rc::new(move || {
            let disabled = &ctx_c.data.borrow().disabled_sources;
            let enabled = ids.iter().filter(|id| !disabled.contains(*id)).count();
            meta_lbl.set_label(&fmt_meta(enabled));
        })
    };

    struct SourceRowItem {
        row: adw::ActionRow,
        haystack: String,
        switch: gtk4::Switch,
    }

    let syncing = Rc::new(Cell::new(false));
    let rows_meta: Rc<RefCell<Vec<SourceRowItem>>> = Rc::new(RefCell::new(Vec::new()));

    // Bulk controls row (when extension ships multiple sources)
    if ext.sources.len() > 1 {
        let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let filter_entry = gtk4::SearchEntry::new();
        filter_entry.set_placeholder_text(Some("Filter languages or sources…"));
        filter_entry.set_hexpand(true);
        let enable_all_btn = gtk4::Button::with_label("Enable All");
        let disable_all_btn = gtk4::Button::with_label("Disable All");
        controls.append(&filter_entry);
        controls.append(&enable_all_btn);
        controls.append(&disable_all_btn);
        body.append(&controls);

        let rows_f = Rc::clone(&rows_meta);
        filter_entry.connect_search_changed(move |entry| {
            let q = entry.text().trim().to_lowercase();
            for item in rows_f.borrow().iter() {
                item.row
                    .set_visible(q.is_empty() || item.haystack.contains(&q));
            }
        });

        let apply_all = {
            let ctx_c = ctx.clone();
            let ids = source_ids.clone();
            let rows_c = Rc::clone(&rows_meta);
            let syncing = Rc::clone(&syncing);
            let count_enabled = Rc::clone(&count_enabled);
            move |enable: bool| {
                {
                    let mut data = ctx_c.data.borrow_mut();
                    for id in &ids {
                        if enable {
                            data.disabled_sources.remove(id);
                        } else {
                            data.disabled_sources.insert(id.clone());
                        }
                    }
                }
                ctx_c.persist();
                syncing.set(true);
                for item in rows_c.borrow().iter() {
                    item.switch.set_active(enable);
                }
                syncing.set(false);
                count_enabled();
                ctx_c.refresh_browse();
                ctx_c.refresh_global_search();
            }
        };

        {
            let apply = apply_all.clone();
            enable_all_btn.connect_clicked(move |_| apply(true));
        }
        {
            let apply = apply_all;
            disable_all_btn.connect_clicked(move |_| apply(false));
        }
    }

    // Sources list
    let list = gtk4::ListBox::new();
    list.add_css_class("kk-flat-list");
    list.set_selection_mode(gtk4::SelectionMode::None);

    let mut sorted_sources = ext.sources.clone();
    sorted_sources.sort_by(|a, b| {
        (
            language_display_name(&a.lang).to_lowercase(),
            a.name.to_lowercase(),
            &a.id,
        )
            .cmp(&(
                language_display_name(&b.lang).to_lowercase(),
                b.name.to_lowercase(),
                &b.id,
            ))
    });

    let multi = sorted_sources.len() > 1;
    let disabled_snapshot = ctx.data.borrow().disabled_sources.clone();
    for src in sorted_sources {
        let lang_name = language_display_name(&src.lang);
        let (title, subtitle) = if multi {
            (lang_name.clone(), format!("{} • {}", src.name, src.lang))
        } else {
            (src.name.clone(), format!("{} ({})", lang_name, src.lang))
        };
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&title))
            .subtitle(glib::markup_escape_text(&subtitle))
            .css_classes(["kk-flat-row"])
            .build();

        if src.is_configurable {
            let gear_btn = gtk4::Button::from_icon_name("emblem-system-symbolic");
            gear_btn.add_css_class("flat");
            gear_btn.set_valign(gtk4::Align::Center);
            gear_btn.set_tooltip_text(Some("Source settings"));
            let ctx_s = ctx.clone();
            let pkg_s = ext.package_name.clone();
            let src_s = src.clone();
            let nav_c = nav.clone();
            let page_title = if multi {
                format!("{} ({}) Settings", src.name, src.lang.to_uppercase())
            } else {
                format!("{} Settings", src.name)
            };
            gear_btn.connect_clicked(move |_| {
                let settings_tv = adw::ToolbarView::new();
                settings_tv.set_hexpand(true);
                settings_tv.set_vexpand(true);
                let settings_header = adw::HeaderBar::new();
                settings_header.add_css_class("kk-headerbar");
                settings_header.set_show_back_button(false);
                settings_header.set_show_start_title_buttons(false);
                settings_header.set_show_end_title_buttons(false);
                settings_header.set_title_widget(Some(&adw::WindowTitle::new(&page_title, &pkg_s)));
                let back_btn = gtk4::Button::builder()
                    .icon_name("kk-back-symbolic")
                    .css_classes(["flat"])
                    .tooltip_text("Back to extension info")
                    .build();
                {
                    let nav_pop = nav_c.clone();
                    back_btn.connect_clicked(move |_| {
                        nav_pop.pop();
                    });
                }
                settings_header.pack_start(&back_btn);
                let close_settings_btn = gtk4::Button::builder()
                    .icon_name("kk-close-symbolic")
                    .css_classes(["flat"])
                    .tooltip_text("Close extension info")
                    .build();
                {
                    let ctx_cl = ctx_s.clone();
                    close_settings_btn.connect_clicked(move |_| ctx_cl.close_right_pane());
                }
                settings_header.pack_end(&close_settings_btn);
                settings_tv.add_top_bar(&settings_header);
                let content =
                    build_extension_settings_body(&ctx_s, pkg_s.clone(), vec![src_s.clone()]);
                settings_tv.set_content(Some(&content));
                let settings_page = adw::NavigationPage::builder()
                    .title(&page_title)
                    .child(&settings_tv)
                    .build();
                nav_c.push(&settings_page);
            });
            row.add_suffix(&gear_btn);
        }

        let sw = gtk4::Switch::builder()
            .valign(gtk4::Align::Center)
            .active(!disabled_snapshot.contains(&src.id))
            .build();
        let ctx_t = ctx.clone();
        let src_id = src.id.clone();
        let syncing_c = Rc::clone(&syncing);
        let count_enabled_c = Rc::clone(&count_enabled);
        sw.connect_state_set(move |_, state| {
            if syncing_c.get() {
                return glib::Propagation::Proceed;
            }
            {
                let mut data = ctx_t.data.borrow_mut();
                if state {
                    data.disabled_sources.remove(&src_id);
                } else {
                    data.disabled_sources.insert(src_id.clone());
                }
            }
            ctx_t.persist();
            count_enabled_c();
            ctx_t.refresh_browse();
            ctx_t.refresh_global_search();
            glib::Propagation::Proceed
        });
        row.add_suffix(&sw);

        let haystack = format!("{} {} {}", lang_name, src.lang, src.name).to_lowercase();
        rows_meta.borrow_mut().push(SourceRowItem {
            row: row.clone(),
            haystack,
            switch: sw,
        });
        list.append(&row);
    }

    body.append(&list);
    scroller.set_child(Some(&body));
    tv.set_content(Some(&scroller));
    let info_page = adw::NavigationPage::builder()
        .title("Extension info")
        .child(&tv)
        .build();
    nav.add(&info_page);

    if let Some(cb) = on_closed {
        let called = Cell::new(false);
        nav.connect_unmap(move |_| {
            if !called.replace(true) {
                cb();
            }
        });
    }
    ctx.show_details_pane(&nav);
}

fn show_extension_settings_pane(
    ctx: &AppCtx,
    ext_name: String,
    pkg: String,
    sources: Vec<SourceInfo>,
) {
    let tv = adw::ToolbarView::new();
    tv.set_hexpand(true);
    tv.set_vexpand(true);
    let header = adw::HeaderBar::new();
    header.add_css_class("kk-headerbar");
    header.set_show_back_button(false);
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    header.set_title_widget(Some(&adw::WindowTitle::new(
        &format!("{ext_name} Settings"),
        &pkg,
    )));
    let close_btn = gtk4::Button::builder()
        .icon_name("kk-close-symbolic")
        .css_classes(["flat"])
        .tooltip_text("Close settings")
        .build();
    {
        let ctx_cl = ctx.clone();
        close_btn.connect_clicked(move |_| ctx_cl.close_right_pane());
    }
    header.pack_end(&close_btn);
    tv.add_top_bar(&header);
    let scroller = build_extension_settings_body(ctx, pkg, sources);
    tv.set_content(Some(&scroller));
    ctx.show_details_pane(&tv);
}

fn build_extension_settings_body(
    ctx: &AppCtx,
    pkg: String,
    sources: Vec<SourceInfo>,
) -> gtk4::ScrolledWindow {
    let scroller = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .build();
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
    body.set_hexpand(true);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_top(12);
    body.set_margin_bottom(16);

    let prefs_box = gtk4::Box::new(gtk4::Orientation::Vertical, 16);

    type LoadPrefsFn = Rc<dyn Fn(String)>;
    let load_slot: Rc<RefCell<Option<LoadPrefsFn>>> = Rc::new(RefCell::new(None));
    let load_prefs: LoadPrefsFn = {
        let ctx_l = ctx.clone();
        let pkg_l = pkg.clone();
        let prefs_box_l = prefs_box.clone();
        let load_slot_l = Rc::clone(&load_slot);
        Rc::new(move |source_id: String| {
            clear_box(&prefs_box_l);
            let loading = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            loading.set_halign(gtk4::Align::Start);
            let spinner = gtk4::Spinner::builder().spinning(true).build();
            let loading_lbl = gtk4::Label::new(Some("Loading settings…"));
            loading_lbl.add_css_class("dim-label");
            loading.append(&spinner);
            loading.append(&loading_lbl);
            prefs_box_l.append(&loading);

            let sc = ctx_l.sidecar_client();
            let pkg_req = pkg_l.clone();
            let src_req = source_id.clone();
            let pkg_render = pkg_l.clone();
            let src_render = source_id.clone();
            let ctx_done = ctx_l.clone();
            let box_done = prefs_box_l.clone();
            let slot_done = Rc::clone(&load_slot_l);
            spawn_bg(
                move || sc.source_prefs(&pkg_req, &src_req),
                move |res| {
                    clear_box(&box_done);
                    match res {
                        Ok(reply) if !reply.configurable => {
                            let lbl =
                                gtk4::Label::new(Some("This source has no configurable settings."));
                            lbl.set_xalign(0.0);
                            lbl.set_wrap(true);
                            lbl.add_css_class("dim-label");
                            box_done.append(&lbl);
                        }
                        Ok(reply) if reply.prefs.is_empty() => {
                            let msg = reply
                                .error
                                .unwrap_or_else(|| "No configurable settings reported.".to_owned());
                            let lbl = gtk4::Label::new(Some(&msg));
                            lbl.set_xalign(0.0);
                            lbl.set_wrap(true);
                            lbl.add_css_class("dim-label");
                            box_done.append(&lbl);
                        }
                        Ok(reply) => {
                            if let Some(err) = reply.error {
                                let warn =
                                    gtk4::Label::new(Some(&format!("Partial settings: {err}")));
                                warn.set_wrap(true);
                                warn.set_xalign(0.0);
                                warn.add_css_class("caption");
                                warn.add_css_class("dim-label");
                                box_done.append(&warn);
                            }
                            let mut current_group: Option<adw::PreferencesGroup> = None;
                            let ensure_group =
                                |cur: &mut Option<adw::PreferencesGroup>| -> adw::PreferencesGroup {
                                    if let Some(g) = cur.as_ref() {
                                        return g.clone();
                                    }
                                    let g = adw::PreferencesGroup::new();
                                    box_done.append(&g);
                                    *cur = Some(g.clone());
                                    g
                                };
                            for pref in reply.prefs {
                                if pref.kind == "CATEGORY" {
                                    let g = adw::PreferencesGroup::builder()
                                        .title(glib::markup_escape_text(&pref.title))
                                        .build();
                                    if let Some(s) = pref
                                        .summary
                                        .as_deref()
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                    {
                                        g.set_description(Some(&glib::markup_escape_text(s)));
                                    }
                                    box_done.append(&g);
                                    current_group = Some(g);
                                    continue;
                                }

                                let group = ensure_group(&mut current_group);
                                let sc_save = ctx_done.sidecar_client();
                                let pkg_s = pkg_render.clone();
                                let src_s = src_render.clone();
                                let ctx_s = ctx_done.clone();

                                match pref.kind.as_str() {
                                    "SWITCH" | "CHECKBOX" => {
                                        let row = adw::SwitchRow::builder()
                                            .title(glib::markup_escape_text(&pref.title))
                                            .sensitive(pref.enabled)
                                            .build();
                                        if let Some(s) =
                                            pref.summary.as_deref().filter(|s| !s.is_empty())
                                        {
                                            row.set_subtitle(&glib::markup_escape_text(s));
                                        }
                                        // Set initial state before connecting so load never triggers a save.
                                        row.set_active(pref.bool_value.unwrap_or(false));
                                        let key = pref.key.clone();
                                        row.connect_active_notify(move |r| {
                                            let sc_bg = sc_save.clone();
                                            let p = pkg_s.clone();
                                            let s = src_s.clone();
                                            let k = key.clone();
                                            let val = r.is_active();
                                            let ctx_t = ctx_s.clone();
                                            spawn_bg(
                                                move || {
                                                    sc_bg.set_source_pref(
                                                        &p,
                                                        &s,
                                                        &k,
                                                        "BOOL",
                                                        serde_json::json!(val),
                                                    )
                                                },
                                                move |r| match r {
                                                    Ok(v)
                                                        if v.get("saved")
                                                            .and_then(|b| b.as_bool())
                                                            == Some(false) =>
                                                    {
                                                        ctx_t.toast("Setting change rejected");
                                                    }
                                                    Ok(_) => {}
                                                    Err(e) => {
                                                        ctx_t.toast(&format!("Save failed: {e}"));
                                                    }
                                                },
                                            );
                                        });
                                        group.add(&row);
                                    }
                                    "LIST" => {
                                        let refs: Vec<&str> =
                                            pref.entries.iter().map(String::as_str).collect();
                                        let row = adw::ComboRow::builder()
                                            .title(glib::markup_escape_text(&pref.title))
                                            .model(&gtk4::StringList::new(&refs))
                                            .sensitive(pref.enabled)
                                            .build();
                                        if let Some(s) =
                                            pref.summary.as_deref().filter(|s| !s.is_empty())
                                        {
                                            row.set_subtitle(&glib::markup_escape_text(s));
                                        }
                                        let cur = pref.string_value.as_deref().unwrap_or_default();
                                        if let Some(idx) =
                                            pref.entry_values.iter().position(|v| v == cur)
                                        {
                                            row.set_selected(idx as u32);
                                        }
                                        let key = pref.key.clone();
                                        let values = pref.entry_values.clone();
                                        row.connect_selected_notify(move |r| {
                                            let Some(val) =
                                                values.get(r.selected() as usize).cloned()
                                            else {
                                                return;
                                            };
                                            let sc_bg = sc_save.clone();
                                            let p = pkg_s.clone();
                                            let s = src_s.clone();
                                            let k = key.clone();
                                            let ctx_t = ctx_s.clone();
                                            spawn_bg(
                                                move || {
                                                    sc_bg.set_source_pref(
                                                        &p,
                                                        &s,
                                                        &k,
                                                        "STRING",
                                                        serde_json::json!(val),
                                                    )
                                                },
                                                move |r| match r {
                                                    Ok(v)
                                                        if v.get("saved")
                                                            .and_then(|b| b.as_bool())
                                                            == Some(false) =>
                                                    {
                                                        ctx_t.toast("Setting change rejected");
                                                    }
                                                    Ok(_) => {}
                                                    Err(e) => {
                                                        ctx_t.toast(&format!("Save failed: {e}"));
                                                    }
                                                },
                                            );
                                        });
                                        group.add(&row);
                                    }
                                    "MULTI_SELECT" => {
                                        let selected: Rc<RefCell<BTreeSet<String>>> = Rc::new(
                                            RefCell::new(pref.string_set.iter().cloned().collect()),
                                        );
                                        let fallback_summary = pref.summary.clone();
                                        let initial_summary = format_multi_select_summary(
                                            &selected.borrow(),
                                            &pref.entries,
                                            &pref.entry_values,
                                            fallback_summary.as_deref(),
                                        );
                                        let exp = adw::ExpanderRow::builder()
                                            .title(glib::markup_escape_text(&pref.title))
                                            .subtitle(glib::markup_escape_text(&initial_summary))
                                            .sensitive(pref.enabled)
                                            .build();
                                        let entries = Rc::new(pref.entries);
                                        let entry_values = Rc::new(pref.entry_values);
                                        for (entry_label, entry_val) in
                                            entries.iter().zip(entry_values.iter())
                                        {
                                            let item_row = adw::ActionRow::builder()
                                                .title(glib::markup_escape_text(entry_label))
                                                .sensitive(pref.enabled)
                                                .build();
                                            let check = gtk4::CheckButton::builder()
                                                .active(selected.borrow().contains(entry_val))
                                                .valign(gtk4::Align::Center)
                                                .sensitive(pref.enabled)
                                                .build();
                                            item_row.add_prefix(&check);
                                            item_row.set_activatable_widget(Some(&check));

                                            let set_c = Rc::clone(&selected);
                                            let exp_c = exp.clone();
                                            let entries_c = Rc::clone(&entries);
                                            let entry_values_c = Rc::clone(&entry_values);
                                            let fallback_c = fallback_summary.clone();
                                            let val_c = entry_val.clone();
                                            let sc_bg = sc_save.clone();
                                            let p = pkg_s.clone();
                                            let s = src_s.clone();
                                            let k = pref.key.clone();
                                            let ctx_t = ctx_s.clone();
                                            check.connect_toggled(move |btn| {
                                                let values_vec: Vec<String> = {
                                                    let mut set = set_c.borrow_mut();
                                                    if btn.is_active() {
                                                        set.insert(val_c.clone());
                                                    } else {
                                                        set.remove(&val_c);
                                                    }
                                                    let summary = format_multi_select_summary(
                                                        &set,
                                                        &entries_c,
                                                        &entry_values_c,
                                                        fallback_c.as_deref(),
                                                    );
                                                    exp_c.set_subtitle(&glib::markup_escape_text(
                                                        &summary,
                                                    ));
                                                    set.iter().cloned().collect()
                                                };
                                                let sc_inner = sc_bg.clone();
                                                let p_in = p.clone();
                                                let s_in = s.clone();
                                                let k_in = k.clone();
                                                let ctx_in = ctx_t.clone();
                                                spawn_bg(
                                                    move || {
                                                        sc_inner.set_source_pref(
                                                            &p_in,
                                                            &s_in,
                                                            &k_in,
                                                            "STRING_SET",
                                                            serde_json::json!(values_vec),
                                                        )
                                                    },
                                                    move |r| match r {
                                                        Ok(v)
                                                            if v.get("saved")
                                                                .and_then(|b| b.as_bool())
                                                                == Some(false) =>
                                                        {
                                                            ctx_in.toast("Setting change rejected");
                                                        }
                                                        Ok(_) => {}
                                                        Err(e) => {
                                                            ctx_in.toast(&format!(
                                                                "Save failed: {e}"
                                                            ));
                                                        }
                                                    },
                                                );
                                            });
                                            exp.add_row(&item_row);
                                        }
                                        group.add(&exp);
                                    }
                                    "EDIT_TEXT" => {
                                        let row = adw::EntryRow::builder()
                                            .title(glib::markup_escape_text(&pref.title))
                                            .text(pref.string_value.as_deref().unwrap_or_default())
                                            .show_apply_button(true)
                                            .sensitive(pref.enabled)
                                            .build();
                                        if let Some(s) =
                                            pref.summary.as_deref().filter(|s| !s.is_empty())
                                        {
                                            row.set_tooltip_text(Some(s));
                                        }
                                        let key = pref.key.clone();
                                        row.connect_apply(move |r| {
                                            let val = r.text().to_string();
                                            let sc_bg = sc_save.clone();
                                            let p = pkg_s.clone();
                                            let s = src_s.clone();
                                            let k = key.clone();
                                            let ctx_t = ctx_s.clone();
                                            spawn_bg(
                                                move || {
                                                    sc_bg.set_source_pref(
                                                        &p,
                                                        &s,
                                                        &k,
                                                        "STRING",
                                                        serde_json::json!(val),
                                                    )
                                                },
                                                move |r| match r {
                                                    Ok(v)
                                                        if v.get("saved")
                                                            .and_then(|b| b.as_bool())
                                                            == Some(false) =>
                                                    {
                                                        ctx_t.toast("Setting change rejected");
                                                    }
                                                    Ok(_) => ctx_t.toast("Setting saved"),
                                                    Err(e) => {
                                                        ctx_t.toast(&format!("Save failed: {e}"));
                                                    }
                                                },
                                            );
                                        });
                                        group.add(&row);
                                    }
                                    "INFO" => {
                                        let row = adw::ActionRow::builder()
                                            .title(glib::markup_escape_text(&pref.title))
                                            .sensitive(pref.enabled)
                                            .build();
                                        if let Some(s) =
                                            pref.summary.as_deref().filter(|s| !s.is_empty())
                                        {
                                            row.set_subtitle(&glib::markup_escape_text(s));
                                        }
                                        if pref.clickable {
                                            row.set_activatable(true);
                                            row.add_suffix(&gtk4::Image::from_icon_name(
                                                "go-next-symbolic",
                                            ));
                                            let key = pref.key.clone();
                                            let slot_c = Rc::clone(&slot_done);
                                            let src_reload = src_render.clone();
                                            row.connect_activated(move |_| {
                                                let sc_bg = sc_save.clone();
                                                let p = pkg_s.clone();
                                                let s = src_s.clone();
                                                let k = key.clone();
                                                let ctx_t = ctx_s.clone();
                                                let slot_r = Rc::clone(&slot_c);
                                                let src_r = src_reload.clone();
                                                spawn_bg(
                                                    move || {
                                                        sc_bg.set_source_pref(
                                                            &p,
                                                            &s,
                                                            &k,
                                                            "CLICK",
                                                            serde_json::Value::Null,
                                                        )
                                                    },
                                                    move |r| match r {
                                                        Ok(_) => {
                                                            if let Some(f) =
                                                                slot_r.borrow().as_ref()
                                                            {
                                                                f(src_r.clone());
                                                            }
                                                        }
                                                        Err(e) => {
                                                            ctx_t.toast(&format!(
                                                                "Action failed: {e}"
                                                            ));
                                                        }
                                                    },
                                                );
                                            });
                                        }
                                        group.add(&row);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Err(err) => {
                            let err_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                            let err_label =
                                gtk4::Label::new(Some(&format!("Failed to load settings: {err}")));
                            err_label.set_xalign(0.0);
                            err_label.set_wrap(true);
                            err_label.set_hexpand(true);
                            err_label.add_css_class("error");
                            err_box.append(&err_label);

                            let retry_btn = gtk4::Button::builder().label("Retry").build();
                            let slot_r = Rc::clone(&slot_done);
                            let src_r = src_render.clone();
                            retry_btn.connect_clicked(move |_| {
                                if let Some(f) = slot_r.borrow().as_ref() {
                                    f(src_r.clone());
                                }
                            });
                            err_box.append(&retry_btn);
                            box_done.append(&err_box);
                        }
                    }
                },
            );
        })
    };
    *load_slot.borrow_mut() = Some(Rc::clone(&load_prefs));

    if sources.len() > 1 {
        let src_group = adw::PreferencesGroup::new();
        let labels: Vec<String> = sources
            .iter()
            .map(|s| format!("{} ({})", s.name, s.lang.to_uppercase()))
            .collect();
        let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let combo = adw::ComboRow::builder()
            .title("Source")
            .model(&gtk4::StringList::new(&label_refs))
            .build();
        let source_ids: Vec<String> = sources.iter().map(|s| s.id.clone()).collect();
        let load_c = Rc::clone(&load_prefs);
        combo.connect_selected_notify(move |c| {
            if let Some(id) = source_ids.get(c.selected() as usize) {
                load_c(id.clone());
            }
        });
        src_group.add(&combo);
        body.append(&src_group);
    }

    body.append(&prefs_box);
    scroller.set_child(Some(&body));

    if let Some(first) = sources.first() {
        load_prefs(first.id.clone());
    } else {
        let lbl = gtk4::Label::new(Some("No configurable sources."));
        lbl.set_xalign(0.0);
        lbl.add_css_class("dim-label");
        prefs_box.append(&lbl);
    }
    scroller
}

pub struct ExtensionsView {
    pub widget: gtk4::Box,
    pub refresh: Rc<dyn Fn()>,
}

/// Installed extensions manager (Load / Uninstall / Install APK / Load Spike APKs).
pub fn build_extensions_view(ctx: &AppCtx) -> ExtensionsView {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    root.set_margin_start(16);
    root.set_margin_end(16);
    root.set_margin_top(12);
    root.set_margin_bottom(16);

    let install_btn = gtk4::Button::builder()
        .label("Install APK…")
        .css_classes(["kk-cta"])
        .build();
    let trust_all_btn = gtk4::Button::with_label("Trust & Load All");
    let refresh_btn = gtk4::Button::with_label("Refresh");
    let spike_btn = gtk4::Button::with_label("Load Spike APKs");
    let actions = wrap_row(&[
        install_btn.upcast_ref(),
        trust_all_btn.upcast_ref(),
        refresh_btn.upcast_ref(),
        spike_btn.upcast_ref(),
    ]);
    root.append(&actions);

    let scroll = gtk4::ScrolledWindow::builder().vexpand(true).build();
    let list_box = gtk4::ListBox::new();
    list_box.add_css_class("kk-flat-list");
    list_box.set_selection_mode(gtk4::SelectionMode::None);
    scroll.set_child(Some(&list_box));
    root.append(&scroll);

    let refresh_list: RefreshSlot = Rc::new(RefCell::new(None));
    let refresh_impl: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let list_box = list_box.clone();
        let self_ref = Rc::clone(&refresh_list);
        Rc::new(move || {
            let sidecar = ctx_c.sidecar_client();
            let ctx_d = ctx_c.clone();
            let list_c = list_box.clone();
            let self_c = Rc::clone(&self_ref);
            spawn_bg(
                move || sidecar.list_extensions(),
                move |res| match res {
                    Ok(exts) => {
                        *ctx_d.extensions.borrow_mut() = exts.clone();
                        ctx_d.refresh_browse();
                        ctx_d.recompute_extension_update_count();
                        while let Some(c) = list_c.first_child() {
                            list_c.remove(&c);
                        }
                        if exts.is_empty() {
                            let row = adw::ActionRow::builder()
                                .title("No extensions installed")
                                .subtitle("Install a local APK or add a repository in Repos.")
                                .build();
                            list_c.append(&row);
                            return;
                        }
                        // One width for the text buttons keeps the 18+ tags in line.
                        let buttons = gtk4::SizeGroup::new(gtk4::SizeGroupMode::Horizontal);
                        for ext in exts {
                            if ext.built_in {
                                list_c.append(&built_in_row(&ctx_d, &ext, &buttons));
                                continue;
                            }
                            let trusted = ctx_d
                                .data
                                .borrow()
                                .trusted_packages
                                .contains(&ext.package_name);
                            let source_summary = {
                                let total = ext.sources.len();
                                let disabled = &ctx_d.data.borrow().disabled_sources;
                                let enabled = ext
                                    .sources
                                    .iter()
                                    .filter(|s| !disabled.contains(&s.id))
                                    .count();
                                if enabled < total {
                                    format!("{enabled}/{total} sources")
                                } else {
                                    plural(total, "source")
                                }
                            };
                            let status = match (trusted, ext.loaded) {
                                (true, true) => format!("Trusted • Loaded • {source_summary}"),
                                (true, false) => "Trusted • Not loaded".to_owned(),
                                (false, true) => format!("Loaded (untrusted) • {source_summary}"),
                                (false, false) => "Untrusted • click Trust & Load once".to_owned(),
                            };
                            let row = adw::ActionRow::builder()
                                .title(glib::markup_escape_text(ext.display_name()))
                                .subtitle(glib::markup_escape_text(&format!(
                                    "{} • v{} • {status}",
                                    ext.package_name, ext.version_name
                                )))
                                .css_classes(["kk-flat-row"])
                                .build();
                            if ext.is_nsfw {
                                row.add_suffix(&adult_pill());
                            }

                            let load_btn = gtk4::Button::with_label(if ext.loaded && trusted {
                                "Reload"
                            } else if trusted {
                                "Load"
                            } else {
                                "Trust & Load"
                            });
                            if !trusted {
                                load_btn.add_css_class("kk-cta");
                            }
                            load_btn.set_valign(gtk4::Align::Center);
                            buttons.add_widget(&load_btn);
                            let sidecar_l = ctx_d.sidecar_client();
                            let pkg = ext.package_name.clone();
                            let ctx_l = ctx_d.clone();
                            let self_l = Rc::clone(&self_c);
                            load_btn.connect_clicked(move |btn| {
                                btn.set_sensitive(false);
                                {
                                    let mut data = ctx_l.data.borrow_mut();
                                    if data.trusted_packages.insert(pkg.clone()) {
                                        drop(data);
                                        ctx_l.persist();
                                    }
                                }
                                let sc = sidecar_l.clone();
                                let p = pkg.clone();
                                let ctx_ld = ctx_l.clone();
                                let self_ld = Rc::clone(&self_l);
                                let btn_c = btn.clone();
                                spawn_bg(
                                    move || sc.load_extension_pkg(&p),
                                    move |r| {
                                        btn_c.set_sensitive(true);
                                        match r {
                                            Ok(info) => {
                                                ctx_ld.toast(&format!(
                                                    "Loaded {} ({})",
                                                    info.display_name(),
                                                    plural(info.sources.len(), "source")
                                                ));
                                                if let Some(f) = self_ld.borrow().as_ref() {
                                                    f();
                                                }
                                            }
                                            Err(err) => {
                                                ctx_ld.toast(&format!("Load failed: {err}"))
                                            }
                                        }
                                    },
                                );
                            });
                            row.add_suffix(&load_btn);

                            let has_info = ext.loaded && !ext.sources.is_empty();
                            let settings_btn =
                                gtk4::Button::from_icon_name("emblem-system-symbolic");
                            settings_btn.add_css_class("flat");
                            settings_btn.set_valign(gtk4::Align::Center);
                            settings_btn.set_tooltip_text(Some(if has_info {
                                "Extension info & source settings"
                            } else {
                                "No sources loaded"
                            }));
                            let open_info: Rc<dyn Fn()> = {
                                let ctx_s = ctx_d.clone();
                                let ext_s = ext.clone();
                                let self_s = Rc::clone(&self_c);
                                Rc::new(move || {
                                    let self_cb = Rc::clone(&self_s);
                                    show_extension_info_pane(
                                        &ctx_s,
                                        ext_s.clone(),
                                        Some(Rc::new(move || {
                                            if let Some(f) = self_cb.borrow().as_ref() {
                                                f();
                                            }
                                        })),
                                    );
                                })
                            };
                            {
                                let open = Rc::clone(&open_info);
                                settings_btn.connect_clicked(move |_| open());
                            }
                            settings_btn.set_opacity(if has_info { 1.0 } else { 0.0 });
                            settings_btn.set_sensitive(has_info);
                            settings_btn.set_can_target(has_info);
                            row.add_suffix(&settings_btn);
                            if has_info {
                                row.set_activatable(true);
                                let open = Rc::clone(&open_info);
                                row.connect_activated(move |_| open());
                            }

                            let untrust_btn = gtk4::Button::from_icon_name("kk-trust-symbolic");
                            untrust_btn.add_css_class("flat");
                            untrust_btn.set_valign(gtk4::Align::Center);
                            untrust_btn.set_tooltip_text(Some("Revoke trust & unload"));
                            let sc_u = ctx_d.sidecar_client();
                            let pkg_u = ext.package_name.clone();
                            let ctx_u = ctx_d.clone();
                            let self_u = Rc::clone(&self_c);
                            untrust_btn.connect_clicked(move |btn| {
                                btn.set_sensitive(false);
                                ctx_u.data.borrow_mut().trusted_packages.remove(&pkg_u);
                                ctx_u.persist();
                                let sc = sc_u.clone();
                                let p = pkg_u.clone();
                                let ctx_done = ctx_u.clone();
                                let self_done = Rc::clone(&self_u);
                                spawn_bg(
                                    move || sc.unload_extension_pkg(&p),
                                    move |res| {
                                        match res {
                                            Ok(_) => ctx_done
                                                .toast("Trust revoked and extension unloaded"),
                                            Err(err) => ctx_done.toast(&format!(
                                                "Trust revoked (unload failed: {err})"
                                            )),
                                        }
                                        if let Some(f) = self_done.borrow().as_ref() {
                                            f();
                                        }
                                    },
                                );
                            });
                            // Hidden but still taking its place, so every row lines up.
                            untrust_btn.set_opacity(if trusted { 1.0 } else { 0.0 });
                            untrust_btn.set_sensitive(trusted);
                            untrust_btn.set_can_target(trusted);
                            row.add_suffix(&untrust_btn);

                            let del_btn = gtk4::Button::from_icon_name("kk-delete-symbolic");
                            del_btn.add_css_class("flat");
                            del_btn.set_valign(gtk4::Align::Center);
                            let sc_d = ctx_d.sidecar_client();
                            let pkg_d = ext.package_name.clone();
                            let ctx_del = ctx_d.clone();
                            let self_del = Rc::clone(&self_c);
                            del_btn.connect_clicked(move |_| {
                                let sc = sc_d.clone();
                                let p = pkg_d.clone();
                                let p_rm = pkg_d.clone();
                                let ctx_dd = ctx_del.clone();
                                let self_dd = Rc::clone(&self_del);
                                spawn_bg(
                                    move || sc.uninstall_extension(&p),
                                    move |r| match r {
                                        Ok(_) => {
                                            ctx_dd.data.borrow_mut().trusted_packages.remove(&p_rm);
                                            ctx_dd.persist();
                                            ctx_dd.toast("Extension uninstalled");
                                            if let Some(f) = self_dd.borrow().as_ref() {
                                                f();
                                            }
                                        }
                                        Err(err) => {
                                            ctx_dd.toast(&format!("Uninstall failed: {err}"))
                                        }
                                    },
                                );
                            });
                            row.add_suffix(&del_btn);
                            list_c.append(&row);
                        }
                    }
                    Err(err) => ctx_d.toast(&format!("Sidecar list failed: {err}")),
                },
            );
        })
    };
    *refresh_list.borrow_mut() = Some(Rc::clone(&refresh_impl));

    {
        let r = Rc::clone(&refresh_impl);
        refresh_btn.connect_clicked(move |_| r());
    }
    {
        let ctx_c = ctx.clone();
        let r = Rc::clone(&refresh_impl);
        trust_all_btn.connect_clicked(move |btn| {
            let pkgs: Vec<String> = ctx_c
                .extensions
                .borrow()
                .iter()
                .filter(|e| !e.built_in)
                .map(|e| e.package_name.clone())
                .collect();
            if pkgs.is_empty() {
                ctx_c.toast("No installed extensions to load");
                return;
            }
            {
                let mut data = ctx_c.data.borrow_mut();
                for pkg in &pkgs {
                    data.trusted_packages.insert(pkg.clone());
                }
            }
            ctx_c.persist();
            btn.set_sensitive(false);
            ctx_c.set_status(&format!("Loading {}…", plural(pkgs.len(), "extension")));
            let sc = ctx_c.sidecar_client();
            let ctx_d = ctx_c.clone();
            let r_d = Rc::clone(&r);
            let btn_c = btn.clone();
            spawn_bg(
                move || {
                    let mut ok = 0usize;
                    let mut failed = 0usize;
                    for pkg in pkgs {
                        match sc.load_extension_pkg(&pkg) {
                            Ok(_) => ok += 1,
                            Err(_) => failed += 1,
                        }
                    }
                    let list = sc.list_extensions();
                    (ok, failed, list)
                },
                move |(ok, failed, list_res)| {
                    btn_c.set_sensitive(true);
                    if let Ok(exts) = list_res {
                        *ctx_d.extensions.borrow_mut() = exts;
                        ctx_d.refresh_browse();
                        ctx_d.recompute_extension_update_count();
                    }
                    let msg = if failed == 0 {
                        format!("Trusted & loaded {}", plural(ok, "extension"))
                    } else {
                        format!("Loaded {} ({} failed)", plural(ok, "extension"), failed)
                    };
                    ctx_d.toast(&msg);
                    ctx_d.set_status(&msg);
                    r_d();
                },
            );
        });
    }
    {
        let ctx_c = ctx.clone();
        let r = Rc::clone(&refresh_impl);
        spike_btn.connect_clicked(move |_| {
            let Some(dir) = ctx_c.data.borrow().prefs.spike_apks_dir.clone() else {
                ctx_c.toast("No spike APK folder configured");
                return;
            };
            ctx_c.set_status("Loading spike APKs…");
            let sc = ctx_c.sidecar_client();
            let ctx_d = ctx_c.clone();
            let r_d = Rc::clone(&r);
            spawn_bg(
                move || sc.load_dir(&dir),
                move |res| match res {
                    Ok(loaded) => {
                        ctx_d.toast(&format!("Loaded {} extensions", loaded.len()));
                        *ctx_d.extensions.borrow_mut() = loaded;
                        ctx_d.refresh_browse();
                        ctx_d.recompute_extension_update_count();
                        r_d();
                    }
                    Err(err) => ctx_d.toast(&format!("Spike load failed: {err}")),
                },
            );
        });
    }
    {
        let ctx_c = ctx.clone();
        let r = Rc::clone(&refresh_impl);
        install_btn.connect_clicked(move |_| {
            let dlg = gtk4::FileDialog::builder()
                .title("Select Extension APK")
                .build();
            let filter = gtk4::FileFilter::new();
            filter.add_suffix("apk");
            filter.set_name(Some("Android APK"));
            let filters = gtk4::gio::ListStore::new::<gtk4::FileFilter>();
            filters.append(&filter);
            dlg.set_filters(Some(&filters));
            let ctx_d = ctx_c.clone();
            let r_d = Rc::clone(&r);
            dlg.open(
                Some(&ctx_c.window),
                gtk4::gio::Cancellable::NONE,
                move |res| {
                    if let Ok(file) = res
                        && let Some(path) = file.path()
                    {
                        let p = path.display().to_string();
                        let sc = ctx_d.sidecar_client();
                        let ctx_i = ctx_d.clone();
                        let r_i = Rc::clone(&r_d);
                        spawn_bg(
                            move || sc.install_apk(&p),
                            move |res| match res {
                                Ok(_) => {
                                    ctx_i.toast("APK installed");
                                    r_i();
                                }
                                Err(err) => ctx_i.toast(&format!("Install failed: {err}")),
                            },
                        );
                    }
                },
            );
        });
    }

    refresh_impl();
    ExtensionsView {
        widget: root,
        refresh: refresh_impl,
    }
}

/// Extension Repositories view: add/remove/refresh Mihon repos + search & install remote APKs.
/// The row for an extension that ships inside the sidecar.
fn built_in_row(ctx: &AppCtx, ext: &ExtensionInfo, buttons: &gtk4::SizeGroup) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(ext.display_name()))
        .subtitle(glib::markup_escape_text(&format!(
            "Built-in • {}",
            plural(ext.sources.len(), "source")
        )))
        .css_classes(["kk-flat-row"])
        .build();
    if ext.is_nsfw {
        row.add_suffix(&adult_pill());
    }
    if ext.package_name != LOCAL_PACKAGE {
        return row;
    }
    let open_btn = gtk4::Button::with_label("Open folder");
    open_btn.set_valign(gtk4::Align::Center);
    buttons.add_widget(&open_btn);
    let ctx = ctx.clone();
    open_btn.connect_clicked(move |_| {
        let sidecar = ctx.sidecar_client();
        let ctx_done = ctx.clone();
        spawn_bg(
            move || sidecar.local_dir(),
            move |res| match res {
                Ok(dir) => open_folder(&ctx_done, &dir.path),
                Err(err) => ctx_done.toast(&format!("Couldn't find the folder: {err}")),
            },
        );
    });
    row.add_suffix(&open_btn);
    row
}

fn open_manage_repos_dialog(ctx: &AppCtx, on_change: Rc<dyn Fn()>) {
    let dlg = adw::Dialog::builder()
        .title("Extension Repositories")
        .content_width(560)
        .content_height(480)
        .build();

    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_margin_top(16);
    content.set_margin_bottom(16);

    let add_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let url_entry = gtk4::Entry::builder()
        .placeholder_text("Add Mihon repo URL (e.g. https://.../index.min.json)")
        .hexpand(true)
        .build();
    let add_btn = gtk4::Button::builder()
        .label("Add Repo")
        .css_classes(["kk-cta"])
        .build();
    add_bar.append(&url_entry);
    add_bar.append(&add_btn);
    content.append(&add_bar);

    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .vexpand(true)
        .build();
    let repo_list = gtk4::ListBox::new();
    repo_list.add_css_class("kk-flat-list");
    repo_list.set_selection_mode(gtk4::SelectionMode::None);
    scroll.set_child(Some(&repo_list));
    content.append(&scroll);

    let render_ref: RefreshSlot = Rc::new(RefCell::new(None));
    let render_repos: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let repo_list = repo_list.clone();
        let self_ref = Rc::clone(&render_ref);
        let on_change = Rc::clone(&on_change);
        Rc::new(move || {
            while let Some(c) = repo_list.first_child() {
                repo_list.remove(&c);
            }
            let data = ctx_c.data.borrow();
            if data.repos.is_empty() {
                repo_list.append(
                    &adw::ActionRow::builder()
                        .title("No extension repositories added")
                        .subtitle("Paste a Mihon-compatible repository URL (index.min.json or index.pb) above.")
                        .build(),
                );
                return;
            }
            for repo in &data.repos {
                let count = data
                    .repo_cache
                    .get(&repo.index_url)
                    .map(Vec::len)
                    .unwrap_or(0);
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&repo.name))
                    .subtitle(glib::markup_escape_text(&format!(
                        "{} • {count} extensions",
                        repo.index_url
                    )))
                    .css_classes(["kk-flat-row"])
                    .build();
                let del = gtk4::Button::from_icon_name("kk-delete-symbolic");
                del.add_css_class("flat");
                del.set_valign(gtk4::Align::Center);
                let ctx_d = ctx_c.clone();
                let url_d = repo.index_url.clone();
                let self_d = Rc::clone(&self_ref);
                let on_change_d = Rc::clone(&on_change);
                del.connect_clicked(move |_| {
                    remove_repo(&mut ctx_d.data.borrow_mut(), &url_d);
                    ctx_d.persist();
                    if let Some(f) = self_d.borrow().as_ref() {
                        f();
                    }
                    on_change_d();
                });
                row.add_suffix(&del);
                repo_list.append(&row);
            }
        })
    };
    *render_ref.borrow_mut() = Some(Rc::clone(&render_repos));

    {
        let btn = add_btn.clone();
        url_entry.connect_activate(move |_| btn.emit_clicked());
    }
    {
        let ctx_c = ctx.clone();
        let entry = url_entry.clone();
        let r = Rc::clone(&render_repos);
        let on_change = Rc::clone(&on_change);
        add_btn.connect_clicked(move |b| {
            let raw = entry.text().trim().to_owned();
            if raw.is_empty() {
                return;
            }
            b.set_sensitive(false);
            let ctx_d = ctx_c.clone();
            let entry_c = entry.clone();
            let r_d = Rc::clone(&r);
            let on_change_d = Rc::clone(&on_change);
            let bc = b.clone();
            spawn_bg(
                move || fetch_repo(&raw),
                move |res| {
                    bc.set_sensitive(true);
                    match res {
                        Ok((repo, entries)) => {
                            let count = entries.len();
                            let name = repo.name.clone();
                            add_or_update_repo(&mut ctx_d.data.borrow_mut(), repo, entries);
                            ctx_d.persist();
                            entry_c.set_text("");
                            ctx_d.toast(&format!("Added repo '{name}' ({count} extensions)"));
                            r_d();
                            on_change_d();
                        }
                        Err(err) => ctx_d.toast(&format!("Repo error: {err}")),
                    }
                },
            );
        });
    }

    render_repos();
    tv.set_content(Some(&content));
    dlg.set_child(Some(&tv));
    dlg.present(Some(&ctx.window));
}

pub fn build_repos_view(ctx: &AppCtx) -> gtk4::Box {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    root.set_margin_start(16);
    root.set_margin_end(16);
    root.set_margin_top(12);
    root.set_margin_bottom(16);

    let top_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Search available repo extensions…"));
    search.set_width_chars(10);
    search.set_hexpand(true);
    let lang_entry = gtk4::Entry::builder()
        .placeholder_text("Lang (en)")
        .width_chars(8)
        .build();
    let manage_repos_btn = gtk4::Button::builder()
        .label("Add Repo")
        .css_classes(["kk-tnum"])
        .build();
    let refresh_all_btn = gtk4::Button::with_label("Refresh All");
    top_bar.append(&search);
    top_bar.append(&lang_entry);
    top_bar.append(&manage_repos_btn);
    top_bar.append(&refresh_all_btn);
    root.append(&top_bar);

    let body_stack = gtk4::Stack::new();
    body_stack.set_vexpand(true);

    let empty_btn = gtk4::Button::builder()
        .label("Manage Repos…")
        .css_classes(["kk-cta"])
        .halign(gtk4::Align::Center)
        .build();
    let empty_page = adw::StatusPage::builder()
        .icon_name("kk-repo-symbolic")
        .title("No extension repositories added")
        .description("Add a Mihon-compatible repository URL (index.min.json or index.pb) to browse and install extensions.")
        .child(&empty_btn)
        .build();
    body_stack.add_named(&empty_page, Some("empty"));

    let catalog_scroll = gtk4::ScrolledWindow::builder().vexpand(true).build();
    let catalog_body = gtk4::Box::new(gtk4::Orientation::Vertical, 16);

    let updates_section = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    updates_section.set_visible(false);
    let updates_header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    updates_header.set_margin_end(12);
    let updates_title_lbl = gtk4::Label::builder()
        .label("Updates available (0)")
        .css_classes(["heading", "kk-tnum"])
        .xalign(0.0)
        .hexpand(true)
        .build();
    let update_all_btn = gtk4::Button::builder()
        .label("Update All")
        .css_classes(["kk-cta"])
        .valign(gtk4::Align::Center)
        .visible(false)
        .build();
    updates_header.append(&updates_title_lbl);
    updates_header.append(&update_all_btn);
    updates_section.append(&updates_header);

    let updates_list = gtk4::ListBox::new();
    updates_list.add_css_class("kk-flat-list");
    updates_list.set_selection_mode(gtk4::SelectionMode::None);
    updates_section.append(&updates_list);
    catalog_body.append(&updates_section);

    let ext_list = gtk4::ListBox::new();
    ext_list.add_css_class("kk-flat-list");
    ext_list.set_selection_mode(gtk4::SelectionMode::None);
    catalog_body.append(&ext_list);

    catalog_scroll.set_child(Some(&catalog_body));
    body_stack.add_named(&catalog_scroll, Some("list"));
    root.append(&body_stack);

    let pending_updates: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(Vec::new()));
    type RenderSlot = Rc<RefCell<Option<Rc<dyn Fn()>>>>;
    let render_slot: RenderSlot = Rc::new(RefCell::new(None));

    let render_slot_row = Rc::clone(&render_slot);
    let make_repo_row = move |ctx_c: &AppCtx,
                              entry: RepoExtensionEntry,
                              btn_label: &str,
                              buttons: &gtk4::SizeGroup| {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&format!(
                "{} [{}]",
                entry.display_name(),
                entry.lang
            )))
            .subtitle(glib::markup_escape_text(&format!(
                "{} • v{} • {}",
                entry.pkg, entry.version, entry.repo_name
            )))
            .css_classes(["kk-flat-row"])
            .build();
        if entry.nsfw != 0 {
            row.add_suffix(&adult_pill());
        }
        let inst_btn = gtk4::Button::with_label(btn_label);
        inst_btn.set_valign(gtk4::Align::Center);
        buttons.add_widget(&inst_btn);
        if btn_label != "Reinstall" {
            inst_btn.add_css_class("kk-cta");
        }
        let sc = ctx_c.sidecar_client();
        let dl_url = entry.apk_download_url();
        let file_name = entry.apk_file_name();
        let ctx_i = ctx_c.clone();
        let is_update = btn_label == "Update";
        let render_slot_r = Rc::clone(&render_slot_row);
        inst_btn.connect_clicked(move |b| {
            b.set_sensitive(false);
            let sc = sc.clone();
            let u = dl_url.clone();
            let fnm = file_name.clone();
            let ctx_id = ctx_i.clone();
            let bc = b.clone();
            let render_done = Rc::clone(&render_slot_r);
            spawn_bg(
                move || {
                    sc.install_url(&u, &fnm)?;
                    let list = sc.list_extensions().ok();
                    Ok::<_, anyhow::Error>(list)
                },
                move |res| {
                    bc.set_sensitive(true);
                    match res {
                        Ok(list_opt) => {
                            bc.set_label("Installed");
                            if let Some(exts) = list_opt {
                                *ctx_id.extensions.borrow_mut() = exts;
                                ctx_id.refresh_browse();
                                ctx_id.recompute_extension_update_count();
                            }
                            ctx_id.toast("Extension downloaded and installed");
                            if is_update && let Some(f) = render_done.borrow().as_ref() {
                                f();
                            }
                        }
                        Err(err) => ctx_id.toast(&format!("Install failed: {err}")),
                    }
                },
            );
        });
        row.add_suffix(&inst_btn);
        row
    };

    let render_fn: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let updates_section = updates_section.clone();
        let updates_title_lbl = updates_title_lbl.clone();
        let update_all_btn = update_all_btn.clone();
        let updates_list = updates_list.clone();
        let ext_list = ext_list.clone();
        let pending_updates = Rc::clone(&pending_updates);
        let search = search.clone();
        let lang_entry = lang_entry.clone();
        let manage_repos_btn = manage_repos_btn.clone();
        let body_stack = body_stack.clone();
        Rc::new(move || {
            while let Some(c) = updates_list.first_child() {
                updates_list.remove(&c);
            }
            while let Some(c) = ext_list.first_child() {
                ext_list.remove(&c);
            }
            pending_updates.borrow_mut().clear();

            let data = ctx_c.data.borrow();
            let repo_count = data.repos.len();
            if repo_count == 0 {
                drop(data);
                manage_repos_btn.set_label("Add Repo");
                manage_repos_btn.add_css_class("kk-cta");
                updates_section.set_visible(false);
                body_stack.set_visible_child_name("empty");
                ctx_c.recompute_extension_update_count();
                return;
            }
            manage_repos_btn.set_label(&format!("Repos ({repo_count})"));
            manage_repos_btn.remove_css_class("kk-cta");
            body_stack.set_visible_child_name("list");

            let q = search.text().trim().to_lowercase();
            let lang = lang_entry.text().trim().to_lowercase();
            let show_nsfw = data.prefs.show_nsfw_in_repos;
            let installed_pkgs: std::collections::HashMap<String, i64> = ctx_c
                .extensions
                .borrow()
                .iter()
                .map(|e| (e.package_name.clone(), e.version_code))
                .collect();

            let mut entries: Vec<RepoExtensionEntry> = data
                .repo_cache
                .values()
                .flat_map(|v| v.iter().cloned())
                .filter(|e| show_nsfw || e.nsfw == 0)
                .filter(|e| lang.is_empty() || e.lang.eq_ignore_ascii_case(&lang))
                .filter(|e| {
                    q.is_empty()
                        || e.name.to_lowercase().contains(&q)
                        || e.pkg.to_lowercase().contains(&q)
                })
                .collect();
            drop(data);

            entries.sort_by(|a, b| {
                a.display_name()
                    .to_lowercase()
                    .cmp(&b.display_name().to_lowercase())
            });

            let mut updates: Vec<RepoExtensionEntry> = Vec::new();
            let mut catalog: Vec<RepoExtensionEntry> = Vec::new();
            for entry in entries {
                if installed_pkgs
                    .get(&entry.pkg)
                    .copied()
                    .is_some_and(|v| entry.code > v)
                {
                    updates.push(entry);
                } else {
                    catalog.push(entry);
                }
            }

            let buttons = gtk4::SizeGroup::new(gtk4::SizeGroupMode::Horizontal);

            if updates.is_empty() {
                updates_section.set_visible(false);
            } else {
                updates_section.set_visible(true);
                updates_title_lbl.set_label(&format!("Updates available ({})", updates.len()));
                let show_all = updates.len() > 1;
                update_all_btn.set_visible(show_all);
                if show_all {
                    buttons.add_widget(&update_all_btn);
                }
                let mut queue = pending_updates.borrow_mut();
                for entry in updates {
                    queue.push((entry.apk_download_url(), entry.apk_file_name()));
                    updates_list.append(&make_repo_row(&ctx_c, entry, "Update", &buttons));
                }
            }

            ext_list.set_visible(!catalog.is_empty());
            for entry in catalog.into_iter().take(150) {
                let btn_label = if installed_pkgs.contains_key(&entry.pkg) {
                    "Reinstall"
                } else {
                    "Install"
                };
                ext_list.append(&make_repo_row(&ctx_c, entry, btn_label, &buttons));
            }
            ctx_c.recompute_extension_update_count();
        })
    };
    *render_slot.borrow_mut() = Some(Rc::clone(&render_fn));

    {
        let ctx_c = ctx.clone();
        let pending_updates = Rc::clone(&pending_updates);
        let render_fn = Rc::clone(&render_fn);
        update_all_btn.connect_clicked(move |b| {
            let queue = pending_updates.borrow().clone();
            if queue.is_empty() {
                return;
            }
            b.set_sensitive(false);
            b.set_label("Updating…");
            let sc = ctx_c.sidecar_client();
            let ctx_d = ctx_c.clone();
            let bc = b.clone();
            let render_d = Rc::clone(&render_fn);
            spawn_bg(
                move || {
                    let mut ok = 0usize;
                    let mut fail = 0usize;
                    for (url, file_name) in queue {
                        match sc.install_url(&url, &file_name) {
                            Ok(_) => ok += 1,
                            Err(_) => fail += 1,
                        }
                    }
                    let list = sc.list_extensions().ok();
                    (ok, fail, list)
                },
                move |(ok, fail, list_opt)| {
                    bc.set_sensitive(true);
                    bc.set_label("Update All");
                    if let Some(exts) = list_opt {
                        *ctx_d.extensions.borrow_mut() = exts;
                        ctx_d.refresh_browse();
                        ctx_d.recompute_extension_update_count();
                    }
                    if fail == 0 {
                        ctx_d.toast(&format!("Updated {ok} extensions"));
                    } else {
                        ctx_d.toast(&format!("Updated {ok} extensions, {fail} failed"));
                    }
                    render_d();
                },
            );
        });
    }

    {
        let ctx_c = ctx.clone();
        let r = Rc::clone(&render_fn);
        manage_repos_btn.connect_clicked(move |_| {
            open_manage_repos_dialog(&ctx_c, Rc::clone(&r));
        });
    }
    {
        let ctx_c = ctx.clone();
        let r = Rc::clone(&render_fn);
        empty_btn.connect_clicked(move |_| {
            open_manage_repos_dialog(&ctx_c, Rc::clone(&r));
        });
    }
    {
        let ctx_c = ctx.clone();
        let r = Rc::clone(&render_fn);
        refresh_all_btn.connect_clicked(move |_| {
            let urls: Vec<String> = ctx_c
                .data
                .borrow()
                .repos
                .iter()
                .map(|r| r.index_url.clone())
                .collect();
            if urls.is_empty() {
                return;
            }
            let ctx_d = ctx_c.clone();
            let r_d = Rc::clone(&r);
            spawn_bg(
                move || urls.into_iter().map(|u| fetch_repo(&u)).collect::<Vec<_>>(),
                move |results| {
                    let mut ok = 0;
                    let mut fail = 0;
                    for res in results {
                        match res {
                            Ok((repo, entries)) => {
                                add_or_update_repo(&mut ctx_d.data.borrow_mut(), repo, entries);
                                ok += 1;
                            }
                            Err(_) => fail += 1,
                        }
                    }
                    ctx_d.persist();
                    ctx_d.toast(&format!("Refreshed repos: {ok} ok, {fail} failed"));
                    r_d();
                },
            );
        });
    }
    {
        let r = Rc::clone(&render_fn);
        search.connect_search_changed(move |_| r());
    }
    {
        let r = Rc::clone(&render_fn);
        lang_entry.connect_changed(move |_| r());
    }

    render_fn();
    root
}

/// Plugins manager view: install/inspect KomaKit plugin APKs (e.g. Fukidashi).
pub fn build_plugins_view(ctx: &AppCtx) -> gtk4::Box {
    crate::ui::plugins::build_plugins_view(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_select_summary_formats_all_cases() {
        let entries = vec![
            "English".to_owned(),
            "Japanese".to_owned(),
            "French".to_owned(),
            "German".to_owned(),
            "Spanish".to_owned(),
        ];
        let values = vec![
            "en".to_owned(),
            "ja".to_owned(),
            "fr".to_owned(),
            "de".to_owned(),
            "es".to_owned(),
        ];

        // Empty
        let empty = BTreeSet::new();
        assert_eq!(
            format_multi_select_summary(&empty, &entries, &values, None),
            "None selected"
        );
        assert_eq!(
            format_multi_select_summary(&empty, &entries, &values, Some("Filter by language")),
            "None selected • Filter by language"
        );
        assert_eq!(
            format_multi_select_summary(&empty, &entries, &values, Some("Selected: %s")),
            "None selected"
        );

        // 1 item
        let one: BTreeSet<String> = ["en".to_owned()].into_iter().collect();
        assert_eq!(
            format_multi_select_summary(&one, &entries, &values, None),
            "English"
        );

        // 3 items
        let three: BTreeSet<String> = ["en".to_owned(), "fr".to_owned(), "ja".to_owned()]
            .into_iter()
            .collect();
        assert_eq!(
            format_multi_select_summary(&three, &entries, &values, None),
            "English, French, Japanese"
        );

        // 5 items truncation (BTreeSet sorted order: de, en, es, fr, ja)
        let five: BTreeSet<String> = values.iter().cloned().collect();
        assert_eq!(
            format_multi_select_summary(&five, &entries, &values, None),
            "German, English, Spanish, + 2 more"
        );

        // Unknown value fallback
        let unknown: BTreeSet<String> = ["zz".to_owned()].into_iter().collect();
        assert_eq!(
            format_multi_select_summary(&unknown, &entries, &values, None),
            "zz"
        );
    }
}
