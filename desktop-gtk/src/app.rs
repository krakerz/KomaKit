//! Shared GTK application context and background-thread dispatch helper.

use crate::cache::DesktopCache;
use crate::model::{AppStateData, ChapterItem, ExtensionInfo, MangaItem, ReaderMode};
use crate::sidecar::{CancelToken, SidecarClient};
use crate::store::StateStore;
use crate::ui::cover_grid::{COVER_WIDTH, cover_frame, cover_height};
use crate::ui::downloads::{ActiveDownload, stable_hash};
use futures_channel::oneshot;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

const IMAGE_WORKERS: usize = 3;

pub type RefreshSlot = Rc<RefCell<Option<Rc<dyn Fn()>>>>;
pub type OptAction = Rc<RefCell<Option<Box<dyn Fn()>>>>;
pub type OptCb<T> = Rc<RefCell<Option<Box<dyn Fn(T)>>>>;

#[derive(Debug, Clone)]
pub enum Route {
    Browse,
    GlobalSearch,
    Extensions,
    Settings,
}

#[derive(Debug, Clone)]
pub struct ReaderTarget {
    pub manga: MangaItem,
    pub chapters: Vec<ChapterItem>,
    pub chapter_index: usize,
    pub initial_page: usize,
    pub mode: ReaderMode,
}

#[derive(Clone)]
pub struct AppCtx {
    pub store: StateStore,
    pub cache: DesktopCache,
    pub data: Rc<RefCell<AppStateData>>,
    pub sidecar: Rc<RefCell<SidecarClient>>,
    pub extensions: Rc<RefCell<Vec<ExtensionInfo>>>,
    pub toast_overlay: adw::ToastOverlay,
    pub window: adw::ApplicationWindow,
    pub status_label: gtk4::Label,
    pub browser_banner: adw::Banner,
    pub paned: gtk4::Paned,
    pub right_stack: gtk4::Stack,
    pub details_slot: gtk4::Box,
    pub reader_slot: gtk4::Box,
    pub navigate_cb: OptCb<Route>,
    pub open_details_cb: OptCb<MangaItem>,
    pub open_reader_cb: OptCb<ReaderTarget>,
    pub refresh_library_cb: OptAction,
    pub refresh_history_cb: OptAction,
    pub refresh_browse_cb: OptAction,
    pub refresh_global_search_cb: OptAction,
    pub refresh_downloads_cb: OptAction,
    pub toggle_sidebar_cb: OptAction,
    pub sync_layout_cb: OptAction,
    pub set_extensions_badge_cb: OptCb<usize>,
    pub set_plugins_badge_cb: OptCb<usize>,
    pub refresh_shortcuts_cb: OptAction,
    pub has_overlay_plugin: Rc<Cell<bool>>,
    pub reader_title: Rc<RefCell<Option<String>>>,
    pub active_download: Rc<RefCell<Option<ActiveDownload>>>,
    pub pending_global_query: Rc<RefCell<Option<String>>>,
    pub capturing_shortcut: Rc<Cell<bool>>,
}

impl AppCtx {
    pub fn persist(&self) {
        let snapshot = self.data.borrow().clone();
        if let Err(err) = self.store.save(&snapshot) {
            self.toast(&format!("Failed to save state: {err}"));
        }
    }

