//! Borderless tonal-layering color tokens, unified 24-bit sRGB color math, custom palette
//! derivation, and shared layout constants.

use serde::{Deserialize, Serialize};

use crate::BadgeTone;

/// Built-in high-contrast desktop theme identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeId {
    #[default]
    ZedOneDark,
    CatppuccinMocha,
    MinimalLight,
    CatppuccinLatte,
    TerracottaLight,
    TerracottaDark,
    PineLight,
    PineDark,
    IndigoLight,
    IndigoDark,
    BerryLight,
    BerryDark,
}

impl ThemeId {
    pub const ALL: &'static [Self] = &[
        Self::MinimalLight,
        Self::CatppuccinLatte,
        Self::TerracottaLight,
        Self::PineLight,
        Self::IndigoLight,
        Self::BerryLight,
        Self::ZedOneDark,
        Self::CatppuccinMocha,
        Self::TerracottaDark,
        Self::PineDark,
        Self::IndigoDark,
        Self::BerryDark,
    ];

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::MinimalLight => "Atelier Light",
            Self::ZedOneDark => "Atelier Dark",
            Self::CatppuccinLatte => "Caramel Latte",
            Self::CatppuccinMocha => "Roast Mocha",
            Self::TerracottaLight => "Terracotta Light",
            Self::TerracottaDark => "Terracotta Dark",
            Self::PineLight => "Pine Fold Light",
            Self::PineDark => "Pine Fold Dark",
            Self::IndigoLight => "Indigo Sea Light",
            Self::IndigoDark => "Indigo Sea Dark",
            Self::BerryLight => "Berry Wax Light",
            Self::BerryDark => "Berry Wax Dark",
        }
    }

    pub const fn is_dark(self) -> bool {
        matches!(
            self,
            Self::ZedOneDark
                | Self::CatppuccinMocha
                | Self::TerracottaDark
                | Self::PineDark
                | Self::IndigoDark
                | Self::BerryDark
        )
    }

    pub const fn tokens(self) -> ThemeTokens {
        match self {
            Self::ZedOneDark => ONE_DARK_TOKENS,
            Self::MinimalLight => MINIMAL_LIGHT_TOKENS,
            Self::CatppuccinMocha => CATPPUCCIN_MOCHA_TOKENS,
            Self::CatppuccinLatte => CATPPUCCIN_LATTE_TOKENS,
            Self::TerracottaLight => {
                MINIMAL_LIGHT_TOKENS.paper_variant(0xF7F1E8, 0xAD431F, 0xEFE3D2)
            }
            Self::TerracottaDark => ONE_DARK_TOKENS.paper_variant(0x1E1916, 0xE57A4E, 0x2E2520),
            Self::PineLight => MINIMAL_LIGHT_TOKENS.paper_variant(0xF4F5EE, 0x2F6B4F, 0xE2EAE0),
            Self::PineDark => ONE_DARK_TOKENS.paper_variant(0x151B18, 0x5DB389, 0x222C26),
            Self::IndigoLight => MINIMAL_LIGHT_TOKENS.paper_variant(0xF2F4F2, 0x1F5F82, 0xDEE9EE),
            Self::IndigoDark => ONE_DARK_TOKENS.paper_variant(0x131A20, 0x5EA8CC, 0x1E2A33),
            Self::BerryLight => MINIMAL_LIGHT_TOKENS.paper_variant(0xF8F2F0, 0xA63448, 0xEFE0E0),
            Self::BerryDark => ONE_DARK_TOKENS.paper_variant(0x1F1617, 0xE06B7D, 0x2F2123),
        }
    }
}

/// System/manual theme selection mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    AlwaysDark,
    AlwaysLight,
}

/// The paper pieces use the same inks as the selected panel theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrayColors {
    pub cover: RgbColor,
    pub fold: RgbColor,
    pub clasp: RgbColor,
    pub reverse: RgbColor,
}

impl From<ThemeTokens> for TrayColors {
    fn from(theme: ThemeTokens) -> Self {
        Self {
            cover: theme.accent_blue,
            fold: theme.accent_green.mix(theme.accent_blue, 0.18),
            clasp: theme.accent_amber.mix(theme.accent_blue, 0.08),
            reverse: theme.accent_blue.mix(theme.text_primary, 0.45),
        }
    }
}

/// Cache key identifying an active resolved theme configuration for zero-recompute token caching.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThemeSignature {
    pub base_theme: ThemeId,
    pub custom_surface_hex: Option<String>,
    pub custom_accent_hex: Option<String>,
    pub window_vibrancy: bool,
}

