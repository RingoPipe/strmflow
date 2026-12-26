use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ExtendedColorType, ImageEncoder, ImageReader, Limits};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;
use tokio::sync::Semaphore;

pub const DEFAULT_POSTER_THUMB_WIDTH: u32 = 400;
pub const MIN_POSTER_THUMB_WIDTH: u32 = 120;
pub const MAX_POSTER_THUMB_WIDTH: u32 = 1200;

const POSTER_THUMB_JPEG_QUALITY: u8 = 88;
const MAX_POSTER_DECODE_DIM: u32 = 8192;
const MAX_POSTER_DECODE_PIXELS: u64 = 16 * 1024 * 1024;
const MAX_POSTER_DECODE_ALLOC: u64 = 64 * 1024 * 1024;
const THUMB_CACHE_MAX_ENTRIES: usize = 512;
const THUMB_CACHE_MAX_BYTES: usize = 24 * 1024 * 1024;
const THUMB_CACHE_MAX_SINGLE_ENTRY_BYTES: usize = 4 * 1024 * 1024;
const MAX_CONCURRENT_RESIZES: usize = 4;

static POSTER_RESIZE_SEM: LazyLock<Semaphore> =
    LazyLock::new(|| Semaphore::new(MAX_CONCURRENT_RESIZES));

struct CachedPosterThumb {
    bytes: Vec<u8>,
    mime: &'static str,
    last_access: u64,
}

pub(super) struct PosterThumbCache {
    entries: HashMap<String, CachedPosterThumb>,
    total_bytes: usize,
    seq: u64,
    max_entries: usize,
    max_bytes: usize,
    max_single_entry_bytes: usize,
}

impl PosterThumbCache {
    fn new() -> Self {
        Self::with_limits(
            THUMB_CACHE_MAX_ENTRIES,
            THUMB_CACHE_MAX_BYTES,
            THUMB_CACHE_MAX_SINGLE_ENTRY_BYTES,
        )
    }

    pub(super) fn with_limits(
        max_entries: usize,
        max_bytes: usize,
        max_single_entry_bytes: usize,
    ) -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            seq: 0,
            max_entries,
            max_bytes,
            max_single_entry_bytes,
        }
    }

    pub(super) fn get(&mut self, key: &str) -> Option<(Vec<u8>, &'static str)> {
        let entry = self.entries.get_mut(key)?;
        self.seq = self.seq.wrapping_add(1);
        entry.last_access = self.seq;
        Some((entry.bytes.clone(), entry.mime))
    }

    pub(super) fn insert_slice(&mut self, key: String, bytes: &[u8], mime: &'static str) {
        let len = bytes.len();
        if len == 0
            || self.max_entries == 0
            || len > self.max_single_entry_bytes
            || len > self.max_bytes
        {
            return;
        }
        if let Some(prev) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.bytes.len());
        }
        while self.entries.len() >= self.max_entries
            || self.total_bytes.saturating_add(len) > self.max_bytes
        {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_access)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes.len());
            }
        }
        self.seq = self.seq.wrapping_add(1);
        self.total_bytes = self.total_bytes.saturating_add(len);
        self.entries.insert(
            key,
            CachedPosterThumb {
                bytes: bytes.to_vec(),
                mime,
                last_access: self.seq,
            },
        );
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(super) fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
        self.seq = 0;
    }
}

static POSTER_THUMB_CACHE: LazyLock<Mutex<PosterThumbCache>> =
    LazyLock::new(|| Mutex::new(PosterThumbCache::new()));

/// Normalizes an optional `?w=` query value into a bounded thumbnail width.
/// - `None` defaults to `DEFAULT_POSTER_THUMB_WIDTH` (`400px`) for crisp 2x wall cards.
/// - `Some(0)` explicitly opts out of resizing and returns the original bytes.
/// - `Some(w)` clamps to `MIN_POSTER_THUMB_WIDTH..=MAX_POSTER_THUMB_WIDTH`.
pub fn normalize_poster_target_width(requested: Option<u32>) -> Option<u32> {
    match requested {
        None => Some(DEFAULT_POSTER_THUMB_WIDTH),
        Some(0) => None,
        Some(w) => Some(w.clamp(MIN_POSTER_THUMB_WIDTH, MAX_POSTER_THUMB_WIDTH)),
    }
}

pub(super) fn build_local_thumb_cache_key(
    canon_path: &Path,
    meta: &std::fs::Metadata,
    target_width: u32,
) -> String {
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "local:{}:{}:{}:{}",
        canon_path.display(),
        mtime_nanos,
        meta.len(),
        target_width
    )
}

pub(super) fn build_remote_thumb_cache_key(raw: &[u8], target_width: u32) -> String {
    let digest = Sha256::digest(raw);
    format!("remote:{:x}:{}", digest, target_width)
}

