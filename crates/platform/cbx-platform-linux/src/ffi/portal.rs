//! XDG Desktop Portal `GlobalShortcuts` D-Bus session helpers and shared portal request utilities.

use cbx_domain::HotkeyEventKind;
use cbx_platform_shared::{
    CanonicalKey, HotkeyRegistrationReport, is_reserved_system_hotkey, parse_hotkey_spec,
};

pub use super::portal_desktop::{
    PORTAL_APP_ID, PORTAL_HOST_REGISTRY_IFACE, PORTAL_REGISTER_RETRY_DELAYS_AFTER_WRITE,
    PORTAL_REGISTER_RETRY_DELAYS_EXISTING, PortalRegisterOutcome,
    desktop_entry_search_paths_from_env, ensure_portal_desktop_entry_in,
    format_desktop_entry_exec_arg, is_portal_registry_already_registered,
    is_retryable_portal_registry_error, is_valid_portal_app_id, portal_registry_retry_delays,
    render_portal_desktop_entry, resolve_user_desktop_entry_path_from_env,
    run_portal_register_with_retry, should_retry_portal_session_once,
};
pub use super::portal_remote_desktop::{
    default_portal_restore_token_path, is_private_portal_token_mode, read_portal_restore_token_at,
    resolve_portal_restore_token_path_from_env, write_portal_restore_token_at,
};

pub const PORTAL_SHORTCUT_ID_TOGGLE: &str = "toggle_panel";
pub const PORTAL_SHORTCUT_ID_COMPACT: &str = "toggle_compact";
pub const PORTAL_SHORTCUT_ID_PAUSE: &str = "toggle_pause";
pub const PORTAL_SHORTCUT_ID_QUEUE: &str = "clipboardx-queue-advance";

/// Sanitizes a D-Bus unique connection name (e.g. `":1.142"`) into the XDG Portal sender token
/// format (`"1_142"`).
pub fn sanitize_dbus_sender_token(unique_name: &str) -> String {
    unique_name
        .trim_start_matches(':')
        .chars()
        .map(|ch| if ch == '.' { '_' } else { ch })
        .collect()
}

/// Converts a ClipboardX shortcut specification (e.g. `"Alt+V"`, `"Ctrl+\\"`, `"Win+Shift+V"`,
/// `"F8"`) into an XDG Desktop Portal `GlobalShortcuts` `preferred_trigger` string (e.g.
/// `"ALT+v"`, `"CTRL+backslash"`, `"LOGO+SHIFT+v"`, `"F8"`).
///
/// Matches the cross-platform hotkey policy: requires at least one modifier unless the key is a
/// standalone function key (`F1..=F12`), and always rejects reserved system shortcuts.
pub fn to_xdg_portal_preferred_trigger(spec: &str) -> Option<String> {
    if is_reserved_system_hotkey(spec) {
        return None;
    }
    let parsed = parse_hotkey_spec(spec)?;
    let key_sym = portal_keysym_name(parsed.key)?;
    let mut parts = Vec::with_capacity(5);
    if parsed.modifiers.meta {
        parts.push("LOGO");
    }
    if parsed.modifiers.ctrl {
        parts.push("CTRL");
    }
    if parsed.modifiers.alt {
        parts.push("ALT");
    }
    if parsed.modifiers.shift {
        parts.push("SHIFT");
    }
    let is_fkey =
        key_sym.starts_with('F') && key_sym.as_bytes().get(1).is_some_and(u8::is_ascii_digit);
    if parts.is_empty() && !is_fkey {
        return None;
    }
    parts.push(key_sym);
    Some(parts.join("+"))
}

