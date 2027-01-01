//! Only a wakeup crosses the capture thread boundary. AppKit owns all images and layers.
use super::{
    appkit::{dispatch_main_after, dispatch_main_async, install_status_image},
    objc::{
        AutoreleasePool, cls, msg_bool0, msg_ptr0, msg_ptr1_f64, msg_ptr1_ptr, msg_void1_bool,
        msg_void1_f64, msg_void1_ptr, nsstring_to_rust_lossless, rust_to_nsstring, sel,
    },
};
use cbx_domain::{RgbColor, TrayColors, TrayFeedback, TrayIconStyle};
use std::{cell::RefCell, ffi::c_void, ptr::null_mut, time::Instant};
use tray_icon::TrayIcon;

type Obj = *mut c_void;
type Raster = [u8; 44 * 44 * 4];
const MASK: &Raster = include_bytes!(concat!(env!("OUT_DIR"), "/tray.rgba"));
const COLOR: &Raster = include_bytes!(concat!(env!("OUT_DIR"), "/tray-color.weights"));
const MONO: &[u8; 44 * 44] = include_bytes!(concat!(env!("OUT_DIR"), "/tray-mono.alpha"));
const NATIVE_X: &[u8; 44 * 44] = include_bytes!(concat!(env!("OUT_DIR"), "/tray-native-x.alpha"));

/// Unified Sky & Amber brand inks shared across App Icon and menu bar Color style.
/// Channel order matches `build.rs`: `[cover, fold, clasp, reverse]`.
const SKY_IVORY: [RgbColor; 4] = [
    RgbColor::from_hex(0x39A0F5),
    RgbColor::from_hex(0x1A5FB4),
    RgbColor::from_hex(0xF27238),
    RgbColor::from_hex(0xFBF7EE),
];
const SKY_IVORY_RIM: RgbColor = RgbColor::from_hex(0x1B4366);
const GLOW_AMBER_TOP: RgbColor = RgbColor::from_hex(0xFFA23A);
const GLOW_AMBER_BOT: RgbColor = RgbColor::from_hex(0xF2652E);
const SPIN_DURATION_SECS: f32 = 0.58;
const SPIN_STEP_NS: i64 = 16_000_000;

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
    pulse_gen: u64,
    pulse_start: Option<Instant>,
}

thread_local! {
    static STATUS: RefCell<Status> = RefCell::default();
}

pub(crate) fn register(tray: Option<TrayIcon>) {
    STATUS.with_borrow_mut(|state| {
        state.tray = tray;
        // Creation has already installed and checked the system template.
        state.installed = Icon::default();
        state.pulse_gen = state.pulse_gen.wrapping_add(1);
        state.pulse_start = None;
    });
    apply_icon();
}

pub(crate) fn sync(style: TrayIconStyle, feedback: TrayFeedback, colors: TrayColors) {
    STATUS.with_borrow_mut(|state| {
        let next = Icon::new(style, colors);
        if state.requested != next || feedback != TrayFeedback::Light {
            state.pulse_gen = state.pulse_gen.wrapping_add(1);
            state.pulse_start = None;
        }
        state.requested = next;
        state.feedback = feedback;
    });
    apply_icon();
}

fn spin_and_glow(t: f32) -> (f32, f32, f32) {
    // 0.58s X -> + -> X choreography:
    // 0.00..0.22: snappy ease-out-back to 45 deg (kisses ~47.6 deg) with full amber attack
    // 0.22..0.50: brief hold at + (45 deg, 1.04x) so the added sign reads crisply
    // 0.50..1.00: smooth cosine exhale back to X (0 deg, 1.00x) and resting ink
    let x = t.clamp(0.0, 1.0);
    if x < 0.22 {
        let u = x / 0.22;
        let v = u - 1.0;
        let c1 = 1.25;
        let c3 = c1 + 1.0;
        let spin = 1.0 + c3 * v * v * v + c1 * v * v;
        let glow = 1.0 - (1.0 - u) * (1.0 - u) * (1.0 - u);
        (spin * std::f32::consts::FRAC_PI_4, 1.0 + 0.04 * glow, glow)
    } else if x < 0.50 {
        (std::f32::consts::FRAC_PI_4, 1.04, 1.0)
    } else {
        let u = (x - 0.50) / 0.50;
        let ease = 0.5 * (1.0 + (u * std::f32::consts::PI).cos());
        (ease * std::f32::consts::FRAC_PI_4, 1.0 + 0.04 * ease, ease)
    }
}

