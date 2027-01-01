//! Shared floating modal shells, dismissible backdrops, and tonal action buttons reused
//! across history dialogs, batch operations, context menus, and the LAN quick-drop modal.

use cbx_domain::{BadgeTone, ClipKind, ClipSummary, FilterTab, ListItemStyle, SmartSubtype};
use cbx_shell_fsm::FocusTarget;
use cbx_ui_primitives::{
    ThemePalette, inter_font_family, is_blind_dragging, reset_blind_drag_click_guard, spx,
    was_blind_drag_consumed,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, FontWeight, Hsla, MouseButton, MouseDownEvent, ObjectFit,
    Rgba, SharedString, Stateful, Window, div, img, px,
};

use cbx_ui_core::image_registry::CachedGpuImage;

/// A single neutral wash keeps the backdrop visible without tinting the entire window.
pub(super) fn panel_background(palette: &ThemePalette, vibrancy: bool) -> gpui_kit::Background {
    palette.frosted_window_bg(vibrancy).into()
}

/// Keep history panes and token forms on the same surface. Leave the outer shadow to the shell.
pub(super) fn content_surface(palette: &ThemePalette, vibrancy: bool) -> Hsla {
    palette.frosted_content_surface(vibrancy)
}

/// Paint the entire pane once, including the unused space below short lists.
pub(super) fn history_pane_surface(palette: &ThemePalette, vibrancy: bool, ui_scale: f32) -> Div {
    let radius = px(spx(ui_scale, cbx_domain::LayoutSpec::RIGHT_SURFACE_RADIUS));
    div()
        .relative()
        .size_full()
        .rounded(radius)
        .bg(content_surface(palette, vibrancy))
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(radius)
                .border_1()
                .border_color(palette.frosted_surface_hairline()),
        )
}

/// Crisp 1px perimeter hairline tailored for frosted light and obsidian dark window edges.
pub(super) fn window_inner_hairline(palette: &ThemePalette) -> Hsla {
    palette.frosted_window_hairline()
}

/// High-contrast solid pill colors for primary action buttons (`Paste` / `Copy`).
pub(super) fn high_contrast_cta_colors(palette: &ThemePalette) -> (Hsla, Hsla) {
    if palette.is_dark {
        (palette.text_primary, palette.bg_window)
    } else {
        (palette.text_primary, palette.bg_subcard)
    }
}

/// Apple clear-fruit semantic color tuple shared across category tabs, list badges,
/// selected rows, and right-pane type pills.
#[derive(Clone, Copy)]
pub(crate) struct CategoryToneColors {
    pub(crate) main: Hsla,
    pub(crate) ink: Hsla,
    pub(crate) soft: Hsla,
    pub(crate) hover: Hsla,
}

fn hsla_hex(hex: u32, alpha: f32) -> Hsla {
    let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
    let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
    let b = (hex & 0xFF) as f32 / 255.0;
    Rgba { r, g, b, a: alpha }.into()
}

fn tone_tuple(main: u32, ink: u32, soft_a: f32, hover_a: f32) -> CategoryToneColors {
    CategoryToneColors {
        main: hsla_hex(main, 1.0),
        ink: hsla_hex(ink, 1.0),
        soft: hsla_hex(main, soft_a),
        hover: hsla_hex(main, hover_a),
    }
}

/// Resolves the 7-slot Apple clear-fruit palette for a [`FilterTab`]:
/// `All` neutral charcoal, `Favorites` yellow, `Text` blue, `Image` green,
/// `Code` cyan/teal, `Files` orange, and `Tokens`/`Accounts` crimson.
pub(crate) fn filter_tab_colors(tab: FilterTab, palette: &ThemePalette) -> CategoryToneColors {
    if palette.is_dark {
        match tab {
            FilterTab::All => tone_tuple(0xCBD5E1, 0xF1F5F9, 0.15, 0.08),
            FilterTab::Favorites => tone_tuple(0xFACC15, 0xFDE047, 0.19, 0.10),
            FilterTab::Text => tone_tuple(0x38BDF8, 0x7DD3FC, 0.19, 0.10),
            FilterTab::Image => tone_tuple(0x4ADE80, 0x86EFAC, 0.19, 0.10),
            FilterTab::Code => tone_tuple(0x2DD4BF, 0x5EEAD4, 0.19, 0.10),
            FilterTab::Files => tone_tuple(0xFB923C, 0xFDBA74, 0.20, 0.10),
            FilterTab::Tokens | FilterTab::Accounts | FilterTab::Color => {
                tone_tuple(0xFB7185, 0xFDA4AF, 0.20, 0.10)
            }
        }
    } else {
        match tab {
            FilterTab::All => tone_tuple(0x374151, 0x1F2937, 0.11, 0.06),
            FilterTab::Favorites => tone_tuple(0xEAB308, 0xA16207, 0.18, 0.09),
            FilterTab::Text => tone_tuple(0x007AFF, 0x005EC4, 0.13, 0.07),
            FilterTab::Image => tone_tuple(0x22C55E, 0x15803D, 0.15, 0.08),
            FilterTab::Code => tone_tuple(0x06B6D4, 0x0E7490, 0.15, 0.08),
            FilterTab::Files => tone_tuple(0xF97316, 0xC2410C, 0.15, 0.08),
            FilterTab::Tokens | FilterTab::Accounts | FilterTab::Color => {
                tone_tuple(0xE11D48, 0xBE123C, 0.13, 0.07)
            }
        }
    }
}

