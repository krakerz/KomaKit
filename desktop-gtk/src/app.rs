//! Shared GTK application context and background-thread dispatch helper.

use crate::model::{AppStateData, ChapterItem, ExtensionInfo, MangaItem, ReaderMode};
use crate::sidecar::SidecarClient;
use crate::store::StateStore;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;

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
    pub paned: gtk4::Paned,
    pub right_stack: gtk4::Stack,
    pub details_slot: gtk4::Box,
    pub reader_slot: gtk4::Box,
    pub navigate_cb: OptCb<Route>,
    pub open_details_cb: OptCb<MangaItem>,
    pub open_reader_cb: OptCb<ReaderTarget>,
    pub refresh_library_cb: OptAction,
    pub refresh_browse_cb: OptAction,
    pub refresh_global_search_cb: OptAction,
    pub refresh_downloads_cb: OptAction,
    pub downloads_running: Rc<RefCell<bool>>,
    pub pending_global_query: Rc<RefCell<Option<String>>>,
}

impl AppCtx {
    pub fn persist(&self) {
        let snapshot = self.data.borrow().clone();
        if let Err(err) = self.store.save(&snapshot) {
            self.toast(&format!("Failed to save state: {err}"));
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
    let (tx, rx) = mpsc::channel::<T>();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    let mut on_done = Some(on_done);
    glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
        match rx.try_recv() {
            Ok(val) => {
                if let Some(cb) = on_done.take() {
                    cb(val);
                }
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        }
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

/// Decodes and cover-crops a thumbnail to exact logical dimensions so `gtk4::Picture`
/// reports a predictable natural size inside `FlowBox` grids and avoids bloated textures.
pub fn decode_cover_thumbnail(path: &str, width: u32, height: u32) -> anyhow::Result<DecodedImage> {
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
    let cache_key = format!("cover_{}", manga.key());
    let sidecar = ctx.sidecar_client();
    let pic_weak = picture.downgrade();

    spawn_bg(
        move || {
            let reply = sidecar.fetch_image(&pkg, &src_id, &url, &cache_key)?;
            decode_cover_thumbnail(&reply.path, 156, 212)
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

/// Builds a uniform manga cover card used in Library, Browse, and Global Search grids.
pub fn build_manga_card(ctx: &AppCtx, manga: &MangaItem) -> gtk4::Button {
    let card_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    card_box.set_size_request(156, 268);
    card_box.set_overflow(gtk4::Overflow::Hidden);
    card_box.set_hexpand(false);
    card_box.set_vexpand(false);
    card_box.set_halign(gtk4::Align::Start);
    card_box.set_valign(gtk4::Align::Start);
    card_box.add_css_class("manga-card");

    // Fixed-size cover box prevents loaded textures from expanding upward
    // or stretching inside sparse FlowBox rows (unlike AspectFrame).
    let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    frame.set_size_request(156, 212);
    frame.set_hexpand(false);
    frame.set_vexpand(false);
    frame.set_halign(gtk4::Align::Start);
    frame.set_valign(gtk4::Align::Start);
    frame.set_overflow(gtk4::Overflow::Hidden);
    frame.add_css_class("manga-cover-frame");

    let picture = gtk4::Picture::new();
    picture.set_size_request(156, 212);
    picture.set_hexpand(false);
    picture.set_vexpand(false);
    picture.set_content_fit(gtk4::ContentFit::Cover);
    picture.set_can_shrink(true);
    picture.set_alternative_text(Some(&manga.title));
    picture.add_css_class("manga-cover");
    frame.append(&picture);
    card_box.append(&frame);

    let title = gtk4::Label::new(Some(&manga.title));
    title.set_xalign(0.0);
    title.set_halign(gtk4::Align::Fill);
    title.set_valign(gtk4::Align::Start);
    title.set_lines(2);
    title.set_width_chars(1);
    title.set_max_width_chars(17);
    title.set_single_line_mode(false);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    title.set_wrap(true);
    title.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    title.add_css_class("caption-heading");
    card_box.append(&title);

    let source = gtk4::Label::new(Some(&manga.source_name));
    source.set_xalign(0.0);
    source.set_halign(gtk4::Align::Fill);
    source.set_valign(gtk4::Align::End);
    source.set_width_chars(1);
    source.set_max_width_chars(17);
    source.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    source.add_css_class("dim-label");
    source.add_css_class("caption");
    card_box.append(&source);

    let btn = gtk4::Button::builder()
        .child(&card_box)
        .halign(gtk4::Align::Start)
        .valign(gtk4::Align::Start)
        .hexpand(false)
        .vexpand(false)
        .css_classes(["flat", "manga-card-btn"])
        .build();

    let ctx_c = ctx.clone();
    let manga_c = manga.clone();
    btn.connect_clicked(move |_| ctx_c.open_details(manga_c.clone()));

    load_cover_async(ctx, manga, &picture);
    btn
}
