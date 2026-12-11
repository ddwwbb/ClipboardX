//! Slim <-> dual-pane spring drawer transitions, settings page cross-fades, global 280ms
//! theme palette interpolation, and VSync animation frame stepping.

use std::sync::Arc;
use std::time::Instant;

use cbx_model::{LayoutSpec, SettingsTab};
use cbx_shell_fsm::{DOCK_MARGIN_LOGICAL, SearchFocusTrigger, compute_slim_collapse_target};
use cbx_ui_primitives::{
    MotionSpec, SpringConfig, SpringState, ThemePalette, ThemeSignature, ease_out_expo_cubic,
    lerp_f32, request_active_input_promotion, sync_component_theme,
};
use gpui_kit::{Context, Window};

use crate::history::DrawerTransitionVisual;
use crate::platform_bridge::window_shadow_margin;
use crate::shell::effect_executor::{
    PanelPlaceSpec, place_panel_and_wait, sync_native_shadow_region,
};
use crate::shell::{ActivePage, AppWorkspaceView, PendingStageTransition, SettingsOpenTarget};

/// Deferred native window action executed atomically when a closing `ShellMorphAnim` reaches `1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum MorphCompletion {
    None,
    /// Shrinks the native window to `(target_width, target_height)` at `target_origin` after a
    /// zero-reflow pure-GPU shell morph (`Dual -> Slim`, `Settings -> Slim`, or custom widened slim).
    ShrinkToPanel {
        target_origin: Option<(i32, i32)>,
        target_width: f32,
        target_height: f32,
    },
}

/// Destination mode for atomic freeze-curtain drawer expansion (`Slim -> Dual` or `Slim -> Settings`).
#[derive(Debug, Clone, Copy)]
pub(super) enum AtomicDrawerExpandTarget {
    HistoryDual { animate: bool },
    Settings,
}

/// Continuous slim <-> dual drawer interpolation parameters carried by `ShellMorphAnim`.
#[derive(Debug, Clone, Copy)]
pub(super) struct FluidDrawerSpec {
    pub(super) from_open: f32,
    pub(super) to_open: f32,
    pub(super) slim_w: f32,
    pub(super) dual_w: f32,
}

/// Unified zero-reflow pure-GPU morph transition (`x`, `y`, `width`, `height`, `radius`, `opacity`)
/// shared across slim <-> dual and slim <-> settings transitions.
#[derive(Debug, Clone, Copy)]
pub(super) struct ShellMorphAnim {
    pub(super) from_x: f32,
    pub(super) from_y: f32,
    pub(super) from_w: f32,
    pub(super) from_h: f32,
    pub(super) from_r: f32,
    pub(super) to_x: f32,
    pub(super) to_y: f32,
    pub(super) to_w: f32,
    pub(super) to_h: f32,
    pub(super) to_r: f32,
    pub(super) inner_w: f32,
    pub(super) inner_h: f32,
    pub(super) fade_content: bool,
    pub(super) fluid_drawer: Option<FluidDrawerSpec>,
    pub(super) hold_at_start: bool,
    pub(super) completion: MorphCompletion,
    pub(super) spring: Option<SpringState>,
    pub(super) last_step_at: Instant,
    pub(super) started_at: Instant,
    pub(super) duration_ms: f32,
}

impl ShellMorphAnim {
    pub(super) fn new(
        from_rect: (f32, f32, f32, f32, f32),
        to_rect: (f32, f32, f32, f32, f32),
        inner_size: (f32, f32),
        now: Instant,
        duration_ms: f32,
    ) -> Self {
        Self {
            from_x: from_rect.0,
            from_y: from_rect.1,
            from_w: from_rect.2,
            from_h: from_rect.3,
            from_r: from_rect.4,
            to_x: to_rect.0,
            to_y: to_rect.1,
            to_w: to_rect.2,
            to_h: to_rect.3,
            to_r: to_rect.4,
            inner_w: inner_size.0,
            inner_h: inner_size.1,
            fade_content: false,
            fluid_drawer: None,
            hold_at_start: false,
            completion: MorphCompletion::None,
            spring: None,
            last_step_at: now,
            started_at: now,
            duration_ms,
        }
    }

    pub(super) fn with_fade(mut self, fade: bool) -> Self {
        self.fade_content = fade;
        self
    }

    pub(super) fn with_drawer(mut self, spec: FluidDrawerSpec) -> Self {
        self.fluid_drawer = Some(spec);
        self
    }