    /// Keeps the memo of a library title up to date with what its source last sent.
    pub fn remember_memo(&self, manga: &MangaItem) {
        let key = manga.key();
        let changed = {
            let mut data = self.data.borrow_mut();
            match data.library.iter_mut().find(|m| m.key() == key) {
                Some(saved) if saved.memo != manga.memo => {
                    saved.memo.clone_from(&manga.memo);
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.persist();
        }
    }

    pub fn toast(&self, message: &str) {
        let toast = adw::Toast::builder().title(message).timeout(4).build();
        self.toast_overlay.add_toast(toast);
    }

    pub fn set_status(&self, text: &str) {
        self.status_label.set_text(text);
    }

    pub fn navigate(&self, route: Route) {
        if let Some(cb) = self.navigate_cb.borrow().as_ref() {
            cb(route);
        }
    }

    pub fn set_extensions_update_count(&self, count: usize) {
        if let Some(cb) = self.set_extensions_badge_cb.borrow().as_ref() {
            cb(count);
        }
    }

    pub fn set_plugins_update_count(&self, count: usize) {
        if let Some(cb) = self.set_plugins_badge_cb.borrow().as_ref() {
            cb(count);
        }
    }

    pub fn set_has_overlay_plugin(&self, active: bool) {
        let prev = self.has_overlay_plugin.replace(active);
        if prev != active
            && let Some(cb) = self.refresh_shortcuts_cb.borrow().as_ref()
        {
            cb();
        }
    }

    pub fn sync_overlay_plugin_state(&self, plugins: &[crate::model::PluginInfo]) {
        let active = plugins
            .iter()
            .any(|p| p.active && p.enabled && p.trusted && p.has_capability("reader_overlay"));
        self.set_has_overlay_plugin(active);
    }

    /// Counts installed extensions that have a newer version in cached repo entries
    /// and updates the sidebar badge.
    pub fn recompute_extension_update_count(&self) -> usize {
        let installed: std::collections::HashMap<String, i64> = self
            .extensions
            .borrow()
            .iter()
            .filter(|e| !e.built_in)
            .map(|e| (e.package_name.clone(), e.version_code))
            .collect();
        let data = self.data.borrow();
        let show_nsfw = data.prefs.show_nsfw_in_repos;
        let mut updatable = std::collections::HashSet::new();
        for entry in data.repo_cache.values().flatten() {
            if !show_nsfw && entry.nsfw != 0 {
                continue;
            }
            if installed
                .get(&entry.pkg)
                .copied()
                .is_some_and(|v| entry.code > v)
            {
                updatable.insert(entry.pkg.as_str());
            }
        }
        let count = updatable.len();
        drop(data);
        self.set_extensions_update_count(count);
        count
    }

    pub fn open_details(&self, manga: MangaItem) {
        if let Some(cb) = self.open_details_cb.borrow().as_ref() {
            cb(manga);
        }
    }

    pub fn open_reader(&self, target: ReaderTarget) {
        if let Some(cb) = self.open_reader_cb.borrow().as_ref() {
            cb(target);
        }
    }

    pub fn refresh_library(&self) {
        if let Some(cb) = self.refresh_library_cb.borrow().as_ref() {
            cb();
        }
    }

    pub fn refresh_history(&self) {
        if let Some(cb) = self.refresh_history_cb.borrow().as_ref() {
            cb();
        }
    }

    pub fn refresh_browse(&self) {
        if let Some(cb) = self.refresh_browse_cb.borrow().as_ref() {
            cb();
        }
    }

    pub fn refresh_global_search(&self) {
        if let Some(cb) = self.refresh_global_search_cb.borrow().as_ref() {
            cb();
        }
    }

    pub fn refresh_downloads(&self) {
        if let Some(cb) = self.refresh_downloads_cb.borrow().as_ref() {
            cb();
        }
    }

    pub fn toggle_sidebar(&self) {
        if let Some(cb) = self.toggle_sidebar_cb.borrow().as_ref() {
            cb();
        }
    }

    pub fn sync_layout(&self) {
        if let Some(cb) = self.sync_layout_cb.borrow().as_ref() {
            cb();
        }
    }

    pub fn set_reader_title(&self, title: Option<String>) {
        *self.reader_title.borrow_mut() = title;
        self.sync_layout();
    }

    pub fn show_details_pane(&self, widget: &impl IsA<gtk4::Widget>) {
        while let Some(c) = self.details_slot.first_child() {
            self.details_slot.remove(&c);
        }
        self.details_slot.append(widget);
        self.right_stack.set_visible_child_name("details");
        let was_hidden = !self.right_stack.is_visible();
        self.right_stack.set_visible(true);
        if was_hidden {
            let total = self.paned.width();
            if total > 400 {
                let pos = ((total as f64 * 0.48) as i32).max(400.min(total - 260));
                self.paned.set_position(pos);
            }
        }
        self.sync_layout();
    }

    pub fn show_reader_pane(&self, widget: &impl IsA<gtk4::Widget>) {
        while let Some(c) = self.reader_slot.first_child() {
            self.reader_slot.remove(&c);
        }
        self.reader_slot.append(widget);
        self.right_stack.set_visible_child_name("reader");
        self.right_stack.set_visible(true);
        self.sync_layout();
    }

    pub fn park_reader_pane(&self) {
        if self.right_stack.is_visible()
            && self.right_stack.visible_child_name().as_deref() == Some("reader")
        {
            self.right_stack.set_visible(false);
            self.sync_layout();
        }
    }

    pub fn resume_reader_pane(&self) {
        if let Some(child) = self.reader_slot.first_child() {
            self.right_stack.set_visible_child_name("reader");
            self.right_stack.set_visible(true);
            self.sync_layout();
            child.grab_focus();
        }
    }

    pub fn back_to_details_pane(&self) {
        if self.details_slot.first_child().is_some() {
            while let Some(c) = self.reader_slot.first_child() {
                self.reader_slot.remove(&c);
            }
            *self.reader_title.borrow_mut() = None;
            self.right_stack.set_visible_child_name("details");
            self.refresh_history();
            self.sync_layout();
        } else {
            self.close_right_pane();
        }
    }

    pub fn close_right_pane(&self) {
        while let Some(c) = self.reader_slot.first_child() {
            self.reader_slot.remove(&c);
        }
        while let Some(c) = self.details_slot.first_child() {
            self.details_slot.remove(&c);
        }
        *self.reader_title.borrow_mut() = None;
        self.right_stack.set_visible(false);
        // The reader saves its last page when it is removed above.
        self.refresh_history();
        self.sync_layout();
    }

    pub fn open_global_search(&self, query: Option<String>) {
        if let Some(q) = query.filter(|s| !s.trim().is_empty()) {
            *self.pending_global_query.borrow_mut() = Some(q);
        }
        self.navigate(Route::GlobalSearch);
        self.refresh_global_search();
    }

    pub fn sidecar_client(&self) -> SidecarClient {
        self.sidecar.borrow().clone()
    }
}

/// Runs blocking work on a background thread and delivers its result onto the GTK main loop.
pub fn spawn_bg<T, W, C>(work: W, on_done: C)
where
    T: Send + 'static,
    W: FnOnce() -> T + Send + 'static,
    C: FnOnce(T) + 'static,
{
    let (tx, rx) = oneshot::channel::<T>();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    deliver(rx, on_done);
}

/// Calls `on_done` on the GTK thread once a value arrives; never if the sender is dropped.
fn deliver<T: 'static>(rx: oneshot::Receiver<T>, on_done: impl FnOnce(T) + 'static) {
    glib::spawn_future_local(async move {
        if let Ok(val) = rx.await {
            on_done(val);
        }
    });
}

type ImageJob = Box<dyn FnOnce() + Send>;

/// FIFO queue shared by [`IMAGE_WORKERS`] threads, started on first use.
fn image_queue() -> &'static mpsc::Sender<ImageJob> {
    static QUEUE: OnceLock<mpsc::Sender<ImageJob>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<ImageJob>();
        let rx = Arc::new(Mutex::new(rx));
        for n in 0..IMAGE_WORKERS {
            let rx = Arc::clone(&rx);
            let spawned = thread::Builder::new()
                .name(format!("image-worker-{n}"))
                .spawn(move || {
                    loop {
                        // A `let` so the lock is released before the job runs.
                        let job = rx.lock().expect("image queue lock poisoned").recv();
                        let Ok(job) = job else { break };
                        // The panic hook has already reported it; keep the worker alive.
                        let _ = panic::catch_unwind(AssertUnwindSafe(job));
                    }
                });
            if let Err(err) = spawned {
                tracing::error!("spawning image worker: {err}");
            }
        }
        tx
    })
}

