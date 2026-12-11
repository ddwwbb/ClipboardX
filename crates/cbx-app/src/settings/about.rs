//! About page with version, architecture, credits, and diagnostics.

use std::sync::Arc;

use cbx_model::{
    AppConfig, CapabilityDegradeReason, CapabilityState, LayoutSpec, PlatformCapabilities,
};
use cbx_platform::SystemBackend;
use cbx_ui_primitives::{
    KitIcon, ThemePalette, brand_app_icon, inter_font_family, kit_icon,
    reset_blind_drag_click_guard, was_blind_drag_consumed,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, FontWeight, Hsla, MouseButton, div, px};

use crate::platform_bridge::ui_weight_bold;

use super::SettingsView;
use super::shared::{bento_horizontal_card, bi, card_action_btn, spx};

pub(super) const REPO_URL: &str = "https://github.com/GXSZone/ClipboardX";
const NOTICES_URL: &str = "https://github.com/GXSZone/ClipboardX/blob/main/LICENSE-MIT";

impl SettingsView {
    pub(super) fn render_about(
        &self,
        cfg: &AppConfig,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let s = cfg.ui_scale_factor();
        let bold_weight = ui_weight_bold();
        let system = &self.runtime.platform.system;
        let env_warning = resolve_environment_capability_hint(&self.cached_capabilities);

        let brand_card = div()
            .w_full()
            .min_h(px(spx(s, 62.0)))
            .rounded(px(spx(s, LayoutSpec::SETTINGS_CARD_RADIUS)))
            .bg(palette.bg_subcard)
            .py(px(spx(s, 12.0)))
            .px(px(spx(s, 14.0)))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(spx(s, 12.0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(spx(s, 12.0)))
                    .child(brand_app_icon(spx(s, 38.0)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(spx(s, 3.0)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(spx(s, 6.0)))
                                    .child(
                                        div()
                                            .font_family(inter_font_family())
                                            .text_size(px(spx(s, 14.0)))
                                            .line_height(px(spx(s, 17.0)))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(palette.text_primary)
                                            .child("ClipboardX"),
                                    )
                                    .child(
                                        div()
                                            .rounded(px(spx(s, 5.0)))
                                            .bg(palette.bg_selected)
                                            .py(px(spx(s, 2.0)))
                                            .px(px(spx(s, 6.0)))
                                            .font_family(inter_font_family())
                                            .text_size(px(spx(s, 9.0)))
                                            .line_height(px(spx(s, 11.0)))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(palette.accent_blue)
                                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                                    )
                                    .child(
                                        div()
                                            .rounded(px(spx(s, 5.0)))
                                            .bg(palette.bg_surface)
                                            .py(px(spx(s, 2.0)))
                                            .px(px(spx(s, 6.0)))
                                            .text_size(px(spx(s, 8.8)))
                                            .line_height(px(spx(s, 11.0)))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.text_muted)
                                            .child(bi(cfg.locale, "MIT 开源", "MIT OSS")),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(spx(s, 9.8)))
                                    .line_height(px(spx(s, 13.0)))
                                    .text_color(palette.text_muted)
                                    .truncate()
                                    .child(crate::t!("settings.about.zero_telemetry").into_owned()),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(spx(s, 6.0)))
                    .child(external_pill_btn(
                        "about-github-btn",
                        "GitHub ↗",
                        REPO_URL,
                        true,
                        Arc::clone(system),
                        s,
                        palette,
                    ))
                    .child(
                        div()
                            .id("about-notices-btn")
                            .debug_selector(|| "about-notices-btn".to_owned())
                            .cursor_pointer()
                            .rounded(px(spx(s, 7.0)))
                            .bg(palette.bg_control_secondary)
                            .hover(|st| st.bg(palette.bg_hover))
                            .py(px(spx(s, 4.5)))
                            .px(px(spx(s, 9.0)))
                            .text_size(px(spx(s, 9.5)))
                            .line_height(px(spx(s, 12.0)))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(palette.text_secondary)
                            .on_mouse_down(MouseButton::Left, |_, _, _| {
                                reset_blind_drag_click_guard();
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !was_blind_drag_consumed() {
                                    this.credits_expanded = true;
                                    cx.notify();
                                }
                            }))
                            .child(bi(cfg.locale, "致谢", "Credits")),
                    ),
            )
            .into_any_element();