    pub(super) fn with_hold(mut self, hold: bool) -> Self {
        self.hold_at_start = hold;
        self
    }

    pub(super) fn with_completion(mut self, completion: MorphCompletion) -> Self {
        self.completion = completion;
        self
    }

    pub(super) fn with_spring(mut self, spring: SpringState) -> Self {
        self.spring = Some(spring);
        self
    }

    pub(super) fn release_hold(&mut self, now: Instant) {
        if self.hold_at_start {
            self.hold_at_start = false;
            self.started_at = now;
            self.last_step_at = now;
        }
    }

    /// Returns `true` when this morph grows into a full-size target viewport `(inner_w, inner_h)`
    /// larger than its starting shell box, so rendering must hold until the OS window resize lands.
    pub(super) fn expects_full_viewport(&self) -> bool {
        self.inner_w > self.from_w + 8.0 || self.inner_h > self.from_h + 8.0
    }

    fn lerp_frame(&self, p: f32, done: bool) -> (f32, f32, f32, f32, f32, f32, bool) {
        (
            lerp_f32(self.from_x, self.to_x, p),
            lerp_f32(self.from_y, self.to_y, p),
            lerp_f32(self.from_w, self.to_w, p),
            lerp_f32(self.from_h, self.to_h, p),
            lerp_f32(self.from_r, self.to_r, p),
            p,
            done,
        )
    }

    pub(super) fn raw_progress(&self, now: Instant) -> f32 {
        if self.hold_at_start {
            return 0.0;
        }
        (now.saturating_duration_since(self.started_at).as_secs_f32() * 1000.0 / self.duration_ms)
            .clamp(0.0, 1.0)
    }

    /// Evaluates the current spring velocity (in normalized progress units/sec) for seamless
    /// momentum inheritance when reversing an in-flight drawer transition.
    pub(super) fn current_velocity(&self, now: Instant) -> f32 {
        if self.hold_at_start {
            return 0.0;
        }
        if let Some(mut spring) = self.spring {
            let dt = now
                .saturating_duration_since(self.last_step_at)
                .as_secs_f32();
            if dt > 0.0 {
                spring.step(dt);
            }
            return spring.velocity;
        }
        0.0
    }

    /// Advances the optional physical spring in-place up to `now` and returns the sampled frame.
    pub(super) fn advance(&mut self, now: Instant) -> (f32, f32, f32, f32, f32, f32, bool) {
        if self.hold_at_start {
            self.last_step_at = now;
            return self.lerp_frame(0.0, false);
        }
        if let Some(spring) = self.spring.as_mut() {
            let dt = now
                .saturating_duration_since(self.last_step_at)
                .as_secs_f32();
            self.last_step_at = now;
            let p = spring.step(dt).clamp(0.0, 1.0);
            let done = spring.is_settled()
                || now.saturating_duration_since(self.started_at).as_secs_f32() >= 1.2;
            return self.lerp_frame(p, done);
        }
        self.sample(now)
    }

    pub(super) fn sample(&self, now: Instant) -> (f32, f32, f32, f32, f32, f32, bool) {
        if self.hold_at_start {
            return self.lerp_frame(0.0, false);
        }
        if let Some(mut spring) = self.spring {
            let dt = now
                .saturating_duration_since(self.last_step_at)
                .as_secs_f32();
            let p = if dt > 0.0 {
                spring.step(dt).clamp(0.0, 1.0)
            } else {
                spring.position.clamp(0.0, 1.0)
            };
            let done = spring.is_settled()
                || now.saturating_duration_since(self.started_at).as_secs_f32() >= 1.2;
            return self.lerp_frame(p, done);
        }
        let raw = self.raw_progress(now);
        self.lerp_frame(ease_out_expo_cubic(raw), raw >= 1.0)
    }

    pub(super) fn sample_drawer_visual(&self, now: Instant) -> Option<DrawerTransitionVisual> {
        let spec = self.fluid_drawer?;
        let (_, _, cur_w, _, _, p, _) = self.sample(now);
        Some(DrawerTransitionVisual {
            open: lerp_f32(spec.from_open, spec.to_open, p).clamp(0.0, 1.0),
            current_w: cur_w,
            slim_w: spec.slim_w,
            dual_w: spec.dual_w,
        })
    }
}

