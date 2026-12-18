//! Unified floating workspace view hosting the history panel, inline settings center,
//! borderless 8-edge resize handles, and blind-drag handling.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use cbx_model::{AppConfig, LayoutSpec, WindowPopupPosition, WindowResizeEdge};
use cbx_shell_fsm::{clamp_height_to_work_area, snap_to_physical_px};
use cbx_ui_primitives::{
    MotionSpec, ThemePalette, ThemeSignature, lerp_f32, reset_blind_drag_click_guard,
    sync_component_theme, ui_font_family,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, CursorStyle, Div, Entity, Image, MouseButton, MouseDownEvent,
    MouseMoveEvent, Render, ResizeEdge, Stateful, Task, Window, div, px,
};

use crate::history::HistoryPanel;
use crate::platform_bridge::{
    global_platform_bundle, start_borderless_window_resize, window_shadow_margin,
};
use crate::runtime::AppRuntime;
use crate::settings::SettingsView;
use crate::shell::effect_executor::BlindDragTracker;
use crate::shell::layout_transition::{PageTransition, ShellMorphAnim, ThemeTransition};
use crate::shell::{ActivePage, PendingStageTransition, ShellAction, USER_RESIZE_ARMED};

/// Unified single floating window workspace hosting the slim single-column panel (`336x440`)
/// and dual-pane / Settings panel (`768x440`).
pub struct AppWorkspaceView {
    pub(super) runtime: Rc<AppRuntime>,
    pub(super) on_action: Rc<dyn Fn(ShellAction)>,
    pub(super) page: ActivePage,
    pub(super) effective_popup_position: WindowPopupPosition,
    pub(super) window_pinned: bool,
    pub(super) history_snapshot_dirty: bool,
    pub(super) was_slim_before_settings: bool,
    pub(super) pre_settings_origin: Option<(i32, i32)>,
    pub(super) settings_settled_origin: Option<(i32, i32)>,
    pub(super) pre_expand_origin: Option<(i32, i32)>,
    pub(super) expanded_settled_origin: Option<(i32, i32)>,
    pub(super) is_focused: bool,
    pub(super) is_pointer_over: bool,
    pub(super) history: Entity<HistoryPanel>,
    pub(super) settings: Option<Entity<SettingsView>>,
    pub(super) drag: BlindDragTracker,

    pub(super) window_geom_task: Option<Task<()>>,
    pub(super) geom_gen: u64,
    pub(super) render_count: u64,
    pub(super) pending_stage_transition: PendingStageTransition,
    pub(super) locked_shell_rect: Option<(f32, f32, f32, f32)>,
    pub(super) locked_shell_hide_content: bool,
    pub(super) last_observed_visual_height: f32,
    pub(super) pending_height_persist: Option<f32>,
    pub(super) last_observed_visual_width: f32,
    pub(super) last_observed_width_is_slim: bool,
    pub(super) pending_width_persist: Option<(bool, f32)>,
    pub(super) last_synced_min_visual_size: (f32, f32),
    pub(super) frame_scheduled: bool,

    pub(super) shell_morph: Option<ShellMorphAnim>,

    pub(super) active_theme_sig: ThemeSignature,
    pub(super) active_ui_scale_percent: u16,
    pub(super) rendered_palette: ThemePalette,
    pub(super) theme_transition: Option<ThemeTransition>,

    pub(super) page_transition: Option<PageTransition>,
}

