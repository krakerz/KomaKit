//! Lazy webtoon strip: every page has a fixed-size slot, pixels are held only near the viewport.
//!
//! Layout is a vertical stack without spacing, so page positions are the running sum of the slot
//! heights (`tops`, one entry per page plus the total height).

use crate::app::{
    DecodedImage, apply_decoded_image, decode_image_scaled_with_render, spawn_image_job,
};
use crate::model::{PageItem, ReaderScale};
use crate::sidecar::CancelToken;
use crate::ui::plugin_overlay::ReaderPluginCoordinator;
use crate::ui::reader::PageSource;
use gtk4::glib;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::panic::{self, AssertUnwindSafe};
use std::rc::{Rc, Weak};

/// Placeholder `height / width` until a page of the chapter has been decoded.
const DEFAULT_ASPECT: f64 = 1.4;
/// Pages are loaded within this many viewport heights of the viewport.
const LOAD_MARGIN: f64 = 2.0;
/// Pages are released beyond this many viewport heights; wider than the load margin so that
/// scrolling back and forth does not reload.
const RELEASE_MARGIN: f64 = 5.0;
/// Matches the image worker pool: queuing more would fix their order before the reader scrolls.
const MAX_IN_FLIGHT: usize = 3;

/// How a strip is first shown.
pub(super) struct Opening {
    pub(super) scale: ReaderScale,
    /// Page width and, for fit-height, page height.
    pub(super) target: (i32, i32),
    /// Zoom multiplier (used for `Original` scaling, where `target` is ignored).
    pub(super) zoom: f64,
    pub(super) page: usize,
}

/// Logical on-screen size of a `source`-sized image in a `target`-sized area.
pub(super) fn display_size(
    scale: ReaderScale,
    target: (i32, i32),
    source: (u32, u32),
) -> (i32, i32) {
    display_size_zoom(scale, target, source, 1.0)
}

/// Like [`display_size`], but applies `zoom` in `ReaderScale::Original` mode.
pub(super) fn display_size_zoom(
    scale: ReaderScale,
    target: (i32, i32),
    source: (u32, u32),
    zoom: f64,
) -> (i32, i32) {
    let (w, h) = (f64::from(source.0.max(1)), f64::from(source.1.max(1)));
    let scaled = |v: f64| (v.round() as i32).max(1);
    match scale {
        ReaderScale::Original => (scaled(w * zoom), scaled(h * zoom)),
        ReaderScale::FitHeight => (scaled(f64::from(target.1) * w / h), target.1),
        ReaderScale::FitWidth | ReaderScale::FitPage => {
            (target.0, scaled(f64::from(target.0) * h / w))
        }
    }
}

fn tops_of(heights: impl IntoIterator<Item = i32>) -> Vec<f64> {
    let mut total = 0.0;
    let mut tops = vec![total];
    for h in heights {
        total += f64::from(h);
        tops.push(total);
    }
    tops
}

/// Index of the page covering `y`, clamped to the existing pages (0 when there are none).
fn page_at(tops: &[f64], y: f64) -> usize {
    let pages = tops.len().saturating_sub(1);
    tops.partition_point(|&t| t <= y)
        .saturating_sub(1)
        .min(pages.saturating_sub(1))
}

/// Pages intersecting the viewport widened by `margin` viewport heights on both sides.
fn pages_within(tops: &[f64], value: f64, view: f64, margin: f64) -> Range<usize> {
    let pages = tops.len().saturating_sub(1);
    if pages == 0 || view <= 0.0 {
        return 0..0;
    }
    let low = value - margin * view;
    let high = value + view + margin * view;
    let end = tops[..pages].partition_point(|&t| t < high);
    page_at(tops, low)..end
}

/// `range` ordered by distance from the viewport, visible pages first from the top.
fn load_order(tops: &[f64], range: Range<usize>, value: f64, view: f64) -> Vec<usize> {
    let distance = |i: usize| (tops[i] - (value + view)).max(value - tops[i + 1]).max(0.0);
    let mut order: Vec<usize> = range.collect();
    order.sort_by(|&a, &b| distance(a).total_cmp(&distance(b)));
    order
}

