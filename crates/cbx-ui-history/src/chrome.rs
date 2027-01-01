//! Top search toolbar, product-specific spring filter track, software update banner,
//! status/keycap footer bar, and transient undoable Toast overlay for [`HistoryPanel`].

#[path = "chrome_footer.rs"]
mod chrome_footer;

#[path = "chrome_topbar.rs"]
mod chrome_topbar;

use std::rc::Rc;

use cbx_domain::{DsType, FilterTab, VaultUnlockPolicy};
use cbx_ui_primitives::{
    AppIcon, ThemePalette, app_icon, damped_chrome_font_scale, fpx, inter_font_family,
    is_blind_dragging, reset_blind_drag_click_guard, spx, was_blind_drag_consumed,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FontWeight, Hsla, MouseButton, SharedString, Window, div,
    px, relative,
};

use cbx_ipc::host::UpdateStatus;
use cbx_ui_core::platform_bridge::{primary_modifier_is_command, ui_weight_bold};

use super::topbar_tooltips::{TopbarTooltipContext, TopbarTooltipSpec, attach_topbar_tooltip};
use super::{HistoryPanel, PanelRequest};

pub(super) struct PanelChromeCtx<'a> {
    pub(super) palette: &'a ThemePalette,
    pub(super) drawer_open: f32,
    pub(super) in_drawer_transition: bool,
    pub(super) extra_chrome_opacity: f32,
    pub(super) slim_visual: bool,
    pub(super) is_accounts: bool,
    pub(super) vault_unlocked: bool,
    pub(super) vault_policy: VaultUnlockPolicy,
    pub(super) vault_timeout_minutes: u32,
    pub(super) is_paused: bool,
    pub(super) search_focused: bool,
    pub(super) animate: bool,
    pub(super) mask_sensitive: bool,
    pub(super) is_compact_single_line: bool,
    pub(super) has_update_badge: bool,
    pub(super) ui_scale: f32,
    pub(super) font_scale: f32,
    pub(super) left_list_width: f32,
    pub(super) body_gap: f32,
    pub(super) pad_top: f32,
    pub(super) pad_bottom: f32,
    pub(super) body_px: f32,
    pub(super) outer_gap: f32,
    pub(super) vibrancy: bool,
}

/// The leading edge follows the spring, while the trailing edge lags by at most
/// one third of a segment. Both edges remain inside the track during reversals.
fn pill_bounds(position: f32, velocity: f32, count: usize) -> (f32, f32) {
    let n = count.max(1) as f32;
    let start = position.clamp(0.0, n - 1.0);
    let trail = (velocity * 0.016).clamp(-0.33, 0.33);
    let left = (start - trail.max(0.0)).max(0.0);
    let right = (start + 1.0 - trail.min(0.0)).min(n);
    (left / n, (right - left) / n)
}