impl AppWorkspaceView {
    pub(super) fn new(
        runtime: Rc<AppRuntime>,
        on_action: Rc<dyn Fn(ShellAction)>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let cfg = runtime.snapshot_config();
        let active_theme_sig = ThemeSignature::from_config(&cfg, window.appearance());
        let rendered_palette = ThemePalette::resolve_for_config(&cfg, window.appearance());
        sync_component_theme(&rendered_palette, Some(window), cx);

        let history_rt = Rc::clone(&runtime);
        let action_for_panel = Rc::clone(&on_action);
        let history = cx.new(|cx| {
            HistoryPanel::new(
                history_rt,
                Rc::new(move |req| action_for_panel(ShellAction::Panel(req))),
                window,
                cx,
            )
        });

        Self {
            runtime,
            on_action,
            page: ActivePage::History,
            effective_popup_position: cfg.popup_position,
            window_pinned: false,
            history_snapshot_dirty: false,
            was_slim_before_settings: false,
            pre_settings_origin: None,
            settings_settled_origin: None,
            pre_expand_origin: None,
            expanded_settled_origin: None,
            is_focused: true,
            is_pointer_over: false,
            history,
            settings: None,
            drag: BlindDragTracker::new(),
            window_geom_task: None,
            geom_gen: 0,
            render_count: 0,
            pending_stage_transition: PendingStageTransition::None,
            locked_shell_rect: None,
            locked_shell_hide_content: false,
            last_observed_visual_height: cfg.effective_window_height(),
            pending_height_persist: None,
            last_observed_visual_width: if cfg.is_compact_mode {
                cfg.effective_slim_width()
            } else {
                cfg.effective_dual_width()
            },
            last_observed_width_is_slim: cfg.is_compact_mode,
            pending_width_persist: None,
            last_synced_min_visual_size: (0.0, 0.0),
            frame_scheduled: false,
            shell_morph: None,
            active_theme_sig,
            active_ui_scale_percent: cfg.normalized_ui_scale_percent(),
            rendered_palette,
            theme_transition: None,
            page_transition: None,
        }
    }

    /// Creates a standalone workspace view without a resident `ShellController`
    /// for `--smoke-test` startup checks and headless GPUI UI tests.
    pub(crate) fn new_standalone(
        runtime: Rc<AppRuntime>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        Self::new(runtime, Rc::new(|_| {}), window, cx)
    }

    #[cfg(test)]
    pub(crate) fn test_history(&self) -> Entity<HistoryPanel> {
        self.history.clone()
    }

    #[cfg(test)]
    pub(crate) fn test_settings(&self) -> Option<Entity<SettingsView>> {
        self.settings.clone()
    }

    pub fn is_on_settings(&self) -> bool {
        self.page == ActivePage::Settings
    }

    pub(crate) fn prepare_history_for_summon(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let dirty = std::mem::take(&mut self.history_snapshot_dirty);
        self.history.update(cx, |history, cx| {
            history.prepare_for_panel_summon(dirty, window, cx);
        });
    }

    pub(super) fn dual_width(&self) -> f32 {
        self.runtime.snapshot_config().effective_dual_width()
    }

    pub(super) fn slim_width(&self) -> f32 {
        self.runtime.snapshot_config().effective_slim_width()
    }

    pub(super) fn base_height(&self) -> f32 {
        self.runtime.snapshot_config().effective_window_height()
    }

    pub(super) fn base_height_for_monitor(&self, scale: f32) -> f32 {
        clamp_height_to_work_area(
            self.base_height(),
            self.runtime
                .platform
                .display
                .main_window_monitor_work_area(),
            scale,
        )
    }

    pub fn take_pending_height_persist(&mut self) -> Option<f32> {
        self.pending_height_persist.take()
    }

    pub fn take_pending_width_persist(&mut self) -> Option<(bool, f32)> {
        self.pending_width_persist.take()
    }

    pub fn is_window_pinned(&self) -> bool {
        self.window_pinned
    }

    pub fn is_blur_exempt(&self, cx: &App) -> bool {
        if self.is_on_settings() || self.window_pinned || self.runtime.has_active_modal_dialog() {
            return true;
        }
        self.history.read(cx).is_blur_exempt(cx)
    }

    /// Dismisses transient history overlays (context menu or group dropdown) on outside clicks or blur.
    pub fn dismiss_transient_popovers(&mut self, cx: &mut Context<'_, Self>) -> bool {
        self.history
            .update(cx, |h, cx| h.dismiss_transient_popovers(cx))
    }

    /// Cancels any in-flight async geometry or morph tasks and returns a fresh generation token.
    pub(super) fn cancel_pending_geometry(&mut self) -> u64 {
        self.geom_gen = self.geom_gen.wrapping_add(1);
        self.window_geom_task = None;
        self.pending_stage_transition = PendingStageTransition::None;
        self.locked_shell_rect = None;
        self.locked_shell_hide_content = false;
        self.shell_morph = None;
        self.geom_gen
    }

    pub fn is_morphing_or_locked(&self) -> bool {
        self.shell_morph.is_some()
            || self.locked_shell_rect.is_some()
            || self.pending_stage_transition.is_active()
    }

