//! Pure capability-driven desktop window shell policies, focus arbitration helpers,
//! and progressive standby memory reclamation schedules.

use std::time::Duration;

use cbx_model::PlatformCapabilities;

/// Grace period (milliseconds) before outside mouse clicks dismiss a freshly opened tray menu.
pub const TRAY_MENU_OUTSIDE_CLICK_GRACE_MS: u64 = 80;

/// Grace period (milliseconds) before focus-loss polling dismisses a freshly opened tray menu
/// while the OS settles foreground activation.
pub const TRAY_MENU_FOCUS_BLUR_GRACE_MS: u64 = 220;

/// Quiet standby duration (seconds) before light cache reclamation runs.
pub const IDLE_LIGHT_RECLAIM_SECS: u64 = 10;

/// Quiet standby duration (seconds) before deep GPU/window/SQLite reclamation runs.
pub const IDLE_DEEP_RECLAIM_SECS: u64 = 60;

/// Desktop-entry identity emitted on native Wayland so compositors match `clipboardx.desktop`
/// and user window rules before the main panel maps.
pub const MAIN_PANEL_WAYLAND_APP_ID: &str = "clipboardx";

/// Returns whether the hover preview popup uses a fixed maximum-size canvas with transparent
/// hit-test passthrough outside the card.
pub const fn uses_fixed_hover_popup_canvas_for(caps: &PlatformCapabilities) -> bool {
    caps.uses_fixed_hover_popup_canvas()
}

/// Resolves the logical visual canvas `(width, height)` for a hover preview popup card according
/// to [`PlatformCapabilities::hover_popup_strategy`].
pub fn hover_popup_canvas_size_for(
    caps: &PlatformCapabilities,
    card_w: f32,
    card_h: f32,
    fixed_w: f32,
    fixed_h: f32,
) -> (f32, f32) {
    if caps.uses_fixed_hover_popup_canvas() {
        (fixed_w.max(card_w), fixed_h.max(card_h))
    } else {
        (card_w.max(24.0), card_h.max(24.0))
    }
}

/// Maps [`PlatformCapabilities`] to its primary shortcut modifier display label (`"Cmd"` or `"Ctrl"`).
pub const fn primary_shortcut_modifier_label_for(caps: &PlatformCapabilities) -> &'static str {
    if caps.primary_modifier_is_command {
        "Cmd"
    } else {
        "Ctrl"
    }
}

/// Maps [`PlatformCapabilities`] to its hotkey meta/super key token (`"Cmd"` or `"Win"`).
pub const fn platform_meta_key_label_for(caps: &PlatformCapabilities) -> &'static str {
    if caps.primary_modifier_is_command {
        "Cmd"
    } else {
        "Win"
    }
}

/// Returns `true` when the main window handle should be captured immediately after desktop setup.
pub const fn should_remember_window_on_launch_for(caps: &PlatformCapabilities) -> bool {
    caps.remember_window_on_launch
}

/// Evaluates whether the floating panel should be treated as focused immediately after opening.
///
/// On sessions without strict OS foreground tracking where native visual rect introspection is
/// unavailable (such as Wayland), a freshly shown panel is trusted to avoid immediate auto-hide.
pub const fn is_panel_initially_focused_for(
    caps: &PlatformCapabilities,
    os_fg: bool,
    has_visual_rect: bool,
) -> bool {
    os_fg || (!caps.strict_os_foreground_focus && !has_visual_rect)
}

/// Decides whether a focus poll tick needs to query toolkit window activation state.
pub const fn needs_window_active_poll_for(
    caps: &PlatformCapabilities,
    hover_state_changed: bool,
    os_fg: bool,
) -> bool {
    !caps.strict_os_foreground_focus || hover_state_changed || !os_fg
}

/// Resolves whether the main floating workspace is considered focused across OS and toolkit signals.
///
/// Platforms with `strict_os_foreground_focus == true` rely strictly on OS foreground window state;
/// other sessions combine OS foreground state with toolkit main and hover-preview activation flags.
pub const fn resolve_panel_focus_for(
    caps: &PlatformCapabilities,
    os_fg: bool,
    main_active: bool,
    preview_active: bool,
) -> bool {
    if caps.strict_os_foreground_focus {
        os_fg
    } else {
        os_fg || main_active || preview_active
    }
}

/// Returns whether the focus arbiter should query toolkit hover-preview window activation state.
pub const fn should_poll_hover_preview_activation_for(caps: &PlatformCapabilities) -> bool {
    !caps.strict_os_foreground_focus
}

/// Resolves the `app_id` for the main ClipboardX panel based on the active compositor name,
/// targeting native Wayland while leaving X11 (`WM_CLASS`), Windows, and macOS untouched.
pub fn resolve_main_panel_app_id(compositor_name: &str) -> Option<String> {
    (compositor_name == "Wayland").then(|| MAIN_PANEL_WAYLAND_APP_ID.to_owned())
}

/// Returns `true` when borderless transparent GPUI windows must request `WindowDecorations::Client`
/// during initial `Window::new` construction to avoid Wayland `is_transparent()` bouncing
/// (`true -> false -> true`) and rebuilding Wgpu/Vulkan pipelines twice on every window open.
pub fn uses_wayland_initial_client_decorations(compositor_name: &str) -> bool {
    compositor_name == "Wayland"
}