pub(super) fn get_cached_poster_thumb(key: &str) -> Option<(Vec<u8>, &'static str)> {
    POSTER_THUMB_CACHE.lock().get(key)
}

#[cfg(test)]
pub(super) fn clear_poster_thumb_cache() {
    POSTER_THUMB_CACHE.lock().clear();
}

fn poster_decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_POSTER_DECODE_DIM);
    limits.max_image_height = Some(MAX_POSTER_DECODE_DIM);
    limits.max_alloc = Some(MAX_POSTER_DECODE_ALLOC);
    limits
}

fn dimensions_within_resize_bounds(width: u32, height: u32, target_width: u32) -> bool {
    width > 0
        && height > 0
        && width > target_width
        && width <= MAX_POSTER_DECODE_DIM
        && height <= MAX_POSTER_DECODE_DIM
        && u64::from(width).saturating_mul(u64::from(height)) <= MAX_POSTER_DECODE_PIXELS
}

/// Downscales `raw` image bytes to `target_width` using CatmullRom anti-aliased resampling.
/// Returns `None` if the image is already <= `target_width`, exceeds decode safety limits,
/// or cannot be decoded/encoded (callers gracefully fall back to the original raw bytes).
pub(super) fn resize_poster_bytes(
    raw: &[u8],
    target_width: u32,
) -> Option<(Vec<u8>, &'static str)> {
    if raw.is_empty() || target_width == 0 {
        return None;
    }

    // Parse dimensions from header first so small or oversized covers skip pixel decoding.
    let mut header_reader = ImageReader::new(Cursor::new(raw))
        .with_guessed_format()
        .ok()?;
    let format = header_reader.format()?;
    header_reader.limits(poster_decode_limits());
    let (src_w, src_h) = header_reader.into_dimensions().ok()?;
    if !dimensions_within_resize_bounds(src_w, src_h, target_width) {
        return None;
    }

    let mut reader = ImageReader::with_format(Cursor::new(raw), format);
    reader.limits(poster_decode_limits());

    let img = reader.decode().ok()?;
    let (dec_w, dec_h) = (img.width(), img.height());
    if !dimensions_within_resize_bounds(dec_w, dec_h, target_width) {
        return None;
    }
    let target_h = ((u64::from(dec_h) * u64::from(target_width) + u64::from(dec_w) / 2)
        / u64::from(dec_w))
    .max(1) as u32;
    let resized = img.resize_exact(target_width, target_h, FilterType::CatmullRom);

    let mut out = Vec::new();
    if resized.color().has_alpha() {
        let rgba = resized.to_rgba8();
        PngEncoder::new(&mut out)
            .write_image(
                rgba.as_raw(),
                rgba.width(),
                rgba.height(),
                ExtendedColorType::Rgba8,
            )
            .ok()?;
        if out.is_empty() {
            return None;
        }
        return Some((out, "image/png"));
    }

    let rgb = resized.to_rgb8();
    JpegEncoder::new_with_quality(&mut out, POSTER_THUMB_JPEG_QUALITY)
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ExtendedColorType::Rgb8,
        )
        .ok()?;
    if out.is_empty() {
        return None;
    }
    Some((out, "image/jpeg"))
}

pub(super) async fn thumbnail_poster_with_cache(
    raw: Vec<u8>,
    mime: &'static str,
    cache_key: String,
    target_width: u32,
) -> (Vec<u8>, &'static str) {
    if let Some(hit) = get_cached_poster_thumb(&cache_key) {
        return hit;
    }

    // Bound concurrent CPU-intensive resizes when a large poster wall loads cold.
    let _permit = POSTER_RESIZE_SEM.acquire().await;
    if let Some(hit) = get_cached_poster_thumb(&cache_key) {
        return hit;
    }

    let result =
        tokio::task::spawn_blocking(move || match resize_poster_bytes(&raw, target_width) {
            Some(resized) => resized,
            None => (raw, mime),
        })
        .await
        .unwrap_or_else(|_| (Vec::new(), mime));

    POSTER_THUMB_CACHE
        .lock()
        .insert_slice(cache_key, &result.0, result.1);
    result
}

pub(super) async fn thumbnail_remote_poster_with_cache(
    raw: Vec<u8>,
    mime: &'static str,
    target_width: u32,
) -> (Vec<u8>, &'static str) {
    let (raw, cache_key) = match tokio::task::spawn_blocking(move || {
        let key = build_remote_thumb_cache_key(&raw, target_width);
        (raw, key)
    })
    .await
    {
        Ok(pair) => pair,
        Err(_) => return (Vec::new(), mime),
    };
    thumbnail_poster_with_cache(raw, mime, cache_key, target_width).await
}