const fn portal_keysym_name(key: CanonicalKey) -> Option<&'static str> {
    match key {
        CanonicalKey::KeyA => Some("a"),
        CanonicalKey::KeyB => Some("b"),
        CanonicalKey::KeyC => Some("c"),
        CanonicalKey::KeyD => Some("d"),
        CanonicalKey::KeyE => Some("e"),
        CanonicalKey::KeyF => Some("f"),
        CanonicalKey::KeyG => Some("g"),
        CanonicalKey::KeyH => Some("h"),
        CanonicalKey::KeyI => Some("i"),
        CanonicalKey::KeyJ => Some("j"),
        CanonicalKey::KeyK => Some("k"),
        CanonicalKey::KeyL => Some("l"),
        CanonicalKey::KeyM => Some("m"),
        CanonicalKey::KeyN => Some("n"),
        CanonicalKey::KeyO => Some("o"),
        CanonicalKey::KeyP => Some("p"),
        CanonicalKey::KeyQ => Some("q"),
        CanonicalKey::KeyR => Some("r"),
        CanonicalKey::KeyS => Some("s"),
        CanonicalKey::KeyT => Some("t"),
        CanonicalKey::KeyU => Some("u"),
        CanonicalKey::KeyV => Some("v"),
        CanonicalKey::KeyW => Some("w"),
        CanonicalKey::KeyX => Some("x"),
        CanonicalKey::KeyY => Some("y"),
        CanonicalKey::KeyZ => Some("z"),
        CanonicalKey::Digit0 => Some("0"),
        CanonicalKey::Digit1 => Some("1"),
        CanonicalKey::Digit2 => Some("2"),
        CanonicalKey::Digit3 => Some("3"),
        CanonicalKey::Digit4 => Some("4"),
        CanonicalKey::Digit5 => Some("5"),
        CanonicalKey::Digit6 => Some("6"),
        CanonicalKey::Digit7 => Some("7"),
        CanonicalKey::Digit8 => Some("8"),
        CanonicalKey::Digit9 => Some("9"),
        CanonicalKey::F1 => Some("F1"),
        CanonicalKey::F2 => Some("F2"),
        CanonicalKey::F3 => Some("F3"),
        CanonicalKey::F4 => Some("F4"),
        CanonicalKey::F5 => Some("F5"),
        CanonicalKey::F6 => Some("F6"),
        CanonicalKey::F7 => Some("F7"),
        CanonicalKey::F8 => Some("F8"),
        CanonicalKey::F9 => Some("F9"),
        CanonicalKey::F10 => Some("F10"),
        CanonicalKey::F11 => Some("F11"),
        CanonicalKey::F12 => Some("F12"),
        CanonicalKey::Space => Some("space"),
        CanonicalKey::Tab => Some("Tab"),
        CanonicalKey::Enter => Some("Return"),
        CanonicalKey::Backspace => Some("BackSpace"),
        CanonicalKey::Escape => None,
        CanonicalKey::Insert => Some("Insert"),
        CanonicalKey::Delete => Some("Delete"),
        CanonicalKey::Home => Some("Home"),
        CanonicalKey::End => Some("End"),
        CanonicalKey::PageUp => Some("Prior"),
        CanonicalKey::PageDown => Some("Next"),
        CanonicalKey::ArrowUp => Some("Up"),
        CanonicalKey::ArrowDown => Some("Down"),
        CanonicalKey::ArrowLeft => Some("Left"),
        CanonicalKey::ArrowRight => Some("Right"),
        CanonicalKey::Backslash => Some("backslash"),
        CanonicalKey::Backquote => Some("grave"),
        CanonicalKey::Minus => Some("minus"),
        CanonicalKey::Equal => Some("equal"),
        CanonicalKey::BracketLeft => Some("bracketleft"),
        CanonicalKey::BracketRight => Some("bracketright"),
        CanonicalKey::Semicolon => Some("semicolon"),
        CanonicalKey::Quote => Some("apostrophe"),
        CanonicalKey::Comma => Some("comma"),
        CanonicalKey::Period => Some("period"),
        CanonicalKey::Slash => Some("slash"),
    }
}

/// Maps XDG Portal `Activated` / `Deactivated` shortcut identifiers to [`HotkeyEventKind`].
pub fn map_portal_shortcut_signal(shortcut_id: &str, activated: bool) -> Option<HotkeyEventKind> {
    match (shortcut_id, activated) {
        (PORTAL_SHORTCUT_ID_TOGGLE, true) => Some(HotkeyEventKind::TogglePanelPressed),
        (PORTAL_SHORTCUT_ID_TOGGLE, false) => Some(HotkeyEventKind::TogglePanelReleased),
        (PORTAL_SHORTCUT_ID_COMPACT, true) => Some(HotkeyEventKind::ToggleCompactPressed),
        (PORTAL_SHORTCUT_ID_PAUSE, true) => Some(HotkeyEventKind::TogglePausePressed),
        (PORTAL_SHORTCUT_ID_QUEUE, true) => Some(HotkeyEventKind::AdvancePasteQueuePressed),
        _ => None,
    }
}

/// A listed id alone does not mean that the user assigned a trigger.
#[cfg(any(target_os = "linux", test))]
fn has_trigger(description: Option<&str>) -> bool {
    description.is_some_and(|d| !d.trim().is_empty())
}

/// Cancellation and denial apply to the whole session. A successful reply may
/// omit any individual slot, including the panel toggle.
pub fn evaluate_portal_bound_shortcuts(
    requested: &[(&str, HotkeyEventKind, &str)],
    bound_ids: &[&str],
    response_code: u32,
) -> Result<Vec<HotkeyRegistrationReport>, (Option<HotkeyEventKind>, String, String)> {
    if response_code != 0 {
        let reason = if response_code == 1 {
            "Wayland GlobalShortcuts portal prompt was cancelled by the user".to_owned()
        } else {
            format!(
                "Wayland GlobalShortcuts portal rejected shortcut binding (code {response_code})"
            )
        };
        return Err((None, String::new(), reason));
    }
    Ok(requested
        .iter()
        .filter(|(id, _, _)| !bound_ids.contains(id))
        .map(|&(_, slot, spec)| HotkeyRegistrationReport {
            outcome: cbx_platform_shared::input::RegistrationOutcome::Rejected,
            slot: Some(slot),
            shortcut: spec.to_owned(),
            reason: "No trigger assigned by the desktop portal".to_owned(),
        })
        .collect())
}

#[cfg(any(target_os = "linux", test))]
pub(crate) use super::portal_watchdog::PortalWaitWatchdog;

#[cfg(target_os = "linux")]
pub(crate) use linux_imp::{
    CREATE_SESSION_TIMEOUT, PORTAL_DEST, PORTAL_OBJECT_PATH, PORTAL_REQUEST_IFACE,
    PORTAL_SESSION_IFACE, close_portal_object_best_effort, extract_session_handle,
    next_portal_token, register_portal_app_id_best_effort, subscribe_portal_signals,
    try_register_portal_hotkeys_with_queue, wait_for_portal_response,
};

