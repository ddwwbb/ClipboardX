//! Scaling, display font size, and damped row-height geometry methods on [`AppConfig`].

use super::{AppConfig, ListItemStyle};
use crate::theme::LayoutSpec;

impl AppConfig {
    pub const FONT_SCALE_MIN: u16 = 80;
    pub const FONT_SCALE_DEFAULT: u16 = 100;
    pub const FONT_SCALE_MAX: u16 = 160;
    pub const FONT_SCALE_STEP: u16 = 5;
    pub const FONT_SCALE_PRESETS: &'static [u16] = &[85, 100, 115, 130, 145];

    pub const fn normalized_ui_scale_percent(&self) -> u16 {
        let raw = self.portable.ui_scale_percent;
        if raw < Self::UI_SCALE_MIN {
            Self::UI_SCALE_MIN
        } else if raw > Self::UI_SCALE_MAX {
            Self::UI_SCALE_MAX
        } else {
            raw
        }
    }

    pub fn ui_scale_factor(&self) -> f32 {
        f32::from(self.normalized_ui_scale_percent()) / 100.0
    }

    /// Returns the active display font size percentage (`80..=160`), defaulting to `100%` when unset.
    pub const fn normalized_font_scale_percent(&self) -> u16 {
        let raw = match self.portable.font_scale_percent {
            Some(pct) => pct,
            None => Self::FONT_SCALE_DEFAULT,
        };
        if raw < Self::FONT_SCALE_MIN {
            Self::FONT_SCALE_MIN
        } else if raw > Self::FONT_SCALE_MAX {
            Self::FONT_SCALE_MAX
        } else {
            raw
        }
    }

    /// Returns the continuous display font scale multiplier (`0.80..=1.60`).
    pub fn font_scale_factor(&self) -> f32 {
        f32::from(self.normalized_font_scale_percent()) / 100.0
    }

    /// Updates `font_scale_percent` clamped within `80..=160` without altering window dimensions.
    pub fn set_font_scale_percent(&mut self, pct: u16) {
        let clamped = pct.clamp(Self::FONT_SCALE_MIN, Self::FONT_SCALE_MAX);
        self.portable.font_scale_percent = Some(clamped);
    }

    /// Steps display font scale by `delta` percentage points within `80..=160`.
    pub fn step_font_scale(current: u16, delta: i16) -> u16 {
        let next = i32::from(current) + i32::from(delta);
        next.clamp(
            i32::from(Self::FONT_SCALE_MIN),
            i32::from(Self::FONT_SCALE_MAX),
        ) as u16
    }

    /// Scales a typography metric by both `ui_scale` and independent display `font_scale`.
    pub fn scaled_font_px(&self, base: f32) -> f32 {
        ((base * self.ui_scale_factor() * self.font_scale_factor()) * 2.0).round() / 2.0
    }

    pub fn scale_px(&self, base: f32) -> f32 {
        ((base * self.ui_scale_factor()) * 2.0).round() / 2.0
    }

    pub fn scaled_dual_width(&self) -> f32 {
        (LayoutSpec::WINDOW_DUAL_WIDTH * self.ui_scale_factor()).round()
    }

    pub fn scaled_slim_width(&self) -> f32 {
        (LayoutSpec::WINDOW_SLIM_WIDTH * self.ui_scale_factor()).round()
    }

    pub fn scaled_window_height(&self) -> f32 {
        (LayoutSpec::WINDOW_HEIGHT * self.ui_scale_factor()).round()
    }

    pub fn clamp_window_height(height: f32) -> f32 {
        if height.is_finite() {
            height
                .round()
                .clamp(Self::WINDOW_HEIGHT_MIN, Self::WINDOW_HEIGHT_MAX)
        } else {
            LayoutSpec::WINDOW_HEIGHT
        }
    }

    pub const fn clamp_hover_zoom_steps(steps: i32) -> i32 {
        if steps < Self::HOVER_ZOOM_STEP_MIN {
            Self::HOVER_ZOOM_STEP_MIN
        } else if steps > Self::HOVER_ZOOM_STEP_MAX {
            Self::HOVER_ZOOM_STEP_MAX
        } else {
            steps
        }
    }