/// Returns `true` when `window.request_decorations(WindowDecorations::Server)` should run inside
/// the `open_window` builder once `background_appearance` is already `Transparent`, keeping
/// `is_transparent()` continuously `true` (zero pipeline rebuilds) while preventing
/// `gpui-component`'s `WindowBorder` from adding a duplicate 20px Linux CSD inset.
pub fn should_restore_server_decorations_after_open(compositor_name: &str) -> bool {
    compositor_name == "Wayland"
}

/// Evaluates whether the custom tray context menu should close based on outside clicks and focus.
pub fn should_close_tray_menu(
    elapsed: Duration,
    strict_os_foreground_focus: bool,
    os_fg: bool,
    window_active: bool,
    mouse_just_pressed: bool,
    cursor_over_tray: Option<bool>,
) -> bool {
    if elapsed >= Duration::from_millis(TRAY_MENU_OUTSIDE_CLICK_GRACE_MS)
        && mouse_just_pressed
        && cursor_over_tray == Some(false)
    {
        return true;
    }
    if elapsed < Duration::from_millis(TRAY_MENU_FOCUS_BLUR_GRACE_MS) {
        return false;
    }
    if strict_os_foreground_focus {
        !os_fg || !window_active
    } else {
        !window_active
    }
}

/// Evaluates whether a focus-blur event should dismiss or collapse the main floating window.
pub const fn should_dismiss_on_blur(blur_exempt: bool, on_settings: bool) -> bool {
    !blur_exempt && !on_settings
}

/// Inputs deciding whether an unfocused full floating panel (`!now_focused`)
/// should keep open, arm/advance blur debounce, or hide immediately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnfocusedPanelDismissInput {
    pub blur_exempt: bool,
    pub on_settings: bool,
    pub in_open_blur_suppress_window: bool,
    pub last_window_focused: bool,
    pub blur_debounce_elapsed: bool,
    pub clicked_outside: bool,
    pub outside_click_grace_elapsed: bool,
}

/// Disposition returned by [`evaluate_unfocused_panel_dismiss`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnfocusedDismissDecision {
    /// Panel stays open and clears any blur-debounce timestamp (`blur_exempt` / `on_settings`).
    ExemptResetFocus,
    /// Panel stays open without clearing existing focus/debounce state.
    KeepOpen,
    /// Panel was previously focused and just lost focus; arm or continue the 120ms blur debounce.
    ArmOrWaitBlurDebounce,
    /// Panel must auto-hide into quiet standby immediately.
    DismissNow,
}

/// Evaluates whether an unfocused full panel should dismiss into hidden standby on blur or outside click.
///
/// Guarantees no deadlock sink state exists: even if an expanded history panel failed to acquire
/// OS foreground activation (`last_window_focused == false`, e.g. blocked by an OS foreground lock
/// during a screen-capture overlay), an explicit pointer click outside the panel and hover preview
/// dismisses it cleanly once the initial open grace window has elapsed.
pub const fn evaluate_unfocused_panel_dismiss(
    input: UnfocusedPanelDismissInput,
) -> UnfocusedDismissDecision {
    if !should_dismiss_on_blur(input.blur_exempt, input.on_settings) {
        return UnfocusedDismissDecision::ExemptResetFocus;
    }
    if input.in_open_blur_suppress_window {
        return UnfocusedDismissDecision::KeepOpen;
    }
    if input.last_window_focused {
        if input.clicked_outside || input.blur_debounce_elapsed {
            UnfocusedDismissDecision::DismissNow
        } else {
            UnfocusedDismissDecision::ArmOrWaitBlurDebounce
        }
    } else if input.clicked_outside && input.outside_click_grace_elapsed {
        UnfocusedDismissDecision::DismissNow
    } else {
        UnfocusedDismissDecision::KeepOpen
    }
}

/// Two-state OS focus ownership mode for the floating ClipboardX panel.
///
/// - [`PanelFocusMode::PassiveOverlay`]: Non-activating overlay mode where ClipboardX avoids
///   stealing OS foreground activation until explicitly promoted.
/// - [`PanelFocusMode::ActiveInput`]: Foreground input for settings and explicit text entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelFocusMode {
    PassiveOverlay,
    ActiveInput,
}

/// Resolves the initial [`PanelFocusMode`] when summoning or expanding the main window.
///
/// History can focus its search field locally while preserving the foreground paste target.
pub const fn initial_panel_focus_mode(opening_settings: bool) -> PanelFocusMode {
    if opening_settings {
        PanelFocusMode::ActiveInput
    } else {
        PanelFocusMode::PassiveOverlay
    }
}

/// Grace period (milliseconds) after opening a passive overlay before outside clicks dismiss it.
pub const PASSIVE_OVERLAY_OUTSIDE_CLICK_GRACE_MS: u64 = 160;

/// Grace period (milliseconds) after opening a passive overlay before external foreground target
/// switching (`Alt+Tab` to a different external window) dismisses it.
pub const PASSIVE_OVERLAY_ANCHOR_SWITCH_GRACE_MS: u64 = 260;