impl HistoryPanel {
    pub(super) fn render_top_bar(
        &self,
        ctx: &PanelChromeCtx<'_>,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let drawer_open = ctx.drawer_open;
        let in_transition = ctx.in_drawer_transition;
        let extra_opacity = ctx.extra_chrome_opacity;
        let slim_visual = ctx.slim_visual;
        let ui_scale = ctx.ui_scale;
        let has_update_badge = ctx.has_update_badge;

        let bar_h = spx(ui_scale, 26.0);
        let ctrl_r = bar_h * 0.5;

        let primary_is_cmd = primary_modifier_is_command();

        let tooltip_ctx = TopbarTooltipContext {
            window_pinned: self.window_pinned,
            toolbox_open: self.toolbox_popover_open,
            slim_visual,
            has_update_badge,
            primary_is_command: primary_is_cmd,
        };
        let btn_metrics = TopbarBtnMetrics {
            box_sz: bar_h,
            radius_px: ctrl_r,
            ui_scale,
        };

        let brand_pin_slot = self.render_brand_pin_slot(ctx, tooltip_ctx, cx);

        let search_box = self.render_topbar_search_box(ctx, cx);

        let sync_ui = self.ports.sync().webdav_sync_ui_snapshot();
        let sync_has_error = sync_ui.enabled_and_configured
            && sync_ui
                .last_status
                .as_ref()
                .is_some_and(|s| s.last_error.is_some());
        let (toolbox_btn, compact_btn) = self.render_toolbox_and_compact_buttons(
            ctx,
            btn_metrics,
            tooltip_ctx,
            has_update_badge,
            sync_has_error,
            cx,
        );

        // Single-column slim top bar: Brand(26) + Search(flex_1) + [Toolbox][ExpandSidebar]
        if slim_visual && !in_transition {
            return div()
                .w_full()
                .h(px(bar_h))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(spx(ui_scale, 6.0)))
                .child(brand_pin_slot)
                .child(search_box)
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(spx(ui_scale, 6.0)))
                        .child(toolbox_btn)
                        .child(compact_btn),
                )
                .into_any_element();
        }

        // Dual-pane aligned top bar: TopLeft(exact left_list_width) + gap(body_gap) + TopRight(flex_1)
        let status_left: AnyElement =
            self.render_top_left_status(ctx, &sync_ui, sync_has_error, cx);

        let (settings_btn, close_btn) =
            self.render_right_tool_buttons(ctx, btn_metrics, tooltip_ctx, has_update_badge, cx);

        let dual_tools_4 = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(spx(ui_scale, 4.0)))
            .child(toolbox_btn)
            .child(compact_btn)
            .child(settings_btn)
            .child(close_btn);

        let top_left = div()
            .w(px(ctx.left_list_width))
            .flex_shrink_0()
            .h(px(bar_h))
            .flex()
            .items_center()
            .gap(px(spx(ui_scale, 6.0)))
            .child(brand_pin_slot)
            .child(search_box);

        let top_right = div()
            .flex_1()
            .min_w_0()
            .h(px(bar_h))
            .pl(px(spx(ui_scale, 4.0)))
            .overflow_hidden()
            .when(in_transition, |el| el.opacity(extra_opacity))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(spx(ui_scale, 6.0)))
            .child(status_left)
            .child(dual_tools_4);

        div()
            .w_full()
            .h(px(bar_h))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(ctx.body_gap))
            .child(top_left)
            .when(drawer_open > 0.01, |el| el.child(top_right))
            .into_any_element()
    }

    pub(super) fn render_filter_strip(
        &self,
        ctx: &PanelChromeCtx<'_>,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let palette = ctx.palette;
        let ui_scale = ctx.ui_scale;

        let track_h = spx(ui_scale, 26.0);
        let track_pad = spx(ui_scale, 2.5);
        let (active_pill_bg, active_pill_border, active_pill_ink) =
            crate::shared_ui::active_nav_pill_colors(palette);
        let chrome_font = damped_chrome_font_scale(ctx.font_scale);
        let font_sz = fpx(ui_scale, chrome_font, DsType::CAPTION_PX);
        let line_h = fpx(ui_scale, chrome_font, DsType::CAPTION_LH);

        // Tokens stays last in keyboard navigation but sits outside the history selection track.
        let (history_tabs, show_tokens) = match FilterTab::visible_tabs(self.filter_policy()) {
            [history @ .., FilterTab::Tokens] => (history, true),
            tabs => (tabs, false),
        };
        let tokens_active = self.active_tab == FilterTab::Tokens;
        let (left, width) = pill_bounds(
            self.tab_spring.position,
            self.tab_spring.velocity,
            history_tabs.len(),
        );

        let selected_pill = |left, width| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(left))
                .w(relative(width))
                .rounded_full()
                .bg(active_pill_bg)
                .border_1()
                .border_color(active_pill_border)
                .shadow(palette.segmented_pill_shadows())
        };
        let tab_button = |tab: FilterTab| {
            let active = self.active_tab == tab;
            let label = cbx_config::t!(tab.i18n_key()).to_string();
            let ink = if active {
                active_pill_ink
            } else {
                palette.text_secondary
            };
            let button = div()
                .id(SharedString::from(format!("tab-{}", tab.i18n_key())))
                .debug_selector(move || format!("tab-{}", tab.i18n_key()))
                .cursor_pointer()
                .flex_1()
                .min_w_0()
                .h_full()
                .rounded_full()
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(font_sz))
                .line_height(px(line_h))
                .text_color(ink)
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .when(!active, |el| {
                    el.hover(|s| s.bg(palette.text_muted.opacity(0.09)))
                })
                .on_mouse_down(MouseButton::Left, |_, _, _| reset_blind_drag_click_guard())
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        if is_blind_dragging() || was_blind_drag_consumed() {
                            return;
                        }
                        let was_tokens = this.active_tab == FilterTab::Tokens;
                        this.switch_filter_tab(tab, cx);
                        if tab == FilterTab::Tokens {
                            this.focus_panel_host(window, cx);
                        } else if was_tokens {
                            this.focus_search_in_place(window, cx);
                        }
                    }),
                );
            // Keep narrow segments legible in locales with long labels.
            if label.is_ascii() && label.len() > 5 {
                let icon = match tab {
                    FilterTab::Favorites => cbx_ui_primitives::KitIcon::Star,
                    FilterTab::Accounts | FilterTab::Tokens => cbx_ui_primitives::KitIcon::KeyRound,
                    _ => return button.child(div().truncate().child(label)),
                };
                attach_topbar_tooltip(
                    button.child(cbx_ui_primitives::kit_icon(icon, spx(ui_scale, 13.0), ink)),
                    TopbarTooltipSpec {
                        label,
                        shortcut: None,
                    },
                    ui_scale,
                    palette,
                )
            } else {
                button.child(div().truncate().child(label))
            }
        };
        let history = div()
            .relative()
            .flex_1()
            .flex_grow(history_tabs.len() as f32)
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .when(!tokens_active, |el| el.child(selected_pill(left, width)))
            .children(history_tabs.iter().copied().map(&tab_button));

        div()
            .w_full()
            .h(px(track_h))
            .flex_shrink_0()
            .flex()
            .items_center()
            .rounded_full()
            .bg(palette.bg_recessed)
            .border_1()
            .border_color(if palette.is_dark {
                palette.text_primary.opacity(0.07)
            } else {
                palette.divider_subtle.opacity(0.55)
            })
            .p(px(track_pad))
            .child(history)
            .when(show_tokens, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .w(px(1.0))
                        .mx(px(spx(ui_scale, 3.0)))
                        .h(px(spx(ui_scale, 11.0)))
                        .bg(palette.text_muted.opacity(0.25)),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .when(tokens_active, |el| el.child(selected_pill(0., 1.)))
                        .child(tab_button(FilterTab::Tokens)),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_paste_queue_banner(
        &self,
        slim_visual: bool,
        ui_scale: f32,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        let snap = self.ports.paste().paste_queue_snapshot();
        if !snap.is_active() {
            return None;
        }

        let status_label = if snap.has_pending_items() {
            let (cur, total) = snap.badge_fraction();
            if snap.capture_recording && !slim_visual {
                format!(
                    "{} · {}",
                    cbx_config::t!("queue.status_badge", current = cur, total = total),
                    cbx_config::t!("queue.recording_badge", total = total)
                )
            } else {
                cbx_config::t!("queue.status_badge", current = cur, total = total).into_owned()
            }
        } else {
            cbx_config::t!("queue.recording_badge", total = snap.total).into_owned()
        };

        let rec_label = if snap.capture_recording {
            cbx_config::t!("queue.stop_record").into_owned()
        } else {
            cbx_config::t!("queue.start_record").into_owned()
        };
        let (rec_bg, rec_fg) = if snap.capture_recording {
            (palette.accent_amber_soft, palette.accent_amber_ink)
        } else {
            (palette.bg_subcard, palette.text_secondary)
        };
        let has_pending = snap.has_pending_items();

        Some(
            div()
                .id("history-paste-queue-banner")
                .debug_selector(|| "history-paste-queue-banner".to_owned())
                .w_full()
                .h(px(spx(ui_scale, 26.0)))
                .flex_shrink_0()
                .px(px(spx(ui_scale, 9.0)))
                .rounded(px(spx(ui_scale, 8.0)))
                .bg(palette.accent_blue_soft)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(spx(ui_scale, 6.0)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(spx(ui_scale, 5.5)))
                        .child(
                            div()
                                .size(px(spx(ui_scale, 6.0)))
                                .flex_shrink_0()
                                .rounded(px(999.0))
                                .bg(if snap.capture_recording {
                                    palette.accent_amber
                                } else {
                                    palette.accent_blue
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(inter_font_family())
                                .text_size(px(spx(ui_scale, 10.0)))
                                .line_height(px(spx(ui_scale, 13.5)))
                                .font_weight(ui_weight_bold())
                                .text_color(palette.accent_blue)
                                .child(status_label),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(spx(ui_scale, 4.0)))
                        .child(queue_banner_pill_btn(
                            "queue-banner-record-btn",
                            rec_label,
                            rec_bg,
                            rec_fg,
                            FontWeight::MEDIUM,
                            true,
                            ui_scale,
                            cx.listener(|this, _, _, cx| {
                                let _ = this.ports.paste().toggle_sequential_queue_recording();
                                cx.notify();
                            }),
                        ))
                        .child(queue_banner_pill_btn(
                            "queue-banner-advance-btn",
                            cbx_config::t!("queue.advance_now").into_owned(),
                            palette.accent_blue,
                            palette.accent_on_primary,
                            ui_weight_bold(),
                            has_pending,
                            ui_scale,
                            cx.listener(move |this, _, _, _| {
                                if has_pending {
                                    (this.on_request)(PanelRequest::AdvancePasteQueue);
                                }
                            }),
                        ))
                        .child(queue_banner_pill_btn(
                            "queue-banner-clear-btn",
                            cbx_config::t!("queue.clear_btn").into_owned(),
                            palette.bg_subcard,
                            palette.text_muted,
                            FontWeight::MEDIUM,
                            true,
                            ui_scale,
                            cx.listener(|this, _, _, cx| {
                                this.ports.paste().clear_sequential_paste_queue();
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_update_banner(
        &self,
        slim_visual: bool,
        ui_scale: f32,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        if !self.product_policy.in_app_updater_enabled {
            return None;
        }
        let update_state = self.ports.updates().update_status();
        if self.ports.updates().is_update_banner_dismissed() {
            return None;
        }
        let info = update_state.release_info()?.clone();
        let update_strategy = self.ports.updates().self_update_strategy();
        let is_external_manual = matches!(
            update_strategy,
            cbx_domain::SelfUpdateStrategy::ExternalManual
        );
        let update_is_ready =
            !is_external_manual && matches!(update_state, UpdateStatus::ReadyToRestart { .. });
        let update_is_downloading =
            !is_external_manual && matches!(update_state, UpdateStatus::Downloading(_));

        let title_str = if is_external_manual {
            cbx_config::t!("settings.about.manual_update_badge", version = info.version).to_string()
        } else if update_is_ready {
            cbx_config::t!("settings.about.banner_ready", version = info.version).to_string()
        } else if update_is_downloading {
            cbx_config::t!("settings.about.banner_downloading", version = info.version).to_string()
        } else {
            cbx_config::t!("settings.about.banner_available", version = info.version).to_string()
        };
        let left_message = if !slim_visual
            && !update_is_ready
            && !update_is_downloading
            && let Some(summary) = info.headline_note()
        {
            format!("{title_str} · {summary}")
        } else {
            title_str
        };
        let cta_label =
            cbx_ui_core::formatting::update_banner_cta_label(update_strategy, update_is_ready);
        let manual_release_url = info.release_url.clone();

        let rt_apply = self.ports.clone();
        let on_req_banner = Rc::clone(&self.on_request);
        let on_req_cta = Rc::clone(&self.on_request);
        let weak_update_toast = cx.weak_entity();

        Some(
            div()
                .id("main-update-banner")
                .w_full()
                .h(px(spx(ui_scale, 26.0)))
                .flex_shrink_0()
                .px(px(spx(ui_scale, 10.0)))
                .rounded(px(spx(ui_scale, 8.0)))
                .bg(palette.accent_green_soft)
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(spx(ui_scale, 8.0)))
                .on_mouse_down(MouseButton::Left, |_, _, _| {
                    reset_blind_drag_click_guard();
                })
                .on_click(move |_, _, _| {
                    if !was_blind_drag_consumed() {
                        (on_req_banner)(PanelRequest::OpenSettingsReleaseNotes);
                    }
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(spx(ui_scale, 10.5)))
                        .line_height(px(spx(ui_scale, 14.0)))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.accent_green_ink)
                        .child(left_message),
                )
                .child(
                    div()
                        .id("main-update-banner-cta")
                        .cursor_pointer()
                        .flex_shrink_0()
                        .text_size(px(spx(ui_scale, 10.5)))
                        .line_height(px(spx(ui_scale, 14.0)))
                        .font_weight(ui_weight_bold())
                        .text_color(palette.accent_green_ink)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            reset_blind_drag_click_guard();
                            cx.stop_propagation();
                        })
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            if !was_blind_drag_consumed() {
                                if is_external_manual {
                                    let _ = rt_apply
                                        .updates()
                                        .open_external_release_page(&manual_release_url);
                                } else if update_is_ready {
                                    match rt_apply.updates().apply_staged_update_and_handoff() {
                                        Ok(true) => cx.quit(),
                                        Ok(false) => {
                                            let _ = weak_update_toast.update(cx, |this, cx| {
                                                this.show_toast(
                                                    cbx_config::t!(
                                                        "settings.about.diag_action_failed_toast",
                                                        error = "staged update is not ready"
                                                    )
                                                    .to_string(),
                                                    cx,
                                                );
                                            });
                                        }
                                        Err(err) => {
                                            let _ = weak_update_toast.update(cx, |this, cx| {
                                                this.show_toast(
                                                    cbx_config::t!(
                                                        "settings.about.diag_action_failed_toast",
                                                        error = err.to_string()
                                                    )
                                                    .to_string(),
                                                    cx,
                                                );
                                            });
                                        }
                                    }
                                } else {
                                    (on_req_cta)(PanelRequest::OpenSettingsReleaseNotes);
                                }
                            }
                        })
                        .child(cta_label),
                )
                .into_any_element(),
        )
    }
}

#[derive(Clone, Copy)]
struct TopbarBtnMetrics {
    box_sz: f32,
    radius_px: f32,
    ui_scale: f32,
}

fn recessed_topbar_btn(
    id: &'static str,
    metrics: TopbarBtnMetrics,
    bg: Hsla,
    palette: &ThemePalette,
    icon_el: AnyElement,
    tooltip: TopbarTooltipSpec,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    attach_topbar_tooltip(
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .cursor_pointer()
            .size(px(metrics.box_sz))
            .flex_shrink_0()
            .rounded(px(metrics.radius_px))
            .bg(bg)
            .hover(|s| s.bg(palette.bg_control_secondary))
            .active(|s| s.bg(palette.bg_selected))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, _| {
                reset_blind_drag_click_guard();
            })
            .on_click(move |ev, win, cx| {
                if !was_blind_drag_consumed() {
                    on_click(ev, win, cx);
                }
            })
            .child(icon_el),
        tooltip,
        metrics.ui_scale,
        palette,
    )
    .into_any_element()
}

fn settings_topbar_icon_btn(
    id: &'static str,
    metrics: TopbarBtnMetrics,
    ic_sz: f32,
    show_update_dot: bool,
    palette: &ThemePalette,
    tooltip: TopbarTooltipSpec,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    attach_topbar_tooltip(
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .relative()
            .cursor_pointer()
            .size(px(metrics.box_sz))
            .flex_shrink_0()
            .rounded(px(metrics.radius_px))
            .hover(|s| s.bg(palette.bg_control_secondary))
            .active(|s| s.bg(palette.bg_selected))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, _| {
                reset_blind_drag_click_guard();
            })
            .on_click(move |ev, win, cx| {
                if !was_blind_drag_consumed() {
                    on_click(ev, win, cx);
                }
            })
            .child(app_icon(AppIcon::Settings, ic_sz, palette.text_muted))
            .when(show_update_dot, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(4.0))
                        .right(px(4.0))
                        .size(px(6.0))
                        .rounded(px(999.0))
                        .bg(palette.accent_green),
                )
            }),
        tooltip,
        metrics.ui_scale,
        palette,
    )
    .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "queue banner pill button binds id, label, colors, weight, enabled state, scale, and click handler"
)]
fn queue_banner_pill_btn(
    id: &'static str,
    label: String,
    bg: Hsla,
    fg: Hsla,
    weight: FontWeight,
    enabled: bool,
    ui_scale: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .when(enabled, |el| el.cursor_pointer().hover(|s| s.opacity(0.88)))
        .when(!enabled, |el| el.opacity(0.42))
        .h(px(spx(ui_scale, 18.5)))
        .px(px(spx(ui_scale, 6.5)))
        .rounded(px(spx(ui_scale, 5.0)))
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(spx(ui_scale, 9.0)))
        .line_height(px(spx(ui_scale, 12.0)))
        .font_weight(weight)
        .text_color(fg)
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            reset_blind_drag_click_guard();
            cx.stop_propagation();
        })
        .on_click(move |ev, win, cx| {
            cx.stop_propagation();
            if enabled && !was_blind_drag_consumed() {
                on_click(ev, win, cx);
            }
        })
        .child(label)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::pill_bounds;

    #[test]
    fn filter_indicator_is_bounded_and_settles_exactly_on_each_segment() {
        for count in 1..=9 {
            for i in 0..count {
                let (x, width) = pill_bounds(i as f32, 0.0, count);
                assert_eq!(x, i as f32 / count as f32);
                assert_eq!(width, 1.0 / count as f32);
            }
            for position in [-0.1, 0.0, 0.5, 2.3, 6.8, 9.1] {
                for speed in [-90.0, -3.0, 0.0, 3.0, 90.0] {
                    let (x, width) = pill_bounds(position, speed, count);
                    assert!(x >= 0.0 && x + width <= 1.0 + f32::EPSILON);
                    assert!((0.999..=1.331).contains(&(width * count as f32)));
                }
            }
        }
    }

    #[test]
    fn rapid_filter_switches_keep_momentum_and_reach_the_latest_tab() {
        for fps in [60, 120] {
            let mut spring =
                cbx_ui_primitives::SpringState::new(0.0, 5.0, crate::FILTER_TAB_SPRING_CONFIG);
            let dt = 1.0 / fps as f32;
            for _ in 0..fps / 20 {
                spring.step(dt);
            }
            let before = pill_bounds(spring.position, spring.velocity, 6);
            assert!(spring.velocity > 0.0 && spring.position > 1.0);
            spring.retarget(1.0);
            assert_eq!(before, pill_bounds(spring.position, spring.velocity, 6));
            for _ in 0..fps / 5 {
                spring.step(dt);
            }
            assert!((spring.position - 1.0).abs() < 0.01);
            for _ in 0..fps / 5 {
                spring.step(dt);
            }
            assert!(spring.is_settled());
        }
    }

    #[test]
    fn filter_indicator_trails_the_direction_of_travel_and_reverses() {
        let (x, w) = pill_bounds(2.0, 12.0, 6);
        let (back, bw) = pill_bounds(2.0, -12.0, 6);
        assert!(x < 2.0 / 6.0 && (x + w - 0.5).abs() < 1e-6);
        assert_eq!(back, 2.0 / 6.0);
        assert!(back + bw > 0.5);
    }
}