    pub fn clamp_slim_width(width: f32) -> f32 {
        if width.is_finite() {
            width
                .round()
                .clamp(Self::SLIM_WIDTH_MIN, Self::SLIM_WIDTH_MAX)
        } else {
            LayoutSpec::WINDOW_SLIM_WIDTH
        }
    }

    pub fn clamp_dual_width(width: f32) -> f32 {
        if width.is_finite() {
            width
                .round()
                .clamp(Self::DUAL_WIDTH_MIN, Self::DUAL_WIDTH_MAX)
        } else {
            LayoutSpec::WINDOW_DUAL_WIDTH
        }
    }

    pub fn effective_slim_width(&self) -> f32 {
        match self.window.remembered_slim_width {
            Some(w) if w.is_finite() => Self::clamp_slim_width(w),
            _ => self.scaled_slim_width(),
        }
    }

    pub fn effective_dual_width(&self) -> f32 {
        let min_for_slim = self.effective_slim_width() + self.scale_px(340.0);
        let candidate = match self.window.remembered_dual_width {
            Some(w) if w.is_finite() && (w - 700.0).abs() > 0.5 => Self::clamp_dual_width(w),
            _ => self.scaled_dual_width(),
        };
        candidate
            .max(min_for_slim)
            .clamp(Self::DUAL_WIDTH_MIN, Self::DUAL_WIDTH_MAX)
    }

    pub fn effective_window_height(&self) -> f32 {
        match self.window.remembered_window_height {
            Some(h) if h.is_finite() => Self::clamp_window_height(h),
            _ => self.scaled_window_height(),
        }
    }

    /// Computes the left list column logical width so that the left column in dual-pane mode
    /// has the exact same inner width as the single-column slim mode (`slim_width - 2 * pad_x`).
    pub fn effective_left_column_width(&self) -> f32 {
        let pad_x = self.scale_px(10.0);
        (self.effective_slim_width() - pad_x * 2.0)
            .round()
            .max(self.scale_px(240.0))
    }

    pub fn scaled_left_list_width(&self) -> f32 {
        self.effective_left_column_width()
    }

    pub fn scaled_vault_left_list_width(&self) -> f32 {
        self.effective_left_column_width()
    }

    pub fn scaled_settings_nav_width(&self) -> f32 {
        (LayoutSpec::SETTINGS_NAV_WIDTH * self.ui_scale_factor()).round()
    }

    /// Computes a damped logical list row height accounting for both `ui_scale` and independent
    /// display `font_scale` (`0.80..=1.60`), preserving the exact `100%` baseline invariants when
    /// `font_scale == 1.0`.
    pub fn compute_damped_row_height_with_font(
        base_height: f32,
        text_core_height: f32,
        font_scale: f32,
        ui_scale: f32,
    ) -> f32 {
        let s = ui_scale.clamp(0.5, 2.0);
        let f = if font_scale.is_finite() {
            font_scale.clamp(0.80, 1.60)
        } else {
            1.0
        };
        if (f - 1.0).abs() <= 0.001 && s <= 1.001 {
            return (base_height * s).round();
        }
        let core = text_core_height.clamp(12.0, base_height);
        let chrome = (base_height - core).max(0.0);
        let chrome_scale = if s <= 1.001 { s } else { 1.0 };
        (core * s * f + chrome * chrome_scale).round()
    }

    /// Computes a damped logical list row height so that `UiScale >= 115%` scales text and badges
    /// legibly while keeping vertical inter-row whitespace locked to the comfortable `100%` baseline.
    pub fn compute_damped_row_height(
        base_height: f32,
        text_core_height: f32,
        ui_scale: f32,
    ) -> f32 {
        Self::compute_damped_row_height_with_font(base_height, text_core_height, 1.0, ui_scale)
    }