/// Inputs deciding whether a visible panel running in [`PanelFocusMode::PassiveOverlay`] should
/// dismiss into standby.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PassiveOverlayDismissInput {
    pub blur_exempt: bool,
    pub on_settings: bool,
    pub in_open_blur_suppress_window: bool,
    pub clicked_outside: bool,
    pub outside_click_grace_elapsed: bool,
    pub has_anchor_target: bool,
    pub anchor_still_foreground: bool,
    pub anchor_switch_grace_elapsed: bool,
}

/// Evaluates whether a panel in [`PanelFocusMode::PassiveOverlay`] should dismiss immediately.
pub const fn should_dismiss_passive_overlay(input: PassiveOverlayDismissInput) -> bool {
    if !should_dismiss_on_blur(input.blur_exempt, input.on_settings) {
        return false;
    }
    if input.in_open_blur_suppress_window {
        return false;
    }
    if input.clicked_outside && input.outside_click_grace_elapsed {
        return true;
    }
    // Hotkey/mouse-summoned passive overlays dismiss cleanly if the user switches to a different
    // external foreground window (e.g. via Alt+Tab or closing the target popup).
    if input.has_anchor_target
        && input.anchor_switch_grace_elapsed
        && !input.anchor_still_foreground
    {
        return true;
    }
    false
}

/// Decides whether the visible main window should remain in the OS floating-topmost layer
/// (`NSFloatingWindowLevel` / `HWND_TOPMOST`).
///
/// - Yields topmost status (`false`) while a native OS modal confirm/file dialog is active so the
///   modal dialog is never occluded behind the panel.
/// - While viewing Settings (`on_settings == true`), uses normal window level unless the user
///   explicitly pinned the window, allowing external reference apps (such as browsers) to rise
///   above Settings freely.
/// - While viewing the transient History quick-paste panel (`on_settings == false`), stays topmost
///   (`true`), preventing overlapping foreground or pinned external windows from occluding
///   hotkey-summoned panels.
pub const fn resolve_visible_panel_topmost(
    on_settings: bool,
    has_modal_dialog: bool,
    window_pinned: bool,
) -> bool {
    if has_modal_dialog {
        return false;
    }
    if on_settings {
        return window_pinned;
    }
    true
}

/// Evaluates whether a blur-exempt panel (such as a temporarily pinned window or active inline
/// editor) running in [`PanelFocusMode::PassiveOverlay`] must release passive keyboard hook
/// interception once the user clicks into or switches to an external application window, keeping
/// the panel visibly open while returning unrestricted typing to the external app.
pub const fn should_release_passive_overlay_key_on_external_activity(
    input: PassiveOverlayDismissInput,
) -> bool {
    if !input.blur_exempt || input.on_settings || input.in_open_blur_suppress_window {
        return false;
    }
    if input.clicked_outside && input.outside_click_grace_elapsed {
        return true;
    }
    input.has_anchor_target && input.anchor_switch_grace_elapsed && !input.anchor_still_foreground
}

/// Grace period (milliseconds) suppressing transient blur-dismissal ticks while asynchronous OS
/// foreground activation settles after promoting from [`PanelFocusMode::PassiveOverlay`] to
/// [`PanelFocusMode::ActiveInput`].
pub const ACTIVE_INPUT_PROMOTION_BLUR_SUPPRESS_MS: u64 = 260;

/// Inputs deciding whether a periodic focus-poll tick should close transient popovers inside an
/// expanded floating panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransientPopoverPollInput {
    pub focus_mode: PanelFocusMode,
    pub passive_hook_supported: bool,
    pub now_focused: bool,
    pub last_window_focused: bool,
    pub in_open_blur_suppress_window: bool,
    pub clicked_outside: bool,
    pub has_anchor_target: bool,
    pub anchor_still_foreground: bool,
    pub anchor_switch_grace_elapsed: bool,
}

/// Evaluates whether a periodic focus-poll tick must dismiss transient popovers.
///
/// In [`PanelFocusMode::PassiveOverlay`], `now_focused == false` is the expected non-activating
/// steady state rather than a focus-loss event, so popovers and dual-pane batch controls must
/// remain open until an explicit outside pointer press or external foreground window switch occurs.
pub const fn should_dismiss_transient_popovers_on_poll(input: TransientPopoverPollInput) -> bool {
    if input.clicked_outside {
        return true;
    }
    if input.now_focused || input.in_open_blur_suppress_window {
        return false;
    }
    if matches!(input.focus_mode, PanelFocusMode::PassiveOverlay) && input.passive_hook_supported {
        return input.has_anchor_target
            && input.anchor_switch_grace_elapsed
            && !input.anchor_still_foreground;
    }
    input.last_window_focused
}

/// Trigger source requesting keyboard focus transfer inside the history panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SearchFocusTrigger {
    /// User explicitly left-clicked inside the search input bar.
    ExplicitPointerClick,
    /// User explicitly pressed `Ctrl+F` (or `Cmd+F` on macOS).
    ExplicitShortcut,
    /// Panel initialized, summoned via global hotkey, or returned from Settings.
    PanelSummonOrRestore,
    /// Global summon hotkey was physically released.
    HotkeyPhysicalRelease,
    /// An inline dialog, modal overlay, or editor surface was closed.
    SubmodalDismissed,
}

impl SearchFocusTrigger {
    /// Only explicit input may take foreground ownership and end hold-to-peek.
    pub const fn promotes_to_active_input(self) -> bool {
        matches!(self, Self::ExplicitPointerClick | Self::ExplicitShortcut)
    }
}