/// Queues image work on the bounded pool. A job whose `token` is cancelled before it starts is
/// dropped, and `on_done` (run on the GTK thread) is skipped for a cancelled token.
pub fn spawn_image_job<T, W, C>(token: &CancelToken, work: W, on_done: C)
where
    T: Send + 'static,
    W: FnOnce(&CancelToken) -> T + Send + 'static,
    C: FnOnce(T) + 'static,
{
    let (tx, rx) = oneshot::channel::<T>();
    let worker_token = token.clone();
    let job: ImageJob = Box::new(move || {
        if !worker_token.is_cancelled() {
            let _ = tx.send(work(&worker_token));
        }
    });
    // Fails only if no worker could be started; `on_done` is then never called.
    let _ = image_queue().send(job);
    let token = token.clone();
    deliver(rx, move |val| {
        if !token.is_cancelled() {
            on_done(val);
        }
    });
}

/// Cancels `token` when `widget` is destroyed.
pub fn cancel_on_destroy(widget: &impl IsA<gtk4::Widget>, token: &CancelToken) {
    let token = token.clone();
    widget.connect_destroy(move |_| token.cancel());
}

#[derive(Debug, Default, PartialEq, Eq)]
struct PassOutcome {
    /// Packages whose load failed without taking the sidecar down.
    failed: usize,
    /// Packages that crashed the sidecar during this pass.
    crashed: Vec<String>,
}

/// Loads every package in `wanted` that is not in `skip`. A load that fails while `generation`
/// changes crashed the sidecar: that package joins `skip` and the pass starts over, because
/// everything loaded before it is gone. Each restart grows `skip`, so this terminates.
/// `on_crash` gets the grown `skip` before anything else is loaded.
fn load_pass(
    wanted: &[String],
    skip: &mut BTreeSet<String>,
    mut load: impl FnMut(&str) -> bool,
    mut generation: impl FnMut() -> u64,
    mut on_crash: impl FnMut(&BTreeSet<String>),
) -> PassOutcome {
    let mut crashed = Vec::new();
    'pass: loop {
        let mut failed = 0;
        for pkg in wanted {
            if skip.contains(pkg) {
                continue;
            }
            let before = generation();
            if load(pkg) {
                continue;
            }
            if generation() != before {
                skip.insert(pkg.clone());
                on_crash(skip);
                crashed.push(pkg.clone());
                continue 'pass;
            }
            failed += 1;
        }
        return PassOutcome { failed, crashed };
    }
}

#[derive(Default)]
struct ReloadState {
    running: bool,
    /// Sidecar generation whose extensions are already loaded.
    handled: u64,
    /// Packages that crashed the sidecar; never auto-loaded again this session.
    skip: BTreeSet<String>,
}