#[cfg(target_os = "linux")]
mod linux_imp {
    use cbx_platform_shared::input::{RegistrationOutcome, TimedHotkey};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use cbx_domain::{HotkeyEventKind, PlatformError};
    use cbx_platform_shared::{
        HotkeyRegistrationReport, HotkeyRegistrationReportCallback, HotkeySubscription,
    };
    use crossbeam_channel::{Receiver, Sender};
    use zbus::blocking::{Connection, MessageIterator, Proxy};
    use zbus::message::Type as MessageType;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    use super::{
        PORTAL_APP_ID, PORTAL_HOST_REGISTRY_IFACE, PORTAL_SHORTCUT_ID_COMPACT,
        PORTAL_SHORTCUT_ID_PAUSE, PORTAL_SHORTCUT_ID_QUEUE, PORTAL_SHORTCUT_ID_TOGGLE,
        desktop_entry_search_paths_from_env, ensure_portal_desktop_entry_in,
        evaluate_portal_bound_shortcuts, map_portal_shortcut_signal,
        resolve_user_desktop_entry_path_from_env, sanitize_dbus_sender_token,
        to_xdg_portal_preferred_trigger,
    };
    use crate::ffi::dbus::has_live_dbus_session_bus;
    use crate::ffi::portal_desktop::{
        PortalRegisterOutcome, refresh_desktop_entry_caches_best_effort,
        run_portal_register_with_retry, should_retry_portal_session_once,
    };

    type HotkeyWakeupSlot = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync + 'static>>>>;

    pub(crate) const PORTAL_DEST: &str = "org.freedesktop.portal.Desktop";
    pub(crate) const PORTAL_OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";
    const PORTAL_GLOBAL_SHORTCUTS_IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
    pub(crate) const PORTAL_REQUEST_IFACE: &str = "org.freedesktop.portal.Request";
    pub(crate) const PORTAL_SESSION_IFACE: &str = "org.freedesktop.portal.Session";

