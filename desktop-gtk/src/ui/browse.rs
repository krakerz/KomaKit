//! Browse, Installed Extensions, and Extension Repos views.

use crate::app::{AppCtx, RefreshSlot, SourceLine, build_manga_card, plural, spawn_bg};
use crate::model::{
    ExtensionInfo, LOCAL_PACKAGE, RepoExtensionEntry, SavedPlugin, SourceFilter, SourceInfo,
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
        .css_classes(["suggested-action"])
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
    pager.set_margin_bottom(10);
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

    type WeakPageLoader = Weak<dyn Fn(i32)>;
    let load_page_self: Rc<RefCell<Option<WeakPageLoader>>> = Rc::new(RefCell::new(None));
    let load_page: Rc<dyn Fn(i32)> = {
        let ctx_c = ctx.clone();
        let sources_rc = Rc::clone(&sources_rc);
        let filters_rc = Rc::clone(&filters_rc);
        let active_filters_rc = Rc::clone(&active_filters_rc);
        let source_dd = source_dd.clone();
        let mode_dd = mode_dd.clone();
        let search = search.clone();
        let grid = grid.clone();
        let stack = stack.clone();
        let empty = empty.clone();
        let spinner = spinner.clone();
        let page_rc = Rc::clone(&page_rc);
        let has_next_rc = Rc::clone(&has_next_rc);
        let page_lbl = page_lbl.clone();
        let prev_btn = prev_btn.clone();
        let next_btn = next_btn.clone();
        let load_page_self = Rc::clone(&load_page_self);

        Rc::new(move |target_page: i32| {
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
            let sidecar = ctx_c.sidecar_client();
            let pkg_c = pkg.clone();
            let src_id = src.id.clone();
            let src_home_url = src.home_url.clone();

            spinner.set_visible(true);
            spinner.start();
            let request = request_rc.get() + 1;
            request_rc.set(request);
            page_rc.set(target_page.max(1));
            page_lbl.set_text(&format!("Page {}", page_rc.get()));
            prev_btn.set_sensitive(page_rc.get() > 1);
            next_btn.set_sensitive(false);
            ctx_c.set_status(&format!("Loading {}…", src.name));

            let ctx_done = ctx_c.clone();
            let grid_c = grid.clone();
            let stack_c = stack.clone();
            let empty_c = empty.clone();
            let spinner_c = spinner.clone();
            let has_next_c = Rc::clone(&has_next_rc);
            let next_btn_c = next_btn.clone();
            let page_num = page_rc.get();
            let request_c = Rc::clone(&request_rc);
            let page_c = Rc::clone(&page_rc);
            let shown_c = Rc::clone(&shown_rc);
            let query_key = format!("{pkg}\n{}\n{is_latest}\n{use_filters}\n{q}", src.id);
            let page_lbl_c = page_lbl.clone();
            let prev_btn_c = prev_btn.clone();
            let listing_local = pkg == LOCAL_PACKAGE && q.is_empty() && filter_snapshot.is_none();
            let lp_self_c = Rc::clone(&load_page_self);
            let sources_check = Rc::clone(&sources_rc);
            let source_dd_check = source_dd.clone();
            let mode_dd_check = mode_dd.clone();
            let search_check = search.clone();
            let active_filters_check = Rc::clone(&active_filters_rc);
            let filters_check = Rc::clone(&filters_rc);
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
                            shown_c.replace((query_key, page_num));
                            has_next_c.set(mp.has_next_page);
                            next_btn_c.set_sensitive(mp.has_next_page);
                            while let Some(c) = grid_c.first_child() {
                                grid_c.remove(&c);
                            }
                            if mp.mangas.is_empty() {
                                empty_c.set_icon_name(Some("kk-search-symbolic"));
                                empty_c.set_child(gtk4::Widget::NONE);
                                if listing_local && page_num == 1 {
                                    empty_c.set_title("No local titles yet");
                                    empty_c.set_description(Some(
                                        "Put your files in the local source folder as \
                                         Title / Chapter folder or .cbz / images. \
                                         Settings shows and changes the folder.",
                                    ));
                                } else {
                                    empty_c.set_title("No results found");
                                    empty_c.set_description(Some(
                                        "Try a different search term, mode, or source.",
                                    ));
                                }
                                stack_c.set_visible_child_name("empty");
                            } else {
                                stack_c.set_visible_child_name("grid");
                                for m in &mp.mangas {
                                    grid_c.append(&build_manga_card(
                                        &ctx_done,
                                        m,
                                        SourceLine::Hidden,
                                    ));
                                }
                            }
                            ctx_done
                                .set_status(&format!("Loaded {}", plural(mp.mangas.len(), "item")));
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
                                    .css_classes(["suggested-action", "pill"])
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
                                                lp(page_num);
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
                                    .css_classes(["suggested-action", "pill"])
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
                                            lp(page_num);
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
    *load_page_self.borrow_mut() = Some(Rc::downgrade(&load_page));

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
            for ext in ctx_c.extensions.borrow().iter() {
                for src in &ext.sources {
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
        let lp = Rc::clone(&load_page);
        refresh_btn.connect_clicked(move |_| lp(1));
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
            open_source_settings_dialog(&ctx_c, pkg, src);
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

fn open_source_settings_dialog(ctx: &AppCtx, pkg: String, src: SourceInfo) {
    let win = gtk4::Window::builder()
        .title(format!("Settings — {}", src.name))
        .transient_for(&ctx.window)
        .modal(true)
        .default_width(480)
        .default_height(520)
        .build();

    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let header = adw::HeaderBar::new();
    root.append(&header);

    let list_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    list_box.set_margin_start(16);
    list_box.set_margin_end(16);
    list_box.set_margin_top(12);
    list_box.set_margin_bottom(12);
    let loading = gtk4::Label::new(Some("Loading source settings…"));
    loading.add_css_class("dim-label");
    list_box.append(&loading);

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&list_box)
        .build();
    root.append(&scroll);
    win.set_child(Some(&root));
    win.present();

    let sc = ctx.sidecar_client();
    let pkg_c = pkg.clone();
    let src_id = src.id.clone();
    let ctx_done = ctx.clone();
    let list_c = list_box.clone();
    spawn_bg(
        move || sc.source_prefs(&pkg_c, &src_id),
        move |res| {
            while let Some(c) = list_c.first_child() {
                list_c.remove(&c);
            }
            match res {
                Ok(reply) if !reply.configurable => {
                    let lbl = gtk4::Label::new(Some("This source has no configurable settings."));
                    lbl.set_wrap(true);
                    lbl.add_css_class("dim-label");
                    list_c.append(&lbl);
                }
                Ok(reply) if reply.prefs.is_empty() => {
                    let msg = reply
                        .error
                        .unwrap_or_else(|| "No configurable settings reported.".to_owned());
                    let lbl = gtk4::Label::new(Some(&msg));
                    lbl.set_wrap(true);
                    lbl.add_css_class("dim-label");
                    list_c.append(&lbl);
                }
                Ok(reply) => {
                    if let Some(err) = reply.error {
                        let warn = gtk4::Label::new(Some(&format!("Partial settings: {err}")));
                        warn.set_wrap(true);
                        warn.set_xalign(0.0);
                        warn.add_css_class("caption");
                        warn.add_css_class("dim-label");
                        list_c.append(&warn);
                    }
                    for pref in reply.prefs {
                        let sc_save = ctx_done.sidecar_client();
                        let pkg_s = pkg.clone();
                        let src_s = src.id.clone();
                        let ctx_s = ctx_done.clone();
                        match pref.kind.as_str() {
                            "CATEGORY" => {
                                let lbl = gtk4::Label::new(Some(&pref.title));
                                lbl.set_xalign(0.0);
                                lbl.add_css_class("heading");
                                lbl.set_margin_top(8);
                                list_c.append(&lbl);
                            }
                            "SWITCH" | "CHECKBOX" => {
                                let row = adw::ActionRow::builder()
                                    .title(&pref.title)
                                    .subtitle(pref.summary.as_deref().unwrap_or_default())
                                    .build();
                                let sw = gtk4::Switch::builder()
                                    .active(pref.bool_value.unwrap_or(false))
                                    .valign(gtk4::Align::Center)
                                    .sensitive(pref.enabled)
                                    .build();
                                let key = pref.key.clone();
                                sw.connect_state_set(move |_, state| {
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
                                                "BOOL",
                                                serde_json::json!(state),
                                            )
                                        },
                                        move |r| {
                                            if let Err(e) = r {
                                                ctx_t.toast(&format!("Save failed: {e}"));
                                            }
                                        },
                                    );
                                    glib::Propagation::Proceed
                                });
                                row.add_suffix(&sw);
                                list_c.append(&row);
                            }
                            "LIST" => {
                                let row = adw::ActionRow::builder()
                                    .title(&pref.title)
                                    .subtitle(pref.summary.as_deref().unwrap_or_default())
                                    .build();
                                let refs: Vec<&str> =
                                    pref.entries.iter().map(String::as_str).collect();
                                let dd = gtk4::DropDown::new(
                                    Some(gtk4::StringList::new(&refs)),
                                    gtk4::Expression::NONE,
                                );
                                dd.set_valign(gtk4::Align::Center);
                                dd.set_sensitive(pref.enabled);
                                let cur = pref.string_value.as_deref().unwrap_or_default();
                                if let Some(idx) = pref.entry_values.iter().position(|v| v == cur) {
                                    dd.set_selected(idx as u32);
                                }
                                let key = pref.key.clone();
                                let values = pref.entry_values.clone();
                                dd.connect_selected_notify(move |d| {
                                    let Some(val) = values.get(d.selected() as usize).cloned()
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
                                        move |r| {
                                            if let Err(e) = r {
                                                ctx_t.toast(&format!("Save failed: {e}"));
                                            }
                                        },
                                    );
                                });
                                row.add_suffix(&dd);
                                list_c.append(&row);
                            }
                            "EDIT_TEXT" => {
                                let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                                let lbl = gtk4::Label::new(Some(&pref.title));
                                lbl.set_xalign(0.0);
                                lbl.add_css_class("caption-heading");
                                let entry = gtk4::Entry::new();
                                entry.set_text(pref.string_value.as_deref().unwrap_or_default());
                                entry.set_sensitive(pref.enabled);
                                let save_btn = gtk4::Button::with_label("Save");
                                let key = pref.key.clone();
                                let entry_c = entry.clone();
                                save_btn.connect_clicked(move |_| {
                                    let val = entry_c.text().to_string();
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
                                            Ok(_) => ctx_t.toast("Setting saved"),
                                            Err(e) => ctx_t.toast(&format!("Save failed: {e}")),
                                        },
                                    );
                                });
                                let inner = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                                entry.set_hexpand(true);
                                inner.append(&entry);
                                inner.append(&save_btn);
                                row.append(&lbl);
                                row.append(&inner);
                                list_c.append(&row);
                            }
                            _ => {}
                        }
                    }
                }
                Err(err) => {
                    let lbl = gtk4::Label::new(Some(&format!("Failed to load settings: {err}")));
                    lbl.set_wrap(true);
                    lbl.add_css_class("dim-label");
                    list_c.append(&lbl);
                }
            }
        },
    );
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
        .css_classes(["suggested-action"])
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
    list_box.add_css_class("boxed-list");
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
                            let status = match (trusted, ext.loaded) {
                                (true, true) => {
                                    format!(
                                        "Trusted • Loaded • {}",
                                        plural(ext.sources.len(), "source")
                                    )
                                }
                                (true, false) => "Trusted • Not loaded".to_owned(),
                                (false, true) => {
                                    format!("Loaded • {}", plural(ext.sources.len(), "source"))
                                }
                                (false, false) => "Untrusted • click Trust & Load once".to_owned(),
                            };
                            let row = adw::ActionRow::builder()
                                .title(glib::markup_escape_text(ext.display_name()))
                                .subtitle(glib::markup_escape_text(&format!(
                                    "{} • v{} • {status}",
                                    ext.package_name, ext.version_name
                                )))
                                .build();
                            if ext.is_nsfw {
                                row.add_suffix(&adult_pill());
                            }

                            let load_btn = gtk4::Button::with_label(if ext.loaded {
                                "Reload"
                            } else if trusted {
                                "Load"
                            } else {
                                "Trust & Load"
                            });
                            if !ext.loaded && !trusted {
                                load_btn.add_css_class("suggested-action");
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

                            let untrust_btn = gtk4::Button::from_icon_name("kk-trust-symbolic");
                            untrust_btn.add_css_class("flat");
                            untrust_btn.set_valign(gtk4::Align::Center);
                            untrust_btn.set_tooltip_text(Some("Revoke trust (stop auto-loading)"));
                            let pkg_u = ext.package_name.clone();
                            let ctx_u = ctx_d.clone();
                            let self_u = Rc::clone(&self_c);
                            untrust_btn.connect_clicked(move |_| {
                                ctx_u.data.borrow_mut().trusted_packages.remove(&pkg_u);
                                ctx_u.persist();
                                ctx_u.toast("Trust revoked — will not auto-load on startup");
                                if let Some(f) = self_u.borrow().as_ref() {
                                    f();
                                }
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

pub fn build_repos_view(ctx: &AppCtx) -> gtk4::Box {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    root.set_margin_start(16);
    root.set_margin_end(16);
    root.set_margin_top(12);
    root.set_margin_bottom(16);

    let add_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let url_entry = gtk4::Entry::builder()
        .placeholder_text("Add Mihon repo URL (e.g. https://.../index.min.json)")
        .hexpand(true)
        .build();
    let add_btn = gtk4::Button::builder()
        .label("Add Repo")
        .css_classes(["suggested-action"])
        .build();
    let refresh_all_btn = gtk4::Button::with_label("Refresh All");
    add_bar.append(&url_entry);
    add_bar.append(&add_btn);
    add_bar.append(&refresh_all_btn);
    root.append(&add_bar);

    let repo_list = gtk4::ListBox::new();
    repo_list.add_css_class("boxed-list");
    repo_list.set_selection_mode(gtk4::SelectionMode::None);
    root.append(&repo_list);

    let filter_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Search available repo extensions…"));
    search.set_width_chars(10);
    search.set_hexpand(true);
    let lang_entry = gtk4::Entry::builder()
        .placeholder_text("Lang (en)")
        .width_chars(8)
        .build();
    filter_bar.append(&search);
    filter_bar.append(&lang_entry);
    root.append(&filter_bar);

    let scroll = gtk4::ScrolledWindow::builder().vexpand(true).build();
    let ext_list = gtk4::ListBox::new();
    ext_list.add_css_class("boxed-list");
    ext_list.set_selection_mode(gtk4::SelectionMode::None);
    scroll.set_child(Some(&ext_list));
    root.append(&scroll);

    let render_ref: RefreshSlot = Rc::new(RefCell::new(None));
    let render_fn: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let repo_list = repo_list.clone();
        let ext_list = ext_list.clone();
        let search = search.clone();
        let lang_entry = lang_entry.clone();
        let self_ref = Rc::clone(&render_ref);
        Rc::new(move || {
            while let Some(c) = repo_list.first_child() {
                repo_list.remove(&c);
            }
            while let Some(c) = ext_list.first_child() {
                ext_list.remove(&c);
            }
            let data = ctx_c.data.borrow();
            if data.repos.is_empty() {
                repo_list.append(
                    &adw::ActionRow::builder()
                        .title("No extension repositories added")
                        .subtitle("Paste a Mihon-compatible repository URL (index.min.json or index.pb) above.")
                        .build(),
                );
            } else {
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
                        .build();
                    let del = gtk4::Button::from_icon_name("kk-delete-symbolic");
                    del.add_css_class("flat");
                    del.set_valign(gtk4::Align::Center);
                    let ctx_d = ctx_c.clone();
                    let url_d = repo.index_url.clone();
                    let self_d = Rc::clone(&self_ref);
                    del.connect_clicked(move |_| {
                        remove_repo(&mut ctx_d.data.borrow_mut(), &url_d);
                        ctx_d.persist();
                        if let Some(f) = self_d.borrow().as_ref() {
                            f();
                        }
                    });
                    row.add_suffix(&del);
                    repo_list.append(&row);
                }
            }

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
            let buttons = gtk4::SizeGroup::new(gtk4::SizeGroupMode::Horizontal);
            for entry in entries.into_iter().take(150) {
                let installed_ver = installed_pkgs.get(&entry.pkg).copied();
                let btn_label = match installed_ver {
                    Some(v) if entry.code > v => "Update",
                    Some(_) => "Reinstall",
                    None => "Install",
                };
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
                    .build();
                if entry.nsfw != 0 {
                    row.add_suffix(&adult_pill());
                }
                let inst_btn = gtk4::Button::with_label(btn_label);
                inst_btn.set_valign(gtk4::Align::Center);
                buttons.add_widget(&inst_btn);
                if btn_label != "Reinstall" {
                    inst_btn.add_css_class("suggested-action");
                }
                let sc = ctx_c.sidecar_client();
                let dl_url = entry.apk_download_url();
                let file_name = entry.apk_file_name();
                let ctx_i = ctx_c.clone();
                inst_btn.connect_clicked(move |b| {
                    b.set_sensitive(false);
                    let sc = sc.clone();
                    let u = dl_url.clone();
                    let fnm = file_name.clone();
                    let ctx_id = ctx_i.clone();
                    let bc = b.clone();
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
                                    }
                                    ctx_id.toast("Extension downloaded and installed");
                                }
                                Err(err) => ctx_id.toast(&format!("Install failed: {err}")),
                            }
                        },
                    );
                });
                row.add_suffix(&inst_btn);
                ext_list.append(&row);
            }
        })
    };
    *render_ref.borrow_mut() = Some(Rc::clone(&render_fn));

    {
        let ctx_c = ctx.clone();
        let entry = url_entry.clone();
        let r = Rc::clone(&render_fn);
        add_btn.connect_clicked(move |b| {
            let raw = entry.text().trim().to_owned();
            if raw.is_empty() {
                return;
            }
            b.set_sensitive(false);
            let ctx_d = ctx_c.clone();
            let entry_c = entry.clone();
            let r_d = Rc::clone(&r);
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
                        }
                        Err(err) => ctx_d.toast(&format!("Repo error: {err}")),
                    }
                },
            );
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
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    root.set_margin_start(16);
    root.set_margin_end(16);
    root.set_margin_top(12);
    root.set_margin_bottom(16);

    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let pick_btn = gtk4::Button::builder()
        .label("Load Plugin APK…")
        .css_classes(["suggested-action"])
        .build();
    bar.append(&pick_btn);
    root.append(&bar);

    let list = gtk4::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk4::SelectionMode::None);
    root.append(&list);

    let render_ref: RefreshSlot = Rc::new(RefCell::new(None));
    let render: Rc<dyn Fn()> = {
        let ctx_c = ctx.clone();
        let list = list.clone();
        let self_ref = Rc::clone(&render_ref);
        Rc::new(move || {
            while let Some(c) = list.first_child() {
                list.remove(&c);
            }
            let plugins = ctx_c.data.borrow().plugins.clone();
            if plugins.is_empty() {
                list.append(
                    &adw::ActionRow::builder()
                        .title("No plugins loaded")
                        .subtitle("Select a KomaKit plugin APK (e.g. Fukidashi) to inspect its descriptor.")
                        .build(),
                );
                return;
            }
            for p in plugins {
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&p.package_name))
                    .subtitle(glib::markup_escape_text(&format!(
                        "api={} • {}",
                        p.api_version, p.describe_json
                    )))
                    .build();
                let del_btn = gtk4::Button::builder()
                    .icon_name("kk-delete-symbolic")
                    .css_classes(["flat"])
                    .valign(gtk4::Align::Center)
                    .tooltip_text("Remove plugin")
                    .build();
                let pkg_rm = p.package_name.clone();
                let ctx_d = ctx_c.clone();
                let self_d = Rc::clone(&self_ref);
                del_btn.connect_clicked(move |_| {
                    ctx_d
                        .data
                        .borrow_mut()
                        .plugins
                        .retain(|x| x.package_name != pkg_rm);
                    ctx_d.persist();
                    ctx_d.toast("Plugin removed");
                    if let Some(f) = self_d.borrow().as_ref() {
                        f();
                    }
                });
                row.add_suffix(&del_btn);
                list.append(&row);
            }
        })
    };
    *render_ref.borrow_mut() = Some(Rc::clone(&render));

    {
        let ctx_c = ctx.clone();
        let r = Rc::clone(&render);
        pick_btn.connect_clicked(move |_| {
            let dlg = gtk4::FileDialog::builder()
                .title("Select Plugin APK")
                .build();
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
                        let ctx_p = ctx_d.clone();
                        let r_p = Rc::clone(&r_d);
                        spawn_bg(
                            move || sc.plugin_describe(&p).map(|d| (p, d)),
                            move |res| match res {
                                Ok((apk_path, desc)) => {
                                    let saved = SavedPlugin {
                                        package_name: desc.package_name.clone(),
                                        apk_path,
                                        api_version: desc.api_version,
                                        describe_json: desc.describe_json,
                                    };
                                    {
                                        let mut data = ctx_p.data.borrow_mut();
                                        data.plugins
                                            .retain(|x| x.package_name != saved.package_name);
                                        data.plugins.push(saved);
                                    }
                                    ctx_p.persist();
                                    ctx_p.toast(&format!(
                                        "Plugin {} loaded (api={}, {}ms)",
                                        desc.package_name, desc.api_version, desc.load_time_ms
                                    ));
                                    r_p();
                                }
                                Err(err) => ctx_p.toast(&format!("Plugin describe failed: {err}")),
                            },
                        );
                    }
                },
            );
        });
    }

    render();
    root
}
