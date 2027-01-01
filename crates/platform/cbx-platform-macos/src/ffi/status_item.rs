//! Only a wakeup crosses the capture thread boundary. AppKit owns all images and layers.
use super::{
    appkit::{dispatch_main_async, install_status_image},
    objc::{
        AutoreleasePool, CgPoint, CgRect, CgSize, cls, msg_bool0, msg_bool1_ptr, msg_ptr0,
        msg_ptr1_f64, msg_ptr1_ptr, msg_ptr1_usize, msg_rect0, msg_set_frame, msg_usize0,
        msg_void1_bool, msg_void1_f64, msg_void1_ptr, msg_void1_size, rust_to_nsstring, sel,
    },
};
use cbx_domain::{RgbColor, TrayColors, TrayFeedback, TrayIconStyle};
use std::{cell::RefCell, ffi::c_void, ptr::null_mut};
use tray_icon::TrayIcon;

type Obj = *mut c_void;
type Raster = [u8; 44 * 44 * 4];
const MASK: &Raster = include_bytes!(concat!(env!("OUT_DIR"), "/tray.rgba"));
const COLOR: &Raster = include_bytes!(concat!(env!("OUT_DIR"), "/tray-color.weights"));
const MONO: &[u8; 44 * 44] = include_bytes!(concat!(env!("OUT_DIR"), "/tray-mono.alpha"));

/// Unified high-contrast Sky & Ivory brand inks shared across App Icon and menu bar Color style.
/// Channel order matches `build.rs`: `[cover, fold, clasp, reverse]`.
const SKY_IVORY: [RgbColor; 4] = [
    RgbColor::from_hex(0x2B8CE0),
    RgbColor::from_hex(0x28A36E),
    RgbColor::from_hex(0xF27238),
    RgbColor::from_hex(0xFBF7EE),
];
const SKY_IVORY_RIM: RgbColor = RgbColor::from_hex(0x1B4366);

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Icon {
    #[default]
    Native,
    Color,
    Theme(RgbColor),
}

impl Icon {
    fn new(style: TrayIconStyle, colors: TrayColors) -> Self {
        match style {
            TrayIconStyle::Native => Self::Native,
            TrayIconStyle::Color => Self::Color,
            TrayIconStyle::Theme => Self::Theme(colors.cover),
        }
    }

    fn image(self) -> (Raster, bool) {
        match self {
            Self::Native => return (*MASK, true),
            Self::Theme(_) => {
                let mut mask = [0; 44 * 44 * 4];
                for (dst, &alpha) in mask.as_chunks_mut::<4>().0.iter_mut().zip(MONO) {
                    dst[3] = alpha;
                }
                return (mask, true);
            }
            Self::Color => {}
        }
        // Build a soft 1px silhouette mask behind the ivory card so the transparent
        // Color icon stays crisp on both dark slate and pure light menu bars.
        let mut silhouette = [0.0f32; 44 * 44];
        for (slot, cov) in silhouette.iter_mut().zip(COLOR.as_chunks::<4>().0) {
            *slot = f32::from(cov[3].max(cov[2])) / 255.0;
        }
        let mut pixels = [0; 44 * 44 * 4];
        for (i, (pixel, coverage)) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(COLOR.as_chunks::<4>().0)
            .enumerate()
        {
            let x = i % 44;
            let y = i / 44;
            let mut neighbor = 0.0f32;
            for (nx, ny) in [
                (x.saturating_sub(1), y),
                ((x + 1).min(43), y),
                (x, y.saturating_sub(1)),
                (x, (y + 1).min(43)),
            ] {
                neighbor = neighbor.max(silhouette[ny * 44 + nx]);
            }
            // Back-to-front premultiplied Porter-Duff over compositing:
            // subtle hairline rim -> ivory card -> emerald '\' -> sky '/' -> tangerine clamp.
            let mut rgb = [0.0f32; 3];
            let mut alpha = 0.0f32;
            let mut over = |ink: RgbColor, cov: f32| {
                let inv = 1.0 - cov;
                for (out, ch) in rgb.iter_mut().zip([ink.r, ink.g, ink.b]) {
                    *out = f32::from(ch) / 255.0 * cov + *out * inv;
                }
                alpha = cov + alpha * inv;
            };
            let rim = (neighbor - silhouette[i]).clamp(0.0, 1.0) * 0.28;
            if rim > 0.0 {
                over(SKY_IVORY_RIM, rim);
            }
            for layer in [3, 1, 0, 2] {
                let cov = f32::from(coverage[layer]) / 255.0;
                if cov > 0.0 {
                    over(SKY_IVORY[layer], cov);
                }
            }
            let a_u8 = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            for (out, value) in pixel.iter_mut().zip(rgb) {
                *out = (value * 255.0).round().clamp(0.0, f32::from(a_u8)) as u8;
            }
            pixel[3] = a_u8;
        }
        (pixels, false)
    }
}

