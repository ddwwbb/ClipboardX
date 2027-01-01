//! Shared pill chrome helpers for the Tokens tab: elevated inputs, frosted form card,
//! circular/pill action buttons, aligned top bar, and matching footer bar.

use super::super::*;
use crate::topbar_tooltips::{TopbarTooltipContext, TopbarTooltipSpec, attach_topbar_tooltip};
use cbx_domain::{DsType, LayoutSpec};
use cbx_ui_core::platform_bridge::primary_modifier_is_command;
use cbx_ui_primitives::{
    AppIcon, KeycapTone, KitIcon, app_icon, build_compact_tooltip, damped_chrome_font_scale, fpx,
    input_shield, keycap_pill, kit_icon,
};
use gpui_kit::{AnyElement, FontWeight, Hsla, component::input::Input};

pub(super) fn caption(key: &str) -> String {
    cbx_config::i18n::translate_in_locale(cbx_config::i18n::current_locale(), key).into_owned()
}

pub(super) fn neutral_hairline(palette: &ThemePalette) -> Hsla {
    if palette.is_dark {
        palette.text_primary.opacity(0.09)
    } else {
        palette.divider_subtle.opacity(0.62)
    }
}

/// Elevated rounded input box matching the History panel surface and hairline aesthetic.
pub(super) fn token_field(
    id: &'static str,
    input: &Entity<InputState>,
    ui_scale: f32,
    palette: &ThemePalette,
) -> AnyElement {
    div()
        .debug_selector(move || id.to_owned())
        .w_full()
        .flex_shrink_0()
        .h(px(spx(ui_scale, 34.0)))
        .bg(palette.bg_subcard)
        .border_1()
        .border_color(if palette.is_dark {
            palette.text_primary.opacity(0.11)
        } else {
            palette.divider_subtle.opacity(0.76)
        })
        .rounded(px(spx(ui_scale, 10.0)))
        .px(px(spx(ui_scale, 11.0)))
        .shadow(palette.segmented_pill_shadows())
        .flex()
        .items_center()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(spx(ui_scale, DsType::BODY_PX)))
                .line_height(px(spx(ui_scale, DsType::BODY_LH)))
                .child(input_shield(
                    id,
                    Input::new(input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .text_size(px(spx(ui_scale, DsType::BODY_PX)))
                        .into_any_element(),
                )),
        )
        .into_any_element()
}

pub(super) fn frosted_token_card(
    ui_scale: f32,
    palette: &ThemePalette,
    vibrancy: bool,
) -> gpui_kit::Div {
    let radius = px(spx(ui_scale, LayoutSpec::RIGHT_SURFACE_RADIUS));
    div()
        .relative()
        .w_full()
        .max_w(px(spx(ui_scale, 460.0)))
        .rounded(radius)
        .bg(crate::shared_ui::content_surface(palette, vibrancy))
        .border_1()
        .border_color(crate::shared_ui::window_inner_hairline(palette))
        .p(px(spx(ui_scale, 16.0)))
        .flex()
        .flex_col()
        .gap(px(spx(ui_scale, 11.0)))
}

pub(super) fn card_heading(
    icon: AnyElement,
    title: String,
    subtitle: Option<String>,
    scale: f32,
    p: &ThemePalette,
) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap(px(spx(scale, 10.0)))
        .child(
            div()
                .size(px(spx(scale, 32.0)))
                .rounded(px(spx(scale, 9.0)))
                .bg(p.accent_blue_soft)
                .border_1()
                .border_color(p.accent_blue.opacity(0.24))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(icon),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(spx(scale, 1.5)))
                .child(
                    div()
                        .truncate()
                        .text_size(px(spx(scale, DsType::TITLE_PX)))
                        .line_height(px(spx(scale, DsType::TITLE_LH)))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_primary)
                        .child(title),
                )
                .when_some(subtitle, |el, sub| {
                    el.child(
                        div()
                            .text_size(px(spx(scale, DsType::CAPTION_PX)))
                            .line_height(px(spx(scale, DsType::CAPTION_LH)))
                            .text_color(p.text_muted)
                            .child(sub),
                    )
                }),
        )
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Reload,
    Back,
    Add,
    QuickAdd,
    Scan,
    Images,
    Submit,
    More(usize),
    Search,
    Select(usize),
    Copy(usize),
    Paste(usize),
    Edit(usize),
    Delete(usize),
    Remove(usize),
    Move(usize, usize),
    Pin(usize),
}