/// The page being read: the last one at the bottom, else the one a third down the viewport.
fn current_page(tops: &[f64], value: f64, view: f64) -> usize {
    let total = tops.last().copied().unwrap_or(0.0);
    if value + view >= total - 1.0 {
        tops.len().saturating_sub(2)
    } else {
        page_at(tops, value + view / 3.0)
    }
}

/// The page at the top of the viewport and how far into it the viewport starts.
fn anchor(tops: &[f64], value: f64) -> (usize, f64) {
    let page = page_at(tops, value);
    (page, value - tops.get(page).copied().unwrap_or(0.0))
}

/// The scroll position that puts `anchor` back at the top of the viewport.
fn anchored_value(tops: &[f64], (page, offset): (usize, f64)) -> f64 {
    match tops.get(page..page + 2) {
        Some(&[top, bottom]) => top + offset.min(bottom - top),
        _ => 0.0,
    }
}

/// `anchor` with its offset scaled by how much its own page's height changed.
fn scaled_anchor(old: &[f64], new: &[f64], (page, offset): (usize, f64)) -> (usize, f64) {
    let height = |tops: &[f64]| match tops.get(page..page + 2) {
        Some(&[top, bottom]) => bottom - top,
        _ => 0.0,
    };
    let before = height(old);
    let offset = if before > 0.0 {
        offset * height(new) / before
    } else {
        0.0
    };
    (page, offset)
}

/// Whether pages decoded for the `old` target are too small for the `new` one.
fn needs_sharper(scale: ReaderScale, old: (i32, i32), new: (i32, i32)) -> bool {
    match scale {
        ReaderScale::Original => false,
        ReaderScale::FitHeight => new.1 > old.1,
        ReaderScale::FitWidth | ReaderScale::FitPage => new.0 > old.0,
    }
}

/// The page to show at the top after moving `delta` pages from scroll position `value`,
/// or `None` when already at the start or end of the chapter.
fn step_target(tops: &[f64], value: f64, view: f64, delta: isize) -> Option<usize> {
    let pages = tops.len().saturating_sub(1);
    if pages == 0 || delta == 0 {
        return None;
    }
    let total = tops.last().copied().unwrap_or(0.0);
    if delta > 0 && view > 0.0 && value + view >= total - 1.0 {
        return None;
    }
    // Half a pixel so that a position resting exactly on a page top counts as that page.
    let next = page_at(tops, value + 0.5) as isize + delta;
    if next < 0 || next >= pages as isize {
        None
    } else {
        Some(next as usize)
    }
}

/// What a resize does with the offset into the page at the top of the viewport.
#[derive(Clone, Copy)]
enum Offset {
    /// The page itself kept its size; only others changed.
    Kept,
    /// Every page was re-fitted.
    Scaled,
}

enum Load {
    Idle,
    Loading(CancelToken),
    Loaded,
    Failed,
}

struct Slot {
    page: PageItem,
    /// Sizes the slot; the picture is an overlay so that its texture never affects layout.
    frame: gtk4::Box,
    picture: gtk4::Picture,
    canvas: gtk4::DrawingArea,
    size: (i32, i32),
    source_size: Option<(u32, u32)>,
    load: Load,
}

/// The webtoon pages shown in a reader's scrolled window.
pub(super) struct Strip {
    scroll: gtk4::ScrolledWindow,
    source: PageSource,
    plugins: Rc<ReaderPluginCoordinator>,
    scale: ReaderScale,
    target: Cell<(i32, i32)>,
    zoom: Cell<f64>,
    slots: RefCell<Vec<Slot>>,
    /// Page held at the top of the viewport until the reader scrolls.
    pin: Cell<Option<usize>>,
    /// Set by a re-fit until the reader scrolls: other pages may now be under the reading point,
    /// which must not count as progress.
    held: Cell<bool>,
    /// Whether the opening position has been applied to a real layout.
    placed: Cell<bool>,
    /// Set while this strip moves the adjustment itself.
    moving: Cell<bool>,
    queued: Cell<bool>,
    /// Sum and count of the decoded pages' `height / width`.
    aspect: Cell<(f64, u32)>,
    handlers: RefCell<Vec<glib::SignalHandlerId>>,
    loaded_paths: RefCell<HashMap<usize, String>>,
    on_page: Box<dyn Fn(usize)>,
}