struct Reload {
    java_version: String,
    extensions: Vec<ExtensionInfo>,
    attempted: usize,
    reloaded: usize,
    outcome: PassOutcome,
    generation: u64,
    skip: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReloadCause {
    Startup,
    Respawn,
}

/// Blocking part of a reload: load `wanted` packages on the sidecar and list the result.
fn reload_blocking(
    sc: &SidecarClient,
    wanted: &BTreeSet<String>,
    mut skip: BTreeSet<String>,
) -> anyhow::Result<Reload> {
    let ping = sc.ping()?;
    let mut extensions = sc.list_extensions()?;
    let to_load: Vec<String> = extensions
        .iter()
        .filter(|e| wanted.contains(&e.package_name) && !skip.contains(&e.package_name))
        .map(|e| e.package_name.clone())
        .collect();
    let outcome = load_pass(
        &to_load,
        &mut skip,
        |pkg| sc.load_extension_pkg(pkg).is_ok(),
        || {
            // A dead sidecar is only respawned by the next request.
            let _ = sc.ping();
            sc.spawn_generation()
        },
        // At once: a waiting cover request would load the package again and crash the next load.
        |skip| sc.set_blocked(skip.clone()),
    );
    if !to_load.is_empty()
        && let Ok(refreshed) = sc.list_extensions()
    {
        extensions = refreshed;
    }
    let reloaded = extensions
        .iter()
        .filter(|e| e.loaded && to_load.contains(&e.package_name))
        .count();
    Ok(Reload {
        java_version: ping.java_version,
        attempted: to_load.len(),
        reloaded,
        extensions,
        outcome,
        generation: sc.spawn_generation(),
        skip,
    })
}

fn reload_extensions(ctx: &AppCtx, state: &Rc<RefCell<ReloadState>>, cause: ReloadCause) {
    let sc = ctx.sidecar_client();
    let (wanted, skip) = {
        let mut st = state.borrow_mut();
        st.running = true;
        let wanted = ctx.data.borrow().trusted_packages.clone();
        (wanted, st.skip.clone())
    };
    let ctx = ctx.clone();
    let state = Rc::clone(state);
    let sc_done = sc.clone();
    spawn_bg(
        move || reload_blocking(&sc, &wanted, skip),
        move |res| match res {
            Ok(reload) => {
                {
                    let mut st = state.borrow_mut();
                    st.running = false;
                    st.handled = reload.generation;
                    st.skip = reload.skip;
                }
                apply_reload(
                    &ctx,
                    cause,
                    &reload.java_version,
                    reload.extensions,
                    reload.attempted,
                    reload.reloaded,
                    &reload.outcome,
                );
            }
            Err(err) => {
                {
                    let mut st = state.borrow_mut();
                    st.running = false;
                    st.handled = sc_done.spawn_generation();
                    // It cannot start: wait for the next request instead of retrying every second.
                    let _ = sc_done.take_lost();
                }
                ctx.set_status(&format!("Sidecar: {err}"));
            }
        },
    );
}

fn apply_reload(
    ctx: &AppCtx,
    cause: ReloadCause,
    java_version: &str,
    extensions: Vec<ExtensionInfo>,
    attempted: usize,
    reloaded: usize,
    outcome: &PassOutcome,
) {
    let loaded = extensions.iter().filter(|e| e.loaded).count();
    let total = extensions.len();
    let failed = outcome.failed + outcome.crashed.len();
    let names: Vec<String> = outcome
        .crashed
        .iter()
        .map(|pkg| {
            extensions
                .iter()
                .find(|e| &e.package_name == pkg)
                .map_or_else(|| pkg.clone(), |e| e.display_name().to_owned())
        })
        .collect();
    *ctx.extensions.borrow_mut() = extensions;
    ctx.refresh_browse();

    if attempted == 0 {
        ctx.set_status(&format!("Sidecar ready (Java {java_version})"));
    } else if failed == 0 {
        ctx.set_status(&format!(
            "Sidecar ready (Java {java_version}) • {loaded}/{total} loaded"
        ));
    } else {
        ctx.set_status(&format!(
            "Sidecar ready (Java {java_version}) • {loaded}/{total} loaded ({failed} failed)"
        ));
    }

    let skipped =
        (!names.is_empty()).then(|| format!("skipped {} (crashed the sidecar)", names.join(", ")));
    match (cause, skipped) {
        (ReloadCause::Respawn, skipped) => {
            let mut message = format!(
                "Sidecar restarted, reloaded {}",
                plural(reloaded, "extension")
            );
            if failed > 0 {
                message.push_str(&format!(" ({failed} failed)"));
            }
            if let Some(skipped) = skipped {
                message.push_str(&format!("; {skipped}"));
            }
            ctx.toast(&message);
        }
        (ReloadCause::Startup, Some(skipped)) => {
            ctx.toast(&format!("Extension loading: {skipped}"))
        }
        (ReloadCause::Startup, None) => {}
    }
}

/// Loads trusted extensions now, then reloads them whenever the sidecar has been respawned.
pub fn start_extension_loader(ctx: &AppCtx) {
    let state = Rc::new(RefCell::new(ReloadState::default()));
    reload_extensions(ctx, &state, ReloadCause::Startup);

    let ctx = ctx.clone();
    glib::timeout_add_local(Duration::from_secs(1), move || {
        let changed = {
            let st = state.borrow();
            if st.running {
                false
            } else if ctx.sidecar_client().take_lost() {
                // Respawn now instead of on the user's next request.
                true
            } else {
                ctx.sidecar_client().spawn_generation() != st.handled
            }
        };
        if changed {
            reload_extensions(&ctx, &state, ReloadCause::Respawn);
        }
        glib::ControlFlow::Continue
    });
}

/// Decoded RGBA image bytes ready to upload as a `gdk::MemoryTexture` on the GTK thread.
pub struct DecodedImage {
    pub width: i32,
    pub height: i32,
    pub rgba: Vec<u8>,
}

/// Applies plugin-supplied rendering adjustments to a decoded page image.
/// Returns `img` unchanged with zero overhead when the config is a no-op.
#[must_use]
pub fn apply_render_config(
    mut img: image::DynamicImage,
    cfg: &crate::model::ReaderRenderConfig,
) -> image::DynamicImage {
    let contrast_noop = (cfg.contrast - 1.0).abs() < 1e-3;
    let brightness_noop = cfg.brightness.abs() < 1e-3;
    if !cfg.invert_colors && !cfg.grayscale && contrast_noop && brightness_noop && !cfg.crop_borders
    {
        return img;
    }

    if cfg.crop_borders {
        img = crop_uniform_borders(img);
    }

    if cfg.grayscale {
        img = img.grayscale();
    }

    if cfg.invert_colors || !contrast_noop || !brightness_noop {
        let mut lut = [0u8; 256];
        for (i, slot) in lut.iter_mut().enumerate() {
            let mut v = if contrast_noop && brightness_noop {
                i as f32 / 255.0
            } else {
                ((i as f32 / 255.0 - 0.5) * cfg.contrast + 0.5 + cfg.brightness).clamp(0.0, 1.0)
            };
            if cfg.invert_colors {
                v = 1.0 - v;
            }
            *slot = (v * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        let mut rgba = img.into_rgba8();
        for px in rgba.pixels_mut() {
            px.0[0] = lut[usize::from(px.0[0])];
            px.0[1] = lut[usize::from(px.0[1])];
            px.0[2] = lut[usize::from(px.0[2])];
        }
        img = image::DynamicImage::ImageRgba8(rgba);
    }

    img
}

/// Trims uniform near-white (`>= 245`) or near-black (`<= 10`) outer margins,
/// up to 12% per edge, always leaving at least 50% of the original width and height.
fn crop_uniform_borders(img: image::DynamicImage) -> image::DynamicImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w < 4 || h < 4 {
        return img;
    }
    let is_border_px = |px: &image::Rgba<u8>| {
        let [r, g, b, a] = px.0;
        if a < 16 {
            return true;
        }
        (r >= 245 && g >= 245 && b >= 245) || (r <= 10 && g <= 10 && b <= 10)
    };
    let row_uniform = |y: u32| (0..w).all(|x| is_border_px(rgba.get_pixel(x, y)));
    let col_uniform =
        |x: u32, top: u32, bot: u32| (top..bot).all(|y| is_border_px(rgba.get_pixel(x, y)));

    let max_trim_x = ((w as f32 * 0.12) as u32).min(w / 4);
    let max_trim_y = ((h as f32 * 0.12) as u32).min(h / 4);

    let mut top = 0u32;
    while top < max_trim_y && row_uniform(top) {
        top += 1;
    }
    let mut bottom = h;
    while h - bottom < max_trim_y && bottom > top + 1 && row_uniform(bottom - 1) {
        bottom -= 1;
    }
    let mut left = 0u32;
    while left < max_trim_x && col_uniform(left, top, bottom) {
        left += 1;
    }
    let mut right = w;
    while w - right < max_trim_x && right > left + 1 && col_uniform(right - 1, top, bottom) {
        right -= 1;
    }

    let new_w = right.saturating_sub(left);
    let new_h = bottom.saturating_sub(top);
    if (left == 0 && top == 0 && right == w && bottom == h) || new_w * 2 < w || new_h * 2 < h {
        return img;
    }
    img.crop_imm(left, top, new_w, new_h)
}

/// Decodes WebP, PNG, JPEG, or GIF from disk without relying on system `gdk-pixbuf` loaders.
#[allow(dead_code)]
pub fn decode_image_file(path: &str) -> anyhow::Result<DecodedImage> {
    decode_image_file_with_render(path, None)
}

/// Like [`decode_image_file`], applying an optional plugin [`crate::model::ReaderRenderConfig`].
pub fn decode_image_file_with_render(
    path: &str,
    cfg: Option<&crate::model::ReaderRenderConfig>,
) -> anyhow::Result<DecodedImage> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut img = reader.decode()?;
    if let Some(cfg) = cfg {
        img = apply_render_config(img, cfg);
    }
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(DecodedImage {
        width: w as i32,
        height: h as i32,
        rgba: rgba.into_raw(),
    })
}

/// Like [`decode_image_file`], but scales the image down to `max_width(width, height)` pixels
/// when it is wider than that. Also returns the source dimensions.
#[allow(dead_code)]
pub fn decode_image_scaled(
    path: &str,
    max_width: impl FnOnce(u32, u32) -> u32,
) -> anyhow::Result<(DecodedImage, u32, u32)> {
    decode_image_scaled_with_render(path, None, max_width)
}

/// Like [`decode_image_scaled`], applying an optional plugin [`crate::model::ReaderRenderConfig`].
pub fn decode_image_scaled_with_render(
    path: &str,
    cfg: Option<&crate::model::ReaderRenderConfig>,
    max_width: impl FnOnce(u32, u32) -> u32,
) -> anyhow::Result<(DecodedImage, u32, u32)> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut img = reader.decode()?;
    if let Some(cfg) = cfg {
        img = apply_render_config(img, cfg);
    }
    let (width, height) = (img.width(), img.height());
    let target = max_width(width, height).max(1);
    if target < width {
        let scaled = (u64::from(height) * u64::from(target) / u64::from(width)).max(1) as u32;
        img = img.resize_exact(target, scaled, image::imageops::FilterType::Triangle);
    }
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    let decoded = DecodedImage {
        width: w as i32,
        height: h as i32,
        rgba: rgba.into_raw(),
    };
    Ok((decoded, width, height))
}

