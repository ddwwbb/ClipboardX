//! Clip GPUI's native blur to the rounded panel, keeping the custom shadow inset clear.
use super::objc::{
    CgPoint, CgRect, CgSize, cls, msg_bool0, msg_bool1_ptr, msg_ptr0, msg_ptr1_usize, msg_rect0,
    msg_set_frame, msg_usize0, msg_void0, msg_void1_bool, msg_void1_f64, msg_void1_usize, sel,
};
use cbx_platform_shared::window_frame::PanelBlurClip;
use std::ffi::c_void;

fn inset_frame(bounds: CgRect, margin_pt: f64) -> CgRect {
    let pad = if margin_pt.is_finite() {
        margin_pt.max(0.0)
    } else {
        0.0
    };
    CgRect {
        origin: CgPoint {
            x: bounds.origin.x + pad,
            y: bounds.origin.y + pad,
        },
        size: CgSize {
            width: (bounds.size.width - pad * 2.0).max(0.0),
            height: (bounds.size.height - pad * 2.0).max(0.0),
        },
    }
}

fn effect_frame(bounds: CgRect, clip: PanelBlurClip, flipped: bool) -> CgRect {
    match clip {
        PanelBlurClip::Window { margin } => inset_frame(bounds, f64::from(margin)),
        PanelBlurClip::Drawer {
            left,
            top,
            width,
            height,
        } => {
            let x = f64::from(left);
            let y = f64::from(top);
            let right = (x + f64::from(width)).min(bounds.size.width);
            let bottom = (y + f64::from(height)).min(bounds.size.height);
            let x = x.max(0.0);
            let y = y.max(0.0);
            CgRect {
                origin: CgPoint {
                    x: bounds.origin.x + x,
                    y: bounds.origin.y
                        + if flipped {
                            y
                        } else {
                            bounds.size.height - bottom
                        },
                },
                size: CgSize {
                    width: (right - x).max(0.0),
                    height: (bottom - y).max(0.0),
                },
            }
        }
    }
}

/// Resize the existing effect without fading or replacing its material.
pub(crate) unsafe fn clip_main_window_blur(
    win: *mut c_void,
    radius: f64,
    clip: PanelBlurClip,
) -> bool {
    // SAFETY: the caller verifies the live NSWindow on the AppKit main thread.
    unsafe {
        let content = msg_ptr0(win, sel(c"contentView"));
        let effect = cls(c"NSVisualEffectView");
        if content.is_null() || effect.is_null() {
            return false;
        }
        let children = msg_ptr0(content, sel(c"subviews"));
        for i in 0..msg_usize0(children, sel(c"count")) {
            let view = msg_ptr1_usize(children, sel(c"objectAtIndex:"), i);
            if !msg_bool1_ptr(view, sel(c"isKindOfClass:"), effect) {
                continue;
            }
            let frame = effect_frame(
                msg_rect0(content, sel(c"bounds")),
                clip,
                msg_bool0(content, sel(c"isFlipped")),
            );
            msg_void1_bool(view, sel(c"setWantsLayer:"), true);
            let layer = msg_ptr0(view, sel(c"layer"));
            let transaction = cls(c"CATransaction");
            if layer.is_null() || transaction.is_null() {
                return false;
            }
            // GPUI normally uses NSViewWidthSizable | NSViewHeightSizable. During
            // handoff that would shrink the already collapsed effect a second time.
            let mask = match clip {
                PanelBlurClip::Window { .. } => (1 << 1) | (1 << 4),
                PanelBlurClip::Drawer { .. } => 0,
            };
            msg_void0(transaction, sel(c"begin"));
            msg_void1_bool(transaction, sel(c"setDisableActions:"), true);
            if msg_usize0(view, sel(c"autoresizingMask")) != mask {
                msg_void1_usize(view, sel(c"setAutoresizingMask:"), mask);
            }
            msg_set_frame(view, frame);
            msg_void1_f64(layer, sel(c"setCornerRadius:"), radius);
            msg_void1_bool(layer, sel(c"setMasksToBounds:"), true);
            msg_void0(transaction, sel(c"commit"));
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drawer_follows_either_anchor_and_converts_top_left_coordinates() {
        let bounds = CgRect {
            origin: CgPoint { x: 1., y: 3. },
            size: CgSize {
                width: 760.,
                height: 468.,
            },
        };
        for left in [14., 446.] {
            let clip = PanelBlurClip::Drawer {
                left,
                top: 20.,
                width: 300.,
                height: 420.,
            };
            let frame = effect_frame(bounds, clip, false);
            assert_eq!(
                (frame.origin.x, frame.origin.y),
                (1. + f64::from(left), 31.)
            );
            assert_eq!((frame.size.width, frame.size.height), (300., 420.));
            assert_eq!(effect_frame(bounds, clip, true).origin.y, 23.);
        }
        let restored = effect_frame(bounds, PanelBlurClip::Window { margin: 14. }, false);
        assert_eq!((restored.size.width, restored.size.height), (732., 440.));
    }

    #[test]
    fn blur_excludes_the_shadow_on_all_sides() {
        let bounds = CgRect {
            size: CgSize {
                width: 760.,
                height: 468.,
            },
            ..CgRect::default()
        };
        let frame = inset_frame(bounds, 14.);
        assert_eq!((frame.origin.x, frame.origin.y), (14., 14.));
        assert_eq!((frame.size.width, frame.size.height), (732., 440.));
        let tiny = inset_frame(CgRect::default(), 14.);
        assert_eq!((tiny.size.width, tiny.size.height), (0., 0.));
    }
}
