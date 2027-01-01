//! Footer status/keycap bar and transient undoable Toast overlay rendering for [`HistoryPanel`].

use std::time::Duration;

use cbx_domain::{DsType, VaultUnlockPolicy};
use cbx_ui_primitives::{
    AppIcon, KeycapTone, app_icon, damped_chrome_font_scale, fpx, keycap_pill,
    reset_blind_drag_click_guard, spx, was_blind_drag_consumed,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, FontWeight, MouseButton, div, px};

use cbx_ui_core::platform_bridge::primary_modifier_is_command;

use super::PanelChromeCtx;
use crate::{HistoryPanel, ToastBanner};

/// Returns opacity, downward displacement and whether another frame is needed.
fn toast_motion(elapsed: Duration, ttl: Duration, animate: bool) -> (f32, f32, bool) {
    const ENTER: Duration = Duration::from_millis(170);
    let remaining = ttl.saturating_sub(elapsed);
    if !animate {
        return (1.0, 0.0, false);
    }
    if elapsed < ENTER {
        let t = cbx_ui_primitives::ease_out_expo_cubic(elapsed.as_secs_f32() / ENTER.as_secs_f32());
        return (0.35 + 0.65 * t, 7.0 * (1.0 - t), true);
    }
    if remaining <= ToastBanner::EXIT {
        let t = 1.0 - remaining.as_secs_f32() / ToastBanner::EXIT.as_secs_f32();
        return (1.0 - t * t, 4.0 * t * t, !remaining.is_zero());
    }
    (1.0, 0.0, false)
}