    /// Computes the stage-aware minimum logical visual dimensions `(min_w, min_h)` enforced during
    /// interactive OS window border resizing so dual-pane mode never narrows below `688px` and
    /// bounces back on release, while drawer morph transitions freely shrink to slim width.
    pub const fn stage_min_visual_size(is_morphing: bool, is_dual_or_settings: bool) -> (f32, f32) {
        if is_morphing || !is_dual_or_settings {
            (AppConfig::SLIM_WIDTH_MIN, AppConfig::WINDOW_HEIGHT_MIN)
        } else {
            (AppConfig::DUAL_WIDTH_MIN, AppConfig::WINDOW_HEIGHT_MIN)
        }
    }

    pub(super) fn sync_stage_min_visual_size(&mut self, cx: &App) {
        let is_morphing = self.is_morphing_or_locked();
        let is_dual_or_settings =
            self.page == ActivePage::Settings || !self.history.read(cx).is_slim();
        let desired = Self::stage_min_visual_size(is_morphing, is_dual_or_settings);
        if (desired.0 - self.last_synced_min_visual_size.0).abs() > 0.5
            || (desired.1 - self.last_synced_min_visual_size.1).abs() > 0.5
        {
            self.last_synced_min_visual_size = desired;
            self.runtime
                .platform
                .window_frame
                .set_main_window_min_visual_size(desired.0, desired.1);
        }
    }

    pub fn set_window_pinned(&mut self, pinned: bool, cx: &mut Context<'_, Self>) -> bool {
        self.window_pinned = pinned;
        self.history
            .update(cx, |h, cx| h.set_window_pinned(pinned, cx));
        cx.notify();
        pinned
    }

    pub fn toggle_window_pin(&mut self, cx: &mut Context<'_, Self>) -> bool {
        let next = !self.window_pinned;
        self.set_window_pinned(next, cx)
    }

    pub(super) fn current_visual_height(&self, window: &Window) -> f32 {
        let raw_h =
            (f32::from(window.viewport_size().height) - window_shadow_margin() * 2.0).round();
        if raw_h >= AppConfig::WINDOW_HEIGHT_MIN * 0.5 {
            AppConfig::clamp_window_height(raw_h)
        } else {
            self.base_height_for_monitor(window.scale_factor())
        }
    }

    pub(super) fn ensure_settings_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Entity<SettingsView> {
        if let Some(existing) = &self.settings {
            return existing.clone();
        }
        let weak_close = cx.weak_entity();
        let settings_rt = Rc::clone(&self.runtime);
        let created = cx.new(|cx| {
            SettingsView::new(
                settings_rt,
                Rc::new(move |win, app| {
                    let _ = weak_close.update(app, |ws, cx| ws.exit_settings(win, cx));
                }),
                window,
                cx,
            )
        });
        self.settings = Some(created.clone());
        created
    }

    pub fn release_full_preview_image(&mut self, cx: &mut Context<'_, Self>) -> Option<Arc<Image>> {
        self.history
            .update(cx, |h, _cx| h.release_full_preview_image())
    }