/// Maps any clipboard history row to the same category semantic color used by its filter tab.
pub(crate) fn clip_row_colors(summary: &ClipSummary, palette: &ThemePalette) -> CategoryToneColors {
    let tab = match summary.kind {
        ClipKind::Image => FilterTab::Image,
        ClipKind::Files => FilterTab::Files,
        ClipKind::RichText => FilterTab::Text,
        ClipKind::Text => match summary.subtype {
            SmartSubtype::Code
            | SmartSubtype::Json
            | SmartSubtype::Jwt
            | SmartSubtype::Base64
            | SmartSubtype::Timestamp => FilterTab::Code,
            SmartSubtype::Color => FilterTab::Color,
            SmartSubtype::Url | SmartSubtype::Plain => FilterTab::Text,
        },
    };
    filter_tab_colors(tab, palette)
}

/// Deterministically assigns one of the 6 chromatic Apple clear-fruit slots to a token issuer.
pub(crate) fn token_row_colors(issuer: &str, palette: &ThemePalette) -> CategoryToneColors {
    const SLOTS: [FilterTab; 6] = [
        FilterTab::Text,
        FilterTab::Image,
        FilterTab::Code,
        FilterTab::Files,
        FilterTab::Favorites,
        FilterTab::Tokens,
    ];
    let lower = issuer.trim().to_ascii_lowercase();
    let tab = if lower.contains("github") || lower.contains("gitlab") {
        FilterTab::Code
    } else if lower.contains("openai") || lower.contains("nvidia") {
        FilterTab::Image
    } else if lower.contains("google") || lower.contains("bitget") || lower.contains("microsoft") {
        FilterTab::Text
    } else if lower.contains("aliyun") || lower.contains("aws") || lower.contains("amazon") {
        FilterTab::Favorites
    } else if lower.contains("v2ex") || lower.contains("cloudflare") {
        FilterTab::Files
    } else {
        let hash = lower.bytes().fold(0usize, |acc, b| {
            acc.wrapping_mul(31).wrapping_add(usize::from(b))
        });
        SLOTS[hash % SLOTS.len()]
    };
    filter_tab_colors(tab, palette)
}

/// Splits a token label such as `"OpenAI: user@example.com"` into `(issuer, account)`.
pub(crate) fn split_token_label(raw: &str) -> (&str, Option<&str>) {
    let trimmed = raw.trim();
    for sep in [':', '：'] {
        if let Some((left, right)) = trimmed.split_once(sep) {
            let issuer = left.trim();
            let account = right.trim();
            if !issuer.is_empty() && !account.is_empty() {
                return (issuer, Some(account));
            }
        }
    }
    (trimmed, None)
}

/// Derives a crisp 1-2 character monogram for a token issuer badge.
pub(crate) fn token_monogram(issuer: &str) -> String {
    let trimmed = issuer.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("github") || lower.contains("gitlab") {
        return "GH".to_owned();
    }
    if lower.contains("openai") {
        return "OA".to_owned();
    }
    if lower.contains("google") {
        return "G".to_owned();
    }
    if lower.contains("bitget") {
        return "BG".to_owned();
    }
    if lower.contains("v2ex") {
        return "V2".to_owned();
    }
    if lower.contains("aliyun") {
        return "AL".to_owned();
    }
    let mut chars = trimmed.chars().filter(|c| c.is_alphanumeric());
    let Some(first) = chars.next() else {
        return "K".to_owned();
    };
    let f_up = first.to_uppercase().next().unwrap_or(first);
    if first.is_ascii()
        && let Some(second) = chars.next().filter(|c| c.is_ascii_alphanumeric())
    {
        return format!("{f_up}{}", second.to_ascii_uppercase());
    }
    f_up.to_string()
}

