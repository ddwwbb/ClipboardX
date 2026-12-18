//! Snapshot list synchronization, thumbnail warming,
//! two-tier standby cache reclamation, hover-preview resolution, active entry loading,
//! and transient feedback for [`HistoryPanel`].

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cbx_engine::{ViewFilterState, parse_data_image_uri};
use cbx_model::{ClipItemId, ClipKind, FilterTab, SmartSubtype};
use cbx_ui_primitives::sync_readonly_textarea;
use gpui_kit::{Context, Image, ImageFormat, Window, px};

use crate::history::preview::{PreparedPreview, decode_base64_bytes};
use crate::history::undo::UNDO_TTL;
use crate::image_registry::{MAX_FULL_IMAGE_BYTES, estimate_image_memory_bytes, png_dimensions};

use super::{
    HistoryPanel, HoverPreviewContent, HoverPreviewRequest, HoverPreviewTarget,
    INITIAL_FETCH_LIMIT, MAX_FETCH_LIMIT, PanelRequest, RowEntry, SLIM_LIST_TOP_LOGICAL_Y,
    SharedClipRow, ToastBanner, WARM_THUMB_BATCH,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PreviewImageRequest {
    id: ClipItemId,
    blob_ref: String,
    actual_size: bool,
    budget: usize,
}

// Explicit 1:1 view admits one large bitmap without keeping it in the reusable cache.
const MAX_ACTIVE_ORIGINAL_BYTES: usize = 128 * 1024 * 1024;

impl PreviewImageRequest {
    fn for_item(item: &cbx_model::ClipItem, dims: (u64, u64), actual_size: bool) -> Option<Self> {
        if item.summary.kind != ClipKind::Image {
            return None;
        }
        let budget = preview_image_budget(dims, actual_size)?;
        Some(Self {
            id: item.summary.id,
            blob_ref: item.blob_ref.clone()?,
            actual_size,
            budget,
        })
    }
}

fn preview_image_budget((width, height): (u64, u64), actual_size: bool) -> Option<usize> {
    let budget = if actual_size {
        MAX_ACTIVE_ORIGINAL_BYTES
    } else {
        MAX_FULL_IMAGE_BYTES
    };
    let pixels = width.checked_mul(height)?;
    ((pixels != 0 || actual_size) && pixels.saturating_mul(4) < budget as u64).then_some(budget)
}

/// Resolves the active row index after a list refresh while locking onto `anchored_clip_id`
/// whenever present (so `move_to_top_on_use` or background reorders never silently shift focus
/// onto an unrelated entry).
pub(crate) fn resolve_anchored_active_index(
    rows: &[RowEntry],
    prev_index: Option<usize>,
    anchored_clip_id: Option<ClipItemId>,
) -> Option<usize> {
    if rows.is_empty() {
        return None;
    }
    if let Some(target_id) = anchored_clip_id
        && let Some(pos) = rows
            .iter()
            .position(|row| matches!(row, RowEntry::Clip(summary) if summary.id == target_id))
    {
        return Some(pos);
    }
    match prev_index {
        None => Some(0),
        Some(idx) if idx >= rows.len() => Some(rows.len() - 1),
        Some(idx) => Some(idx),
    }
}

fn preview_summary_matches(
    current: &cbx_model::ClipSummary,
    next: &cbx_model::ClipSummary,
) -> bool {
    current.id == next.id
        && current.updated_at_ms == next.updated_at_ms
        && current.is_pinned == next.is_pinned
        && current.pin_order == next.pin_order
        && current.group_id == next.group_id
        && current.alias == next.alias
        && current.ocr_text == next.ocr_text
        && current.derived_text == next.derived_text
        && current.tags == next.tags
}

pub(crate) fn load_data_uri_image(raw: &str) -> Option<Arc<Image>> {
    let (mime_sub, b64) = parse_data_image_uri(raw)?;
    let bytes = decode_base64_bytes(b64)?;
    let fmt = match mime_sub {
        "png" => ImageFormat::Png,
        "jpeg" | "jpg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::Webp,
        "gif" => ImageFormat::Gif,
        _ => return None,
    };
    Some(Arc::new(Image::from_bytes(fmt, bytes)))
}

impl HistoryPanel {
    /// Shows a standard transient toast message (`2.8s`).
    pub(super) fn show_toast(&mut self, msg: String, cx: &mut Context<'_, Self>) {
        let now = Instant::now();
        self.toast_banner = Some(ToastBanner {
            message: msg,
            shown_at: now,
            undoable: false,
        });
        self.toast_clear_task = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2850))
                .await;
            let _ = weak.update(cx, |panel, cx| {
                if panel.toast_banner.as_ref().is_some_and(|b| {
                    !b.undoable && b.shown_at.elapsed() >= Duration::from_millis(2750)
                }) {
                    panel.toast_banner = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// Shows a compact deletion Undo capsule (`4.0s` visual display while `Ctrl+Z` remains valid for `UNDO_TTL = 30s`).
    pub(super) fn show_undo_toast(&mut self, msg: String, cx: &mut Context<'_, Self>) {
        let now = Instant::now();
        self.toast_banner = Some(ToastBanner {
            message: msg,
            shown_at: now,
            undoable: true,
        });
        self.toast_clear_task = Some(cx.spawn(async move |weak, cx| {
            let visual_ttl = Duration::from_millis(4000);
            cx.background_executor().timer(visual_ttl).await;
            let _ = weak.update(cx, |panel, cx| {
                if panel.toast_banner.as_ref().is_some_and(|b| {
                    b.undoable && b.shown_at.elapsed() >= Duration::from_millis(3900)
                }) {
                    panel.toast_banner = None;
                    cx.notify();
                }
            });
            cx.background_executor()
                .timer(UNDO_TTL.saturating_sub(visual_ttl))
                .await;
            let _ = weak.update(cx, |panel, _| {
                panel.undo_stack.prune_expired_at(Instant::now());
            });
        }));
        cx.notify();
    }

    /// Pulls any queued transient Toast notification from `AppRuntime` and schedules auto-dismissal.
    pub fn sync_pending_toast(&mut self, cx: &mut Context<'_, Self>) {
        let Some(msg) = self.runtime.take_pending_toast() else {
            return;
        };
        self.show_toast(msg, cx);
    }

    /// Reloads visible rows from `CoreEngineActor` snapshots without moving the scroll viewport.
    pub fn refresh_items(&mut self, cx: &mut Context<'_, Self>) {
        self.refresh_items_with_scroll(cx, false);
    }

    pub(super) fn refresh_items_with_scroll(
        &mut self,
        cx: &mut Context<'_, Self>,
        reset_scroll: bool,
    ) {
        let prev_scroll = self.list_state.logical_scroll_top();
        let anchored_clip_id = if reset_scroll {
            None
        } else {
            self.active_index
                .and_then(|idx| self.rows.get(idx))
                .map(|RowEntry::Clip(summary)| summary.id)
        };
        let cfg = self.runtime.snapshot_config();
        let tab = self.active_tab;
        let query = self.search_query.clone();
        let group = self.active_group;

        self.pointer_hovered_index = None;
        if reset_scroll {
            self.disarm_hover_selection();
        }

        let snapshot = self
            .runtime
            .engine
            .set_filter_and_snapshot(ViewFilterState {
                active_tab: tab,
                active_group_id: group,
                search_query: query.clone(),
                active_app: self.runtime.last_foreground_app_name(),
                limit: self.fetch_limit,
            });
        let snap = snapshot.unwrap_or_else(|err| {
            tracing::warn!(error = %err, "history filter failed");
            self.show_toast(crate::t!("search.load_failed").into_owned(), cx);
            Arc::new(cbx_engine::RenderSnapshot::empty())
        });
        self.rows_revision = snap.revision;
        self.groups = snap.groups.to_vec();
        self.total_count = snap.total_clip_count;
        self.rows = Rc::from(
            (0..snap.clips.len())
                .map(|index| {
                    RowEntry::Clip(SharedClipRow {
                        rows: Arc::clone(&snap.clips),
                        index,
                    })
                })
                .collect::<Vec<_>>(),
        );
        self.multi_selection.retain_in_rows(&self.rows);
        let row_stride = self.current_list_row_stride(&cfg);
        self.list_state
            .reset_with_uniform_height(self.rows.len(), px(row_stride));
        if !reset_scroll
            && !self.rows.is_empty()
            && (prev_scroll.item_ix > 0 || f32::from(prev_scroll.offset_in_item) > 0.5)
        {
            let mut clamped_scroll = prev_scroll;
            clamped_scroll.item_ix = clamped_scroll.item_ix.min(self.rows.len() - 1);
            self.list_state.scroll_to(clamped_scroll);
        }
        self.warm_visible_thumbnails();

        if self.rows.is_empty() {
            self.active_index = None;
            self.pointer_hovered_index = None;
            self.context_menu = None;
            self.selected_item = None;
            self.prepared_preview = None;
            self.preview_image_request = None;
            if let Some((_, image)) = self.cached_image.take() {
                self.runtime.queue_preview_image_release(image);
            }
            if self.is_slim {
                (self.on_request)(PanelRequest::HoverPreview(None));
            }
        } else {
            if let Some(menu) = &self.context_menu
                && menu.row_index >= self.rows.len()
            {
                self.context_menu = None;
            }
            self.active_index =
                resolve_anchored_active_index(&self.rows, self.active_index, anchored_clip_id);
            if !self.is_slim || self.is_lan_drop_open() {
                self.load_preview_entry();
            }
        }
        cx.notify();
    }

    pub(super) fn maybe_load_more(&mut self, cx: &mut Context<'_, Self>) -> bool {
        if self.rows.len() >= self.fetch_limit
            && (self.rows.len() as u64) < self.total_count
            && self.fetch_limit < MAX_FETCH_LIMIT
        {
            self.fetch_limit = (self.fetch_limit + INITIAL_FETCH_LIMIT).min(MAX_FETCH_LIMIT);
            self.refresh_items_with_scroll(cx, false);
            true
        } else {
            false
        }
    }

    pub(super) fn switch_filter_tab(&mut self, tab: FilterTab, cx: &mut Context<'_, Self>) {
        if self.active_tab == tab || !FilterTab::ALL_FULL.contains(&tab) {
            return;
        }
        self.active_tab = tab;
        self.retarget_tab_spring(tab);
        self.fetch_limit = INITIAL_FETCH_LIMIT;
        self.alias_editing_id = None;
        self.group_editing_id = None;
        self.confirm_clear_open = false;
        self.scoped_clear_ids = None;
        self.batch_group_modal_open = false;
        let _ = self.stop_lan_drop_server();
        self.context_menu = None;
        self.active_index = None;
        self.pointer_hovered_index = None;
        self.multi_selection.clear();
        (self.on_request)(PanelRequest::HoverPreview(None));
        self.refresh_items_with_scroll(cx, true);
    }

    fn warm_visible_thumbnails(&self) {
        for summary in self
            .rows
            .iter()
            .take(self.fetch_limit.min(16))
            .filter_map(|row| match row {
                RowEntry::Clip(summary)
                    if summary.kind == ClipKind::Image && summary.thumb_ref.is_some() =>
                {
                    Some(summary)
                }
                _ => None,
            })
            .take(WARM_THUMB_BATCH)
        {
            let _ = self.runtime.warm_image_thumb_from_row(summary);
        }
    }

    /// Releases the currently displayed full-resolution preview image handle, clears multi-selection,
    /// when hiding the panel or collapsing to the mini-capsule.
    pub fn release_full_preview_image(&mut self) -> Option<Arc<Image>> {
        let _ = self.stop_lan_drop_server();
        self.batch_manage_mode = false;
        self.batch_group_modal_open = false;
        self.scoped_clear_ids = None;
        self.multi_selection.clear();
        self.preview_image_request = None;
        self.cached_image.take().map(|(_, img)| img)
    }

    /// Light standby (`10s`) reclamation: drops `item_cache` parsed previews, active preview
    /// state, full-resolution preview image, revealed secrets, and text buffers while preserving
    /// lightweight list thumbnails for instant re-open within the `10s..60s` window.
    pub fn reclaim_light_idle_caches(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<Arc<Image>> {
        self.item_cache.clear();
        self.item_cache.shrink_to_fit();
        self.preview_image_request = None;
        self.prepared_preview = None;
        self.selected_item = None;
        self.row_icon_drag = None;
        self.revealed_sensitive_id = None;
        let _ = self.stop_lan_drop_server();
        self.batch_manage_mode = false;
        self.batch_group_modal_open = false;
        self.scoped_clear_ids = None;
        self.multi_selection.clear();
        self.undo_stack.prune_expired_at(Instant::now());
        sync_readonly_textarea(&self.preview_textarea, "", window, cx);
        if self.content_editing_id.is_none() {
            sync_readonly_textarea(&self.content_input, "", window, cx);
        }
        self.cached_image.take().map(|(_, img)| img)
    }

    /// Deep standby (`60s`) reclamation: runs light cleanup and also releases any retained
    /// `Arc<Image>` preview handle so the shell can drop its GPU sprite atlas texture explicitly.
    pub fn reclaim_deep_idle_caches(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<Arc<Image>> {
        let light_img = self.reclaim_light_idle_caches(window, cx);
        self.cached_image.take().map(|(_, img)| img).or(light_img)
    }

    fn active_preview_index(&self) -> Option<usize> {
        self.active_index
    }

    /// Computes the logical vertical top coordinate of list row `ix` inside the visual shell.
    pub(crate) fn row_visual_top_y(&self, ix: usize) -> f32 {
        let cfg = self.runtime.snapshot_config();
        let ui_scale = cfg.ui_scale_factor();
        let top_y = (SLIM_LIST_TOP_LOGICAL_Y * ui_scale).round();
        let stride = self.current_list_row_stride(&cfg);
        let top = self.list_state.logical_scroll_top();
        let delta_rows = (ix as isize - top.item_ix as isize) as f32;
        let rel_y = delta_rows * stride - f32::from(top.offset_in_item);
        (top_y + rel_y).clamp(top_y, (cfg.effective_window_height() - 48.0).max(top_y))
    }

    /// Computes the logical vertical center coordinate of list row `ix` inside the visual shell.
    pub(crate) fn row_visual_center_y(&self, ix: usize) -> f32 {
        let cfg = self.runtime.snapshot_config();
        let ui_scale = cfg.ui_scale_factor();
        let row_top = self.row_visual_top_y(ix);
        let half = self.current_list_row_stride(&cfg) * 0.5;
        (row_top + half).clamp(
            (SLIM_LIST_TOP_LOGICAL_Y * ui_scale).round() + half * 0.5,
            cfg.effective_window_height() - 33.0,
        )
    }

    pub(crate) fn hover_preview_request_for_index(
        &self,
        ix: usize,
        immediate: bool,
    ) -> Option<HoverPreviewRequest> {
        let target = match self.rows.get(ix)? {
            RowEntry::Clip(summary) => HoverPreviewTarget::Clip(summary.id),
        };
        Some(HoverPreviewRequest {
            row_index: ix,
            target,
            row_visual_center_y: self.row_visual_center_y(ix),
            immediate,
        })
    }

    /// Resolves full preview data for the external slim-mode hover popup, reusing `item_cache`
    /// and warmed GPU thumbnail handles .
    pub fn resolve_hover_preview_content(
        &mut self,
        target: HoverPreviewTarget,
    ) -> Option<HoverPreviewContent> {
        match target {
            HoverPreviewTarget::Clip(id) => {
                let summary_hint = self.rows.iter().find_map(|r| match r {
                    RowEntry::Clip(s) if s.id == id => Some(s),
                    _ => None,
                });
                let (item, prepared) = if let Some(cached) =
                    self.item_cache.get(&id).filter(|(it, _)| {
                        summary_hint.is_none_or(|s| preview_summary_matches(&it.summary, s))
                    }) {
                    cached.clone()
                } else {
                    let fetched = self.runtime.engine.load_cold_clip(id).ok()?;
                    let prep = PreparedPreview::from_item(&fetched);
                    self.cache_small_preview(&fetched, &prep);
                    (fetched, prep)
                };

                let (image, image_orig_dims) = if item.summary.kind == ClipKind::Image {
                    if let Some(cached) = self.runtime.get_or_load_image_thumb(id) {
                        (Some(cached.image), (cached.orig_w, cached.orig_h))
                    } else {
                        (
                            None,
                            (prepared.image_dims.0 as u32, prepared.image_dims.1 as u32),
                        )
                    }
                } else if item.summary.subtype == SmartSubtype::Base64 {
                    (load_data_uri_image(item.full_text.trim()), (0, 0))
                } else {
                    (None, (0, 0))
                };

                Some(HoverPreviewContent::Clip {
                    item: Rc::new(item),
                    prepared: Rc::new(prepared),
                    image,
                    image_orig_dims,
                })
            }
        }
    }

    fn cache_small_preview(&mut self, item: &cbx_model::ClipItem, preview: &PreparedPreview) {
        const MAX_INPUT_BYTES: usize = 16 * 1024;
        let bytes = item
            .full_text
            .len()
            .saturating_add(item.summary.byte_size.try_into().unwrap_or(usize::MAX))
            .saturating_add(item.summary.ocr_text.len());
        if bytes <= MAX_INPUT_BYTES && item.summary.kind == ClipKind::Text {
            if self.item_cache.len() >= 4 {
                self.item_cache.clear();
            }
            self.item_cache
                .insert(item.summary.id, (item.clone(), preview.clone()));
        }
    }

    pub(super) fn ensure_preview_image(&mut self, cx: &mut Context<'_, Self>) {
        let request = self.selected_item.as_ref().and_then(|item| {
            let dims = self
                .prepared_preview
                .as_ref()
                .map_or((0, 0), |p| p.image_dims);
            PreviewImageRequest::for_item(item, dims, self.image_actual_size)
        });
        if self.preview_image_request != request {
            self.preview_image_request = None;
            if let Some((_, image)) = self.cached_image.take() {
                self.runtime.queue_preview_image_release(image);
            }
        }
        if self.preview_image_task.is_some() || self.preview_image_request == request {
            return;
        }
        let Some(request) = request else { return };
        self.preview_image_request = Some(request.clone());
        let engine = self.runtime.engine.clone();
        let executor = cx.background_executor().clone();
        self.preview_image_task = Some(cx.spawn(async move |weak, cx| {
            executor.timer(Duration::from_millis(65)).await;
            let should_load = weak
                .update(cx, |panel, _| {
                    panel.preview_image_request.as_ref() == Some(&request)
                })
                .unwrap_or(false);
            let bytes = if should_load {
                let blob_ref = request.blob_ref.clone();
                let budget = request.budget;
                executor
                    .spawn(async move {
                        let bytes = engine.load_blob_png(blob_ref).ok()?;
                        let (width, height) = png_dimensions(&bytes)?;
                        (estimate_image_memory_bytes(&bytes, width, height) <= budget)
                            .then_some(bytes)
                    })
                    .await
            } else {
                None
            };
            let _ = weak.update(cx, move |panel, cx| {
                panel.preview_image_task = None;
                if panel.preview_image_request.as_ref() == Some(&request) {
                    panel.cached_image = bytes.map(|bytes| {
                        (
                            request.id,
                            Arc::new(Image::from_bytes(ImageFormat::Png, bytes)),
                        )
                    });
                    if panel.cached_image.is_none() && request.actual_size {
                        panel.image_actual_size = false;
                        panel.image_zoom_factor = 1.0;
                        panel.image_pan = (0.0, 0.0);
                        panel
                            .show_toast(crate::t!("preview.original_unavailable").into_owned(), cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn load_preview_entry(&mut self) {
        let target = self
            .active_preview_index()
            .and_then(|idx| self.rows.get(idx));
        match target {
            Some(RowEntry::Clip(summary)) => {
                let id = summary.id;
                let switching_clip =
                    self.selected_item.as_ref().map(|it| it.summary.id) != Some(id);
                if switching_clip {
                    self.preview_image_request = None;
                    if let Some((_, image)) = self.cached_image.take() {
                        self.runtime.queue_preview_image_release(image);
                    }
                    self.image_actual_size = false;
                    self.image_zoom_factor = 1.0;
                    self.image_pan = (0.0, 0.0);
                    self.image_pan_drag = None;
                }
                if self.revealed_sensitive_id != Some(id) {
                    self.revealed_sensitive_id = None;
                }
                if self
                    .selected_item
                    .as_ref()
                    .is_some_and(|it| preview_summary_matches(&it.summary, summary))
                    && self
                        .prepared_preview
                        .as_ref()
                        .is_some_and(|p| p.item_id == id)
                {
                    return;
                }
                let resolved = if let Some(cached) = self
                    .item_cache
                    .get(&id)
                    .filter(|(it, _)| preview_summary_matches(&it.summary, summary))
                {
                    Some(cached.clone())
                } else {
                    self.runtime.engine.load_cold_clip(id).ok().map(|item| {
                        let prep = PreparedPreview::from_item(&item);
                        self.cache_small_preview(&item, &prep);
                        (item, prep)
                    })
                };
                match resolved {
                    Some((item, prep)) => {
                        if item.summary.kind == ClipKind::Image {
                            let _ = self.runtime.warm_image_thumb_from_summary(&item.summary);
                        } else if item.summary.subtype == SmartSubtype::Base64 {
                            if let Some((_, image)) = self.cached_image.take() {
                                self.runtime.queue_preview_image_release(image);
                            }
                            self.cached_image = load_data_uri_image(item.full_text.trim())
                                .map(|decoded| (id, decoded));
                        }
                        self.selected_item = Some(item);
                        self.prepared_preview = Some(prep);
                    }
                    None => {
                        self.selected_item = None;
                        self.prepared_preview = None;
                        self.preview_image_request = None;
                        if let Some((_, image)) = self.cached_image.take() {
                            self.runtime.queue_preview_image_release(image);
                        }
                    }
                }
            }
            None => {
                self.selected_item = None;
                self.prepared_preview = None;
                self.preview_image_request = None;
                if let Some((_, image)) = self.cached_image.take() {
                    self.runtime.queue_preview_image_release(image);
                }
                self.image_actual_size = false;
                self.image_zoom_factor = 1.0;
                self.image_pan = (0.0, 0.0);
                self.image_pan_drag = None;
            }
        }
        self.sync_lan_drop_shared_clip();
    }

    pub(super) fn select_index(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        if self.rows.is_empty() {
            return;
        }
        let clamped = index.min(self.rows.len() - 1);
        if self.active_index != Some(clamped) || self.selected_item.is_none() {
            self.active_index = Some(clamped);
            self.alias_editing_id = None;
            self.context_menu = None;
            self.list_state.scroll_to_reveal_item(clamped);
            if self.is_slim {
                let req = self.hover_preview_request_for_index(clamped, true);
                (self.on_request)(PanelRequest::HoverPreview(req));
                self.sync_lan_drop_shared_clip();
            } else {
                self.load_preview_entry();
            }
            cx.notify();
        }
    }

    pub(super) fn select_clip_by_id(&mut self, id: ClipItemId, cx: &mut Context<'_, Self>) {
        if let Some(new_idx) = self
            .rows
            .iter()
            .position(|row| matches!(row, RowEntry::Clip(s) if s.id == id))
        {
            self.select_index(new_idx, cx);
        }
    }

    pub(super) fn current_copied_label(&mut self) -> Option<String> {
        if let Some((label, at)) = &self.copied_feedback {
            if at.elapsed() < Duration::from_millis(1500) {
                return Some(label.clone());
            }
            self.copied_feedback = None;
        }
        None
    }

    pub(super) fn record_copied_feedback(&mut self, key: String, cx: &mut Context<'_, Self>) {
        self.copied_feedback = Some((key, Instant::now()));
        cx.notify();
        self.copied_clear_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1550))
                .await;
            let _ = this.update(cx, |panel, cx| {
                if panel
                    .copied_feedback
                    .as_ref()
                    .is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(1500))
                {
                    panel.copied_feedback = None;
                    cx.notify();
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use cbx_model::ClipRowMeta;

    use super::*;

    #[test]
    fn fit_preview_keeps_4k_on_the_thumbnail_until_original_is_requested() {
        assert_eq!(
            preview_image_budget((1920, 1080), false),
            Some(MAX_FULL_IMAGE_BYTES)
        );
        assert_eq!(preview_image_budget((3840, 2160), false), None);
        assert_eq!(
            preview_image_budget((3840, 2160), true),
            Some(MAX_ACTIVE_ORIGINAL_BYTES)
        );
        assert_eq!(preview_image_budget((0, 0), false), None);
    }

    #[test]
    fn anchored_active_index_tracks_clip_id_across_move_to_top_reorder() {
        let make_row = |id: i64| {
            RowEntry::Clip(SharedClipRow::single(ClipRowMeta {
                id: ClipItemId(id),
                content_hash: format!("h-{id}"),
                kind: ClipKind::Text,
                subtype: SmartSubtype::Plain,
                detected_lang: None,
                preview_text: format!("clip-{id}"),
                alias: String::new(),
                ocr_text: String::new(),
                thumb_ref: None,
                source_app_name: None,
                is_pinned: false,
                pin_order: None,
                group_id: None,
                use_count: 1,
                byte_size: 6,
                meta_json: String::new(),
                created_at_ms: 0,
                updated_at_ms: 0,
                sync_uuid: String::new(),
                derived_text: None,
                has_native_formats: false,
                tags: Vec::new(),
                match_snippet: None,
            }))
        };
        let reordered = vec![make_row(42), make_row(10), make_row(11)];
        assert_eq!(
            resolve_anchored_active_index(&reordered, Some(2), Some(ClipItemId(42))),
            Some(0)
        );
        assert_eq!(
            resolve_anchored_active_index(&reordered, Some(5), Some(ClipItemId(999))),
            Some(2)
        );
        assert_eq!(resolve_anchored_active_index(&[], Some(0), None), None);
    }
}