    pub fn reclaim_light_idle_caches(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<Arc<Image>> {
        if self.page == ActivePage::History {
            self.settings = None;
        }
        self.history
            .update(cx, |h, cx| h.reclaim_light_idle_caches(window, cx))
    }

    pub fn reclaim_deep_idle_caches(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<Arc<Image>> {
        if self.page == ActivePage::History {
            self.settings = None;
        }
        self.history
            .update(cx, |h, cx| h.reclaim_deep_idle_caches(window, cx))
    }

    pub fn refresh_events(
        &mut self,
        history_changed: bool,
        config_changed: bool,
        ocr_download_changed: bool,
        toast_changed: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if config_changed {
            let cfg = self.runtime.snapshot_config();
            self.sync_theme_transition(window, cx);
            let next_scale_pct = cfg.normalized_ui_scale_percent();
            if next_scale_pct != self.active_ui_scale_percent {
                self.active_ui_scale_percent = next_scale_pct;
                let target_w =
                    if self.page == ActivePage::Settings || !self.history.read(cx).is_slim() {
                        self.dual_width()
                    } else {
                        self.slim_width()
                    };
                let target_h = self.base_height_for_monitor(window.scale_factor());
                self.schedule_clamped_resize(target_w, target_h, None, false, window, cx);
            }
            self.history.update(cx, |view, cx| {
                view.refresh_locale_placeholders(window, cx);
                view.refresh_items(cx);
            });
            if let Some(settings) = &self.settings {
                settings.update(cx, |view, cx| {
                    view.refresh_locale_placeholders(window, cx);
                });
            }
        }

        if toast_changed {
            self.history.update(cx, |view, cx| {
                view.sync_pending_toast(cx);
            });
        }

        if history_changed {
            if self.page == ActivePage::Settings {
                self.history_snapshot_dirty = true;
                if let Some(settings) = &self.settings {
                    settings.update(cx, |view, cx| {
                        view.refresh_active_tab_metrics();
                        cx.notify();
                    });
                }
            } else {
                self.history_snapshot_dirty = false;
                self.history.update(cx, |view, cx| {
                    view.refresh_items(cx);
                });
            }
        } else if ocr_download_changed {
            self.history.update(cx, |_, cx| cx.notify());
            if let Some(settings) = &self.settings {
                settings.update(cx, |_, cx| cx.notify());
            }
        } else if self.page == ActivePage::Settings
            && let Some(settings) = &self.settings
        {
            settings.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Reads the resting viewport dimensions after a user border-resize drag completes,
    /// commits modified width and height independently for slim/dual modes, and disarms `USER_RESIZE_ARMED`.
    pub fn commit_user_resize_if_armed(&mut self, window: &Window, cx: &App) {
        if !USER_RESIZE_ARMED.swap(false, Ordering::AcqRel) {
            if let Some(h) = self.pending_height_persist.take() {
                self.runtime.persist_window_height(Some(h));
            }
            if let Some((is_slim, w)) = self.pending_width_persist.take() {
                self.runtime.persist_window_width(is_slim, Some(w));
            }
            return;
        }
        if self.is_morphing_or_locked() {
            self.pending_height_persist = None;
            self.pending_width_persist = None;
            return;
        }

        let mut any_geometry_persisted = false;
        let observed_h =
            (f32::from(window.viewport_size().height) - window_shadow_margin() * 2.0).round();
        let pending_h = self.pending_height_persist.take();
        if observed_h >= AppConfig::WINDOW_HEIGHT_MIN {
            let clamped_h = AppConfig::clamp_window_height(observed_h);
            let h_changed = (clamped_h - self.base_height()).abs() >= 1.0 || pending_h.is_some();
            self.last_observed_visual_height = clamped_h;
            if h_changed {
                self.runtime.persist_window_height(Some(clamped_h));
                any_geometry_persisted = true;
            }
        } else if let Some(h) = pending_h {
            self.runtime.persist_window_height(Some(h));
            any_geometry_persisted = true;
        }

        let cur_is_slim = self.page == ActivePage::History && self.history.read(cx).is_slim();
        let observed_w =
            (f32::from(window.viewport_size().width) - window_shadow_margin() * 2.0).round();
        let pending_w = self.pending_width_persist.take();
        let (configured_w, clamped_w) = if cur_is_slim {
            (self.slim_width(), AppConfig::clamp_slim_width(observed_w))
        } else {
            (self.dual_width(), AppConfig::clamp_dual_width(observed_w))
        };
        if observed_w >= 80.0 {
            let w_changed = (clamped_w - configured_w).abs() >= 1.0 || pending_w.is_some();
            self.last_observed_width_is_slim = cur_is_slim;
            self.last_observed_visual_width = clamped_w;
            if w_changed {
                self.runtime
                    .persist_window_width(cur_is_slim, Some(clamped_w));
                self.pre_expand_origin = None;
                self.expanded_settled_origin = None;
                self.pre_settings_origin = None;
                self.settings_settled_origin = None;
                any_geometry_persisted = true;
            }
        } else if let Some((is_slim, w)) = pending_w {
            self.runtime.persist_window_width(is_slim, Some(w));
            any_geometry_persisted = true;
        }

        // Persist the resting top-left visual origin as well so resizing from the left or top
        // edges/corners never snaps the window back to its pre-resize origin on subsequent summons.
        if any_geometry_persisted
            && let Some(origin) = self
                .runtime
                .platform
                .window_frame
                .main_window_visual_origin()
        {
            self.runtime.persist_window_origin(origin);
        }
    }

    /// Reads live physical visual `(origin, width, height)` directly from OS window geometry when
    /// available, falling back cleanly to logical `window.viewport_size()`.
    pub(super) fn current_physical_visual_metrics(
        window: &Window,
        fallback_w: f32,
        fallback_h: f32,
        scale: f32,
    ) -> (Option<(i32, i32)>, i32, i32, f32) {
        let platform = global_platform_bundle();
        if let Some((l, t, r, b)) = platform.window_frame.main_window_visual_rect() {
            let phys_w = (r - l).max(24);
            let phys_h = (b - t).max(24);
            let logical_w = phys_w as f32 / scale.max(0.5);
            return (Some((l, t)), phys_w, phys_h, logical_w);
        }
        let actual_w =
            (f32::from(window.viewport_size().width) - window_shadow_margin() * 2.0).round();
        let logical_w = if actual_w >= 80.0 {
            actual_w
        } else {
            fallback_w
        };
        let phys_w = (logical_w * scale).round() as i32;
        let phys_h = (fallback_h * scale).round() as i32;
        (
            platform.window_frame.main_window_visual_origin(),
            phys_w,
            phys_h,
            logical_w,
        )
    }

    fn handle_blind_drag_move(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.drag.on_mouse_move(ev, window, cx) {
            return;
        }
        if self.shell_morph.is_some() {
            let _ = self.cancel_pending_geometry();
            self.history
                .update(cx, |h, cx| h.set_drawer_transition(None, cx));
        }
    }

    pub fn finish_blind_drag(&mut self, _window: &Window, _cx: &mut Context<'_, Self>) -> bool {
        let was_dragging = self.drag.on_mouse_up();
        if was_dragging
            && let Some((pl, pt, _, _)) =
                self.runtime.platform.window_frame.main_window_visual_rect()
        {
            self.runtime.persist_window_origin((pl, pt));
        }
        was_dragging
    }
}

impl Render for AppWorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.render_count = self.render_count.wrapping_add(1);
        let now = Instant::now();
        if !self.has_active_animations() {
            let cfg = self.runtime.snapshot_config();
            let resolved = ThemeSignature::from_config(&cfg, window.appearance());
            if resolved != self.active_theme_sig && self.theme_transition.is_none() {
                self.sync_theme_transition(window, cx);
            }
        }

        self.schedule_animation_frame(window, cx);
        self.sync_stage_min_visual_size(cx);

        let palette = self.rendered_palette.clone();

        if !self.is_morphing_or_locked() && USER_RESIZE_ARMED.load(Ordering::Acquire) {
            let observed_h =
                (f32::from(window.viewport_size().height) - window_shadow_margin() * 2.0).round();
            if observed_h >= AppConfig::WINDOW_HEIGHT_MIN {
                let clamped_h = AppConfig::clamp_window_height(observed_h);
                if (clamped_h - self.base_height()).abs() >= 1.0
                    && (clamped_h - self.last_observed_visual_height).abs() >= 1.0
                {
                    self.last_observed_visual_height = clamped_h;
                    self.pending_height_persist = Some(clamped_h);
                }
            }

            let cur_is_slim = self.page == ActivePage::History && self.history.read(cx).is_slim();
            let observed_w =
                (f32::from(window.viewport_size().width) - window_shadow_margin() * 2.0).round();
            let (configured_w, clamped_w) = if cur_is_slim {
                (self.slim_width(), AppConfig::clamp_slim_width(observed_w))
            } else {
                (self.dual_width(), AppConfig::clamp_dual_width(observed_w))
            };
            if observed_w >= 80.0
                && (clamped_w - configured_w).abs() >= 1.0
                && (cur_is_slim != self.last_observed_width_is_slim
                    || (clamped_w - self.last_observed_visual_width).abs() >= 1.0)
            {
                self.last_observed_width_is_slim = cur_is_slim;
                self.last_observed_visual_width = clamped_w;
                self.pending_width_persist = Some((cur_is_slim, clamped_w));
            }
        }

        let viewport_visual_w =
            (f32::from(window.viewport_size().width) - window_shadow_margin() * 2.0).max(1.0);
        let viewport_visual_h =
            (f32::from(window.viewport_size().height) - window_shadow_margin() * 2.0).max(1.0);

        // Viewport-aware handoff guard: when a growing morph (`Slim -> Dual` / `Slim -> Settings`)
        // is waiting for the OS window resize to land, keep rendering cleanly at `.size_full()` until
        // the viewport actually matches `(inner_w, inner_h)`.
        let mut waiting_for_grow_viewport = false;
        if let Some(morph) = self.shell_morph.as_mut()
            && morph.hold_at_start
            && morph.expects_full_viewport()
        {
            if is_viewport_ready_for_target(
                viewport_visual_w,
                viewport_visual_h,
                morph.inner_w,
                morph.inner_h,
            ) {
                morph.release_hold(now);
            } else {
                waiting_for_grow_viewport = true;
            }
        }

        let morph_sample = (!waiting_for_grow_viewport)
            .then(|| self.shell_morph.map(|m| (m, m.sample(now))))
            .flatten();

        let locked_rect = self.locked_shell_rect.filter(|&(_, _, lw, lh)| {
            !is_viewport_ready_for_target(viewport_visual_w, viewport_visual_h, lw, lh)
        });

        let effective_panel_opacity = morph_sample
            .filter(|(m, _)| m.fade_content)
            .map(|(_, (_, _, _, _, _, p, _))| (0.24 + p * 0.76).clamp(0.0, 1.0))
            .unwrap_or(1.0);

        let scale = window.scale_factor().max(0.5);
        let pad = window_shadow_margin();
        let snapped_shell_rect = |rx: f32, ry: f32, rw: f32, rh: f32| {
            let left = snap_to_physical_px(pad + rx, scale);
            let top = snap_to_physical_px(pad + ry, scale);
            let right = snap_to_physical_px(pad + rx + rw, scale);
            let bottom = snap_to_physical_px(pad + ry + rh, scale);
            (left, top, (right - left).max(1.0), (bottom - top).max(1.0))
        };
        let snapped_locked_rect =
            locked_rect.map(|(lx, ly, lw, lh)| snapped_shell_rect(lx, ly, lw, lh));
        let snapped_morph_rect =
            morph_sample.map(|(_, (mx, my, mw, mh, _, _, _))| snapped_shell_rect(mx, my, mw, mh));

        let base_content = match self.page {
            ActivePage::History => self.history.clone().into_any_element(),
            ActivePage::Settings => self.settings.clone().map_or_else(
                || self.history.clone().into_any_element(),
                |s| s.into_any_element(),
            ),
        };
        let content_with_morph = if let Some((m, _)) = morph_sample {
            if m.fluid_drawer.is_some() {
                div()
                    .size_full()
                    .opacity(effective_panel_opacity)
                    .child(base_content)
                    .into_any_element()
            } else {
                div()
                    .relative()
                    .size_full()
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left(px(0.0))
                            .top(px(0.0))
                            .w(px(m.inner_w))
                            .h(px(m.inner_h))
                            .opacity(effective_panel_opacity)
                            .child(base_content),
                    )
                    .into_any_element()
            }
        } else if self.locked_shell_hide_content {
            div()
                .size_full()
                .opacity(0.0)
                .child(base_content)
                .into_any_element()
        } else {
            base_content
        };
        let body = if let Some(tr) = self.page_transition {
            let p = tr.sample_progress(now);
            let offset_x = if tr.to_settings {
                lerp_f32(MotionSpec::SETTINGS_ENTER_SLIDE_X, 0.0, p)
            } else {
                lerp_f32(MotionSpec::SETTINGS_EXIT_SLIDE_X, 0.0, p)
            };
            div()
                .relative()
                .left(px(offset_x))
                .size_full()
                .opacity(p)
                .child(content_with_morph)
                .into_any_element()
        } else {
            content_with_morph
        };

        let shell_radius = if let Some((_, (_, _, _, _, r, _, _))) = morph_sample {
            r
        } else {
            LayoutSpec::WINDOW_RADIUS
        };

        let panel_shadows = match self.effective_popup_position {
            WindowPopupPosition::FollowCursor => palette.cursor_popup_shadows(),
            _ => palette.window_shadows(),
        };

        let mut shell_el = div()
            .id("clipboardx-window-shell")
            .font_family(ui_font_family())
            .rounded(px(shell_radius))
            .bg(palette.bg_window)
            .shadow(panel_shadows)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, _| {
                    this.drag.on_mouse_down(ev.position, window.scale_factor());
                    (this.on_action)(ShellAction::WakeStandby);
                }),
            )
            .on_mouse_move(cx.listener(Self::handle_blind_drag_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.finish_blind_drag(window, cx);
                }),
            )
            .child(
                div()
                    .size_full()
                    .rounded(px(shell_radius))
                    .overflow_hidden()
                    .child(body),
            )
            .when(!self.is_morphing_or_locked(), |el| {
                el.children(window_resize_handles())
            });

        shell_el = shell_el.on_hover(cx.listener(|this, hovered: &bool, _, _| {
            this.is_pointer_over = *hovered;
        }));

        if let Some((left, top, width, height)) = snapped_locked_rect {
            shell_el = shell_el
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height));
        } else if let Some((left, top, width, height)) = snapped_morph_rect {
            shell_el = shell_el
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height));
        } else {
            shell_el = shell_el.relative().size_full();
        }

        div()
            .id("clipboardx-shadow-host")
            .relative()
            .size_full()
            .p(px(window_shadow_margin()))
            .bg(gpui_kit::transparent_black())
            .on_mouse_move(cx.listener(Self::handle_blind_drag_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.finish_blind_drag(window, cx);
                }),
            )
            .child(shell_el)
    }
}