#[derive(Default)]
struct Status {
    tray: Option<TrayIcon>,
    requested: Icon,
    installed: Icon,
    feedback: TrayFeedback,
}

thread_local! {
    static STATUS: RefCell<Status> = RefCell::default();
}

pub(crate) fn register(tray: Option<TrayIcon>) {
    STATUS.with_borrow_mut(|state| {
        state.tray = tray;
        // Creation has already installed and checked the system template.
        state.installed = Icon::default();
    });
    apply_icon();
}

pub(crate) fn sync(style: TrayIconStyle, feedback: TrayFeedback, colors: TrayColors) {
    STATUS.with_borrow_mut(|state| {
        state.requested = Icon::new(style, colors);
        state.feedback = feedback;
    });
    apply_icon();
}

fn apply_icon() {
    let pending =
        STATUS.with_borrow(|s| (s.installed != s.requested).then(|| (s.tray.clone(), s.requested)));
    let Some((Some(tray), icon)) = pending else {
        return;
    };
    let (pixels, template) = icon.image();
    if !install_status_image(&tray, &pixels, template) {
        return;
    }
    with_button(|button| {
        // SAFETY: nil restores automatic contrast when leaving the tinted template.
        unsafe {
            let tint = match icon {
                Icon::Theme(c) => color(c),
                _ => null_mut(),
            };
            msg_void1_ptr(button, sel(c"setContentTintColor:"), tint);
        }
        STATUS.with_borrow_mut(|state| state.installed = icon);
    });
}

fn with_button(f: impl FnOnce(Obj)) {
    let tray = STATUS.with_borrow(|state| state.tray.clone());
    let Some(item) = tray.and_then(|t| t.ns_status_item()) else {
        return;
    };
    let _pool = AutoreleasePool::new();
    let raw = std::ptr::from_ref(&*item).cast_mut().cast::<c_void>();
    // SAFETY: retained status item on AppKit's main thread.
    let button = unsafe { msg_ptr0(raw, sel(c"button")) };
    if !button.is_null() {
        f(button);
    }
}

unsafe extern "C" {
    fn objc_msgSend();
}

unsafe fn color_alpha(rgb: RgbColor, alpha: f64) -> Obj {
    // SAFETY: +colorWithSRGBRed:green:blue:alpha: takes four CGFloat arguments.
    unsafe {
        type Color = unsafe extern "C" fn(Obj, Obj, f64, f64, f64, f64) -> Obj;
        let make: Color = std::mem::transmute(objc_msgSend as *const c_void);
        let [r, g, b, _] = rgb.as_rgba_f32(1.).map(f64::from);
        make(
            cls(c"NSColor"),
            sel(c"colorWithSRGBRed:green:blue:alpha:"),
            r,
            g,
            b,
            alpha,
        )
    }
}

unsafe fn color(rgb: RgbColor) -> Obj {
    // SAFETY: Delegates to `color_alpha` with opaque alpha.
    unsafe { color_alpha(rgb, 1.0) }
}

unsafe fn find_sublayer(parent: Obj, name_str: &str) -> Option<Obj> {
    // SAFETY: Searches live backing layer sublayers by name so recreated items never dangle.
    unsafe {
        let name = rust_to_nsstring(name_str)?;
        let layers = msg_ptr0(parent, sel(c"sublayers"));
        for i in 0..msg_usize0(layers, sel(c"count")) {
            let child = msg_ptr1_usize(layers, sel(c"objectAtIndex:"), i);
            if msg_bool1_ptr(name, sel(c"isEqual:"), msg_ptr0(child, sel(c"name"))) {
                return Some(child);
            }
        }
        None
    }
}

