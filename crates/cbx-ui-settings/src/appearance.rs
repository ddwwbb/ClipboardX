//! Appearance, theme pairs, custom colors, typography and motion preferences.

use cbx_domain::{
    AppConfig, DsType, LayoutSpec, ListItemStyle, RgbColor, ThemeId, ThemeMode, TrayFeedback,
    TrayIconStyle,
};
use cbx_ui_primitives::{
    ThemePalette, fpx, hex_to_hsla, mono_font_family, parse_hex_str_hsla,
    reset_blind_drag_click_guard, themed_brand_mark, ui_font_family, was_blind_drag_consumed,
};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, FontWeight, MouseButton, SharedString, Window, div, px,
};

use cbx_ui_core::platform_bridge::ui_weight_bold;

use super::SettingsView;
use super::shared::{
    SegmentedTrackSpec, SettingsTitleStyle, SettingsTypography, bento_horizontal_card,
    bento_subcard, card_action_btn, recessed_input_slot, sec_head, spx, status_banner,
    title_subtitle_stack, tone_badge, two_col_row,
};

const CUSTOM_SURFACE_SWATCHES: &[&str] = &["#EFF2F7", "#F3F1EC", "#F4F6FA", "#14171D"];
const CUSTOM_ACCENT_SWATCHES: &[&str] = &["#2965B5", "#147D64", "#E76D28", "#475569"];

#[derive(Clone, Copy)]
enum ScaleTarget {
    Font,
    Interface,
}

struct CustomColorCardSpec<'a> {
    key: &'static str,
    title: &'a str,
    subtitle: &'a str,
    presets: &'static [&'static str],
    active_hex: Option<&'a str>,
    input: &'a Entity<InputState>,
    is_surface: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum ParsedCustomHex {
    Clear,
    Normalized(String),
    Invalid,
}

fn parse_custom_hex_input(raw: &str) -> ParsedCustomHex {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ParsedCustomHex::Clear;
    }
    match RgbColor::parse_hex(trimmed) {
        Some(hex) => ParsedCustomHex::Normalized(hex.to_hex_uppercase()),
        None => ParsedCustomHex::Invalid,
    }
}

impl SettingsView {
    fn set_custom_hex_slot(
        &mut self,
        is_surface: bool,
        hex: Option<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let display = hex.clone().unwrap_or_default();
        let input = if is_surface {
            &self.appearance.surface_hex_input
        } else {
            &self.appearance.accent_hex_input
        };
        input.update(cx, |s, cx| s.set_value(display, window, cx));
        self.ports.config().update_config(|c| {
            if is_surface {
                c.portable.custom_surface_hex = hex;
            } else {
                c.portable.custom_accent_hex = hex;
            }
        });
    }

    fn apply_custom_hex_input(
        &mut self,
        is_surface: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let input = if is_surface {
            &self.appearance.surface_hex_input
        } else {
            &self.appearance.accent_hex_input
        };
        let raw = input.read(cx).value().to_string();
        match parse_custom_hex_input(&raw) {
            ParsedCustomHex::Clear => {
                self.appearance.custom_color_error = None;
                self.ports.config().update_config(|c| {
                    if is_surface {
                        c.portable.custom_surface_hex = None;
                    } else {
                        c.portable.custom_accent_hex = None;
                    }
                });
            }
            ParsedCustomHex::Normalized(normalized) => {
                self.appearance.custom_color_error = None;
                self.set_custom_hex_slot(is_surface, Some(normalized), window, cx);
            }
            ParsedCustomHex::Invalid => {
                self.appearance.custom_color_error =
                    Some(cbx_config::t!("settings.appearance.custom_hex_invalid").into_owned());
            }
        }
        cx.notify();
    }