    fn ensure_default_portal_desktop_entry() -> bool {
        let xdg_data_home = std::env::var("XDG_DATA_HOME").ok();
        let home = std::env::var("HOME").ok();
        let xdg_data_dirs = std::env::var("XDG_DATA_DIRS").ok();
        let Some(user_target) =
            resolve_user_desktop_entry_path_from_env(xdg_data_home.as_deref(), home.as_deref())
        else {
            return false;
        };
        let search_paths = desktop_entry_search_paths_from_env(
            xdg_data_home.as_deref(),
            home.as_deref(),
            xdg_data_dirs.as_deref(),
        );
        let exec_path = std::env::var_os("APPIMAGE")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| std::env::current_exe().ok());
        let Some(exec_path) = exec_path else {
            return false;
        };
        match ensure_portal_desktop_entry_in(&search_paths, &user_target, &exec_path) {
            Ok(true) => {
                if let Some(apps_dir) = user_target.parent() {
                    refresh_desktop_entry_caches_best_effort(apps_dir);
                }
                tracing::debug!(
                    app_id = PORTAL_APP_ID,
                    "created user-level desktop entry for XDG Portal app_id registration"
                );
                true
            }
            Ok(false) => false,
            Err(err) => {
                tracing::debug!(
                    error = %err,
                    "skipped user-level desktop entry creation for XDG Portal"
                );
                false
            }
        }
    }

    /// Registers [`PORTAL_APP_ID`] with `org.freedesktop.host.portal.Registry` on `conn` before
    /// the first portal method call so unsandboxed tarballs/AppImages satisfy `xdg-desktop-portal`
    /// 1.18+ `GlobalShortcuts` / `RemoteDesktop` app-id checks.
    ///
    /// Returns `true` when the user-level `.desktop` file was freshly created or updated during
    /// this invocation.
    pub(crate) fn register_portal_app_id_best_effort(conn: &Connection) -> bool {
        if crate::ffi::portal_remote_desktop::is_running_in_portal_sandbox() {
            return false;
        }
        let desktop_entry_changed = ensure_default_portal_desktop_entry();
        let Ok(registry_proxy) = Proxy::new(
            conn,
            PORTAL_DEST,
            PORTAL_OBJECT_PATH,
            PORTAL_HOST_REGISTRY_IFACE,
        ) else {
            return desktop_entry_changed;
        };
        let outcome = run_portal_register_with_retry(
            desktop_entry_changed,
            || {
                let opts: HashMap<&str, Value<'_>> = HashMap::new();
                registry_proxy
                    .call::<_, _, ()>("Register", &(PORTAL_APP_ID, opts))
                    .map_err(|err| err.to_string())
            },
            thread::sleep,
        );
        match outcome {
            PortalRegisterOutcome::Registered { attempts } => tracing::info!(
                app_id = PORTAL_APP_ID,
                interface = PORTAL_HOST_REGISTRY_IFACE,
                attempts,
                "registered application ID with XDG Host Portal Registry"
            ),
            PortalRegisterOutcome::AlreadyRegistered { attempts } => tracing::debug!(
                app_id = PORTAL_APP_ID,
                interface = PORTAL_HOST_REGISTRY_IFACE,
                attempts,
                "application ID already registered with XDG Host Portal Registry"
            ),
            PortalRegisterOutcome::PermanentError { attempts, error } => tracing::warn!(
                app_id = PORTAL_APP_ID,
                interface = PORTAL_HOST_REGISTRY_IFACE,
                attempts,
                error = %error,
                "XDG Host Portal Registry.Register returned error"
            ),
            PortalRegisterOutcome::RetryExhausted {
                attempts,
                last_error,
            } => tracing::warn!(
                app_id = PORTAL_APP_ID,
                interface = PORTAL_HOST_REGISTRY_IFACE,
                attempts,
                error = %last_error,
                "XDG Host Portal Registry.Register failed after retries"
            ),
        }
        desktop_entry_changed
    }

    pub(crate) const CREATE_SESSION_TIMEOUT: Duration = Duration::from_secs(4);
    const BIND_SHORTCUTS_TIMEOUT: Duration = Duration::from_secs(30);

    static PORTAL_TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

    pub(crate) fn next_portal_token(prefix: &str) -> String {
        let seq = PORTAL_TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("cbx_{prefix}_{}_{seq}", std::process::id())
    }

    fn expected_request_path(conn: &Connection, token: &str) -> Option<String> {
        let unique = conn.unique_name()?;
        let sender = sanitize_dbus_sender_token(unique.as_str());
        Some(format!(
            "/org/freedesktop/portal/desktop/request/{sender}/{token}"
        ))
    }

    pub(crate) fn subscribe_portal_signals(
        conn: &Connection,
        iface: &str,
    ) -> zbus::Result<MessageIterator> {
        let rule = zbus::MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface(iface)?
            .sender(PORTAL_DEST)?
            .build();
        MessageIterator::for_match_rule(rule, conn, Some(64))
    }

    pub(crate) fn close_portal_object_best_effort(conn: &Connection, path: &str, iface: &str) {
        if let Ok(proxy) = Proxy::new(conn, PORTAL_DEST, path, iface) {
            let _: Result<(), _> = proxy.call("Close", &());
        }
    }

    pub(crate) fn wait_for_portal_response(
        conn: &Connection,
        iter: &mut MessageIterator,
        request_path: &str,
        stop_flag: &AtomicBool,
        timeout: Duration,
    ) -> Result<(u32, HashMap<String, OwnedValue>), String> {
        let deadline = Instant::now() + timeout;
        let conn_timeout = conn.clone();
        let req_timeout = request_path.to_owned();
        let mut watchdog = super::PortalWaitWatchdog::arm(timeout, move || {
            close_portal_object_best_effort(&conn_timeout, &req_timeout, PORTAL_REQUEST_IFACE);
            let _ = conn_timeout.close();
        });
        while Instant::now() < deadline {
            if stop_flag.load(Ordering::Acquire) {
                let cancelled = watchdog.disarm();
                if cancelled {
                    close_portal_object_best_effort(conn, request_path, PORTAL_REQUEST_IFACE);
                }
                return Err("Wayland portal request cancelled".to_owned());
            }
            let Some(msg_res) = iter.next() else {
                break;
            };
            let Ok(msg) = msg_res else {
                continue;
            };
            let header = msg.header();
            if header.message_type() != MessageType::Signal {
                continue;
            }
            let path_matches = header.path().is_some_and(|p| p.as_str() == request_path);
            let iface_matches = header
                .interface()
                .is_some_and(|i| i.as_str() == PORTAL_REQUEST_IFACE);
            let member_matches = header.member().is_some_and(|m| m.as_str() == "Response");
            if path_matches
                && iface_matches
                && member_matches
                && let Ok((code, results)) = msg
                    .body()
                    .deserialize::<(u32, HashMap<String, OwnedValue>)>()
            {
                if !watchdog.disarm() {
                    return Err("timed out waiting for XDG Desktop Portal response".to_owned());
                }
                return Ok((code, results));
            }
        }
        let cancelled = watchdog.disarm();
        if stop_flag.load(Ordering::Acquire) && cancelled {
            close_portal_object_best_effort(conn, request_path, PORTAL_REQUEST_IFACE);
            return Err("Wayland portal request cancelled".to_owned());
        }
        if cancelled {
            close_portal_object_best_effort(conn, request_path, PORTAL_REQUEST_IFACE);
        }
        Err("timed out waiting for XDG Desktop Portal response".to_owned())
    }

    type ShortcutEntries = Vec<(String, HashMap<String, OwnedValue>)>;
    fn bound_ids(entries: ShortcutEntries) -> Vec<String> {
        entries
            .into_iter()
            .filter_map(|(id, props)| {
                let trigger = props
                    .get("trigger_description")
                    .and_then(|v| <&str>::try_from(v).ok());
                super::has_trigger(trigger).then_some(id)
            })
            .collect()
    }

    pub(crate) fn extract_session_handle(results: &HashMap<String, OwnedValue>) -> Option<String> {
        let val = results.get("session_handle")?;
        if let Ok(s) = String::try_from(val.clone())
            && !s.is_empty()
        {
            return Some(s);
        }
        if let Ok(p) = OwnedObjectPath::try_from(val.clone()) {
            let s = p.as_str().to_owned();
            if !s.is_empty() {
                return Some(s);
            }
        }
        None
    }

    struct PortalHotkeySubscription {
        rx: Receiver<TimedHotkey>,
        active_conn: Arc<Mutex<Connection>>,
        stop_flag: Arc<AtomicBool>,
        toggle_held: Arc<AtomicBool>,
        active_request_path: Arc<Mutex<Option<String>>>,
        active_session_path: Arc<Mutex<Option<String>>>,
        wakeup: HotkeyWakeupSlot,
        worker: Mutex<Option<JoinHandle<()>>>,
    }

    impl HotkeySubscription for PortalHotkeySubscription {
        fn poll_event(&self) -> Option<TimedHotkey> {
            self.rx.try_recv().ok()
        }

        fn set_wakeup_callback(&self, callback: Arc<dyn Fn() + Send + Sync + 'static>) -> bool {
            if let Ok(mut slot) = self.wakeup.lock() {
                *slot = Some(callback);
                true
            } else {
                false
            }
        }
    }

    impl Drop for PortalHotkeySubscription {
        fn drop(&mut self) {
            self.stop_flag.store(true, Ordering::Release);
            self.toggle_held.store(false, Ordering::Release);

            let req_path = self
                .active_request_path
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            let sess_path = self
                .active_session_path
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            let conn_snap = self.active_conn.lock().ok().map(|g| g.clone());
            if let Some(conn) = conn_snap {
                if let Some(req) = req_path {
                    close_portal_object_best_effort(&conn, &req, PORTAL_REQUEST_IFACE);
                }
                if let Some(sess) = sess_path {
                    close_portal_object_best_effort(&conn, &sess, PORTAL_SESSION_IFACE);
                }
                // Closing the dedicated portal connection immediately terminates blocking
                // `MessageIterator::next()` calls in the worker thread so `join()` never deadlocks.
                let _ = conn.close();
            }

            if let Ok(mut slot) = self.worker.lock()
                && let Some(handle) = slot.take()
                && handle.thread().id() != thread::current().id()
            {
                let _ = handle.join();
            }
        }
    }

    struct EmptySubscription;
    impl HotkeySubscription for EmptySubscription {
        fn poll_event(&self) -> Option<TimedHotkey> {
            None
        }
    }

    struct Shortcut {
        id: &'static str,
        desc: &'static str,
        kind: HotkeyEventKind,
        spec: String,
        trigger: String,
    }

    pub(crate) fn try_register_portal_hotkeys_with_queue(
        toggle_spec: &str,
        compact_spec: &str,
        pause_spec: &str,
        queue_spec: Option<&str>,
        toggle_held: Arc<AtomicBool>,
        on_issue: HotkeyRegistrationReportCallback,
    ) -> Result<Box<dyn HotkeySubscription>, PlatformError> {
        let specs = [
            (
                PORTAL_SHORTCUT_ID_TOGGLE,
                "Toggle ClipboardX Panel",
                HotkeyEventKind::TogglePanelPressed,
                toggle_spec,
            ),
            (
                PORTAL_SHORTCUT_ID_COMPACT,
                "Toggle Compact Mode",
                HotkeyEventKind::ToggleCompactPressed,
                compact_spec,
            ),
            (
                PORTAL_SHORTCUT_ID_PAUSE,
                "Pause or Resume Capture",
                HotkeyEventKind::TogglePausePressed,
                pause_spec,
            ),
            (
                PORTAL_SHORTCUT_ID_QUEUE,
                "Advance Paste Queue",
                HotkeyEventKind::AdvancePasteQueuePressed,
                queue_spec.unwrap_or_default(),
            ),
        ]
        .into_iter()
        .filter(|(_, _, _, spec)| !spec.trim().is_empty())
        .map(|(id, desc, kind, spec)| {
            let trigger = to_xdg_portal_preferred_trigger(spec)
                .ok_or_else(|| PlatformError::hotkey(format!("unsupported hotkey '{spec}'")))?;
            Ok(Shortcut {
                id,
                desc,
                kind,
                spec: spec.to_owned(),
                trigger,
            })
        })
        .collect::<Result<Vec<_>, PlatformError>>()?;
        if specs.is_empty() {
            return Ok(Box::new(EmptySubscription));
        }

        if !has_live_dbus_session_bus() {
            return Err(PlatformError::unsupported(
                "D-Bus session bus is unavailable".to_owned(),
            ));
        }

        let conn = Connection::session().map_err(|err| {
            PlatformError::unsupported(format!("D-Bus session unavailable: {err}"))
        })?;
        let desktop_entry_changed = register_portal_app_id_best_effort(&conn);
        let portal_proxy = Proxy::new(
            &conn,
            PORTAL_DEST,
            PORTAL_OBJECT_PATH,
            PORTAL_GLOBAL_SHORTCUTS_IFACE,
        )
        .map_err(|err| PlatformError::unsupported(format!("Portal proxy failed: {err}")))?;

        let version: u32 = portal_proxy.get_property("version").map_err(|err| {
            PlatformError::unsupported(format!(
                "XDG Desktop Portal GlobalShortcuts unavailable on this compositor: {err}"
            ))
        })?;
        if version == 0 {
            return Err(PlatformError::unsupported(
                "XDG Desktop Portal GlobalShortcuts reported version 0".to_owned(),
            ));
        }

        let (tx, rx) = crossbeam_channel::bounded::<TimedHotkey>(32);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let active_request_path = Arc::new(Mutex::new(None));
        let active_session_path = Arc::new(Mutex::new(None));

        let worker_stop = Arc::clone(&stop_flag);
        let worker_held = Arc::clone(&toggle_held);
        let worker_req = Arc::clone(&active_request_path);
        let worker_sess = Arc::clone(&active_session_path);
        let active_conn = Arc::new(Mutex::new(conn.clone()));
        let wakeup: HotkeyWakeupSlot = Arc::new(Mutex::new(None));
        let params = PortalWorkerParams {
            conn,
            active_conn: Arc::clone(&active_conn),
            desktop_entry_changed,
            specs,
            tx,
            stop_flag: worker_stop,
            toggle_held: worker_held,
            active_request_path: worker_req,
            active_session_path: worker_sess,
            wakeup: Arc::clone(&wakeup),
            on_issue,
        };

        let worker = thread::Builder::new()
            .name("cbx-wayland-portal-shortcuts".to_owned())
            .spawn(move || {
                run_portal_session_worker(params);
            })
            .map_err(|err| {
                PlatformError::hotkey(format!("spawn Wayland portal hotkey worker failed: {err}"))
            })?;

        Ok(Box::new(PortalHotkeySubscription {
            rx,
            active_conn,
            stop_flag,
            toggle_held,
            active_request_path,
            active_session_path,
            wakeup,
            worker: Mutex::new(Some(worker)),
        }))
    }

    struct PortalWorkerParams {
        conn: Connection,
        active_conn: Arc<Mutex<Connection>>,
        desktop_entry_changed: bool,
        specs: Vec<Shortcut>,
        tx: Sender<TimedHotkey>,
        stop_flag: Arc<AtomicBool>,
        toggle_held: Arc<AtomicBool>,
        active_request_path: Arc<Mutex<Option<String>>>,
        active_session_path: Arc<Mutex<Option<String>>>,
        wakeup: HotkeyWakeupSlot,
        on_issue: HotkeyRegistrationReportCallback,
    }

    struct PortalSessionBindCtx<'a> {
        conn: &'a Connection,
        specs: &'a [Shortcut],
        stop_flag: &'a AtomicBool,
        active_request_path: &'a Mutex<Option<String>>,
        active_session_path: &'a Mutex<Option<String>>,
    }

    fn try_create_and_bind_portal_session(
        ctx: PortalSessionBindCtx<'_>,
    ) -> Result<(String, Vec<String>), HotkeyRegistrationReport> {
        let PortalSessionBindCtx {
            conn,
            specs,
            stop_flag,
            active_request_path,
            active_session_path,
        } = ctx;

        let portal_proxy = Proxy::new(
            conn,
            PORTAL_DEST,
            PORTAL_OBJECT_PATH,
            PORTAL_GLOBAL_SHORTCUTS_IFACE,
        )
        .map_err(|err| HotkeyRegistrationReport {
            outcome: RegistrationOutcome::Failed,
            slot: None,
            shortcut: String::new(),
            reason: format!("Portal proxy failed: {err}"),
        })?;

        let create_token = next_portal_token("req_create");
        let session_token = next_portal_token("sess");
        let Some(expected_create_req) = expected_request_path(conn, &create_token) else {
            return Err(HotkeyRegistrationReport {
                outcome: RegistrationOutcome::Failed,
                slot: None,
                shortcut: String::new(),
                reason: "D-Bus connection lacks unique sender name".to_owned(),
            });
        };
        let mut sig_iter = subscribe_portal_signals(conn, PORTAL_REQUEST_IFACE).map_err(|err| {
            HotkeyRegistrationReport {
                outcome: RegistrationOutcome::Failed,
                slot: None,
                shortcut: String::new(),
                reason: format!("Portal signal subscription failed: {err}"),
            }
        })?;

        if let Ok(mut g) = active_request_path.lock() {
            *g = Some(expected_create_req);
        }

        let mut create_opts: HashMap<&str, Value<'_>> = HashMap::new();
        create_opts.insert("handle_token", Value::from(create_token.as_str()));
        create_opts.insert("session_handle_token", Value::from(session_token.as_str()));

        let actual_create_path = portal_proxy
            .call::<_, _, OwnedObjectPath>("CreateSession", &(create_opts,))
            .map(|p| p.as_str().to_owned())
            .map_err(|err| HotkeyRegistrationReport {
                outcome: RegistrationOutcome::Failed,
                slot: None,
                shortcut: String::new(),
                reason: format!("Portal CreateSession failed: {err}"),
            })?;
        if let Ok(mut g) = active_request_path.lock() {
            *g = Some(actual_create_path.clone());
        }

        let session_path = match wait_for_portal_response(
            conn,
            &mut sig_iter,
            &actual_create_path,
            stop_flag,
            CREATE_SESSION_TIMEOUT,
        ) {
            Ok((0, results)) => match extract_session_handle(&results) {
                Some(s) => s,
                None => {
                    return Err(HotkeyRegistrationReport {
                        outcome: RegistrationOutcome::Failed,
                        slot: None,
                        shortcut: String::new(),
                        reason: "Portal CreateSession returned empty session_handle".to_owned(),
                    });
                }
            },
            Ok((code, _)) => {
                return Err(HotkeyRegistrationReport {
                    outcome: RegistrationOutcome::Rejected,
                    slot: None,
                    shortcut: String::new(),
                    reason: if code == 1 {
                        "Portal CreateSession cancelled".into()
                    } else {
                        format!("Portal CreateSession rejected (code {code})")
                    },
                });
            }
            Err(err) => {
                return Err(HotkeyRegistrationReport {
                    outcome: RegistrationOutcome::Failed,
                    slot: None,
                    shortcut: String::new(),
                    reason: err,
                });
            }
        };

        if let Ok(mut g) = active_request_path.lock() {
            *g = None;
        }
        if stop_flag.load(Ordering::Acquire) {
            close_portal_object_best_effort(conn, &session_path, PORTAL_SESSION_IFACE);
            return Err(HotkeyRegistrationReport {
                outcome: RegistrationOutcome::Failed,
                slot: None,
                shortcut: String::new(),
                reason: "Wayland portal request cancelled".to_owned(),
            });
        }
        if let Ok(mut g) = active_session_path.lock() {
            *g = Some(session_path.clone());
        }

        let bind_token = next_portal_token("req_bind");
        if let Some(exp_bind) = expected_request_path(conn, &bind_token)
            && let Ok(mut g) = active_request_path.lock()
        {
            *g = Some(exp_bind);
        }

        let shortcuts_arg: Vec<_> = specs
            .iter()
            .map(|spec| {
                (
                    spec.id,
                    HashMap::from([
                        ("description", Value::from(spec.desc)),
                        ("preferred_trigger", Value::from(spec.trigger.as_str())),
                    ]),
                )
            })
            .collect();
        let mut bind_opts: HashMap<&str, Value<'_>> = HashMap::new();
        bind_opts.insert("handle_token", Value::from(bind_token.as_str()));

        let Ok(session_obj_path) = zbus::zvariant::ObjectPath::try_from(session_path.as_str())
        else {
            close_portal_object_best_effort(conn, &session_path, PORTAL_SESSION_IFACE);
            return Err(HotkeyRegistrationReport {
                outcome: RegistrationOutcome::Failed,
                slot: None,
                shortcut: String::new(),
                reason: "invalid Portal session object path".to_owned(),
            });
        };

        let actual_bind_path = match portal_proxy.call::<_, _, OwnedObjectPath>(
            "BindShortcuts",
            &(session_obj_path, shortcuts_arg, "", bind_opts),
        ) {
            Ok(p) => p.as_str().to_owned(),
            Err(err) => {
                close_portal_object_best_effort(conn, &session_path, PORTAL_SESSION_IFACE);
                return Err(HotkeyRegistrationReport {
                    outcome: RegistrationOutcome::Failed,
                    slot: None,
                    shortcut: String::new(),
                    reason: format!("Portal BindShortcuts failed: {err}"),
                });
            }
        };
        if let Ok(mut g) = active_request_path.lock() {
            *g = Some(actual_bind_path.clone());
        }

        let bind_outcome = wait_for_portal_response(
            conn,
            &mut sig_iter,
            &actual_bind_path,
            stop_flag,
            BIND_SHORTCUTS_TIMEOUT,
        );
        if let Ok(mut g) = active_request_path.lock() {
            *g = None;
        }

        match bind_outcome {
            Ok((0, results)) => {
                let entries = results
                    .get("shortcuts")
                    .and_then(|v| ShortcutEntries::try_from(v.clone()).ok());
                if let Some(entries) = entries {
                    return Ok((session_path, bound_ids(entries)));
                }
                close_portal_object_best_effort(conn, &session_path, PORTAL_SESSION_IFACE);
                Err(HotkeyRegistrationReport {
                    outcome: RegistrationOutcome::Failed,
                    slot: None,
                    shortcut: String::new(),
                    reason: "Malformed BindShortcuts response".into(),
                })
            }
            other => {
                close_portal_object_best_effort(conn, &session_path, PORTAL_SESSION_IFACE);
                let (outcome, reason) = match other {
                    Err(reason) => (RegistrationOutcome::Failed, reason),
                    Ok((code, _)) => (
                        RegistrationOutcome::Rejected,
                        if code == 1 {
                            "Portal BindShortcuts cancelled".into()
                        } else {
                            format!("Portal BindShortcuts rejected (code {code})")
                        },
                    ),
                };
                Err(HotkeyRegistrationReport {
                    outcome,
                    slot: None,
                    shortcut: String::new(),
                    reason,
                })
            }
        }
    }

    fn run_portal_session_worker(params: PortalWorkerParams) {
        let PortalWorkerParams {
            mut conn,
            active_conn,
            desktop_entry_changed,
            specs,
            tx,
            stop_flag,
            toggle_held,
            active_request_path,
            active_session_path,
            wakeup,
            on_issue,
        } = params;

        let mut attempt = 0usize;
        let (session_path, mut bound, mut shortcut_signals) = loop {
            let signals = match subscribe_portal_signals(&conn, PORTAL_GLOBAL_SHORTCUTS_IFACE) {
                Ok(signals) => signals,
                Err(err) => {
                    on_issue(HotkeyRegistrationReport {
                        outcome: RegistrationOutcome::Failed,
                        slot: None,
                        shortcut: String::new(),
                        reason: err.to_string(),
                    });
                    return;
                }
            };
            match try_create_and_bind_portal_session(PortalSessionBindCtx {
                conn: &conn,
                specs: &specs,
                stop_flag: &stop_flag,
                active_request_path: &active_request_path,
                active_session_path: &active_session_path,
            }) {
                Ok((path, ids)) => break (path, ids, signals),
                Err(issue) => {
                    if let Ok(mut g) = active_request_path.lock() {
                        *g = None;
                    }
                    if let Ok(mut g) = active_session_path.lock() {
                        *g = None;
                    }
                    if stop_flag.load(Ordering::Acquire) {
                        return;
                    }
                    if should_retry_portal_session_once(
                        attempt,
                        desktop_entry_changed,
                        &issue.reason,
                    ) {
                        attempt += 1;
                        tracing::info!(
                            attempt,
                            reason = %issue.reason,
                            "retrying XDG Desktop Portal GlobalShortcuts bind after desktop entry refresh"
                        );
                        if !cbx_platform_shared::sleep_interruptible(&stop_flag, 500) {
                            return;
                        }
                        if let Ok(fresh_conn) = Connection::session() {
                            let _ = register_portal_app_id_best_effort(&fresh_conn);
                            if let Ok(mut slot) = active_conn.lock() {
                                *slot = fresh_conn.clone();
                            }
                            conn = fresh_conn;
                            continue;
                        }
                    }
                    on_issue(issue);
                    return;
                }
            }
        };

        let publish = |ids: &[String]| {
            if stop_flag.load(Ordering::Acquire) {
                return;
            }
            let requested: Vec<_> = specs
                .iter()
                .map(|s| (s.id, s.kind, s.spec.as_str()))
                .collect();
            let refs: Vec<_> = ids.iter().map(String::as_str).collect();
            for spec in &specs {
                if refs.contains(&spec.id) {
                    on_issue(HotkeyRegistrationReport {
                        outcome: RegistrationOutcome::Bound,
                        slot: Some(spec.kind),
                        shortcut: spec.spec.clone(),
                        reason: String::new(),
                    });
                }
            }
            if let Ok(missing) = evaluate_portal_bound_shortcuts(&requested, &refs, 0) {
                for report in missing {
                    on_issue(report);
                }
            }
        };
        publish(&bound);
        while !stop_flag.load(Ordering::Acquire) {
            let Some(msg_res) = shortcut_signals.next() else {
                break;
            };
            if stop_flag.load(Ordering::Acquire) {
                break;
            }
            let Ok(msg) = msg_res else {
                break;
            };
            let header = msg.header();
            let Some(member) = header.member().map(|m| m.as_str()) else {
                continue;
            };
            if member == "ShortcutsChanged" {
                if let Ok((path, entries)) = msg
                    .body()
                    .deserialize::<(OwnedObjectPath, ShortcutEntries)>()
                    && path.as_str() == session_path
                {
                    bound = bound_ids(entries);
                    if !bound.iter().any(|id| id == PORTAL_SHORTCUT_ID_TOGGLE) {
                        toggle_held.store(false, Ordering::Release);
                    }
                    publish(&bound);
                }
                continue;
            }
            let is_activated = match member {
                "Activated" => true,
                "Deactivated" => false,
                _ => continue,
            };
            if let Ok((sess_obj, shortcut_id, _ts, _opts)) =
                msg.body()
                    .deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedValue>)>()
                && sess_obj.as_str() == session_path
                && bound.contains(&shortcut_id)
                && specs.iter().any(|s| s.id == shortcut_id)
            {
                if shortcut_id == PORTAL_SHORTCUT_ID_TOGGLE {
                    toggle_held.store(is_activated, Ordering::Release);
                }
                if let Some(ev) = map_portal_shortcut_signal(&shortcut_id, is_activated) {
                    let _ = tx.try_send(TimedHotkey::observed(ev));
                    let cb = wakeup.lock().ok().and_then(|g| g.clone());
                    if let Some(cb) = cb {
                        cb();
                    }
                }
            }
        }

        if !stop_flag.load(Ordering::Acquire) {
            on_issue(HotkeyRegistrationReport {
                outcome: RegistrationOutcome::Failed,
                slot: None,
                shortcut: String::new(),
                reason: "Portal shortcut signal stream closed".to_owned(),
            });
        }
        toggle_held.store(false, Ordering::Release);
        close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
        let _ = conn.close();
    }
}