impl Strip {
    /// Appends a slot per page to `container`. `on_page` receives the page being read once it can
    /// be told.
    pub(super) fn new(
        scroll: &gtk4::ScrolledWindow,
        container: &gtk4::Box,
        source: PageSource,
        plugins: Rc<ReaderPluginCoordinator>,
        pages: Vec<PageItem>,
        opening: Opening,
        on_page: impl Fn(usize) + 'static,
    ) -> Rc<Self> {
        let Opening {
            scale,
            target,
            zoom,
            page: start,
        } = opening;
        let estimate = estimated_size(scale, target, DEFAULT_ASPECT);
        let last = pages.len().saturating_sub(1);
        let slots = pages
            .into_iter()
            .enumerate()
            .map(|(page_idx, page)| {
                let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                frame.set_size_request(estimate.0, estimate.1);
                let picture = gtk4::Picture::new();
                picture.set_content_fit(gtk4::ContentFit::Fill);
                let canvas = gtk4::DrawingArea::new();
                canvas.set_hexpand(true);
                canvas.set_vexpand(true);
                let plugins_draw = Rc::clone(&plugins);
                canvas.set_draw_func(move |area, cr, w, h| {
                    plugins_draw.draw_page_overlay(area, cr, w, h, page_idx, false, true);
                });
                let click = gtk4::GestureClick::builder().button(1).build();
                let plugins_click = Rc::clone(&plugins);
                click.connect_pressed(move |g, n_press, x, y| {
                    if n_press == 1 && plugins_click.handle_canvas_click(page_idx, x, y) {
                        g.set_state(gtk4::EventSequenceState::Claimed);
                    }
                });
                canvas.add_controller(click);
                let overlay = gtk4::Overlay::new();
                overlay.set_halign(gtk4::Align::Center);
                overlay.set_child(Some(&frame));
                overlay.add_overlay(&picture);
                overlay.add_overlay(&canvas);
                container.append(&overlay);
                Slot {
                    page,
                    frame,
                    picture,
                    canvas,
                    size: estimate,
                    source_size: None,
                    load: Load::Idle,
                }
            })
            .collect();

        let strip = Rc::new(Self {
            scroll: scroll.clone(),
            source,
            plugins,
            scale,
            target: Cell::new(target),
            zoom: Cell::new(zoom),
            slots: RefCell::new(slots),
            pin: Cell::new(Some(start.min(last))),
            held: Cell::new(false),
            placed: Cell::new(false),
            moving: Cell::new(false),
            queued: Cell::new(false),
            aspect: Cell::new((0.0, 0)),
            handlers: RefCell::new(Vec::new()),
            loaded_paths: RefCell::new(HashMap::new()),
            on_page: Box::new(on_page),
        });

        let adj = scroll.vadjustment();
        let weak = Rc::downgrade(&strip);
        let scrolled = adj.connect_value_changed(move |_| {
            if let Some(s) = weak.upgrade() {
                if s.placed.get() && !s.moving.get() {
                    s.pin.set(None);
                    s.held.set(false);
                }
                s.schedule();
            }
        });
        let weak = Rc::downgrade(&strip);
        let resized = adj.connect_changed(move |_| {
            if let Some(s) = weak.upgrade() {
                s.schedule();
            }
        });
        strip.handlers.borrow_mut().extend([scrolled, resized]);
        strip.schedule();
        strip
    }

    /// Re-fits the pages to `target` and `zoom`, keeping the reading position.
    pub(super) fn set_target(self: &Rc<Self>, target: (i32, i32), zoom: f64) {
        let old = self.target.replace(target);
        let old_zoom = self.zoom.replace(zoom);
        let zoom_changed = (old_zoom - zoom).abs() >= 0.001;
        if old == target && !zoom_changed {
            return;
        }
        if self.placed.get() && self.pin.get().is_none() {
            self.held.set(true);
        }
        self.resize(Offset::Scaled);
        if needs_sharper(self.scale, old, target) {
            self.reload();
        }
        self.schedule();
    }

    /// Marks decoded and in-flight pages for loading again; their pictures stay until replaced.
    fn reload(&self) {
        for slot in self.slots.borrow_mut().iter_mut() {
            match &slot.load {
                Load::Loading(token) => token.cancel(),
                Load::Loaded => {}
                Load::Idle | Load::Failed => continue,
            }
            slot.load = Load::Idle;
        }
    }