/// Formats 6- or 8-digit TOTP codes with a centered space (`"841 029"` / `"8410 2915"`).
pub(crate) fn format_totp_digits(digits: &str) -> String {
    let clean: String = digits.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() == 6 {
        format!("{} {}", &clean[..3], &clean[3..])
    } else if clean.len() == 8 {
        format!("{} {}", &clean[..4], &clean[4..])
    } else {
        clean
    }
}

/// Subtle 1px horizontal divider separating symmetrical 36px card headers from card bodies.
pub(crate) fn card_header_hairline(palette: &ThemePalette) -> Hsla {
    if palette.is_dark {
        palette.text_primary.opacity(0.085)
    } else {
        palette.divider_subtle.opacity(0.55)
    }
}

/// Two offset sheets give empty states the same silhouette at every UI scale.
pub(super) fn empty_artwork(
    icon: cbx_ui_primitives::KitIcon,
    tint: Hsla,
    ink: Hsla,
    scale: f32,
    palette: &ThemePalette,
) -> Div {
    let sheet = || {
        div()
            .absolute()
            .size(px(spx(scale, 34.0)))
            .rounded(px(spx(scale, 10.0)))
    };
    div()
        .relative()
        .flex_shrink_0()
        .w(px(spx(scale, 44.0)))
        .h(px(spx(scale, 44.0)))
        .child(sheet().top_0().left_0().bg(ink.opacity(0.15)))
        .child(
            sheet()
                .top(px(spx(scale, 5.0)))
                .left(px(spx(scale, 6.0)))
                .bg(cbx_ui_primitives::lerp_hsla(palette.bg_subcard, tint, 0.65))
                .border_1()
                .border_color(ink.opacity(0.20))
                .shadow(palette.segmented_pill_shadows())
                .flex()
                .items_center()
                .justify_center()
                .child(cbx_ui_primitives::kit_icon(icon, spx(scale, 18.0), ink)),
        )
}

/// Placement of the content-type visual indicator on two-line list rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TwoLineTypeIndicator {
    /// Minimal two-line mode: semantic low-saturation micro-tag at the start of line 2.
    InlineMicroTag,
    /// Classic badge mode: `26x26 r=7` colored badge tile or image thumbnail on the far left.
    LeadingClassicTile,
}

/// Resolves the mutually exclusive type indicator placement for two-line rows so the classic
/// leading tile and the inline micro-tag are never duplicated on the same row.
pub(super) const fn resolve_two_line_type_indicator(style: ListItemStyle) -> TwoLineTypeIndicator {
    if style.shows_leading_type_badge() {
        TwoLineTypeIndicator::LeadingClassicTile
    } else {
        TwoLineTypeIndicator::InlineMicroTag
    }
}

/// Resolves the semantic color tone for the inline `14px` micro-tag used by
/// [`ListItemStyle::DefaultTwoLine`].
///
/// Keeps plain text subtle and neutral (`Slate`) in minimal two-line rows while lighting up
/// specialized types (links, images, files, code, colors, rich text, tokens) with their SSOT
/// semantic badge tone.
pub(super) fn resolve_inline_micro_tag_tone(summary: &ClipSummary) -> BadgeTone {
    if summary.kind == ClipKind::Text && summary.subtype == SmartSubtype::Plain {
        BadgeTone::Slate
    } else {
        summary.type_badge().1
    }
}