        let stack_grid = div()
            .w_full()
            .flex()
            .items_stretch()
            .gap(px(spx(s, 8.0)))
            .child(tech_stack_card(
                &crate::t!("settings.about.stack_engine"),
                palette.bg_selected,
                palette.accent_blue,
                "Rust 2024 + GPUI",
                &crate::t!("settings.about.stack_engine_val"),
                s,
                bold_weight,
                palette,
            ))
            .child(tech_stack_card(
                &crate::t!("settings.about.stack_crypto"),
                palette.accent_green_soft,
                palette.accent_green_ink,
                &crate::t!("settings.about.stack_crypto_val"),
                bi(
                    cfg.locale,
                    "极速 FTS5 检索 · 凭证独立加密",
                    "Fast SQLite FTS5 · Encrypted Sync",
                ),
                s,
                bold_weight,
                palette,
            ))
            .child(tech_stack_card(
                &crate::t!("settings.about.stack_os"),
                palette.accent_purple_soft,
                palette.accent_purple,
                &crate::t!("settings.about.stack_arch_val"),
                bi(
                    cfg.locale,
                    "三端物理隔离 · 零遥测纯离线",
                    "Strict 14-Crate DAG · Offline",
                ),
                s,
                bold_weight,
                palette,
            ))
            .into_any_element();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(spx(s, 9.0)))
            .child(brand_card)
            .child(stack_grid)
            .child(self.render_diagnostics_logs_card(s, bold_weight, palette, cx))
            .when_some(env_warning, |el, warn| {
                el.child(render_env_capability_banner(&warn, s, palette))
            })
            .into_any_element()
    }

    fn render_diagnostics_logs_card(
        &self,
        ui_scale: f32,
        bold_weight: FontWeight,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let s = ui_scale;
        let actions = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(spx(s, 6.0)))
            .child(card_action_btn(
                "about-copy-diagnostics-btn",
                &crate::t!("settings.about.copy_diag_btn"),
                25.0,
                10.0,
                9.5,
                palette.bg_selected,
                palette.accent_blue,
                bold_weight,
                false,
                false,
                s,
                cx.listener(|this, _, _, cx| {
                    match this.runtime.copy_diagnostic_report_to_clipboard() {
                        Ok(()) => {
                            let msg = crate::t!("settings.about.diag_copied_toast").into_owned();
                            this.show_feedback_toast(msg, false, cx);
                        }
                        Err(err) => {
                            let msg = crate::t!(
                                "settings.about.diag_action_failed_toast",
                                error = err.to_string()
                            )
                            .into_owned();
                            this.show_feedback_toast(msg, true, cx);
                        }
                    }
                }),
            ))
            .child(card_action_btn(
                "about-open-logs-btn",
                &crate::t!("settings.about.open_logs_btn"),
                25.0,
                10.0,
                9.5,
                palette.bg_control_secondary,
                palette.text_secondary,
                FontWeight::MEDIUM,
                false,
                false,
                s,
                cx.listener(|this, _, _, cx| match this.runtime.open_logs_directory() {
                    Ok(()) => {
                        let msg = crate::t!("settings.about.logs_opened_toast").into_owned();
                        this.show_feedback_toast(msg, false, cx);
                    }
                    Err(err) => {
                        let msg = crate::t!(
                            "settings.about.diag_action_failed_toast",
                            error = err.to_string()
                        )
                        .into_owned();
                        this.show_feedback_toast(msg, true, cx);
                    }
                }),
            ))
            .into_any_element();

        bento_horizontal_card(
            &crate::t!("settings.about.diag_card_title"),
            None,
            Some(&crate::t!("settings.about.diag_card_sub")),
            actions,
            8.0,
            13.0,
            13.0,
            s,
            bold_weight,
            palette,
        )
    }
    /// Renders an instant offline open-source credits reader inside the right content island.
    pub(super) fn render_full_island_credits(
        &self,
        cfg: &AppConfig,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let s = cfg.ui_scale_factor();
        let bold = ui_weight_bold();
        let system = Arc::clone(&self.runtime.platform.system);
        let credits: &[(&str, &str, &str)] = &[
            (
                "GPUI & gpui-component",
                "Apache-2.0 / MIT",
                bi(
                    cfg.locale,
                    "硬件加速跨平台桌面 UI 渲染与基础交互组件",
                    "Hardware-accelerated cross-platform desktop UI toolkit",
                ),
            ),
            (
                "SQLite 3 & rusqlite",
                "Public Domain / MIT",
                bi(
                    cfg.locale,
                    "嵌入式明文历史数据库、FTS5 全文索引与多格式持久化",
                    "Embedded history database and FTS5 full-text search engine",
                ),
            ),
            (
                "RustCrypto (ChaCha20-Poly1305 / Argon2)",
                "Apache-2.0 / MIT",
                bi(
                    cfg.locale,
                    "端到端加密同步与口令保护的归档",
                    "Encrypted WebDAV sync envelopes and portable archive protection",
                ),
            ),
            (
                "Inter & Fira Code & Noto Sans SC",
                "SIL OFL 1.1",
                bi(
                    cfg.locale,
                    "跨平台统一开源 UI 排版、徽章键帽与等宽代码字体家族",
                    "Open-source UI, badge/keycap, and monospace code font families",
                ),
            ),
            (
                "RapidOCR (ONNX Runtime Plugin)",
                "Apache-2.0",
                bi(
                    cfg.locale,
                    "可选离线高精度中英混合图像文字识别插件引擎",
                    "Optional offline high-accuracy CJK/Latin OCR plugin engine",
                ),
            ),
        ];

        div()
            .id("settings-credits-island")
            .debug_selector(|| "settings-credits-island".to_owned())
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(px(spx(s, LayoutSpec::RIGHT_SURFACE_RADIUS)))
            .bg(palette.bg_surface)
            .pt(px(spx(s, 12.0)))
            .pb(px(spx(s, 12.0)))
            .px(px(spx(s, 14.0)))
            .flex()
            .flex_col()
            .gap(px(spx(s, 10.0)))
            .overflow_hidden()
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(spx(s, 8.0)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(spx(s, 8.0)))
                            .child(
                                div()
                                    .id("credits-back-btn")
                                    .debug_selector(|| "credits-back-btn".to_owned())
                                    .cursor_pointer()
                                    .size(px(spx(s, 26.0)))
                                    .rounded(px(spx(s, 7.0)))
                                    .bg(palette.bg_subcard)
                                    .hover(|st| st.bg(palette.bg_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_mouse_down(MouseButton::Left, |_, _, _| {
                                        reset_blind_drag_click_guard();
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if !was_blind_drag_consumed() {
                                            this.credits_expanded = false;
                                            cx.notify();
                                        }
                                    }))
                                    .child(kit_icon(
                                        KitIcon::ChevronLeft,
                                        spx(s, 13.0),
                                        palette.text_secondary,
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(spx(s, 13.0)))
                                    .line_height(px(spx(s, 17.0)))
                                    .font_weight(bold)
                                    .text_color(palette.text_primary)
                                    .child(bi(
                                        cfg.locale,
                                        "开源组件与社区致谢",
                                        "Open-Source Credits & Licenses",
                                    )),
                            ),
                    )
                    .child(external_pill_btn(
                        "credits-license-external-btn",
                        bi(cfg.locale, "查看许可证 ↗", "MIT License ↗"),
                        NOTICES_URL,
                        false,
                        system,
                        s,
                        palette,
                    )),
            )
            .child(
                div()
                    .id("credits-scroll-list")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(spx(s, 7.0)))
                    .children(credits.iter().map(|(name, lic, desc)| {
                        div()
                            .w_full()
                            .rounded(px(spx(s, LayoutSpec::SETTINGS_CARD_RADIUS)))
                            .bg(palette.bg_subcard)
                            .py(px(spx(s, 9.0)))
                            .px(px(spx(s, 12.0)))
                            .flex()
                            .flex_col()
                            .gap(px(spx(s, 3.0)))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(spx(s, 8.0)))
                                    .child(
                                        div()
                                            .font_family(inter_font_family())
                                            .text_size(px(spx(s, 10.5)))
                                            .line_height(px(spx(s, 14.0)))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(palette.text_primary)
                                            .child((*name).to_owned()),
                                    )
                                    .child(
                                        div()
                                            .rounded(px(spx(s, 4.0)))
                                            .bg(palette.bg_surface)
                                            .py(px(spx(s, 1.5)))
                                            .px(px(spx(s, 6.0)))
                                            .font_family(inter_font_family())
                                            .text_size(px(spx(s, 8.5)))
                                            .line_height(px(spx(s, 11.0)))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(palette.text_muted)
                                            .child((*lic).to_owned()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(spx(s, 9.2)))
                                    .line_height(px(spx(s, 13.0)))
                                    .text_color(palette.text_muted)
                                    .child((*desc).to_owned()),
                            )
                    })),
            )
            .into_any_element()
    }
}