    /// Scrolls to the top of the page `delta` pages away.
    /// Returns `false` when already at the chapter boundary in the step direction.
    pub(super) fn step(self: &Rc<Self>, delta: isize) -> bool {
        if delta == 0 {
            return true;
        }
        let tops = self.tops();
        let adj = self.scroll.vadjustment();
        if !self.placed.get() {
            let pages = tops.len().saturating_sub(1);
            if pages == 0 {
                return false;
            }
            let next = self.pin.get().unwrap_or(0) as isize + delta;
            if next < 0 || next >= pages as isize {
                return false;
            }
            self.pin.set(Some(next as usize));
            return true;
        }
        let Some(page) = step_target(&tops, adj.value(), adj.page_size(), delta) else {
            return false;
        };
        self.pin.set(None);
        adj.set_value(tops.get(page).copied().unwrap_or(0.0));
        self.schedule();
        true
    }

    /// Returns the local image path recorded for `index`, if decoded.
    pub(super) fn loaded_path(&self, index: usize) -> Option<String> {
        self.loaded_paths.borrow().get(&index).cloned()
    }

    /// Scrolls to the top of page `index` (clamped to the valid page range).
    pub(super) fn scroll_to_page(self: &Rc<Self>, index: usize) {
        let tops = self.tops();
        let pages = tops.len().saturating_sub(1);
        if pages == 0 {
            return;
        }
        let page = index.min(pages - 1);
        if !self.placed.get() {
            self.pin.set(Some(page));
            return;
        }
        self.pin.set(None);
        self.held.set(false);
        let total = tops.last().copied().unwrap_or(0.0);
        let adj = self.scroll.vadjustment();
        let target = tops.get(page).copied().unwrap_or(0.0);
        let max_val = (total - adj.page_size()).max(0.0);
        self.set_position(target.clamp(0.0, max_val), total);
        self.schedule();
    }

    /// Scrolls by `fraction` of the viewport height.
    pub(super) fn scroll_by(self: &Rc<Self>, fraction: f64) {
        if !self.placed.get() {
            return;
        }
        let adj = self.scroll.vadjustment();
        self.pin.set(None);
        adj.set_value(adj.value() + fraction * adj.page_size());
        self.schedule();
    }

    fn tops(&self) -> Vec<f64> {
        tops_of(self.slots.borrow().iter().map(|s| s.size.1))
    }

    /// Moves the adjustment, growing its range first so the value is not clamped to the range of
    /// the previous layout.
    fn set_position(&self, value: f64, total: f64) {
        let adj = self.scroll.vadjustment();
        self.moving.set(true);
        adj.set_upper(total.max(adj.page_size()));
        adj.set_value(value);
        self.moving.set(false);
    }

    /// Runs [`Self::update`] once, on the next frame.
    fn schedule(self: &Rc<Self>) {
        if self.queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        self.scroll.add_tick_callback(move |_, _| {
            if let Some(s) = weak.upgrade() {
                s.update();
            }
            glib::ControlFlow::Break
        });
    }

