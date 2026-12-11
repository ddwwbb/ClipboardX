//! Dual-bounded (entry count + decoded RGBA byte budget) UI-thread LRU image caches
//! separating list thumbnails (`thumb_ref`) from full-resolution main preview and sticker
//! bitmaps (`blob_ref`), with explicit GPU sprite atlas eviction.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use cbx_model::{ClipItemId, ClipKind, ClipRowMeta, ClipSummary};
use gpui_kit::{Image, ImageFormat};

use crate::runtime::AppRuntime;

pub(crate) const MAX_SHARED_IMAGE_CACHE: usize = 24;
/// Upper bound on decoded RGBA texture + encoded byte budget retained by the shared thumbnail LRU (`6 MiB`).
pub const MAX_SHARED_IMAGE_BYTES: usize = 6 * 1024 * 1024;
/// Strict entry cap for the dedicated full-resolution main preview image cache.
pub const MAX_FULL_IMAGE_CACHE: usize = 3;
/// Upper bound on decoded RGBA texture + encoded byte budget for full-resolution preview images (`24 MiB`).
pub const MAX_FULL_IMAGE_BYTES: usize = 24 * 1024 * 1024;

/// Reads width and height directly from a PNG IHDR chunk header with zero external dependencies.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[0..8] != PNG_SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w > 0 && h > 0).then_some((w, h))
}

/// Estimates total RAM + decoded RGBA GPU texture footprint in bytes for an image cache entry.
pub fn estimate_image_memory_bytes(bytes: &[u8], fallback_w: u32, fallback_h: u32) -> usize {
    let (w, h) = png_dimensions(bytes).unwrap_or((fallback_w, fallback_h));
    let decoded_rgba = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    decoded_rgba.saturating_add(bytes.len()).max(bytes.len())
}

/// Removes the decoded asset without requesting a decode for a cache miss. GPUI reaps
/// atlas tiles after their decoded image is dropped and no frame references them.
pub fn release_gpu_image(image: Arc<Image>, cx: &mut gpui_kit::App) {
    image.remove_asset(cx);
}

/// Cached GPUI image handle plus original pixel dimensions and estimated decoded byte footprint
/// shared across list thumbnails, right preview pane, and hover preview popups.
#[derive(Clone)]
pub struct CachedImageThumb {
    pub image: Arc<Image>,
    pub orig_w: u32,
    pub orig_h: u32,
    pub estimated_bytes: usize,
}