unsafe fn ns_array(items: &[Obj]) -> Obj {
    type ArrayWithObjects = unsafe extern "C" fn(Obj, Obj, *const Obj, usize) -> Obj;
    // SAFETY: +[NSArray arrayWithObjects:count:] takes an object array pointer and NSUInteger count.
    unsafe {
        let make: ArrayWithObjects = std::mem::transmute(objc_msgSend as *const c_void);
        make(
            cls(c"NSArray"),
            sel(c"arrayWithObjects:count:"),
            items.as_ptr(),
            items.len(),
        )
    }
}

unsafe fn add_keyframe(
    target: Obj,
    key_path: &str,
    key_id: &str,
    values: &[f64],
    times: &[f64],
    duration: f64,
) {
    // SAFETY: Builds a smooth ease-in-out CAKeyframeAnimation with NSNumber values on the main thread.
    unsafe {
        let Some(path) = rust_to_nsstring(key_path) else {
            return;
        };
        let Some(id) = rust_to_nsstring(key_id) else {
            return;
        };
        let anim = msg_ptr1_ptr(
            cls(c"CAKeyframeAnimation"),
            sel(c"animationWithKeyPath:"),
            path,
        );
        if anim.is_null() {
            return;
        }
        let number = cls(c"NSNumber");
        let double = sel(c"numberWithDouble:");
        let ns_vals: Vec<Obj> = values
            .iter()
            .map(|&v| msg_ptr1_f64(number, double, v))
            .collect();
        let ns_times: Vec<Obj> = times
            .iter()
            .map(|&t| msg_ptr1_f64(number, double, t))
            .collect();
        msg_void1_ptr(anim, sel(c"setValues:"), ns_array(&ns_vals));
        msg_void1_ptr(anim, sel(c"setKeyTimes:"), ns_array(&ns_times));
        msg_void1_f64(anim, sel(c"setDuration:"), duration);
        if let Some(ease_name) = rust_to_nsstring("easeInEaseOut") {
            let timing = msg_ptr1_ptr(
                cls(c"CAMediaTimingFunction"),
                sel(c"functionWithName:"),
                ease_name,
            );
            if !timing.is_null() {
                msg_void1_ptr(anim, sel(c"setTimingFunction:"), timing);
            }
        }
        type AddAnimation = unsafe extern "C" fn(Obj, Obj, Obj, Obj);
        let add: AddAnimation = std::mem::transmute(objc_msgSend as *const c_void);
        add(target, sel(c"addAnimation:forKey:"), anim, id);
    }
}

unsafe fn ensure_halo_layer(parent: Obj) -> Option<Obj> {
    // SAFETY: Creates or reuses a soft emerald aura ring centered behind the status icon.
    unsafe {
        let name = "clipboardx.capture.halo";
        if let Some(existing) = find_sublayer(parent, name) {
            return Some(existing);
        }
        let ring = msg_ptr0(cls(c"CALayer"), sel(c"layer"));
        if ring.is_null() {
            return None;
        }
        let bounds = msg_rect0(parent, sel(c"bounds"));
        let size = 18.0;
        msg_set_frame(
            ring,
            CgRect {
                origin: CgPoint {
                    x: (bounds.size.width - size) * 0.5,
                    y: (bounds.size.height - size) * 0.5,
                },
                size: CgSize {
                    width: size,
                    height: size,
                },
            },
        );
        msg_void1_ptr(ring, sel(c"setName:"), rust_to_nsstring(name)?);
        msg_void1_f64(ring, sel(c"setCornerRadius:"), size * 0.5);
        msg_void1_f64(ring, sel(c"setZPosition:"), -1.0);
        let wash = msg_ptr0(
            color_alpha(RgbColor::from_hex(0x28D890), 0.22),
            sel(c"CGColor"),
        );
        let edge = msg_ptr0(
            color_alpha(RgbColor::from_hex(0x3EEAA0), 0.88),
            sel(c"CGColor"),
        );
        let glow = msg_ptr0(color(RgbColor::from_hex(0x22E595)), sel(c"CGColor"));
        msg_void1_ptr(ring, sel(c"setBackgroundColor:"), wash);
        msg_void1_ptr(ring, sel(c"setBorderColor:"), edge);
        msg_void1_f64(ring, sel(c"setBorderWidth:"), 1.2);
        msg_void1_ptr(ring, sel(c"setShadowColor:"), glow);
        msg_void1_f64(ring, sel(c"setShadowRadius:"), 3.5);
        msg_void1_size(ring, sel(c"setShadowOffset:"), CgSize::default());
        type SetFloat = unsafe extern "C" fn(Obj, Obj, f32);
        let set: SetFloat = std::mem::transmute(objc_msgSend as *const c_void);
        set(ring, sel(c"setOpacity:"), 0.0);
        set(ring, sel(c"setShadowOpacity:"), 0.85);
        msg_void1_ptr(parent, sel(c"addSublayer:"), ring);
        Some(ring)
    }
}