    /// Releases far pages, starts loading near ones and reports the page being read.
    fn update(self: &Rc<Self>) {
        self.queued.set(false);
        let view = self.scroll.vadjustment().page_size();
        // Nothing is laid out yet; a zero range would look like the bottom of the chapter.
        if view <= 1.0 || self.slots.borrow().is_empty() {
            return;
        }
        let tops = self.tops();
        let total = tops.last().copied().unwrap_or(0.0);
        if !self.placed.replace(true) {
            let page = self.pin.get().unwrap_or(0);
            self.set_position(tops.get(page).copied().unwrap_or(0.0), total);
        }
        let value = self.scroll.vadjustment().value();

        let wanted = pages_within(&tops, value, view, LOAD_MARGIN);
        let kept = pages_within(&tops, value, view, RELEASE_MARGIN);
        let ordered_wanted = load_order(&tops, wanted.clone(), value, view);
        let mut evicted = Vec::new();
        let start: Vec<usize> = {
            let mut slots = self.slots.borrow_mut();
            for (i, slot) in slots.iter_mut().enumerate() {
                // Whatever the load state: a page waiting to be reloaded still has its picture.
                if !kept.contains(&i) {
                    slot.picture.set_paintable(gtk4::gdk::Paintable::NONE);
                    evicted.push(i);
                }
                match &slot.load {
                    Load::Loading(token) if !kept.contains(&i) => token.cancel(),
                    Load::Loaded if !kept.contains(&i) => {}
                    // Forgotten once out of reach, so that coming back retries.
                    Load::Failed if !wanted.contains(&i) => {}
                    _ => continue,
                }
                slot.load = Load::Idle;
            }
            let busy = slots
                .iter()
                .filter(|s| matches!(s.load, Load::Loading(_)))
                .count();
            ordered_wanted
                .iter()
                .copied()
                .filter(|&i| matches!(slots[i].load, Load::Idle))
                .take(MAX_IN_FLIGHT.saturating_sub(busy))
                .collect()
        };
        for i in evicted {
            self.plugins.cancel_page(i);
        }
        self.plugins.update_visible_window(&ordered_wanted);
        for i in start {
            self.load(i);
        }

        let page = {
            let slots = self.slots.borrow();
            let loaded = |s: &Slot| matches!(s.load, Load::Loaded);
            if total <= view + 0.5 {
                slots.iter().all(loaded).then(|| slots.len() - 1)
            } else if let Some(pin) = self.pin.get() {
                slots.get(pin).is_some_and(loaded).then_some(pin)
            } else {
                Some(current_page(&tops, value, view))
            }
        };
        if let Some(page) = page.filter(|_| !self.held.get()) {
            (self.on_page)(page);
        }
    }

    fn load(self: &Rc<Self>, index: usize) {
        let token = CancelToken::new();
        let (page, total_pages) = {
            let mut slots = self.slots.borrow_mut();
            let total = slots.len();
            let Some(slot) = slots.get_mut(index) else {
                return;
            };
            slot.load = Load::Loading(token.clone());
            (slot.page.clone(), total)
        };
        let source = self.source.clone();
        let (scale, target) = (self.scale, self.target.get());
        let density = self.scroll.scale_factor().max(1) as u32;
        let weak: Weak<Self> = Rc::downgrade(self);
        spawn_image_job(
            &token,
            move |token| {
                // A panicking decoder must still report back, or the slot stays busy.
                panic::catch_unwind(AssertUnwindSafe(|| {
                    let (raw_path, render_cfg) =
                        source.resolved_page_path(&page, total_pages, token)?;
                    let (decoded, width, height) =
                        decode_image_scaled_with_render(&raw_path, render_cfg.as_ref(), |w, h| {
                            if scale == ReaderScale::Original {
                                w
                            } else {
                                let shown = display_size(scale, target, (w, h)).0;
                                shown.unsigned_abs().saturating_mul(density)
                            }
                        })?;
                    Ok((raw_path, decoded, width, height))
                }))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("image decoder panicked")))
            },
            move |result| {
                if let Some(s) = weak.upgrade() {
                    s.finish(index, result);
                }
            },
        );
    }

    fn finish(
        self: &Rc<Self>,
        index: usize,
        result: anyhow::Result<(String, DecodedImage, u32, u32)>,
    ) {
        match result {
            Ok((raw_path, image, width, height)) => {
                let notify = {
                    let mut slots = self.slots.borrow_mut();
                    let total = slots.len();
                    if let Some(slot) = slots.get_mut(index) {
                        if slot.source_size.is_none() && width > 0 {
                            let (sum, count) = self.aspect.get();
                            let aspect = f64::from(height) / f64::from(width);
                            self.aspect.set((sum + aspect, count + 1));
                        }
                        slot.source_size = Some((width, height));
                        slot.load = Load::Loaded;
                        apply_decoded_image(&slot.picture, image);
                        Some((total, slot.page.image_url.clone(), slot.canvas.clone()))
                    } else {
                        None
                    }
                };
                if let Some((total, image_url, canvas)) = notify {
                    self.loaded_paths
                        .borrow_mut()
                        .insert(index, raw_path.clone());
                    self.plugins.on_page_image_ready(
                        index,
                        &raw_path,
                        (width, height),
                        total,
                        &image_url,
                        &canvas,
                    );
                }
                self.resize(Offset::Kept);
            }
            Err(err) => {
                tracing::warn!("loading page {}: {err:#}", index + 1);
                if let Some(slot) = self.slots.borrow_mut().get_mut(index) {
                    slot.load = Load::Failed;
                }
            }
        }
        self.schedule();
    }

    /// Applies real and estimated sizes, keeping what the reader is looking at in place.
    fn resize(&self, offset: Offset) {
        let old = self.tops();
        let value = self.scroll.vadjustment().value();
        let kept = anchor(&old, value);
        let (sum, count) = self.aspect.get();
        let aspect = if count == 0 {
            DEFAULT_ASPECT
        } else {
            sum / f64::from(count)
        };
        let target = self.target.get();
        let zoom = self.zoom.get();
        let estimate = estimated_size(self.scale, target, aspect);
        for slot in self.slots.borrow_mut().iter_mut() {
            let size = slot.source_size.map_or(estimate, |source| {
                display_size_zoom(self.scale, target, source, zoom)
            });
            if size != slot.size {
                slot.size = size;
                slot.frame.set_size_request(size.0, size.1);
            }
        }
        let new = self.tops();
        if self.placed.get() && new != old {
            let position = match (self.pin.get(), offset) {
                (Some(page), _) => new.get(page).copied().unwrap_or(0.0),
                (None, Offset::Kept) => anchored_value(&new, kept),
                (None, Offset::Scaled) => anchored_value(&new, scaled_anchor(&old, &new, kept)),
            };
            self.set_position(position, new.last().copied().unwrap_or(0.0));
        }
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        let adj = self.scroll.vadjustment();
        for id in self.handlers.get_mut().drain(..) {
            adj.disconnect(id);
        }
        for slot in self.slots.get_mut() {
            if let Load::Loading(token) = &slot.load {
                token.cancel();
            }
        }
    }
}

