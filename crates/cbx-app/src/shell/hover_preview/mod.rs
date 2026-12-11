//! Non-activating pooled hover preview popup view supporting click-to-select silent copying
//! and smooth mouse-wheel zoom scaling across every clipboard card subtype.

mod smart_cards;
pub mod spec;
mod view;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use cbx_model::{ClipboardPayload, HoverPopupPlacement};
use cbx_ui_primitives::{
    MotionSpec, SpringConfig, SpringState, ThemePalette, ThemeSignature, lerp_f32,
    reset_blind_drag_click_guard, sync_readonly_textarea,
};
use gpui_kit::component::input::TextareaState;
use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Entity, Focusable, MouseButton, MouseDownEvent, Render, ScrollDelta, ScrollEvent,
    SharedString, Task, Window, div, px,
};

use crate::focus_driver::focus_raw_handle;
use crate::history::HoverPreviewContent;
use crate::platform_bridge::{
    hover_popup_canvas_size, hover_popup_shadow_margin, uses_fixed_hover_popup_canvas,
};
use crate::runtime::AppRuntime;
use crate::shell::effect_executor::{
    schedule_hover_popup_activate, schedule_hover_popup_position,
    schedule_hover_popup_restore_main_focus,
};

use self::spec::extract_hover_selectable_text;
pub use self::spec::{
    HOVER_CARD_GAP, HOVER_CARD_RADIUS, HOVER_IMAGE_CARD_PADDING, HOVER_IMAGE_CARD_RADIUS,
    HOVER_IMAGE_INNER_RADIUS, HOVER_IMG_DEFAULT_HEIGHT, HOVER_IMG_MAX_HEIGHT, HOVER_IMG_MAX_WIDTH,
    HOVER_IMG_MIN_SIDE, HOVER_IMG_MIN_WIDTH, HOVER_POPUP_CANVAS_HEIGHT, HOVER_POPUP_CANVAS_WIDTH,
    HOVER_ZOOM_STEP_MAX, HOVER_ZOOM_STEP_MIN, HoverCardGeometry, HoverPreviewSpec,
    clamp_hover_zoom_steps, compute_hover_image_geometry, compute_spec_geometry,
    compute_spec_geometry_with_zoom, hover_zoom_percent, hover_zoom_ui_scale,
};

/// Borderless smart hover preview window:
/// - Positioned without stealing OS foreground focus so scrubbing list rows keeps search typing active;
/// - Pre-activates on pointer entry while ClipboardX is foreground so drag-to-select highlights cleanly
///   and `Ctrl`/`Cmd+C` copies selected snippets silently without polluting clipboard history;
/// - Supports smooth mouse-wheel zoom in/out across all card types with middle-click / pill reset.
pub struct HoverPreviewPopupView {
    pub(super) runtime: Rc<AppRuntime>,
    pub(super) spec: HoverPreviewSpec,
    pub(super) selectable_text: Entity<TextareaState>,
    hover_op_gen: Rc<Cell<u64>>,
    cached_theme_sig: ThemeSignature,
    cached_palette: ThemePalette,
    entrance_spring: Option<(SpringState, Instant)>,
    entrance_frame_scheduled: bool,
    pointer_inside: bool,
    pub(super) zoom_steps: i32,
    resize_finished_at: Option<Instant>,
    copied_feedback: Option<(SharedString, Instant)>,
    feedback_clear_task: Option<Task<()>>,
}