/// Renders the classic `30x30 r=8` leading visual anchor (image thumbnail, real color swatch, or
/// colored semantic type tile) aligned with the Apple clear-fruit category color system.
pub(super) fn render_classic_clip_badge_anchor(
    summary: &ClipSummary,
    thumb: Option<CachedGpuImage>,
    color_swatch: Option<Hsla>,
    ui_scale: f32,
    palette: &ThemePalette,
) -> AnyElement {
    let anchor_sz = spx(ui_scale, 30.0);
    let anchor_r = spx(ui_scale, 8.0);
    let colors = clip_row_colors(summary, palette);
    let make_tile = |label: &'static str| {
        div()
            .size(px(anchor_sz))
            .rounded(px(anchor_r))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.soft)
            .font_family(inter_font_family())
            .text_size(px(spx(ui_scale, 9.5)))
            .font_weight(FontWeight::BOLD)
            .text_color(colors.ink)
            .child(label)
            .into_any_element()
    };
    if summary.kind == ClipKind::Image {
        if let Some(decoded) = thumb {
            div()
                .size(px(anchor_sz))
                .rounded(px(anchor_r))
                .overflow_hidden()
                .flex_shrink_0()
                .bg(palette.bg_recessed)
                .child(
                    img(decoded.into_image_source())
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element()
        } else {
            let (badge_label, _) = summary.type_badge();
            make_tile(badge_label)
        }
    } else if let Some(swatch) = color_swatch {
        div()
            .size(px(anchor_sz))
            .rounded(px(anchor_r))
            .flex_shrink_0()
            .bg(swatch)
            .border_1()
            .border_color(palette.divider_subtle)
            .into_any_element()
    } else if summary.subtype == SmartSubtype::Url {
        div()
            .size(px(anchor_sz))
            .rounded(px(anchor_r))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.soft)
            .child(cbx_ui_primitives::app_icon(
                cbx_ui_primitives::AppIcon::Link,
                spx(ui_scale, 17.0),
                colors.ink,
            ))
            .into_any_element()
    } else {
        let (badge_label, _) = summary.type_badge();
        make_tile(badge_label)
    }
}

/// Single highest-priority transient overlay or inline editor active inside `HistoryPanel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ActiveOverlay {
    None,
    LanDrop,
    ColorPicker,
    BatchGroup,
    ConfirmClear,
    ToolboxPopover,
    PreviewActions,
    TextCleanPopover,
    GroupPopover,
    ExternalContextMenu,
    VaultEditor,
    ContentEditor,
    OrganizeEditor,
}

impl ActiveOverlay {
    /// The history search editor must not receive text meant for a modal or vault field.
    pub(super) const fn allows_root_search_input(self, accounts: bool) -> bool {
        !accounts && matches!(self, Self::None)
    }

    pub(super) const fn focus_target(self) -> Option<FocusTarget> {
        match self {
            Self::None => None,
            Self::LanDrop
            | Self::ColorPicker
            | Self::BatchGroup
            | Self::ConfirmClear
            | Self::VaultEditor
            | Self::ContentEditor
            | Self::OrganizeEditor => Some(FocusTarget::ModalEditor),
            Self::ToolboxPopover
            | Self::PreviewActions
            | Self::TextCleanPopover
            | Self::GroupPopover
            | Self::ExternalContextMenu => Some(FocusTarget::ContextPopover),
        }
    }
}