/// Decides whether the search text input is allowed to claim keyboard focus for `trigger`.
///
/// Summoning/restoring the panel, releasing the summon hotkey hold guard, clicking the search
/// bar, or pressing `Ctrl/Cmd+F` all transfer focus to the search input (gated by the hotkey-hold
/// arbiter so trigger-key auto-repeat never leaks into the query). Dismissing an inline submodal
/// returns focus to the panel root so item shortcuts (`Space`/`Delete`/`Ctrl+C`) stay responsive
/// even when a search query is already present.
pub const fn should_focus_search_input(
    trigger: SearchFocusTrigger,
    arbiter_allows_focus: bool,
) -> bool {
    arbiter_allows_focus
        && matches!(
            trigger,
            SearchFocusTrigger::ExplicitPointerClick
                | SearchFocusTrigger::ExplicitShortcut
                | SearchFocusTrigger::PanelSummonOrRestore
                | SearchFocusTrigger::HotkeyPhysicalRelease
        )
}

/// Gates hover-driven row selection behind actual pointer motion (`>= 2px`) so a stationary
/// cursor resting over the list during panel summon, search refresh, or keyboard scrolling
/// never hijacks `active_index`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PointerHoverGate {
    armed: bool,
    suppress_origin: Option<(f32, f32)>,
    last_pointer: Option<(f32, f32)>,
}

impl PointerHoverGate {
    /// Minimum logical pointer travel squared (`2.0px^2`) required to re-arm hover selection.
    const REARM_DISTANCE_SQ: f32 = 4.0;

    /// Creates a disarmed hover gate for a freshly opened or summoned panel.
    pub const fn new_disarmed() -> Self {
        Self {
            armed: false,
            suppress_origin: None,
            last_pointer: None,
        }
    }

    /// Returns whether pointer hover events may currently update row selection.
    pub const fn is_armed(&self) -> bool {
        self.armed
    }

    /// Disarms hover selection anchored at the last observed pointer coordinate (e.g. when
    /// keyboard navigation scrolls rows beneath a stationary cursor).
    pub fn disarm_from_last_pointer(&mut self) {
        self.armed = false;
        self.suppress_origin = self.last_pointer;
    }

    /// Resets the hover gate for a fresh window summon or hide so synthesized entry moves at the
    /// cursor's resting screen location do not immediately hijack selection.
    pub fn reset_for_summon(&mut self) {
        self.armed = false;
        self.suppress_origin = None;
        self.last_pointer = None;
    }

    /// Records a pointer move in logical window coordinates and returns whether hover selection
    /// is now armed.
    pub fn on_pointer_move(&mut self, x: f32, y: f32) -> bool {
        self.last_pointer = Some((x, y));
        if self.armed {
            return true;
        }
        match self.suppress_origin {
            Some((ox, oy)) => {
                let dx = x - ox;
                let dy = y - oy;
                if dx * dx + dy * dy >= Self::REARM_DISTANCE_SQ {
                    self.armed = true;
                    self.suppress_origin = None;
                }
            }
            None => {
                self.suppress_origin = Some((x, y));
            }
        }
        self.armed
    }
}

/// Progressive memory reclamation tiers while resting quietly in hidden tray standby.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum IdleReclaimTier {
    /// Active panel or quiet standby for less than [`IDLE_LIGHT_RECLAIM_SECS`].
    #[default]
    Active,
    /// Quiet for at least [`IDLE_LIGHT_RECLAIM_SECS`]: lazy settings view, parsed preview cache,
    /// and editor buffers cleared.
    LightReclaimed,
    /// Quiet for at least [`IDLE_DEEP_RECLAIM_SECS`]: hidden hover preview window destroyed,
    /// GPU thumbnail textures dropped, SQLite caches shrunk, and OS working set trimmed.
    DeepReclaimed,
}

/// Evaluates whether a quiet standby duration crosses into the next memory reclamation tier.
pub fn next_idle_reclaim_tier(
    current: IdleReclaimTier,
    idle_elapsed: Duration,
) -> Option<IdleReclaimTier> {
    match current {
        IdleReclaimTier::Active if idle_elapsed >= Duration::from_secs(IDLE_LIGHT_RECLAIM_SECS) => {
            Some(IdleReclaimTier::LightReclaimed)
        }
        IdleReclaimTier::LightReclaimed
            if idle_elapsed >= Duration::from_secs(IDLE_DEEP_RECLAIM_SECS) =>
        {
            Some(IdleReclaimTier::DeepReclaimed)
        }
        _ => None,
    }
}

/// Adaptive event-pump interval policy that runs at 60Hz during active pointer/hotkey gestures
/// and backs off progressively in quiet capsule/tray standby to eliminate idle CPU wakeups.
pub fn compute_standby_poll_interval(
    active_gesture: bool,
    quiet_standby: bool,
    tier: IdleReclaimTier,
) -> Duration {
    if active_gesture {
        Duration::from_millis(16)
    } else if !quiet_standby {
        Duration::from_millis(32)
    } else {
        match tier {
            IdleReclaimTier::Active => Duration::from_millis(120),
            IdleReclaimTier::LightReclaimed => Duration::from_millis(240),
            IdleReclaimTier::DeepReclaimed => Duration::from_millis(360),
        }
    }
}