unsafe fn ensure_core_layer(parent: Obj) -> Option<Obj> {
    // SAFETY: Creates or reuses a luminous pearl-emerald indicator orb at the top-right corner.
    unsafe {
        let name = "clipboardx.capture.core";
        if let Some(existing) = find_sublayer(parent, name) {
            return Some(existing);
        }
        let dot = msg_ptr0(cls(c"CALayer"), sel(c"layer"));
        if dot.is_null() {
            return None;
        }
        let bounds = msg_rect0(parent, sel(c"bounds"));
        let size = 5.5;
        let top = if msg_bool0(parent, sel(c"isGeometryFlipped")) {
            2.0
        } else {
            bounds.size.height - size - 2.0
        };
        msg_set_frame(
            dot,
            CgRect {
                origin: CgPoint {
                    x: bounds.size.width - size - 2.0,
                    y: top,
                },
                size: CgSize {
                    width: size,
                    height: size,
                },
            },
        );
        msg_void1_ptr(dot, sel(c"setName:"), rust_to_nsstring(name)?);
        msg_void1_f64(dot, sel(c"setCornerRadius:"), size * 0.5);
        let mint = msg_ptr0(color(RgbColor::from_hex(0x36EA9E)), sel(c"CGColor"));
        let rim = msg_ptr0(
            color_alpha(RgbColor::from_hex(0xFFFFFF), 0.90),
            sel(c"CGColor"),
        );
        msg_void1_ptr(dot, sel(c"setBackgroundColor:"), mint);
        msg_void1_ptr(dot, sel(c"setBorderColor:"), rim);
        msg_void1_f64(dot, sel(c"setBorderWidth:"), 0.9);
        msg_void1_ptr(dot, sel(c"setShadowColor:"), mint);
        msg_void1_f64(dot, sel(c"setShadowRadius:"), 3.0);
        msg_void1_size(dot, sel(c"setShadowOffset:"), CgSize::default());
        type SetFloat = unsafe extern "C" fn(Obj, Obj, f32);
        let set: SetFloat = std::mem::transmute(objc_msgSend as *const c_void);
        set(dot, sel(c"setOpacity:"), 0.0);
        set(dot, sel(c"setShadowOpacity:"), 0.95);
        msg_void1_ptr(parent, sel(c"addSublayer:"), dot);
        Some(dot)
    }
}

pub(crate) fn pulse() {
    dispatch_main_async(null_mut(), animate);
}

