//! Borderless liquid optical glass floating mini-capsule (`38x58` vertical or `58x38`
//! top-docked horizontal, `r = 999`) matching the main branch optical glass aesthetic.

use std::rc::Rc;

use cbx_shell_fsm::PasteQueueSnapshot;
pub use cbx_shell_fsm::{
    CAPSULE_IDLE_HEIGHT, CAPSULE_IDLE_WIDTH, CAPSULE_TOP_HEIGHT, CAPSULE_TOP_WIDTH,
};
use cbx_ui_primitives::{
    ThemePalette, brand_capsule_mark, inter_font_family, is_blind_dragging,
    reset_blind_drag_click_guard, was_blind_drag_consumed,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Background, BoxShadow, FontWeight, Hsla, MouseButton, Rgba, div, linear_color_stop,
    linear_gradient, point, px,
};

/// Duration of the capture-confirmation pulse feedback after a new clip arrives.
pub const CAPSULE_PULSE_MS: f32 = 650.0;

/// Evaluates `(panel_content_opacity, capsule_glass_blend)` from a continuous normalized
/// `capsule_openness` (`0.0 = MiniCapsuleIdle`, `1.0 = FullPanel`) so expand, collapse, and
/// mid-flight reversals cross-dissolve smoothly without ever flashing an opaque blank shell.
pub fn compute_capsule_morph_blend(
    is_capsule_mode: bool,
    capsule_openness: Option<f32>,
    locked_capsule_handoff: bool,
) -> (f32, f32) {
    if is_capsule_mode || locked_capsule_handoff {
        return (0.0, 1.0);
    }
    if let Some(openness) = capsule_openness {
        let o = openness.clamp(0.0, 1.0);
        let panel_opacity = ((o - 0.10) / 0.70).clamp(0.0, 1.0);
        let glass_blend = (1.0 - o / 0.55).clamp(0.0, 1.0);
        return (panel_opacity, glass_blend);
    }
    (1.0, 0.0)
}