#[cfg(test)]
mod tests {
    use cbx_model::ClipboardWatchMode;

    use super::*;

    #[test]
    fn shortcut_labels_and_launch_policies_follow_semantic_capabilities() {
        let win = PlatformCapabilities::windows_desktop();
        let mac = PlatformCapabilities::macos_cocoa(true);
        let linux_x11 = PlatformCapabilities::linux_x11();
        let linux_wayland =
            PlatformCapabilities::linux_wayland(false, ClipboardWatchMode::Unavailable);

        assert_eq!(primary_shortcut_modifier_label_for(&mac), "Cmd");
        assert_eq!(primary_shortcut_modifier_label_for(&win), "Ctrl");
        assert_eq!(primary_shortcut_modifier_label_for(&linux_x11), "Ctrl");
        assert_eq!(primary_shortcut_modifier_label_for(&linux_wayland), "Ctrl");

        assert_eq!(platform_meta_key_label_for(&mac), "Cmd");
        assert_eq!(platform_meta_key_label_for(&win), "Win");
        assert_eq!(platform_meta_key_label_for(&linux_x11), "Win");

        assert!(should_remember_window_on_launch_for(&mac));
        assert!(!should_remember_window_on_launch_for(&win));
        assert!(!should_remember_window_on_launch_for(&linux_x11));

        assert!(uses_fixed_hover_popup_canvas_for(&win));
        assert!(!uses_fixed_hover_popup_canvas_for(&mac));
        assert!(!uses_fixed_hover_popup_canvas_for(&linux_x11));
        assert!(!uses_fixed_hover_popup_canvas_for(&linux_wayland));

        assert_eq!(
            hover_popup_canvas_size_for(&win, 260.0, 146.0, 340.0, 560.0),
            (340.0, 560.0)
        );
        assert_eq!(
            hover_popup_canvas_size_for(&mac, 260.0, 146.0, 340.0, 560.0),
            (260.0, 146.0)
        );
        assert_eq!(
            hover_popup_canvas_size_for(&linux_x11, 260.0, 146.0, 340.0, 560.0),
            (260.0, 146.0)
        );
    }

    #[test]
    fn focus_policies_follow_strict_os_foreground_focus_capability() {
        let strict = PlatformCapabilities::windows_desktop();
        let merged_mac = PlatformCapabilities::macos_cocoa(true);
        let merged_linux = PlatformCapabilities::linux_x11();

        assert!(!is_panel_initially_focused_for(&strict, false, false));
        assert!(is_panel_initially_focused_for(&merged_linux, false, false));
        assert!(!is_panel_initially_focused_for(&merged_linux, false, true));

        assert!(!needs_window_active_poll_for(&strict, false, true));
        assert!(needs_window_active_poll_for(&strict, false, false));
        assert!(needs_window_active_poll_for(&merged_mac, false, true));

        assert!(!resolve_panel_focus_for(&strict, false, true, true));
        assert!(resolve_panel_focus_for(&strict, true, false, false));
        assert!(resolve_panel_focus_for(&merged_linux, false, true, false));
        assert!(resolve_panel_focus_for(&merged_mac, false, false, true));

        assert!(!should_poll_hover_preview_activation_for(&strict));
        assert!(should_poll_hover_preview_activation_for(&merged_mac));
        assert!(should_poll_hover_preview_activation_for(&merged_linux));
    }

    #[test]
    fn custom_capability_toggles_drive_policy_independently_of_os_family() {
        let mut synthetic = PlatformCapabilities::linux_x11();
        synthetic.strict_os_foreground_focus = true;
        synthetic.primary_modifier_is_command = true;
        synthetic.remember_window_on_launch = true;

        assert_eq!(primary_shortcut_modifier_label_for(&synthetic), "Cmd");
        assert_eq!(platform_meta_key_label_for(&synthetic), "Cmd");
        assert!(should_remember_window_on_launch_for(&synthetic));
        assert!(!resolve_panel_focus_for(&synthetic, false, true, true));
        assert!(!should_poll_hover_preview_activation_for(&synthetic));
    }

    #[test]
    fn main_panel_app_id_only_targets_native_wayland_compositor() {
        assert_eq!(
            resolve_main_panel_app_id("Wayland"),
            Some("clipboardx".to_owned())
        );
        assert_eq!(resolve_main_panel_app_id("X11"), None);
        assert_eq!(resolve_main_panel_app_id("headless"), None);
        assert_eq!(resolve_main_panel_app_id(""), None);
    }

    #[test]
    fn borderless_wayland_decoration_policy_scopes_strictly_to_native_wayland() {
        assert!(uses_wayland_initial_client_decorations("Wayland"));
        assert!(should_restore_server_decorations_after_open("Wayland"));

        for other in ["X11", "headless", "", "Windows", "macOS"] {
            assert!(!uses_wayland_initial_client_decorations(other));
            assert!(!should_restore_server_decorations_after_open(other));
        }
    }

    #[test]
    fn blur_dismiss_respects_settings_and_exemption_guards() {
        assert!(should_dismiss_on_blur(false, false));
        assert!(!should_dismiss_on_blur(true, false));
        assert!(!should_dismiss_on_blur(false, true));
        assert!(!should_dismiss_on_blur(true, true));
    }