/// Slot size of a page not decoded yet. Its real width is unknown, so `Original` assumes the
/// target width.
fn estimated_size(scale: ReaderScale, target: (i32, i32), aspect: f64) -> (i32, i32) {
    let scale = match scale {
        ReaderScale::Original => ReaderScale::FitWidth,
        other => other,
    };
    display_size(
        scale,
        target,
        (1000, (aspect * 1000.0).round().max(1.0) as u32),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn even(pages: usize) -> Vec<f64> {
        tops_of(std::iter::repeat_n(1000, pages))
    }

    #[test]
    fn empty_chapter_has_nothing_to_show() {
        let tops = even(0);
        assert_eq!(page_at(&tops, 0.0), 0);
        assert_eq!(pages_within(&tops, 0.0, 700.0, LOAD_MARGIN), 0..0);
        assert_eq!(current_page(&tops, 0.0, 700.0), 0);
        assert_eq!(anchored_value(&tops, anchor(&tops, 0.0)), 0.0);
        assert_eq!(step_target(&tops, 0.0, 700.0, 1), None);
    }

    #[test]
    fn one_page() {
        let tops = even(1);
        assert_eq!(pages_within(&tops, 0.0, 700.0, LOAD_MARGIN), 0..1);
        assert_eq!(current_page(&tops, 0.0, 700.0), 0);
        assert_eq!(step_target(&tops, 0.0, 700.0, 1), None);
        assert_eq!(step_target(&tops, 0.0, 700.0, -1), None);
    }

    #[test]
    fn zero_height_viewport_loads_nothing() {
        assert_eq!(pages_within(&even(5), 0.0, 0.0, LOAD_MARGIN), 0..0);
    }

    #[test]
    fn first_and_last_page() {
        let tops = even(10);
        assert_eq!(pages_within(&tops, 0.0, 500.0, LOAD_MARGIN), 0..2);
        assert_eq!(pages_within(&tops, 9500.0, 500.0, LOAD_MARGIN), 8..10);
        assert_eq!(current_page(&tops, 0.0, 500.0), 0);
        assert_eq!(current_page(&tops, 9500.0, 500.0), 9);
        assert_eq!(current_page(&tops, 1900.0, 600.0), 2);
        assert_eq!(step_target(&tops, 0.0, 500.0, -1), None);
        assert_eq!(step_target(&tops, 9000.0, 500.0, 1), None);
        assert_eq!(step_target(&tops, 3000.0, 500.0, -1), Some(2));
        assert_eq!(step_target(&tops, 3400.0, 500.0, 1), Some(4));
    }

    #[test]
    fn short_last_page_counts_at_the_bottom() {
        let tops = tops_of([1000, 1000, 100]);
        assert_eq!(current_page(&tops, 1400.0, 700.0), 2);
        assert_eq!(current_page(&tops, 1300.0, 700.0), 1);
        assert_eq!(step_target(&tops, 1400.0, 700.0, 1), None);
        assert_eq!(step_target(&tops, 1300.0, 700.0, 1), Some(2));
    }

    #[test]
    fn page_taller_than_the_viewport() {
        let tops = tops_of([20_000, 20_000]);
        assert_eq!(pages_within(&tops, 8000.0, 700.0, LOAD_MARGIN), 0..1);
        assert_eq!(current_page(&tops, 8000.0, 700.0), 0);
        assert_eq!(anchor(&tops, 8000.0), (0, 8000.0));
    }

    #[test]
    fn release_margin_is_wider_than_load_margin() {
        let tops = even(30);
        let load = pages_within(&tops, 10_000.0, 1000.0, LOAD_MARGIN);
        let keep = pages_within(&tops, 10_000.0, 1000.0, RELEASE_MARGIN);
        assert_eq!(load, 8..13);
        assert_eq!(keep, 5..16);
    }

    #[test]
    fn nearest_pages_load_first() {
        let tops = even(10);
        assert_eq!(
            load_order(&tops, 2..8, 4200.0, 1000.0),
            vec![4, 5, 3, 6, 2, 7]
        );
    }

    #[test]
    fn anchor_survives_resizing_above_and_shrinking() {
        let old = tops_of([1400, 1400, 1400]);
        let kept = anchor(&old, 3000.0);
        assert_eq!(kept, (2, 200.0));
        assert_eq!(anchored_value(&tops_of([3000, 1400, 1400]), kept), 4600.0);
        assert_eq!(anchored_value(&tops_of([1400, 1400, 100]), kept), 2900.0);
    }

    #[test]
    fn refit_keeps_the_place_within_the_page() {
        let old = tops_of([1400, 1400, 1400]);
        let new = tops_of([700, 700, 700]);
        let refit = |value| anchored_value(&new, scaled_anchor(&old, &new, anchor(&old, value)));
        assert_eq!(refit(0.0), 0.0);
        assert_eq!(refit(700.0), 350.0);
        assert_eq!(refit(2100.0), 1050.0);
        assert_eq!(refit(3500.0), 1750.0);
    }

    #[test]
    fn refit_of_a_zero_height_page_starts_at_its_top() {
        let old = tops_of([1000, 0]);
        let new = tops_of([500, 300]);
        assert_eq!(scaled_anchor(&old, &new, (1, 0.0)), (1, 0.0));
        assert_eq!(scaled_anchor(&even(0), &even(0), (0, 0.0)), (0, 0.0));
    }

    #[test]
    fn only_a_larger_fit_needs_sharper_pages() {
        let old = (600, 700);
        let (wider, taller, smaller) = ((900, 700), (600, 900), (400, 500));
        for scale in [ReaderScale::FitWidth, ReaderScale::FitPage] {
            assert!(needs_sharper(scale, old, wider));
            assert!(!needs_sharper(scale, old, taller));
            assert!(!needs_sharper(scale, old, smaller));
        }
        assert!(needs_sharper(ReaderScale::FitHeight, old, taller));
        assert!(!needs_sharper(ReaderScale::FitHeight, old, wider));
        assert!(!needs_sharper(ReaderScale::FitHeight, old, smaller));
        assert!(!needs_sharper(ReaderScale::Original, old, wider));
    }

    #[test]
    fn sizes_follow_the_scale() {
        let target = (900, 700);
        let source = (800, 3000);
        assert_eq!(
            display_size(ReaderScale::FitWidth, target, source),
            (900, 3375)
        );
        assert_eq!(
            display_size(ReaderScale::FitHeight, target, source),
            (187, 700)
        );
        assert_eq!(
            display_size(ReaderScale::Original, target, source),
            (800, 3000)
        );
        assert_eq!(
            display_size_zoom(ReaderScale::Original, target, source, 1.5),
            (1200, 4500)
        );
        assert_eq!(
            display_size_zoom(ReaderScale::Original, target, source, 0.5),
            (400, 1500)
        );
        assert_eq!(
            estimated_size(ReaderScale::Original, target, DEFAULT_ASPECT),
            (900, 1260)
        );
    }
}