impl HoverPreviewPopupView {
    pub fn new(
        runtime: Rc<AppRuntime>,
        spec: HoverPreviewSpec,
        hover_op_gen: Rc<Cell<u64>>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let cfg = runtime.snapshot_config();
        let theme_sig = ThemeSignature::from_config(&cfg, window.appearance());
        let palette = ThemePalette::resolve_for_config(&cfg, window.appearance());
        let initial_text = extract_hover_selectable_text(&spec, cfg.mask_sensitive_preview);
        let selectable_text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .soft_wrap(true)
                .default_value(initial_text)
        });
        // Pre-focus the read-only textarea inside this popup window (in-window logical focus only)
        // so the very first pointer drag selects text immediately.
        let text_focus = selectable_text.read(cx).focus_handle(cx);
        focus_raw_handle(&text_focus, window, cx);
        cx.notify();
        Self {
            runtime,
            spec,
            selectable_text,
            hover_op_gen,
            cached_theme_sig: theme_sig,
            cached_palette: palette,
            entrance_spring: Some((
                SpringState::new(0.0, 1.0, SpringConfig::popover()),
                Instant::now(),
            )),
            entrance_frame_scheduled: false,
            pointer_inside: false,
            zoom_steps: 0,
            resize_finished_at: None,
            copied_feedback: None,
            feedback_clear_task: None,
        }
    }

    pub fn current_zoom_steps(&self) -> i32 {
        self.zoom_steps
    }

    pub fn update_spec(
        &mut self,
        mut spec: HoverPreviewSpec,
        animate_entrance: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cfg = self.runtime.snapshot_config();
        let next_sig = ThemeSignature::from_config(&cfg, window.appearance());
        if next_sig != self.cached_theme_sig {
            self.cached_theme_sig = next_sig;
            self.cached_palette = ThemePalette::resolve_for_config(&cfg, window.appearance());
        }
        if animate_entrance {
            self.zoom_steps = 0;
        }
        if self.zoom_steps != 0
            && let Some(content) = spec.content.as_ref()
        {
            spec.geometry = compute_spec_geometry_with_zoom(content, self.zoom_steps);
        }
        let next_text = extract_hover_selectable_text(&spec, cfg.mask_sensitive_preview);
        sync_readonly_textarea(&self.selectable_text, &next_text, window, cx);
        let text_focus = self.selectable_text.read(cx).focus_handle(cx);
        focus_raw_handle(&text_focus, window, cx);
        self.spec = spec;
        self.resize_finished_at = None;
        self.copied_feedback = None;
        self.feedback_clear_task = None;
        if animate_entrance {
            self.entrance_spring = Some((
                SpringState::new(0.0, 1.0, SpringConfig::popover()),
                Instant::now(),
            ));
        } else {
            self.entrance_spring = None;
        }
        cx.notify();
    }

    fn step_entrance_spring(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> f32 {
        let Some((mut spring, last_at)) = self.entrance_spring else {
            return 1.0;
        };
        let now = Instant::now();
        let p = spring
            .step(now.saturating_duration_since(last_at).as_secs_f32())
            .clamp(0.0, 1.0);
        if spring.is_settled() {
            self.entrance_spring = None;
            return 1.0;
        }
        self.entrance_spring = Some((spring, now));
        if !self.entrance_frame_scheduled {
            self.entrance_frame_scheduled = true;
            let weak = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.entrance_frame_scheduled = false;
                    cx.notify();
                });
            });
        }
        p
    }

    pub fn set_opened_on_left(&mut self, on_left: bool, cx: &mut Context<'_, Self>) {
        if self.spec.opened_on_left != on_left {
            self.spec.opened_on_left = on_left;
            cx.notify();
        }
    }

    pub fn is_pointer_inside(&self) -> bool {
        self.pointer_inside || self.is_resize_guard_active()
    }

    /// Returns `true` during a brief post-wheel-zoom grace window so shrinking a card under the
    /// stationary cursor never prematurely dismisses the hover preview popup.
    pub fn is_resize_guard_active(&self) -> bool {
        self.resize_finished_at
            .is_some_and(|at| at.elapsed() < Duration::from_millis(650))
    }

    pub fn clear_pointer_inside(&mut self) {
        self.pointer_inside = false;
        self.zoom_steps = 0;
        self.resize_finished_at = None;
    }

    pub(super) fn reclaim_hidden_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(content) = self.spec.content.take() else {
            return;
        };
        if let HoverPreviewContent::Clip {
            item,
            image: Some(image),
            ..
        } = content
            && item.summary.subtype == cbx_model::SmartSubtype::Base64
        {
            crate::image_registry::release_gpu_image(image, cx);
        }
        self.entrance_spring = None;
        self.copied_feedback = None;
        self.feedback_clear_task = None;
        sync_readonly_textarea(&self.selectable_text, "", window, cx);
        cx.notify();
    }

    fn sync_popup_hitbox(&self, window: &Window, cx: &mut Context<'_, Self>) {
        let scale = window.scale_factor().max(0.5);
        let geom = self.spec.geometry;
        let (canvas_w, canvas_h) = hover_popup_canvas_size(
            geom.card_w,
            geom.card_h,
            HOVER_POPUP_CANVAS_WIDTH,
            HOVER_POPUP_CANVAS_HEIGHT,
        );
        let placement = HoverPopupPlacement {
            phys_canvas_w: (canvas_w * scale).round() as i32,
            phys_canvas_h: (canvas_h * scale).round() as i32,
            phys_card_w: (geom.card_w * scale).round() as i32,
            phys_card_h: (geom.card_h * scale).round() as i32,
            phys_card_radius: (geom.card_radius * scale).round() as i32,
            phys_shadow_margin: (hover_popup_shadow_margin() * scale).round() as i32,
            phys_row_center_y: self.spec.anchor_row_center_y,
            gap_phys: (HOVER_CARD_GAP * scale).round() as i32,
        };
        schedule_hover_popup_position(&self.hover_op_gen, placement, cx);
    }

    pub(super) fn reset_zoom(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.zoom_steps != 0
            && let Some(content) = self.spec.content.as_ref()
        {
            self.zoom_steps = 0;
            self.resize_finished_at = Some(Instant::now());
            self.spec.geometry = compute_spec_geometry(content);
            self.sync_popup_hitbox(window, cx);
            cx.notify();
        }
    }

    fn handle_scroll_wheel(
        &mut self,
        ev: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if ev.modifiers.shift {
            // Allow `Shift + wheel` to scroll long inner text/file lists without changing card zoom.
            return;
        }
        let dy = match ev.delta {
            ScrollDelta::Lines(p) => p.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / 36.0,
        };
        if dy.abs() < 0.01 {
            return;
        }
        cx.stop_propagation();
        let delta_step = if dy > 0.0 { 1 } else { -1 };
        let next_steps = clamp_hover_zoom_steps(self.zoom_steps + delta_step);
        if next_steps != self.zoom_steps
            && let Some(content) = self.spec.content.as_ref()
        {
            self.zoom_steps = next_steps;
            self.resize_finished_at = Some(Instant::now());
            self.spec.geometry = compute_spec_geometry_with_zoom(content, next_steps);
            self.sync_popup_hitbox(window, cx);
            cx.notify();
        }
    }

    pub(super) fn copy_text_with_feedback(
        &mut self,
        key: impl Into<SharedString>,
        text: String,
        cx: &mut Context<'_, Self>,
    ) {
        let payload = ClipboardPayload::Text { plain: text };
        let _ = self.runtime.write_clipboard_with_copy_cue(&payload);
        let key_shared: SharedString = key.into();
        self.copied_feedback = Some((key_shared, Instant::now()));
        cx.notify();

        self.feedback_clear_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1550))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view
                    .copied_feedback
                    .as_ref()
                    .is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(1500))
                {
                    view.copied_feedback = None;
                    cx.notify();
                }
            });
        }));
    }

    fn active_copied_key(&mut self) -> Option<SharedString> {
        if let Some((key, at)) = &self.copied_feedback {
            if at.elapsed() < Duration::from_millis(1500) {
                return Some(key.clone());
            }
            self.copied_feedback = None;
        }
        None
    }
}

