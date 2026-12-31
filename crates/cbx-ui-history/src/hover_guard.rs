//! Causal pointer-displacement deadzone guard protecting programmatic list focus (such as
//! timeline jump) from passive row hover events fired under an unmoved cursor.

use std::time::{Duration, Instant};

/// Pointer travel distance (in logical points) required to release a post-timeline-jump
/// hover guard causally: a stationary pointer under a scrolled list never steals
/// `active_index`, while deliberate pointer movement unlocks immediately with zero delay.
pub(crate) const POINTER_DEADZONE_DISTANCE: f32 = 6.0;

/// Pointer travel distance (in logical points) required to release the history-list hover guard
/// after summon or keyboard navigation. Screen-space physical coordinates are scaled by the live
/// display scale factor so logical and physical thresholds are never conflated.
pub(crate) const HISTORY_LIST_DEADZONE_LOGICAL_PX: f32 = 2.0;

/// Fallback duration used strictly when neither global OS cursor coordinates nor in-window mouse
/// movement coordinates are available (for example under headless test runners or Wayland
/// compositors that withhold global cursor coordinates).
const POINTER_DEADZONE_FALLBACK_TTL: Duration = Duration::from_millis(650);

/// Causal pointer-displacement guard protecting programmatic list focus (such as summon,
/// keyboard navigation, or timeline jump) against spurious passive hover events delivered under
/// an unmoved cursor.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PointerDeadzoneGuard {
    armed_at: Option<Instant>,
    screen_anchor: Option<(i32, i32)>,
    window_anchor: Option<(f32, f32)>,
    threshold_logical_px: f32,
    display_scale: f32,
}

impl Default for PointerDeadzoneGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl PointerDeadzoneGuard {
    pub(crate) const fn new() -> Self {
        Self {
            armed_at: None,
            screen_anchor: None,
            window_anchor: None,
            threshold_logical_px: POINTER_DEADZONE_DISTANCE,
            display_scale: 1.0,
        }
    }

    pub(crate) fn is_armed(&self) -> bool {
        self.armed_at.is_some()
    }

    #[cfg(test)]
    pub(crate) fn active_threshold_logical_px(&self) -> f32 {
        self.threshold_logical_px
    }

    /// Arms the guard at `now` with the default 6 logical-px threshold at `1.0` scale (used by
    /// unit tests exercising timeline-jump policy without display scaling).
    #[cfg(test)]
    pub(crate) fn arm(&mut self, screen_cursor: Option<(i32, i32)>, now: Instant) {
        self.arm_with_threshold(screen_cursor, now, POINTER_DEADZONE_DISTANCE, 1.0);
    }

    /// Updates the live display scale factor used to convert `threshold_logical_px` into physical
    /// screen coordinates even when the guard is already armed (for example when moving the window
    /// across monitors with different DPI scaling).
    pub(crate) fn set_display_scale(&mut self, display_scale: f32) {
        self.display_scale = display_scale.max(0.5);
    }

    /// Arms the guard with an explicit logical-pixel threshold and display scale factor so
    /// in-window logical coordinates compare against `threshold_logical_px` and global OS
    /// physical screen coordinates compare against `threshold_logical_px * display_scale`.
    pub(crate) fn arm_with_threshold(
        &mut self,
        screen_cursor: Option<(i32, i32)>,
        now: Instant,
        threshold_logical_px: f32,
        display_scale: f32,
    ) {
        self.armed_at = Some(now);
        self.screen_anchor = screen_cursor;
        self.window_anchor = None;
        self.threshold_logical_px = threshold_logical_px.max(0.0);
        self.display_scale = display_scale.max(0.5);
    }

    /// Explicitly disarms the guard (for example on explicit pointer click selection).
    pub(crate) fn clear(&mut self) {
        self.armed_at = None;
        self.screen_anchor = None;
        self.window_anchor = None;
        self.threshold_logical_px = POINTER_DEADZONE_DISTANCE;
        self.display_scale = 1.0;
    }