/// Dual-bounded (entry count + decoded byte budget) LRU cache returning evicted `Arc<Image>`
/// handles so the UI thread can release their decoded assets and unreferenced textures.
pub struct BoundedImageLruCache {
    entries: HashMap<ClipItemId, CachedImageThumb>,
    order: VecDeque<ClipItemId>,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl BoundedImageLruCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            total_bytes: 0,
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
        }
    }

    pub fn get(&mut self, id: ClipItemId) -> Option<CachedImageThumb> {
        let hit = self.entries.get(&id).cloned()?;
        if self.order.back().copied() != Some(id) {
            self.order.retain(|&x| x != id);
            self.order.push_back(id);
        }
        Some(hit)
    }

    /// Inserts `entry` and evicts least-recently-used entries until both count and byte budget
    /// constraints are satisfied. Oversized entries remain owned only by the requesting view.
    pub fn insert(&mut self, id: ClipItemId, entry: CachedImageThumb) -> Vec<Arc<Image>> {
        let incoming_bytes = entry.estimated_bytes;
        if incoming_bytes > self.max_bytes {
            return Vec::new();
        }

        let mut evicted = Vec::new();
        if let Some(prev) = self.entries.remove(&id) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.estimated_bytes);
            self.order.retain(|&x| x != id);
            if !Arc::ptr_eq(&prev.image, &entry.image) {
                evicted.push(prev.image);
            }
        }

        while !self.entries.is_empty()
            && (self.entries.len() >= self.max_entries
                || self.total_bytes.saturating_add(incoming_bytes) > self.max_bytes)
        {
            if let Some(old_id) = self.order.pop_front() {
                if let Some(old_entry) = self.entries.remove(&old_id) {
                    self.total_bytes = self.total_bytes.saturating_sub(old_entry.estimated_bytes);
                    evicted.push(old_entry.image);
                }
            } else {
                break;
            }
        }

        self.total_bytes = self.total_bytes.saturating_add(incoming_bytes);
        self.entries.insert(id, entry);
        self.order.push_back(id);
        evicted
    }

    pub fn drain(&mut self) -> Vec<Arc<Image>> {
        self.order.clear();
        self.order.shrink_to_fit();
        self.total_bytes = 0;
        let drained = self.entries.drain().map(|(_, entry)| entry.image).collect();
        self.entries.shrink_to_fit();
        drained
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

/// Resolves full-resolution image bytes for the main preview canvas, prioritizing `blob_ref`
/// and falling back to `thumb_ref` only when the full blob is absent or unreadable.
fn resolve_full_image_bytes(
    blob_ref: Option<&str>,
    thumb_ref: Option<&str>,
    mut load_blob: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    blob_ref
        .and_then(&mut load_blob)
        .or_else(|| thumb_ref.and_then(load_blob))
}

impl AppRuntime {
    /// Returns an already warmed image thumbnail from the shared UI-thread LRU cache.
    pub fn cached_image_thumb(&self, id: ClipItemId) -> Option<CachedImageThumb> {
        self.image_cache.borrow_mut().get(id)
    }

    /// Returns an already loaded full-resolution preview image from the dedicated preview LRU.
    pub fn cached_image_full(&self, id: ClipItemId) -> Option<CachedImageThumb> {
        self.full_image_cache.borrow_mut().get(id)
    }

    fn insert_image_cache(&self, id: ClipItemId, entry: CachedImageThumb) {
        let evicted = self.image_cache.borrow_mut().insert(id, entry);
        if !evicted.is_empty() {
            self.evicted_gpu_images.borrow_mut().extend(evicted);
        }
    }

    fn insert_full_image_cache(&self, id: ClipItemId, entry: CachedImageThumb) {
        let evicted = self.full_image_cache.borrow_mut().insert(id, entry);
        if !evicted.is_empty() {
            self.evicted_gpu_images.borrow_mut().extend(evicted);
        }
    }

    pub(crate) fn queue_preview_image_release(&self, image: Arc<Image>) {
        self.evicted_gpu_images.borrow_mut().push(image);
    }

    /// Takes handles evicted by the byte-bounded LRU for decoded-asset cleanup on the UI thread.
    pub fn take_evicted_gpu_images(&self) -> Vec<Arc<Image>> {
        let mut pending = self.evicted_gpu_images.borrow_mut();
        std::mem::take(&mut *pending)
    }

    /// Releases every LRU-evicted image from GPUI's GPU sprite atlas and asset cache.
    pub fn flush_evicted_gpu_images(&self, cx: &mut gpui_kit::App) {
        for image in self.take_evicted_gpu_images() {
            release_gpu_image(image, cx);
        }
    }

    /// Evicts all cached full-resolution preview handles (e.g. when hiding the panel or entering
    /// standby) so large decoded bitmaps never stay resident in RAM/VRAM.
    pub fn drain_full_image_cache(&self) -> Vec<Arc<Image>> {
        self.full_image_cache.borrow_mut().drain()
    }

    /// Evicts all cached thumbnail and full-preview handles (plus any pending evicted handles)
    /// during idle standby and shrinks backing storage.
    pub fn drain_image_cache(&self) -> Vec<Arc<Image>> {
        let mut drained = self.image_cache.borrow_mut().drain();
        drained.extend(self.full_image_cache.borrow_mut().drain());
        let mut pending = self.evicted_gpu_images.borrow_mut();
        drained.append(&mut pending);
        pending.shrink_to_fit();
        drained
    }

    /// Loads and caches an image clip's thumbnail handle from a hot [`ClipRowMeta`] projection.
    pub fn warm_image_thumb_from_row(&self, row: &ClipRowMeta) -> Option<CachedImageThumb> {
        self.warm_image_thumb_from_summary(row)
    }

    /// Loads and caches an image clip's thumbnail/blob handle from a summary row so list icons,
    /// right preview pane, and hover popups reuse the exact same decoded GPUI `Arc<Image>`.
    pub fn warm_image_thumb_from_summary(&self, summary: &ClipSummary) -> Option<CachedImageThumb> {
        if summary.kind != ClipKind::Image {
            return None;
        }
        if let Some(hit) = self.cached_image_thumb(summary.id) {
            return Some(hit);
        }
        let meta: serde_json::Value = serde_json::from_str(&summary.meta_json).unwrap_or_default();
        let orig_w = meta["width"].as_u64().unwrap_or(0) as u32;
        let orig_h = meta["height"].as_u64().unwrap_or(0) as u32;

        let bytes = self
            .engine
            .load_blob_png(summary.thumb_ref.as_deref()?)
            .ok()?;
        let (thumb_w, thumb_h) = png_dimensions(&bytes)?;
        let estimated_bytes = estimate_image_memory_bytes(&bytes, thumb_w, thumb_h);
        if estimated_bytes > MAX_SHARED_IMAGE_BYTES {
            return None;
        }
        let entry = CachedImageThumb {
            image: Arc::new(Image::from_bytes(ImageFormat::Png, bytes)),
            orig_w,
            orig_h,
            estimated_bytes,
        };
        self.insert_image_cache(summary.id, entry.clone());
        Some(entry)
    }

    /// Resolves a cached or freshly decrypted `CachedImageThumb` by `ClipItemId`.
    pub fn get_or_load_image_thumb(&self, id: ClipItemId) -> Option<CachedImageThumb> {
        if let Some(hit) = self.cached_image_thumb(id) {
            return Some(hit);
        }
        let item = self.engine.load_cold_clip(id).ok()?;
        self.warm_image_thumb_from_summary(&item.summary)
    }

    /// Resolves a cached or freshly decrypted full-resolution `CachedImageThumb` for the main
    /// preview canvas and desktop stickers, preferring the original encrypted `blob_ref` payload
    /// and falling back to `thumb_ref` only when the full blob is unavailable.
    pub fn get_or_load_image_full(&self, id: ClipItemId) -> Option<CachedImageThumb> {
        if let Some(hit) = self.cached_image_full(id) {
            return Some(hit);
        }
        let item = self.engine.load_cold_clip(id).ok()?;
        if item.summary.kind != ClipKind::Image {
            return None;
        }
        let meta: serde_json::Value =
            serde_json::from_str(&item.summary.meta_json).unwrap_or_default();
        let mut orig_w = meta["width"].as_u64().unwrap_or(0) as u32;
        let mut orig_h = meta["height"].as_u64().unwrap_or(0) as u32;

        let bytes = resolve_full_image_bytes(
            item.blob_ref.as_deref(),
            item.summary.thumb_ref.as_deref(),
            |hash| self.engine.load_blob_png(hash).ok(),
        )?;
        if (orig_w == 0 || orig_h == 0)
            && let Some((pw, ph)) = png_dimensions(&bytes)
        {
            orig_w = pw;
            orig_h = ph;
        }
        let estimated_bytes = estimate_image_memory_bytes(&bytes, orig_w, orig_h);
        let entry = CachedImageThumb {
            image: Arc::new(Image::from_bytes(ImageFormat::Png, bytes)),
            orig_w,
            orig_h,
            estimated_bytes,
        };
        self.insert_full_image_cache(id, entry.clone());
        Some(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        App, Context, ImageSource, ParentElement, Render, Styled, TestAppContext, Window, div, img,
    };

    struct ImageView(Option<Arc<Image>>);

    impl Render for ImageView {
        fn render(
            &mut self,
            _: &mut Window,
            _: &mut Context<'_, Self>,
        ) -> impl gpui_kit::IntoElement {
            let mut view = div().size_full();
            if let Some(image) = &self.0 {
                view = view.child(img(ImageSource::Image(Arc::clone(image))).size_full());
            }
            view
        }
    }

    #[gpui_kit::test]
    fn releasing_decoded_image_reaps_its_inactive_texture(cx: &mut TestAppContext) {
        let image = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../../assets/brand/tray_icon_64.png").to_vec(),
        ));
        let (view, cx) = cx.add_window_view(|_, _| ImageView(Some(image.clone())));
        cx.run_until_parked();
        let image_id = cx.update(|window, cx: &mut App| {
            window.draw(cx).clear(cx);
            let rendered = image
                .clone()
                .get_render_image(window, cx)
                .expect("decoded image");
            assert!(window.has_image_atlas_entry(&rendered));
            rendered.id
        });

        view.update(cx, |view, cx| {
            release_gpu_image(view.0.take().expect("shown image"), cx);
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(!cx.update(|window, cx| {
            image.is_asset_cached(cx) || window.has_image_frame_atlas_entry(image_id, 0)
        }));
    }

    fn dummy_thumb(estimated_bytes: usize) -> CachedImageThumb {
        CachedImageThumb {
            image: Arc::new(Image::from_bytes(ImageFormat::Png, vec![0_u8; 8])),
            orig_w: 100,
            orig_h: 100,
            estimated_bytes,
        }
    }

    #[test]
    fn bounded_image_lru_enforces_byte_budget_and_returns_evicted_handles() {
        let mut cache = BoundedImageLruCache::new(24, 16 * 1024 * 1024);
        let t1 = dummy_thumb(6 * 1024 * 1024);
        let t2 = dummy_thumb(6 * 1024 * 1024);
        let t3 = dummy_thumb(6 * 1024 * 1024);

        let img2 = Arc::clone(&t2.image);

        assert!(cache.insert(ClipItemId(1), t1).is_empty());
        assert!(cache.insert(ClipItemId(2), t2).is_empty());
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 12 * 1024 * 1024);

        assert!(cache.get(ClipItemId(1)).is_some());

        let evicted = cache.insert(ClipItemId(3), t3);
        assert_eq!(evicted.len(), 1);
        assert!(Arc::ptr_eq(&evicted[0], &img2));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 12 * 1024 * 1024);

        let huge = dummy_thumb(20 * 1024 * 1024);
        assert!(cache.insert(ClipItemId(4), huge).is_empty());
        assert!(cache.get(ClipItemId(4)).is_none());
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 12 * 1024 * 1024);

        let drained = cache.drain();
        assert_eq!(drained.len(), 2);
        assert!(cache.is_empty());
        assert_eq!(cache.total_bytes(), 0);
    }

    #[test]
    fn bounded_image_lru_enforces_entry_count_cap() {
        let mut cache = BoundedImageLruCache::new(3, MAX_SHARED_IMAGE_BYTES);
        for i in 1..=5 {
            let evicted = cache.insert(ClipItemId(i), dummy_thumb(1024));
            if i <= 3 {
                assert!(evicted.is_empty());
            } else {
                assert_eq!(evicted.len(), 1);
            }
        }
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.total_bytes(), 3072);
    }

    #[test]
    fn png_header_dimension_parser_computes_decoded_rgba_budget() {
        let mut header = Vec::from(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR"[..]);
        header.extend_from_slice(&400_u32.to_be_bytes());
        header.extend_from_slice(&300_u32.to_be_bytes());
        assert_eq!(png_dimensions(&header), Some((400, 300)));
        assert_eq!(
            estimate_image_memory_bytes(&header, 1920, 1080),
            400 * 300 * 4 + header.len()
        );
        assert_eq!(estimate_image_memory_bytes(b"raw", 10, 20), 10 * 20 * 4 + 3);
    }

    #[test]
    fn resolve_full_image_bytes_prefers_blob_ref_and_falls_back_to_thumb_ref() {
        let mut requested = Vec::new();
        let bytes = resolve_full_image_bytes(Some("full_hash"), Some("thumb_hash"), |hash| {
            requested.push(hash.to_owned());
            match hash {
                "full_hash" => Some(b"FULL-PNG".to_vec()),
                "thumb_hash" => Some(b"THUMB-PNG".to_vec()),
                _ => None,
            }
        });
        assert_eq!(bytes.as_deref(), Some(b"FULL-PNG".as_slice()));
        assert_eq!(requested, vec!["full_hash".to_owned()]);

        let mut fallback_requested = Vec::new();
        let fallback = resolve_full_image_bytes(Some("missing_full"), Some("thumb_hash"), |hash| {
            fallback_requested.push(hash.to_owned());
            (hash == "thumb_hash").then(|| b"THUMB-PNG".to_vec())
        });
        assert_eq!(fallback.as_deref(), Some(b"THUMB-PNG".as_slice()));
        assert_eq!(
            fallback_requested,
            vec!["missing_full".to_owned(), "thumb_hash".to_owned()]
        );

        let thumb_only = resolve_full_image_bytes(None, Some("thumb_hash"), |hash| {
            (hash == "thumb_hash").then(|| b"THUMB-ONLY".to_vec())
        });
        assert_eq!(thumb_only.as_deref(), Some(b"THUMB-ONLY".as_slice()));
    }

    #[test]
    fn full_image_cache_enforces_strict_entry_and_byte_budget() {
        let mut cache = BoundedImageLruCache::new(MAX_FULL_IMAGE_CACHE, MAX_FULL_IMAGE_BYTES);
        assert!(
            cache
                .insert(ClipItemId(1), dummy_thumb(7 * 1024 * 1024))
                .is_empty()
        );
        assert!(
            cache
                .insert(ClipItemId(2), dummy_thumb(7 * 1024 * 1024))
                .is_empty()
        );
        assert!(
            cache
                .insert(ClipItemId(3), dummy_thumb(7 * 1024 * 1024))
                .is_empty()
        );
        assert_eq!(cache.len(), MAX_FULL_IMAGE_CACHE);

        let evicted = cache.insert(ClipItemId(4), dummy_thumb(7 * 1024 * 1024));
        assert_eq!(evicted.len(), 1);
        assert_eq!(cache.len(), MAX_FULL_IMAGE_CACHE);

        let evicted_for_4k = cache.insert(ClipItemId(5), dummy_thumb(32 * 1024 * 1024));
        assert!(evicted_for_4k.is_empty());
        assert_eq!(cache.len(), MAX_FULL_IMAGE_CACHE);
        assert!(cache.get(ClipItemId(5)).is_none());

        assert_eq!(cache.drain().len(), MAX_FULL_IMAGE_CACHE);
        assert!(cache.is_empty());
        assert_eq!(cache.total_bytes(), 0);
    }
}