/// Bidirectional spring-driven main-panel <-> settings page transition.
#[derive(Debug, Clone, Copy)]
pub(super) struct PageTransition {
    pub(super) to_settings: bool,
    pub(super) spring: SpringState,
    pub(super) last_step_at: Instant,
    pub(super) started_at: Instant,
}

impl PageTransition {
    pub(super) fn new(to_settings: bool, now: Instant) -> Self {
        Self {
            to_settings,
            spring: SpringState::new(0.0, 1.0, SpringConfig::popover()),
            last_step_at: now,
            started_at: now,
        }
    }

    pub(super) fn advance(&mut self, now: Instant) -> bool {
        let dt = now
            .saturating_duration_since(self.last_step_at)
            .as_secs_f32();
        self.last_step_at = now;
        let _ = self.spring.step(dt);
        self.spring.is_settled()
            || now.saturating_duration_since(self.started_at).as_secs_f32() >= 0.6
    }

    pub(super) fn sample_progress(&self, now: Instant) -> f32 {
        let mut spring = self.spring;
        let dt = now
            .saturating_duration_since(self.last_step_at)
            .as_secs_f32();
        if dt > 0.0 {
            spring.step(dt).clamp(0.0, 1.0)
        } else {
            spring.position.clamp(0.0, 1.0)
        }
    }
}

/// Global 280ms theme color cross-fade.
#[derive(Debug, Clone)]
pub(super) struct ThemeTransition {
    pub(super) from: ThemePalette,
    pub(super) to: ThemePalette,
    pub(super) started_at: Instant,
    pub(super) duration_ms: f32,
}

impl AppWorkspaceView {
    pub(super) fn has_active_animations(&self) -> bool {
        self.shell_morph.is_some()
            || self.theme_transition.is_some()
            || self.page_transition.is_some()
    }

