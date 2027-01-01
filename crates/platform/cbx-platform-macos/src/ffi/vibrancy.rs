//! Clip GPUI's native blur to the rounded panel, keeping the custom shadow inset clear.
use super::objc::{
    CgPoint, CgRect, CgSize, cls, msg_bool1_ptr, msg_ptr0, msg_ptr1_usize, msg_rect0,
    msg_set_frame, msg_usize0, msg_void1_bool, msg_void1_f64, sel,
};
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

/// The GPUI macOS backend owns the effect view and its autoresizing mask. Never
/// fade this view: that mixes sharp desktop pixels back into the filtered result.
pub(crate) unsafe fn clip_main_window_blur(win: *mut c_void, radius: f64, margin: f64) -> bool {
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
            let frame = inset_frame(msg_rect0(content, sel(c"bounds")), margin);
            msg_set_frame(view, frame);
            msg_void1_bool(view, sel(c"setWantsLayer:"), true);
            let layer = msg_ptr0(view, sel(c"layer"));
            if layer.is_null() {
                return false;
            }
            msg_void1_f64(layer, sel(c"setCornerRadius:"), radius);
            msg_void1_bool(layer, sel(c"setMasksToBounds:"), true);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
