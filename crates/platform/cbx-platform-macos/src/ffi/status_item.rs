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
const OFFICIAL: &Raster = include_bytes!(concat!(env!("OUT_DIR"), "/tray-official.weights"));
const COLOR: &Raster = include_bytes!(concat!(env!("OUT_DIR"), "/tray-color.weights"));
const MONO: &[u8; 44 * 44] = include_bytes!(concat!(env!("OUT_DIR"), "/tray-mono.alpha"));

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Icon {
    #[default]
    Native,
    Official(TrayColors),
    Color(TrayColors),
    Theme(RgbColor),
}

impl Icon {
    fn new(style: TrayIconStyle, colors: TrayColors) -> Self {
        match style {
            TrayIconStyle::Native => Self::Native,
            TrayIconStyle::Official => Self::Official(colors),
            TrayIconStyle::Color => Self::Color(colors),
            TrayIconStyle::Theme => Self::Theme(colors.cover),
        }
    }

    fn image(self) -> (Raster, bool) {
        let (weights, colors, plated) = match self {
            Self::Native => return (*MASK, true),
            Self::Theme(_) => {
                let mut mask = [0; 44 * 44 * 4];
                for (dst, &alpha) in mask.as_chunks_mut::<4>().0.iter_mut().zip(MONO) {
                    dst[3] = alpha;
                }
                return (mask, true);
            }
            Self::Official(colors) => (OFFICIAL, colors, true),
            Self::Color(colors) => (COLOR, colors, false),
        };
        let paper = RgbColor::from_hex(0xF4EEE3).mix(colors.cover, 0.03);
        let inks = [colors.cover, colors.fold, colors.clasp, colors.reverse].map(|ink| {
            // Preserve the hue of a light custom accent against the ivory backing.
            if plated && ink.contrast_ratio(paper) < 3.0 {
                ink.mix(RgbColor::from_hex(0x112035), 0.46)
            } else {
                ink
            }
        });
        let mut pixels = [0; 44 * 44 * 4];
        for (i, (pixel, coverage)) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(weights.as_chunks::<4>().0)
            .enumerate()
        {
            // Back-to-front premultiplied Porter-Duff over compositing:
            // optional plate -> reverse card -> fold '\' -> cover '/' -> top clasp.
            let mut rgb = [0.0f32; 3];
            let mut alpha = 0.0f32;
            let mut over = |ink: RgbColor, cov: f32| {
                let inv = 1.0 - cov;
                for (out, ch) in rgb.iter_mut().zip([ink.r, ink.g, ink.b]) {
                    *out = f32::from(ch) / 255.0 * cov + *out * inv;
                }
                alpha = cov + alpha * inv;
            };
            if plated {
                // Round the 19pt plate with a one-pixel antialiased edge.
                let dx = ((i % 44) as f32 - 21.5).abs();
                let dy = ((i / 44) as f32 - 21.5).abs();
                let radius = (dx - 10.).max(0.).hypot((dy - 10.).max(0.));
                let plate = (9.5 - radius).clamp(0., 1.);
                if plate > 0.0 {
                    over(paper, plate);
                }
            }
            for layer in [3, 1, 0, 2] {
                let cov = f32::from(coverage[layer]) / 255.0;
                if cov > 0.0 {
                    over(inks[layer], cov);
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

unsafe fn color(rgb: RgbColor) -> Obj {
    // SAFETY: +colorWithSRGBRed:green:blue:alpha: takes four CGFloat arguments.
    unsafe {
        type Color = unsafe extern "C" fn(Obj, Obj, f64, f64, f64, f64) -> Obj;
        let make: Color = std::mem::transmute(objc_msgSend as *const c_void);
        let [r, g, b, a] = rgb.as_rgba_f32(1.).map(f64::from);
        make(
            cls(c"NSColor"),
            sel(c"colorWithSRGBRed:green:blue:alpha:"),
            r,
            g,
            b,
            a,
        )
    }
}

unsafe fn lamp(parent: Obj) -> Option<Obj> {
    // SAFETY: parent is the button's live backing layer. Look up the named child
    // each time, so recreating the item cannot leave a dangling layer pointer.
    unsafe {
        let name = rust_to_nsstring("clipboardx.capture")?;
        let layers = msg_ptr0(parent, sel(c"sublayers"));
        for i in 0..msg_usize0(layers, sel(c"count")) {
            let child = msg_ptr1_usize(layers, sel(c"objectAtIndex:"), i);
            if msg_bool1_ptr(name, sel(c"isEqual:"), msg_ptr0(child, sel(c"name"))) {
                return Some(child);
            }
        }
        let dot = msg_ptr0(cls(c"CALayer"), sel(c"layer"));
        if dot.is_null() {
            return None;
        }
        let bounds = msg_rect0(parent, sel(c"bounds"));
        let top = if msg_bool0(parent, sel(c"isGeometryFlipped")) {
            2.0
        } else {
            bounds.size.height - 8.0
        };
        msg_set_frame(
            dot,
            CgRect {
                origin: CgPoint {
                    x: bounds.size.width - 8.0,
                    y: top,
                },
                size: CgSize {
                    width: 6.,
                    height: 6.,
                },
            },
        );
        msg_void1_ptr(dot, sel(c"setName:"), name);
        msg_void1_f64(dot, sel(c"setCornerRadius:"), 3.);
        let green = msg_ptr0(color(RgbColor::from_hex(0x38E69A)), sel(c"CGColor"));
        msg_void1_ptr(dot, sel(c"setBackgroundColor:"), green);
        msg_void1_ptr(dot, sel(c"setShadowColor:"), green);
        msg_void1_f64(dot, sel(c"setShadowRadius:"), 2.);
        msg_void1_size(dot, sel(c"setShadowOffset:"), CgSize::default());
        // CALayer uses float for opacity, unlike CGFloat for corner radius.
        type SetFloat = unsafe extern "C" fn(Obj, Obj, f32);
        let set: SetFloat = std::mem::transmute(objc_msgSend as *const c_void);
        set(dot, sel(c"setOpacity:"), 0.);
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
        // SAFETY: main thread, all objects borrowed within the pool. The same
        // animation key replaces overlapping pulses without changing hit geometry.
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
            let (target, path, from, to, duration) = match feedback {
                TrayFeedback::Off => return,
                TrayFeedback::Light => {
                    let Some(dot) = lamp(layer) else {
                        return;
                    };
                    (dot, "opacity", 0.0, 1.0, 0.4)
                }
                TrayFeedback::Bounce => (layer, "transform.scale", 1.0, 0.78, 0.12),
            };
            let Some(key) = rust_to_nsstring(path) else {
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
                msg_ptr1_f64(number, double, from),
            );
            msg_void1_ptr(
                animation,
                sel(c"setToValue:"),
                msg_ptr1_f64(number, double, to),
            );
            msg_void1_f64(animation, sel(c"setDuration:"), duration);
            msg_void1_bool(animation, sel(c"setAutoreverses:"), true);
            type AddAnimation = unsafe extern "C" fn(Obj, Obj, Obj, Obj);
            let add: AddAnimation = std::mem::transmute(objc_msgSend as *const c_void);
            add(target, sel(c"addAnimation:forKey:"), animation, id);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_colored_styles_track_presets_and_custom_ink_but_native_stays_automatic() {
        let base = cbx_domain::MINIMAL_LIGHT_TOKENS;
        let blue = TrayColors::from(base);
        let green = TrayColors::from(base.with_custom_colors(false, None, Some("#147D64")).0);
        for style in [
            TrayIconStyle::Native,
            TrayIconStyle::Official,
            TrayIconStyle::Color,
            TrayIconStyle::Theme,
        ] {
            let icon = Icon::new(style, blue);
            let other = Icon::new(style, green);
            assert_eq!(icon != other, style != TrayIconStyle::Native);
            let (pixels, template) = icon.image();
            assert_eq!(
                template,
                matches!(style, TrayIconStyle::Native | TrayIconStyle::Theme)
            );
            let colored = matches!(style, TrayIconStyle::Official | TrayIconStyle::Color);
            assert_eq!(pixels != other.image().0, colored);
            assert_eq!(
                pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[2]),
                colored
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
            }
        }
        assert_ne!(OFFICIAL, COLOR);
        assert_ne!(Icon::Theme(blue.cover).image().0, *MASK);
        let gap = (22 * 44 + 5) * 4 + 3;
        assert_eq!(Icon::Official(blue).image().0[gap], 255);
        assert_eq!(Icon::Color(blue).image().0[gap], 0);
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
