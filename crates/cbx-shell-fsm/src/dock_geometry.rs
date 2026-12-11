//! Multi-monitor shell geometry primitives, pixel-grid snapping, and popup layout constants.

pub use crate::popup_geometry::*;

/// Logical outer margin kept between the floating panel and monitor work-area edges.
pub const DOCK_MARGIN_LOGICAL: f32 = 12.0;

/// Logical gap separating the main slim panel from the external hover preview card.
pub const HOVER_CARD_GAP: f32 = 8.0;

/// Logical visual width of the borderless tray context menu.
pub const TRAY_MENU_WIDTH: f32 = 204.0;

/// Logical visual height of the borderless tray context menu.
pub const TRAY_MENU_HEIGHT: f32 = 210.0;

/// Toolkit-independent logical rectangle `(x, y, width, height)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogicalRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl LogicalRect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }
}

/// Axis-aligned physical screen rectangle (`left`, `top`, `right`, `bottom`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn from_tuple(r: (i32, i32, i32, i32)) -> Self {
        Self {
            left: r.0,
            top: r.1,
            right: r.2,
            bottom: r.3,
        }
    }

    pub const fn to_tuple(self) -> (i32, i32, i32, i32) {
        (self.left, self.top, self.right, self.bottom)
    }

    pub const fn width(self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    pub const fn height(self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }

    pub const fn center_x(self) -> i32 {
        self.left.saturating_add(self.width() / 2)
    }

    pub const fn center_y(self) -> i32 {
        self.top.saturating_add(self.height() / 2)
    }
}

/// Snaps a logical coordinate or dimension onto the exact physical display pixel grid for `scale`
/// (`round(logical * scale) / scale`), eliminating sub-pixel edge blur on fractional HiDPI screens.
#[inline]
pub fn snap_to_physical_px(logical: f32, scale: f32) -> f32 {
    if !logical.is_finite() {
        return 0.0;
    }
    let s = if scale.is_finite() {
        scale.max(0.5)
    } else {
        1.0
    };
    (logical * s).round() / s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_rect_and_physical_pixel_snapping_are_exact() {
        let rect = ScreenRect::from_tuple((100, 200, 420, 640));
        assert_eq!(rect.to_tuple(), (100, 200, 420, 640));
        assert_eq!(rect.width(), 320);
        assert_eq!(rect.height(), 440);
        assert_eq!(rect.center_x(), 260);
        assert_eq!(rect.center_y(), 420);

        let logical = LogicalRect::new(10.0, 20.0, 300.0, 400.0);
        assert_eq!(logical.right(), 310.0);
        assert_eq!(logical.bottom(), 420.0);

        assert_eq!(snap_to_physical_px(10.3, 1.0), 10.0);
        assert_eq!(snap_to_physical_px(10.3, 2.0), 10.5);
        assert_eq!(snap_to_physical_px(f32::NAN, 1.5), 0.0);
    }
}