    #[test]
    fn tiered_idle_reclamation_transitions_at_10s_and_60s() {
        assert_eq!(
            next_idle_reclaim_tier(IdleReclaimTier::Active, Duration::from_secs(9)),
            None
        );
        assert_eq!(
            next_idle_reclaim_tier(IdleReclaimTier::Active, Duration::from_secs(10)),
            Some(IdleReclaimTier::LightReclaimed)
        );
        assert_eq!(
            next_idle_reclaim_tier(IdleReclaimTier::LightReclaimed, Duration::from_secs(59)),
            None
        );
        assert_eq!(
            next_idle_reclaim_tier(IdleReclaimTier::LightReclaimed, Duration::from_secs(60)),
            Some(IdleReclaimTier::DeepReclaimed)
        );
        assert_eq!(
            next_idle_reclaim_tier(IdleReclaimTier::DeepReclaimed, Duration::from_secs(600)),
            None
        );
    }

    #[test]
    fn standby_poll_interval_backs_off_progressively_while_idle() {
        assert_eq!(
            compute_standby_poll_interval(true, false, IdleReclaimTier::Active),
            Duration::from_millis(16)
        );
        assert_eq!(
            compute_standby_poll_interval(false, false, IdleReclaimTier::Active),
            Duration::from_millis(32)
        );
        assert_eq!(
            compute_standby_poll_interval(false, true, IdleReclaimTier::Active),
            Duration::from_millis(120)
        );
        assert_eq!(
            compute_standby_poll_interval(false, true, IdleReclaimTier::LightReclaimed),
            Duration::from_millis(240)
        );
        assert_eq!(
            compute_standby_poll_interval(false, true, IdleReclaimTier::DeepReclaimed),
            Duration::from_millis(360)
        );
    }

    #[test]
    fn tray_menu_closes_on_outside_click_and_strict_os_foreground_loss() {
        let early = Duration::from_millis(40);
        let after_click_grace = Duration::from_millis(100);
        let after_blur_grace = Duration::from_millis(260);

        assert!(!should_close_tray_menu(
            early,
            true,
            false,
            false,
            true,
            Some(false),
        ));
        assert!(should_close_tray_menu(
            after_click_grace,
            true,
            true,
            true,
            true,
            Some(false),
        ));
        assert!(!should_close_tray_menu(
            after_click_grace,
            true,
            true,
            true,
            true,
            Some(true),
        ));
        assert!(should_close_tray_menu(
            after_blur_grace,
            true,
            false,
            true,
            false,
            None,
        ));
        assert!(!should_close_tray_menu(
            after_blur_grace,
            true,
            true,
            true,
            false,
            None,
        ));
        assert!(!should_close_tray_menu(
            after_blur_grace,
            false,
            false,
            true,
            false,
            None,
        ));
        assert!(should_close_tray_menu(
            after_blur_grace,
            false,
            false,
            false,
            false,
            None,
        ));
    }

    #[test]
    fn search_focus_allows_summon_hotkey_release_and_explicit_triggers_while_gating_submodal_and_hold()
     {
        for focus_trigger in [
            SearchFocusTrigger::ExplicitPointerClick,
            SearchFocusTrigger::ExplicitShortcut,
            SearchFocusTrigger::PanelSummonOrRestore,
            SearchFocusTrigger::HotkeyPhysicalRelease,
        ] {
            assert!(
                should_focus_search_input(focus_trigger, true),
                "trigger {focus_trigger:?} must focus search input when arbiter permits"
            );
            assert!(
                !should_focus_search_input(focus_trigger, false),
                "trigger {focus_trigger:?} must stay blocked while hotkey hold guard is active"
            );
        }

        assert!(!should_focus_search_input(
            SearchFocusTrigger::SubmodalDismissed,
            true
        ));
        assert!(!should_focus_search_input(
            SearchFocusTrigger::SubmodalDismissed,
            false
        ));
    }

    #[test]
    fn property_search_focus_gate_invariants() {
        let triggers = [
            SearchFocusTrigger::ExplicitPointerClick,
            SearchFocusTrigger::ExplicitShortcut,
            SearchFocusTrigger::PanelSummonOrRestore,
            SearchFocusTrigger::HotkeyPhysicalRelease,
            SearchFocusTrigger::SubmodalDismissed,
        ];
        for trigger in triggers {
            assert_eq!(
                trigger.promotes_to_active_input(),
                matches!(
                    trigger,
                    SearchFocusTrigger::ExplicitPointerClick | SearchFocusTrigger::ExplicitShortcut
                )
            );
            for arbiter_ok in [false, true] {
                let got = should_focus_search_input(trigger, arbiter_ok);
                let expects_search = matches!(
                    trigger,
                    SearchFocusTrigger::ExplicitPointerClick
                        | SearchFocusTrigger::ExplicitShortcut
                        | SearchFocusTrigger::PanelSummonOrRestore
                        | SearchFocusTrigger::HotkeyPhysicalRelease
                );
                assert_eq!(got, arbiter_ok && expects_search);
            }
        }
    }