#[cfg(test)]
mod binding_tests {
    use super::*;
    #[test]
    fn portal_trigger_is_required_even_for_a_listed_id() {
        assert!(!has_trigger(None));
        assert!(!has_trigger(Some("  ")));
        assert!(has_trigger(Some("Ctrl+F5")));
    }
    #[test]
    fn portal_partial_binding_keeps_other_shortcuts_when_toggle_is_missing() {
        let requested = [
            (
                PORTAL_SHORTCUT_ID_TOGGLE,
                HotkeyEventKind::TogglePanelPressed,
                "Ctrl+F5",
            ),
            (
                PORTAL_SHORTCUT_ID_PAUSE,
                HotkeyEventKind::TogglePausePressed,
                "Ctrl+F7",
            ),
        ];
        let result = evaluate_portal_bound_shortcuts(&requested, &[PORTAL_SHORTCUT_ID_PAUSE], 0);
        assert!(
            matches!(result,Ok(issues) if issues.len()==1 && issues[0].slot==Some(HotkeyEventKind::TogglePanelPressed))
        );
        for (code, word) in [(1, "cancelled"), (2, "rejected")] {
            assert!(
                evaluate_portal_bound_shortcuts(&requested[1..], &[], code)
                    .is_err_and(|(slot, _, reason)| slot.is_none() && reason.contains(word))
            );
        }
    }
}