fn capsule_cov(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, radius: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let denom = abx * abx + aby * aby;
    let u = if denom > 0.0 {
        (((px - ax) * abx + (py - ay) * aby) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cx = ax + abx * u;
    let cy = ay + aby * u;
    let dist = (px - cx).hypot(py - cy) - radius;
    (0.5 - dist).clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
struct ArmPose {
    cx: f32,
    cy: f32,
    diag: f32,
    radius: f32,
    cos_a: f32,
    sin_a: f32,
}

impl ArmPose {
    fn sample(self, x: usize, y: usize) -> (f32, f32) {
        let (mut back, mut front) = (0.0f32, 0.0f32);
        for sy in [0.25f32, 0.75] {
            for sx in [0.25f32, 0.75] {
                let dx = x as f32 + sx - self.cx;
                let dy = y as f32 + sy - self.cy;
                // Transform sample into the rotating mark's local frame.
                let lx = dx * self.cos_a + dy * self.sin_a;
                let ly = -dx * self.sin_a + dy * self.cos_a;
                let d = self.diag;
                back += capsule_cov(lx, ly, -d, -d, d, d, self.radius);
                front += capsule_cov(lx, ly, -d, d, d, -d, self.radius);
            }
        }
        (back * 0.25, front * 0.25)
    }
}

fn over_pixel(rgb: &mut [f32; 3], alpha: &mut f32, ink: RgbColor, cov: f32) {
    let inv = 1.0 - cov;
    for (out, ch) in rgb.iter_mut().zip([ink.r, ink.g, ink.b]) {
        *out = f32::from(ch) / 255.0 * cov + *out * inv;
    }
    *alpha = cov + *alpha * inv;
}

fn mix_rgb(a: RgbColor, b: RgbColor, t: f32) -> RgbColor {
    let u = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| -> u8 { (f32::from(x) * (1.0 - u) + f32::from(y) * u).round() as u8 };
    RgbColor {
        r: lerp(a.r, b.r),
        g: lerp(a.g, b.g),
        b: lerp(a.b, b.b),
    }
}

fn write_premul(pixel: &mut [u8; 4], rgb: [f32; 3], alpha: f32) {
    let a_u8 = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
    for (out, value) in pixel.iter_mut().zip(rgb) {
        *out = (value * 255.0).round().clamp(0.0, f32::from(a_u8)) as u8;
    }
    pixel[3] = a_u8;
}

/// Renders one analytical anti-aliased frame of the X -> + -> X rotation and amber breathing glow
/// directly into the 44x44 status image, keeping the card and clasp stationary with zero ghosting.
fn glow_frame(
    icon: Icon,
    angle_rad: f32,
    scale: f32,
    strength: f32,
    dark_bar: bool,
) -> (Raster, bool) {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.004 && angle_rad.abs() <= 0.001 && (scale - 1.0).abs() <= 0.001 {
        return icon.image();
    }
    let (sin_a, cos_a) = angle_rad.sin_cos();
    let mut pixels = [0u8; 44 * 44 * 4];
    match icon {
        Icon::Color => {
            let mut silhouette = [0.0f32; 44 * 44];
            for (slot, cov) in silhouette.iter_mut().zip(COLOR.as_chunks::<4>().0) {
                *slot = f32::from(cov[3].max(cov[2])) / 255.0;
            }
            let pose = ArmPose {
                cx: 22.0,
                cy: 26.0,
                diag: 6.60 * scale,
                radius: 2.15 * scale,
                cos_a,
                sin_a,
            };
            for (i, (pixel, cov)) in pixels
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
                let mut rgb = [0.0f32; 3];
                let mut alpha = 0.0f32;
                let rim = (neighbor - silhouette[i]).clamp(0.0, 1.0) * 0.28;
                if rim > 0.0 {
                    over_pixel(&mut rgb, &mut alpha, SKY_IVORY_RIM, rim);
                }
                let card_cov = f32::from(cov[3]) / 255.0;
                if card_cov > 0.0 {
                    over_pixel(&mut rgb, &mut alpha, SKY_IVORY[3], card_cov);
                }
                let (back_cov, front_cov) = pose.sample(x, y);
                let grad_t = (((x as f32 + 0.5 - pose.cx) + (y as f32 + 0.5 - pose.cy)) / 24.0
                    + 0.5)
                    .clamp(0.0, 1.0);
                let amber = mix_rgb(GLOW_AMBER_TOP, GLOW_AMBER_BOT, grad_t);
                if back_cov > 0.0 {
                    over_pixel(
                        &mut rgb,
                        &mut alpha,
                        mix_rgb(SKY_IVORY[1], amber, s),
                        back_cov,
                    );
                }
                if front_cov > 0.0 {
                    over_pixel(
                        &mut rgb,
                        &mut alpha,
                        mix_rgb(SKY_IVORY[0], amber, s),
                        front_cov,
                    );
                }
                let clasp_cov = f32::from(cov[2]) / 255.0;
                if clasp_cov > 0.0 {
                    over_pixel(&mut rgb, &mut alpha, SKY_IVORY[2], clasp_cov);
                }
                write_premul(pixel, rgb, alpha);
            }
            (pixels, false)
        }
        Icon::Native => {
            let bar_ink = if dark_bar {
                RgbColor::from_hex(0xF5F4F1)
            } else {
                RgbColor::from_hex(0x1C1E24)
            };
            let pose = ArmPose {
                cx: 22.0,
                cy: 25.8,
                diag: 5.0 * scale,
                radius: 1.85 * scale,
                cos_a,
                sin_a,
            };
            for (i, (pixel, (mask_px, &x_alpha))) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(MASK.as_chunks::<4>().0.iter().zip(NATIVE_X))
                .enumerate()
            {
                let x = i % 44;
                let y = i / 44;
                let mut rgb = [0.0f32; 3];
                let mut alpha = 0.0f32;
                let body_cov = f32::from(mask_px[3].saturating_sub(x_alpha)) / 255.0;
                if body_cov > 0.0 {
                    over_pixel(&mut rgb, &mut alpha, bar_ink, body_cov);
                }
                let (back_cov, front_cov) = pose.sample(x, y);
                let mark_cov = back_cov.max(front_cov);
                if mark_cov > 0.0 {
                    let grad_t = (((x as f32 + 0.5 - pose.cx) + (y as f32 + 0.5 - pose.cy)) / 18.0
                        + 0.5)
                        .clamp(0.0, 1.0);
                    let amber = mix_rgb(GLOW_AMBER_TOP, GLOW_AMBER_BOT, grad_t);
                    over_pixel(&mut rgb, &mut alpha, mix_rgb(bar_ink, amber, s), mark_cov);
                }
                write_premul(pixel, rgb, alpha);
            }
            (pixels, false)
        }
        Icon::Theme(accent) => {
            let body_ink = if dark_bar {
                accent.mix(RgbColor::from_hex(0xFFFFFF), 0.30)
            } else {
                accent
            };
            let pose = ArmPose {
                cx: 22.0,
                cy: 26.0,
                diag: 6.60 * scale,
                radius: 2.15 * scale,
                cos_a,
                sin_a,
            };
            for (i, (pixel, (&body_a, cov))) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(MONO.iter().zip(COLOR.as_chunks::<4>().0))
                .enumerate()
            {
                let x = i % 44;
                let y = i / 44;
                // Fill the baked hollow X cutout below the clasp gap so rotating + leaves no ghost.
                let solid_a = if y >= 13 { body_a.max(cov[3]) } else { body_a };
                let (back_cov, front_cov) = pose.sample(x, y);
                let mark_cov = back_cov.max(front_cov);
                let mut rgb = [0.0f32; 3];
                let mut alpha = 0.0f32;
                let b_cov =
                    (f32::from(solid_a) / 255.0 * (1.0 - mark_cov * (1.0 - s))).clamp(0.0, 1.0);
                if b_cov > 0.0 {
                    over_pixel(&mut rgb, &mut alpha, body_ink, b_cov);
                }
                let glow_cov = mark_cov * s;
                if glow_cov > 0.0 {
                    let grad_t = (((x as f32 + 0.5 - pose.cx) + (y as f32 + 0.5 - pose.cy)) / 24.0
                        + 0.5)
                        .clamp(0.0, 1.0);
                    let amber = mix_rgb(GLOW_AMBER_TOP, GLOW_AMBER_BOT, grad_t);
                    over_pixel(&mut rgb, &mut alpha, amber, glow_cov);
                }
                write_premul(pixel, rgb, alpha);
            }
            (pixels, false)
        }
    }
}

fn button_uses_dark_appearance(button: Obj) -> bool {
    // SAFETY: Queries -[NSView effectiveAppearance].name on the live main-thread button.
    unsafe {
        let appearance = msg_ptr0(button, sel(c"effectiveAppearance"));
        let name = msg_ptr0(appearance, sel(c"name"));
        nsstring_to_rust_lossless(name).is_some_and(|n| n.contains("Dark"))
    }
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

pub(crate) fn pulse() {
    dispatch_main_async(null_mut(), animate);
}

unsafe extern "C" fn step_glow(ctx: Obj) {
    let pulse_id = ctx as usize as u64;
    let state = STATUS.with_borrow(|s| {
        (s.pulse_gen == pulse_id && s.feedback == TrayFeedback::Light)
            .then(|| (s.tray.clone(), s.requested, s.pulse_start))
    });
    let Some((Some(tray), icon, Some(start))) = state else {
        return;
    };
    let elapsed = start.elapsed().as_secs_f32();
    let t = elapsed / SPIN_DURATION_SECS;
    if t >= 1.0 {
        let (base, template) = icon.image();
        let _ = install_status_image(&tray, &base, template);
        with_button(|button| {
            // SAFETY: Restores template tint color cleanly after the glow completes.
            unsafe {
                let tint = match icon {
                    Icon::Theme(c) => color(c),
                    _ => null_mut(),
                };
                msg_void1_ptr(button, sel(c"setContentTintColor:"), tint);
            }
        });
        STATUS.with_borrow_mut(|s| {
            if s.pulse_gen == pulse_id {
                s.pulse_start = None;
            }
        });
        return;
    }
    let mut dark_bar = false;
    with_button(|button| {
        dark_bar = button_uses_dark_appearance(button);
        // SAFETY: Clears tint during the RGB glow frame so AppKit renders our X color accurately.
        unsafe {
            msg_void1_ptr(button, sel(c"setContentTintColor:"), null_mut());
        }
    });
    let (angle, scale, glow) = spin_and_glow(t);
    let (pixels, template) = glow_frame(icon, angle, scale, glow, dark_bar);
    let _ = install_status_image(&tray, &pixels, template);
    dispatch_main_after(SPIN_STEP_NS, pulse_id as usize as Obj, step_glow);
}

unsafe extern "C" fn animate(_: Obj) {
    let feedback = STATUS.with_borrow(|s| s.feedback);
    if feedback == TrayFeedback::Off {
        return;
    }
    with_button(|button| {
        // SAFETY: main thread, all objects borrowed within the pool.
        unsafe {
            let workspace = msg_ptr0(cls(c"NSWorkspace"), sel(c"sharedWorkspace"));
            if msg_bool0(workspace, sel(c"accessibilityDisplayShouldReduceMotion")) {
                return;
            }
            match feedback {
                TrayFeedback::Off => {}
                TrayFeedback::Light => {
                    let pulse_id = STATUS.with_borrow_mut(|s| {
                        s.pulse_gen = s.pulse_gen.wrapping_add(1);
                        s.pulse_start = Some(Instant::now());
                        s.pulse_gen
                    });
                    step_glow(pulse_id as usize as Obj);
                }
                TrayFeedback::Bounce => {
                    msg_void1_bool(button, sel(c"setWantsLayer:"), true);
                    let layer = msg_ptr0(button, sel(c"layer"));
                    if layer.is_null() {
                        return;
                    }
                    // Pure vertical Dock-style double hop avoids AppKit's bottom-left (0,0) scale anchor.
                    let up = if msg_bool0(layer, sel(c"isGeometryFlipped")) {
                        -1.0
                    } else {
                        1.0
                    };
                    add_keyframe(
                        layer,
                        "transform.translation.y",
                        "clipboardx.capture.bounce",
                        &[0.0, up * 3.6, 0.0, up * 1.4, 0.0],
                        &[0.0, 0.28, 0.56, 0.78, 1.0],
                        0.42,
                    );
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
        assert!(NATIVE_X.iter().filter(|&&a| a > 128).count() >= 40);
    }

    #[test]
    fn x_to_plus_spin_stays_inside_card_glows_amber_and_returns_cleanly() {
        assert_eq!(spin_and_glow(0.0), (0.0, 1.0, 0.0));
        assert_eq!(spin_and_glow(1.0), (0.0, 1.0, 0.0));
        let (hold_angle, hold_scale, hold_glow) = spin_and_glow(0.35);
        assert!((hold_angle - std::f32::consts::FRAC_PI_4).abs() < 0.001);
        assert!((hold_scale - 1.04).abs() < 0.001);
        assert_eq!(hold_glow, 1.0);
        // Overshoot kisses past 45 deg gently before settling.
        assert!(spin_and_glow(0.16).0 > std::f32::consts::FRAC_PI_4);
        let accent = cbx_domain::MINIMAL_LIGHT_TOKENS.accent_blue;
        for icon in [Icon::Native, Icon::Color, Icon::Theme(accent)] {
            assert_eq!(glow_frame(icon, 0.0, 1.0, 0.0, false), icon.image());
            for dark in [false, true] {
                let (peak, template) = glow_frame(icon, hold_angle, hold_scale, hold_glow, dark);
                assert!(!template);
                assert_ne!(peak, icon.image().0);
                assert_eq!(peak[3], 0);
                assert!(
                    peak.as_chunks::<4>()
                        .0
                        .iter()
                        .all(|p| p[..3].iter().all(|v| *v <= p[3]))
                );
            }
        }
        // Rotating + stays strictly inside the Color clipboard card (left edge x=8, right x=36).
        let (color_plus, _) = glow_frame(Icon::Color, hold_angle, hold_scale, hold_glow, false);
        assert_eq!(color_plus[(26 * 44 + 4) * 4 + 3], 0);
        // Outer arm tips at (+, 45 deg) stay amber inside the card and do not bleed outside x=7/37.
        assert!(color_plus[(26 * 44 + 10) * 4] > color_plus[(26 * 44 + 10) * 4 + 2]);
        // Center pixel shifts to warm amber (R > G > B) on all three styles.
        let center = (26 * 44 + 22) * 4;
        for icon in [Icon::Native, Icon::Color, Icon::Theme(accent)] {
            let px = glow_frame(icon, hold_angle, hold_scale, hold_glow, true).0;
            assert!(
                px[center] > px[center + 1] && px[center + 1] > px[center + 2],
                "expected warm amber R > G > B at center for {icon:?}, got {:?}",
                &px[center..center + 4]
            );
        }
        // At 45 deg (+), Native arm endpoints stay clear of inner outline walls (x=10 stays pure bar_ink).
        let (native_plus, _) = glow_frame(Icon::Native, hold_angle, hold_scale, hold_glow, true);
        let left_wall = (26 * 44 + 10) * 4;
        assert_eq!(native_plus[left_wall..left_wall + 3], [0xF5, 0xF4, 0xF1]);
    }

    #[test]
    fn bounce_queries_geometry_flipped_on_calayer_without_throwing() {
        let _pool = AutoreleasePool::new();
        // SAFETY: Allocates an isolated CALayer and queries `isGeometryFlipped` / attaches the
        // bounce keyframe animation, preventing regression to sending `isGeometryFlipped` to NSView.
        unsafe {
            let layer = msg_ptr0(cls(c"CALayer"), sel(c"layer"));
            assert!(!layer.is_null());
            let flipped = msg_bool0(layer, sel(c"isGeometryFlipped"));
            let up = if flipped { -1.0 } else { 1.0 };
            add_keyframe(
                layer,
                "transform.translation.y",
                "clipboardx.capture.bounce",
                &[0.0, up * 3.6, 0.0, up * 1.4, 0.0],
                &[0.0, 0.28, 0.56, 0.78, 1.0],
                0.42,
            );
        }
    }
}