/// Uploads decoded RGBA pixels into a `gtk4::Picture`.
pub fn apply_decoded_image(picture: &gtk4::Picture, img: DecodedImage) {
    let stride = (img.width as usize) * 4;
    let bytes = glib::Bytes::from_owned(img.rgba);
    let tex = gtk4::gdk::MemoryTexture::new(
        img.width,
        img.height,
        gtk4::gdk::MemoryFormat::R8g8b8a8,
        &bytes,
        stride,
    );
    picture.set_paintable(Some(&tex));
}

/// Decodes and cover-crops a thumbnail to the given size, to avoid bloated textures.
pub fn decode_cover_thumbnail(path: &str, width: i32, height: i32) -> anyhow::Result<DecodedImage> {
    let (width, height) = (u32::try_from(width)?, u32::try_from(height)?);
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let img = reader.decode()?;
    let thumb = img
        .resize_to_fill(width, height, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let (w, h) = thumb.dimensions();
    Ok(DecodedImage {
        width: w as i32,
        height: h as i32,
        rgba: thumb.into_raw(),
    })
}

/// Loads a manga cover asynchronously (preferring a local custom cover) and applies it to `picture`.
pub fn load_cover_async(ctx: &AppCtx, manga: &MangaItem, picture: &gtk4::Picture) {
    let key = manga.key();
    let custom_path = ctx
        .data
        .borrow()
        .custom_covers
        .get(&key)
        .cloned()
        .filter(|p| std::path::Path::new(p).is_file());
    let pic_weak = picture.downgrade();
    // Above the narrowest column, so covers stay sharp as columns widen.
    let width = COVER_WIDTH * 3 / 2 * picture.scale_factor();

    if let Some(path) = custom_path {
        let token = CancelToken::new();
        cancel_on_destroy(picture, &token);
        spawn_image_job(
            &token,
            move |_token| decode_cover_thumbnail(&path, width, cover_height(width)),
            move |res| {
                if let Ok(img) = res
                    && let Some(pic) = pic_weak.upgrade()
                {
                    apply_decoded_image(&pic, img);
                }
            },
        );
        return;
    }

    let Some(url) = manga.thumbnail_url.clone().filter(|u| !u.is_empty()) else {
        return;
    };
    let pkg = manga.package_name.clone();
    let src_id = manga.source_id.clone();
    // The URL is part of the key so that a changed cover is fetched again.
    let cache_key = format!("cover_{}_{}", key, stable_hash(&url));
    let sidecar = ctx.sidecar_client();

    let token = CancelToken::new();
    cancel_on_destroy(picture, &token);

    spawn_image_job(
        &token,
        move |token| {
            let reply = sidecar.fetch_image_cancellable(&pkg, &src_id, &url, &cache_key, token)?;
            decode_cover_thumbnail(&reply.path, width, cover_height(width))
        },
        move |res| {
            if let Ok(img) = res
                && let Some(pic) = pic_weak.upgrade()
            {
                apply_decoded_image(&pic, img);
            }
        },
    );
}

/// Formats a unix millisecond timestamp as a short relative label (e.g. "2h ago").
#[must_use]
pub fn relative_time(ts_ms: u64) -> String {
    if ts_ms == 0 {
        return String::new();
    }
    let now = crate::store::now_ms();
    let diff_s = now.saturating_sub(ts_ms) / 1000;
    if diff_s < 60 {
        "Just now".to_owned()
    } else if diff_s < 3600 {
        format!("{}m ago", diff_s / 60)
    } else if diff_s < 86_400 {
        format!("{}h ago", diff_s / 3600)
    } else {
        format!("{}d ago", diff_s / 86_400)
    }
}

/// Formats a count with a simple English singular/plural noun.
#[must_use]
pub fn plural(n: usize, singular: &str) -> String {
    if n == 1 {
        format!("{n} {singular}")
    } else {
        format!("{n} {singular}s")
    }
}

/// Whether a manga card names its source under the title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceLine {
    /// For lists that mix sources.
    Shown,
    /// Where the source is already named above the cards.
    Hidden,
}