    /// Schedules a VSync-aligned `window.on_next_frame` callback to step active animations.
    pub(super) fn schedule_animation_frame(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if self.frame_scheduled || !self.has_active_animations() {
            return;
        }
        self.frame_scheduled = true;
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = weak.update(cx, |ws, cx| {
                ws.frame_scheduled = false;
                ws.step_animations(window, cx);
            });
        });
    }

    /// Advances all active VSync shell animations, propagates interpolated theme state
    /// safely outside `render`, and executes completion transitions atomically.
    pub(super) fn step_animations(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let now = Instant::now();

        if let Some(tr) = &self.theme_transition {
            let raw_t = (now.saturating_duration_since(tr.started_at).as_secs_f32() * 1000.0
                / tr.duration_ms)
                .clamp(0.0, 1.0);
            let current = ThemePalette::lerp(&tr.from, &tr.to, ease_out_expo_cubic(raw_t));
            self.rendered_palette = current.clone();
            self.history
                .update(cx, |h, cx| h.set_animated_palette(current.clone(), cx));
            if let Some(settings) = &self.settings {
                settings.update(cx, |s, cx| s.set_animated_palette(current, cx));
            }
            if raw_t >= 1.0 {
                self.theme_transition = None;
            }
        }

        if let Some(mut morph) = self.shell_morph {
            let (_, _, _, _, _, _, done) = morph.advance(now);
            if !done {
                if let Some(drawer_vis) = morph.sample_drawer_visual(now) {
                    self.history
                        .update(cx, |h, cx| h.set_drawer_transition(Some(drawer_vis), cx));
                }
                self.shell_morph = Some(morph);
            } else {
                self.shell_morph = None;
                if morph.fluid_drawer.is_some() {
                    self.history
                        .update(cx, |h, cx| h.set_drawer_transition(None, cx));
                }
                match morph.completion {
                    MorphCompletion::None => {}
                    MorphCompletion::ShrinkToPanel {
                        target_origin,
                        target_width,
                        target_height,
                    } => {
                        self.finish_shrink_to_panel(
                            morph,
                            target_origin,
                            (target_width, target_height),
                            window,
                            cx,
                        );
                    }
                }
            }
        }

        if let Some(mut tr) = self.page_transition {
            if tr.advance(now) {
                self.page_transition = None;
                if !tr.to_settings && self.page == ActivePage::History {
                    self.settings = None;
                }
            } else {
                self.page_transition = Some(tr);
            }
        }

        if self.has_active_animations() {
            self.schedule_animation_frame(window, cx);
        }
        cx.notify();
    }

    /// Performs a zero-reflow pure-GPU `ShellMorphAnim` drawer toggle between slim and dual-pane
    /// modes (`180ms`), supporting edge-docked atomic freeze-curtain handoffs, mid-animation
    /// seamless momentum reversals, high-DPI physical metrics, and custom width preservation.
    pub fn toggle_compact_animated(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.page != ActivePage::History {
            return;
        }
        self.commit_user_resize_if_armed(window, cx);
        let now = Instant::now();
        let interrupted_morph = self.shell_morph.map(|m| (m, m.sample(now)));
        let target_slim = !self.history.read(cx).is_slim();

        let cfg = self.runtime.snapshot_config();
        let cur_h = self.current_visual_height(window);
        let scale = window.scale_factor().max(0.5);
        let edge_margin_phys = (DOCK_MARGIN_LOGICAL * scale).round() as i32;
        let dual_w = self.dual_width();
        let slim_w = self.slim_width();
        let r = LayoutSpec::WINDOW_RADIUS;

        // Fast-path seamless reversal when clicking toggle mid-shrink (`is_slim` was already
        // committed to `true` at frame 0, so `!target_slim` reverses smoothly back to dual-pane).
        if !target_slim
            && let Some((m, (mx, my, mw, mh, mr, _, _))) = interrupted_morph
            && !m.hold_at_start
            && matches!(m.completion, MorphCompletion::ShrinkToPanel { .. })
        {
            let _ = self.cancel_pending_geometry();
            let target_w = m.from_w.max(mw);
            let total_span = (target_w - m.to_w).abs().max(1.0);
            let remaining_span = (target_w - mw).abs().max(1.0);
            let remaining_ratio = (remaining_span / total_span).clamp(0.38, 1.0);
            let from_open = m.sample_drawer_visual(now).map_or(0.5, |d| d.open);
            let spec_slim_w = m.fluid_drawer.map_or(slim_w, |f| f.slim_w);
            let old_span = (m.to_w - m.from_w).abs();
            let inherited_vel =
                (-m.current_velocity(now) * old_span / remaining_span).clamp(-12.0, 12.0);
            let morph = ShellMorphAnim::new(
                (mx, my, mw, mh, mr),
                (0.0, 0.0, target_w, cur_h, r),
                (m.inner_w, cur_h),
                now,
                (MotionSpec::DRAWER_EXPAND_MS * remaining_ratio).max(70.0),
            )
            .with_drawer(FluidDrawerSpec {
                from_open,
                to_open: 1.0,
                slim_w: spec_slim_w,
                dual_w: target_w,
            })
            .with_spring(SpringState::with_velocity(
                0.0,
                1.0,
                inherited_vel,
                SpringConfig::drawer(),
            ));
            let initial_vis = morph.sample_drawer_visual(now);
            self.history.update(cx, |h, cx| {
                h.apply_slim_mode(false, window, cx);
                h.set_drawer_transition(initial_vis, cx);
            });
            self.shell_morph = Some(morph);
            self.schedule_animation_frame(window, cx);
            cx.notify();
            return;
        }

        let geom_token = self.cancel_pending_geometry();
        self.history
            .update(cx, |h, cx| h.set_drawer_transition(None, cx));
        let platform = Arc::clone(&self.runtime.platform);

        if !target_slim {
            let (pre_origin, phys_start_w, phys_start_h, start_slim_w) =
                Self::current_physical_visual_metrics(window, slim_w, cur_h, scale);
            let phys_w = (dual_w * scale).round() as i32;
            let work_area = platform.display.main_window_monitor_work_area();

            if dual_w < start_slim_w - 0.5 && cfg.smooth_collapse_animation {
                let (target_origin, to_x, to_y) = if let Some(cur_origin) = pre_origin {
                    let (tx, ty, lx, ly) = compute_slim_collapse_target(
                        cur_origin,
                        None,
                        None,
                        work_area,
                        (phys_start_w, phys_w, phys_start_h, edge_margin_phys),
                        scale,
                    );
                    (Some((tx, ty)), lx, ly)
                } else {
                    (None, 0.0, 0.0)
                };
                self.pre_expand_origin = pre_origin;
                self.expanded_settled_origin = target_origin;
                let morph = ShellMorphAnim::new(
                    (0.0, 0.0, start_slim_w, cur_h, r),
                    (to_x, to_y, dual_w, cur_h, r),
                    (start_slim_w, cur_h),
                    now,
                    MotionSpec::DRAWER_EXPAND_MS,
                )
                .with_drawer(FluidDrawerSpec {
                    from_open: 0.0,
                    to_open: 1.0,
                    slim_w: start_slim_w,
                    dual_w,
                })
                .with_completion(MorphCompletion::ShrinkToPanel {
                    target_origin,
                    target_width: dual_w,
                    target_height: cur_h,
                })
                .with_spring(SpringState::new(0.0, 1.0, SpringConfig::drawer()));
                let initial_vis = morph.sample_drawer_visual(now);
                self.history.update(cx, |h, cx| {
                    h.apply_slim_mode(false, window, cx);
                    h.set_drawer_transition(initial_vis, cx);
                });
                self.shell_morph = Some(morph);
                self.schedule_animation_frame(window, cx);
                cx.notify();
                return;
            }

            self.spawn_atomic_drawer_expand(
                geom_token,
                cur_h,
                AtomicDrawerExpandTarget::HistoryDual {
                    animate: cfg.smooth_collapse_animation,
                },
                window,
                cx,
            );
        } else {
            let win_handle = window.window_handle();
            let (cur_origin, phys_dual_w, phys_cur_h, start_dual_w) =
                Self::current_physical_visual_metrics(window, dual_w, cur_h, scale);
            let phys_slim_w = (slim_w * scale).round() as i32;
            let phys_h = (cur_h * scale).round() as i32;
            let work_area = platform.display.main_window_monitor_work_area();
            let (target_origin, to_x, to_y) = if let Some(origin) = cur_origin {
                let (tx, ty, lx, ly) = compute_slim_collapse_target(
                    origin,
                    self.expanded_settled_origin,
                    self.pre_expand_origin,
                    work_area,
                    (phys_dual_w, phys_slim_w, phys_cur_h, edge_margin_phys),
                    scale,
                );
                (Some((tx, ty)), lx, ly)
            } else {
                (None, 0.0, 0.0)
            };
            self.pre_expand_origin = None;
            self.expanded_settled_origin = None;

            // Commit slim domain state and persisted compact flag synchronously at frame 0 so
            // collapsing into the mini-capsule mid-animation never loses the slim transition.
            self.history
                .update(cx, |h, cx| h.apply_slim_mode(true, window, cx));

            if !cfg.smooth_collapse_animation {
                self.pending_stage_transition = PendingStageTransition::ShrinkingToPanel;
                let needs_curtain = to_x.abs() > 0.5
                    || to_y.abs() > 0.5
                    || cur_origin
                        .zip(target_origin)
                        .is_some_and(|((cx0, cy0), (tx, ty))| {
                            (cx0 - tx).abs() > 1 || (cy0 - ty).abs() > 1
                        });
                self.window_geom_task = Some(cx.spawn(async move |this, cx| {
                    let still_valid = this
                        .read_with(cx, |ws, _| ws.geom_gen == geom_token)
                        .unwrap_or(false);
                    if !still_valid {
                        return;
                    }
                    let transition_guard = if needs_curtain {
                        cur_origin.map(|(cx0, cy0)| {
                            platform.enter_atomic_window_transition(
                                cx0,
                                cy0,
                                phys_dual_w,
                                phys_cur_h,
                                false,
                            )
                        })
                    } else {
                        None
                    };
                    let mut post_resize_baseline = 0u64;
                    let _ = win_handle.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |ws, cx| {
                            if ws.geom_gen == geom_token {
                                post_resize_baseline = ws.render_count;
                                cx.notify();
                            }
                        });
                        window.refresh();
                    });
                    if !place_panel_and_wait(
                        &this,
                        win_handle,
                        platform.as_ref(),
                        PanelPlaceSpec {
                            geom_token,
                            baseline_render: post_resize_baseline,
                            scale,
                            exact_origin: target_origin,
                            fallback_origin: target_origin,
                            phys_size: (phys_slim_w, phys_h),
                            logical_size: (slim_w, cur_h),
                            edge_margin_phys,
                        },
                        cx,
                    )
                    .await
                    {
                        return;
                    }
                    if let Some(guard) = transition_guard {
                        guard.finish_after_paint();
                    }
                    let _ = win_handle.update(cx, |_, _, cx| {
                        let _ = this.update(cx, |ws, _| {
                            if ws.geom_gen == geom_token {
                                ws.pending_stage_transition = PendingStageTransition::None;
                            }
                        });
                    });
                }));
                return;
            }

            let (from_rect, from_open, duration_ms, inherited_vel) = match interrupted_morph {
                Some((m, (mx, my, mw, mh, mr, _, _)))
                    if !m.hold_at_start && matches!(m.completion, MorphCompletion::None) =>
                {
                    let total_span = (start_dual_w - slim_w).abs().max(1.0);
                    let remaining_span = (mw - slim_w).abs().max(1.0);
                    let remaining_ratio = (remaining_span / total_span).clamp(0.38, 1.0);
                    let cur_open = m.sample_drawer_visual(now).map_or(0.5, |d| d.open);
                    let old_span = (m.to_w - m.from_w).abs();
                    let vel =
                        (-m.current_velocity(now) * old_span / remaining_span).clamp(-12.0, 12.0);
                    (
                        (mx, my, mw, mh, mr),
                        cur_open,
                        (MotionSpec::DRAWER_COLLAPSE_MS * remaining_ratio).max(70.0),
                        vel,
                    )
                }
                _ => (
                    (0.0, 0.0, start_dual_w, cur_h, r),
                    1.0,
                    MotionSpec::DRAWER_COLLAPSE_MS,
                    0.0,
                ),
            };

            let morph = ShellMorphAnim::new(
                from_rect,
                (to_x, to_y, slim_w, cur_h, r),
                (start_dual_w, cur_h),
                now,
                duration_ms,
            )
            .with_drawer(FluidDrawerSpec {
                from_open,
                to_open: 0.0,
                slim_w,
                dual_w: start_dual_w,
            })
            .with_completion(MorphCompletion::ShrinkToPanel {
                target_origin,
                target_width: slim_w,
                target_height: cur_h,
            })
            .with_spring(SpringState::with_velocity(
                0.0,
                1.0,
                inherited_vel,
                SpringConfig::drawer(),
            ));
            let initial_vis = morph.sample_drawer_visual(now);
            self.history
                .update(cx, |h, cx| h.set_drawer_transition(initial_vis, cx));
            self.shell_morph = Some(morph);
            self.schedule_animation_frame(window, cx);
            cx.notify();
        }
    }

    pub(super) fn start_page_transition(
        &mut self,
        to_settings: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if to_settings {
            let _ = self.dismiss_transient_popovers(cx);
        }
        self.page_transition = Some(PageTransition::new(to_settings, Instant::now()));
        self.schedule_animation_frame(window, cx);
        cx.notify();
    }

    /// Triggers a `280ms` VSync-driven global `ThemePalette::lerp` cross-fade.
    pub(super) fn sync_theme_transition(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cfg = self.runtime.snapshot_config();
        let next_sig = ThemeSignature::from_config(&cfg, window.appearance());
        if next_sig == self.active_theme_sig {
            return;
        }
        self.active_theme_sig = next_sig;
        let from = self.rendered_palette.clone();
        let to = ThemePalette::resolve_for_config(&cfg, window.appearance());
        sync_component_theme(&to, Some(window), cx);

        self.theme_transition = Some(ThemeTransition {
            from,
            to,
            started_at: Instant::now(),
            duration_ms: MotionSpec::THEME_CROSSFADE_MS,
        });
        self.schedule_animation_frame(window, cx);
        cx.notify();
    }

    /// Transitions from the history panel into the inline Settings center for `target`, expanding
    /// slim width to dual width while strictly preserving the user's current window height.
    pub(super) fn open_settings_target(
        &mut self,
        target: SettingsOpenTarget,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.page == ActivePage::Settings {
            if let Some(settings_view) = &self.settings {
                settings_view.update(cx, |s, cx| match target {
                    SettingsOpenTarget::Default => {}
                    SettingsOpenTarget::Tab(tab) => s.select_tab(tab, cx),
                });
            }
            return;
        }
        self.commit_user_resize_if_armed(window, cx);
        request_active_input_promotion();
        self.runtime
            .platform
            .input
            .set_passive_overlay_key_capture(false);
        self.runtime
            .platform
            .window_frame
            .set_main_window_no_activate_click(false);
        let slim_now = self.history.read(cx).is_slim();
        self.was_slim_before_settings = slim_now;
        let geom_token = self.cancel_pending_geometry();
        self.is_focused = true;

        let cur_h = self.current_visual_height(window);
        let cur_visual_w = f32::from(window.viewport_size().width) - window_shadow_margin() * 2.0;
        let rendered_palette = self.rendered_palette.clone();
        let settings_view = self.ensure_settings_view(window, cx);
        settings_view.update(cx, |s, cx| {
            match target {
                SettingsOpenTarget::Default => s.refresh_active_tab_metrics(),
                SettingsOpenTarget::Tab(tab) => s.select_tab(tab, cx),
            }
            s.set_animated_palette(rendered_palette, cx);
            s.focus_self(window, cx);
        });

        if slim_now || cur_visual_w < self.dual_width() {
            self.spawn_atomic_drawer_expand(
                geom_token,
                cur_h,
                AtomicDrawerExpandTarget::Settings,
                window,
                cx,
            );
        } else {
            self.pre_settings_origin = None;
            self.settings_settled_origin = None;
            sync_native_shadow_region(window, LayoutSpec::WINDOW_RADIUS);
            self.page = ActivePage::Settings;
            self.start_page_transition(true, window, cx);
            cx.notify();
        }
    }

    /// Opens the inline Settings center on an optional `target_tab`, preserving current window height.
    pub fn open_settings(
        &mut self,
        target_tab: Option<SettingsTab>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let target = match target_tab {
            Some(tab) => SettingsOpenTarget::Tab(tab),
            None => SettingsOpenTarget::Default,
        };
        self.open_settings_target(target, window, cx);
    }

    /// Exits the inline Settings center back to the history panel, restoring slim geometry
    /// smoothly when Settings was entered from slim single-column mode.
    pub fn exit_settings(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.page == ActivePage::History {
            return;
        }
        self.commit_user_resize_if_armed(window, cx);
        self.page = ActivePage::History;
        self.is_focused = true;

        let cur_h = self.current_visual_height(window);
        let slim_restore = self.history.read(cx).is_slim();
        let need_refresh = self.history_snapshot_dirty;
        self.history_snapshot_dirty = false;
        let palette = self.rendered_palette.clone();
        self.history.update(cx, |h, cx| {
            h.set_animated_palette(palette, cx);
            if need_refresh {
                h.refresh_items(cx);
            }
            h.focus_for_trigger(SearchFocusTrigger::PanelSummonOrRestore, window, cx);
        });

        if self.was_slim_before_settings || slim_restore {
            let dual_w = self.dual_width();
            let slim_w = self.slim_width();
            let scale = window.scale_factor().max(0.5);
            let (cur_origin, phys_dual_w, phys_cur_h, start_dual_w) =
                Self::current_physical_visual_metrics(window, dual_w, cur_h, scale);
            let phys_slim_w = (slim_w * scale).round() as i32;
            let phys_margin = (DOCK_MARGIN_LOGICAL * scale).round() as i32;
            let work_area = self
                .runtime
                .platform
                .display
                .main_window_monitor_work_area();
            let (target_origin, to_x, to_y) = if let Some(origin) = cur_origin {
                let (tx, ty, lx, ly) = compute_slim_collapse_target(
                    origin,
                    self.settings_settled_origin,
                    self.pre_settings_origin,
                    work_area,
                    (phys_dual_w, phys_slim_w, phys_cur_h, phys_margin),
                    scale,
                );
                (Some((tx, ty)), lx, ly)
            } else {
                (None, 0.0, 0.0)
            };
            self.was_slim_before_settings = false;
            self.pre_settings_origin = None;
            self.settings_settled_origin = None;
            let r = LayoutSpec::WINDOW_RADIUS;
            self.shell_morph = Some(
                ShellMorphAnim::new(
                    (0.0, 0.0, start_dual_w, cur_h, r),
                    (to_x, to_y, slim_w, cur_h, r),
                    (slim_w, cur_h),
                    Instant::now(),
                    MotionSpec::DRAWER_COLLAPSE_MS,
                )
                .with_fade(true)
                .with_completion(MorphCompletion::ShrinkToPanel {
                    target_origin,
                    target_width: slim_w,
                    target_height: cur_h,
                })
                .with_spring(SpringState::new(0.0, 1.0, SpringConfig::drawer())),
            );
            self.schedule_animation_frame(window, cx);
            cx.notify();
        } else {
            self.was_slim_before_settings = false;
            self.pre_settings_origin = None;
            self.settings_settled_origin = None;
            sync_native_shadow_region(window, LayoutSpec::WINDOW_RADIUS);
            self.start_page_transition(false, window, cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn shell_morph_interpolates_offsets_dimensions_and_radius_smoothly() {
        let start = Instant::now();
        let morph = ShellMorphAnim::new(
            (
                432.0,
                0.0,
                LayoutSpec::WINDOW_SLIM_WIDTH,
                LayoutSpec::WINDOW_HEIGHT,
                LayoutSpec::WINDOW_RADIUS,
            ),
            (
                0.0,
                0.0,
                LayoutSpec::WINDOW_DUAL_WIDTH,
                LayoutSpec::WINDOW_HEIGHT,
                LayoutSpec::WINDOW_RADIUS,
            ),
            (LayoutSpec::WINDOW_DUAL_WIDTH, LayoutSpec::WINDOW_HEIGHT),
            start,
            MotionSpec::DRAWER_EXPAND_MS,
        )
        .with_fade(true);

        let (x0, y0, w0, h0, r0, p0, done0) = morph.sample(start);
        assert_eq!(
            (x0, y0, w0, h0, r0, p0, done0),
            (
                432.0,
                0.0,
                LayoutSpec::WINDOW_SLIM_WIDTH,
                LayoutSpec::WINDOW_HEIGHT,
                LayoutSpec::WINDOW_RADIUS,
                0.0,
                false
            )
        );

        let (xm, ym, wm, hm, rm, pm, donem) = morph.sample(start + Duration::from_millis(90));
        assert!(xm > 0.0 && xm < 432.0);
        assert_eq!(ym, 0.0);
        assert!(wm > LayoutSpec::WINDOW_SLIM_WIDTH && wm < LayoutSpec::WINDOW_DUAL_WIDTH);
        assert_eq!(hm, LayoutSpec::WINDOW_HEIGHT);
        assert_eq!(rm, LayoutSpec::WINDOW_RADIUS);
        assert!(pm > 0.85 && pm < 1.0);
        assert!(!donem);

        let (x1, y1, w1, h1, r1, p1, done1) = morph.sample(start + Duration::from_millis(240));
        assert_eq!(
            (x1, y1, w1, h1, r1, p1, done1),
            (
                0.0,
                0.0,
                LayoutSpec::WINDOW_DUAL_WIDTH,
                LayoutSpec::WINDOW_HEIGHT,
                LayoutSpec::WINDOW_RADIUS,
                1.0,
                true
            )
        );
    }

    #[test]
    fn drawer_expand_spring_holds_until_release_then_expands_and_settles() {
        let start = Instant::now();
        let slim_w = LayoutSpec::WINDOW_SLIM_WIDTH;
        let dual_w = LayoutSpec::WINDOW_DUAL_WIDTH;
        let target_h = LayoutSpec::WINDOW_HEIGHT;
        let mut morph = ShellMorphAnim::new(
            (
                dual_w - slim_w,
                0.0,
                slim_w,
                target_h,
                LayoutSpec::WINDOW_RADIUS,
            ),
            (0.0, 0.0, dual_w, target_h, LayoutSpec::WINDOW_RADIUS),
            (dual_w, target_h),
            start,
            MotionSpec::DRAWER_EXPAND_MS,
        )
        .with_drawer(FluidDrawerSpec {
            from_open: 0.0,
            to_open: 1.0,
            slim_w,
            dual_w,
        })
        .with_hold(true)
        .with_spring(SpringState::new(0.0, 1.0, SpringConfig::drawer()));

        assert!(morph.expects_full_viewport());

        let ready = start + Duration::from_millis(100);
        let (_, _, w, h, _, progress, done) = morph.sample(ready);
        assert_eq!((w, h, progress, done), (slim_w, target_h, 0.0, false));

        morph.release_hold(ready);
        let mut t = ready;
        let mut prev_open = 0.0_f32;
        let mut settled = false;
        for _ in 0..35 {
            t += Duration::from_millis(16);
            let (_, _, wm, _, _, p, done) = morph.advance(t);
            let open = morph.sample_drawer_visual(t).map_or(0.0, |d| d.open);
            assert!(
                open >= prev_open - 1e-4,
                "drawer expand spring regressed: {open} < {prev_open}"
            );
            assert!(wm >= slim_w - 0.5 && wm <= dual_w + 0.5);
            prev_open = open;
            if done {
                settled = true;
                assert!((p - 1.0).abs() < 1e-2);
                break;
            }
        }
        assert!(settled, "drawer spring must settle cleanly within 560ms");
        assert!(morph.sample_drawer_visual(t).map_or(0.0, |d| d.open) >= 0.99);
    }
}