pub(super) struct TokenButtonCtx<'a> {
    pub(super) page: Page,
    pub(super) identity: &'a Rc<()>,
    pub(super) ui_scale: f32,
    pub(super) palette: &'a ThemePalette,
    pub(super) finding: bool,
    pub(super) expanded_index: Option<usize>,
}

fn action_glyph(action: Action, ctx: &TokenButtonCtx<'_>) -> Option<KitIcon> {
    match action {
        Action::Search if ctx.finding => Some(KitIcon::Close),
        Action::Search => Some(KitIcon::Search),
        Action::More(i) if ctx.expanded_index == Some(i) => Some(KitIcon::Close),
        Action::More(_) => Some(KitIcon::Ellipsis),
        Action::QuickAdd => Some(KitIcon::Plus),
        Action::Paste(_) => Some(KitIcon::CornerDownLeft),
        Action::Pin(_) => Some(KitIcon::Pin),
        Action::Edit(_) => Some(KitIcon::Pencil),
        Action::Move(i, j) => Some(if i > j {
            KitIcon::ArrowUp
        } else {
            KitIcon::ArrowDown
        }),
        _ => None,
    }
}

impl HistoryPanel {
    pub(super) fn make_token_button(
        &self,
        btn_ctx: &TokenButtonCtx<'_>,
        id: &'static str,
        index: usize,
        text: String,
        action: Action,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let p = btn_ctx.palette;
        let scale = btn_ctx.ui_scale;
        let page = btn_ctx.page;
        let identity = btn_ctx.identity.clone();
        let primary = matches!(action, Action::Submit);
        let soft_accent = matches!(action, Action::Scan);
        let danger = matches!(action, Action::Remove(_) | Action::Delete(_));
        let (cta_bg, cta_fg) = crate::shared_ui::high_contrast_cta_colors(p);
        let base = div()
            .id((id, index))
            .debug_selector(move || format!("{id}-{index}"))
            .cursor_pointer()
            .flex_shrink_0()
            .rounded_full()
            .on_click(
                cx.listener(move |this, _: &gpui_kit::ClickEvent, window, cx| {
                    if this.tokens.page == page && Rc::ptr_eq(&identity, &this.tokens.identity) {
                        this.token_action(action, cx);
                        if matches!(action, Action::Search) {
                            if let Some(f) = &this.tokens.fields {
                                focus_text_input(&f.first, None, window, cx);
                            } else {
                                this.focus_panel_host(window, cx);
                            }
                        }
                    }
                }),
            );

        if let Some(glyph) = action_glyph(action, btn_ctx) {
            let palette = p.clone();
            let sz = spx(scale, 28.0);
            let ic_sz = spx(scale, 13.5);
            let tok_colors = crate::shared_ui::filter_tab_colors(FilterTab::Tokens, p);
            let highlighted = matches!(action, Action::More(i) if btn_ctx.expanded_index == Some(i))
                || matches!(action, Action::QuickAdd);
            let (bg, fg) = if matches!(action, Action::QuickAdd) {
                (tok_colors.soft, tok_colors.ink)
            } else if highlighted {
                (p.accent_blue_soft, p.accent_blue_ink)
            } else {
                (gpui_kit::transparent_black(), p.text_secondary)
            };
            let icon_el = kit_icon(glyph, ic_sz, fg);
            base.flex()
                .items_center()
                .justify_center()
                .size(px(sz))
                .bg(bg)
                .hover(|s| s.bg(p.bg_control_secondary))
                .active(|s| s.bg(p.bg_selected))
                .tooltip(move |_, cx| {
                    build_compact_tooltip(text.clone(), None, scale, palette.clone(), cx)
                })
                .child(icon_el)
                .into_any_element()
        } else {
            let (bg, fg, border_color) = if danger {
                (
                    p.accent_red_soft,
                    p.accent_red_ink,
                    p.accent_red.opacity(0.28),
                )
            } else if matches!(action, Action::Copy(_) | Action::Add) {
                (p.accent_blue, p.accent_on_primary, p.accent_blue)
            } else if primary {
                (cta_bg, cta_fg, cta_bg.opacity(0.18))
            } else if soft_accent {
                (
                    p.accent_blue_soft,
                    p.accent_blue_ink,
                    p.accent_blue.opacity(0.28),
                )
            } else {
                (p.bg_subcard, p.text_primary, neutral_hairline(p))
            };
            base.h(px(spx(scale, 28.0)))
                .whitespace_nowrap()
                .px(px(spx(scale, 13.0)))
                .bg(bg)
                .border_1()
                .border_color(border_color)
                .shadow(p.segmented_pill_shadows())
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(spx(scale, DsType::SUB_PX)))
                .line_height(px(spx(scale, DsType::SUB_LH)))
                .font_weight(if primary || danger {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(fg)
                .hover(|s| s.opacity(0.88))
                .active(|s| s.opacity(0.74))
                .child(text)
                .into_any_element()
        }
    }

    /// Top bar aligned identically in height (`26px`) and pill geometry with History's top bar
    /// so switching to/from Tokens never shifts the filter strip vertically.
    pub(super) fn render_token_top_bar(
        &self,
        chrome: &PanelChromeCtx<'_>,
        btn_ctx: &TokenButtonCtx<'_>,
        split: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let p = chrome.palette;
        let scale = chrome.ui_scale;
        let bar_h = spx(scale, crate::TOP_BAR_HEIGHT);
        let tooltip_ctx = TopbarTooltipContext {
            window_pinned: self.window_pinned,
            toolbox_open: false,
            slim_visual: chrome.slim_visual,
            has_update_badge: chrome.has_update_badge,
            primary_is_command: primary_modifier_is_command(),
        };
        let brand_pin_slot = self.render_brand_pin_slot(chrome, tooltip_ctx, cx);
        let page = self.tokens.page;

        let ready = page == Page::List
            && self.tokens.store.is_some()
            && !self.tokens.busy
            && !self.tokens.scanning();
        let mode = caption("tokens.device");
        let tok_colors = crate::shared_ui::filter_tab_colors(FilterTab::Tokens, p);
        let heading = div()
            .id("token-heading")
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(spx(scale, 6.0)))
            .child(
                div()
                    .truncate()
                    .text_size(px(spx(scale, DsType::BODY_PX)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text_primary)
                    .child(mode),
            )
            .when(split && ready, |el| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .px(px(spx(scale, 7.0)))
                        .py(px(spx(scale, 1.5)))
                        .rounded_full()
                        .bg(tok_colors.soft)
                        .text_size(px(spx(scale, 10.5)))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tok_colors.ink)
                        .child("TOTP"),
                )
            });
        let mut left = div()
            .flex()
            .items_center()
            .h_full()
            .gap(px(spx(scale, 4.)))
            .when(split, |el| el.w(px(chrome.left_list_width)).flex_shrink_0())
            .when(!split, |el| el.flex_1().min_w_0())
            .child(brand_pin_slot);
        let mut right = div()
            .flex()
            .items_center()
            .gap(px(spx(scale, 4.)))
            .when(split, |el| el.flex_1().min_w_0().pl(px(spx(scale, 5.0))))
            .when(!split, |el| el.flex_shrink_0());

        if ready && let Some(fields) = &self.tokens.fields {
            let focused = fields.first.read(cx).focus_handle(cx).is_focused(window);
            let search = div()
                .id("token-search-box")
                .debug_selector(|| "token-find".to_owned())
                .flex_1()
                .min_w_0()
                .h(px(bar_h))
                .rounded(px(spx(scale, 8.)))
                .bg(p.bg_subcard)
                .border_1()
                .border_color(if focused {
                    tok_colors.main.opacity(0.78)
                } else if self.tokens.finding {
                    tok_colors.main.opacity(0.45)
                } else {
                    neutral_hairline(p)
                })
                .when(focused, |el| {
                    el.shadow(vec![gpui_kit::BoxShadow {
                        color: tok_colors.soft,
                        offset: gpui_kit::point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(spx(scale, 2.)),
                        inset: false,
                    }])
                })
                .pr(px(spx(scale, 8.)))
                .flex()
                .items_center()
                .child(self.make_token_button(
                    btn_ctx,
                    "token-search",
                    0,
                    caption(if self.tokens.finding {
                        "tokens.cancel"
                    } else {
                        "tokens.find"
                    }),
                    Action::Search,
                    cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(spx(scale, DsType::BODY_PX)))
                        .line_height(px(spx(scale, DsType::BODY_LH)))
                        .child(input_shield(
                            "token-find",
                            Input::new(&fields.first)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false)
                                .text_size(px(spx(scale, DsType::BODY_PX)))
                                .into_any_element(),
                        )),
                );
            left = left
                .child(search)
                .child(self.make_token_button(
                    btn_ctx,
                    "token-add",
                    0,
                    caption("tokens.add"),
                    Action::QuickAdd,
                    cx,
                ))
                .child(self.render_compact_button(chrome, tooltip_ctx, cx));
            if split {
                right = right.child(heading);
            }
        } else {
            left = left.child(heading);
            if split {
                right = right.child(div().flex_1());
            }
        }
        if split || !ready {
            right = right.child(attach_topbar_tooltip(
                div()
                    .id("token-topbar-close")
                    .cursor_pointer()
                    .size(px(bar_h))
                    .flex_shrink_0()
                    .rounded_full()
                    .hover(|s| s.bg(p.bg_control_secondary))
                    .active(|s| s.bg(p.bg_selected))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| this.request_hide_window(cx)))
                    .child(app_icon(AppIcon::Close, spx(scale, 17.), p.text_secondary)),
                TopbarTooltipSpec {
                    label: caption("context_menu.close"),
                    shortcut: None,
                },
                scale,
                p,
            ));
        }
        div()
            .w_full()
            .h(px(bar_h))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(if split {
                chrome.body_gap
            } else {
                spx(scale, 6.)
            }))
            .child(left)
            .child(right)
            .into_any_element()
    }

    pub(super) fn render_token_footer(
        &self,
        chrome: &PanelChromeCtx<'_>,
        row_count: Option<usize>,
        split: bool,
    ) -> AnyElement {
        let p = chrome.palette;
        let scale = chrome.ui_scale;
        let font_scale = damped_chrome_font_scale(chrome.font_scale);
        let hint_text = if self.tokens.page == Page::List {
            if let Some(n) = row_count {
                let count = if n == 1 {
                    caption("tokens.single")
                } else {
                    cbx_config::t!("tokens.count", count = n).into_owned()
                };
                if !split {
                    count
                } else {
                    format!("{count} · {}", caption("tokens.device_notice"))
                }
            } else {
                caption("tokens.title")
            }
        } else {
            caption("tokens.title")
        };
        let mode_label = caption("tokens.device");
        let palette = p.clone();
        div()
            .id("token-footer")
            .debug_selector(|| "token-device-notice".into())
            .tooltip(move |_, cx| {
                build_compact_tooltip(
                    caption("tokens.device_notice"),
                    None,
                    scale,
                    palette.clone(),
                    cx,
                )
            })
            .w_full()
            .h(px(spx(scale, 20.0)))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(spx(scale, 8.0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(fpx(scale, font_scale, DsType::CAPTION_PX)))
                    .line_height(px(fpx(scale, font_scale, DsType::CAPTION_LH)))
                    .text_color(p.text_muted)
                    .child(hint_text),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(spx(scale, 5.0)))
                    .when(!split, |el| {
                        el.child(
                            div()
                                .px(px(spx(scale, 6.0)))
                                .py(px(spx(scale, 1.5)))
                                .rounded_full()
                                .bg(p.bg_recessed)
                                .text_size(px(spx(scale, DsType::MICRO_PX)))
                                .line_height(px(spx(scale, DsType::MICRO_LH)))
                                .text_color(p.text_secondary)
                                .whitespace_nowrap()
                                .child(mode_label),
                        )
                    })
                    .child(keycap_pill(
                        "Esc",
                        KeycapTone::Default,
                        DsType::MICRO_PX,
                        scale,
                        p,
                    )),
            )
            .into_any_element()
    }
}