/// Computes a deterministic content fingerprint for readonly preview textarea synchronization
/// without relying on heap pointer addresses that can alias after reallocations.
pub(super) fn preview_text_fingerprint(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in text.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Borderless elevated floating modal card (`r=14 bg_window modal_menu_shadows`) that absorbs
/// pointer presses so clicking inside does not trigger the outer backdrop dismiss handler.
pub(super) fn floating_modal_card(
    id: &'static str,
    width_px: f32,
    pad_y: f32,
    pad_x: f32,
    gap_px: f32,
    ui_scale: f32,
    palette: &ThemePalette,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .occlude()
        .w(px(spx(ui_scale, width_px)))
        .max_w_full()
        .rounded(px(spx(ui_scale, 14.0)))
        .bg(palette.bg_window)
        .shadow(palette.modal_menu_shadows())
        .py(px(spx(ui_scale, pad_y)))
        .px(px(spx(ui_scale, pad_x)))
        .flex()
        .flex_col()
        .gap(px(spx(ui_scale, gap_px)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Full-bleed transparent centering backdrop for floating modals that dismisses on outside click.
pub(super) fn centered_modal_overlay(
    backdrop_id: &'static str,
    pad_x: f32,
    card: impl IntoElement,
    ui_scale: f32,
    on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(backdrop_id)
        .occlude()
        .absolute()
        .inset_0()
        .px(px(spx(ui_scale, pad_x)))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, on_dismiss)
        .child(card)
        .into_any_element()
}

/// Full-bleed transparent popover backdrop that dismisses on either left or right outside clicks.
pub(super) fn dismissible_popover_backdrop(
    backdrop_id: &'static str,
    card: impl IntoElement,
    on_left_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    on_right_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(backdrop_id)
        .occlude()
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, on_left_dismiss)
        .on_mouse_down(MouseButton::Right, on_right_dismiss)
        .child(card)
        .into_any_element()
}

/// Borderless rounded action button used inside history modals and the inline content editor.
#[expect(
    clippy::too_many_arguments,
    reason = "modal action button binds selector id, label, dimensions, typography, colors, scale, and click handler"
)]
pub(super) fn modal_action_btn(
    id: impl Into<SharedString>,
    label: impl Into<String>,
    height_px: f32,
    pad_x: f32,
    font_px: f32,
    bg: Hsla,
    fg: Hsla,
    weight: FontWeight,
    ui_scale: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let shared_id: SharedString = id.into();
    let debug_id = shared_id.clone();
    div()
        .id(shared_id)
        .debug_selector(move || debug_id.to_string())
        .cursor_pointer()
        .flex_shrink_0()
        .h(px(spx(ui_scale, height_px)))
        .px(px(spx(ui_scale, pad_x)))
        .rounded(px(spx(ui_scale, 8.0)))
        .bg(bg)
        .hover(|s| s.opacity(0.88))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(spx(ui_scale, font_px)))
        .line_height(px(spx(ui_scale, font_px + 3.5)))
        .font_weight(weight)
        .text_color(fg)
        .on_mouse_down(MouseButton::Left, |_, _, _| {
            reset_blind_drag_click_guard();
        })
        .on_click(move |ev, win, cx| {
            if !is_blind_dragging() && !was_blind_drag_consumed() {
                on_click(ev, win, cx);
            }
        })
        .child(label.into())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_search_input_excludes_vault_and_every_transient_surface() {
        use ActiveOverlay as Overlay;
        assert!(Overlay::None.allows_root_search_input(false));
        assert!(!Overlay::None.allows_root_search_input(true));
        for overlay in [
            Overlay::LanDrop,
            Overlay::ColorPicker,
            Overlay::BatchGroup,
            Overlay::ConfirmClear,
            Overlay::ToolboxPopover,
            Overlay::PreviewActions,
            Overlay::TextCleanPopover,
            Overlay::GroupPopover,
            Overlay::ExternalContextMenu,
            Overlay::VaultEditor,
            Overlay::ContentEditor,
            Overlay::OrganizeEditor,
        ] {
            for accounts in [true, false] {
                assert!(!overlay.allows_root_search_input(accounts));
            }
        }
    }

    #[test]
    fn counterexample_classic_badge_mode_places_tile_on_left_without_duplicating_inline_tag() {
        assert_eq!(
            resolve_two_line_type_indicator(ListItemStyle::ClassicBadgeTwoLine),
            TwoLineTypeIndicator::LeadingClassicTile
        );
        assert_eq!(
            resolve_two_line_type_indicator(ListItemStyle::DefaultTwoLine),
            TwoLineTypeIndicator::InlineMicroTag
        );
    }

    #[test]
    fn counterexample_plain_text_keeps_minimal_micro_tag_neutral_while_classic_tile_uses_blue() {
        let mut summary = ClipSummary {
            id: cbx_domain::ClipItemId(1),
            content_hash: "h".to_owned(),
            kind: ClipKind::Text,
            subtype: SmartSubtype::Plain,
            detected_lang: None,
            preview_text: "hello".to_owned(),
            alias: String::new(),
            ocr_text: String::new(),
            thumb_ref: None,
            source_app_name: None,
            is_favorite: false,
            pin_order: None,
            group_id: None,
            use_count: 1,
            byte_size: 5,
            meta_json: "{}".to_owned(),
            created_at_ms: 0,
            updated_at_ms: 0,
            sync_uuid: String::new(),
            derived_text: None,
            has_native_formats: false,
            tags: Vec::new(),
            match_snippet: None,
        };
        assert_eq!(summary.type_badge(), ("TXT", BadgeTone::Blue));
        assert_eq!(resolve_inline_micro_tag_tone(&summary), BadgeTone::Slate);

        summary.kind = ClipKind::Files;
        assert_eq!(summary.type_badge(), ("FIL", BadgeTone::Amber));
        assert_eq!(resolve_inline_micro_tag_tone(&summary), BadgeTone::Amber);

        summary.kind = ClipKind::Image;
        assert_eq!(summary.type_badge(), ("IMG", BadgeTone::Green));
        assert_eq!(resolve_inline_micro_tag_tone(&summary), BadgeTone::Green);
    }

    #[test]
    fn property_two_line_type_indicator_matches_leading_badge_capability_across_all_styles() {
        for &style in ListItemStyle::ALL {
            let indicator = resolve_two_line_type_indicator(style);
            assert_eq!(
                indicator == TwoLineTypeIndicator::LeadingClassicTile,
                style.shows_leading_type_badge()
            );
        }
    }
}