    pub(super) fn apply_surface_hex_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.apply_custom_hex_input(true, window, cx);
    }

    pub(super) fn apply_accent_hex_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.apply_custom_hex_input(false, window, cx);
    }

    /// Renders the Appearance & Theme settings page.
    pub(super) fn render_appearance(
        &self,
        cfg: &AppConfig,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let s = cfg.ui_scale_factor();
        let bold = ui_weight_bold();

        let preset_card = self.render_appearance_preset_card(cfg, s, bold, palette, cx);

        let wcag_badge = tone_badge(
            cbx_config::t!("settings.appearance.wcag_guard_badge").into_owned(),
            palette.accent_green_soft,
            palette.accent_green_ink,
            SettingsTypography::BADGE_PX,
            FontWeight::MEDIUM,
            s,
        )
        .into_any_element();

        let custom_colors_row = two_col_row(
            self.render_custom_color_card(
                CustomColorCardSpec {
                    key: "surface",
                    title: &cbx_config::t!("settings.appearance.custom_surface_label"),
                    subtitle: &cbx_config::t!("settings.appearance.custom_surface_short_sub"),
                    presets: CUSTOM_SURFACE_SWATCHES,
                    active_hex: cfg.portable.custom_surface_hex.as_deref(),
                    input: &self.appearance.surface_hex_input,
                    is_surface: true,
                },
                s,
                palette,
                cx,
            ),
            self.render_custom_color_card(
                CustomColorCardSpec {
                    key: "accent",
                    title: &cbx_config::t!("settings.appearance.custom_accent_label"),
                    subtitle: &cbx_config::t!("settings.appearance.custom_accent_short_sub"),
                    presets: CUSTOM_ACCENT_SWATCHES,
                    active_hex: cfg.portable.custom_accent_hex.as_deref(),
                    input: &self.appearance.accent_hex_input,
                    is_surface: false,
                },
                s,
                palette,
                cx,
            ),
            8.0,
            s,
        );

        let live_dim = div()
            .font_family(mono_font_family())
            .text_size(px(spx(s, SettingsTypography::CONTROL_LABEL_PX)))
            .line_height(px(spx(s, SettingsTypography::CONTROL_LABEL_LH)))
            .font_weight(FontWeight::MEDIUM)
            .text_color(palette.accent_blue)
            .child(format!(
                "{:.0} × {:.0} px",
                cfg.scaled_dual_width(),
                cfg.scaled_window_height()
            ))
            .into_any_element();

        let row_style_spec = SegmentedTrackSpec {
            pill_pad_y: 3.5,
            pill_pad_x: 7.0,
            ..SegmentedTrackSpec::settings_compact(s)
        };
        let list_style_card = bento_horizontal_card(
            &cbx_config::t!("settings.appearance.row_style_title"),
            None,
            Some(&cbx_config::t!("settings.appearance.row_style_sub")),
            self.config_enum_segmented(
                "list-item-style-seg",
                row_style_spec,
                bold,
                palette,
                cfg.portable.list_item_style,
                ListItemStyle::ALL
                    .iter()
                    .copied()
                    .map(|style| (cbx_config::t!(style.i18n_key()).into_owned(), style)),
                |c, style| c.portable.list_item_style = style,
                cx,
            ),
            SettingsTypography::CARD_PAD_Y,
            12.0,
            11.0,
            s,
            palette,
        );

        let font_scale_card = self.render_scale_card(ScaleTarget::Font, cfg, palette, cx);
        let ui_scale_card = self.render_scale_card(ScaleTarget::Interface, cfg, palette, cx);

        let motion_row = two_col_row(
            self.config_switch_card(
                "toggle-vibrancy",
                &cbx_config::t!("settings.appearance.vibrancy_label"),
                &cbx_config::t!("settings.appearance.vibrancy_short_sub"),
                cfg.portable.window_vibrancy,
                false,
                s,
                palette,
                cx,
                |c| c.portable.window_vibrancy = !c.portable.window_vibrancy,
            ),
            self.config_switch_card(
                "toggle-smooth-morph",
                &cbx_config::t!("settings.appearance.smooth_fade_label"),
                &cbx_config::t!("settings.appearance.smooth_fade_sub"),
                cfg.portable.smooth_collapse_animation,
                false,
                s,
                palette,
                cx,
                |c| c.portable.smooth_collapse_animation = !c.portable.smooth_collapse_animation,
            ),
            7.0,
            s,
        );

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(spx(s, 8.0)))
            .child(sec_head(
                &cbx_config::t!("settings.appearance.preset_section_title"),
                None,
                s,
                palette,
            ))
            .child(preset_card)
            .child(sec_head(
                &cbx_config::t!("settings.appearance.custom_colors_title"),
                Some(wcag_badge),
                s,
                palette,
            ))
            .child(custom_colors_row)
            .when_some(self.appearance.custom_color_error.clone(), |el, err| {
                el.child(status_banner(
                    err,
                    palette.accent_red_soft,
                    palette.accent_red,
                    s,
                    false,
                ))
            })
            .child(sec_head(
                &cbx_config::t!("settings.appearance.density_section_title"),
                Some(live_dim),
                s,
                palette,
            ))
            .child(list_style_card)
            .child(font_scale_card)
            .child(ui_scale_card)
            .child(motion_row)
            .when(self.cached_capabilities.supports_tray_styling(), |el| {
                let segmented = || SegmentedTrackSpec {
                    pill_pad_y: 3.5,
                    pill_pad_x: 7.0,
                    ..SegmentedTrackSpec::settings_compact(s)
                };
                el.child(bento_horizontal_card(
                    &cbx_config::t!("settings.appearance.tray_style"),
                    None,
                    Some(&cbx_config::t!("settings.appearance.tray_style_sub")),
                    self.config_enum_segmented(
                        "tray-style",
                        segmented(),
                        bold,
                        palette,
                        cfg.portable.tray_icon_style,
                        [
                            (
                                cbx_config::t!("settings.appearance.tray_native").into_owned(),
                                TrayIconStyle::Native,
                            ),
                            (
                                cbx_config::t!("settings.appearance.tray_official").into_owned(),
                                TrayIconStyle::Official,
                            ),
                            (
                                cbx_config::t!("settings.appearance.tray_color").into_owned(),
                                TrayIconStyle::Color,
                            ),
                            (
                                cbx_config::t!("settings.appearance.tray_theme").into_owned(),
                                TrayIconStyle::Theme,
                            ),
                        ],
                        |c, value| c.portable.tray_icon_style = value,
                        cx,
                    ),
                    SettingsTypography::CARD_PAD_Y,
                    12.0,
                    11.0,
                    s,
                    palette,
                ))
                .child(bento_horizontal_card(
                    &cbx_config::t!("settings.appearance.tray_effect"),
                    None,
                    Some(&cbx_config::t!("settings.appearance.tray_effect_sub")),
                    self.config_enum_segmented(
                        "tray-feedback",
                        segmented(),
                        bold,
                        palette,
                        cfg.portable.tray_feedback,
                        [
                            (
                                cbx_config::t!("settings.appearance.tray_light").into_owned(),
                                TrayFeedback::Light,
                            ),
                            (
                                cbx_config::t!("settings.appearance.tray_bounce").into_owned(),
                                TrayFeedback::Bounce,
                            ),
                            (
                                cbx_config::t!("settings.appearance.tray_off").into_owned(),
                                TrayFeedback::Off,
                            ),
                        ],
                        |c, value| c.portable.tray_feedback = value,
                        cx,
                    ),
                    SettingsTypography::CARD_PAD_Y,
                    12.0,
                    11.0,
                    s,
                    palette,
                ))
            })
            .into_any_element()
    }

    /// Renders the theme mode selector card with independent light and dark presets.
    fn render_appearance_preset_card(
        &self,
        cfg: &AppConfig,
        s: f32,
        bold: FontWeight,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let mode_spec = SegmentedTrackSpec {
            pill_pad_y: 3.5,
            pill_pad_x: 9.0,
            ..SegmentedTrackSpec::settings_compact(s)
        };
        bento_subcard(
            SettingsTypography::CARD_PAD_Y,
            12.0,
            9.0,
            LayoutSpec::SETTINGS_CARD_RADIUS,
            s,
            palette,
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(spx(s, 8.0)))
                .child(title_subtitle_stack(
                    cbx_config::t!("settings.appearance.theme_mode").into_owned(),
                    Some(
                        if cfg.portable.custom_surface_hex.is_some()
                            || cfg.portable.custom_accent_hex.is_some()
                        {
                            cbx_config::t!("settings.appearance.preset_override").into_owned()
                        } else {
                            cbx_config::t!("settings.appearance.mode_follow_os_sub").into_owned()
                        },
                    ),
                    SettingsTitleStyle::Card,
                    false,
                    s,
                    palette,
                ))
                .child(self.config_enum_segmented(
                    "theme-mode-seg",
                    mode_spec,
                    bold,
                    palette,
                    cfg.portable.theme_mode,
                    [
                        (
                            cbx_config::t!("settings.appearance.mode_system_short").into_owned(),
                            ThemeMode::System,
                        ),
                        (
                            cbx_config::t!("settings.appearance.mode_dark_short").into_owned(),
                            ThemeMode::AlwaysDark,
                        ),
                        (
                            cbx_config::t!("settings.appearance.mode_light_short").into_owned(),
                            ThemeMode::AlwaysLight,
                        ),
                    ],
                    |c, mode| c.portable.theme_mode = mode,
                    cx,
                )),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(spx(s, 8.0)))
                .child(title_subtitle_stack(
                    cbx_config::t!("settings.appearance.renderer").into_owned(),
                    Some(cbx_config::t!("settings.appearance.renderer_sub").into_owned()),
                    SettingsTitleStyle::Card,
                    false,
                    s,
                    palette,
                ))
                .child(self.config_enum_segmented(
                    "renderer-mode-seg",
                    mode_spec,
                    bold,
                    palette,
                    cfg.local.render_preference,
                    [
                        (
                            cbx_config::t!("settings.appearance.renderer_auto").into_owned(),
                            cbx_domain::RenderPreference::Auto,
                        ),
                        (
                            cbx_config::t!("settings.appearance.renderer_cpu").into_owned(),
                            cbx_domain::RenderPreference::Cpu,
                        ),
                        (
                            cbx_config::t!("settings.appearance.renderer_gpu").into_owned(),
                            cbx_domain::RenderPreference::Gpu,
                        ),
                    ],
                    |c, mode| c.local.render_preference = mode,
                    cx,
                )),
        )
        .child(self.render_theme_presets(cfg, s, palette, cx))
        .into_any_element()
    }

    fn render_theme_presets(
        &self,
        cfg: &AppConfig,
        ui_scale: f32,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let s = ui_scale;
        let mut grid = div().w_full().flex().flex_col().gap(px(spx(s, 6.)));
        for (dark, label, selected) in [
            (
                false,
                cbx_config::t!("settings.appearance.preset_light"),
                cfg.portable.light_theme,
            ),
            (
                true,
                cbx_config::t!("settings.appearance.preset_dark"),
                cfg.portable.dark_theme,
            ),
        ] {
            let mut row = div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(spx(s, 5.)))
                .child(
                    div()
                        .w(px(spx(s, 29.)))
                        .flex_shrink_0()
                        .text_size(px(spx(s, 10.5)))
                        .text_color(palette.text_secondary)
                        .child(label.into_owned()),
                );
            for &id in ThemeId::ALL.iter().filter(|id| id.is_dark() == dark) {
                let name = match id {
                    ThemeId::MinimalLight => {
                        cbx_config::t!("settings.appearance.preset_atelier_light")
                    }
                    ThemeId::ZedOneDark => {
                        cbx_config::t!("settings.appearance.preset_atelier_dark")
                    }
                    ThemeId::CatppuccinLatte => {
                        cbx_config::t!("settings.appearance.preset_latte_name")
                    }
                    ThemeId::CatppuccinMocha => {
                        cbx_config::t!("settings.appearance.preset_mocha_name")
                    }
                    ThemeId::TerracottaLight | ThemeId::TerracottaDark => {
                        cbx_config::t!("settings.appearance.preset_terracotta")
                    }
                    ThemeId::PineLight | ThemeId::PineDark => {
                        cbx_config::t!("settings.appearance.preset_pine")
                    }
                    ThemeId::IndigoLight | ThemeId::IndigoDark => {
                        cbx_config::t!("settings.appearance.preset_indigo")
                    }
                    ThemeId::BerryLight | ThemeId::BerryDark => {
                        cbx_config::t!("settings.appearance.preset_berry")
                    }
                };
                let active = id == selected;
                let tokens = id.tokens();
                let accent = hex_to_hsla(tokens.accent_blue, 1.);
                let ink = hex_to_hsla(tokens.text_primary, 1.);
                row = row.child(
                    div()
                        .id(SharedString::from(format!(
                            "theme-card-{}",
                            id.display_name()
                        )))
                        .debug_selector(move || id.display_name().into())
                        .cursor_pointer()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .h(px(spx(s, 47.)))
                        .rounded(px(spx(s, 8.)))
                        .bg(hex_to_hsla(tokens.bg_window, 1.))
                        .border(px(spx(s, 1.5)))
                        .border_color(if active {
                            accent
                        } else {
                            palette.divider_subtle
                        })
                        .hover(move |el| el.border_color(accent))
                        .on_mouse_down(MouseButton::Left, |_, _, _| reset_blind_drag_click_guard())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if was_blind_drag_consumed() {
                                return;
                            }
                            this.ports.config().update_config(|c| {
                                if dark {
                                    c.portable.dark_theme = id;
                                    if c.portable.theme_mode == ThemeMode::AlwaysLight {
                                        c.portable.theme_mode = ThemeMode::AlwaysDark;
                                    }
                                } else {
                                    c.portable.light_theme = id;
                                    if c.portable.theme_mode == ThemeMode::AlwaysDark {
                                        c.portable.theme_mode = ThemeMode::AlwaysLight;
                                    }
                                }
                            });
                            cx.notify();
                        }))
                        .child(themed_brand_mark(spx(s, 23.), accent))
                        .child(
                            div()
                                .w_full()
                                .text_center()
                                .truncate()
                                .text_size(px(spx(s, 10.5)))
                                .line_height(px(spx(s, 14.)))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(ink)
                                .child(name.into_owned()),
                        )
                        .when(active, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .top(px(spx(s, 4.)))
                                    .right(px(spx(s, 4.)))
                                    .size(px(spx(s, 6.)))
                                    .rounded_full()
                                    .bg(accent),
                            )
                        }),
                );
            }
            grid = grid.child(row);
        }
        grid.into_any_element()
    }

    fn render_custom_color_card(
        &self,
        spec: CustomColorCardSpec<'_>,
        ui_scale: f32,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let is_surface = spec.is_surface;
        let s = ui_scale;

        bento_subcard(
            SettingsTypography::CARD_PAD_Y,
            12.0,
            7.5,
            LayoutSpec::SETTINGS_CARD_RADIUS,
            s,
            palette,
        )
        .child(title_subtitle_stack(
            spec.title,
            Some(spec.subtitle.to_owned()),
            SettingsTitleStyle::Card,
            false,
            s,
            palette,
        ))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(spx(s, 6.0)))
                .children(
                    spec.presets
                        .iter()
                        .copied()
                        .enumerate()
                        .map(|(idx, hex_str)| {
                            let selected = spec
                                .active_hex
                                .is_some_and(|cur| cur.eq_ignore_ascii_case(hex_str))
                                || (spec.active_hex.is_none() && idx == 0);
                            let swatch_color =
                                parse_hex_str_hsla(hex_str).unwrap_or(palette.accent_blue);
                            div()
                                .id(SharedString::from(format!(
                                    "custom-swatch-{}-{}",
                                    spec.key, hex_str
                                )))
                                .cursor_pointer()
                                .size(px(spx(s, 18.0)))
                                .rounded(px(999.0))
                                .bg(if selected {
                                    palette.accent_blue_soft
                                } else {
                                    gpui_kit::transparent_black()
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(MouseButton::Left, |_, _, _| {
                                    reset_blind_drag_click_guard();
                                })
                                .on_click(cx.listener(move |this, _, win, cx| {
                                    if !was_blind_drag_consumed() {
                                        this.appearance.custom_color_error = None;
                                        this.set_custom_hex_slot(
                                            is_surface,
                                            Some(hex_str.to_owned()),
                                            win,
                                            cx,
                                        );
                                        cx.notify();
                                    }
                                }))
                                .child(
                                    div()
                                        .size(px(spx(s, if selected { 13.0 } else { 15.0 })))
                                        .rounded(px(999.0))
                                        .bg(swatch_color),
                                )
                        }),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(spx(s, 5.0)))
                .child(
                    div().flex_1().min_w_0().child(
                        recessed_input_slot(
                            format!("custom-hex-shield-{}", spec.key),
                            spec.input,
                            25.0,
                            SettingsTypography::CONTROL_LABEL_PX,
                            true,
                            None,
                            s,
                            palette,
                        )
                        .rounded(px(spx(s, 6.0))),
                    ),
                )
                .child(card_action_btn(
                    SharedString::from(format!("custom-hex-apply-{}", spec.key)),
                    &cbx_config::t!("settings.appearance.custom_apply"),
                    25.0,
                    8.5,
                    SettingsTypography::HINT_PX,
                    palette.accent_blue,
                    palette.accent_on_primary,
                    FontWeight::MEDIUM,
                    false,
                    false,
                    s,
                    cx.listener(move |this, _, win, cx| {
                        this.apply_custom_hex_input(is_surface, win, cx);
                    }),
                ))
                .child(card_action_btn(
                    SharedString::from(format!("custom-hex-reset-{}", spec.key)),
                    &cbx_config::t!("settings.appearance.custom_reset"),
                    25.0,
                    7.5,
                    SettingsTypography::HINT_PX,
                    palette.bg_control_secondary,
                    palette.text_tertiary,
                    FontWeight::MEDIUM,
                    false,
                    false,
                    s,
                    cx.listener(move |this, _, win, cx| {
                        this.appearance.custom_color_error = None;
                        this.set_custom_hex_slot(is_surface, None, win, cx);
                        cx.notify();
                    }),
                )),
        )
        .into_any_element()
    }

    fn render_scale_card(
        &self,
        target: ScaleTarget,
        cfg: &AppConfig,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let s = cfg.ui_scale_factor();
        let (id, title, current, min, max, step, default) = match target {
            ScaleTarget::Font => (
                "font-scale",
                cbx_config::t!("settings.appearance.font_scale"),
                cfg.normalized_font_scale_percent(),
                AppConfig::FONT_SCALE_MIN,
                AppConfig::FONT_SCALE_MAX,
                AppConfig::FONT_SCALE_STEP,
                AppConfig::FONT_SCALE_DEFAULT,
            ),
            ScaleTarget::Interface => (
                "ui-scale",
                cbx_config::t!("settings.appearance.ui_scale_label"),
                cfg.normalized_ui_scale_percent(),
                AppConfig::UI_SCALE_MIN,
                AppConfig::UI_SCALE_MAX,
                AppConfig::UI_SCALE_STEP,
                AppConfig::UI_SCALE_DEFAULT,
            ),
        };
        // Report the independent text size before global zoom, as in the history list.
        let value = match target {
            ScaleTarget::Font => {
                format!("{} px", fpx(1., cfg.font_scale_factor(), DsType::BODY_PX))
            }
            ScaleTarget::Interface => format!("{current}%"),
        };
        let button = |suffix: &str, label: &str, delta: i16, disabled: bool| {
            let reset = delta == 0;
            card_action_btn(
                format!("{id}-{suffix}"),
                label,
                25.,
                8.,
                if reset {
                    SettingsTypography::HINT_PX
                } else {
                    DsType::BODY_PX
                },
                palette.bg_control_secondary,
                if reset {
                    palette.accent_blue_ink
                } else {
                    palette.text_primary
                },
                FontWeight::MEDIUM,
                disabled,
                false,
                s,
                cx.listener(move |this, _, _, cx| {
                    this.ports.config().update_config(|c| match target {
                        ScaleTarget::Font => {
                            let next = if reset {
                                default
                            } else {
                                AppConfig::step_font_scale(c.normalized_font_scale_percent(), delta)
                            };
                            c.set_font_scale_percent(next);
                        }
                        ScaleTarget::Interface => {
                            let next = if reset {
                                default
                            } else {
                                AppConfig::step_ui_scale(c.normalized_ui_scale_percent(), delta)
                            };
                            c.apply_ui_scale_percent(next);
                        }
                    });
                    cx.notify();
                }),
            )
        };
        let controls = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(spx(s, 4.)))
            .child(button("dec", "−", -(step as i16), current <= min))
            .child(
                div()
                    .debug_selector(move || format!("{id}-value"))
                    .w(px(spx(s, 58.)))
                    .text_center()
                    .whitespace_nowrap()
                    .font_family(mono_font_family())
                    .text_size(px(spx(s, SettingsTypography::CONTROL_LABEL_PX)))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.text_primary)
                    .child(value),
            )
            .child(button("inc", "+", step as i16, current >= max))
            .child(button(
                "reset",
                &cbx_config::t!("settings.appearance.scale_reset"),
                0,
                current == default,
            ));
        let subtitle = match target {
            ScaleTarget::Font => div()
                .debug_selector(|| "font-scale-live-preview".into())
                .font_family(ui_font_family())
                .text_size(px(cfg.scaled_font_px(DsType::BODY_PX)))
                .line_height(px(cfg.scaled_font_px(DsType::BODY_LH)))
                .child(cbx_config::t!("settings.appearance.font_scale_sub").into_owned()),
            ScaleTarget::Interface => div()
                .text_size(px(spx(s, SettingsTypography::CARD_SUBTITLE_PX)))
                .line_height(px(spx(s, SettingsTypography::CARD_SUBTITLE_LH)))
                .child(cbx_config::t!("settings.appearance.ui_scale_sub").into_owned()),
        };
        bento_subcard(
            SettingsTypography::CARD_PAD_Y,
            12.,
            8.,
            LayoutSpec::SETTINGS_CARD_RADIUS,
            s,
            palette,
        )
        .debug_selector(move || format!("{id}-card"))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(spx(s, 10.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(spx(s, SettingsTypography::TITLE_SUBTITLE_GAP)))
                        .child(
                            div()
                                .text_size(px(spx(s, SettingsTypography::CARD_TITLE_PX)))
                                .line_height(px(spx(s, SettingsTypography::CARD_TITLE_LH)))
                                .font_weight(SettingsTypography::CARD_TITLE_WEIGHT)
                                .text_color(palette.text_primary)
                                .child(title.into_owned()),
                        )
                        .child(subtitle.text_color(palette.text_secondary)),
                )
                .child(controls),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_hex_input_parser_handles_empty_shorthand_and_invalid_values() {
        assert_eq!(parse_custom_hex_input("   "), ParsedCustomHex::Clear);
        assert_eq!(
            parse_custom_hex_input("#f3f1ec"),
            ParsedCustomHex::Normalized("#F3F1EC".to_owned())
        );
        assert_eq!(
            parse_custom_hex_input("25a"),
            ParsedCustomHex::Normalized("#2255AA".to_owned())
        );
        assert_eq!(parse_custom_hex_input("#GGGGGG"), ParsedCustomHex::Invalid);
    }
}