    #[test]
    fn pointer_hover_gate_blocks_stationary_cursor_and_rearms_after_real_motion() {
        let mut gate = PointerHoverGate::new_disarmed();
        assert!(!gate.is_armed());

        // Synthesized stationary pointer events on summon do not arm hover selection.
        assert!(!gate.on_pointer_move(120.0, 240.0));
        assert!(!gate.on_pointer_move(120.5, 240.5));
        assert!(!gate.is_armed());

        // Moving >= 2px re-arms hover selection immediately.
        assert!(gate.on_pointer_move(120.0, 243.0));
        assert!(gate.is_armed());

        // Keyboard navigation disarms at the last known cursor position so scrolling under a
        // stationary cursor cannot hijack selection, while one real move re-arms it.
        gate.disarm_from_last_pointer();
        assert!(!gate.is_armed());
        assert!(!gate.on_pointer_move(120.0, 243.0));
        assert!(gate.on_pointer_move(124.0, 243.0));

        // Fresh summon clears prior pointer memory so an initial synthetic move cannot re-arm.
        gate.reset_for_summon();
        assert!(!gate.is_armed());
        assert!(!gate.on_pointer_move(124.0, 243.0));
        assert!(!gate.on_pointer_move(124.0, 244.0));
        assert!(gate.on_pointer_move(124.0, 247.0));
    }

    #[test]
    fn counterexample_orphaned_unfocused_full_panel_after_screen_capture_still_dismisses_on_outside_click()
     {
        let orphaned_idle = UnfocusedPanelDismissInput {
            blur_exempt: false,
            on_settings: false,
            in_open_blur_suppress_window: false,
            last_window_focused: false,
            blur_debounce_elapsed: false,
            clicked_outside: false,
            outside_click_grace_elapsed: true,
        };
        assert_eq!(
            evaluate_unfocused_panel_dismiss(orphaned_idle),
            UnfocusedDismissDecision::KeepOpen
        );

        let clicked_elsewhere = UnfocusedPanelDismissInput {
            clicked_outside: true,
            ..orphaned_idle
        };
        assert_eq!(
            evaluate_unfocused_panel_dismiss(clicked_elsewhere),
            UnfocusedDismissDecision::DismissNow,
            "clicking outside an unfocused non-exempt full panel must always dismiss it to hidden standby"
        );
    }

    #[test]
    fn property_unfocused_panel_dismiss_has_zero_outside_click_deadlock_states() {
        for mask in 0u32..128 {
            let input = UnfocusedPanelDismissInput {
                blur_exempt: (mask & 1) != 0,
                on_settings: (mask & 2) != 0,
                in_open_blur_suppress_window: (mask & 4) != 0,
                last_window_focused: (mask & 8) != 0,
                blur_debounce_elapsed: (mask & 16) != 0,
                clicked_outside: (mask & 32) != 0,
                outside_click_grace_elapsed: (mask & 64) != 0,
            };
            let decision = evaluate_unfocused_panel_dismiss(input);

            if input.blur_exempt || input.on_settings {
                assert_eq!(decision, UnfocusedDismissDecision::ExemptResetFocus);
                continue;
            }
            if input.in_open_blur_suppress_window {
                assert_eq!(decision, UnfocusedDismissDecision::KeepOpen);
                continue;
            }

            if input.clicked_outside && input.outside_click_grace_elapsed {
                assert_eq!(
                    decision,
                    UnfocusedDismissDecision::DismissNow,
                    "deadlock detected for outside click state {input:?}"
                );
            }
        }
    }

    #[test]
    fn history_summon_preserves_external_popup_until_explicit_input() {
        assert_eq!(
            initial_panel_focus_mode(false),
            PanelFocusMode::PassiveOverlay
        );
        assert_eq!(initial_panel_focus_mode(true), PanelFocusMode::ActiveInput);

        let steady = PassiveOverlayDismissInput {
            blur_exempt: false,
            on_settings: false,
            in_open_blur_suppress_window: false,
            clicked_outside: false,
            outside_click_grace_elapsed: true,
            has_anchor_target: true,
            anchor_still_foreground: true,
            anchor_switch_grace_elapsed: true,
        };
        assert!(!should_dismiss_passive_overlay(steady));

        assert!(should_dismiss_passive_overlay(PassiveOverlayDismissInput {
            clicked_outside: true,
            ..steady
        }));
        assert!(should_dismiss_passive_overlay(PassiveOverlayDismissInput {
            anchor_still_foreground: false,
            ..steady
        }));
    }

    #[test]
    fn property_passive_overlay_dismiss_never_deadlocks_and_honors_exemptions() {
        for mask in 0u32..256 {
            let input = PassiveOverlayDismissInput {
                blur_exempt: (mask & 1) != 0,
                on_settings: (mask & 2) != 0,
                in_open_blur_suppress_window: (mask & 4) != 0,
                clicked_outside: (mask & 8) != 0,
                outside_click_grace_elapsed: (mask & 16) != 0,
                has_anchor_target: (mask & 32) != 0,
                anchor_still_foreground: (mask & 64) != 0,
                anchor_switch_grace_elapsed: (mask & 128) != 0,
            };
            let dismiss = should_dismiss_passive_overlay(input);

            if input.blur_exempt || input.on_settings || input.in_open_blur_suppress_window {
                assert!(
                    !dismiss,
                    "exempt or suppressed state must never dismiss: {input:?}"
                );
                continue;
            }
            if input.clicked_outside && input.outside_click_grace_elapsed {
                assert!(
                    dismiss,
                    "outside click past grace must always dismiss passive overlay: {input:?}"
                );
            }
        }
    }