impl HistoryPanel {
    pub(crate) fn render_footer_bar(
        &self,
        ctx: &PanelChromeCtx<'_>,
        count_text: String,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let palette = ctx.palette;
        let slim_visual = ctx.slim_visual;
        let is_accounts = ctx.is_accounts;
        let vault_unlocked = ctx.vault_unlocked;
        let is_paused = ctx.is_paused;
        let dot_bg = if is_paused {
            palette.accent_amber
        } else {
            palette.accent_green
        };
        let status_text = if is_paused {
            cbx_config::t!("footer.paused").to_string()
        } else {
            cbx_config::t!("topbar.listening_active").to_string()
        };
        let ui_scale = ctx.ui_scale;
        let use_cmd = primary_modifier_is_command();

        let left_status_text = if !slim_visual && !is_accounts && self.is_dual_batch_mode() {
            let sel_n = self.multi_selection.len();
            format!(
                "{} · {}",
                cbx_config::t!("multi_select.selected_count", count = sel_n),
                cbx_config::t!("multi_select.footer_hint")
            )
        } else if is_paused && is_accounts {
            format!("{count_text} · {}", cbx_config::t!("footer.paused"))
        } else if let Some(gid) = self.active_group
            && let Some(group) = self.groups.iter().find(|g| g.id == gid)
        {
            format!(
                "{} · {count_text} · {}",
                group.name,
                cbx_config::t!("groups.filter_active_hint")
            )
        } else if is_accounts {
            if vault_unlocked {
                match ctx.vault_policy {
                    VaultUnlockPolicy::PromptWithTimeout => {
                        let mins = ctx.vault_timeout_minutes.max(1);
                        cbx_config::t!("footer.vault_unlocked_timeout", mins = mins).to_string()
                    }
                    VaultUnlockPolicy::OncePerSession
                    | VaultUnlockPolicy::TrustedDeviceNoPrompt => {
                        cbx_config::t!("footer.vault_unlocked_session").to_string()
                    }
                }
            } else {
                cbx_config::t!("footer.vault_hint").to_string()
            }
        } else if ctx.is_compact_single_line {
            let raw = cbx_config::t!("footer.slim_compact_hint").to_string();
            let hint = if use_cmd {
                raw
            } else {
                raw.replace('⌘', "^")
            };
            format!("{count_text} · {hint}")
        } else if slim_visual {
            cbx_config::t!("footer.slim_hint").to_string()
        } else if self.dual_click_previews() {
            cbx_config::t!("footer.dual_preview_hint").to_string()
        } else {
            cbx_config::t!("footer.dual_hint").to_string()
        };

        let has_active_group_filter = self.active_group.is_some();
        let status = div()
            .w(px(ctx.left_list_width - spx(ui_scale, 5.0)))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(spx(ui_scale, 6.0)))
            .overflow_hidden()
            .text_size(px(spx(ui_scale, 11.5)))
            .text_color(palette.text_muted)
            .child(
                div()
                    .id("topbar-listening-status-pill")
                    .debug_selector(|| "topbar-listening-status-pill".to_owned())
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(spx(ui_scale, 5.0)))
                    .flex_shrink_0()
                    .hover(|s| s.bg(palette.bg_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, _| {
                        reset_blind_drag_click_guard();
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !was_blind_drag_consumed() {
                            let _ = this.ports.capture().toggle_pause();
                            cx.notify();
                        }
                    }))
                    .child(div().size(px(spx(ui_scale, 6.0))).rounded_full().bg(dot_bg))
                    .child(
                        div()
                            .text_size(px(spx(ui_scale, 11.5)))
                            .line_height(px(spx(ui_scale, DsType::CAPTION_LH)))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(if is_paused && is_accounts {
                                palette.accent_amber_ink
                            } else {
                                palette.text_secondary
                            })
                            .child(status_text),
                    ),
            )
            .child(div().truncate().min_w_0().child(count_text))
            .child(
                div()
                    .flex_shrink_0()
                    .child(cbx_config::t!("footer.navigate").to_string()),
            );

        div()
            .id("history-footer-drag")
            .w_full()
            .h(px(spx(ui_scale, crate::FOOTER_HEIGHT)))
            .pl(px(spx(ui_scale, 5.0)))
            .pr(px(spx(ui_scale, 8.0)))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(spx(ui_scale, 6.0)))
            .overflow_hidden()
            .when(!is_accounts, |row| row.child(status))
            .when(is_accounts || ctx.drawer_open > 0.01, |row| {
                row.child(
                    div()
                        .id("footer-status-pill")
                        .when(ctx.in_drawer_transition && !is_accounts, |el| {
                            el.opacity(ctx.extra_chrome_opacity)
                        })
                        .when(
                            (is_paused && is_accounts) || has_active_group_filter,
                            |el| el.cursor_pointer(),
                        )
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(spx(ui_scale, 5.0)))
                        .on_mouse_down(MouseButton::Left, |_, _, _| {
                            reset_blind_drag_click_guard();
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if was_blind_drag_consumed() {
                                return;
                            }
                            if is_paused && is_accounts {
                                let _ = this.ports.capture().toggle_pause();
                                cx.notify();
                            } else if has_active_group_filter {
                                this.toggle_group_popover(window, cx);
                            }
                        }))
                        .when(is_paused && is_accounts, |el| {
                            el.child(
                                div()
                                    .size(px(spx(ui_scale, 6.0)))
                                    .rounded_full()
                                    .bg(palette.accent_amber)
                                    .flex_shrink_0(),
                            )
                        })
                        .when(!is_paused && is_accounts && vault_unlocked, |el| {
                            el.child(app_icon(
                                AppIcon::Lock,
                                spx(ui_scale, 10.0),
                                palette.accent_green_ink,
                            ))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(fpx(
                                    ui_scale,
                                    damped_chrome_font_scale(ctx.font_scale),
                                    11.5,
                                )))
                                .line_height(px(fpx(
                                    ui_scale,
                                    damped_chrome_font_scale(ctx.font_scale),
                                    DsType::CAPTION_LH,
                                )))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(if is_paused && is_accounts {
                                    palette.accent_amber_ink
                                } else if has_active_group_filter {
                                    palette.accent_blue_ink
                                } else {
                                    palette.text_muted
                                })
                                .child(left_status_text),
                        ),
                )
            })
            .when(is_accounts || ctx.drawer_open > 0.01, |row| {
                row.child(
                    div()
                        .id("slim-footer-esc-pill")
                        .when(ctx.in_drawer_transition && !is_accounts, |el| {
                            el.opacity(ctx.extra_chrome_opacity)
                        })
                        .cursor_pointer()
                        .flex_shrink_0()
                        .on_mouse_down(MouseButton::Left, |_, _, _| {
                            reset_blind_drag_click_guard();
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if !was_blind_drag_consumed() {
                                this.request_hide_window(cx);
                            }
                        }))
                        .child(keycap_pill(
                            "Esc",
                            KeycapTone::Default,
                            DsType::MICRO_PX,
                            ui_scale,
                            palette,
                        )),
                )
            })
            .into_any_element()
    }

    pub(crate) fn render_toast_banner(
        &self,
        ctx: &PanelChromeCtx<'_>,
        body_px: f32,
        window: &gpui_kit::Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        let banner = self.toast_banner.as_ref()?;
        let palette = ctx.palette;
        let ui_scale = ctx.ui_scale;
        let slim_visual = ctx.slim_visual;
        let elapsed = banner.shown_at.elapsed();
        if elapsed >= banner.ttl() {
            return None;
        }
        let (opacity, offset, moving) = toast_motion(elapsed, banner.ttl(), ctx.animate);
        if moving {
            window.request_animation_frame();
        }
        let undoable = banner.undoable;
        let toast_text = banner.message.clone();
        // High-contrast floating capsule centered above the left list column so it never
        // stretches clumsily across the full width or overlaps the bottom footer hint bar.
        let pill_bg = if palette.is_dark {
            gpui_kit::hsla(0.61, 0.22, 0.23, 0.96)
        } else {
            gpui_kit::hsla(0.61, 0.32, 0.16, 0.95)
        };
        let pill_fg = gpui_kit::hsla(0.0, 0.0, 1.0, 0.96);
        let muted_close_fg = gpui_kit::hsla(0.0, 0.0, 1.0, 0.62);
        let pill = div()
            .id("history-toast-banner")
            .occlude()
            .cursor_pointer()
            .max_w(px(spx(ui_scale, 296.0)))
            .rounded(px(999.0))
            .bg(pill_bg)
            .shadow(palette.popover_shadows())
            .pl(px(spx(ui_scale, 11.0)))
            .pr(px(spx(ui_scale, if undoable { 5.5 } else { 9.0 })))
            .py(px(spx(ui_scale, 4.5)))
            .flex()
            .items_center()
            .gap(px(spx(ui_scale, 7.0)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.toast_banner = None;
                cx.notify();
            }))
            .child(
                div()
                    .size(px(spx(ui_scale, 5.5)))
                    .flex_shrink_0()
                    .rounded(px(999.0))
                    .bg(if undoable {
                        palette.accent_blue
                    } else {
                        palette.accent_green
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .text_size(px(spx(ui_scale, 10.2)))
                    .line_height(px(spx(ui_scale, 14.0)))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pill_fg)
                    .truncate()
                    .child(toast_text),
            )
            .when(undoable, |el| {
                el.child(
                    div()
                        .id("history-toast-undo-btn")
                        .cursor_pointer()
                        .flex_shrink_0()
                        .px(px(spx(ui_scale, 8.5)))
                        .py(px(spx(ui_scale, 2.5)))
                        .rounded(px(999.0))
                        .bg(palette.accent_blue)
                        .hover(|s| s.opacity(0.9))
                        .text_size(px(spx(ui_scale, 9.8)))
                        .line_height(px(spx(ui_scale, 13.0)))
                        .font_weight(FontWeight::BOLD)
                        .text_color(palette.accent_on_primary)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.undo_last_delete(cx);
                        }))
                        .child(cbx_config::t!("toast.undo_btn").to_string()),
                )
            })
            .child(
                div()
                    .id("history-toast-close-btn")
                    .cursor_pointer()
                    .flex_shrink_0()
                    .size(px(spx(ui_scale, 16.0)))
                    .rounded(px(999.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(app_icon(AppIcon::Close, spx(ui_scale, 9.0), muted_close_fg)),
            );

        let anchor_col = div()
            .absolute()
            .bottom(px(spx(ui_scale, 34.0) - offset * ui_scale))
            .opacity(opacity)
            .left(px(body_px))
            .when(slim_visual, |d| d.right(px(body_px)))
            .when(!slim_visual, |d| {
                d.w(px(spx(ui_scale, cbx_domain::LayoutSpec::LEFT_LIST_WIDTH)))
            })
            .flex()
            .items_center()
            .justify_center()
            .child(pill);

        Some(anchor_col.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_only_requests_frames_during_entry_and_exit() {
        let ms = Duration::from_millis;
        for ttl in [ms(2800), ms(4000)] {
            for elapsed in [ms(0), ms(90), ms(170), ms(800), ttl - ms(60)] {
                assert_eq!(toast_motion(elapsed, ttl, false), (1.0, 0.0, false));
            }
            let (opacity, offset, moving) = toast_motion(ms(60), ttl, true);
            assert!(moving && opacity > 0.35 && opacity < 1.0 && offset > 0.0);
            assert_eq!(toast_motion(ms(170), ttl, true), (1.0, 0.0, false));
            assert_eq!(toast_motion(ttl - ms(121), ttl, true), (1.0, 0.0, false));
            assert_eq!(toast_motion(ttl - ms(60), ttl, true), (0.75, 1.0, true));
            assert_eq!(toast_motion(ttl, ttl, true), (0.0, 4.0, false));
        }
    }
}
