//! Shared GTK application context and background-thread dispatch helper.

use crate::model::{AppStateData, ChapterItem, ExtensionInfo, MangaItem, ReaderMode};
use crate::sidecar::{CancelToken, SidecarClient};
use crate::store::StateStore;
use crate::ui::cover_grid::{COVER_WIDTH, cover_frame, cover_height};
use crate::ui::downloads::{ActiveDownload, stable_hash};
use futures_channel::oneshot;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use std::cell::RefCell;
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
    pub active_download: Rc<RefCell<Option<ActiveDownload>>>,
    pub pending_global_query: Rc<RefCell<Option<String>>>,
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
    }

    pub fn show_reader_pane(&self, widget: &impl IsA<gtk4::Widget>) {
        while let Some(c) = self.reader_slot.first_child() {
            self.reader_slot.remove(&c);
        }
        self.reader_slot.append(widget);
        self.right_stack.set_visible_child_name("reader");
        let was_hidden = !self.right_stack.is_visible();
        self.right_stack.set_visible(true);
        if was_hidden {
            let total = self.paned.width();
            if total > 400 {
                let pos = ((total as f64 * 0.40) as i32).max(400.min(total - 260));
                self.paned.set_position(pos);
            }
        }
    }

    pub fn back_to_details_pane(&self) {
        if self.details_slot.first_child().is_some() {
            while let Some(c) = self.reader_slot.first_child() {
                self.reader_slot.remove(&c);
            }
            self.right_stack.set_visible_child_name("details");
            self.refresh_history();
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
        self.right_stack.set_visible(false);
        // The reader saves its last page when it is removed above.
        self.refresh_history();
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
    /// Packages last seen loaded on a healthy sidecar.
    loaded: BTreeSet<String>,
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

fn loaded_packages(ctx: &AppCtx) -> BTreeSet<String> {
    ctx.extensions
        .borrow()
        .iter()
        .filter(|e| e.loaded)
        .map(|e| e.package_name.clone())
        .collect()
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
        let mut wanted = ctx.data.borrow().trusted_packages.clone();
        wanted.extend(st.loaded.iter().cloned());
        wanted.extend(loaded_packages(ctx));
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
            let mut st = state.borrow_mut();
            if st.running {
                false
            } else if ctx.sidecar_client().take_lost() {
                // Respawn now instead of on the user's next request.
                true
            } else if ctx.sidecar_client().spawn_generation() == st.handled {
                // Snapshot now: a view may refresh the list from the new process first.
                st.loaded = loaded_packages(&ctx);
                false
            } else {
                true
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

/// Decodes WebP, PNG, JPEG, or GIF from disk without relying on system `gdk-pixbuf` loaders.
pub fn decode_image_file(path: &str) -> anyhow::Result<DecodedImage> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let rgba = reader.decode()?.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(DecodedImage {
        width: w as i32,
        height: h as i32,
        rgba: rgba.into_raw(),
    })
}

/// Like [`decode_image_file`], but scales the image down to `max_width(width, height)` pixels
/// when it is wider than that. Also returns the source dimensions.
pub fn decode_image_scaled(
    path: &str,
    max_width: impl FnOnce(u32, u32) -> u32,
) -> anyhow::Result<(DecodedImage, u32, u32)> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut img = reader.decode()?;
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

/// Loads a manga cover asynchronously via the sidecar and applies it to `picture`.
pub fn load_cover_async(ctx: &AppCtx, manga: &MangaItem, picture: &gtk4::Picture) {
    let Some(url) = manga.thumbnail_url.clone().filter(|u| !u.is_empty()) else {
        return;
    };
    let pkg = manga.package_name.clone();
    let src_id = manga.source_id.clone();
    // The URL is part of the key so that a changed cover is fetched again.
    let cache_key = format!("cover_{}_{}", manga.key(), stable_hash(&url));
    let sidecar = ctx.sidecar_client();
    let pic_weak = picture.downgrade();
    // Above the narrowest column, so covers stay sharp as columns widen.
    let width = COVER_WIDTH * 3 / 2 * picture.scale_factor();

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

/// Builds a manga cover card used in Library, Browse, and Global Search.
pub fn build_manga_card(ctx: &AppCtx, manga: &MangaItem, source_line: SourceLine) -> gtk4::Button {
    let card_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);

    let (frame, picture) = cover_frame();
    picture.set_alternative_text(Some(&manga.title));
    card_box.append(&frame);

    // An invisible two-line label reserves the title's height, so every card is as tall.
    let sizer = gtk4::Label::new(Some("A\nA"));
    sizer.set_opacity(0.0);
    sizer.add_css_class("caption-heading");
    let title = card_label(&manga.title);
    title.set_valign(gtk4::Align::Start);
    title.set_lines(2);
    title.set_wrap(true);
    title.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    title.add_css_class("caption-heading");
    let title_box = gtk4::Overlay::new();
    title_box.set_child(Some(&sizer));
    title_box.add_overlay(&title);
    card_box.append(&title_box);

    if source_line == SourceLine::Shown {
        let source = card_label(&manga.source_name);
        source.add_css_class("dim-label");
        source.add_css_class("caption");
        card_box.append(&source);
    }

    let btn = gtk4::Button::builder()
        .child(&card_box)
        .css_classes(["flat", "manga-card-btn"])
        .tooltip_text(&manga.title)
        .build();

    let ctx_c = ctx.clone();
    let manga_c = manga.clone();
    btn.connect_clicked(move |_| ctx_c.open_details(manga_c.clone()));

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
}