    #[test]
    fn counterexample_pinned_passive_overlay_stays_open_but_releases_key_hook_on_external_activity()
    {
        let pinned_steady = PassiveOverlayDismissInput {
            blur_exempt: true,
            on_settings: false,
            in_open_blur_suppress_window: false,
            clicked_outside: false,
            outside_click_grace_elapsed: true,
            has_anchor_target: true,
            anchor_still_foreground: true,
            anchor_switch_grace_elapsed: true,
        };
        assert!(!should_dismiss_passive_overlay(pinned_steady));
        assert!(!should_release_passive_overlay_key_on_external_activity(
            pinned_steady
        ));

        let outside_click = PassiveOverlayDismissInput {
            clicked_outside: true,
            ..pinned_steady
        };
        assert!(!should_dismiss_passive_overlay(outside_click));
        assert!(should_release_passive_overlay_key_on_external_activity(
            outside_click
        ));

        let external_window_switch = PassiveOverlayDismissInput {
            anchor_still_foreground: false,
            ..pinned_steady
        };
        assert!(!should_dismiss_passive_overlay(external_window_switch));
        assert!(should_release_passive_overlay_key_on_external_activity(
            external_window_switch
        ));
    }

    #[test]
    fn counterexample_auto_hide_history_panel_stays_topmost_while_visible_and_yields_to_modal_or_settings()
     {
        assert!(resolve_visible_panel_topmost(false, false, false));

        assert!(!resolve_visible_panel_topmost(true, false, false));
        assert!(resolve_visible_panel_topmost(true, false, true));

        assert!(!resolve_visible_panel_topmost(false, true, true));
        assert!(!resolve_visible_panel_topmost(true, true, true));
    }

    #[test]
    fn property_visible_panel_topmost_invariants() {
        for mask in 0u8..8 {
            let on_settings = (mask & 1) != 0;
            let has_modal = (mask & 2) != 0;
            let pinned = (mask & 4) != 0;
            let topmost = resolve_visible_panel_topmost(on_settings, has_modal, pinned);

            if has_modal {
                assert!(!topmost, "modal dialog must always clear topmost");
            } else if !on_settings {
                assert!(
                    topmost,
                    "visible history surface without modal must always stay topmost"
                );
            } else {
                assert_eq!(topmost, pinned);
            }
        }
    }

    #[test]
    fn counterexample_passive_overlay_unfocused_tick_preserves_batch_mode_and_popovers() {
        let passive_steady = TransientPopoverPollInput {
            focus_mode: PanelFocusMode::PassiveOverlay,
            passive_hook_supported: true,
            now_focused: false,
            last_window_focused: false,
            in_open_blur_suppress_window: false,
            clicked_outside: false,
            has_anchor_target: true,
            anchor_still_foreground: true,
            anchor_switch_grace_elapsed: true,
        };
        assert!(!should_dismiss_transient_popovers_on_poll(passive_steady));

        assert!(should_dismiss_transient_popovers_on_poll(
            TransientPopoverPollInput {
                clicked_outside: true,
                ..passive_steady
            }
        ));

        assert!(should_dismiss_transient_popovers_on_poll(
            TransientPopoverPollInput {
                anchor_still_foreground: false,
                ..passive_steady
            }
        ));

        assert!(!should_dismiss_transient_popovers_on_poll(
            TransientPopoverPollInput {
                focus_mode: PanelFocusMode::ActiveInput,
                last_window_focused: true,
                in_open_blur_suppress_window: true,
                ..passive_steady
            }
        ));
    }

    #[test]
    fn property_transient_popover_poll_dismissal_invariants() {
        for mask in 0u16..(1u16 << 9) {
            let input = TransientPopoverPollInput {
                focus_mode: if (mask & (1 << 0)) != 0 {
                    PanelFocusMode::ActiveInput
                } else {
                    PanelFocusMode::PassiveOverlay
                },
                passive_hook_supported: (mask & (1 << 1)) != 0,
                now_focused: (mask & (1 << 2)) != 0,
                last_window_focused: (mask & (1 << 3)) != 0,
                in_open_blur_suppress_window: (mask & (1 << 4)) != 0,
                clicked_outside: (mask & (1 << 5)) != 0,
                has_anchor_target: (mask & (1 << 6)) != 0,
                anchor_still_foreground: (mask & (1 << 7)) != 0,
                anchor_switch_grace_elapsed: (mask & (1 << 8)) != 0,
            };
            let dismiss = should_dismiss_transient_popovers_on_poll(input);

            if input.clicked_outside {
                assert!(dismiss);
                continue;
            }
            if input.now_focused || input.in_open_blur_suppress_window {
                assert!(!dismiss);
                continue;
            }
            if matches!(input.focus_mode, PanelFocusMode::PassiveOverlay)
                && input.passive_hook_supported
            {
                let expected = input.has_anchor_target
                    && input.anchor_switch_grace_elapsed
                    && !input.anchor_still_foreground;
                assert_eq!(dismiss, expected);
            } else {
                assert_eq!(dismiss, input.last_window_focused);
            }
        }
    }
}