/// Computes the panel-content offset `(left, top)` inside the morphing shell container so
/// full-panel content stays spatially anchored in screen space while adding a subtle directional
/// parallax emerging from (or tucking toward) `capsule_anchor_center`.
pub fn compute_morph_content_offset(
    shell_x: f32,
    shell_y: f32,
    inner_w: f32,
    inner_h: f32,
    capsule_anchor_center: Option<(f32, f32)>,
    openness: f32,
) -> (f32, f32) {
    let closed_factor = (1.0 - openness.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let (parallax_x, parallax_y) = if let Some((anchor_cx, anchor_cy)) = capsule_anchor_center {
        let half_w = (inner_w * 0.5).max(1.0);
        let half_h = (inner_h * 0.5).max(1.0);
        let dir_x = ((anchor_cx - half_w) / half_w).clamp(-1.0, 1.0);
        let dir_y = ((anchor_cy - half_h) / half_h).clamp(-1.0, 1.0);
        (dir_x * 10.0 * closed_factor, dir_y * 8.0 * closed_factor)
    } else {
        (0.0, 0.0)
    };
    (-shell_x + parallax_x, -shell_y + parallax_y)
}

/// Borderless liquid optical glass material parameters for the floating mini-capsule shell.
pub struct CapsuleLiquidGlassStyle {
    pub bg: Background,
    pub shadows: Vec<BoxShadow>,
}

fn rgba_hex(hex: u32, alpha: f32) -> Hsla {
    Rgba {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a: alpha,
    }
    .into()
}

fn glass_gradient(top_left: Hsla, bottom_right: Hsla) -> Background {
    linear_gradient(
        135.0,
        linear_color_stop(top_left, 0.0),
        linear_color_stop(bottom_right, 1.0),
    )
}

fn lerp_hsla_rgba(from: Hsla, to: Hsla, t: f32) -> Hsla {
    let clamped = t.clamp(0.0, 1.0);
    let a: Rgba = from.into();
    let b: Rgba = to.into();
    Rgba {
        r: a.r + (b.r - a.r) * clamped,
        g: a.g + (b.g - a.g) * clamped,
        b: a.b + (b.b - a.b) * clamped,
        a: a.a + (b.a - a.a) * clamped,
    }
    .into()
}

/// Interpolates smoothly between the solid panel window background (`glass_blend = 0.0`) and
/// the translucent liquid optical glass material (`glass_blend = 1.0`) during capsule morphs.
pub fn capsule_liquid_glass_style_blended(
    palette: &ThemePalette,
    hovered: bool,
    dragging: bool,
    pulse_strength: f32,
    glass_blend: f32,
) -> CapsuleLiquidGlassStyle {
    let blend = glass_blend.clamp(0.0, 1.0);
    let full_glass = capsule_liquid_glass_style(palette.is_dark, hovered, dragging, pulse_strength);
    if blend >= 0.999 {
        return full_glass;
    }
    if blend <= 0.001 {
        return CapsuleLiquidGlassStyle {
            bg: palette.bg_window.into(),
            shadows: palette.window_shadows(),
        };
    }
    let pulse = pulse_strength.clamp(0.0, 1.0);
    let (target_tl, target_br) = if palette.is_dark {
        if dragging {
            (rgba_hex(0x313B52, 0.70), rgba_hex(0x171D2A, 0.58))
        } else if hovered {
            (rgba_hex(0x3B4863, 0.66), rgba_hex(0x1B2333, 0.52))
        } else if pulse > 0.01 {
            (
                rgba_hex(0x253D5C, 0.56 + 0.08 * pulse),
                rgba_hex(0x142235, 0.44 + 0.08 * pulse),
            )
        } else {
            (rgba_hex(0x2C3548, 0.56), rgba_hex(0x141822, 0.44))
        }
    } else if dragging {
        (rgba_hex(0xFFFFFF, 0.84), rgba_hex(0xE6EEF9, 0.66))
    } else if hovered {
        (rgba_hex(0xFFFFFF, 0.82), rgba_hex(0xDCEAFF, 0.60))
    } else if pulse > 0.01 {
        (
            rgba_hex(0xF0F9FF, 0.72 + 0.10 * pulse),
            rgba_hex(0xDBEAFE, 0.48 + 0.12 * pulse),
        )
    } else {
        (rgba_hex(0xFFFFFF, 0.72), rgba_hex(0xDCE8FA, 0.48))
    };
    let tl = lerp_hsla_rgba(palette.bg_window, target_tl, blend);
    let br = lerp_hsla_rgba(palette.bg_window, target_br, blend);
    let inv_blend = 1.0 - blend;
    let mut shadows: Vec<BoxShadow> = full_glass
        .shadows
        .into_iter()
        .filter_map(|mut s| {
            s.color.a *= blend;
            (s.color.a > 0.002).then_some(s)
        })
        .collect();
    if inv_blend > 0.002 {
        for mut s in palette.window_shadows() {
            s.color.a *= inv_blend;
            if s.color.a > 0.002 {
                shadows.push(s);
            }
        }
    }
    CapsuleLiquidGlassStyle {
        bg: glass_gradient(tl, br),
        shadows,
    }
}

/// Computes borderless liquid glass linear gradient, inset specular refraction shadows,
/// and dual-layer ambient drop shadows for the current theme and interaction state.
pub fn capsule_liquid_glass_style(
    is_dark: bool,
    hovered: bool,
    dragging: bool,
    pulse_strength: f32,
) -> CapsuleLiquidGlassStyle {
    let pulse = pulse_strength.clamp(0.0, 1.0);
    if is_dark {
        if dragging {
            CapsuleLiquidGlassStyle {
                bg: glass_gradient(rgba_hex(0x313B52, 0.70), rgba_hex(0x171D2A, 0.58)),
                shadows: vec![
                    BoxShadow {
                        color: rgba_hex(0xFFFFFF, 0.26),
                        offset: point(px(0.0), px(1.0)),
                        blur_radius: px(1.5),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: rgba_hex(0x000000, 0.40),
                        offset: point(px(0.0), px(-1.5)),
                        blur_radius: px(3.0),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: rgba_hex(0x000000, 0.42),
                        offset: point(px(0.0), px(8.0)),
                        blur_radius: px(16.0),
                        spread_radius: px(-2.0),
                        inset: false,
                    },
                    BoxShadow {
                        color: rgba_hex(0x000000, 0.24),
                        offset: point(px(0.0), px(3.0)),
                        blur_radius: px(6.0),
                        spread_radius: px(0.0),
                        inset: false,
                    },
                ],
            }
        } else if hovered {
            CapsuleLiquidGlassStyle {
                bg: glass_gradient(rgba_hex(0x3B4863, 0.66), rgba_hex(0x1B2333, 0.52)),
                shadows: vec![
                    BoxShadow {
                        color: rgba_hex(0xBFE0FF, 0.34),
                        offset: point(px(0.0), px(1.0)),
                        blur_radius: px(2.0),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: rgba_hex(0x000000, 0.34),
                        offset: point(px(0.0), px(-1.0)),
                        blur_radius: px(2.5),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: rgba_hex(0x60A5FA, 0.24),
                        offset: point(px(0.0), px(0.0)),
                        blur_radius: px(8.0),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: rgba_hex(0x3B82F6, 0.26),
                        offset: point(px(0.0), px(0.0)),
                        blur_radius: px(14.0),
                        spread_radius: px(0.0),
                        inset: false,
                    },
                    BoxShadow {
                        color: rgba_hex(0x000000, 0.38),
                        offset: point(px(0.0), px(7.0)),
                        blur_radius: px(15.0),
                        spread_radius: px(-2.0),
                        inset: false,
                    },
                ],
            }
        } else if pulse > 0.01 {
            CapsuleLiquidGlassStyle {
                bg: glass_gradient(
                    rgba_hex(0x253D5C, 0.56 + 0.08 * pulse),
                    rgba_hex(0x142235, 0.44 + 0.08 * pulse),
                ),
                shadows: vec![
                    BoxShadow {
                        color: rgba_hex(0x38BDF8, 0.22 + 0.20 * pulse),
                        offset: point(px(0.0), px(1.0)),
                        blur_radius: px(3.0),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: rgba_hex(0x22C55E, 0.26 * pulse),
                        offset: point(px(0.0), px(-1.0)),
                        blur_radius: px(5.0),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: rgba_hex(0x38BDF8, 0.30 * pulse),
                        offset: point(px(0.0), px(0.0)),
                        blur_radius: px(14.0),
                        spread_radius: px(0.0),
                        inset: false,
                    },
                    BoxShadow {
                        color: rgba_hex(0x000000, 0.36),
                        offset: point(px(0.0), px(6.0)),
                        blur_radius: px(15.0),
                        spread_radius: px(-2.0),
                        inset: false,
                    },
                ],
            }
        } else {
            CapsuleLiquidGlassStyle {
                bg: glass_gradient(rgba_hex(0x2C3548, 0.56), rgba_hex(0x141822, 0.44)),
                shadows: vec![
                    BoxShadow {
                        color: rgba_hex(0xFFFFFF, 0.22),
                        offset: point(px(0.0), px(1.0)),
                        blur_radius: px(1.5),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: rgba_hex(0x000000, 0.34),
                        offset: point(px(0.0), px(-1.0)),
                        blur_radius: px(2.5),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: rgba_hex(0xFFFFFF, 0.08),
                        offset: point(px(1.0), px(0.0)),
                        blur_radius: px(1.0),
                        spread_radius: px(0.0),
                        inset: true,
                    },
                    BoxShadow {
                        color: rgba_hex(0x000000, 0.34),
                        offset: point(px(0.0), px(6.0)),
                        blur_radius: px(16.0),
                        spread_radius: px(-2.0),
                        inset: false,
                    },
                    BoxShadow {
                        color: rgba_hex(0x000000, 0.20),
                        offset: point(px(0.0), px(2.0)),
                        blur_radius: px(5.0),
                        spread_radius: px(0.0),
                        inset: false,
                    },
                ],
            }
        }
    } else if dragging {
        CapsuleLiquidGlassStyle {
            bg: glass_gradient(rgba_hex(0xFFFFFF, 0.84), rgba_hex(0xE6EEF9, 0.66)),
            shadows: vec![
                BoxShadow {
                    color: rgba_hex(0xFFFFFF, 0.92),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(1.5),
                    spread_radius: px(0.0),
                    inset: true,
                },
                BoxShadow {
                    color: rgba_hex(0x0F172A, 0.12),
                    offset: point(px(0.0), px(-1.5)),
                    blur_radius: px(3.0),
                    spread_radius: px(0.0),
                    inset: true,
                },
                BoxShadow {
                    color: rgba_hex(0x0F172A, 0.11),
                    offset: point(px(0.0), px(8.0)),
                    blur_radius: px(16.0),
                    spread_radius: px(-1.0),
                    inset: false,
                },
                BoxShadow {
                    color: rgba_hex(0x0F172A, 0.07),
                    offset: point(px(0.0), px(3.0)),
                    blur_radius: px(6.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
            ],
        }
    } else if hovered {
        CapsuleLiquidGlassStyle {
            bg: glass_gradient(rgba_hex(0xFFFFFF, 0.82), rgba_hex(0xDCEAFF, 0.60)),
            shadows: vec![
                BoxShadow {
                    color: rgba_hex(0xFFFFFF, 0.96),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(2.0),
                    spread_radius: px(0.0),
                    inset: true,
                },
                BoxShadow {
                    color: rgba_hex(0x2563EB, 0.16),
                    offset: point(px(0.0), px(-1.0)),
                    blur_radius: px(4.0),
                    spread_radius: px(0.0),
                    inset: true,
                },
                BoxShadow {
                    color: rgba_hex(0x2563EB, 0.15),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(13.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
                BoxShadow {
                    color: rgba_hex(0x0F172A, 0.09),
                    offset: point(px(0.0), px(6.0)),
                    blur_radius: px(15.0),
                    spread_radius: px(-1.0),
                    inset: false,
                },
            ],
        }
    } else if pulse > 0.01 {
        CapsuleLiquidGlassStyle {
            bg: glass_gradient(
                rgba_hex(0xF0F9FF, 0.72 + 0.10 * pulse),
                rgba_hex(0xDBEAFE, 0.48 + 0.12 * pulse),
            ),
            shadows: vec![
                BoxShadow {
                    color: rgba_hex(0xFFFFFF, 0.96),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(2.0),
                    spread_radius: px(0.0),
                    inset: true,
                },
                BoxShadow {
                    color: rgba_hex(0x2563EB, 0.22 * pulse),
                    offset: point(px(0.0), px(-1.0)),
                    blur_radius: px(5.0),
                    spread_radius: px(0.0),
                    inset: true,
                },
                BoxShadow {
                    color: rgba_hex(0x2563EB, 0.20 * pulse),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(13.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
                BoxShadow {
                    color: rgba_hex(0x0F172A, 0.085),
                    offset: point(px(0.0), px(6.0)),
                    blur_radius: px(15.0),
                    spread_radius: px(-1.0),
                    inset: false,
                },
            ],
        }
    } else {
        CapsuleLiquidGlassStyle {
            bg: glass_gradient(rgba_hex(0xFFFFFF, 0.72), rgba_hex(0xDCE8FA, 0.48)),
            shadows: vec![
                BoxShadow {
                    color: rgba_hex(0xFFFFFF, 0.92),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(1.5),
                    spread_radius: px(0.0),
                    inset: true,
                },
                BoxShadow {
                    color: rgba_hex(0x0F172A, 0.10),
                    offset: point(px(0.0), px(-1.0)),
                    blur_radius: px(2.5),
                    spread_radius: px(0.0),
                    inset: true,
                },
                BoxShadow {
                    color: rgba_hex(0xFFFFFF, 0.45),
                    offset: point(px(1.0), px(0.0)),
                    blur_radius: px(1.0),
                    spread_radius: px(0.0),
                    inset: true,
                },
                BoxShadow {
                    color: rgba_hex(0x0F172A, 0.085),
                    offset: point(px(0.0), px(6.0)),
                    blur_radius: px(16.0),
                    spread_radius: px(-1.0),
                    inset: false,
                },
                BoxShadow {
                    color: rgba_hex(0x0F172A, 0.055),
                    offset: point(px(0.0), px(2.5)),
                    blur_radius: px(6.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
                BoxShadow {
                    color: rgba_hex(0x0F172A, 0.04),
                    offset: point(px(0.0), px(0.5)),
                    blur_radius: px(1.5),
                    spread_radius: px(0.0),
                    inset: false,
                },
            ],
        }
    }
}

/// Formats the compact badge text (e.g. `"2/5"` or `"REC"`) and tone (`true` = recording amber,
/// `false` = pending sapphire blue) for the standby floating capsule when the sequential paste
/// queue is active.
pub fn format_capsule_queue_badge(queue_snap: PasteQueueSnapshot) -> Option<(String, bool)> {
    if !queue_snap.is_active() {
        return None;
    }
    if queue_snap.has_pending_items() {
        let (cur, total) = queue_snap.badge_fraction();
        Some((format!("{cur}/{total}"), queue_snap.capture_recording))
    } else {
        Some(("REC".to_owned(), true))
    }
}

/// Renders the liquid optical glass floating mini-capsule (`38x58` vertical or `58x38` top-docked
/// horizontal, `r = 999`) with top specular sheen arc, layered ClipboardX brand mark, hover spring
/// scaling, optional sequential queue pill, blind-drag guard, and pulse dot.
pub fn render_idle_mini_capsule(
    is_horizontal: bool,
    icon_scale: f32,
    icon_opacity: f32,
    pulse_strength: f32,
    queue_snap: PasteQueueSnapshot,
    palette: &ThemePalette,
    on_expand: Rc<dyn Fn()>,
) -> AnyElement {
    let queue_badge = format_capsule_queue_badge(queue_snap);
    let has_queue_badge = queue_badge.is_some();
    let base_icon = if has_queue_badge { 20.0 } else { 24.0 };
    let icon_sz = (base_icon * icon_scale).clamp(16.0, 28.0);
    let pulse = pulse_strength.clamp(0.0, 1.0);
    let (sheen_w, sheen_h) = if is_horizontal {
        (44.0, 13.0)
    } else {
        (27.0, 17.0)
    };
    let sheen_top_alpha = if palette.is_dark { 0.18 } else { 0.65 };
    let sheen_bg = linear_gradient(
        180.0,
        linear_color_stop(rgba_hex(0xFFFFFF, sheen_top_alpha), 0.0),
        linear_color_stop(rgba_hex(0xFFFFFF, 0.0), 1.0),
    );
    let pulse_dot_color = if palette.is_dark {
        rgba_hex(0x38BDF8, pulse)
    } else {
        rgba_hex(0x2563EB, pulse)
    };
    let pulse_glow_color = if palette.is_dark {
        rgba_hex(0x38BDF8, 0.70 * pulse)
    } else {
        rgba_hex(0x2563EB, 0.70 * pulse)
    };

    div()
        .id("mini-capsule-idle")
        .relative()
        .cursor_pointer()
        .size_full()
        .rounded(px(999.0))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, _| {
            reset_blind_drag_click_guard();
        })
        .on_mouse_up(MouseButton::Left, move |_, _, _| {
            if !is_blind_dragging() && !was_blind_drag_consumed() {
                on_expand();
            }
        })
        .child(
            div()
                .absolute()
                .top(px(2.0))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .w(px(sheen_w))
                        .h(px(sheen_h))
                        .rounded(px(999.0))
                        .bg(sheen_bg),
                ),
        )
        .child(
            div()
                .when(has_queue_badge && !is_horizontal, |el| el.pb(px(11.0)))
                .when(has_queue_badge && is_horizontal, |el| el.pr(px(14.0)))
                .opacity(icon_opacity.clamp(0.0, 1.0))
                .flex()
                .items_center()
                .justify_center()
                .child(brand_capsule_mark(icon_sz, palette.is_dark)),
        )
        .when_some(queue_badge, |el, (badge_text, is_amber)| {
            let (badge_bg, badge_fg) = if is_amber {
                if palette.is_dark {
                    (rgba_hex(0xF59E0B, 0.90), rgba_hex(0x0F172A, 1.0))
                } else {
                    (palette.accent_amber_soft, palette.accent_amber_ink)
                }
            } else if palette.is_dark {
                (rgba_hex(0x2563EB, 0.92), rgba_hex(0xFFFFFF, 1.0))
            } else {
                (palette.accent_blue_soft, palette.accent_blue)
            };
            let pill = div()
                .id("mini-capsule-queue-badge")
                .debug_selector(|| "mini-capsule-queue-badge".to_owned())
                .h(px(13.0))
                .px(px(4.5))
                .rounded(px(999.0))
                .bg(badge_bg)
                .flex()
                .items_center()
                .justify_center()
                .font_family(inter_font_family())
                .text_size(px(8.0))
                .line_height(px(10.0))
                .font_weight(FontWeight::BOLD)
                .text_color(badge_fg)
                .child(badge_text);
            if is_horizontal {
                el.child(
                    div()
                        .absolute()
                        .right(px(4.0))
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .child(pill),
                )
            } else {
                el.child(
                    div()
                        .absolute()
                        .bottom(px(4.0))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(pill),
                )
            }
        })
        .when(pulse > 0.02 && !has_queue_badge, |el| {
            let dot = div()
                .size(px(4.5))
                .rounded(px(999.0))
                .bg(pulse_dot_color)
                .shadow(vec![BoxShadow {
                    color: pulse_glow_color,
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(4.0),
                    spread_radius: px(0.0),
                    inset: false,
                }]);
            if is_horizontal {
                el.child(
                    div()
                        .absolute()
                        .right(px(6.5))
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .child(dot),
                )
            } else {
                el.child(
                    div()
                        .absolute()
                        .bottom(px(6.0))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(dot),
                )
            }
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use cbx_shell_fsm::{
        CapsulePlacement, DockEdge, ScreenRect, compute_capsule_snap_after_drag_with_velocity,
    };

    use super::*;

    #[test]
    fn counterexample_floating_capsule_preserves_full_oval_geometry_with_margin_when_docked() {
        let work = ScreenRect::new(0, 0, 1920, 1080);
        let near_right = ScreenRect::new(1860, 400, 1898, 458);
        let outcome = compute_capsule_snap_after_drag_with_velocity(
            near_right,
            work,
            10,
            42,
            1.0,
            (0.0, 0.0),
        );
        assert!(matches!(
            outcome.placement,
            CapsulePlacement::Docked {
                edge: DockEdge::Right,
                ..
            }
        ));
        // Must remain a full 38x58 floating capsule spaced 10px away from the screen border,
        // never crushed into a 22x58 flush half-hidden strip.
        assert_eq!((outcome.phys_w, outcome.phys_h), (38, 58));
        assert_eq!(outcome.vis_x, 1920 - 38 - 10);
    }

    #[test]
    fn property_floating_capsule_maintains_main_branch_pill_dimensions_across_placements() {
        for placement in [
            CapsulePlacement::Docked {
                edge: DockEdge::Right,
                anchor_center: Some(420),
            },
            CapsulePlacement::Docked {
                edge: DockEdge::Left,
                anchor_center: Some(420),
            },
            CapsulePlacement::Free {
                vis_x: 640,
                vis_y: 360,
            },
        ] {
            assert_eq!(
                placement.capsule_logical_size(),
                (CAPSULE_IDLE_WIDTH, CAPSULE_IDLE_HEIGHT)
            );
            assert!(!placement.is_horizontal());
        }
        let top = CapsulePlacement::Docked {
            edge: DockEdge::Top,
            anchor_center: Some(960),
        };
        assert_eq!(
            top.capsule_logical_size(),
            (CAPSULE_TOP_WIDTH, CAPSULE_TOP_HEIGHT)
        );
        assert!(top.is_horizontal());
        assert_eq!(CAPSULE_PULSE_MS, 650.0);
    }

    #[test]
    fn capsule_queue_badge_formats_fraction_and_recording_states() {
        assert_eq!(
            format_capsule_queue_badge(PasteQueueSnapshot::default()),
            None
        );
        assert_eq!(
            format_capsule_queue_badge(PasteQueueSnapshot {
                capture_recording: false,
                cursor: 1,
                total: 5,
            }),
            Some(("2/5".to_owned(), false))
        );
        assert_eq!(
            format_capsule_queue_badge(PasteQueueSnapshot {
                capture_recording: true,
                cursor: 0,
                total: 0,
            }),
            Some(("REC".to_owned(), true))
        );
    }

    #[test]
    fn counterexample_closing_to_capsule_never_renders_opaque_white_blank_shell_at_tail() {
        // Closing to capsule moves `openness` from `1.0 -> 0.0`; near the tail (`openness <= 0.40`)
        // the liquid-glass material and brand mark must already be visible so no opaque white blank
        // shell ever flashes as the capsule lands.
        for tail_openness in [0.35_f32, 0.25, 0.10, 0.0] {
            let (panel_alpha, glass_blend) =
                compute_capsule_morph_blend(false, Some(tail_openness), false);
            if tail_openness <= 0.10 {
                assert_eq!(panel_alpha, 0.0);
            }
            assert!(
                glass_blend > 0.35,
                "tail openness {tail_openness} must already show liquid glass + icon instead of blank white: {glass_blend}"
            );
        }
        assert_eq!(
            compute_capsule_morph_blend(false, Some(0.0), false),
            (0.0, 1.0)
        );
        assert_eq!(compute_capsule_morph_blend(false, None, true), (0.0, 1.0));
    }

    #[test]
    fn property_capsule_morph_blend_stays_bounded_and_monotonic_across_transitions() {
        let mut prev_panel = 0.0_f32;
        let mut prev_glass = 1.0_f32;

        for step in 0..=100 {
            let openness = step as f32 / 100.0;
            let (panel, glass) = compute_capsule_morph_blend(false, Some(openness), false);
            assert!((0.0..=1.0).contains(&panel) && (0.0..=1.0).contains(&glass));
            assert!(panel >= prev_panel - 1e-6);
            assert!(glass <= prev_glass + 1e-6);
            // At no openness level may both panel content and capsule glass/icon vanish together.
            assert!(
                panel + glass > 0.60,
                "morph frame openness={openness} left an empty shell: panel={panel}, glass={glass}"
            );
            prev_panel = panel;
            prev_glass = glass;
        }
        assert_eq!(
            compute_capsule_morph_blend(false, Some(1.0), false),
            (1.0, 0.0)
        );
    }

    #[test]
    fn morph_content_offset_locks_panel_spatially_with_bounded_directional_parallax() {
        let settled =
            compute_morph_content_offset(0.0, 0.0, 700.0, 440.0, Some((681.0, 220.0)), 1.0);
        assert_eq!(settled, (0.0, 0.0));

        let mid =
            compute_morph_content_offset(331.0, 95.0, 700.0, 440.0, Some((681.0, 220.0)), 0.5);
        // Spatial anchor `-331.0` plus positive rightward parallax (~+4.7px) toward right-docked capsule.
        assert!(
            mid.0 > -331.0 && mid.0 < -325.0,
            "unexpected mid.x = {}",
            mid.0
        );
        assert!(
            (mid.1 - (-95.0)).abs() < 0.05,
            "unexpected mid.y = {}",
            mid.1
        );
    }

    #[test]
    fn blended_glass_shadows_converge_continuously_without_midpoint_pop() {
        let palette = ThemePalette::from_theme_id(cbx_model::AppConfig::default().light_theme);
        let at_zero = capsule_liquid_glass_style_blended(&palette, true, false, 0.0, 0.0);
        let near_zero = capsule_liquid_glass_style_blended(&palette, true, false, 0.0, 0.02);
        let alpha_sum = |style: &CapsuleLiquidGlassStyle| -> f32 {
            style.shadows.iter().map(|s| s.color.a).sum()
        };
        let delta = (alpha_sum(&near_zero) - alpha_sum(&at_zero)).abs();
        assert!(
            delta < 0.05,
            "shadow alpha must transition smoothly near blend=0 without popping (delta={delta})"
        );
    }
}