impl Render for HoverPreviewPopupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if self.spec.content.is_none() {
            return div().size_full().into_any_element();
        }
        let palette = self.cached_palette.clone();
        let geom = self.spec.geometry;
        let copied_key = self.active_copied_key();

        let p = self.step_entrance_spring(window, cx);

        let fixed_canvas = uses_fixed_hover_popup_canvas();
        let on_left = self.spec.opened_on_left;
        let slide_from = if on_left {
            MotionSpec::IMAGE_HOVER_SLIDE_X
        } else {
            -MotionSpec::IMAGE_HOVER_SLIDE_X
        };
        // Offset horizontally only inside a fixed oversized canvas so fit-to-card native-shadow
        // windows never clip against tight OS layer boundaries.
        let slide_x = if fixed_canvas {
            lerp_f32(slide_from, 0.0, p)
        } else {
            0.0
        };
        let cur_opacity = p.clamp(0.0, 1.0);
        let interior = self.render_card_interior(copied_key.as_deref(), &palette, cx);

        div()
            .id("hover-preview-host")
            .size_full()
            .p(px(hover_popup_shadow_margin()))
            .bg(gpui_kit::transparent_black())
            .on_mouse_down(MouseButton::Left, |_, _, _| {
                reset_blind_drag_click_guard();
            })
            .flex()
            .items_center()
            .when(on_left, |d| d.justify_end())
            .when(!on_left, |d| d.justify_start())
            .child(
                div()
                    .id("hover-preview-card")
                    .on_scroll(cx.listener(Self::handle_scroll_wheel))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(|this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.reset_zoom(window, cx);
                        }),
                    )
                    .on_hover(cx.listener(|this, hovered, window, cx| {
                        let platform = &this.runtime.platform;
                        if *hovered {
                            if !window.is_window_active()
                                && platform.window_focus.is_own_process_foreground()
                            {
                                schedule_hover_popup_activate(&this.hover_op_gen, cx);
                            }
                            let text_focus = this.selectable_text.read(cx).focus_handle(cx);
                            if !text_focus.is_focused(window) {
                                focus_raw_handle(&text_focus, window, cx);
                            }
                        } else if !platform.input.is_left_mouse_button_down()
                            && platform.window_focus.is_cursor_over_main_window() == Some(true)
                        {
                            schedule_hover_popup_restore_main_focus(&this.hover_op_gen, cx);
                        }
                        if this.pointer_inside != *hovered {
                            this.pointer_inside = *hovered;
                            cx.notify();
                        }
                    }))
                    .relative()
                    .left(px(slide_x))
                    .w(px(geom.card_w))
                    .h(px(geom.card_h))
                    .opacity(cur_opacity)
                    .rounded(px(geom.card_radius))
                    .bg(palette.bg_window)
                    .when(fixed_canvas, |d| d.shadow(palette.popover_shadows()))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(geom.card_radius))
                            .overflow_hidden()
                            .child(interior),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::headless_ui_tests::{
        IsolatedTestDir, acquire_headless_ui_test_lock, build_test_runtime, ingest_text,
    };
    use crate::history::preview::PreparedPreview;

    #[gpui_kit::test]
    fn pooled_hover_releases_hidden_content_and_renders_the_next_preview(cx: &mut TestAppContext) {
        let _guard = acquire_headless_ui_test_lock();
        let dir = IsolatedTestDir::new("reclaimed_hover");
        let runtime = build_test_runtime(&dir).expect("isolated runtime");
        ingest_text(&runtime, "#3B82F6", "Editor", 1_700_000_000_000);
        let id = runtime.render_snapshot().clips[0].id;
        let make_spec = || {
            let item = Rc::new(
                runtime
                    .engine
                    .load_cold_clip(id)
                    .expect("stored color text"),
            );
            let content = HoverPreviewContent::Clip {
                prepared: Rc::new(PreparedPreview::from_item(&item)),
                item,
                image: None,
                image_orig_dims: (0, 0),
            };
            HoverPreviewSpec {
                geometry: compute_spec_geometry(&content),
                content: Some(content),
                opened_on_left: false,
                anchor_row_center_y: 100,
            }
        };
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            HoverPreviewPopupView::new(
                runtime.clone(),
                make_spec(),
                Rc::new(Cell::new(0)),
                window,
                cx,
            )
        });
        assert_eq!(
            view.read_with(cx, |view, cx| view
                .selectable_text
                .read(cx)
                .value()
                .to_string()),
            "#3B82F6"
        );

        cx.update(|window, cx| view.update(cx, |view, cx| view.reclaim_hidden_content(window, cx)));
        assert!(view.read_with(cx, |view, cx| view.spec.content.is_none()
            && view.selectable_text.read(cx).value().is_empty()));

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.update_spec(make_spec(), false, window, cx)
            })
        });
        assert_eq!(
            view.read_with(cx, |view, cx| view
                .selectable_text
                .read(cx)
                .value()
                .to_string()),
            "#3B82F6"
        );
        runtime.engine.shutdown();
    }
}