    /// Computes a damped logical inter-row gap so `UiScale >= 115%` keeps the same crisp
    /// inter-row spacing as `100%` scale.
    pub fn compute_damped_row_gap(base_gap: f32, ui_scale: f32) -> f32 {
        let s = ui_scale.clamp(0.5, 2.0);
        if s <= 1.001 {
            ((base_gap * s) * 2.0).round() / 2.0
        } else {
            base_gap
        }
    }

    /// Computes the exact logical row height for a list view whose two-line base height is
    /// `two_line_base`, switching seamlessly to `31.0` when `CompactSingleLine` is active.
    ///
    /// Serves as the single source of truth shared between row rendering and virtual scroll hit-testing.
    pub fn scaled_list_row_height_for(&self, two_line_base: f32) -> f32 {
        let (base, core) = match self.portable.list_item_style {
            ListItemStyle::DefaultTwoLine | ListItemStyle::ClassicBadgeTwoLine => {
                (two_line_base, 30.0)
            }
            ListItemStyle::CompactSingleLine => (LayoutSpec::LIST_ROW_COMPACT_SINGLE_HEIGHT, 17.0),
        };
        Self::compute_damped_row_height_with_font(
            base,
            core,
            self.font_scale_factor(),
            self.ui_scale_factor(),
        )
    }

    /// Computes the exact logical row gap for a list view whose two-line base gap is `two_line_gap`.
    pub fn scaled_list_row_gap_for(&self, two_line_gap: f32) -> f32 {
        let base_gap = match self.portable.list_item_style {
            ListItemStyle::DefaultTwoLine | ListItemStyle::ClassicBadgeTwoLine => two_line_gap,
            ListItemStyle::CompactSingleLine => LayoutSpec::LIST_ROW_COMPACT_GAP,
        };
        Self::compute_damped_row_gap(base_gap, self.ui_scale_factor())
    }

    /// Computes the exact virtualized row stride (`row_height + row_gap`) guaranteed to match
    /// [`Self::scaled_list_row_height_for`] + [`Self::scaled_list_row_gap_for`].
    pub fn scaled_list_row_stride_for(&self, two_line_base: f32, two_line_gap: f32) -> f32 {
        self.scaled_list_row_height_for(two_line_base) + self.scaled_list_row_gap_for(two_line_gap)
    }

    pub fn scaled_list_row_height(&self) -> f32 {
        self.scaled_list_row_height_for(LayoutSpec::LIST_ROW_HEIGHT)
    }

    pub fn scaled_list_row_stride(&self) -> f32 {
        self.scaled_list_row_stride_for(LayoutSpec::LIST_ROW_HEIGHT, LayoutSpec::LIST_ROW_GAP)
    }

    pub fn step_ui_scale(current: u16, delta: i16) -> u16 {
        let next = i32::from(current) + i32::from(delta);
        next.clamp(i32::from(Self::UI_SCALE_MIN), i32::from(Self::UI_SCALE_MAX)) as u16
    }

    /// Updates `ui_scale_percent` to `next_pct` (clamped to `[UI_SCALE_MIN, UI_SCALE_MAX]`)
    /// while proportionally rescaling any user-remembered window dimensions so changing global
    /// UI scale keeps manual resize adjustments proportional rather than pinning stale sizes.
    pub fn apply_ui_scale_percent(&mut self, next_pct: u16) {
        let old_pct = self.normalized_ui_scale_percent();
        let clamped_next = next_pct.clamp(Self::UI_SCALE_MIN, Self::UI_SCALE_MAX);
        self.portable.ui_scale_percent = clamped_next;
        if old_pct == clamped_next {
            return;
        }
        let ratio = f32::from(clamped_next) / f32::from(old_pct);
        if let Some(w) = self.window.remembered_slim_width
            && w.is_finite()
        {
            self.window.remembered_slim_width = Some(Self::clamp_slim_width(w * ratio));
        }
        if let Some(w) = self.window.remembered_dual_width
            && w.is_finite()
        {
            self.window.remembered_dual_width = Some(Self::clamp_dual_width(w * ratio));
        }
        if let Some(h) = self.window.remembered_window_height
            && h.is_finite()
        {
            self.window.remembered_window_height = Some(Self::clamp_window_height(h * ratio));
        }
    }
}