/// Unified 24-bit sRGB color shared across theme tokens, custom color derivation, and screen
/// magnifier pixel grids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn from_hex(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as u8,
            g: ((hex >> 8) & 0xFF) as u8,
            b: (hex & 0xFF) as u8,
        }
    }

    pub const fn to_u32(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    /// Parses `#RRGGBB`, `RRGGBB`, or shorthand `#RGB` / `RGB` strings into an [`RgbColor`].
    pub fn parse_hex(raw: &str) -> Option<Self> {
        // Strip at most one leading '#' and require pure ASCII hex digits. `trim_start_matches('#')`
        // plus `from_str_radix` would silently accept malformed inputs such as "##123456" or
        // "+12345" (Rust's radix parser permits a leading '+').
        let cleaned = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
        if cleaned.is_empty() || !cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        match cleaned.len() {
            6 => u32::from_str_radix(cleaned, 16).ok().map(Self::from_hex),
            3 => {
                let mut expanded = String::with_capacity(6);
                for ch in cleaned.chars() {
                    expanded.push(ch);
                    expanded.push(ch);
                }
                u32::from_str_radix(&expanded, 16).ok().map(Self::from_hex)
            }
            _ => None,
        }
    }

    /// Formats the color as an uppercase `#RRGGBB` string.
    pub fn to_hex_uppercase(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Formats the color as CSS `rgb(r, g, b)`.
    pub fn to_rgb_css(self) -> String {
        format!("rgb({}, {}, {})", self.r, self.g, self.b)
    }

    /// Fast integer luma (`0..=255`) for picking high-contrast reticle outlines.
    pub const fn luma_u8(self) -> u8 {
        ((299 * (self.r as u32) + 587 * (self.g as u32) + 114 * (self.b as u32)) / 1000) as u8
    }

    /// Computes standard WCAG 2.1 sRGB relative luminance in `[0.0, 1.0]`.
    pub fn relative_luminance(self) -> f64 {
        let lin = |u: u8| {
            let v = f64::from(u) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// Computes WCAG contrast ratio against `other` in `[1.0, 21.0]`.
    pub fn contrast_ratio(self, other: Self) -> f64 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    /// Returns `true` when this color is visually dark and pairs best with light foreground text.
    pub fn is_dark(self) -> bool {
        self.relative_luminance() < 0.28
    }

    /// Blends `self` toward `other` by `t` in `[0.0, 1.0]` in sRGB space.
    pub fn mix(self, other: Self, t: f32) -> Self {
        let p = t.clamp(0.0, 1.0);
        let blend = |a: u8, b: u8| -> u8 {
            ((f32::from(a) + (f32::from(b) - f32::from(a)) * p)
                .round()
                .clamp(0.0, 255.0)) as u8
        };
        Self::new(
            blend(self.r, other.r),
            blend(self.g, other.g),
            blend(self.b, other.b),
        )
    }

    pub const fn as_rgba_f32(self, alpha: f32) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            alpha,
        ]
    }
}

/// Borderless four-tier tonal-layering color tokens for each desktop theme:
/// - `L0` (`bg_window`): pure seamless outer shell, left list plane, popovers, and sticker frames
/// - `L1` (`bg_surface`): right content island, segmented tracks, and sticker slots
/// - `L2` (`bg_subcard` / `bg_recessed`): white Bento subcards inside `L1`, or recessed inputs / row hover
/// - `L3` (`bg_selected`): borderless soft-blue selection highlight without vertical bars
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeTokens {
    pub bg_window: RgbColor,
    pub bg_surface: RgbColor,
    pub bg_subcard: RgbColor,
    pub bg_recessed: RgbColor,
    pub bg_control_secondary: RgbColor,
    pub bg_hover: RgbColor,
    pub bg_selected: RgbColor,
    pub bg_selected_keycap: RgbColor,
    pub bg_keycap: RgbColor,
    pub divider_subtle: RgbColor,
    pub toggle_off: RgbColor,
    pub scrollbar_track: RgbColor,
    pub scrollbar_thumb: RgbColor,
    pub text_primary: RgbColor,
    pub text_secondary: RgbColor,
    pub text_tertiary: RgbColor,
    pub text_muted: RgbColor,
    pub text_placeholder: RgbColor,
    pub accent_blue: RgbColor,
    pub accent_blue_soft: RgbColor,
    pub accent_blue_ink: RgbColor,
    pub accent_green: RgbColor,
    pub accent_green_soft: RgbColor,
    pub accent_green_ink: RgbColor,
    pub accent_amber: RgbColor,
    pub accent_amber_soft: RgbColor,
    pub accent_amber_ink: RgbColor,
    pub accent_purple: RgbColor,
    pub accent_purple_soft: RgbColor,
    pub accent_purple_ink: RgbColor,
    pub accent_red: RgbColor,
    pub accent_red_soft: RgbColor,
    pub accent_red_ink: RgbColor,
    pub accent_on_primary: RgbColor,
    pub shadow_primary_alpha: u8,
    pub shadow_tight_alpha: u8,
}

impl ThemeTokens {
    /// Paper editions inherit semantic inks from the corresponding Atelier palette.
    const fn paper_variant(mut self, window: u32, accent: u32, paper: u32) -> Self {
        const fn blend(a: RgbColor, b: RgbColor, percent: u32) -> RgbColor {
            const fn channel(a: u8, b: u8, t: u32) -> u8 {
                ((a as u32 * (100 - t) + b as u32 * t + 50) / 100) as u8
            }
            RgbColor::new(
                channel(a.r, b.r, percent),
                channel(a.g, b.g, percent),
                channel(a.b, b.b, percent),
            )
        }
        let base = RgbColor::from_hex(window);
        let sheet = RgbColor::from_hex(paper);
        let ink = RgbColor::from_hex(accent);
        let dark = base.luma_u8() < 128;
        self.bg_window = base;
        self.bg_surface = if dark {
            sheet
        } else {
            blend(base, RgbColor::from_hex(0xFFFFFF), 65)
        };
        self.bg_subcard = if dark {
            blend(sheet, self.text_primary, 5)
        } else {
            base
        };
        self.bg_recessed = if dark {
            blend(base, RgbColor::from_hex(0), 20)
        } else {
            sheet
        };
        self.bg_control_secondary = blend(sheet, self.text_primary, 6);
        self.bg_hover = blend(sheet, ink, 9);
        self.bg_selected = blend(base, ink, if dark { 21 } else { 13 });
        self.bg_selected_keycap = blend(base, ink, if dark { 34 } else { 24 });
        self.bg_keycap = blend(self.bg_surface, self.text_primary, 9);
        self.divider_subtle = blend(base, self.text_primary, 16);
        self.toggle_off = blend(base, self.text_primary, 28);
        self.scrollbar_track = self.bg_recessed;
        self.scrollbar_thumb = self.toggle_off;
        self.accent_blue = ink;
        self.accent_blue_soft = self.bg_selected;
        self.accent_blue_ink = blend(ink, self.text_primary, if dark { 35 } else { 19 });
        self
    }

    /// Derives a cohesive borderless 4-level tonal palette when the user supplies a custom
    /// panel surface color and/or custom accent color (`#RRGGBB`). Returns `(tokens, is_dark)`.
    pub fn with_custom_colors(
        mut self,
        base_is_dark: bool,
        custom_surface_hex: Option<&str>,
        custom_accent_hex: Option<&str>,
    ) -> (Self, bool) {
        let surface_opt = custom_surface_hex.and_then(RgbColor::parse_hex);
        let accent_opt = custom_accent_hex.and_then(RgbColor::parse_hex);
        let is_dark = surface_opt.map_or(base_is_dark, RgbColor::is_dark);

        if let Some(surface) = surface_opt {
            if is_dark {
                let white = RgbColor::from_hex(0xFFFFFF);
                self.bg_window = surface;
                self.bg_surface = surface.mix(white, 0.055);
                self.bg_subcard = surface.mix(white, 0.105);
                self.bg_recessed = surface.mix(white, 0.075);
                self.bg_hover = surface.mix(white, 0.12);
                self.bg_control_secondary = surface.mix(white, 0.145);
                self.bg_keycap = surface.mix(white, 0.13);
                self.divider_subtle = surface.mix(white, 0.15);
                self.toggle_off = surface.mix(white, 0.22);
                self.scrollbar_track = self.bg_recessed;
                self.scrollbar_thumb = self.toggle_off;
                self.text_primary = RgbColor::from_hex(0xF1F4F9);
                self.text_secondary = RgbColor::from_hex(0xCBD5E1);
                self.text_tertiary = RgbColor::from_hex(0x94A3B8);
                self.text_muted = RgbColor::from_hex(0x94A3B8);
                self.text_placeholder = RgbColor::from_hex(0x64748B);
                self.accent_green = RgbColor::from_hex(0x22C55E);
                self.accent_green_soft = surface.mix(self.accent_green, 0.20);
                self.accent_green_ink = RgbColor::from_hex(0x86EFAC);
                self.accent_amber = RgbColor::from_hex(0xF59E0B);
                self.accent_amber_soft = surface.mix(self.accent_amber, 0.20);
                self.accent_amber_ink = RgbColor::from_hex(0xFCD34D);
                self.accent_purple = RgbColor::from_hex(0xA78BFA);
                self.accent_purple_soft = surface.mix(self.accent_purple, 0.22);
                self.accent_purple_ink = RgbColor::from_hex(0xDDD6FE);
                self.accent_red = RgbColor::from_hex(0xEF4444);
                self.accent_red_soft = surface.mix(self.accent_red, 0.20);
                self.accent_red_ink = RgbColor::from_hex(0xFCA5A5);
                self.shadow_primary_alpha = 102;
                self.shadow_tight_alpha = 41;
            } else {
                let win = surface;
                let ink = RgbColor::from_hex(0x0F172A);
                let white = RgbColor::from_hex(0xFFFFFF);
                let island = win.mix(ink, 0.036);
                let subcard = if win.relative_luminance() > 0.96 {
                    white
                } else {
                    win.mix(white, 0.72)
                };
                let recessed = win.mix(ink, 0.045);
                let secondary = win.mix(ink, 0.068);
                self.bg_window = win;
                self.bg_surface = island;
                self.bg_subcard = subcard;
                self.bg_recessed = recessed;
                self.bg_hover = recessed;
                self.bg_control_secondary = secondary;
                self.bg_keycap = win.mix(ink, 0.055);
                self.divider_subtle = RgbColor::from_hex(0xCBD5E1);
                self.toggle_off = RgbColor::from_hex(0xCBD5E1);
                self.scrollbar_track = self.bg_keycap;
                self.scrollbar_thumb = self.toggle_off;
                self.text_primary = ink;
                self.text_secondary = RgbColor::from_hex(0x475569);
                self.text_tertiary = RgbColor::from_hex(0x475569);
                self.text_muted = RgbColor::from_hex(0x64748B);
                self.text_placeholder = RgbColor::from_hex(0x94A3B8);
                self.accent_green = RgbColor::from_hex(0x16A34A);
                self.accent_green_soft = win.mix(self.accent_green, 0.13);
                self.accent_green_ink = RgbColor::from_hex(0x15803D);
                self.accent_amber = RgbColor::from_hex(0xD97706);
                self.accent_amber_soft = win.mix(self.accent_amber, 0.15);
                self.accent_amber_ink = RgbColor::from_hex(0xB45309);
                self.accent_purple = RgbColor::from_hex(0x7C3AED);
                self.accent_purple_soft = win.mix(self.accent_purple, 0.12);
                self.accent_purple_ink = RgbColor::from_hex(0x6D28D9);
                self.accent_red = RgbColor::from_hex(0xDC2626);
                self.accent_red_soft = win.mix(self.accent_red, 0.12);
                self.accent_red_ink = RgbColor::from_hex(0xB91C1C);
                self.shadow_primary_alpha = 61;
                self.shadow_tight_alpha = 26;
            }
        }

        if surface_opt.is_some() || accent_opt.is_some() {
            let accent = accent_opt.unwrap_or(self.accent_blue);
            self.accent_blue = accent;
            self.accent_blue_soft = if is_dark {
                self.bg_window.mix(accent, 0.22)
            } else {
                self.bg_window.mix(accent, 0.11)
            };
            self.accent_blue_ink = if is_dark {
                accent.mix(RgbColor::from_hex(0xFFFFFF), 0.45)
            } else {
                accent
            };
            self.bg_selected = if is_dark {
                self.bg_surface.mix(accent, 0.22)
            } else {
                self.bg_window.mix(accent, 0.10)
            };
            self.bg_selected_keycap = if is_dark {
                self.bg_surface.mix(accent, 0.34)
            } else {
                self.bg_window.mix(accent, 0.18)
            };
            let white = RgbColor::from_hex(0xFFFFFF);
            let dark_ink = RgbColor::from_hex(0x0F172A);
            self.accent_on_primary =
                if accent.contrast_ratio(white) >= accent.contrast_ratio(dark_ink) {
                    white
                } else {
                    dark_ink
                };
        }

        (self, is_dark)
    }

    /// Computes vibrant yet WCAG-accessible `(background, foreground)` RGB pairs for classic
    /// `26x26` type badge tiles across both light and dark themes (including custom surface/accent
    /// palettes).
    ///
    /// Compared with ultra-soft row highlights (`accent_*_soft`), classic tiles carry higher
    /// chromatic presence and remain visually distinct from both `bg_window` and `bg_selected`
    /// while preserving `>= 4.5:1` foreground contrast.
    pub fn classic_badge_colors(&self, is_dark: bool, tone: BadgeTone) -> (RgbColor, RgbColor) {
        let white = RgbColor::from_hex(0xFFFFFF);
        let dark_ink = RgbColor::from_hex(0x0F172A);
        let vivid_pair =
            |soft: RgbColor, accent: RgbColor, ink: RgbColor| -> (RgbColor, RgbColor) {
                if is_dark {
                    let bg = self.bg_window.mix(accent, 0.24);
                    let mut fg = ink.mix(white, 0.18);
                    if fg.contrast_ratio(bg) < 4.5 {
                        fg = white;
                    }
                    (bg, fg)
                } else {
                    let bg = soft.mix(accent, 0.16);
                    let mut fg = ink.mix(self.text_primary, 0.28);
                    if fg.contrast_ratio(bg) < 4.5 {
                        fg = dark_ink;
                    }
                    (bg, fg)
                }
            };

        match tone {
            BadgeTone::Purple => vivid_pair(
                self.accent_purple_soft,
                self.accent_purple,
                self.accent_purple_ink,
            ),
            BadgeTone::Green => vivid_pair(
                self.accent_green_soft,
                self.accent_green,
                self.accent_green_ink,
            ),
            BadgeTone::Amber => vivid_pair(
                self.accent_amber_soft,
                self.accent_amber,
                self.accent_amber_ink,
            ),
            BadgeTone::Blue => vivid_pair(
                self.accent_blue_soft,
                self.accent_blue,
                self.accent_blue_ink,
            ),
            BadgeTone::Red => {
                vivid_pair(self.accent_red_soft, self.accent_red, self.accent_red_ink)
            }
            BadgeTone::Ink => {
                if is_dark {
                    (RgbColor::from_hex(0x0B1220), RgbColor::from_hex(0xF8FAFC))
                } else {
                    (RgbColor::from_hex(0x1E293B), white)
                }
            }
            BadgeTone::Slate => {
                if is_dark {
                    (self.bg_control_secondary, self.text_primary)
                } else {
                    (
                        self.bg_keycap.mix(self.text_secondary, 0.08),
                        self.text_primary,
                    )
                }
            }
        }
    }
}

/// Atelier Light.
pub const MINIMAL_LIGHT_TOKENS: ThemeTokens = ThemeTokens {
    bg_window: RgbColor::from_hex(0xF7F6F1),
    bg_surface: RgbColor::from_hex(0xFFFEFA),
    bg_subcard: RgbColor::from_hex(0xFFFFFF),
    bg_recessed: RgbColor::from_hex(0xF0F2F3),
    bg_control_secondary: RgbColor::from_hex(0xE8EDF1),
    bg_hover: RgbColor::from_hex(0xEFF3F6),
    bg_selected: RgbColor::from_hex(0xDCECFF),
    bg_selected_keycap: RgbColor::from_hex(0xB2CCE1),
    bg_keycap: RgbColor::from_hex(0xEAE8E3),
    divider_subtle: RgbColor::from_hex(0xD1CEC7),
    toggle_off: RgbColor::from_hex(0xBCB8B2),
    scrollbar_track: RgbColor::from_hex(0xE7DFD1),
    scrollbar_thumb: RgbColor::from_hex(0xABA7A1),
    text_primary: RgbColor::from_hex(0x192632),
    text_secondary: RgbColor::from_hex(0x283E51),
    text_tertiary: RgbColor::from_hex(0x455564),
    text_muted: RgbColor::from_hex(0x455564),
    text_placeholder: RgbColor::from_hex(0x455564),
    accent_blue: RgbColor::from_hex(0x095CA9),
    accent_blue_soft: RgbColor::from_hex(0xDCECFF),
    accent_blue_ink: RgbColor::from_hex(0x14507D),
    accent_green: RgbColor::from_hex(0x26704C),
    accent_green_soft: RgbColor::from_hex(0xDEE3D8),
    accent_green_ink: RgbColor::from_hex(0x256042),
    accent_amber: RgbColor::from_hex(0xA84915),
    accent_amber_soft: RgbColor::from_hex(0xEDDFD2),
    accent_amber_ink: RgbColor::from_hex(0x8E4116),
    accent_purple: RgbColor::from_hex(0x1C6E73),
    accent_purple_soft: RgbColor::from_hex(0xDDE3DC),
    accent_purple_ink: RgbColor::from_hex(0x1D5F62),
    accent_red: RgbColor::from_hex(0xB03531),
    accent_red_soft: RgbColor::from_hex(0xEEDCD5),
    accent_red_ink: RgbColor::from_hex(0x94302D),
    accent_on_primary: RgbColor::from_hex(0xFFFDF8),
    shadow_primary_alpha: 53,
    shadow_tight_alpha: 22,
};

/// Atelier Dark.
pub const ONE_DARK_TOKENS: ThemeTokens = ThemeTokens {
    bg_window: RgbColor::from_hex(0x1A2028),
    bg_surface: RgbColor::from_hex(0x2C3540),
    bg_subcard: RgbColor::from_hex(0x222C37),
    bg_recessed: RgbColor::from_hex(0x333F4E),
    bg_control_secondary: RgbColor::from_hex(0x384452),
    bg_hover: RgbColor::from_hex(0x354251),
    bg_selected: RgbColor::from_hex(0x224368),
    bg_selected_keycap: RgbColor::from_hex(0x2A4B66),
    bg_keycap: RgbColor::from_hex(0x34322E),
    divider_subtle: RgbColor::from_hex(0x3C3B37),
    toggle_off: RgbColor::from_hex(0x52504C),
    scrollbar_track: RgbColor::from_hex(0x12110F),
    scrollbar_thumb: RgbColor::from_hex(0x64615C),
    text_primary: RgbColor::from_hex(0xF4F7FB),
    text_secondary: RgbColor::from_hex(0xE2EAF4),
    text_tertiary: RgbColor::from_hex(0xC3CFDE),
    text_muted: RgbColor::from_hex(0xC3CFDE),
    text_placeholder: RgbColor::from_hex(0xC3CFDE),
    accent_blue: RgbColor::from_hex(0x9ECEFF),
    accent_blue_soft: RgbColor::from_hex(0x224368),
    accent_blue_ink: RgbColor::from_hex(0x86C5F4),
    accent_green: RgbColor::from_hex(0x62C08D),
    accent_green_soft: RgbColor::from_hex(0x25362B),
    accent_green_ink: RgbColor::from_hex(0x95D0AB),
    accent_amber: RgbColor::from_hex(0xEE964B),
    accent_amber_soft: RgbColor::from_hex(0x402E1E),
    accent_amber_ink: RgbColor::from_hex(0xF0B480),
    accent_purple: RgbColor::from_hex(0x53C2BF),
    accent_purple_soft: RgbColor::from_hex(0x223734),
    accent_purple_ink: RgbColor::from_hex(0x8BD1CC),
    accent_red: RgbColor::from_hex(0xED726B),
    accent_red_soft: RgbColor::from_hex(0x402725),
    accent_red_ink: RgbColor::from_hex(0xEF9D95),
    accent_on_primary: RgbColor::from_hex(0x10171D),
    shadow_primary_alpha: 110,
    shadow_tight_alpha: 44,
};

/// Caramel Latte.
pub const CATPPUCCIN_LATTE_TOKENS: ThemeTokens = ThemeTokens {
    bg_window: RgbColor::from_hex(0xF5ECE0),
    bg_surface: RgbColor::from_hex(0xFDF8F1),
    bg_subcard: RgbColor::from_hex(0xECE0CF),
    bg_recessed: RgbColor::from_hex(0xE2D3BE),
    bg_control_secondary: RgbColor::from_hex(0xE6D7C3),
    bg_hover: RgbColor::from_hex(0xF6ECE2),
    bg_selected: RgbColor::from_hex(0xECD8BE),
    bg_selected_keycap: RgbColor::from_hex(0xDAB999),
    bg_keycap: RgbColor::from_hex(0xE9E3DC),
    divider_subtle: RgbColor::from_hex(0xD3C9BE),
    toggle_off: RgbColor::from_hex(0xBEB5A9),
    scrollbar_track: RgbColor::from_hex(0xE2D3BE),
    scrollbar_thumb: RgbColor::from_hex(0xAEA499),
    text_primary: RgbColor::from_hex(0x2B1F16),
    text_secondary: RgbColor::from_hex(0x574233),
    text_tertiary: RgbColor::from_hex(0x624C3C),
    text_muted: RgbColor::from_hex(0x877465),
    text_placeholder: RgbColor::from_hex(0x877465),
    accent_blue: RgbColor::from_hex(0x9A4D16),
    accent_blue_soft: RgbColor::from_hex(0xECD8BE),
    accent_blue_ink: RgbColor::from_hex(0x7D3B0E),
    accent_green: RgbColor::from_hex(0x386942),
    accent_green_soft: RgbColor::from_hex(0xDFDDCE),
    accent_green_ink: RgbColor::from_hex(0x365B3A),
    accent_amber: RgbColor::from_hex(0x8A4C08),
    accent_amber_soft: RgbColor::from_hex(0xE9DAC7),
    accent_amber_ink: RgbColor::from_hex(0x78430B),
    accent_purple: RgbColor::from_hex(0x1E6966),
    accent_purple_soft: RgbColor::from_hex(0xDCDDD2),
    accent_purple_ink: RgbColor::from_hex(0x205B57),
    accent_red: RgbColor::from_hex(0x9E342D),
    accent_red_soft: RgbColor::from_hex(0xEBD7CB),
    accent_red_ink: RgbColor::from_hex(0x883029),
    accent_on_primary: RgbColor::from_hex(0xFDF8F1),
    shadow_primary_alpha: 53,
    shadow_tight_alpha: 22,
};

/// Roast Mocha.
pub const CATPPUCCIN_MOCHA_TOKENS: ThemeTokens = ThemeTokens {
    bg_window: RgbColor::from_hex(0x1A1410),
    bg_surface: RgbColor::from_hex(0x241B15),
    bg_subcard: RgbColor::from_hex(0x2D221A),
    bg_recessed: RgbColor::from_hex(0x130E0B),
    bg_control_secondary: RgbColor::from_hex(0x35281F),
    bg_hover: RgbColor::from_hex(0x3D2B1D),
    bg_selected: RgbColor::from_hex(0x3E2B1E),
    bg_selected_keycap: RgbColor::from_hex(0x624229),
    bg_keycap: RgbColor::from_hex(0x382E28),
    divider_subtle: RgbColor::from_hex(0x3F3832),
    toggle_off: RgbColor::from_hex(0x554D46),
    scrollbar_track: RgbColor::from_hex(0x130E0B),
    scrollbar_thumb: RgbColor::from_hex(0x665E56),
    text_primary: RgbColor::from_hex(0xF3E6D8),
    text_secondary: RgbColor::from_hex(0xC6B29E),
    text_tertiary: RgbColor::from_hex(0xB6A18D),
    text_muted: RgbColor::from_hex(0xAC9681),
    text_placeholder: RgbColor::from_hex(0x917D6B),
    accent_blue: RgbColor::from_hex(0xE3944F),
    accent_blue_soft: RgbColor::from_hex(0x3E2B1E),
    accent_blue_ink: RgbColor::from_hex(0xF2B477),
    accent_green: RgbColor::from_hex(0x74BE88),
    accent_green_soft: RgbColor::from_hex(0x2B3427),
    accent_green_ink: RgbColor::from_hex(0xA0CCA4),
    accent_amber: RgbColor::from_hex(0xEEB15E),
    accent_amber_soft: RgbColor::from_hex(0x42321F),
    accent_amber_ink: RgbColor::from_hex(0xF0C489),
    accent_purple: RgbColor::from_hex(0x5CC0B8),
    accent_purple_soft: RgbColor::from_hex(0x273530),
    accent_purple_ink: RgbColor::from_hex(0x91CDC3),
    accent_red: RgbColor::from_hex(0xE8766A),
    accent_red_soft: RgbColor::from_hex(0x412721),
    accent_red_ink: RgbColor::from_hex(0xEC9D90),
    accent_on_primary: RgbColor::from_hex(0x1D140D),
    shadow_primary_alpha: 110,
    shadow_tight_alpha: 44,
};

/// Integer typography ladder shared across every panel, card, list row, and popover.
pub struct DsType;

impl DsType {
    pub const DISPLAY_PX: f32 = 18.0;
    pub const DISPLAY_LH: f32 = 24.0;
    pub const TITLE_PX: f32 = 14.0;
    pub const TITLE_LH: f32 = 20.0;
    pub const BODY_PX: f32 = 12.0;
    pub const BODY_LH: f32 = 16.0;
    pub const MONO_BODY_PX: f32 = 11.0;
    pub const MONO_BODY_LH: f32 = 16.0;
    pub const SUB_PX: f32 = 11.0;
    pub const SUB_LH: f32 = 16.0;
    pub const CAPTION_PX: f32 = 10.0;
    pub const CAPTION_LH: f32 = 13.0;
    pub const MONO_CAPTION_PX: f32 = 10.0;
    pub const MONO_CAPTION_LH: f32 = 14.0;
    pub const MICRO_PX: f32 = 9.0;
    pub const MICRO_LH: f32 = 12.0;
}

/// Integer corner-radius ladder for zero-border tonal containers and controls.
pub struct DsRadius;

impl DsRadius {
    pub const KEYCAP: f32 = 4.0;
    pub const MICRO_BTN: f32 = 5.0;
    pub const PILL: f32 = 6.0;
    pub const CONTROL: f32 = 7.0;
    pub const ROW: f32 = 8.0;
    pub const CARD: f32 = 10.0;
    pub const PANEL: f32 = 12.0;
    pub const WINDOW: f32 = 16.0;
}

/// Shared pixel dimensions and timing constants for the desktop UI.
pub struct LayoutSpec;

impl LayoutSpec {
    pub const WINDOW_DUAL_WIDTH: f32 = 732.0;
    pub const WINDOW_DUAL_MIN_WIDTH: f32 = 640.0;
    pub const WINDOW_SLIM_WIDTH: f32 = 300.0;
    pub const WINDOW_SLIM_MIN_WIDTH: f32 = 288.0;
    pub const WINDOW_HEIGHT: f32 = 440.0;
    pub const WINDOW_RADIUS: f32 = DsRadius::WINDOW;

    pub const POPOVER_RADIUS: f32 = DsRadius::PANEL;
    pub const MODAL_RADIUS: f32 = 14.0;
    pub const STICKER_RADIUS: f32 = 13.0;
    pub const STICKER_SLOT_RADIUS: f32 = 9.0;

    pub const TOPBAR_HEIGHT: f32 = 26.0;
    pub const FILTER_STRIP_HEIGHT: f32 = 26.0;
    pub const FOOTER_HEIGHT: f32 = 18.0;

    pub const LEFT_LIST_WIDTH: f32 = 280.0;
    pub const DUAL_COLUMN_GAP: f32 = 10.0;
    pub const RIGHT_PREVIEW_WIDTH: f32 = 422.0;
    pub const RIGHT_SURFACE_RADIUS: f32 = DsRadius::PANEL;
    pub const SUBCARD_RADIUS: f32 = DsRadius::CARD;

    pub const LIST_ROW_HEIGHT: f32 = 46.0;
    pub const LIST_ROW_COMPACT_SINGLE_HEIGHT: f32 = 31.0;
    pub const LIST_ROW_GAP: f32 = 2.0;
    pub const LIST_ROW_COMPACT_GAP: f32 = 2.5;
    pub const IMAGE_THUMB_HEIGHT: f32 = 26.0;
    pub const LIST_ROW_RADIUS: f32 = DsRadius::ROW;
    pub const LIST_ROW_COMPACT_RADIUS: f32 = DsRadius::CONTROL;
    pub const TYPE_BADGE_SIZE: f32 = 26.0;
    pub const TYPE_BADGE_RADIUS: f32 = DsRadius::CONTROL;

    pub const SETTINGS_NAV_WIDTH: f32 = 168.0;
    pub const SETTINGS_CARD_RADIUS: f32 = DsRadius::CARD;
    pub const SETTINGS_CLOSE_BTN_SIZE: f32 = 26.0;
    pub const SETTINGS_CLOSE_BTN_RADIUS: f32 = DsRadius::CONTROL;

    pub const TOGGLE_WIDTH: f32 = 30.0;
    pub const TOGGLE_HEIGHT: f32 = 17.0;
    pub const TOGGLE_KNOB_SIZE: f32 = 13.0;

    pub const ACTION_DOCK_HEIGHT: f32 = 26.0;
    pub const ACTION_DOCK_RADIUS: f32 = DsRadius::CONTROL;
    pub const ACTION_DOCK_TIER_COMPACT_MAX: f32 = 372.0;
    pub const ACTION_DOCK_TIER_WIDE_MIN: f32 = 500.0;

    pub const COLLAPSE_DURATION_MS: u64 = 180;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_themes_are_distinct_and_keep_text_legible() {
        let mut covers = std::collections::HashSet::new();
        assert_eq!(ThemeId::ALL.len(), 12);
        for &id in ThemeId::ALL {
            let t = id.tokens();
            assert_eq!(t.bg_window.is_dark(), id.is_dark());
            assert!(covers.insert(TrayColors::from(t).cover.to_u32()));
            for (ink, bg) in [
                (t.text_primary, t.bg_window),
                (t.text_secondary, t.bg_surface),
                (t.accent_blue_ink, t.bg_selected),
                (t.accent_on_primary, t.accent_blue),
            ] {
                let ratio = ink.contrast_ratio(bg);
                assert!(ratio >= 4.5, "{id:?}: {ink:?} on {bg:?} = {ratio}");
            }
        }
    }

    #[test]
    fn history_text_remains_legible_over_extreme_desktop_colors() {
        for (tokens, wallpaper, opacity) in [
            (MINIMAL_LIGHT_TOKENS, RgbColor::from_hex(0), 0.88),
            (ONE_DARK_TOKENS, RgbColor::from_hex(0xffffff), 0.90),
        ] {
            let shell = wallpaper.mix(tokens.bg_window, opacity);
            let pane = shell.mix(tokens.bg_surface, 0.64);
            for surface in [shell, pane, tokens.bg_hover, tokens.bg_selected] {
                assert!(tokens.text_primary.contrast_ratio(surface) >= 7.0);
                assert!(tokens.text_muted.contrast_ratio(surface) >= 4.5);
                assert!(tokens.text_secondary.contrast_ratio(surface) >= 3.0);
            }
        }
    }

    #[test]
    fn all_themes_have_distinct_four_level_tonal_hierarchy() {
        for id in ThemeId::ALL {
            let t = id.tokens();
            assert_ne!(t.bg_window, t.bg_surface, "L0 vs L1 collision in {id:?}");
            assert_ne!(
                t.bg_surface, t.bg_subcard,
                "L1 vs L2 subcard collision in {id:?}"
            );
            assert_ne!(
                t.bg_window, t.bg_recessed,
                "L0 vs L2 recessed collision in {id:?}"
            );
            assert_ne!(
                t.bg_surface, t.bg_control_secondary,
                "L1 vs secondary control collision in {id:?}"
            );
            assert_ne!(
                t.bg_window, t.bg_selected,
                "L0 vs L3 selected collision in {id:?}"
            );
            assert_ne!(t.text_primary, t.bg_surface);
            assert_ne!(t.text_primary, t.bg_subcard);
            let ratio = t.accent_blue.contrast_ratio(t.accent_on_primary);
            assert!(
                ratio >= 3.6,
                "primary CTA contrast too low for {id:?}: {ratio:.2}"
            );
        }
        for palette in [MINIMAL_LIGHT_TOKENS, ONE_DARK_TOKENS] {
            assert!(palette.text_muted.contrast_ratio(palette.bg_window) >= 4.5);
            assert!(
                palette
                    .accent_blue
                    .contrast_ratio(palette.accent_on_primary)
                    >= 4.5
            );
            assert!(palette.accent_blue_ink.contrast_ratio(palette.bg_selected) >= 4.5);
            assert_ne!(palette.accent_blue, palette.accent_green);
        }
    }

    #[test]
    fn custom_surface_and_accent_derive_accessible_tonal_hierarchy() {
        assert_eq!(
            RgbColor::parse_hex("#f3f1ec"),
            Some(RgbColor::from_hex(0xF3F1EC))
        );
        assert_eq!(
            RgbColor::parse_hex("abc"),
            Some(RgbColor::from_hex(0xAABBCC))
        );
        assert!(RgbColor::parse_hex("not-hex").is_none());
        // Malformed inputs must be rejected, not silently reinterpreted via radix parsing.
        assert!(RgbColor::parse_hex("+12345").is_none());
        assert!(RgbColor::parse_hex("##123456").is_none());
        assert!(RgbColor::parse_hex("#+12345").is_none());
        assert!(RgbColor::parse_hex("#12 345").is_none());
        assert_eq!(
            RgbColor::parse_hex("  #123456  "),
            Some(RgbColor::from_hex(0x123456))
        );
        assert_eq!(
            RgbColor::parse_hex("#abc"),
            Some(RgbColor::from_hex(0xAABBCC))
        );

        let (light_tokens, light_dark) =
            MINIMAL_LIGHT_TOKENS.with_custom_colors(false, Some("#F3F1EC"), Some("#475569"));
        assert!(!light_dark);
        assert_eq!(light_tokens.bg_window, RgbColor::from_hex(0xF3F1EC));
        assert_ne!(light_tokens.bg_window, light_tokens.bg_surface);
        assert_ne!(light_tokens.bg_surface, light_tokens.bg_subcard);
        assert_eq!(light_tokens.accent_blue, RgbColor::from_hex(0x475569));
        assert_eq!(light_tokens.accent_on_primary, RgbColor::from_hex(0xFFFFFF));

        let (dark_tokens, is_dark) =
            ONE_DARK_TOKENS.with_custom_colors(true, Some("#1C1E24"), Some("#FACC15"));
        assert!(is_dark);
        assert_eq!(dark_tokens.bg_window, RgbColor::from_hex(0x1C1E24));
        assert_ne!(dark_tokens.bg_window, dark_tokens.bg_surface);
        assert_ne!(dark_tokens.bg_surface, dark_tokens.bg_subcard);
        assert_eq!(dark_tokens.accent_on_primary, RgbColor::from_hex(0x0F172A));
    }

    #[test]
    fn property_classic_badge_colors_meet_wcag_aa_and_stay_distinct_from_selected_rows() {
        for &id in ThemeId::ALL {
            let tokens = id.tokens();
            let is_dark = id.is_dark();
            for &tone in BadgeTone::ALL {
                let (bg, fg) = tokens.classic_badge_colors(is_dark, tone);
                let ratio = fg.contrast_ratio(bg);
                assert!(
                    ratio >= 4.5,
                    "classic badge WCAG AA contrast too low for ({id:?}, {tone:?}): {ratio:.2}"
                );
                assert_ne!(
                    bg, tokens.bg_window,
                    "classic badge bg collided with bg_window for ({id:?}, {tone:?})"
                );
                assert_ne!(
                    bg, tokens.bg_selected,
                    "classic badge bg blended into bg_selected for ({id:?}, {tone:?})"
                );
            }
        }

        // Verify custom surface/accent combinations also satisfy WCAG AA contrast.
        for (base_id, surface, accent) in [
            (ThemeId::MinimalLight, "#F3F1EC", "#475569"),
            (ThemeId::ZedOneDark, "#1C1E24", "#FACC15"),
        ] {
            let (custom, is_dark) =
                base_id
                    .tokens()
                    .with_custom_colors(base_id.is_dark(), Some(surface), Some(accent));
            for &tone in BadgeTone::ALL {
                let (bg, fg) = custom.classic_badge_colors(is_dark, tone);
                let ratio = fg.contrast_ratio(bg);
                assert!(
                    ratio >= 4.5,
                    "custom theme classic badge contrast too low for ({surface}, {accent}, {tone:?}): {ratio:.2}"
                );
            }
        }
    }
}