unsafe extern "C" fn animate(_: Obj) {
    let feedback = STATUS.with_borrow(|s| s.feedback);
    if feedback == TrayFeedback::Off {
        return;
    }
    with_button(|button| {
        // SAFETY: main thread, all objects borrowed within the pool. Repeated keys
        // restart overlapping pulses cleanly without mutating hit geometry.
        unsafe {
            let workspace = msg_ptr0(cls(c"NSWorkspace"), sel(c"sharedWorkspace"));
            if msg_bool0(workspace, sel(c"accessibilityDisplayShouldReduceMotion")) {
                return;
            }
            msg_void1_bool(button, sel(c"setWantsLayer:"), true);
            let layer = msg_ptr0(button, sel(c"layer"));
            if layer.is_null() {
                return;
            }
            match feedback {
                TrayFeedback::Off => {}
                TrayFeedback::Light => {
                    if let Some(halo) = ensure_halo_layer(layer) {
                        add_keyframe(
                            halo,
                            "transform.scale",
                            "clipboardx.capture.halo.scale",
                            &[0.68, 1.06, 1.18],
                            &[0.0, 0.55, 1.0],
                            0.95,
                        );
                        add_keyframe(
                            halo,
                            "opacity",
                            "clipboardx.capture.halo.opacity",
                            &[0.0, 0.72, 0.0],
                            &[0.0, 0.30, 1.0],
                            0.95,
                        );
                    }
                    if let Some(core) = ensure_core_layer(layer) {
                        add_keyframe(
                            core,
                            "transform.scale",
                            "clipboardx.capture.core.scale",
                            &[0.45, 1.14, 0.96, 0.60],
                            &[0.0, 0.28, 0.62, 1.0],
                            1.05,
                        );
                        add_keyframe(
                            core,
                            "opacity",
                            "clipboardx.capture.core.opacity",
                            &[0.0, 1.0, 0.84, 0.0],
                            &[0.0, 0.24, 0.58, 1.0],
                            1.05,
                        );
                    }
                }
                TrayFeedback::Bounce => {
                    let Some(key) = rust_to_nsstring("transform.scale") else {
                        return;
                    };
                    let Some(id) = rust_to_nsstring("clipboardx.capture") else {
                        return;
                    };
                    let animation =
                        msg_ptr1_ptr(cls(c"CABasicAnimation"), sel(c"animationWithKeyPath:"), key);
                    if animation.is_null() {
                        return;
                    }
                    let number = cls(c"NSNumber");
                    let double = sel(c"numberWithDouble:");
                    msg_void1_ptr(
                        animation,
                        sel(c"setFromValue:"),
                        msg_ptr1_f64(number, double, 1.0),
                    );
                    msg_void1_ptr(
                        animation,
                        sel(c"setToValue:"),
                        msg_ptr1_f64(number, double, 0.78),
                    );
                    msg_void1_f64(animation, sel(c"setDuration:"), 0.12);
                    msg_void1_bool(animation, sel(c"setAutoreverses:"), true);
                    type AddAnimation = unsafe extern "C" fn(Obj, Obj, Obj, Obj);
                    let add: AddAnimation = std::mem::transmute(objc_msgSend as *const c_void);
                    add(layer, sel(c"addAnimation:forKey:"), animation, id);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn color_uses_unified_sky_ivory_palette_while_theme_tracks_presets_and_native_stays_automatic()
    {
        let base = cbx_domain::MINIMAL_LIGHT_TOKENS;
        let blue = TrayColors::from(base);
        let green = TrayColors::from(base.with_custom_colors(false, None, Some("#147D64")).0);
        for style in [
            TrayIconStyle::Native,
            TrayIconStyle::Color,
            TrayIconStyle::Theme,
        ] {
            let icon = Icon::new(style, blue);
            let other = Icon::new(style, green);
            assert_eq!(icon != other, style == TrayIconStyle::Theme);
            let (pixels, template) = icon.image();
            assert_eq!(
                template,
                matches!(style, TrayIconStyle::Native | TrayIconStyle::Theme)
            );
            assert_eq!(
                pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[2]),
                style == TrayIconStyle::Color
            );
            assert_eq!(pixels[3], 0);
            assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
            for &id in cbx_domain::ThemeId::ALL {
                let (rgba, _) = Icon::new(style, id.tokens().into()).image();
                assert!(
                    rgba.as_chunks::<4>()
                        .0
                        .iter()
                        .all(|p| p[..3].iter().all(|v| *v <= p[3]))
                );
                if style == TrayIconStyle::Color {
                    assert_eq!(rgba, pixels);
                }
            }
        }
        assert_ne!(Icon::Theme(blue.cover).image().0, *MASK);
        let gap = (22 * 44 + 4) * 4 + 3;
        assert_eq!(Icon::Color.image().0[gap], 0);
        // Subtle 1px rim frames the ivory card edge on light menu bars.
        let rim = (22 * 44 + 7) * 4 + 3;
        assert!(Icon::Color.image().0[rim] > 0 && Icon::Color.image().0[rim] < 200);
        for channel in 0..4 {
            assert!(
                COLOR
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[channel] > 128)
                    .count()
                    >= 12
            );
        }
    }
}
