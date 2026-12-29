//! Reader plugin coordinator: discovery, category auto-enable (`D1`–`D5`),
//! concurrency-gated `READER_OVERLAY` scheduling with visible-first preemption,
//! 48-entry / 48 MiB decoded overlay LRU cache, Cairo/Pango grow-box renderer,
//! hit-testing, Box Dialog, `READER_RENDER` hooks, and FIFO `READING_SESSION` events.

use crate::app::{AppCtx, spawn_bg};
use crate::model::{
    ChapterItem, MangaItem, NormalizedRect, NullableWireResult, OverlayBox, OverlayResult,
    PageItem, PageTransformResult, PluginContentType, PluginInfo, PluginPageContext,
    PluginSessionContext, PluginSettingsPayload, ReaderAction, ReaderActionKind,
    ReaderRenderConfig, ReadingSessionEvent, SettingItem, SettingValue,
};
use crate::sidecar::{
    CancelToken, PLUGIN_ERR_BAD_ARGS, PLUGIN_ERR_CANCELLED, PLUGIN_ERR_FORBIDDEN,
    PLUGIN_ERR_NOT_SUPPORTED, PluginRpcError, SidecarClient,
};
use crate::store::should_plugin_auto_enable;
use crate::ui::icons::plugin_action_icon_name;
use gtk4::cairo;
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;

const LRU_MAX_ENTRIES: usize = 48;
const LRU_MAX_BYTES: usize = 48 * 1024 * 1024;
const MAX_CONCURRENT_PER_PLUGIN: usize = 2;
const SCHEDULER_WORKERS: usize = 4;
const CANCELLED_RETRY_BACKOFF: [Duration; 3] = [
    Duration::from_millis(50),
    Duration::from_millis(150),
    Duration::from_millis(300),
];
const PAGED_PREFETCH_AHEAD: usize = 3;
const CAP_OVERLAY: &str = "reader_overlay";
const CAP_ACTION: &str = "reader_action";
const CAP_SESSION: &str = "reading_session";
const CAP_RENDER: &str = "reader_render";

/// Rectangle in widget pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImgRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl ImgRect {
    #[must_use]
    pub fn contains(self, px: f64, py: f64) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// Computes the exact image sub-rectangle drawn inside `(avail_w, avail_h)` by `gtk4::Picture`.
///
/// When `scale_down_only` is true (`ContentFit::ScaleDown`), images smaller than the available
/// area keep their 1:1 natural pixel size centered inside it. Otherwise (`ContentFit::Contain`),
/// images scale to fit while preserving aspect ratio.
#[must_use]
pub fn content_fit_rect(
    avail_w: f64,
    avail_h: f64,
    img_w: f64,
    img_h: f64,
    scale_down_only: bool,
) -> ImgRect {
    if avail_w <= 0.0 || avail_h <= 0.0 || img_w <= 0.0 || img_h <= 0.0 {
        return ImgRect {
            x: 0.0,
            y: 0.0,
            w: avail_w.max(0.0),
            h: avail_h.max(0.0),
        };
    }
    let raw_scale = (avail_w / img_w).min(avail_h / img_h);
    let scale = if scale_down_only {
        raw_scale.min(1.0)
    } else {
        raw_scale
    };
    let w = img_w * scale;
    let h = img_h * scale;
    ImgRect {
        x: (avail_w - w) * 0.5,
        y: (avail_h - h) * 0.5,
        w,
        h,
    }
}

/// Expands a bubble rectangle so that `(text_w, text_h)` plus `pad` fits without shrinking text.
///
/// The result stays centered on `orig`, never shrinks below `orig`, never exceeds `bounds`, and
/// shifts back inside `bounds` when near a page edge.
#[must_use]
pub fn expand_box_for_text(
    orig: ImgRect,
    text_w: f64,
    text_h: f64,
    pad: f64,
    bounds: ImgRect,
) -> ImgRect {
    let min_w = orig.w.max(0.0);
    let min_h = orig.h.max(0.0);
    let max_w = bounds.w.max(0.0);
    let max_h = bounds.h.max(0.0);
    let w = min_w.max(text_w + 2.0 * pad).min(max_w);
    let h = min_h.max(text_h + 2.0 * pad).min(max_h);
    let cx = orig.x + orig.w * 0.5;
    let cy = orig.y + orig.h * 0.5;
    let max_x = (bounds.x + bounds.w - w).max(bounds.x);
    let max_y = (bounds.y + bounds.h - h).max(bounds.y);
    let x = (cx - w * 0.5).clamp(bounds.x, max_x);
    let y = (cy - h * 0.5).clamp(bounds.y, max_y);
    ImgRect { x, y, w, h }
}

/// Hit-test entry recorded while drawing a page overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct HitBox {
    pub package_name: String,
    pub box_index: usize,
    pub rect: ImgRect,
}

/// Returns the topmost (last-drawn) hit box containing `(x, y)`, if any.
#[must_use]
pub fn hit_test_boxes(boxes: &[HitBox], x: f64, y: f64) -> Option<(String, usize)> {
    boxes
        .iter()
        .rev()
        .find(|b| b.rect.contains(x, y))
        .map(|b| (b.package_name.clone(), b.box_index))
}

/// Unpacks an Android-style ARGB `i32` (`0xAARRGGBB`) into `(r, g, b, a)` in `0.0..=1.0`.
#[must_use]
pub fn argb_to_rgba_f64(argb: i32) -> (f64, f64, f64, f64) {
    let u = argb as u32;
    let a = ((u >> 24) & 0xFF) as f64 / 255.0;
    let r = ((u >> 16) & 0xFF) as f64 / 255.0;
    let g = ((u >> 8) & 0xFF) as f64 / 255.0;
    let b = (u & 0xFF) as f64 / 255.0;
    (r, g, b, a)
}

/// Returns `true` when the RGB luminance of an ARGB `i32` color is dark (`< 0.4`).
#[must_use]
pub fn is_dark_color(argb: i32) -> bool {
    let (r, g, b, _) = argb_to_rgba_f64(argb);
    0.2126 * r + 0.7152 * g + 0.0722 * b < 0.4
}

/// Converts straight RGBA8 pixels into premultiplied Cairo `Format::ARgb32` native-endian bytes.
#[must_use]
pub fn rgba_to_premultiplied_cairo_argb32(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        let (r, g, b, a) = (u16::from(px[0]), u16::from(px[1]), u16::from(px[2]), px[3]);
        let au = u16::from(a);
        let pr = ((r * au + 127) / 255) as u8;
        let pg = ((g * au + 127) / 255) as u8;
        let pb = ((b * au + 127) / 255) as u8;
        let pixel =
            (u32::from(a) << 24) | (u32::from(pr) << 16) | (u32::from(pg) << 8) | u32::from(pb);
        out.extend_from_slice(&pixel.to_ne_bytes());
    }
    out
}

/// Deterministic positive `i64` hash for mapping desktop string keys to plugin contract IDs.
#[must_use]
pub fn stable_positive_i64(s: &str) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in s.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash & 0x7FFF_FFFF_FFFF_FFFF) as i64
}

#[must_use]
pub fn synthetic_source_id(source_id: &str) -> i64 {
    source_id
        .trim()
        .parse::<i64>()
        .unwrap_or_else(|_| stable_positive_i64(source_id))
}

#[must_use]
pub fn synthetic_manga_id(manga_key: &str) -> i64 {
    stable_positive_i64(manga_key)
}

#[must_use]
pub fn synthetic_chapter_id(manga_key: &str, chapter_url: &str) -> i64 {
    stable_positive_i64(&format!("{manga_key}::{chapter_url}"))
}

#[must_use]
pub fn parse_chapter_number(name: &str) -> f64 {
    let mut started = false;
    let mut seen_dot = false;
    let mut buf = String::new();
    for ch in name.chars() {
        if ch.is_ascii_digit() {
            started = true;
            buf.push(ch);
        } else if started && ch == '.' && !seen_dot {
            seen_dot = true;
            buf.push(ch);
        } else if started {
            break;
        }
    }
    buf.parse::<f64>().unwrap_or(-1.0)
}

fn normalized_to_px(r: NormalizedRect, img: ImgRect) -> ImgRect {
    let c = r.clamped();
    let x = img.x + f64::from(c.left) * img.w;
    let y = img.y + f64::from(c.top) * img.h;
    let w = f64::from((c.right - c.left).max(0.0)) * img.w;
    let h = f64::from((c.bottom - c.top).max(0.0)) * img.h;
    ImgRect { x, y, w, h }
}

/// Decoded mask or patch bitmap stored as premultiplied Cairo ARGB32 bytes.
#[derive(Debug, Clone)]
pub struct DecodedRgbaBlob {
    pub width: i32,
    pub height: i32,
    pub cairo_argb32: Arc<Vec<u8>>,
}

impl DecodedRgbaBlob {
    fn byte_len(&self) -> usize {
        self.cairo_argb32.len()
    }
}

/// One decoded overlay box ready for zero-decode drawing on the GTK main thread.
#[derive(Debug, Clone)]
pub struct DecodedOverlayBox {
    pub overlay_box: OverlayBox,
    pub mask: Option<DecodedRgbaBlob>,
    pub patch: Option<DecodedRgbaBlob>,
}

impl DecodedOverlayBox {
    fn byte_len(&self) -> usize {
        self.mask.as_ref().map_or(0, DecodedRgbaBlob::byte_len)
            + self.patch.as_ref().map_or(0, DecodedRgbaBlob::byte_len)
    }
}

type LruKey = (String, i64, usize);

/// Bounded LRU cache of decoded overlay results (`max_entries`, `max_bytes`).
#[derive(Debug)]
pub struct OverlayLruCache {
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
    entries: HashMap<LruKey, (Vec<DecodedOverlayBox>, usize)>,
    order: VecDeque<LruKey>,
}

impl OverlayLruCache {
    #[must_use]
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries,
            max_bytes,
            total_bytes: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn insert(&mut self, key: LruKey, boxes: Vec<DecodedOverlayBox>) {
        let bytes: usize = boxes.iter().map(DecodedOverlayBox::byte_len).sum();
        self.remove(&key);
        self.entries.insert(key.clone(), (boxes, bytes));
        self.order.push_back(key);
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.evict();
    }

    pub fn get_cloned(&mut self, key: &LruKey) -> Option<Vec<DecodedOverlayBox>> {
        let (boxes, _) = self.entries.get(key)?;
        let out = boxes.clone();
        self.touch(key);
        Some(out)
    }

    pub fn contains_key(&self, key: &LruKey) -> bool {
        self.entries.contains_key(key)
    }

    pub fn replace_box(&mut self, key: &LruKey, box_index: usize, updated: OverlayBox) -> bool {
        let Some((boxes, _)) = self.entries.get_mut(key) else {
            return false;
        };
        let Some(entry) = boxes.get_mut(box_index) else {
            return false;
        };
        entry.overlay_box = updated;
        self.touch(key);
        true
    }