fn window_resize_handles() -> Vec<AnyElement> {
    const E: f32 = 4.0;
    const C: f32 = 10.0;
    use CursorStyle as Cs;
    use ResizeEdge as Re;
    use WindowResizeEdge as We;

    vec![
        resize_handle("resize-n", We::Top, Re::Top, Cs::ResizeUpDown, |d| {
            d.top_0().left(px(C)).right(px(C)).h(px(E))
        }),
        resize_handle("resize-s", We::Bottom, Re::Bottom, Cs::ResizeUpDown, |d| {
            d.bottom_0().left(px(C)).right(px(C)).h(px(E))
        }),
        resize_handle("resize-w", We::Left, Re::Left, Cs::ResizeLeftRight, |d| {
            d.left_0().top(px(C)).bottom(px(C)).w(px(E))
        }),
        resize_handle("resize-e", We::Right, Re::Right, Cs::ResizeLeftRight, |d| {
            d.right_0().top(px(C)).bottom(px(C)).w(px(E))
        }),
        resize_handle(
            "resize-nw",
            We::TopLeft,
            Re::TopLeft,
            Cs::ResizeUpLeftDownRight,
            |d| d.top_0().left_0().size(px(C)),
        ),
        resize_handle(
            "resize-ne",
            We::TopRight,
            Re::TopRight,
            Cs::ResizeUpRightDownLeft,
            |d| d.top_0().right_0().size(px(C)),
        ),
        resize_handle(
            "resize-sw",
            We::BottomLeft,
            Re::BottomLeft,
            Cs::ResizeUpRightDownLeft,
            |d| d.bottom_0().left_0().size(px(C)),
        ),
        resize_handle(
            "resize-se",
            We::BottomRight,
            Re::BottomRight,
            Cs::ResizeUpLeftDownRight,
            |d| d.bottom_0().right_0().size(px(C)),
        ),
    ]
}