/// Display options for a manga card in the Library grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LibraryCardOptions {
    pub unread_count: usize,
    pub downloaded_count: usize,
    pub select_mode: bool,
    pub selected: bool,
}

/// Reading progress ratio (`read / total`) for a library manga when at least one chapter is read.
fn reading_progress_ratio(data: &AppStateData, manga_key: &str) -> Option<f64> {
    let total = data.chapter_stats.get(manga_key)?.chapter_urls.len();
    if total == 0 {
        return None;
    }
    let unread = crate::store::unread_count(data, manga_key).min(total);
    let read = total - unread;
    (read > 0).then_some(read as f64 / total as f64)
}

/// Shared card body construction for Library, Browse, and Global Search.
fn build_card_shell(
    manga: &MangaItem,
    source_line: SourceLine,
    overlay_opts: Option<LibraryCardOptions>,
    read_progress: Option<f64>,
) -> (gtk4::Button, gtk4::Picture) {
    let card_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);

    let (frame, picture) = cover_frame();
    picture.set_alternative_text(Some(&manga.title));

    if overlay_opts.is_some() || read_progress.is_some() {
        let overlay = gtk4::Overlay::new();
        overlay.set_overflow(gtk4::Overflow::Hidden);
        overlay.add_css_class("manga-cover-overlay");
        overlay.set_child(Some(&frame));

        if let Some(opts) = overlay_opts {
            if opts.unread_count > 0 || opts.downloaded_count > 0 {
                let badges = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                badges.add_css_class("cover-badges");
                badges.set_overflow(gtk4::Overflow::Hidden);
                badges.set_margin_start(5);
                badges.set_margin_top(5);
                badges.set_halign(gtk4::Align::Start);
                badges.set_valign(gtk4::Align::Start);
                badges.set_can_target(false);

                if opts.unread_count > 0 {
                    let lbl = gtk4::Label::new(Some(&opts.unread_count.to_string()));
                    lbl.add_css_class("cover-badge");
                    lbl.add_css_class("cover-badge-unread");
                    lbl.set_tooltip_text(Some("Unread chapters"));
                    badges.append(&lbl);
                }
                if opts.downloaded_count > 0 {
                    let lbl = gtk4::Label::new(Some(&opts.downloaded_count.to_string()));
                    lbl.add_css_class("cover-badge");
                    lbl.add_css_class("cover-badge-downloaded");
                    lbl.set_tooltip_text(Some("Downloaded chapters"));
                    badges.append(&lbl);
                }
                overlay.add_overlay(&badges);
            }

            if opts.select_mode {
                let check_text = if opts.selected { "✓" } else { " " };
                let check = gtk4::Label::new(Some(check_text));
                check.add_css_class("cover-select-badge");
                if opts.selected {
                    check.add_css_class("selected");
                }
                check.set_halign(gtk4::Align::End);
                check.set_valign(gtk4::Align::Start);
                check.set_margin_end(6);
                check.set_margin_top(6);
                check.set_can_target(false);
                overlay.add_overlay(&check);
            }
        }

        if let Some(ratio) = read_progress {
            let bar = gtk4::ProgressBar::new();
            bar.set_fraction(ratio.clamp(0.0, 1.0));
            bar.set_halign(gtk4::Align::Fill);
            bar.set_valign(gtk4::Align::End);
            bar.set_can_target(false);
            bar.add_css_class("kk-cover-progress");
            overlay.add_overlay(&bar);
        }

        card_box.append(&overlay);
    } else {
        card_box.append(&frame);
    }

    // An invisible two-line label reserves the title's height, so every card is as tall.
    let sizer = gtk4::Label::new(Some("A\nA"));
    sizer.set_opacity(0.0);
    sizer.add_css_class("manga-card-title");
    let title = card_label(&manga.title);
    title.set_valign(gtk4::Align::Start);
    title.set_lines(2);
    title.set_wrap(true);
    title.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    title.add_css_class("manga-card-title");
    let title_box = gtk4::Overlay::new();
    title_box.set_child(Some(&sizer));
    title_box.add_overlay(&title);
    card_box.append(&title_box);

    if source_line == SourceLine::Shown {
        let source = card_label(&manga.source_name);
        source.add_css_class("manga-card-source");
        card_box.append(&source);
    }

    let btn = gtk4::Button::builder()
        .child(&card_box)
        .css_classes(["flat", "manga-card-btn"])
        .tooltip_text(&manga.title)
        .build();

    if overlay_opts.is_some_and(|o| o.selected) {
        btn.add_css_class("manga-card-selected");
    }

    (btn, picture)
}