    /// Observes an in-window logical mouse move event and unlocks immediately once pointer
    /// displacement reaches the armed logical-pixel threshold.
    pub(crate) fn observe_window_pointer(&mut self, pos: (f32, f32)) -> bool {
        if self.armed_at.is_none() {
            return false;
        }
        match self.window_anchor {
            None => {
                self.window_anchor = Some(pos);
                false
            }
            Some((ax, ay)) => {
                let dist = (pos.0 - ax).hypot(pos.1 - ay);
                if dist >= self.threshold_logical_px {
                    self.clear();
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Evaluates whether a passive row hover event at `now` should remain blocked, automatically
    /// unlocking as soon as global physical cursor displacement reaches the scaled threshold (or
    /// when no cursor coordinates exist and the fallback TTL elapses).
    pub(crate) fn check_and_update(
        &mut self,
        screen_cursor: Option<(i32, i32)>,
        now: Instant,
    ) -> bool {
        let Some(armed_at) = self.armed_at else {
            return false;
        };
        if let (Some((ax, ay)), Some((cx, cy))) = (self.screen_anchor, screen_cursor) {
            let physical_threshold = self.threshold_logical_px * self.display_scale;
            let dist = ((cx - ax) as f32).hypot((cy - ay) as f32);
            if dist >= physical_threshold {
                self.clear();
                return false;
            }
            return true;
        }
        if self.window_anchor.is_some() {
            return true;
        }
        if now.saturating_duration_since(armed_at) < POINTER_DEADZONE_FALLBACK_TTL {
            true
        } else {
            self.clear();
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counterexample_stationary_cursor_never_steals_timeline_jump_after_long_wait() {
        let t0 = Instant::now();
        let mut guard = PointerDeadzoneGuard::new();
        guard.arm(Some((400, 300)), t0);

        // Even 10 seconds later, an unmoved cursor (or sub-6px jitter) never steals focus.
        assert!(guard.check_and_update(Some((400, 300)), t0 + Duration::from_secs(10)));
        assert!(guard.check_and_update(Some((403, 304)), t0 + Duration::from_secs(10)));

        // Deliberate movement >= 6px unlocks immediately at t0 (0ms latency).
        assert!(!guard.check_and_update(Some((406, 300)), t0));
        // Once unlocked, subsequent stationary checks stay unlocked.
        assert!(!guard.check_and_update(Some((400, 300)), t0));
    }

    #[test]
    fn property_pointer_deadzone_guard_blocks_within_threshold_and_unlocks_beyond() {
        let t0 = Instant::now();
        for dx in -10_i32..=10 {
            for dy in -10_i32..=10 {
                let mut guard = PointerDeadzoneGuard::new();
                guard.arm(Some((500, 500)), t0);
                let dist = (dx as f32).hypot(dy as f32);
                let blocked = guard.check_and_update(Some((500 + dx, 500 + dy)), t0);
                assert_eq!(
                    blocked,
                    dist < POINTER_DEADZONE_DISTANCE,
                    "dx={dx}, dy={dy}, dist={dist}"
                );
            }
        }
    }

    #[test]
    fn counterexample_headless_fallback_deadzone_unlocks_when_no_cursor_coords_available() {
        let t0 = Instant::now();
        let mut guard = PointerDeadzoneGuard::new();
        guard.arm(None, t0);
        assert!(guard.check_and_update(None, t0));
        assert!(guard.check_and_update(None, t0 + Duration::from_millis(649)));
        assert!(!guard.check_and_update(None, t0 + Duration::from_millis(650)));

        // In-window mouse moves also unlock causally without waiting for fallback TTL.
        guard.arm(None, t0);
        assert!(!guard.observe_window_pointer((100.0, 100.0)));
        assert!(guard.check_and_update(None, t0 + Duration::from_secs(5)));
        assert!(guard.observe_window_pointer((107.0, 100.0)));
        assert!(!guard.check_and_update(None, t0));
    }

    #[test]
    fn history_list_deadzone_uses_2px_logical_and_scales_screen_coordinates() {
        let t0 = Instant::now();
        let mut guard = PointerDeadzoneGuard::new();

        // History list uses 2.0 logical px; at display scale 2.0, physical threshold is 4.0 px.
        guard.arm_with_threshold(Some((400, 300)), t0, HISTORY_LIST_DEADZONE_LOGICAL_PX, 2.0);
        assert_eq!(guard.active_threshold_logical_px(), 2.0);

        // 3 physical px (< 4px scaled threshold) stays blocked.
        assert!(guard.check_and_update(Some((403, 300)), t0));
        // 4 physical px (>= 4px scaled threshold) unlocks immediately.
        assert!(!guard.check_and_update(Some((404, 300)), t0));

        // Window logical coordinates compare strictly against 2.0 logical px regardless of scale.
        guard.arm_with_threshold(None, t0, HISTORY_LIST_DEADZONE_LOGICAL_PX, 2.0);
        assert!(!guard.observe_window_pointer((100.0, 100.0)));
        assert!(!guard.observe_window_pointer((101.9, 100.0)));
        assert!(guard.is_armed());
        assert!(guard.observe_window_pointer((102.0, 100.0)));
        assert!(!guard.is_armed());
    }

    #[test]
    fn updating_display_scale_on_armed_guard_rescales_physical_screen_threshold() {
        let t0 = Instant::now();
        let mut guard = PointerDeadzoneGuard::new();

        // Armed at 1.0x then moved onto a 2.0x Retina display before hover arrives.
        guard.arm_with_threshold(Some((400, 300)), t0, HISTORY_LIST_DEADZONE_LOGICAL_PX, 1.0);
        guard.set_display_scale(2.0);
        assert!(guard.check_and_update(Some((403, 300)), t0));
        assert!(!guard.check_and_update(Some((404, 300)), t0));

        // Timeline 6 logical-px threshold also obeys live display scale (12 physical px at 2.0x).
        guard.arm_with_threshold(Some((400, 300)), t0, POINTER_DEADZONE_DISTANCE, 2.0);
        assert!(guard.check_and_update(Some((411, 300)), t0));
        assert!(!guard.check_and_update(Some((412, 300)), t0));
    }
}
