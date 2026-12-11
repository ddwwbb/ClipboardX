//! Clipboard preview and editing pane.

use cbx_model::{AppConfig, ClipboardPayload};
use cbx_ui_primitives::{ThemePalette, selected_textarea_snippet, was_blind_drag_consumed};
use gpui_kit::{AnyElement, Context, Image};
use std::rc::Rc;
use std::sync::Arc;

use crate::history::preview::media_file::{clamp_preview_image_pan, step_preview_image_zoom};
use crate::history::preview::{PreviewCallbacks, PreviewRenderProps, render_preview_card};
use crate::runtime::UiEvent;

use super::{HistoryPanel, PanelRequest};

impl HistoryPanel {
    pub(super) fn build_right_pane(
        &self,
        cfg: &AppConfig,
        right_pane_width: f32,
        cached_image: Option<Arc<Image>>,
        copied_badge: Option<&str>,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        if self.content_editing_id.is_some() {
            return self.render_content_editor_card(palette, cx);
        }

        let runtime_copy = Rc::clone(&self.runtime);
        let on_req_copy = Rc::clone(&self.on_request);
        let runtime_snippet = Rc::clone(&self.runtime);
        let runtime_url = Rc::clone(&self.runtime);
        let runtime_reveal = Rc::clone(&self.runtime);
        let runtime_ocr = Rc::clone(&self.runtime);
        let runtime_pin = Rc::clone(&self.runtime);
        let weak_del = cx.weak_entity();
        let weak_snippet = cx.weak_entity();
        let weak_save_img = cx.weak_entity();
        let weak_alias = cx.weak_entity();
        let weak_group = cx.weak_entity();
        let weak_scale = cx.weak_entity();

        let group_name = self.selected_item.as_ref().and_then(|item| {
            item.summary.group_id.and_then(|gid| {
                self.groups
                    .iter()
                    .find(|g| g.id == gid)
                    .map(|g| g.name.as_str())
            })
        });

        let callbacks = PreviewCallbacks {
            on_copy: Rc::new(move |id, plain| {
                if was_blind_drag_consumed() {
                    return;
                }
                let res = if plain {
                    runtime_copy.execute_paste_with_mode(id, true, false)
                } else {
                    runtime_copy.execute_paste(id, false, false)
                };
                if let Err(err) = res {
                    tracing::warn!(error = %err, "preview paste action failed");
                }
                (on_req_copy)(PanelRequest::AfterPaste);
            }),
            on_copy_snippet: Rc::new(move |key, text, cx| {
                if was_blind_drag_consumed() {
                    return;
                }
                let payload = ClipboardPayload::Text { plain: text };
                let _ = runtime_snippet.write_clipboard_with_copy_cue(&payload);
                let _ = weak_snippet.update(cx, |panel, cx| {
                    panel.record_copied_feedback(key.to_string(), cx);
                });
            }),
            on_open_url: Rc::new(move |url| {
                if was_blind_drag_consumed() {
                    return;
                }
                if let Err(err) = runtime_url.platform.system.open_external_url(&url) {
                    tracing::warn!(error = %err, "open external URL failed");
                }
            }),
            on_reveal_file: Rc::new(move |path| {
                if was_blind_drag_consumed() {
                    return;
                }
                if let Err(err) = runtime_reveal.platform.system.reveal_file_in_os(&path) {
                    tracing::warn!(error = %err, "reveal file in OS failed");
                }
            }),
            on_save_image: Rc::new(move |id, cx| {
                if was_blind_drag_consumed() {
                    return;
                }
                let _ = weak_save_img.update(cx, |panel, cx| {
                    panel.save_image_to_disk(id, cx);
                });
            }),
            on_toggle_image_scale: Rc::new(move |cx| {
                if was_blind_drag_consumed() {
                    return;
                }
                let _ = weak_scale.update(cx, |p, cx| {
                    p.image_actual_size = !p.image_actual_size;
                    p.image_zoom_factor = 1.0;
                    p.image_pan = (0.0, 0.0);
                    p.image_pan_drag = None;
                    cx.notify();
                });
            }),
            on_set_image_fit_mode: Rc::new({
                let weak_fit = cx.weak_entity();
                move |actual, cx| {
                    if was_blind_drag_consumed() {
                        return;
                    }
                    let _ = weak_fit.update(cx, |p, cx| {
                        p.image_actual_size = actual;
                        p.image_zoom_factor = 1.0;
                        p.image_pan = (0.0, 0.0);
                        p.image_pan_drag = None;
                        cx.notify();
                    });
                }
            }),
            on_wheel_image_zoom: Rc::new({
                let weak_wheel = cx.weak_entity();
                let approx_vp = ((right_pane_width - 44.0).max(120.0), 210.0);
                move |wheel_steps, cx| {
                    let _ = weak_wheel.update(cx, |p, cx| {
                        let orig_dims = p
                            .prepared_preview
                            .as_ref()
                            .map_or((0, 0), |prep| prep.image_dims);
                        let (next_actual, next_zoom) = step_preview_image_zoom(
                            p.image_actual_size,
                            p.image_zoom_factor,
                            wheel_steps,
                            orig_dims,
                            approx_vp,
                        );
                        p.image_actual_size = next_actual;
                        p.image_zoom_factor = next_zoom;
                        if !next_actual {
                            p.image_pan = (0.0, 0.0);
                            p.image_pan_drag = None;
                        } else if orig_dims.0 > 0 && orig_dims.1 > 0 {
                            let scaled = (
                                orig_dims.0 as f32 * next_zoom,
                                orig_dims.1 as f32 * next_zoom,
                            );
                            p.image_pan = clamp_preview_image_pan(p.image_pan, scaled, approx_vp);
                        }
                        cx.notify();
                    });
                }
            }),
            on_image_pan_start: Rc::new({
                let weak_pan_s = cx.weak_entity();
                move |pos, cx| {
                    let _ = weak_pan_s.update(cx, |p, cx| {
                        p.image_pan_drag = Some((pos, p.image_pan));
                        cx.notify();
                    });
                }
            }),
            on_image_pan_move: Rc::new({
                let weak_pan_m = cx.weak_entity();
                let approx_vp = ((right_pane_width - 44.0).max(120.0), 210.0);
                move |pos, cx| {
                    let _ = weak_pan_m.update(cx, |p, cx| {
                        let Some((start_pos, start_pan)) = p.image_pan_drag else {
                            return;
                        };
                        let dx = f32::from(pos.x) - f32::from(start_pos.x);
                        let dy = f32::from(pos.y) - f32::from(start_pos.y);
                        let raw = (start_pan.0 + dx, start_pan.1 + dy);
                        let orig_dims = p
                            .prepared_preview
                            .as_ref()
                            .map_or((0, 0), |prep| prep.image_dims);
                        p.image_pan = if orig_dims.0 > 0 && orig_dims.1 > 0 {
                            clamp_preview_image_pan(
                                raw,
                                (
                                    orig_dims.0 as f32 * p.image_zoom_factor,
                                    orig_dims.1 as f32 * p.image_zoom_factor,
                                ),
                                approx_vp,
                            )
                        } else {
                            raw
                        };
                        cx.notify();
                    });
                }
            }),
            on_image_pan_end: Rc::new({
                let weak_pan_e = cx.weak_entity();
                move |cx| {
                    let _ = weak_pan_e.update(cx, |p, cx| {
                        if p.image_pan_drag.take().is_some() {
                            cx.notify();
                        }
                    });
                }
            }),
            on_run_ocr: Rc::new(move |id| {
                if was_blind_drag_consumed() {
                    return;
                }
                runtime_ocr.trigger_ocr_now(id);
            }),
            on_toggle_pin: Rc::new({
                let filtered_when_favorited = self.active_tab == cbx_model::FilterTab::All
                    && self.active_group.is_none()
                    && self.search_query.trim().is_empty();
                move |id| {
                    if was_blind_drag_consumed() {
                        return;
                    }
                    if let Ok(now_favorited) = runtime_pin.engine.toggle_favorite(id)
                        && super::batch_actions::should_notify_moved_to_favorites(
                            now_favorited,
                            runtime_pin.snapshot_config().hide_favorites_in_all,
                            !filtered_when_favorited,
                        )
                    {
                        runtime_pin.push_toast(crate::t!("toast.moved_to_favorites").into_owned());
                    }
                    runtime_pin.notify_ui(UiEvent::HistoryUpdated);
                }
            }),
            on_pin_to_screen: Rc::new({
                let on_req_pin_screen = Rc::clone(&self.on_request);
                move |id| {
                    if was_blind_drag_consumed() {
                        return;
                    }
                    (on_req_pin_screen)(PanelRequest::PinToScreen(id));
                }
            }),
            on_edit_alias: Rc::new(move |window, cx| {
                if was_blind_drag_consumed() {
                    return;
                }
                let _ = weak_alias.update(cx, |p, cx| {
                    p.begin_alias_edit(window, cx);
                });
            }),
            on_edit_group: Rc::new(move |window, cx| {
                if was_blind_drag_consumed() {
                    return;
                }
                let _ = weak_group.update(cx, |p, cx| {
                    p.begin_group_edit(window, cx);
                });
            }),
            on_edit_content: Rc::new({
                let weak_content = cx.weak_entity();
                move |window, cx| {
                    if was_blind_drag_consumed() {
                        return;
                    }
                    let _ = weak_content.update(cx, |p, cx| {
                        p.begin_content_edit(window, cx);
                    });
                }
            }),
            on_restore_original: Rc::new({
                let weak_restore = cx.weak_entity();
                move |id, window, cx| {
                    if was_blind_drag_consumed() {
                        return;
                    }
                    let _ = weak_restore.update(cx, |panel, cx| {
                        panel.restore_original_content(id, window, cx);
                    });
                }
            }),
            on_open_external_editor: Rc::new({
                let runtime_ext = Rc::clone(&self.runtime);
                move |id| {
                    if was_blind_drag_consumed() {
                        return;
                    }
                    runtime_ext.open_in_external_editor(id);
                }
            }),
            on_delete: Rc::new(move |id, cx| {
                if was_blind_drag_consumed() {
                    return;
                }
                let _ = weak_del.update(cx, |panel, cx| {
                    panel.delete_clip_with_undo(id, cx);
                });
            }),
            on_toggle_reveal_sensitive: Rc::new({
                let weak_rev = cx.weak_entity();
                move |cx| {
                    if was_blind_drag_consumed() {
                        return;
                    }
                    let _ = weak_rev.update(cx, |panel, cx| {
                        if let Some(id) = panel.selected_item.as_ref().map(|it| it.summary.id) {
                            if panel.revealed_sensitive_id == Some(id) {
                                panel.revealed_sensitive_id = None;
                            } else {
                                panel.revealed_sensitive_id = Some(id);
                            }
                            cx.notify();
                        }
                    });
                }
            }),
        };

        let active_ocr_tag = self.runtime.active_ocr_short_name();
        let ocr_running = cfg.ocr_enabled
            && self
                .selected_item
                .as_ref()
                .is_some_and(|it| self.runtime.is_ocr_running(it.summary.id));

        let selected_snippet = selected_textarea_snippet(&self.preview_textarea, cx);
        let reveal_sensitive = self
            .selected_item
            .as_ref()
            .is_some_and(|it| self.revealed_sensitive_id == Some(it.summary.id));
        let custom_bottom_dock =
            self.render_right_pane_batch_dock(cfg.ui_scale_factor(), right_pane_width, palette, cx);
        render_preview_card(
            PreviewRenderProps {
                item: self.selected_item.as_ref(),
                prepared: self.prepared_preview.as_ref(),
                has_items: !self.rows.is_empty(),
                image_preview: cached_image,
                image_actual_size: self.image_actual_size,
                image_zoom_factor: self.image_zoom_factor,
                image_pan: self.image_pan,
                image_panning: self.image_pan_drag.is_some(),
                group_name,
                copied_badge,
                native_ocr_tag: &active_ocr_tag,
                ocr_enabled: cfg.ocr_enabled,
                ocr_engine_available: cfg.ocr_enabled && self.runtime.has_available_ocr_engine(),
                ocr_running,
                search_query: &self.search_query,
                ui_scale: cfg.ui_scale_factor(),
                font_scale: cfg.font_scale_factor(),
                right_pane_width,
                selectable_textarea: Some(&self.preview_textarea),
                selected_snippet,
                mask_sensitive: cfg.mask_sensitive_preview,
                reveal_sensitive,
                custom_bottom_dock,
            },
            palette,
            &callbacks,
        )
    }
}