/// Builds a manga cover card used in Browse and Global Search.
pub fn build_manga_card(ctx: &AppCtx, manga: &MangaItem, source_line: SourceLine) -> gtk4::Button {
    let (btn, picture) = build_card_shell(manga, source_line, None, None);
    let ctx_c = ctx.clone();
    let manga_c = manga.clone();
    btn.connect_clicked(move |_| ctx_c.open_details(manga_c.clone()));

    load_cover_async(ctx, manga, &picture);
    btn
}

/// Builds a Library cover card with unread/downloaded badges and optional multi-select overlay.
///
/// The `bool` passed to `on_activate` is `true` when Ctrl was held on click.
pub fn build_library_manga_card(
    ctx: &AppCtx,
    manga: &MangaItem,
    opts: LibraryCardOptions,
    on_activate: Rc<dyn Fn(bool)>,
) -> gtk4::Button {
    let read_progress = {
        let data = ctx.data.borrow();
        reading_progress_ratio(&data, &manga.key())
    };
    let (btn, picture) = build_card_shell(manga, SourceLine::Shown, Some(opts), read_progress);

    let ctrl_held = Rc::new(Cell::new(false));
    let gesture = gtk4::GestureClick::new();
    gesture.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let ctrl_pressed = Rc::clone(&ctrl_held);
    gesture.connect_pressed(move |gesture, _, _, _| {
        let is_ctrl = gesture
            .current_event_state()
            .contains(gtk4::gdk::ModifierType::CONTROL_MASK);
        ctrl_pressed.set(is_ctrl);
    });
    btn.add_controller(gesture);

    let ctrl_click = Rc::clone(&ctrl_held);
    btn.connect_clicked(move |_| {
        let is_ctrl = ctrl_click.replace(false);
        on_activate(is_ctrl);
    });

    load_cover_async(ctx, manga, &picture);
    btn
}