fn resize_handle(
    id: &'static str,
    native_edge: WindowResizeEdge,
    gpui_edge: ResizeEdge,
    cursor: CursorStyle,
    position: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> AnyElement {
    position(div().id(id).absolute().cursor(cursor))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            reset_blind_drag_click_guard();
            USER_RESIZE_ARMED.store(true, Ordering::Release);
            cx.stop_propagation();
            start_borderless_window_resize(native_edge, gpui_edge, window);
        })
        .into_any_element()
}

/// Returns `true` when the active GPUI viewport's visual dimensions have converged within `8px`
/// of `(target_w, target_h)`, guarding both growing and shrinking window handoffs against
/// offscreen/giant-frame flashes on compositors without a DWM freeze curtain.
pub(super) fn is_viewport_ready_for_target(
    viewport_visual_w: f32,
    viewport_visual_h: f32,
    target_w: f32,
    target_h: f32,
) -> bool {
    (viewport_visual_w - target_w).abs() <= 8.0 && (viewport_visual_h - target_h).abs() <= 8.0
}

#[cfg(test)]
mod tests {
    use super::is_viewport_ready_for_target;

    #[test]
    fn viewport_handoff_guard_blocks_offscreen_grow_and_giant_shrink_frames() {
        // Growing from 336x440 slim to 768x440 dual: must hold until resize lands.
        assert!(!is_viewport_ready_for_target(336.0, 440.0, 768.0, 440.0));
        assert!(is_viewport_ready_for_target(768.0, 440.0, 768.0, 440.0));

        // Shrinking from 768x440 dual to 336x440 slim: must stay locked until width shrinks.
        assert!(!is_viewport_ready_for_target(768.0, 440.0, 336.0, 440.0));
        assert!(is_viewport_ready_for_target(336.0, 440.0, 336.0, 440.0));
    }
}