fn resolve_environment_capability_hint(caps: &PlatformCapabilities) -> Option<String> {
    let watch_state = caps.clipboard_watch_state();
    let paste_state = caps.auto_paste_state();
    match watch_state {
        CapabilityState::Unsupported { reason } => {
            Some(crate::i18n::translate(reason.locale_key()).into_owned())
        }
        CapabilityState::Degraded { reason }
            if reason == CapabilityDegradeReason::RequiresClipboardAccessPermission =>
        {
            Some(crate::i18n::translate(reason.locale_key()).into_owned())
        }
        CapabilityState::Supported | CapabilityState::Degraded { .. } => match paste_state {
            CapabilityState::Unsupported { reason } => {
                Some(crate::i18n::translate(reason.locale_key()).into_owned())
            }
            CapabilityState::Degraded { reason } => {
                Some(crate::i18n::translate(reason.locale_key()).into_owned())
            }
            CapabilityState::Supported => match watch_state {
                CapabilityState::Degraded { reason } => {
                    Some(crate::i18n::translate(reason.locale_key()).into_owned())
                }
                CapabilityState::Supported | CapabilityState::Unsupported { .. } => None,
            },
        },
    }
}

fn render_env_capability_banner(
    warning: &str,
    ui_scale: f32,
    palette: &ThemePalette,
) -> AnyElement {
    div()
        .w_full()
        .rounded(px(spx(ui_scale, 8.0)))
        .bg(palette.accent_amber_soft)
        .py(px(spx(ui_scale, 6.5)))
        .px(px(spx(ui_scale, 10.0)))
        .text_size(px(spx(ui_scale, 9.2)))
        .line_height(px(spx(ui_scale, 13.0)))
        .text_color(palette.accent_amber_ink)
        .child(warning.to_owned())
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "tech stack card binds badge label/colors, headline, description, scale, weight, and theme palette"
)]
fn tech_stack_card(
    badge: &str,
    badge_bg: Hsla,
    badge_fg: Hsla,
    headline: &str,
    subtitle: &str,
    ui_scale: f32,
    bold_weight: FontWeight,
    palette: &ThemePalette,
) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .min_h(px(spx(ui_scale, 66.0)))
        .rounded(px(spx(ui_scale, LayoutSpec::SETTINGS_CARD_RADIUS)))
        .bg(palette.bg_subcard)
        .pt(px(spx(ui_scale, 9.0)))
        .pb(px(spx(ui_scale, 10.0)))
        .px(px(spx(ui_scale, 10.0)))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(spx(ui_scale, 4.0)))
        .child(
            div()
                .rounded(px(spx(ui_scale, 4.0)))
                .bg(badge_bg)
                .py(px(spx(ui_scale, 1.5)))
                .px(px(spx(ui_scale, 5.5)))
                .text_size(px(spx(ui_scale, 8.5)))
                .line_height(px(spx(ui_scale, 10.5)))
                .font_weight(bold_weight)
                .text_color(badge_fg)
                .child(badge.to_owned()),
        )
        .child(
            div()
                .w_full()
                .text_size(px(spx(ui_scale, 10.5)))
                .line_height(px(spx(ui_scale, 13.5)))
                .font_weight(bold_weight)
                .text_color(palette.text_primary)
                .truncate()
                .child(headline.to_owned()),
        )
        .child(
            div()
                .w_full()
                .text_size(px(spx(ui_scale, 9.0)))
                .line_height(px(spx(ui_scale, 12.5)))
                .text_color(palette.text_muted)
                .truncate()
                .child(subtitle.to_owned()),
        )
        .into_any_element()
}

fn external_pill_btn(
    id: &'static str,
    label: &str,
    url: &'static str,
    latin_font: bool,
    system: Arc<dyn SystemBackend>,
    ui_scale: f32,
    palette: &ThemePalette,
) -> AnyElement {
    div()
        .id(id)
        .cursor_pointer()
        .rounded(px(spx(ui_scale, 7.0)))
        .bg(palette.bg_control_secondary)
        .hover(|st| st.opacity(0.86))
        .py(px(spx(ui_scale, 4.5)))
        .px(px(spx(ui_scale, 9.0)))
        .when(latin_font, |el| el.font_family(inter_font_family()))
        .text_size(px(spx(ui_scale, 9.5)))
        .line_height(px(spx(ui_scale, 12.0)))
        .font_weight(if latin_font {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(palette.text_secondary)
        .on_click(move |_, _, _| {
            if !was_blind_drag_consumed() {
                let _ = system.open_external_url(url);
            }
        })
        .child(label.to_owned())
        .into_any_element()
}