/// A left-aligned label that never widens its card.
fn card_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_width_chars(1);
    label.set_max_width_chars(1);
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    label
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn packages(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    /// Runs a pass where loading any of `crashing` restarts the sidecar and `bad` just fails.
    fn run(
        wanted: &[&str],
        crashing: &[&str],
        bad: &[&str],
        skip: &mut BTreeSet<String>,
    ) -> (PassOutcome, Vec<String>) {
        let generation = Cell::new(1u64);
        let mut alive = Vec::new();
        let outcome = load_pass(
            &packages(wanted),
            skip,
            |pkg| {
                if crashing.contains(&pkg) {
                    generation.set(generation.get() + 1);
                    alive.clear();
                    false
                } else if bad.contains(&pkg) {
                    false
                } else {
                    alive.push(pkg.to_owned());
                    true
                }
            },
            || generation.get(),
            |skip| assert!(crashing.iter().any(|pkg| skip.contains(*pkg))),
        );
        (outcome, alive)
    }

    #[test]
    fn crashing_package_is_skipped_and_the_others_reloaded() {
        let mut skip = BTreeSet::new();
        let (outcome, alive) = run(&["a", "boom", "bad", "c"], &["boom"], &["bad"], &mut skip);
        assert_eq!(outcome.crashed, packages(&["boom"]));
        assert_eq!(outcome.failed, 1);
        assert_eq!(alive, packages(&["a", "c"]));

        let (again, alive) = run(&["a", "boom"], &["boom"], &[], &mut skip);
        assert_eq!(again, PassOutcome::default(), "skipped for the session");
        assert_eq!(alive, packages(&["a"]));
    }

    #[test]
    fn pass_terminates_when_every_package_crashes() {
        let mut skip = BTreeSet::new();
        let (outcome, alive) = run(&["a", "b", "c"], &["a", "b", "c"], &[], &mut skip);
        assert_eq!(outcome.crashed, packages(&["a", "b", "c"]));
        assert_eq!(skip.len(), 3);
        assert!(alive.is_empty());
    }

    #[test]
    fn panicking_image_job_does_not_kill_the_workers() {
        for _ in 0..IMAGE_WORKERS * 2 {
            image_queue()
                .send(Box::new(|| panic!("expected test panic")))
                .expect("queue");
        }
        let (tx, rx) = mpsc::channel();
        image_queue()
            .send(Box::new(move || tx.send(()).expect("send")))
            .expect("queue");
        rx.recv_timeout(Duration::from_secs(5)).expect("job ran");
    }

    #[test]
    fn apply_render_config_handles_noop_invert_grayscale_lut_and_crop() {
        use crate::model::ReaderRenderConfig;
        use image::{DynamicImage, Rgba, RgbaImage};

        let solid = RgbaImage::from_pixel(20, 20, Rgba([100, 150, 200, 255]));
        let noop = apply_render_config(
            DynamicImage::ImageRgba8(solid.clone()),
            &ReaderRenderConfig::default(),
        );
        assert_eq!(noop.to_rgba8().get_pixel(0, 0).0, [100, 150, 200, 255]);

        let inverted = apply_render_config(
            DynamicImage::ImageRgba8(solid.clone()),
            &ReaderRenderConfig {
                invert_colors: true,
                ..Default::default()
            },
        );
        assert_eq!(inverted.to_rgba8().get_pixel(0, 0).0, [155, 105, 55, 255]);

        let gray = apply_render_config(
            DynamicImage::ImageRgba8(solid.clone()),
            &ReaderRenderConfig {
                grayscale: true,
                ..Default::default()
            },
        );
        let gpx = gray.to_rgba8().get_pixel(0, 0).0;
        assert_eq!(gpx[0], gpx[1]);
        assert_eq!(gpx[1], gpx[2]);
        assert_eq!(gpx[3], 255);

        let contrasted = apply_render_config(
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([200, 200, 200, 255]))),
            &ReaderRenderConfig {
                contrast: 1.5,
                brightness: 0.1,
                ..Default::default()
            },
        );
        assert!(contrasted.to_rgba8().get_pixel(0, 0).0[0] > 200);

        let mut bordered = RgbaImage::from_pixel(100, 100, Rgba([255, 255, 255, 255]));
        for y in 6..94 {
            for x in 6..94 {
                bordered.put_pixel(x, y, Rgba([80, 90, 100, 255]));
            }
        }
        let cropped = apply_render_config(
            DynamicImage::ImageRgba8(bordered),
            &ReaderRenderConfig {
                crop_borders: true,
                ..Default::default()
            },
        );
        assert_eq!(cropped.width(), 88);
        assert_eq!(cropped.height(), 88);
    }
}