    pub fn remove(&mut self, key: &LruKey) {
        if let Some((_, bytes)) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(bytes);
            self.order.retain(|k| k != key);
        }
    }

    fn touch(&mut self, key: &LruKey) {
        self.order.retain(|k| k != key);
        self.order.push_back(key.clone());
    }

    fn evict(&mut self) {
        while self.entries.len() > self.max_entries || self.total_bytes > self.max_bytes {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some((_, bytes)) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(bytes);
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

/// Active `READER_RENDER` hook passed into [`crate::ui::reader::PageSource`].
#[derive(Clone)]
pub struct ReaderRenderHook {
    pub render_config: Option<ReaderRenderConfig>,
    pub transform_plugins: Vec<String>,
    pub sidecar: SidecarClient,
    pub content_type: PluginContentType,
    pub manga_id: i64,
    pub chapter_id: i64,
    pub source_id: i64,
}

impl ReaderRenderHook {
    /// Runs `reader_render.transformPage` on each active render plugin in order.
    /// Falls back to `raw_path` on any plugin error or when plugins return `null`.
    #[must_use]
    pub fn transform_page_path(
        &self,
        raw_path: &str,
        page_index: i32,
        page_count: usize,
        image_url: &str,
    ) -> String {
        if self.transform_plugins.is_empty() {
            return raw_path.to_owned();
        }
        let mut current = raw_path.to_owned();
        let page_ctx = PluginPageContext {
            content_type: self.content_type,
            manga_id: self.manga_id,
            chapter_id: self.chapter_id,
            source_id: self.source_id,
            page_index,
            page_count: page_count as i32,
            image_url: (!image_url.is_empty() && !image_url.starts_with("file://"))
                .then(|| image_url.to_owned()),
            image_width: 0,
            image_height: 0,
            source_language: None,
            force_refresh: false,
        };
        let args = json!({ "page": page_ctx }).to_string();
        for pkg in &self.transform_plugins {
            let Ok(res) = self.sidecar.plugin_call_managed(
                pkg,
                "reader_render.transformPage",
                &args,
                Some(Path::new(&current)),
                None,
            ) else {
                continue;
            };
            let parsed =
                serde_json::from_str::<NullableWireResult<PageTransformResult>>(&res.result_json);
            if let Ok(wire) = parsed
                && wire.value.is_some()
                && let Some(path) = res.payload_path
                && !path.is_empty()
                && Path::new(&path).exists()
            {
                current = path;
            }
        }
        current
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageStatus {
    Processing,
    Done { partial: bool },
    Failed,
}

impl PageStatus {
    const fn needs_retry(self) -> bool {
        matches!(self, Self::Failed | Self::Done { partial: true })
    }
}

#[derive(Clone)]
struct ActionEntry {
    plugin: PluginInfo,
    action: ReaderAction,
}

struct PageMeta {
    raw_path: String,
    img_w: u32,
    img_h: u32,
    canvas: gtk4::glib::WeakRef<gtk4::DrawingArea>,
    hit_boxes: Vec<HitBox>,
    failed_dot_center: Option<(f64, f64)>,
    page_count: usize,
    image_url: String,
}

const FAILED_DOT_HIT_RADIUS: f64 = 14.0;
const TRANSIENT_RETRY_DELAY: Duration = Duration::from_millis(800);

fn is_failed_dot_hit(center: Option<(f64, f64)>, x: f64, y: f64) -> bool {
    center.is_some_and(|(cx, cy)| (x - cx).hypot(y - cy) <= FAILED_DOT_HIT_RADIUS)
}

fn ordered_retranslate_indices(total: usize, visible: &[usize]) -> Vec<usize> {
    let mut ordered = Vec::with_capacity(total);
    let mut seen = HashSet::with_capacity(visible.len());
    for &idx in visible {
        if idx < total && seen.insert(idx) {
            ordered.push(idx);
        }
    }
    for idx in 0..total {
        if !seen.contains(&idx) {
            ordered.push(idx);
        }
    }
    ordered
}

fn ordered_failed_retranslate_indices(failed_indices: &[usize], visible: &[usize]) -> Vec<usize> {
    let failed_set: HashSet<usize> = failed_indices.iter().copied().collect();
    let mut ordered = Vec::with_capacity(failed_set.len());
    let mut seen = HashSet::with_capacity(failed_set.len());
    for &idx in visible {
        if failed_set.contains(&idx) && seen.insert(idx) {
            ordered.push(idx);
        }
    }
    let mut remaining: Vec<usize> = failed_set
        .into_iter()
        .filter(|idx| !seen.contains(idx))
        .collect();
    remaining.sort_unstable();
    ordered.extend(remaining);
    ordered
}

fn is_prefetch_chapter_enabled(payload: &PluginSettingsPayload) -> bool {
    let Some(default_val) = payload.schema.items.iter().find_map(|item| match item {
        SettingItem::Toggle { key, default, .. } if key == "prefetch_chapter" => Some(*default),
        _ => None,
    }) else {
        return false;
    };
    match payload.values.get("prefetch_chapter") {
        Some(SettingValue::Bool { value }) => *value,
        _ => default_val,
    }
}

fn ordered_prefetch_indices(
    total: usize,
    visible: &[usize],
    uncached: &HashSet<usize>,
) -> Vec<usize> {
    let mut ordered = Vec::with_capacity(uncached.len());
    let mut seen = HashSet::with_capacity(uncached.len());
    let mut first_visible = None;
    let mut last_visible = None;

    for &idx in visible {
        if idx < total {
            first_visible = Some(first_visible.map_or(idx, |f: usize| f.min(idx)));
            last_visible = Some(last_visible.map_or(idx, |l: usize| l.max(idx)));
            if uncached.contains(&idx) && seen.insert(idx) {
                ordered.push(idx);
            }
        }
    }

    if let (Some(first), Some(last)) = (first_visible, last_visible) {
        for idx in (last + 1)..total {
            if uncached.contains(&idx) && seen.insert(idx) {
                ordered.push(idx);
            }
        }
        for idx in 0..first {
            if uncached.contains(&idx) && seen.insert(idx) {
                ordered.push(idx);
            }
        }
        for idx in first..=last {
            if uncached.contains(&idx) && seen.insert(idx) {
                ordered.push(idx);
            }
        }
    } else {
        for idx in 0..total {
            if uncached.contains(&idx) && seen.insert(idx) {
                ordered.push(idx);
            }
        }
    }
    ordered
}

fn should_retry_overlay_error(err: &anyhow::Error) -> bool {
    if let Some(rpc) = err.downcast_ref::<PluginRpcError>()
        && matches!(
            rpc.code,
            PLUGIN_ERR_NOT_SUPPORTED | PLUGIN_ERR_BAD_ARGS | PLUGIN_ERR_FORBIDDEN
        )
    {
        return false;
    }
    let msg = err.to_string();
    !(msg.contains("Set the Fukidashi Server address")
        || msg.contains("not trusted")
        || msg.contains("not enabled"))
}

struct OverlayJob {
    package_name: String,
    chapter_id: i64,
    page_index: usize,
    visible: bool,
    call_id: String,
    cancel_flag: Arc<AtomicBool>,
    chapter_token: CancelToken,
    sidecar: SidecarClient,
    page_ctx: PluginPageContext,
    raw_path: String,
    on_done: Box<dyn FnOnce(OverlayJobOutcome) + Send>,
}

struct DecodedOverlayPage {
    boxes: Vec<DecodedOverlayBox>,
    partial: bool,
}

struct OverlayJobOutcome {
    package_name: String,
    chapter_id: i64,
    page_index: usize,
    cancelled: bool,
    result: anyhow::Result<DecodedOverlayPage>,
}

struct SchedState {
    queue: VecDeque<OverlayJob>,
    in_flight_by_plugin: HashMap<String, usize>,
    shutdown: bool,
}

struct OverlayScheduler {
    shared: Arc<(Mutex<SchedState>, Condvar)>,
    next_seq: AtomicU64,
    active_cancels: Mutex<HashMap<LruKey, (String, Arc<AtomicBool>)>>,
}

impl OverlayScheduler {
    fn new() -> Arc<Self> {
        let shared = Arc::new((
            Mutex::new(SchedState {
                queue: VecDeque::new(),
                in_flight_by_plugin: HashMap::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        for i in 0..SCHEDULER_WORKERS {
            let shared_w = Arc::clone(&shared);
            let _ = std::thread::Builder::new()
                .name(format!("plugin-ov-{i}"))
                .spawn(move || scheduler_worker(shared_w));
        }
        Arc::new(Self {
            shared,
            next_seq: AtomicU64::new(1),
            active_cancels: Mutex::new(HashMap::new()),
        })
    }

    fn next_call_id(&self, pkg: &str, chapter_id: i64, page_index: usize) -> String {
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        format!("ov-{pkg}-{chapter_id}-{page_index}-{seq}")
    }

    fn enqueue(&self, job: OverlayJob) {
        let key = (job.package_name.clone(), job.chapter_id, job.page_index);
        if let Ok(mut map) = self.active_cancels.lock()
            && let Some((prev_id, prev_flag)) = map.insert(
                key.clone(),
                (job.call_id.clone(), Arc::clone(&job.cancel_flag)),
            )
        {
            prev_flag.store(true, Ordering::Relaxed);
            let sc = job.sidecar.clone();
            let pkg = job.package_name.clone();
            let _ = std::thread::Builder::new()
                .name("plugin-cancel".into())
                .spawn(move || {
                    let _ = sc.plugin_cancel(&pkg, &prev_id);
                });
        }
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().expect("scheduler lock poisoned");
        st.queue.retain(|j| {
            !(j.package_name == key.0 && j.chapter_id == key.1 && j.page_index == key.2)
        });
        if job.visible {
            st.queue.push_front(job);
        } else {
            st.queue.push_back(job);
        }
        cv.notify_all();
    }

    fn promote_visible(&self, pkg: &str, chapter_id: i64, page_index: usize) {
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().expect("scheduler lock poisoned");
        if let Some(pos) = st.queue.iter().position(|j| {
            j.package_name == pkg && j.chapter_id == chapter_id && j.page_index == page_index
        }) && let Some(mut job) = st.queue.remove(pos)
        {
            job.visible = true;
            st.queue.push_front(job);
            cv.notify_all();
        }
    }

    fn cancel_plugin(&self, sidecar: &SidecarClient, pkg: &str) {
        let mut to_cancel = Vec::new();
        if let Ok(mut map) = self.active_cancels.lock() {
            let keys: Vec<LruKey> = map.keys().filter(|k| k.0 == pkg).cloned().collect();
            for k in keys {
                if let Some((call_id, flag)) = map.remove(&k) {
                    flag.store(true, Ordering::Relaxed);
                    to_cancel.push(call_id);
                }
            }
        }
        {
            let (lock, _) = &*self.shared;
            let mut st = lock.lock().expect("scheduler lock poisoned");
            st.queue.retain(|j| j.package_name != pkg);
        }
        for call_id in to_cancel {
            let sc = sidecar.clone();
            let p = pkg.to_owned();
            let _ = std::thread::Builder::new()
                .name("plugin-cancel".into())
                .spawn(move || {
                    let _ = sc.plugin_cancel(&p, &call_id);
                });
        }
    }

    fn cancel_page(&self, sidecar: &SidecarClient, chapter_id: i64, page_index: usize) {
        let mut to_cancel = Vec::new();
        if let Ok(mut map) = self.active_cancels.lock() {
            let keys: Vec<LruKey> = map
                .keys()
                .filter(|k| k.1 == chapter_id && k.2 == page_index)
                .cloned()
                .collect();
            for k in keys {
                if let Some((call_id, flag)) = map.remove(&k) {
                    flag.store(true, Ordering::Relaxed);
                    to_cancel.push((k.0, call_id));
                }
            }
        }
        {
            let (lock, _) = &*self.shared;
            let mut st = lock.lock().expect("scheduler lock poisoned");
            st.queue
                .retain(|j| !(j.chapter_id == chapter_id && j.page_index == page_index));
        }
        for (pkg, call_id) in to_cancel {
            let sc = sidecar.clone();
            let _ = std::thread::Builder::new()
                .name("plugin-cancel".into())
                .spawn(move || {
                    let _ = sc.plugin_cancel(&pkg, &call_id);
                });
        }
    }

    fn cancel_all(&self, sidecar: &SidecarClient) {
        let mut to_cancel = Vec::new();
        if let Ok(mut map) = self.active_cancels.lock() {
            for (k, (call_id, flag)) in map.drain() {
                flag.store(true, Ordering::Relaxed);
                to_cancel.push((k.0, call_id));
            }
        }
        {
            let (lock, _) = &*self.shared;
            let mut st = lock.lock().expect("scheduler lock poisoned");
            st.queue.clear();
        }
        for (pkg, call_id) in to_cancel {
            let sc = sidecar.clone();
            let _ = std::thread::Builder::new()
                .name("plugin-cancel".into())
                .spawn(move || {
                    let _ = sc.plugin_cancel(&pkg, &call_id);
                });
        }
    }

    fn mark_finished(&self, key: &LruKey, call_id: &str) {
        if let Ok(mut map) = self.active_cancels.lock()
            && map.get(key).is_some_and(|(id, _)| id == call_id)
        {
            map.remove(key);
        }
    }

    fn shutdown(&self, sidecar: &SidecarClient) {
        self.cancel_all(sidecar);
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().expect("scheduler lock poisoned");
        st.shutdown = true;
        cv.notify_all();
    }
}

fn scheduler_worker(shared: Arc<(Mutex<SchedState>, Condvar)>) {
    let (lock, cv) = &*shared;
    loop {
        let job = {
            let mut st = lock.lock().expect("scheduler lock poisoned");
            loop {
                if st.shutdown {
                    return;
                }
                // Pick the first visible job whose plugin is under the concurrency cap,
                // otherwise the first queued prefetch job under the cap.
                let pick = st
                    .queue
                    .iter()
                    .position(|j| {
                        j.visible
                            && st
                                .in_flight_by_plugin
                                .get(&j.package_name)
                                .copied()
                                .unwrap_or(0)
                                < MAX_CONCURRENT_PER_PLUGIN
                    })
                    .or_else(|| {
                        st.queue.iter().position(|j| {
                            st.in_flight_by_plugin
                                .get(&j.package_name)
                                .copied()
                                .unwrap_or(0)
                                < MAX_CONCURRENT_PER_PLUGIN
                        })
                    });
                if let Some(idx) = pick
                    && let Some(job) = st.queue.remove(idx)
                {
                    *st.in_flight_by_plugin
                        .entry(job.package_name.clone())
                        .or_insert(0) += 1;
                    break job;
                }
                st = cv.wait(st).expect("scheduler lock poisoned");
            }
        };

        let pkg = job.package_name.clone();
        run_overlay_job(job);
        {
            let mut st = lock.lock().expect("scheduler lock poisoned");
            if let Some(cnt) = st.in_flight_by_plugin.get_mut(&pkg) {
                *cnt = cnt.saturating_sub(1);
                if *cnt == 0 {
                    st.in_flight_by_plugin.remove(&pkg);
                }
            }
            cv.notify_all();
        }
    }
}

fn run_overlay_job(job: OverlayJob) {
    let cancelled = |job: &OverlayJob| {
        job.cancel_flag.load(Ordering::Relaxed) || job.chapter_token.is_cancelled()
    };
    if cancelled(&job) {
        (job.on_done)(OverlayJobOutcome {
            package_name: job.package_name,
            chapter_id: job.chapter_id,
            page_index: job.page_index,
            cancelled: true,
            result: Ok(DecodedOverlayPage {
                boxes: Vec::new(),
                partial: false,
            }),
        });
        return;
    }

    let args = json!({ "page": job.page_ctx }).to_string();
    let mut attempt = 0usize;
    let mut transient_retried = false;
    let res = loop {
        let call = job.sidecar.plugin_call_managed(
            &job.package_name,
            "reader_overlay.processPage",
            &args,
            Some(Path::new(&job.raw_path)),
            Some(&job.call_id),
        );
        match call {
            Ok(managed) => {
                break decode_overlay_result(&managed.result_json, managed.payload_path.as_deref());
            }
            Err(err) => {
                let is_plugin_cancelled = err
                    .downcast_ref::<PluginRpcError>()
                    .is_some_and(|e| e.code == PLUGIN_ERR_CANCELLED);
                if is_plugin_cancelled
                    && !cancelled(&job)
                    && attempt < CANCELLED_RETRY_BACKOFF.len()
                {
                    let wait = CANCELLED_RETRY_BACKOFF[attempt];
                    attempt += 1;
                    std::thread::sleep(wait);
                    continue;
                }
                if !is_plugin_cancelled
                    && !cancelled(&job)
                    && !transient_retried
                    && should_retry_overlay_error(&err)
                {
                    transient_retried = true;
                    std::thread::sleep(TRANSIENT_RETRY_DELAY);
                    if !cancelled(&job) {
                        continue;
                    }
                }
                break Err(err);
            }
        }
    };

    let was_cancelled = cancelled(&job);
    (job.on_done)(OverlayJobOutcome {
        package_name: job.package_name,
        chapter_id: job.chapter_id,
        page_index: job.page_index,
        cancelled: was_cancelled,
        result: res,
    });
}

fn decode_overlay_result(
    result_json: &str,
    payload_path: Option<&str>,
) -> anyhow::Result<DecodedOverlayPage> {
    let parsed: OverlayResult = serde_json::from_str(result_json)?;
    let partial = parsed.partial;
    let payload_bytes = match payload_path {
        Some(p) if !p.is_empty() => std::fs::read(p).ok(),
        _ => None,
    };
    let decode_blob = |blob: &crate::model::BlobRef| -> Option<DecodedRgbaBlob> {
        let bytes = payload_bytes.as_deref()?;
        let start = usize::try_from(blob.offset).ok()?;
        let end = start.checked_add(blob.length)?;
        let slice = bytes.get(start..end)?;
        let rgba = image::load_from_memory(slice).ok()?.into_rgba8();
        let (w, h) = rgba.dimensions();
        let cairo_bytes = rgba_to_premultiplied_cairo_argb32(rgba.as_raw());
        Some(DecodedRgbaBlob {
            width: w as i32,
            height: h as i32,
            cairo_argb32: Arc::new(cairo_bytes),
        })
    };
    let mut out = Vec::with_capacity(parsed.boxes.len());
    for overlay_box in parsed.boxes {
        let mask = overlay_box.mask.as_ref().and_then(decode_blob);
        let patch = overlay_box.patch.as_ref().and_then(decode_blob);
        out.push(DecodedOverlayBox {
            overlay_box,
            mask,
            patch,
        });
    }
    Ok(DecodedOverlayPage {
        boxes: out,
        partial,
    })
}

struct SessionJob {
    sidecar: SidecarClient,
    plugins: Vec<String>,
    event: ReadingSessionEvent,
}

fn spawn_session_worker() -> mpsc::Sender<SessionJob> {
    let (tx, rx) = mpsc::channel::<SessionJob>();
    let _ = std::thread::Builder::new()
        .name("plugin-session".into())
        .spawn(move || {
            while let Ok(job) = rx.recv() {
                let (method, args) = match &job.event {
                    ReadingSessionEvent::ChapterOpened { session } => (
                        "reading_session.onChapterOpened",
                        json!({ "session": session }).to_string(),
                    ),
                    ReadingSessionEvent::PageChanged {
                        session,
                        page_index,
                        page_count,
                    } => (
                        "reading_session.onPageChanged",
                        json!({
                            "session": session,
                            "pageIndex": page_index,
                            "pageCount": page_count,
                        })
                        .to_string(),
                    ),
                    ReadingSessionEvent::ChapterClosed { session } => (
                        "reading_session.onChapterClosed",
                        json!({ "session": session }).to_string(),
                    ),
                };
                for pkg in &job.plugins {
                    let _ = job
                        .sidecar
                        .plugin_call_managed(pkg, method, &args, None, None);
                }
            }
        });
    tx
}

/// Coordinates reader plugins for one [`crate::ui::reader::Reader`] instance.
pub(super) struct ReaderPluginCoordinator {
    ctx: AppCtx,
    manga: MangaItem,
    plugin_bar: gtk4::Box,
    content_type: Cell<PluginContentType>,
    chapter_token: RefCell<CancelToken>,
    current_chapter_id: Cell<i64>,
    current_pages: RefCell<Vec<PageItem>>,
    session: RefCell<Option<PluginSessionContext>>,
    session_open: Cell<bool>,
    discovery_gen: Cell<u64>,
    overlay_plugins: RefCell<Vec<PluginInfo>>,
    prefetch_chapter_plugins: RefCell<HashSet<String>>,
    active_prefetch_chapter_id: Cell<i64>,
    session_plugins: RefCell<Vec<String>>,
    render_plugins: RefCell<Vec<String>>,
    render_config: RefCell<Option<ReaderRenderConfig>>,
    actions: RefCell<Vec<ActionEntry>>,
    suppressed_plugins: RefCell<HashSet<String>>,
    toggled_overrides: RefCell<HashMap<(String, String), bool>>,
    overlays_visible: Cell<bool>,
    eye_btn: RefCell<Option<gtk4::ToggleButton>>,
    retranslate_failed_btn: RefCell<Option<gtk4::Button>>,
    lru: Rc<Mutex<OverlayLruCache>>,
    page_states: RefCell<HashMap<LruKey, PageStatus>>,
    page_meta: RefCell<HashMap<usize, PageMeta>>,
    page_source: RefCell<Option<crate::ui::reader::PageSource>>,
    pending_force_refresh: RefCell<HashSet<usize>>,
    retranslate_batch_remaining: RefCell<HashSet<usize>>,
    retranslate_batch_total: Cell<usize>,
    visible_pages: RefCell<Vec<usize>>,
    last_prefetch_window: RefCell<Vec<usize>>,
    prefetch_progress: Cell<(usize, usize)>,
    scheduler: Arc<OverlayScheduler>,
    session_tx: mpsc::Sender<SessionJob>,
    on_render_changed: RefCell<Option<Box<dyn Fn()>>>,
}

impl ReaderPluginCoordinator {
    pub(super) fn new(
        ctx: &AppCtx,
        manga: MangaItem,
        plugin_bar: gtk4::Box,
        initial_content_type: PluginContentType,
    ) -> Rc<Self> {
        Rc::new(Self {
            ctx: ctx.clone(),
            manga,
            plugin_bar,
            content_type: Cell::new(initial_content_type),
            chapter_token: RefCell::new(CancelToken::new()),
            current_chapter_id: Cell::new(0),
            current_pages: RefCell::new(Vec::new()),
            session: RefCell::new(None),
            session_open: Cell::new(false),
            discovery_gen: Cell::new(0),
            overlay_plugins: RefCell::new(Vec::new()),
            prefetch_chapter_plugins: RefCell::new(HashSet::new()),
            active_prefetch_chapter_id: Cell::new(0),
            session_plugins: RefCell::new(Vec::new()),
            render_plugins: RefCell::new(Vec::new()),
            render_config: RefCell::new(None),
            actions: RefCell::new(Vec::new()),
            suppressed_plugins: RefCell::new(HashSet::new()),
            toggled_overrides: RefCell::new(HashMap::new()),
            overlays_visible: Cell::new(true),
            eye_btn: RefCell::new(None),
            retranslate_failed_btn: RefCell::new(None),
            lru: Rc::new(Mutex::new(OverlayLruCache::new(
                LRU_MAX_ENTRIES,
                LRU_MAX_BYTES,
            ))),
            page_states: RefCell::new(HashMap::new()),
            page_meta: RefCell::new(HashMap::new()),
            page_source: RefCell::new(None),
            pending_force_refresh: RefCell::new(HashSet::new()),
            retranslate_batch_remaining: RefCell::new(HashSet::new()),
            retranslate_batch_total: Cell::new(0),
            visible_pages: RefCell::new(Vec::new()),
            last_prefetch_window: RefCell::new(Vec::new()),
            prefetch_progress: Cell::new((0, 0)),
            scheduler: OverlayScheduler::new(),
            session_tx: spawn_session_worker(),
            on_render_changed: RefCell::new(None),
        })
    }

    pub(super) fn set_on_render_changed(&self, f: impl Fn() + 'static) {
        self.on_render_changed.replace(Some(Box::new(f)));
    }

    pub(super) fn render_hook(&self) -> Option<ReaderRenderHook> {
        let cfg = self.render_config.borrow().clone();
        let plugins = self.render_plugins.borrow().clone();
        if cfg.is_none() && plugins.is_empty() {
            return None;
        }
        Some(ReaderRenderHook {
            render_config: cfg,
            transform_plugins: plugins,
            sidecar: self.ctx.sidecar_client(),
            content_type: self.content_type.get(),
            manga_id: synthetic_manga_id(&self.manga.key()),
            chapter_id: self.current_chapter_id.get(),
            source_id: synthetic_source_id(&self.manga.source_id),
        })
    }

    pub(super) fn set_content_type(self: &Rc<Self>, ct: PluginContentType) {
        if self.content_type.replace(ct) != ct {
            if let Some(sess) = self.session.borrow_mut().as_mut() {
                sess.content_type = ct;
            }
            self.discover_plugins();
        }
    }

    pub(super) fn set_page_source(&self, source: crate::ui::reader::PageSource) {
        self.page_source.replace(Some(source));
    }

    pub(super) fn on_chapter_loaded(
        self: &Rc<Self>,
        chapter: &ChapterItem,
        pages: &[PageItem],
        content_type: PluginContentType,
        chapter_token: CancelToken,
    ) {
        self.emit_chapter_closed();
        self.scheduler.cancel_all(&self.ctx.sidecar_client());
        self.content_type.set(content_type);
        self.chapter_token.replace(chapter_token);
        let manga_key = self.manga.key();
        let ch_id = synthetic_chapter_id(&manga_key, &chapter.url);
        self.current_chapter_id.set(ch_id);
        self.active_prefetch_chapter_id.set(0);
        self.current_pages.replace(pages.to_vec());
        self.page_states.borrow_mut().clear();
        self.page_meta.borrow_mut().clear();
        self.pending_force_refresh.borrow_mut().clear();
        self.retranslate_batch_remaining.borrow_mut().clear();
        self.retranslate_batch_total.set(0);
        self.last_prefetch_window.borrow_mut().clear();
        self.prefetch_progress.set((0, 0));
        self.update_failed_button_state();

        let sess = PluginSessionContext {
            content_type,
            manga_id: synthetic_manga_id(&manga_key),
            chapter_id: ch_id,
            source_id: synthetic_source_id(&self.manga.source_id),
            manga_title: self.manga.title.clone(),
            chapter_name: chapter.name.clone(),
            chapter_number: parse_chapter_number(&chapter.name),
            cover_url: self.manga.thumbnail_url.clone().filter(|s| !s.is_empty()),
            incognito: false,
        };
        self.session.replace(Some(sess));
        self.discover_plugins();
    }

    pub(super) fn on_page_changed(&self, page_index: usize, page_count: usize) {
        let plugins = self.session_plugins.borrow().clone();
        if plugins.is_empty() || !self.session_open.get() {
            return;
        }
        let Some(session) = self.session.borrow().clone() else {
            return;
        };
        let _ = self.session_tx.send(SessionJob {
            sidecar: self.ctx.sidecar_client(),
            plugins,
            event: ReadingSessionEvent::PageChanged {
                session,
                page_index: page_index as i32,
                page_count: page_count as i32,
            },
        });
    }

    pub(super) fn emit_chapter_closed(&self) {
        if !self.session_open.replace(false) {
            return;
        }
        let plugins = self.session_plugins.borrow().clone();
        let Some(session) = self.session.borrow().clone() else {
            return;
        };
        if plugins.is_empty() {
            return;
        }
        let _ = self.session_tx.send(SessionJob {
            sidecar: self.ctx.sidecar_client(),
            plugins,
            event: ReadingSessionEvent::ChapterClosed { session },
        });
    }

    fn emit_chapter_opened(&self) {
        let plugins = self.session_plugins.borrow().clone();
        let Some(session) = self.session.borrow().clone() else {
            return;
        };
        if plugins.is_empty() || self.session_open.replace(true) {
            return;
        }
        let _ = self.session_tx.send(SessionJob {
            sidecar: self.ctx.sidecar_client(),
            plugins,
            event: ReadingSessionEvent::ChapterOpened { session },
        });
        let count = self.current_pages.borrow().len();
        if count > 0 {
            self.on_page_changed(0, count);
        }
    }

    pub(super) fn shutdown(&self) {
        self.emit_chapter_closed();
        self.scheduler.shutdown(&self.ctx.sidecar_client());
    }

    fn discover_plugins(self: &Rc<Self>) {
        let generation = self.discovery_gen.get().wrapping_add(1);
        self.discovery_gen.set(generation);
        let sc = self.ctx.sidecar_client();
        let ct = self.content_type.get();
        let ct_wire = ct.as_wire();
        let weak = Rc::downgrade(self);
        struct DiscoveryResult {
            overlays: Vec<PluginInfo>,
            prefetch_chapter_plugins: HashSet<String>,
            sessions: Vec<String>,
            renders: Vec<String>,
            render_cfg: Option<ReaderRenderConfig>,
            actions: Vec<ActionEntry>,
        }
        spawn_bg(
            move || -> anyhow::Result<DiscoveryResult> {
                let all = sc.plugin_list()?;
                let active: Vec<PluginInfo> = all
                    .into_iter()
                    .filter(|p| {
                        p.active && p.enabled && p.trusted && p.supports_content_type(ct_wire)
                    })
                    .collect();
                let mut overlays = Vec::new();
                let mut prefetch_chapter_plugins = HashSet::new();
                let mut sessions = Vec::new();
                let mut renders = Vec::new();
                let mut actions = Vec::new();
                let mut render_cfg = None;
                let ct_args = json!({ "contentType": ct }).to_string();

                for p in active {
                    if p.has_capability(CAP_OVERLAY) {
                        match sc.plugin_settings_schema(&p.package_name) {
                            Ok(payload) => {
                                let enabled = is_prefetch_chapter_enabled(&payload);
                                tracing::info!(
                                    "discover_plugins: {} prefetch_chapter={enabled}",
                                    p.package_name
                                );
                                if enabled {
                                    prefetch_chapter_plugins.insert(p.package_name.clone());
                                }
                            }
                            Err(err) => {
                                tracing::warn!(
                                    "discover_plugins: failed to load settings schema for {}: {err:#}",
                                    p.package_name
                                );
                            }
                        }
                        overlays.push(p.clone());
                    }
                    if p.has_capability(CAP_SESSION) {
                        sessions.push(p.package_name.clone());
                    }
                    if p.has_capability(CAP_RENDER) {
                        renders.push(p.package_name.clone());
                        if render_cfg.is_none()
                            && let Ok(res) = sc.plugin_call_managed(
                                &p.package_name,
                                "reader_render.renderConfig",
                                &ct_args,
                                None,
                                None,
                            )
                            && let Ok(cfg) =
                                serde_json::from_str::<ReaderRenderConfig>(&res.result_json)
                        {
                            render_cfg = Some(cfg);
                        }
                    }
                    if p.has_capability(CAP_ACTION)
                        && let Ok(res) = sc.plugin_call_managed(
                            &p.package_name,
                            "reader_action.actions",
                            &ct_args,
                            None,
                            None,
                        )
                        && let Ok(list) =
                            serde_json::from_str::<Vec<ReaderAction>>(&res.result_json)
                    {
                        for action in list {
                            actions.push(ActionEntry {
                                plugin: p.clone(),
                                action,
                            });
                        }
                    }
                }
                Ok(DiscoveryResult {
                    overlays,
                    prefetch_chapter_plugins,
                    sessions,
                    renders,
                    render_cfg,
                    actions,
                })
            },
            move |res| {
                let Some(coord) = weak.upgrade() else {
                    return;
                };
                if coord.discovery_gen.get() != generation {
                    return;
                }
                let Ok(DiscoveryResult {
                    overlays,
                    prefetch_chapter_plugins,
                    sessions,
                    renders,
                    render_cfg,
                    actions,
                }) = res
                else {
                    return;
                };
                coord.ctx.set_has_overlay_plugin(!overlays.is_empty());
                let prev_render = coord.render_config.replace(render_cfg.clone());
                coord.overlay_plugins.replace(overlays);
                coord
                    .prefetch_chapter_plugins
                    .replace(prefetch_chapter_plugins);
                coord.session_plugins.replace(sessions);
                coord.render_plugins.replace(renders);
                coord.actions.replace(actions);
                coord.apply_initial_action_states();
                coord.rebuild_plugin_bar();
                coord.emit_chapter_opened();
                if prev_render != render_cfg
                    && let Some(cb) = coord.on_render_changed.borrow().as_ref()
                {
                    cb();
                }
                coord.request_visible_pages(false);
                coord.start_chapter_prefetch();
            },
        );
    }

    fn apply_initial_action_states(self: &Rc<Self>) {
        let actions = self.actions.borrow().clone();
        let data = self.ctx.data.borrow();
        let session = self.session.borrow().clone();
        let mut suppressed = self.suppressed_plugins.borrow_mut();
        let overrides = self.toggled_overrides.borrow();
        for entry in actions {
            if entry.action.kind != ReaderActionKind::Toggle
                || !entry.plugin.has_capability(CAP_OVERLAY)
            {
                continue;
            }
            let pkg = entry.plugin.package_name.clone();
            let key = (pkg.clone(), entry.action.id.clone());
            let desired = overrides.get(&key).copied().unwrap_or_else(|| {
                should_plugin_auto_enable(&data, &entry.plugin.id, &self.manga.category_ids)
            });
            if !desired {
                suppressed.insert(pkg.clone());
                if entry.action.initial_state
                    && let Some(sess) = session.clone()
                {
                    let sc = self.ctx.sidecar_client();
                    let aid = entry.action.id.clone();
                    spawn_bg(
                        move || {
                            let args = json!({
                                "actionId": aid,
                                "state": false,
                                "session": sess,
                            })
                            .to_string();
                            let _ = sc.plugin_call_managed(
                                &pkg,
                                "reader_action.onAction",
                                &args,
                                None,
                                None,
                            );
                        },
                        |_| {},
                    );
                }
            } else if !entry.action.initial_state {
                // Keep suppressed until onAction(true) completes.
                suppressed.insert(pkg.clone());
                if let Some(sess) = session.clone() {
                    let sc = self.ctx.sidecar_client();
                    let aid = entry.action.id.clone();
                    let weak = Rc::downgrade(self);
                    spawn_bg(
                        move || {
                            let args = json!({
                                "actionId": aid,
                                "state": true,
                                "session": sess,
                            })
                            .to_string();
                            sc.plugin_call_managed(
                                &pkg,
                                "reader_action.onAction",
                                &args,
                                None,
                                None,
                            )
                        },
                        move |res| {
                            if res.is_ok()
                                && let Some(coord) = weak.upgrade()
                            {
                                coord
                                    .suppressed_plugins
                                    .borrow_mut()
                                    .remove(&entry.plugin.package_name);
                                coord.update_failed_button_state();
                                coord.request_visible_pages(false);
                                coord.active_prefetch_chapter_id.set(0);
                                coord.start_chapter_prefetch();
                            }
                        },
                    );
                }
            } else {
                suppressed.remove(&pkg);
            }
        }
    }

    pub(super) fn rebuild_plugin_bar(self: &Rc<Self>) {
        self.eye_btn.replace(None);
        self.retranslate_failed_btn.replace(None);
        while let Some(c) = self.plugin_bar.first_child() {
            self.plugin_bar.remove(&c);
        }
        let actions = self.actions.borrow().clone();
        let has_overlays = !self.overlay_plugins.borrow().is_empty();
        if actions.is_empty() && !has_overlays {
            self.plugin_bar.set_visible(false);
            return;
        }
        self.plugin_bar.set_visible(true);

        for entry in actions {
            let icon = plugin_action_icon_name(entry.action.icon.as_deref());
            match entry.action.kind {
                ReaderActionKind::Toggle => {
                    let key = (entry.plugin.package_name.clone(), entry.action.id.clone());
                    let checked = {
                        let overrides = self.toggled_overrides.borrow();
                        overrides.get(&key).copied().unwrap_or_else(|| {
                            if entry.plugin.has_capability(CAP_OVERLAY) {
                                should_plugin_auto_enable(
                                    &self.ctx.data.borrow(),
                                    &entry.plugin.id,
                                    &self.manga.category_ids,
                                )
                            } else {
                                entry.action.initial_state
                            }
                        })
                    };
                    let btn = gtk4::ToggleButton::builder()
                        .icon_name(icon)
                        .css_classes(["flat"])
                        .tooltip_text(&entry.action.title)
                        .active(checked)
                        .focus_on_click(false)
                        .build();
                    let weak = Rc::downgrade(self);
                    let entry_c = entry.clone();
                    let reverting = Rc::new(Cell::new(false));
                    let reverting_c = Rc::clone(&reverting);
                    btn.connect_toggled(move |b| {
                        if reverting_c.get() {
                            return;
                        }
                        let Some(coord) = weak.upgrade() else {
                            return;
                        };
                        let new_state = b.is_active();
                        let pkg = entry_c.plugin.package_name.clone();
                        let aid = entry_c.action.id.clone();
                        coord
                            .toggled_overrides
                            .borrow_mut()
                            .insert((pkg.clone(), aid.clone()), new_state);
                        let sess = coord.session.borrow().clone();
                        let sc = coord.ctx.sidecar_client();
                        if !new_state {
                            // D5: turning OFF suppresses and cancels immediately.
                            coord.suppressed_plugins.borrow_mut().insert(pkg.clone());
                            coord.scheduler.cancel_plugin(&sc, &pkg);
                            coord.update_failed_button_state();
                            coord.redraw_all_pages();
                            spawn_bg(
                                move || {
                                    let args = json!({
                                        "actionId": aid,
                                        "state": false,
                                        "session": sess,
                                    })
                                    .to_string();
                                    let _ = sc.plugin_call_managed(
                                        &pkg,
                                        "reader_action.onAction",
                                        &args,
                                        None,
                                        None,
                                    );
                                },
                                |_| {},
                            );
                        } else {
                            // D5: turning ON calls onAction(true) FIRST, then unsuppresses.
                            let btn_w = b.downgrade();
                            let rev = Rc::clone(&reverting_c);
                            let weak_done = Rc::downgrade(&coord);
                            let pkg_done = pkg.clone();
                            let aid_done = aid.clone();
                            let is_ov = entry_c.plugin.has_capability(CAP_OVERLAY);
                            spawn_bg(
                                move || {
                                    let args = json!({
                                        "actionId": aid,
                                        "state": true,
                                        "session": sess,
                                    })
                                    .to_string();
                                    sc.plugin_call_managed(
                                        &pkg,
                                        "reader_action.onAction",
                                        &args,
                                        None,
                                        None,
                                    )
                                },
                                move |res| {
                                    let Some(coord) = weak_done.upgrade() else {
                                        return;
                                    };
                                    match res {
                                        Ok(_) => {
                                            coord.suppressed_plugins.borrow_mut().remove(&pkg_done);
                                            coord.update_failed_button_state();
                                            if is_ov {
                                                coord.request_visible_pages(false);
                                                coord.active_prefetch_chapter_id.set(0);
                                                coord.start_chapter_prefetch();
                                            }
                                        }
                                        Err(err) => {
                                            coord
                                                .toggled_overrides
                                                .borrow_mut()
                                                .insert((pkg_done, aid_done), false);
                                            if let Some(btn) = btn_w.upgrade() {
                                                rev.set(true);
                                                btn.set_active(false);
                                                rev.set(false);
                                            }
                                            coord
                                                .ctx
                                                .toast(&format!("Plugin action failed: {err}"));
                                        }
                                    }
                                },
                            );
                        }
                    });
                    self.plugin_bar.append(&btn);
                }
                ReaderActionKind::Button => {
                    let btn = gtk4::Button::builder()
                        .icon_name(icon)
                        .css_classes(["flat"])
                        .tooltip_text(&entry.action.title)
                        .focus_on_click(false)
                        .build();
                    let weak = Rc::downgrade(self);
                    let entry_c = entry.clone();
                    btn.connect_clicked(move |_| {
                        let Some(coord) = weak.upgrade() else {
                            return;
                        };
                        let pkg = entry_c.plugin.package_name.clone();
                        let aid = entry_c.action.id.clone();
                        let is_ov = entry_c.plugin.has_capability(CAP_OVERLAY);
                        let sess = coord.session.borrow().clone();
                        let sc = coord.ctx.sidecar_client();
                        let weak_done = Rc::downgrade(&coord);
                        spawn_bg(
                            move || {
                                let args = json!({
                                    "actionId": aid,
                                    "state": serde_json::Value::Null,
                                    "session": sess,
                                })
                                .to_string();
                                sc.plugin_call_managed(
                                    &pkg,
                                    "reader_action.onAction",
                                    &args,
                                    None,
                                    None,
                                )
                            },
                            move |res| {
                                if let Some(coord) = weak_done.upgrade() {
                                    match res {
                                        Ok(_) if is_ov => coord.request_visible_pages(false),
                                        Ok(_) => {}
                                        Err(err) => {
                                            coord
                                                .ctx
                                                .toast(&format!("Plugin action failed: {err}"));
                                        }
                                    }
                                }
                            },
                        );
                    });
                    self.plugin_bar.append(&btn);
                }
            }
        }

        if has_overlays {
            let eye_btn = gtk4::ToggleButton::builder()
                .icon_name(if self.overlays_visible.get() {
                    "kk-eye-symbolic"
                } else {
                    "kk-eye-off-symbolic"
                })
                .css_classes(["flat"])
                .tooltip_text("Toggle plugin overlays")
                .active(self.overlays_visible.get())
                .focus_on_click(false)
                .build();
            let weak = Rc::downgrade(self);
            eye_btn.connect_toggled(move |b| {
                let vis = b.is_active();
                b.set_icon_name(if vis {
                    "kk-eye-symbolic"
                } else {
                    "kk-eye-off-symbolic"
                });
                if let Some(coord) = weak.upgrade() {
                    coord.overlays_visible.set(vis);
                    coord.redraw_all_pages();
                }
            });
            self.plugin_bar.append(&eye_btn);
            self.eye_btn.replace(Some(eye_btn));

            let refresh_btn = gtk4::Button::builder()
                .icon_name("kk-sparkles-symbolic")
                .css_classes(["flat"])
                .tooltip_text("Re-translate visible page(s)")
                .focus_on_click(false)
                .build();
            let weak = Rc::downgrade(self);
            refresh_btn.connect_clicked(move |_| {
                if let Some(coord) = weak.upgrade() {
                    coord.retranslate_current_page();
                }
            });
            self.plugin_bar.append(&refresh_btn);

            let retranslate_failed_btn = gtk4::Button::builder()
                .icon_name("kk-retry-symbolic")
                .css_classes(["flat"])
                .tooltip_text("Re-translate failed pages")
                .focus_on_click(false)
                .build();
            let weak = Rc::downgrade(self);
            retranslate_failed_btn.connect_clicked(move |_| {
                if let Some(coord) = weak.upgrade() {
                    coord.retranslate_failed_pages();
                }
            });
            self.plugin_bar.append(&retranslate_failed_btn);
            self.retranslate_failed_btn
                .replace(Some(retranslate_failed_btn));
            self.update_failed_button_state();

            let retranslate_all_btn = gtk4::Button::builder()
                .icon_name("kk-refresh-symbolic")
                .css_classes(["flat"])
                .tooltip_text("Re-translate all pages in chapter")
                .focus_on_click(false)
                .build();
            let weak = Rc::downgrade(self);
            retranslate_all_btn.connect_clicked(move |_| {
                if let Some(coord) = weak.upgrade() {
                    coord.retranslate_all_pages();
                }
            });
            self.plugin_bar.append(&retranslate_all_btn);
        }
    }

    /// Re-runs active translation overlay plugins on currently visible pages.
    pub(super) fn retranslate_current_page(self: &Rc<Self>) {
        if self.has_active_overlay_plugin() {
            self.request_visible_pages(true);
        } else {
            self.ctx.toast("No active translation plugin");
        }
    }

    /// Returns `true` when at least one reader overlay plugin is installed and loaded.
    pub(super) fn has_loaded_overlay_plugins(&self) -> bool {
        !self.overlay_plugins.borrow().is_empty()
    }

    fn has_active_overlay_plugin(&self) -> bool {
        let suppressed = self.suppressed_plugins.borrow();
        self.overlay_plugins
            .borrow()
            .iter()
            .any(|p| !suppressed.contains(&p.package_name))
    }

    fn retryable_page_indices(&self) -> Vec<usize> {
        let total = self.current_pages.borrow().len();
        if total == 0 {
            return Vec::new();
        }
        let ch_id = self.current_chapter_id.get();
        let suppressed = self.suppressed_plugins.borrow();
        let active_pkgs: Vec<String> = self
            .overlay_plugins
            .borrow()
            .iter()
            .filter(|p| !suppressed.contains(&p.package_name))
            .map(|p| p.package_name.clone())
            .collect();
        drop(suppressed);
        if active_pkgs.is_empty() {
            return Vec::new();
        }
        let states = self.page_states.borrow();
        let mut failed = Vec::new();
        for idx in 0..total {
            if active_pkgs.iter().any(|pkg| {
                states
                    .get(&(pkg.clone(), ch_id, idx))
                    .is_some_and(|s| s.needs_retry())
            }) {
                failed.push(idx);
            }
        }
        failed
    }

    fn update_failed_button_state(&self) {
        let Some(btn) = self.retranslate_failed_btn.borrow().clone() else {
            return;
        };
        let count = self.retryable_page_indices().len();
        if count > 0 {
            btn.set_tooltip_text(Some(&format!("Re-translate failed pages ({count})")));
        } else {
            btn.set_tooltip_text(Some("Re-translate failed pages"));
        }
    }

    /// Re-runs active translation overlay plugins on every page in the current chapter,
    /// prioritizing currently visible pages first.
    pub(super) fn retranslate_all_pages(self: &Rc<Self>) {
        if !self.has_active_overlay_plugin() {
            self.ctx.toast("No active translation plugin");
            return;
        }
        let pages = self.current_pages.borrow().clone();
        if pages.is_empty() {
            return;
        }
        let total = pages.len();
        let visible: Vec<usize> = self
            .visible_pages
            .borrow()
            .iter()
            .copied()
            .filter(|&idx| idx < total)
            .collect();
        let ordered = ordered_retranslate_indices(total, &visible);
        let visible_set: HashSet<usize> = visible.into_iter().collect();

        {
            let mut rem = self.retranslate_batch_remaining.borrow_mut();
            rem.clear();
            rem.extend(0..total);
        }
        self.retranslate_batch_total.set(total);
        self.prefetch_progress.set((0, total));
        self.ctx
            .toast(&format!("Re-translating all {total} pages…"));

        let mut to_resolve = Vec::new();
        for idx in ordered {
            let is_visible = visible_set.contains(&idx);
            if self.page_meta.borrow().contains_key(&idx) {
                self.request_page_for_active_plugins(idx, is_visible, true, false);
            } else {
                to_resolve.push((idx, pages[idx].clone(), is_visible));
            }
        }
        if to_resolve.is_empty() {
            return;
        }
        self.resolve_and_request_pages(to_resolve, total, true, false);
    }

    /// Re-runs active translation overlay plugins on failed or partial pages in the
    /// current chapter, prioritizing currently visible ones first.
    pub(super) fn retranslate_failed_pages(self: &Rc<Self>) {
        if !self.has_active_overlay_plugin() {
            self.ctx.toast("No active translation plugin");
            return;
        }
        let failed = self.retryable_page_indices();
        if failed.is_empty() {
            self.ctx.toast("No failed pages to retry");
            return;
        }
        let pages = self.current_pages.borrow().clone();
        let total = pages.len();
        let visible: Vec<usize> = self
            .visible_pages
            .borrow()
            .iter()
            .copied()
            .filter(|&idx| idx < total)
            .collect();
        let ordered = ordered_failed_retranslate_indices(&failed, &visible);
        let visible_set: HashSet<usize> = visible.into_iter().collect();
        let count = ordered.len();

        {
            let mut rem = self.retranslate_batch_remaining.borrow_mut();
            rem.clear();
            rem.extend(ordered.iter().copied());
        }
        self.retranslate_batch_total.set(count);
        self.prefetch_progress.set((0, count));
        let msg = if count == 1 {
            "Retrying 1 failed page…".to_string()
        } else {
            format!("Retrying {count} failed pages…")
        };
        self.ctx.toast(&msg);

        let mut to_resolve = Vec::new();
        for idx in ordered {
            let is_visible = visible_set.contains(&idx);
            if self.page_meta.borrow().contains_key(&idx) {
                self.request_page_for_active_plugins(idx, is_visible, true, true);
            } else {
                to_resolve.push((idx, pages[idx].clone(), is_visible));
            }
        }
        if to_resolve.is_empty() {
            return;
        }
        self.resolve_and_request_pages(to_resolve, total, true, true);
    }

    fn start_chapter_prefetch(self: &Rc<Self>) {
        let ch_id = self.current_chapter_id.get();
        let pages = self.current_pages.borrow().clone();
        if pages.is_empty() {
            tracing::info!("chapter-prefetch: skipped (no pages loaded, ch_id={ch_id})");
            return;
        }
        if self.active_prefetch_chapter_id.get() == ch_id {
            tracing::info!("chapter-prefetch: skipped (already active for ch_id={ch_id})");
            return;
        }
        let prefetch_pkgs: Vec<String> = {
            let suppressed = self.suppressed_plugins.borrow();
            let prefetch_enabled = self.prefetch_chapter_plugins.borrow();
            self.overlay_plugins
                .borrow()
                .iter()
                .filter(|p| {
                    !suppressed.contains(&p.package_name)
                        && prefetch_enabled.contains(&p.package_name)
                })
                .map(|p| p.package_name.clone())
                .collect()
        };
        if prefetch_pkgs.is_empty() {
            tracing::info!(
                "chapter-prefetch: skipped (no active enabled plugins, ch_id={ch_id}, overlays={}, prefetch_enabled={}, suppressed={})",
                self.overlay_plugins.borrow().len(),
                self.prefetch_chapter_plugins.borrow().len(),
                self.suppressed_plugins.borrow().len(),
            );
            return;
        }
        self.active_prefetch_chapter_id.set(ch_id);

        let total = pages.len();
        let uncached: HashSet<usize> = {
            let lru = self.lru.lock().expect("lru poisoned");
            (0..total)
                .filter(|&idx| {
                    prefetch_pkgs.iter().any(|pkg| {
                        let key = (pkg.clone(), ch_id, idx);
                        !lru.contains_key(&key)
                    })
                })
                .collect()
        };
        if uncached.is_empty() {
            tracing::info!(
                "chapter-prefetch: skipped (all {total} pages already cached, ch_id={ch_id})"
            );
            return;
        }

        let visible: Vec<usize> = self
            .visible_pages
            .borrow()
            .iter()
            .copied()
            .filter(|&idx| idx < total)
            .collect();
        let ordered = ordered_prefetch_indices(total, &visible, &uncached);
        if ordered.is_empty() {
            return;
        }
        let visible_set: HashSet<usize> = visible.into_iter().collect();

        tracing::info!(
            "chapter-prefetch: starting ch_id={ch_id} plugins={prefetch_pkgs:?} queued={}/{}",
            ordered.len(),
            total
        );

        if self.retranslate_batch_total.get() == 0 {
            let mut rem = self.retranslate_batch_remaining.borrow_mut();
            rem.clear();
            rem.extend(ordered.iter().copied());
            self.retranslate_batch_total.set(ordered.len());
            self.prefetch_progress.set((0, ordered.len()));
            self.redraw_all_pages();
        }

        let mut to_resolve = Vec::new();
        for idx in ordered {
            let is_visible = visible_set.contains(&idx);
            if self.page_meta.borrow().contains_key(&idx) {
                self.request_page_for_active_plugins(idx, is_visible, false, false);
            } else {
                to_resolve.push((idx, pages[idx].clone(), is_visible));
            }
        }
        if !to_resolve.is_empty() {
            self.resolve_and_request_pages(to_resolve, total, false, false);
        }
    }

    fn resolve_and_request_pages(
        self: &Rc<Self>,
        to_resolve: Vec<(usize, PageItem, bool)>,
        total: usize,
        force_refresh: bool,
        only_retryable: bool,
    ) {
        let Some(source) = self.page_source.borrow().clone() else {
            for (idx, _, _) in to_resolve {
                self.mark_batch_page_finished(idx);
            }
            return;
        };

        enum ResolveOutcome {
            Ready {
                idx: usize,
                raw_path: String,
                img_size: (u32, u32),
                image_url: String,
                is_visible: bool,
            },
            Failed {
                idx: usize,
            },
        }

        let ch_token = self.chapter_token.borrow().clone();
        let ch_token_idle = ch_token.clone();
        let ch_id = self.current_chapter_id.get();
        let (tx, rx) = mpsc::channel::<ResolveOutcome>();
        let weak = Rc::downgrade(self);
        glib::idle_add_local(move || {
            let Some(coord) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if ch_token_idle.is_cancelled() || coord.current_chapter_id.get() != ch_id {
                return glib::ControlFlow::Break;
            }
            loop {
                match rx.try_recv() {
                    Ok(ResolveOutcome::Ready {
                        idx,
                        raw_path,
                        img_size,
                        image_url,
                        is_visible,
                    }) => {
                        {
                            let mut map = coord.page_meta.borrow_mut();
                            if let Some(meta) = map.get_mut(&idx) {
                                meta.raw_path = raw_path;
                                meta.img_w = img_size.0;
                                meta.img_h = img_size.1;
                                meta.page_count = total;
                                meta.image_url = image_url;
                            } else {
                                map.insert(
                                    idx,
                                    PageMeta {
                                        raw_path,
                                        img_w: img_size.0,
                                        img_h: img_size.1,
                                        canvas: glib::WeakRef::new(),
                                        hit_boxes: Vec::new(),
                                        failed_dot_center: None,
                                        page_count: total,
                                        image_url,
                                    },
                                );
                            }
                        }
                        coord.request_page_for_active_plugins(
                            idx,
                            is_visible,
                            force_refresh,
                            only_retryable,
                        );
                    }
                    Ok(ResolveOutcome::Failed { idx }) => {
                        coord.mark_batch_page_finished(idx);
                    }
                    Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                    Err(mpsc::TryRecvError::Disconnected) => return glib::ControlFlow::Break,
                }
            }
        });

        let label = if force_refresh {
            "retranslate-all"
        } else {
            "chapter-prefetch"
        };
        std::thread::spawn(move || {
            for (idx, page, is_visible) in to_resolve {
                if ch_token.is_cancelled() {
                    break;
                }
                match source.resolved_page_path(&page, total, &ch_token) {
                    Ok((raw_path, _)) => {
                        let img_size = image::ImageReader::open(&raw_path)
                            .ok()
                            .and_then(|r| r.with_guessed_format().ok())
                            .and_then(|r| r.into_dimensions().ok())
                            .unwrap_or((0, 0));
                        if tx
                            .send(ResolveOutcome::Ready {
                                idx,
                                raw_path,
                                img_size,
                                image_url: page.image_url,
                                is_visible,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(err) => {
                        tracing::warn!("{label}: failed to resolve page {}: {err:#}", idx + 1);
                        if tx.send(ResolveOutcome::Failed { idx }).is_err() {
                            break;
                        }
                    }
                }
            }
        });
    }

    fn mark_batch_page_finished(&self, page_index: usize) {
        let mut rem = self.retranslate_batch_remaining.borrow_mut();
        if rem.remove(&page_index) {
            let total = self.retranslate_batch_total.get();
            if rem.is_empty() {
                self.retranslate_batch_total.set(0);
                self.prefetch_progress.set((0, 0));
            } else {
                self.prefetch_progress
                    .set((total.saturating_sub(rem.len()), total));
            }
            drop(rem);
            self.redraw_all_pages();
        }
    }

    /// Toggles visibility of plugin overlays on rendered pages.
    pub(super) fn toggle_overlays(self: &Rc<Self>) {
        let vis = !self.overlays_visible.get();
        let eye = self.eye_btn.borrow().clone();
        if let Some(btn) = eye {
            btn.set_active(vis);
        } else {
            self.overlays_visible.set(vis);
            self.redraw_all_pages();
        }
    }

    pub(super) fn on_page_image_ready(
        self: &Rc<Self>,
        page_index: usize,
        raw_path: &str,
        img_size: (u32, u32),
        page_count: usize,
        image_url: &str,
        canvas: &gtk4::DrawingArea,
    ) {
        self.page_meta.borrow_mut().insert(
            page_index,
            PageMeta {
                raw_path: raw_path.to_owned(),
                img_w: img_size.0,
                img_h: img_size.1,
                canvas: canvas.downgrade(),
                hit_boxes: Vec::new(),
                failed_dot_center: None,
                page_count,
                image_url: image_url.to_owned(),
            },
        );
        let force = self.pending_force_refresh.borrow_mut().remove(&page_index);
        self.request_page_for_active_plugins(page_index, true, force, false);
        canvas.queue_draw();
    }

    pub(super) fn update_visible_window(self: &Rc<Self>, visible: &[usize]) {
        self.visible_pages.replace(visible.to_vec());
        self.request_visible_pages(false);
        self.send_prefetch_hint(visible);
    }

    pub(super) fn cancel_page(&self, page_index: usize) {
        let ch_id = self.current_chapter_id.get();
        self.scheduler
            .cancel_page(&self.ctx.sidecar_client(), ch_id, page_index);
        self.page_meta.borrow_mut().remove(&page_index);
    }

    fn request_visible_pages(self: &Rc<Self>, force_refresh: bool) {
        let visible = self.visible_pages.borrow().clone();
        for idx in &visible {
            if force_refresh && !self.page_meta.borrow().contains_key(idx) {
                self.pending_force_refresh.borrow_mut().insert(*idx);
            } else {
                self.request_page_for_active_plugins(*idx, true, force_refresh, false);
            }
        }
        // In paged mode, prefetch up to next 3 pages if already registered.
        if let Some(&last) = visible.iter().max() {
            let total = self.current_pages.borrow().len();
            for next in (last + 1)..=(last + PAGED_PREFETCH_AHEAD).min(total.saturating_sub(1)) {
                if self.page_meta.borrow().contains_key(&next) {
                    self.request_page_for_active_plugins(next, false, false, false);
                }
            }
        }
    }

    fn send_prefetch_hint(&self, visible: &[usize]) {
        let total = self.current_pages.borrow().len();
        let Some(&last) = visible.iter().max() else {
            return;
        };
        let window: Vec<usize> =
            ((last + 1)..=(last + PAGED_PREFETCH_AHEAD).min(total.saturating_sub(1))).collect();
        if window.is_empty() || *self.last_prefetch_window.borrow() == window {
            return;
        }
        self.last_prefetch_window.replace(window.clone());
        let plugins: Vec<String> = self
            .overlay_plugins
            .borrow()
            .iter()
            .filter(|p| !self.suppressed_plugins.borrow().contains(&p.package_name))
            .map(|p| p.package_name.clone())
            .collect();
        if plugins.is_empty() {
            return;
        }
        let ch_id = self.current_chapter_id.get();
        let manga_id = synthetic_manga_id(&self.manga.key());
        let source_id = synthetic_source_id(&self.manga.source_id);
        let ct = self.content_type.get();
        let pages_ctx: Vec<PluginPageContext> = {
            let all = self.current_pages.borrow();
            window
                .iter()
                .filter_map(|&idx| all.get(idx).map(|p| (idx, p)))
                .map(|(idx, p)| PluginPageContext {
                    content_type: ct,
                    manga_id,
                    chapter_id: ch_id,
                    source_id,
                    page_index: idx as i32,
                    page_count: total as i32,
                    image_url: (!p.image_url.is_empty() && !p.image_url.starts_with("file://"))
                        .then(|| p.image_url.clone()),
                    image_width: 0,
                    image_height: 0,
                    source_language: None,
                    force_refresh: false,
                })
                .collect()
        };
        let sc = self.ctx.sidecar_client();
        let args = json!({ "pages": pages_ctx }).to_string();
        spawn_bg(
            move || {
                for pkg in plugins {
                    let _ = sc.plugin_call_managed(
                        &pkg,
                        "reader_overlay.onPagePrefetch",
                        &args,
                        None,
                        None,
                    );
                }
            },
            |_| {},
        );
    }

    fn request_page_for_active_plugins(
        self: &Rc<Self>,
        page_index: usize,
        visible: bool,
        force_refresh: bool,
        only_retryable: bool,
    ) {
        let meta = {
            let map = self.page_meta.borrow();
            let Some(m) = map.get(&page_index) else {
                return;
            };
            (
                m.raw_path.clone(),
                m.img_w,
                m.img_h,
                m.page_count,
                m.image_url.clone(),
            )
        };
        let (raw_path, img_w, img_h, page_count, image_url) = meta;
        let ch_id = self.current_chapter_id.get();
        let manga_id = synthetic_manga_id(&self.manga.key());
        let source_id = synthetic_source_id(&self.manga.source_id);
        let ct = self.content_type.get();
        let plugins = self.overlay_plugins.borrow().clone();
        let suppressed = self.suppressed_plugins.borrow().clone();
        let ch_token = self.chapter_token.borrow().clone();

        for plugin in plugins {
            let pkg = plugin.package_name.clone();
            if suppressed.contains(&pkg) {
                continue;
            }
            let key = (pkg.clone(), ch_id, page_index);
            if only_retryable
                && !self
                    .page_states
                    .borrow()
                    .get(&key)
                    .is_some_and(|s| s.needs_retry())
            {
                continue;
            }
            if !force_refresh {
                let cached = self
                    .lru
                    .lock()
                    .expect("lru poisoned")
                    .get_cloned(&key)
                    .is_some();
                if cached {
                    continue;
                }
                if matches!(
                    self.page_states.borrow().get(&key),
                    Some(PageStatus::Processing)
                ) {
                    if visible {
                        self.scheduler.promote_visible(&pkg, ch_id, page_index);
                    }
                    continue;
                }
            }
            self.page_states
                .borrow_mut()
                .insert(key.clone(), PageStatus::Processing);
            self.redraw_page(page_index);

            let call_id = self.scheduler.next_call_id(&pkg, ch_id, page_index);
            let call_id_done = call_id.clone();
            let scheduler_done = Arc::clone(&self.scheduler);
            let key_done = key.clone();
            let (tx, rx) = mpsc::channel::<OverlayJobOutcome>();
            let weak = Rc::downgrade(self);
            glib::idle_add_local(move || match rx.try_recv() {
                Ok(outcome) => {
                    scheduler_done.mark_finished(&key_done, &call_id_done);
                    if let Some(coord) = weak.upgrade() {
                        coord.handle_job_outcome(outcome);
                    }
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            });

            let job = OverlayJob {
                package_name: pkg,
                chapter_id: ch_id,
                page_index,
                visible,
                call_id,
                cancel_flag: Arc::new(AtomicBool::new(false)),
                chapter_token: ch_token.clone(),
                sidecar: self.ctx.sidecar_client(),
                page_ctx: PluginPageContext {
                    content_type: ct,
                    manga_id,
                    chapter_id: ch_id,
                    source_id,
                    page_index: page_index as i32,
                    page_count: page_count as i32,
                    image_url: (!image_url.is_empty() && !image_url.starts_with("file://"))
                        .then_some(image_url.clone()),
                    image_width: img_w as i32,
                    image_height: img_h as i32,
                    source_language: None,
                    force_refresh,
                },
                raw_path: raw_path.clone(),
                on_done: Box::new(move |outcome| {
                    let _ = tx.send(outcome);
                }),
            };
            self.scheduler.enqueue(job);
        }
    }

    fn handle_job_outcome(&self, outcome: OverlayJobOutcome) {
        let key = (outcome.package_name, outcome.chapter_id, outcome.page_index);
        if outcome.cancelled {
            if matches!(
                self.page_states.borrow().get(&key),
                Some(PageStatus::Processing)
            ) {
                self.page_states.borrow_mut().remove(&key);
            }
            self.update_failed_button_state();
            self.redraw_page(outcome.page_index);
            return;
        }
        match outcome.result {
            Ok(page) => {
                self.lru
                    .lock()
                    .expect("lru poisoned")
                    .insert(key.clone(), page.boxes);
                self.page_states.borrow_mut().insert(
                    key,
                    PageStatus::Done {
                        partial: page.partial,
                    },
                );
            }
            Err(err) => {
                tracing::warn!(
                    "overlay plugin {} page {} failed: {err:#}",
                    key.0,
                    outcome.page_index + 1
                );
                self.lru.lock().expect("lru poisoned").remove(&key);
                self.page_states
                    .borrow_mut()
                    .insert(key, PageStatus::Failed);
            }
        }
        self.update_failed_button_state();
        self.mark_batch_page_finished(outcome.page_index);
        self.redraw_page(outcome.page_index);
    }

    fn redraw_page(&self, page_index: usize) {
        if let Some(meta) = self.page_meta.borrow().get(&page_index)
            && let Some(canvas) = meta.canvas.upgrade()
        {
            canvas.queue_draw();
        }
    }

    fn redraw_all_pages(&self) {
        for meta in self.page_meta.borrow().values() {
            if let Some(canvas) = meta.canvas.upgrade() {
                canvas.queue_draw();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_page_overlay(
        &self,
        area: &gtk4::DrawingArea,
        cr: &cairo::Context,
        width: i32,
        height: i32,
        page_index: usize,
        scale_down_only: bool,
        fill: bool,
    ) {
        if width <= 0 || height <= 0 {
            return;
        }
        let avail_w = f64::from(width);
        let avail_h = f64::from(height);
        let img_rect = if fill {
            ImgRect {
                x: 0.0,
                y: 0.0,
                w: avail_w,
                h: avail_h,
            }
        } else {
            let dims = self
                .page_meta
                .borrow()
                .get(&page_index)
                .map(|m| (f64::from(m.img_w), f64::from(m.img_h)));
            match dims {
                Some((iw, ih)) => content_fit_rect(avail_w, avail_h, iw, ih, scale_down_only),
                None => ImgRect {
                    x: 0.0,
                    y: 0.0,
                    w: avail_w,
                    h: avail_h,
                },
            }
        };

        let ch_id = self.current_chapter_id.get();
        let plugins = self.overlay_plugins.borrow().clone();
        let suppressed = self.suppressed_plugins.borrow().clone();
        let states = self.page_states.borrow();
        let mut any_processing = false;
        let mut any_retryable = false;
        let mut collected: Vec<(String, Vec<DecodedOverlayBox>)> = Vec::new();
        {
            let mut lru = self.lru.lock().expect("lru poisoned");
            for p in &plugins {
                if suppressed.contains(&p.package_name) {
                    continue;
                }
                let key = (p.package_name.clone(), ch_id, page_index);
                match states.get(&key) {
                    Some(PageStatus::Processing) => any_processing = true,
                    Some(status) if status.needs_retry() => any_retryable = true,
                    _ => {}
                }
                if let Some(boxes) = lru.get_cloned(&key) {
                    collected.push((p.package_name.clone(), boxes));
                }
            }
        }
        drop(states);

        let show_borders = self.ctx.data.borrow().prefs.show_plugin_overlay_borders;
        let mut hit_boxes = Vec::new();

        if self.overlays_visible.get() {
            for (pkg, boxes) in collected {
                for (box_index, decoded) in boxes.into_iter().enumerate() {
                    let final_rect = draw_single_box(area, cr, img_rect, &decoded, show_borders);
                    hit_boxes.push(HitBox {
                        package_name: pkg.clone(),
                        box_index,
                        rect: final_rect,
                    });
                }
            }
        }

        if let Some(meta) = self.page_meta.borrow_mut().get_mut(&page_index) {
            meta.hit_boxes = hit_boxes;
        }

        // Top-right status indicator inside img_rect.
        let (prefetch_done, prefetch_total) = self.prefetch_progress.get();
        let prefetch_active = prefetch_total > 0 && prefetch_done < prefetch_total;
        let mut failed_dot_center = None;
        if img_rect.w >= 48.0 && (any_processing || prefetch_active || any_retryable) {
            let cx = img_rect.x + img_rect.w - 16.0;
            let cy = img_rect.y + 16.0;
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.45);
            cr.arc(cx, cy, 10.0, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            if any_processing || prefetch_active {
                cr.set_source_rgb(0.494, 0.784, 0.890); // #7EC8E3
                cr.arc(cx, cy, 4.5, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
                let frac = if prefetch_total > 0 {
                    (prefetch_done as f64 / prefetch_total as f64).clamp(0.15, 1.0)
                } else {
                    0.75
                };
                cr.set_line_width(2.0);
                let start = -std::f64::consts::FRAC_PI_2;
                cr.arc(cx, cy, 8.0, start, start + frac * std::f64::consts::TAU);
                let _ = cr.stroke();
            } else {
                cr.set_source_rgb(0.898, 0.451, 0.451); // #E57373
                cr.arc(cx, cy, 5.5, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
                failed_dot_center = Some((cx, cy));
            }
        }
        if let Some(meta) = self.page_meta.borrow_mut().get_mut(&page_index) {
            meta.failed_dot_center = failed_dot_center;
        }
    }

    pub(super) fn handle_canvas_click(self: &Rc<Self>, page_index: usize, x: f64, y: f64) -> bool {
        let failed_hit = {
            let map = self.page_meta.borrow();
            map.get(&page_index)
                .is_some_and(|meta| is_failed_dot_hit(meta.failed_dot_center, x, y))
        };
        if failed_hit {
            self.request_page_for_active_plugins(page_index, true, true, false);
            self.ctx
                .toast(&format!("Retrying page {}…", page_index + 1));
            return true;
        }
        if !self.overlays_visible.get() {
            return false;
        }
        let hit = {
            let map = self.page_meta.borrow();
            let Some(meta) = map.get(&page_index) else {
                return false;
            };
            hit_test_boxes(&meta.hit_boxes, x, y)
        };
        let Some((pkg, box_index)) = hit else {
            return false;
        };
        let ch_id = self.current_chapter_id.get();
        let key = (pkg.clone(), ch_id, page_index);
        let overlay_box = {
            let mut lru = self.lru.lock().expect("lru poisoned");
            lru.get_cloned(&key)
                .and_then(|v| v.get(box_index).map(|d| d.overlay_box.clone()))
        };
        let Some(overlay_box) = overlay_box else {
            return false;
        };
        self.open_box_dialog(pkg, page_index, box_index, overlay_box);
        true
    }

    fn open_box_dialog(
        self: &Rc<Self>,
        pkg: String,
        page_index: usize,
        box_index: usize,
        overlay_box: OverlayBox,
    ) {
        let dialog = adw::Dialog::builder()
            .title("Translation Box")
            .content_width(480)
            .build();
        let tv = adw::ToolbarView::new();
        let hb = adw::HeaderBar::new();
        tv.add_top_bar(&hb);

        let clamp = adw::Clamp::builder().maximum_size(460).build();
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
        content.set_margin_top(16);
        content.set_margin_bottom(16);
        content.set_margin_start(16);
        content.set_margin_end(16);

        let current_box = Rc::new(RefCell::new(overlay_box.clone()));

        let orig_lbl = gtk4::Label::builder()
            .label(&overlay_box.original_text)
            .wrap(true)
            .selectable(true)
            .xalign(0.0)
            .margin_top(10)
            .margin_bottom(10)
            .margin_start(12)
            .margin_end(12)
            .build();
        let orig_copy = gtk4::Button::builder()
            .icon_name("kk-copy-symbolic")
            .css_classes(["flat"])
            .tooltip_text("Copy original text")
            .build();
        {
            let ctx = self.ctx.clone();
            let cb = Rc::clone(&current_box);
            orig_copy.connect_clicked(move |_| {
                let text = cb.borrow().original_text.clone();
                ctx.window.clipboard().set_text(&text);
                ctx.toast("Copied original text");
            });
        }
        let orig_group = adw::PreferencesGroup::builder()
            .title("Original")
            .header_suffix(&orig_copy)
            .build();
        let orig_card = gtk4::ListBox::builder()
            .selection_mode(gtk4::SelectionMode::None)
            .css_classes(["kk-flat-list"])
            .build();
        orig_card.append(&orig_lbl);
        orig_group.add(&orig_card);
        content.append(&orig_group);

        let trans_text = overlay_box
            .translated_text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("(No translation)");
        let trans_lbl = gtk4::Label::builder()
            .label(trans_text)
            .wrap(true)
            .selectable(true)
            .xalign(0.0)
            .margin_top(10)
            .margin_bottom(10)
            .margin_start(12)
            .margin_end(12)
            .build();
        let trans_copy = gtk4::Button::builder()
            .icon_name("kk-copy-symbolic")
            .css_classes(["flat"])
            .tooltip_text("Copy translation")
            .build();
        {
            let ctx = self.ctx.clone();
            let cb = Rc::clone(&current_box);
            trans_copy.connect_clicked(move |_| {
                let text = cb.borrow().translated_text.clone().unwrap_or_default();
                ctx.window.clipboard().set_text(&text);
                ctx.toast("Copied translation");
            });
        }
        let trans_group = adw::PreferencesGroup::builder()
            .title("Translation")
            .header_suffix(&trans_copy)
            .build();
        let trans_card = gtk4::ListBox::builder()
            .selection_mode(gtk4::SelectionMode::None)
            .css_classes(["kk-flat-list"])
            .build();
        trans_card.append(&trans_lbl);
        trans_group.add(&trans_card);
        content.append(&trans_group);

        let retranslate_btn = gtk4::Button::builder()
            .css_classes(["kk-cta"])
            .halign(gtk4::Align::End)
            .build();
        let btn_inner = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        btn_inner.append(&gtk4::Image::from_icon_name("kk-sparkles-symbolic"));
        let btn_lbl = gtk4::Label::new(Some("Re-translate"));
        btn_inner.append(&btn_lbl);
        retranslate_btn.set_child(Some(&btn_inner));

        {
            let weak = Rc::downgrade(self);
            let cb = Rc::clone(&current_box);
            let orig_lbl_c = orig_lbl.clone();
            let trans_lbl_c = trans_lbl.clone();
            let btn_lbl_c = btn_lbl.clone();
            let dialog_start = dialog.downgrade();
            retranslate_btn.connect_clicked(move |b| {
                let Some(coord) = weak.upgrade() else {
                    return;
                };
                b.set_sensitive(false);
                if let Some(d) = dialog_start.upgrade() {
                    d.grab_focus();
                }
                btn_lbl_c.set_text("Re-translating…");
                let sc = coord.ctx.sidecar_client();
                let ch_id = coord.current_chapter_id.get();
                let (img_w, img_h, page_count, image_url) = coord
                    .page_meta
                    .borrow()
                    .get(&page_index)
                    .map(|m| (m.img_w, m.img_h, m.page_count, m.image_url.clone()))
                    .unwrap_or((0, 0, coord.current_pages.borrow().len(), String::new()));
                let page_ctx = PluginPageContext {
                    content_type: coord.content_type.get(),
                    manga_id: synthetic_manga_id(&coord.manga.key()),
                    chapter_id: ch_id,
                    source_id: synthetic_source_id(&coord.manga.source_id),
                    page_index: page_index as i32,
                    page_count: page_count as i32,
                    image_url: (!image_url.is_empty() && !image_url.starts_with("file://"))
                        .then_some(image_url),
                    image_width: img_w as i32,
                    image_height: img_h as i32,
                    source_language: None,
                    force_refresh: true,
                };
                let args = json!({
                    "page": page_ctx,
                    "box": *cb.borrow(),
                })
                .to_string();
                let pkg_c = pkg.clone();
                let btn_c = b.clone();
                let btn_lbl_done = btn_lbl_c.clone();
                let orig_done = orig_lbl_c.clone();
                let trans_done = trans_lbl_c.clone();
                let cb_done = Rc::clone(&cb);
                let weak_done = Rc::downgrade(&coord);
                let pkg_done = pkg.clone();
                spawn_bg(
                    move || {
                        sc.plugin_call_managed(
                            &pkg_c,
                            "reader_overlay.onBoxTapped",
                            &args,
                            None,
                            None,
                        )
                    },
                    move |res| {
                        btn_c.set_sensitive(true);
                        btn_c.grab_focus();
                        btn_lbl_done.set_text("Re-translate");
                        let Some(coord) = weak_done.upgrade() else {
                            return;
                        };
                        match res {
                            Ok(managed) => {
                                let parsed = serde_json::from_str::<NullableWireResult<OverlayBox>>(
                                    &managed.result_json,
                                );
                                match parsed {
                                    Ok(wire) => {
                                        if let Some(updated) = wire.value {
                                            orig_done.set_text(&updated.original_text);
                                            let t = updated
                                                .translated_text
                                                .as_deref()
                                                .filter(|s| !s.trim().is_empty())
                                                .unwrap_or("(No translation)");
                                            trans_done.set_text(t);
                                            *cb_done.borrow_mut() = updated.clone();
                                            let key = (pkg_done, ch_id, page_index);
                                            coord
                                                .lru
                                                .lock()
                                                .expect("lru poisoned")
                                                .replace_box(&key, box_index, updated);
                                            coord.redraw_page(page_index);
                                        } else {
                                            coord.ctx.toast("Plugin kept existing translation");
                                        }
                                    }
                                    Err(err) => {
                                        coord.ctx.toast(&format!("Invalid plugin response: {err}"));
                                    }
                                }
                            }
                            Err(err) => {
                                coord.ctx.toast(&format!("Re-translate failed: {err}"));
                            }
                        }
                    },
                );
            });
        }
        content.append(&retranslate_btn);

        clamp.set_child(Some(&content));
        tv.set_content(Some(&clamp));
        dialog.set_child(Some(&tv));
        dialog.set_focusable(true);
        let esc_ctrl = gtk4::EventControllerKey::new();
        esc_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let dialog_esc = dialog.downgrade();
        esc_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gtk4::gdk::Key::Escape {
                if let Some(d) = dialog_esc.upgrade() {
                    d.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        dialog.add_controller(esc_ctrl);
        dialog.present(Some(&self.ctx.window));
    }
}

fn draw_single_box(
    widget: &gtk4::DrawingArea,
    cr: &cairo::Context,
    img_rect: ImgRect,
    decoded: &DecodedOverlayBox,
    show_borders: bool,
) -> ImgRect {
    let b = &decoded.overlay_box;
    let orig_px = normalized_to_px(b.rect, img_rect);
    let bg_argb = b.style.background_color.unwrap_or(-1); // 0xFFFFFFFF

    // 1. Mask tinted with background_color over orig_px.
    if let Some(mask) = &decoded.mask
        && let Some(surf) = blob_to_cairo_surface(mask)
        && orig_px.w > 0.0
        && orig_px.h > 0.0
    {
        let (r, g, bb, a) = argb_to_rgba_f64(bg_argb);
        let pat = cairo::SurfacePattern::create(&surf);
        let mut mat = cairo::Matrix::identity();
        mat.scale(
            f64::from(mask.width) / orig_px.w,
            f64::from(mask.height) / orig_px.h,
        );
        mat.translate(-orig_px.x, -orig_px.y);
        pat.set_matrix(mat);
        cr.set_source_rgba(r, g, bb, a);
        let _ = cr.mask(&pat);
    }

    // 2. Patch drawn onto patch_rect (or rect).
    if let Some(patch) = &decoded.patch
        && let Some(surf) = blob_to_cairo_surface(patch)
    {
        let pr = normalized_to_px(b.patch_rect.unwrap_or(b.rect), img_rect);
        if pr.w > 0.0 && pr.h > 0.0 {
            let _ = cr.save();
            cr.translate(pr.x, pr.y);
            cr.scale(
                pr.w / f64::from(patch.width),
                pr.h / f64::from(patch.height),
            );
            let _ = cr.set_source_surface(&surf, 0.0, 0.0);
            let _ = cr.paint();
            let _ = cr.restore();
        }
    }

    // 3. Text layout — grow the box area instead of shrinking text.
    let display_text = if b.style.draw_text {
        b.translated_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    let final_rect = if let Some(text) = display_text {
        let base_px =
            (img_rect.w * 0.0175).clamp(12.0, 22.0) * f64::from(b.style.font_scale.clamp(0.6, 2.5));
        let pad = (base_px * 0.35).clamp(4.0, 10.0);
        let layout = widget.create_pango_layout(Some(text));
        let mut desc = pango::FontDescription::new();
        desc.set_size((base_px * f64::from(pango::SCALE)) as i32);
        desc.set_weight(pango::Weight::Medium);
        layout.set_font_description(Some(&desc));
        layout.set_wrap(pango::WrapMode::WordChar);
        layout.set_alignment(pango::Alignment::Center);

        let scale = f64::from(pango::SCALE);
        let mut wrap_w = orig_px.w.max((base_px * 7.5).min(img_rect.w * 0.90));
        layout.set_width((wrap_w * scale) as i32);
        let (_, mut logical) = layout.extents();
        let mut lw = f64::from(logical.width()) / scale;
        let mut lh = f64::from(logical.height()) / scale;
        if lh + 2.0 * pad > orig_px.h * 1.15 && wrap_w < img_rect.w * 0.85 {
            let ratio = ((lh + 2.0 * pad) / orig_px.h.max(24.0)).sqrt();
            wrap_w = (wrap_w * ratio).min(img_rect.w * 0.90);
            layout.set_width((wrap_w * scale) as i32);
            (_, logical) = layout.extents();
            lw = f64::from(logical.width()) / scale;
            lh = f64::from(logical.height()) / scale;
        }
        let lx = f64::from(logical.x()) / scale;
        let ly = f64::from(logical.y()) / scale;
        let grown = expand_box_for_text(orig_px, lw, lh, pad, img_rect);
        let grew = (grown.x - orig_px.x).abs() > 2.0
            || (grown.y - orig_px.y).abs() > 2.0
            || (grown.w - orig_px.w).abs() > 2.0
            || (grown.h - orig_px.h).abs() > 2.0;

        if (decoded.mask.is_none() && decoded.patch.is_none()) || grew {
            let (r, g, bb, a) = match b.style.background_color {
                Some(c) => {
                    let (r, g, bb, a) = argb_to_rgba_f64(c);
                    (r, g, bb, a.max(0.88))
                }
                None => (1.0, 1.0, 1.0, 0.92),
            };
            rounded_rect(cr, grown, 6.0);
            cr.set_source_rgba(r, g, bb, a);
            let _ = cr.fill();
        }

        let (tr, tg, tb, ta) = match b.style.text_color {
            Some(c) => argb_to_rgba_f64(c),
            None if b.style.background_color.is_some_and(is_dark_color) => (0.96, 0.96, 0.96, 1.0),
            None => (0.067, 0.067, 0.067, 1.0), // #111111
        };
        cr.set_source_rgba(tr, tg, tb, ta);
        let tx = grown.x + (grown.w - lw) * 0.5 - lx;
        let ty = grown.y + (grown.h - lh) * 0.5 - ly;
        cr.move_to(tx, ty);
        pangocairo::functions::show_layout(cr, &layout);
        grown
    } else {
        orig_px
    };

    if show_borders && final_rect.w > 0.0 && final_rect.h > 0.0 {
        rounded_rect(cr, final_rect, 6.0);
        cr.set_source_rgba(0.494, 0.784, 0.890, 0.533); // #887EC8E3
        cr.set_line_width(1.5);
        let _ = cr.stroke();
    }

    final_rect
}

fn blob_to_cairo_surface(blob: &DecodedRgbaBlob) -> Option<cairo::ImageSurface> {
    let mut surf =
        cairo::ImageSurface::create(cairo::Format::ARgb32, blob.width, blob.height).ok()?;
    {
        let mut data = surf.data().ok()?;
        let len = data.len().min(blob.cairo_argb32.len());
        data[..len].copy_from_slice(&blob.cairo_argb32[..len]);
    }
    Some(surf)
}

fn rounded_rect(cr: &cairo::Context, r: ImgRect, radius: f64) {
    let rad = radius.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
    let (x, y, w, h) = (r.x, r.y, r.w, r.h);
    cr.new_sub_path();
    cr.arc(x + w - rad, y + rad, rad, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(
        x + w - rad,
        y + h - rad,
        rad,
        0.0,
        std::f64::consts::FRAC_PI_2,
    );
    cr.arc(
        x + rad,
        y + h - rad,
        rad,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
    );
    cr.arc(
        x + rad,
        y + rad,
        rad,
        std::f64::consts::PI,
        3.0 * std::f64::consts::FRAC_PI_2,
    );
    cr.close_path();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BoxTextStyle;

    fn dummy_box(id: &str, blob_bytes: usize) -> DecodedOverlayBox {
        let blob = (blob_bytes > 0).then(|| DecodedRgbaBlob {
            width: 1,
            height: 1,
            cairo_argb32: Arc::new(vec![0u8; blob_bytes]),
        });
        DecodedOverlayBox {
            overlay_box: OverlayBox {
                id: id.into(),
                rect: NormalizedRect {
                    left: 0.1,
                    top: 0.1,
                    right: 0.3,
                    bottom: 0.3,
                },
                original_text: "orig".into(),
                translated_text: Some("trans".into()),
                mask: None,
                patch: None,
                patch_rect: None,
                style: BoxTextStyle::default(),
            },
            mask: blob,
            patch: None,
        }
    }

    #[test]
    fn content_fit_rect_handles_contain_and_scale_down() {
        // Wide image in tall box (Contain): pillarboxed? No, letterboxed top/bottom.
        let r = content_fit_rect(1000.0, 1000.0, 1000.0, 500.0, false);
        assert!((r.x - 0.0).abs() < 1e-6);
        assert!((r.y - 250.0).abs() < 1e-6);
        assert!((r.w - 1000.0).abs() < 1e-6);
        assert!((r.h - 500.0).abs() < 1e-6);

        // Tall image in wide box (Contain): pillarboxed left/right.
        let r = content_fit_rect(1000.0, 1000.0, 500.0, 1000.0, false);
        assert!((r.x - 250.0).abs() < 1e-6);
        assert!((r.y - 0.0).abs() < 1e-6);
        assert!((r.w - 500.0).abs() < 1e-6);
        assert!((r.h - 1000.0).abs() < 1e-6);

        // Small image with ScaleDown stays 1:1 centered.
        let r = content_fit_rect(1000.0, 800.0, 400.0, 300.0, true);
        assert!((r.x - 300.0).abs() < 1e-6);
        assert!((r.y - 250.0).abs() < 1e-6);
        assert!((r.w - 400.0).abs() < 1e-6);
        assert!((r.h - 300.0).abs() < 1e-6);

        // Large image with ScaleDown scales down to fit.
        let r = content_fit_rect(500.0, 500.0, 1000.0, 500.0, true);
        assert!((r.w - 500.0).abs() < 1e-6);
        assert!((r.h - 250.0).abs() < 1e-6);
    }

    #[test]
    fn expand_box_grows_instead_of_shrinking_and_stays_in_bounds() {
        let bounds = ImgRect {
            x: 10.0,
            y: 20.0,
            w: 400.0,
            h: 600.0,
        };
        let orig = ImgRect {
            x: 180.0,
            y: 200.0,
            w: 40.0,
            h: 60.0,
        };
        let grown = expand_box_for_text(orig, 120.0, 80.0, 6.0, bounds);
        assert!(grown.w >= 132.0);
        assert!(grown.h >= 92.0);
        assert!(grown.w >= orig.w && grown.h >= orig.h);
        assert!(grown.x >= bounds.x && grown.y >= bounds.y);
        assert!(grown.x + grown.w <= bounds.x + bounds.w);
        assert!(grown.y + grown.h <= bounds.y + bounds.h);

        // Near bottom-right edge: shifts inward cleanly.
        let edge = ImgRect {
            x: 390.0,
            y: 600.0,
            w: 20.0,
            h: 20.0,
        };
        let clamped = expand_box_for_text(edge, 140.0, 90.0, 5.0, bounds);
        assert!(clamped.x + clamped.w <= bounds.x + bounds.w + 1e-6);
        assert!(clamped.y + clamped.h <= bounds.y + bounds.h + 1e-6);
        assert!(clamped.x >= bounds.x && clamped.y >= bounds.y);
    }

    #[test]
    fn hit_test_boxes_prefers_topmost() {
        let boxes = vec![
            HitBox {
                package_name: "p1".into(),
                box_index: 0,
                rect: ImgRect {
                    x: 10.0,
                    y: 10.0,
                    w: 100.0,
                    h: 100.0,
                },
            },
            HitBox {
                package_name: "p2".into(),
                box_index: 3,
                rect: ImgRect {
                    x: 40.0,
                    y: 40.0,
                    w: 50.0,
                    h: 50.0,
                },
            },
        ];
        assert_eq!(hit_test_boxes(&boxes, 50.0, 50.0), Some(("p2".into(), 3)));
        assert_eq!(hit_test_boxes(&boxes, 20.0, 20.0), Some(("p1".into(), 0)));
        assert_eq!(hit_test_boxes(&boxes, 5.0, 5.0), None);
    }

    #[test]
    fn lru_cache_evicts_by_count_and_bytes() {
        let mut by_count = OverlayLruCache::new(48, 48 * 1024 * 1024);
        for i in 0..55usize {
            by_count.insert(("pkg".into(), 1, i), vec![dummy_box("b", 16)]);
        }
        assert_eq!(by_count.len(), 48);
        assert!(by_count.get_cloned(&("pkg".into(), 1, 0)).is_none());
        assert!(by_count.get_cloned(&("pkg".into(), 1, 54)).is_some());

        let mut by_bytes = OverlayLruCache::new(48, 100);
        by_bytes.insert(("pkg".into(), 1, 0), vec![dummy_box("a", 60)]);
        by_bytes.insert(("pkg".into(), 1, 1), vec![dummy_box("b", 60)]);
        assert_eq!(by_bytes.len(), 1);
        assert_eq!(by_bytes.total_bytes(), 60);
        assert!(by_bytes.get_cloned(&("pkg".into(), 1, 0)).is_none());
        assert!(by_bytes.get_cloned(&("pkg".into(), 1, 1)).is_some());
    }

    #[test]
    fn color_helpers_and_premultiplied_conversion() {
        let (r, g, b, a) = argb_to_rgba_f64(0x80FF_8000u32 as i32);
        assert!((a - 128.0 / 255.0).abs() < 1e-3);
        assert!((r - 1.0).abs() < 1e-3);
        assert!((g - 128.0 / 255.0).abs() < 1e-3);
        assert!(b.abs() < 1e-3);

        assert!(is_dark_color(0xFF10_1010u32 as i32));
        assert!(!is_dark_color(0xFFFF_FFFFu32 as i32));

        let px = rgba_to_premultiplied_cairo_argb32(&[200, 100, 50, 128]);
        let val = u32::from_ne_bytes([px[0], px[1], px[2], px[3]]);
        assert_eq!((val >> 24) & 0xFF, 128);
        assert_eq!((val >> 16) & 0xFF, 100);
        assert_eq!((val >> 8) & 0xFF, 50);
        assert_eq!(val & 0xFF, 25);
    }

    #[test]
    fn synthetic_ids_and_chapter_number_parsing() {
        assert_eq!(synthetic_source_id("123456789"), 123_456_789);
        assert!(synthetic_source_id("local") >= 0);
        assert_eq!(synthetic_manga_id("abc"), synthetic_manga_id("abc"));
        assert_ne!(
            synthetic_chapter_id("m", "ch1"),
            synthetic_chapter_id("m", "ch2")
        );
        assert!((parse_chapter_number("Chapter 12.5 - Bonus") - 12.5).abs() < 1e-6);
        assert!((parse_chapter_number("Prologue") - (-1.0)).abs() < 1e-6);
    }

    #[test]
    fn failed_dot_hit_test() {
        let center = Some((100.0, 20.0));
        assert!(is_failed_dot_hit(center, 100.0, 20.0));
        assert!(is_failed_dot_hit(center, 108.0, 26.0));
        assert!(is_failed_dot_hit(center, 114.0, 20.0));
        assert!(!is_failed_dot_hit(center, 114.1, 20.0));
        assert!(!is_failed_dot_hit(center, 100.0, 40.0));
        assert!(!is_failed_dot_hit(None, 100.0, 20.0));
    }

    #[test]
    fn ordered_retranslate_indices_prioritizes_visible_and_dedups() {
        assert_eq!(
            ordered_retranslate_indices(6, &[2, 3]),
            vec![2, 3, 0, 1, 4, 5]
        );
        assert_eq!(
            ordered_retranslate_indices(4, &[3, 3, 9, 1]),
            vec![3, 1, 0, 2]
        );
        assert_eq!(ordered_retranslate_indices(0, &[0, 1]), Vec::<usize>::new());
        assert_eq!(ordered_retranslate_indices(3, &[]), vec![0, 1, 2]);
    }

    #[test]
    fn ordered_failed_retranslate_indices_prioritizes_visible_and_dedups() {
        assert_eq!(
            ordered_failed_retranslate_indices(&[5, 1, 3, 2], &[3, 3, 4, 2]),
            vec![3, 2, 1, 5]
        );
        assert_eq!(
            ordered_failed_retranslate_indices(&[4, 0, 2], &[]),
            vec![0, 2, 4]
        );
        assert_eq!(
            ordered_failed_retranslate_indices(&[], &[0, 1]),
            Vec::<usize>::new()
        );
        assert_eq!(
            ordered_failed_retranslate_indices(&[2, 2, 5], &[5]),
            vec![5, 2]
        );
    }

    #[test]
    fn page_status_needs_retry() {
        assert!(!PageStatus::Processing.needs_retry());
        assert!(!PageStatus::Done { partial: false }.needs_retry());
        assert!(PageStatus::Done { partial: true }.needs_retry());
        assert!(PageStatus::Failed.needs_retry());
    }

    #[test]
    fn decode_overlay_result_preserves_partial_flag() {
        let full = decode_overlay_result(r#"{"boxes":[]}"#, None).expect("decode full");
        assert!(!full.partial);
        assert!(full.boxes.is_empty());

        let partial =
            decode_overlay_result(r#"{"boxes":[],"partial":true}"#, None).expect("decode partial");
        assert!(partial.partial);
        assert!(partial.boxes.is_empty());
    }

    #[test]
    fn ordered_prefetch_indices_orders_visible_then_after_then_before() {
        let uncached: HashSet<usize> = [0, 1, 2, 4, 5, 6].into_iter().collect();
        assert_eq!(
            ordered_prefetch_indices(7, &[2, 3], &uncached),
            vec![2, 4, 5, 6, 0, 1]
        );
        let uncached_gap: HashSet<usize> = [0, 2, 4, 6].into_iter().collect();
        assert_eq!(
            ordered_prefetch_indices(7, &[1, 3], &uncached_gap),
            vec![4, 6, 0, 2]
        );
        assert_eq!(
            ordered_prefetch_indices(4, &[], &[1, 3].into_iter().collect()),
            vec![1, 3]
        );
    }

    #[test]
    fn is_prefetch_chapter_enabled_respects_default_and_override() {
        let mut payload = PluginSettingsPayload::default();
        assert!(!is_prefetch_chapter_enabled(&payload));

        payload.schema.items.push(SettingItem::Toggle {
            key: "prefetch_chapter".into(),
            title: "Translate whole chapter".into(),
            summary: None,
            default: true,
        });
        assert!(is_prefetch_chapter_enabled(&payload));

        payload.values.insert(
            "prefetch_chapter".into(),
            SettingValue::Bool { value: false },
        );
        assert!(!is_prefetch_chapter_enabled(&payload));

        payload.values.insert(
            "prefetch_chapter".into(),
            SettingValue::Bool { value: true },
        );
        assert!(is_prefetch_chapter_enabled(&payload));
    }

    #[test]
    fn fukidashi_settings_schema_json_enables_prefetch_chapter() {
        let json = r#"{
            "schema": {
                "items": [
                    { "type": "header", "title": "Server" },
                    { "type": "text", "key": "server_url", "title": "Server address", "summary": "Where your server runs" },
                    { "type": "choice", "key": "look", "title": "Look", "options": [{"value":"server","label":"Server typeset"}], "default": "server" },
                    { "type": "toggle", "key": "clean_patches", "title": "Use cleaned backgrounds", "default": true },
                    { "type": "toggle", "key": "prefetch_chapter", "title": "Prefetch whole chapter", "default": false }
                ]
            },
            "values": {
                "server_url": { "type": "str", "value": "http://localhost:8790" },
                "look": { "type": "str", "value": "server" },
                "prefetch_chapter": { "type": "bool", "value": true }
            }
        }"#;
        let payload: PluginSettingsPayload =
            serde_json::from_str(json).expect("deserialize fukidashi settings schema");
        assert!(is_prefetch_chapter_enabled(&payload));
    }

    #[test]
    fn should_retry_overlay_error_classifies_transient_vs_permanent() {
        assert!(should_retry_overlay_error(&anyhow::anyhow!(
            "request timed out"
        )));
        assert!(should_retry_overlay_error(&anyhow::anyhow!(
            "connection reset by peer"
        )));
        assert!(!should_retry_overlay_error(&anyhow::anyhow!(
            "Set the Fukidashi Server address in plugin settings"
        )));
        assert!(!should_retry_overlay_error(&anyhow::anyhow!(
            "plugin is not trusted"
        )));
        assert!(!should_retry_overlay_error(&anyhow::anyhow!(
            "plugin is not enabled"
        )));
        assert!(!should_retry_overlay_error(&anyhow::Error::new(
            PluginRpcError {
                code: PLUGIN_ERR_NOT_SUPPORTED,
                message: "unsupported".into(),
            }
        )));
        assert!(!should_retry_overlay_error(&anyhow::Error::new(
            PluginRpcError {
                code: PLUGIN_ERR_BAD_ARGS,
                message: "bad args".into(),
            }
        )));
        assert!(!should_retry_overlay_error(&anyhow::Error::new(
            PluginRpcError {
                code: PLUGIN_ERR_FORBIDDEN,
                message: "forbidden".into(),
            }
        )));
        assert!(should_retry_overlay_error(&anyhow::Error::new(
            PluginRpcError {
                code: crate::sidecar::PLUGIN_ERR_INTERNAL,
                message: "temporary failure".into(),
            }
        )));
    }
}
