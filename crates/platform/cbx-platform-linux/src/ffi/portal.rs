//! XDG Desktop Portal `GlobalShortcuts` and `RemoteDesktop` (`ConnectToEIS` + `0o600`
//! `restore_token`) D-Bus session helpers.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use cbx_model::HotkeyEventKind;
use cbx_platform_shared::{
    CanonicalKey, HotkeyRegistrationIssue, is_reserved_system_hotkey, parse_hotkey_spec,
};

pub const PORTAL_APP_ID: &str = "dev.clipboardx.ClipboardX";
pub const PORTAL_HOST_REGISTRY_IFACE: &str = "org.freedesktop.host.portal.Registry";
pub const PORTAL_SHORTCUT_ID_TOGGLE: &str = "toggle_panel";
pub const PORTAL_SHORTCUT_ID_COMPACT: &str = "toggle_compact";
pub const PORTAL_SHORTCUT_ID_PAUSE: &str = "toggle_pause";
pub const PORTAL_SHORTCUT_ID_QUEUE: &str = "clipboardx-queue-advance";

const PORTAL_DESKTOP_FILENAME: &str = "dev.clipboardx.ClipboardX.desktop";
const DEFAULT_XDG_DATA_DIRS: &str = "/usr/local/share:/usr/share";

/// Validates that `app_id` satisfies Freedesktop / `xdg-desktop-portal` reverse-DNS application ID
/// rules (at least two dot-separated segments, ASCII identifier characters, `<= 255` bytes).
pub fn is_valid_portal_app_id(app_id: &str) -> bool {
    if app_id.is_empty() || app_id.len() > 255 || !app_id.contains('.') {
        return false;
    }
    let mut segments = 0usize;
    for seg in app_id.split('.') {
        let mut bytes = seg.bytes();
        let Some(first) = bytes.next() else {
            return false;
        };
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return false;
        }
        if !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return false;
        }
        segments += 1;
    }
    segments >= 2
}

/// Resolves the user-level `.desktop` entry path for [`PORTAL_APP_ID`] under
/// `$XDG_DATA_HOME/applications/` or `$HOME/.local/share/applications/`.
pub fn resolve_user_desktop_entry_path_from_env(
    xdg_data_home: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(xdg) = xdg_data_home.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(
            PathBuf::from(xdg)
                .join("applications")
                .join(PORTAL_DESKTOP_FILENAME),
        );
    }
    if let Some(h) = home.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(
            PathBuf::from(h)
                .join(".local")
                .join("share")
                .join("applications")
                .join(PORTAL_DESKTOP_FILENAME),
        );
    }
    None
}

/// Builds the ordered XDG desktop-entry search paths for [`PORTAL_APP_ID`] across user and system
/// data directories.
pub fn desktop_entry_search_paths_from_env(
    xdg_data_home: Option<&str>,
    home: Option<&str>,
    xdg_data_dirs: Option<&str>,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(user_path) = resolve_user_desktop_entry_path_from_env(xdg_data_home, home) {
        paths.push(user_path);
    }
    let dirs = xdg_data_dirs
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_XDG_DATA_DIRS);
    for dir in dirs.split(':') {
        let trimmed = dir.trim();
        if trimmed.is_empty() {
            continue;
        }
        let candidate = PathBuf::from(trimmed)
            .join("applications")
            .join(PORTAL_DESKTOP_FILENAME);
        if !paths.contains(&candidate) {
            paths.push(candidate);
        }
    }
    paths
}

/// Formats an executable path for a Freedesktop Desktop Entry `Exec=` value, rejecting control
/// characters and applying Desktop Entry quoting and `%` escaping when needed.
pub fn format_desktop_entry_exec_arg(exec_path: &Path) -> Option<String> {
    let raw = exec_path.to_str()?;
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return None;
    }
    let needs_quoting = raw.chars().any(|c| {
        matches!(
            c,
            ' ' | '\t'
                | '"'
                | '\\'
                | '$'
                | '`'
                | ';'
                | '&'
                | '|'
                | '<'
                | '>'
                | '('
                | ')'
                | '\''
                | '*'
                | '?'
                | '~'
                | '#'
                | '='
                | '['
                | ']'
                | '{'
                | '}'
                | '!'
        )
    });
    if !needs_quoting {
        return Some(raw.replace('%', "%%"));
    }
    let mut out = String::with_capacity(raw.len() + 8);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            other => out.push(other),
        }
    }
    out.push('"');
    Some(out)
}

const PORTAL_MANAGED_DESKTOP_MARKER: &str = "# Managed by ClipboardX";

/// Renders a hidden (`NoDisplay=true`) user-level Freedesktop `.desktop` file so bare tarballs and
/// AppImages can register [`PORTAL_APP_ID`] with `org.freedesktop.portal.Registry` without
/// polluting the desktop launcher menu.
pub fn render_portal_desktop_entry(exec_path: &Path) -> Option<String> {
    let exec_arg = format_desktop_entry_exec_arg(exec_path)?;
    Some(format!(
        "[Desktop Entry]\n{PORTAL_MANAGED_DESKTOP_MARKER}\nType=Application\nName=ClipboardX\nComment=Offline-first clipboard manager\nExec={exec_arg}\nStartupWMClass=clipboardx\nNoDisplay=true\nCategories=Utility;\n"
    ))
}

/// Ensures a `.desktop` entry for [`PORTAL_APP_ID`] exists in `search_paths`.
///
/// - Never creates or modifies a user entry when a system-level entry already exists in another
///   XDG data directory.
/// - Never overwrites a hand-authored or externally managed `user_target` lacking the managed
///   marker comment (fail-closed on unreadable files).
/// - Atomically refreshes a ClipboardX-managed `user_target` when the executable path changes
///   (e.g. moving a portable tarball or upgrading a versioned `.AppImage`).
pub fn ensure_portal_desktop_entry_in(
    search_paths: &[PathBuf],
    user_target: &Path,
    exec_path: &Path,
) -> io::Result<bool> {
    if search_paths.iter().any(|p| p != user_target && p.is_file()) {
        return Ok(false);
    }
    let Some(content) = render_portal_desktop_entry(exec_path) else {
        return Ok(false);
    };
    if user_target.is_file() {
        let Ok(existing) = fs::read_to_string(user_target) else {
            return Ok(false);
        };
        if !existing.contains(PORTAL_MANAGED_DESKTOP_MARKER) || existing == content {
            return Ok(false);
        }
    }
    if let Some(parent) = user_target.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = user_target.with_extension(format!("desktop.tmp.{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp_path)?;
    if let Err(err) = file
        .write_all(content.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    drop(file);
    if let Err(err) = fs::rename(&tmp_path, user_target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(true)
}

/// Sanitizes a D-Bus unique connection name (e.g. `":1.142"`) into the XDG Portal sender token
/// format (`"1_142"`).
pub fn sanitize_dbus_sender_token(unique_name: &str) -> String {
    unique_name
        .trim_start_matches(':')
        .chars()
        .map(|ch| if ch == '.' { '_' } else { ch })
        .collect()
}

/// Converts a ClipboardX shortcut specification (e.g. `"Alt+V"`, `"Ctrl+\\"`, `"Win+Shift+V"`)
/// into an XDG Desktop Portal `GlobalShortcuts` `preferred_trigger` string (e.g. `"ALT+v"`,
/// `"CTRL+backslash"`, `"LOGO+SHIFT+v"`).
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
    if parts.is_empty() {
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

/// Reports a rejected request or each requested shortcut left unbound by the desktop portal.
pub fn evaluate_portal_bound_shortcuts(
    requested: &[(&str, HotkeyEventKind, &str)],
    bound_ids: &[&str],
    response_code: u32,
) -> Result<Vec<HotkeyRegistrationIssue>, String> {
    match response_code {
        0 => {}
        1 => return Err("Wayland GlobalShortcuts authorization was cancelled".to_owned()),
        code => {
            return Err(format!(
                "Wayland GlobalShortcuts portal rejected authorization (code {code})"
            ));
        }
    }

    if let Some(id) = bound_ids.iter().find(|id| {
        map_portal_shortcut_signal(id, true).is_some()
            && !requested
                .iter()
                .any(|(requested_id, _, _)| requested_id == *id)
    }) {
        return Err(format!(
            "The desktop portal retained the cleared shortcut '{id}'"
        ));
    }

    Ok(requested
        .iter()
        .filter(|(id, _, _)| !bound_ids.contains(id))
        .map(|&(_, slot, spec)| HotkeyRegistrationIssue {
            slot: Some(slot),
            shortcut: spec.to_owned(),
            reason: "The desktop portal did not bind this shortcut".to_owned(),
        })
        .collect())
}

const PORTAL_TOKEN_REL_DIR: &str = "clipboardx";
const PORTAL_RESTORE_TOKEN_FILE: &str = "portal_remote_desktop.token";
const MAX_PORTAL_RESTORE_TOKEN_BYTES: u64 = 4096;

/// Resolves the local persistence path for the XDG `RemoteDesktop` `restore_token` from
/// `$XDG_DATA_HOME/clipboardx/portal_remote_desktop.token` or
/// `$HOME/.local/share/clipboardx/portal_remote_desktop.token`.
pub fn resolve_portal_restore_token_path_from_env(
    xdg_data_home: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(xdg) = xdg_data_home.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(
            PathBuf::from(xdg)
                .join(PORTAL_TOKEN_REL_DIR)
                .join(PORTAL_RESTORE_TOKEN_FILE),
        );
    }
    if let Some(h) = home.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(
            PathBuf::from(h)
                .join(".local")
                .join("share")
                .join(PORTAL_TOKEN_REL_DIR)
                .join(PORTAL_RESTORE_TOKEN_FILE),
        );
    }
    None
}

/// Resolves the active user's `RemoteDesktop` `restore_token` file path from process environment.
pub fn default_portal_restore_token_path() -> Option<PathBuf> {
    let xdg = std::env::var("XDG_DATA_HOME").ok();
    let home = std::env::var("HOME").ok();
    resolve_portal_restore_token_path_from_env(xdg.as_deref(), home.as_deref())
}

/// Validates that a POSIX file mode forbids all group and world access (`(mode & 0o077) == 0`).
pub const fn is_private_portal_token_mode(mode: u32) -> bool {
    (mode & 0o077) == 0
}

/// Reads and validates a persisted XDG `RemoteDesktop` `restore_token` from `path`, rejecting
/// missing, oversized, group/world-accessible, or control-character-tainted files.
pub fn read_portal_restore_token_at(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_PORTAL_RESTORE_TOKEN_BYTES {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if !is_private_portal_token_mode(meta.permissions().mode()) {
            return None;
        }
    }
    let raw = fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Atomically persists an XDG `RemoteDesktop` `restore_token` at `path` with strict `0o600`
/// permissions (and `0o700` parent directory permissions on Unix).
pub fn write_portal_restore_token_at(path: &Path, token: &str) -> io::Result<()> {
    let trimmed = token.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        let _ = fs::remove_file(path);
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let tmp_path = path.with_extension(format!("tmp.{}", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    if let Err(err) = file
        .write_all(trimmed.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    drop(file);
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) use linux_imp::{send_wayland_portal_eis_steps, try_register_portal_hotkeys};

#[cfg(target_os = "linux")]
mod linux_imp {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use cbx_model::{HotkeyEventKind, PlatformError};
    use cbx_platform_shared::{
        HotkeyRegistrationIssueCallback, HotkeySlotSpecsWithQueue, HotkeySubscription,
    };
    use futures_lite::StreamExt;
    use futures_lite::future::{block_on, poll_once, race};
    use zbus::blocking::{Connection, MessageIterator, Proxy};
    use zbus::message::Type as MessageType;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    use super::{
        PORTAL_APP_ID, PORTAL_HOST_REGISTRY_IFACE, PORTAL_SHORTCUT_ID_COMPACT,
        PORTAL_SHORTCUT_ID_PAUSE, PORTAL_SHORTCUT_ID_QUEUE, PORTAL_SHORTCUT_ID_TOGGLE,
        desktop_entry_search_paths_from_env, ensure_portal_desktop_entry_in,
        evaluate_portal_bound_shortcuts, map_portal_shortcut_signal,
        resolve_user_desktop_entry_path_from_env, to_xdg_portal_preferred_trigger,
    };
    use crate::ffi::dbus::has_live_dbus_session_bus;

    const PORTAL_DEST: &str = "org.freedesktop.portal.Desktop";
    const PORTAL_OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";
    const PORTAL_GLOBAL_SHORTCUTS_IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
    const PORTAL_REQUEST_IFACE: &str = "org.freedesktop.portal.Request";
    const PORTAL_SESSION_IFACE: &str = "org.freedesktop.portal.Session";

    fn ensure_default_portal_desktop_entry() {
        let xdg_data_home = std::env::var("XDG_DATA_HOME").ok();
        let home = std::env::var("HOME").ok();
        let xdg_data_dirs = std::env::var("XDG_DATA_DIRS").ok();
        let Some(user_target) =
            resolve_user_desktop_entry_path_from_env(xdg_data_home.as_deref(), home.as_deref())
        else {
            return;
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
            return;
        };
        match ensure_portal_desktop_entry_in(&search_paths, &user_target, &exec_path) {
            Ok(true) => tracing::debug!(
                app_id = PORTAL_APP_ID,
                "created user-level desktop entry for XDG Portal app_id registration"
            ),
            Ok(false) => {}
            Err(err) => tracing::debug!(
                error = %err,
                "skipped user-level desktop entry creation for XDG Portal"
            ),
        }
    }

    fn log_portal_app_id_registration(result: zbus::Result<()>) {
        match result {
            Ok(()) => tracing::info!(
                app_id = PORTAL_APP_ID,
                interface = PORTAL_HOST_REGISTRY_IFACE,
                "registered application ID with XDG Host Portal Registry"
            ),
            Err(err) => tracing::warn!(
                app_id = PORTAL_APP_ID,
                interface = PORTAL_HOST_REGISTRY_IFACE,
                error = %err,
                "XDG Host Portal Registry.Register returned error"
            ),
        }
    }

    /// Registers [`PORTAL_APP_ID`] with `org.freedesktop.host.portal.Registry` on `conn` before
    /// the first portal method call so unsandboxed tarballs/AppImages satisfy `xdg-desktop-portal`
    /// 1.18+ `GlobalShortcuts` / `RemoteDesktop` app-id checks.
    fn register_portal_app_id_best_effort(conn: &Connection) {
        ensure_default_portal_desktop_entry();
        let Ok(registry_proxy) = Proxy::new(
            conn,
            PORTAL_DEST,
            PORTAL_OBJECT_PATH,
            PORTAL_HOST_REGISTRY_IFACE,
        ) else {
            return;
        };
        let opts: HashMap<&str, Value<'_>> = HashMap::new();
        log_portal_app_id_registration(
            registry_proxy.call::<_, _, ()>("Register", &(PORTAL_APP_ID, opts)),
        );
    }

    async fn register_portal_app_id_best_effort_async(conn: &zbus::Connection) {
        ensure_default_portal_desktop_entry();
        let Ok(registry_proxy) = zbus::Proxy::new(
            conn,
            PORTAL_DEST,
            PORTAL_OBJECT_PATH,
            PORTAL_HOST_REGISTRY_IFACE,
        )
        .await
        else {
            return;
        };
        let opts: HashMap<&str, Value<'_>> = HashMap::new();
        log_portal_app_id_registration(
            registry_proxy
                .call::<_, _, ()>("Register", &(PORTAL_APP_ID, opts))
                .await,
        );
    }

    const CREATE_SESSION_TIMEOUT: Duration = Duration::from_secs(4);
    const BIND_SHORTCUTS_TIMEOUT: Duration = Duration::from_secs(30);

    static PORTAL_TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

    fn next_portal_token(prefix: &str) -> String {
        let seq = PORTAL_TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("cbx_{prefix}_{}_{seq}", std::process::id())
    }

    fn close_portal_object_best_effort(conn: &Connection, path: &str, iface: &str) {
        if let Ok(proxy) = Proxy::new(conn, PORTAL_DEST, path, iface) {
            let _: Result<(), _> = proxy.call("Close", &());
        }
    }

    fn wait_for_portal_response(
        conn: &Connection,
        iter: &mut MessageIterator,
        request_path: &str,
        stop_flag: &AtomicBool,
        timeout: Duration,
    ) -> Result<(u32, HashMap<String, OwnedValue>), String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if stop_flag.load(Ordering::Acquire) {
                close_portal_object_best_effort(conn, request_path, PORTAL_REQUEST_IFACE);
                return Err("Wayland GlobalShortcuts portal request cancelled".to_owned());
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
                return Ok((code, results));
            }
        }
        close_portal_object_best_effort(conn, request_path, PORTAL_REQUEST_IFACE);
        Err("timed out waiting for XDG Desktop Portal GlobalShortcuts response".to_owned())
    }

    fn extract_session_handle(results: &HashMap<String, OwnedValue>) -> Option<String> {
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
        conn: zbus::Connection,
        signals: RefCell<zbus::MessageStream>,
        session: OwnedObjectPath,
        requested: Vec<&'static str>,
        bound: RefCell<PortalBindings>,
        toggle_held: Arc<AtomicBool>,
    }

    type PortalBindings = Vec<(String, String)>;
    type PortalShortcutEntries = Vec<(String, HashMap<String, OwnedValue>)>;

    fn portal_bindings(entries: PortalShortcutEntries) -> PortalBindings {
        entries
            .into_iter()
            .filter_map(|(id, mut props)| {
                let description = props
                    .remove("trigger_description")
                    .and_then(|value| String::try_from(value).ok())
                    .filter(|description| !description.trim().is_empty())?;
                Some((id, description))
            })
            .collect()
    }

    impl HotkeySubscription for PortalHotkeySubscription {
        fn poll_event(&self) -> Option<HotkeyEventKind> {
            let mut signals = self.signals.borrow_mut();
            while let Some(message) = block_on(poll_once(signals.next())) {
                let Some(Ok(message)) = message else {
                    self.bound.borrow_mut().clear();
                    self.toggle_held.store(false, Ordering::Release);
                    return None;
                };
                let header = message.header();
                let member = header.member().map(|name| name.as_str());
                let interface = header.interface().map(|name| name.as_str());
                if interface == Some(PORTAL_SESSION_IFACE)
                    && member == Some("Closed")
                    && header
                        .path()
                        .is_some_and(|path| path.as_str() == self.session.as_str())
                {
                    self.bound.borrow_mut().clear();
                    self.toggle_held.store(false, Ordering::Release);
                    continue;
                }
                if interface != Some(PORTAL_GLOBAL_SHORTCUTS_IFACE) {
                    continue;
                }
                if member == Some("ShortcutsChanged") {
                    if let Ok((session, entries)) = message
                        .body()
                        .deserialize::<(OwnedObjectPath, PortalShortcutEntries)>()
                        && session == self.session
                    {
                        let mut bound = portal_bindings(entries);
                        bound.retain(|(id, _)| self.requested.contains(&id.as_str()));
                        if !bound.iter().any(|(id, _)| id == PORTAL_SHORTCUT_ID_TOGGLE) {
                            self.toggle_held.store(false, Ordering::Release);
                        }
                        *self.bound.borrow_mut() = bound;
                    }
                    continue;
                }
                let activated = match member {
                    Some("Activated") => true,
                    Some("Deactivated") => false,
                    _ => continue,
                };
                if let Ok((session, id, _, _)) =
                    message
                        .body()
                        .deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedValue>)>(
                        )
                    && session == self.session
                    && self
                        .bound
                        .borrow()
                        .iter()
                        .any(|(bound_id, _)| *bound_id == id)
                {
                    if id == PORTAL_SHORTCUT_ID_TOGGLE {
                        self.toggle_held.store(activated, Ordering::Release);
                    }
                    if let Some(event) = map_portal_shortcut_signal(&id, activated) {
                        return Some(event);
                    }
                }
            }
            None
        }

        fn portal_shortcuts(&self) -> Option<Vec<(HotkeyEventKind, String)>> {
            Some(
                self.bound
                    .borrow()
                    .iter()
                    .filter_map(|(id, description)| {
                        map_portal_shortcut_signal(id, true)
                            .map(|event| (event, description.clone()))
                    })
                    .collect(),
            )
        }

        fn close(&mut self) -> Result<(), PlatformError> {
            block_on(async {
                let close = async {
                    let proxy = zbus::Proxy::new(
                        &self.conn,
                        PORTAL_DEST,
                        self.session.as_str(),
                        PORTAL_SESSION_IFACE,
                    )
                    .await?;
                    proxy.call::<_, _, ()>("Close", &()).await
                };
                match close.await {
                    Ok(()) => Ok(()),
                    // The compositor may already have closed the session.
                    Err(zbus::Error::MethodError(name, _, _))
                        if name.as_str() == "org.freedesktop.DBus.Error.UnknownObject" =>
                    {
                        Ok(())
                    }
                    Err(err) => Err(PlatformError::Hotkey(format!(
                        "Portal Session.Close failed: {err}"
                    ))),
                }
            })
        }
    }

    impl Drop for PortalHotkeySubscription {
        fn drop(&mut self) {
            self.toggle_held.store(false, Ordering::Release);
            // Each subscription owns a distinct bus connection. A disconnect also closes the session.
        }
    }

    pub(crate) fn try_register_portal_hotkeys(
        specs: HotkeySlotSpecsWithQueue<'_>,
        toggle_held: Arc<AtomicBool>,
        on_issue: HotkeyRegistrationIssueCallback,
    ) -> Result<Box<dyn HotkeySubscription>, PlatformError> {
        let mut shortcuts = Vec::with_capacity(4);
        for (event, spec) in specs.active() {
            let (id, description) = match event {
                HotkeyEventKind::TogglePanelPressed => {
                    (PORTAL_SHORTCUT_ID_TOGGLE, "Toggle ClipboardX Panel")
                }
                HotkeyEventKind::ToggleCompactPressed => {
                    (PORTAL_SHORTCUT_ID_COMPACT, "Toggle Compact Mode")
                }
                HotkeyEventKind::TogglePausePressed => {
                    (PORTAL_SHORTCUT_ID_PAUSE, "Pause or Resume Capture")
                }
                HotkeyEventKind::AdvancePasteQueuePressed => {
                    (PORTAL_SHORTCUT_ID_QUEUE, "Advance Paste Queue")
                }
                HotkeyEventKind::TogglePanelReleased => continue,
            };
            let trigger = to_xdg_portal_preferred_trigger(spec)
                .ok_or_else(|| PlatformError::Hotkey(format!("unsupported hotkey '{spec}'")))?;
            shortcuts.push((id, description, event, spec, trigger));
        }
        if !has_live_dbus_session_bus() {
            return Err(PlatformError::Unsupported(
                "D-Bus session bus is unavailable".to_owned(),
            ));
        }
        block_on(async {
            let conn = zbus::connection::Builder::session()
                .map_err(|err| {
                    PlatformError::Unsupported(format!("D-Bus session unavailable: {err}"))
                })?
                .method_timeout(CREATE_SESSION_TIMEOUT)
                .build()
                .await
                .map_err(|err| {
                    PlatformError::Unsupported(format!("D-Bus session unavailable: {err}"))
                })?;
            register_portal_app_id_best_effort_async(&conn).await;
            let proxy = zbus::Proxy::new(
                &conn,
                PORTAL_DEST,
                PORTAL_OBJECT_PATH,
                PORTAL_GLOBAL_SHORTCUTS_IFACE,
            )
            .await
            .map_err(|err| PlatformError::Unsupported(format!("Portal proxy failed: {err}")))?;
            let version: u32 = proxy.get_property("version").await.map_err(|err| {
                PlatformError::Unsupported(format!(
                    "XDG Desktop Portal GlobalShortcuts unavailable on this compositor: {err}"
                ))
            })?;
            if version == 0 {
                return Err(PlatformError::Unsupported(
                    "XDG Desktop Portal GlobalShortcuts reported version 0".to_owned(),
                ));
            }
            let rule = zbus::MatchRule::builder()
                .msg_type(MessageType::Signal)
                .sender(PORTAL_DEST)
                .map_err(portal_hotkey_error)?
                .build();
            let mut signals = zbus::MessageStream::for_match_rule(rule, &conn, Some(64))
                .await
                .map_err(portal_hotkey_error)?;

            let create_token = next_portal_token("req_create");
            let session_token = next_portal_token("sess");
            let create_options = HashMap::from([
                ("handle_token", Value::from(create_token.as_str())),
                ("session_handle_token", Value::from(session_token.as_str())),
            ]);
            let request: OwnedObjectPath = proxy
                .call("CreateSession", &(create_options,))
                .await
                .map_err(portal_hotkey_error)?;
            let (code, results) =
                shortcut_response(&mut signals, &request, CREATE_SESSION_TIMEOUT).await?;
            if code != 0 {
                return Err(PlatformError::Hotkey(format!(
                    "Portal CreateSession rejected (code {code})"
                )));
            }
            let session = extract_session_handle(&results)
                .and_then(|path| OwnedObjectPath::try_from(path).ok())
                .ok_or_else(|| {
                    PlatformError::Hotkey("Portal CreateSession returned no session".to_owned())
                })?;

            let bind_token = next_portal_token("req_bind");
            let entries: Vec<_> = shortcuts
                .iter()
                .map(|(id, description, _, _, trigger)| {
                    (
                        *id,
                        HashMap::from([
                            ("description", Value::from(*description)),
                            ("preferred_trigger", Value::from(trigger.as_str())),
                        ]),
                    )
                })
                .collect();
            let options = HashMap::from([("handle_token", Value::from(bind_token.as_str()))]);
            let request: OwnedObjectPath = proxy
                .call("BindShortcuts", &(&session, entries, "", options))
                .await
                .map_err(portal_hotkey_error)?;
            let (code, mut results) =
                shortcut_response(&mut signals, &request, BIND_SHORTCUTS_TIMEOUT).await?;

            let requested = shortcuts
                .iter()
                .map(|(id, _, event, spec, _)| (*id, *event, *spec))
                .collect::<Vec<_>>();
            let requested_ids = requested.iter().map(|(id, _, _)| *id).collect::<Vec<_>>();
            if code != 0 {
                evaluate_portal_bound_shortcuts(&requested, &[], code)
                    .map_err(PlatformError::Hotkey)?;
            }
            let entries = results
                .remove("shortcuts")
                .and_then(|value| PortalShortcutEntries::try_from(value).ok())
                .ok_or_else(|| {
                    PlatformError::Hotkey(
                        "Wayland GlobalShortcuts portal returned an invalid shortcut list"
                            .to_owned(),
                    )
                })?;
            let mut bound = portal_bindings(entries);
            let bound_ids = bound.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>();
            let issues = evaluate_portal_bound_shortcuts(&requested, &bound_ids, code)
                .map_err(PlatformError::Hotkey)?;
            for issue in issues {
                on_issue(issue);
            }
            bound.retain(|(id, _)| requested_ids.contains(&id.as_str()));

            Ok(Box::new(PortalHotkeySubscription {
                conn: conn.clone(),
                signals: RefCell::new(signals),
                session,
                bound: RefCell::new(bound),
                requested: requested_ids,
                toggle_held,
            }) as Box<dyn HotkeySubscription>)
        })
    }

    fn portal_hotkey_error(err: zbus::Error) -> PlatformError {
        PlatformError::Hotkey(format!("Wayland GlobalShortcuts portal: {err}"))
    }

    async fn shortcut_response(
        signals: &mut zbus::MessageStream,
        request: &OwnedObjectPath,
        timeout: Duration,
    ) -> Result<(u32, HashMap<String, OwnedValue>), PlatformError> {
        race(
            async {
                while let Some(message) = signals.next().await {
                    let message = message.map_err(portal_hotkey_error)?;
                    let header = message.header();
                    if header
                        .path()
                        .is_some_and(|p| p.as_str() == request.as_str())
                        && header
                            .interface()
                            .is_some_and(|i| i.as_str() == PORTAL_REQUEST_IFACE)
                        && header.member().is_some_and(|m| m.as_str() == "Response")
                    {
                        return message.body().deserialize().map_err(portal_hotkey_error);
                    }
                }
                Err(PlatformError::Hotkey(
                    "Wayland shortcut portal disconnected".to_owned(),
                ))
            },
            async {
                async_io::Timer::after(timeout).await;
                Err(PlatformError::Hotkey(
                    "Timed out waiting for Wayland shortcut authorization".to_owned(),
                ))
            },
        )
        .await
    }

    const PORTAL_REMOTE_DESKTOP_IFACE: &str = "org.freedesktop.portal.RemoteDesktop";
    const REMOTE_DESKTOP_DEVICE_KEYBOARD: u32 = 1;
    const REMOTE_DESKTOP_PERSIST_UNTIL_REVOKED: u32 = 2;
    const REMOTE_DESKTOP_START_TIMEOUT: Duration = Duration::from_secs(25);
    const EIS_IO_TIMEOUT: Duration = Duration::from_secs(2);

    struct CachedRemoteDesktopEis {
        conn: Connection,
        session_path: String,
        eis: crate::ffi::eis::EisKeyboardSession<std::os::unix::net::UnixStream>,
    }

    impl Drop for CachedRemoteDesktopEis {
        fn drop(&mut self) {
            let _ = self.eis.disconnect();
            close_portal_object_best_effort(&self.conn, &self.session_path, PORTAL_SESSION_IFACE);
        }
    }

    static CACHED_REMOTE_DESKTOP_EIS: Mutex<Option<CachedRemoteDesktopEis>> = Mutex::new(None);

    fn extract_string_result(results: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
        let val = results.get(key)?;
        String::try_from(val.clone())
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }

    fn extract_u32_result(results: &HashMap<String, OwnedValue>, key: &str) -> Option<u32> {
        let val = results.get(key)?;
        u32::try_from(val.clone()).ok()
    }

    fn establish_remote_desktop_eis(
        allow_saved_token: bool,
    ) -> Result<CachedRemoteDesktopEis, PlatformError> {
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        if !has_wayland {
            return Err(PlatformError::Unsupported(
                "WAYLAND_DISPLAY is not active in the current session".to_owned(),
            ));
        }
        if !has_live_dbus_session_bus() {
            return Err(PlatformError::Unsupported(
                "D-Bus session bus is unavailable".to_owned(),
            ));
        }

        let conn = Connection::session().map_err(|err| {
            PlatformError::Unsupported(format!("D-Bus session unavailable: {err}"))
        })?;
        register_portal_app_id_best_effort(&conn);
        let rd_proxy = Proxy::new(
            &conn,
            PORTAL_DEST,
            PORTAL_OBJECT_PATH,
            PORTAL_REMOTE_DESKTOP_IFACE,
        )
        .map_err(|err| PlatformError::Unsupported(format!("RemoteDesktop proxy failed: {err}")))?;

        let version: u32 = rd_proxy.get_property("version").map_err(|err| {
            PlatformError::Unsupported(format!(
                "XDG Desktop Portal RemoteDesktop unavailable on this compositor: {err}"
            ))
        })?;
        if version < 2 {
            return Err(PlatformError::Unsupported(format!(
                "XDG Desktop Portal RemoteDesktop v{version} lacks ConnectToEIS support (requires v2+)"
            )));
        }

        let stop_never = AtomicBool::new(false);
        let mut sig_iter = MessageIterator::for_match_rule(
            zbus::MatchRule::builder()
                .msg_type(MessageType::Signal)
                .interface(PORTAL_REQUEST_IFACE)
                .map(|b| b.build())
                .unwrap_or_else(|_| {
                    zbus::MatchRule::builder()
                        .msg_type(MessageType::Signal)
                        .build()
                }),
            &conn,
            Some(64),
        )
        .map_err(|err| {
            PlatformError::InputSimulation(format!(
                "subscribe Portal Request signals failed: {err}"
            ))
        })?;

        let create_token = next_portal_token("rd_create");
        let session_token = next_portal_token("rd_sess");
        let mut create_opts: HashMap<&str, Value<'_>> = HashMap::new();
        create_opts.insert("handle_token", Value::from(create_token.as_str()));
        create_opts.insert("session_handle_token", Value::from(session_token.as_str()));

        let create_req_path = rd_proxy
            .call::<_, _, OwnedObjectPath>("CreateSession", &(create_opts,))
            .map_err(|err| {
                PlatformError::Unsupported(format!("RemoteDesktop CreateSession failed: {err}"))
            })?;
        let session_path = match wait_for_portal_response(
            &conn,
            &mut sig_iter,
            create_req_path.as_str(),
            &stop_never,
            CREATE_SESSION_TIMEOUT,
        ) {
            Ok((0, results)) => extract_session_handle(&results).ok_or_else(|| {
                PlatformError::InputSimulation(
                    "RemoteDesktop CreateSession returned empty session_handle".to_owned(),
                )
            })?,
            Ok((code, _)) => {
                return Err(PlatformError::InputSimulation(format!(
                    "RemoteDesktop CreateSession rejected (code {code})"
                )));
            }
            Err(err) => return Err(PlatformError::InputSimulation(err)),
        };

        let Ok(session_obj) = zbus::zvariant::ObjectPath::try_from(session_path.as_str()) else {
            close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
            return Err(PlatformError::InputSimulation(
                "invalid RemoteDesktop session object path".to_owned(),
            ));
        };

        let token_path = super::default_portal_restore_token_path();
        let saved_token = if allow_saved_token {
            token_path
                .as_deref()
                .and_then(super::read_portal_restore_token_at)
        } else {
            None
        };

        let select_token = next_portal_token("rd_select");
        let mut select_opts: HashMap<&str, Value<'_>> = HashMap::new();
        select_opts.insert("handle_token", Value::from(select_token.as_str()));
        select_opts.insert("types", Value::from(REMOTE_DESKTOP_DEVICE_KEYBOARD));
        select_opts.insert(
            "persist_mode",
            Value::from(REMOTE_DESKTOP_PERSIST_UNTIL_REVOKED),
        );
        if let Some(ref tok) = saved_token {
            select_opts.insert("restore_token", Value::from(tok.as_str()));
        }

        let select_req_path = match rd_proxy
            .call::<_, _, OwnedObjectPath>("SelectDevices", &(session_obj.clone(), select_opts))
        {
            Ok(p) => p,
            Err(err) => {
                close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
                return Err(PlatformError::InputSimulation(format!(
                    "RemoteDesktop SelectDevices failed: {err}"
                )));
            }
        };
        if let Err(err) = match wait_for_portal_response(
            &conn,
            &mut sig_iter,
            select_req_path.as_str(),
            &stop_never,
            CREATE_SESSION_TIMEOUT,
        ) {
            Ok((0, _)) => Ok(()),
            Ok((code, _)) => Err(PlatformError::InputSimulation(format!(
                "RemoteDesktop SelectDevices rejected (code {code})"
            ))),
            Err(reason) => Err(PlatformError::InputSimulation(reason)),
        } {
            close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
            if saved_token.is_some() {
                if let Some(ref p) = token_path {
                    let _ = std::fs::remove_file(p);
                }
                return establish_remote_desktop_eis(false);
            }
            return Err(err);
        }

        let start_token = next_portal_token("rd_start");
        let mut start_opts: HashMap<&str, Value<'_>> = HashMap::new();
        start_opts.insert("handle_token", Value::from(start_token.as_str()));

        let start_req_path = match rd_proxy
            .call::<_, _, OwnedObjectPath>("Start", &(session_obj.clone(), "", start_opts))
        {
            Ok(p) => p,
            Err(err) => {
                close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
                return Err(PlatformError::InputSimulation(format!(
                    "RemoteDesktop Start failed: {err}"
                )));
            }
        };

        let start_results = match wait_for_portal_response(
            &conn,
            &mut sig_iter,
            start_req_path.as_str(),
            &stop_never,
            REMOTE_DESKTOP_START_TIMEOUT,
        ) {
            Ok((0, results)) => results,
            Ok((1, _)) => {
                close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
                return Err(PlatformError::InputSimulation(
                    "Wayland RemoteDesktop input permission was denied or cancelled".to_owned(),
                ));
            }
            Ok((code, _)) => {
                close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
                if saved_token.is_some() {
                    if let Some(ref p) = token_path {
                        let _ = std::fs::remove_file(p);
                    }
                    return establish_remote_desktop_eis(false);
                }
                return Err(PlatformError::InputSimulation(format!(
                    "RemoteDesktop Start rejected (code {code})"
                )));
            }
            Err(reason) => {
                close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
                return Err(PlatformError::InputSimulation(reason));
            }
        };
        drop(sig_iter);

        let granted_devices = extract_u32_result(&start_results, "devices").unwrap_or(0);
        if (granted_devices & REMOTE_DESKTOP_DEVICE_KEYBOARD) == 0 {
            close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
            return Err(PlatformError::InputSimulation(
                "Wayland RemoteDesktop session did not grant keyboard emulation permission"
                    .to_owned(),
            ));
        }

        if let (Some(path), Some(new_token)) = (
            token_path.as_deref(),
            extract_string_result(&start_results, "restore_token"),
        ) {
            let _ = super::write_portal_restore_token_at(path, &new_token);
        }

        let eis_opts: HashMap<&str, Value<'_>> = HashMap::new();
        let zbus_fd = match rd_proxy
            .call::<_, _, zbus::zvariant::OwnedFd>("ConnectToEIS", &(session_obj, eis_opts))
        {
            Ok(fd) => fd,
            Err(err) => {
                close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
                return Err(PlatformError::Unsupported(format!(
                    "RemoteDesktop ConnectToEIS failed: {err}"
                )));
            }
        };

        let std_fd = std::os::fd::OwnedFd::from(zbus_fd);
        let stream = std::os::unix::net::UnixStream::from(std_fd);
        let _ = stream.set_read_timeout(Some(EIS_IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(EIS_IO_TIMEOUT));

        let eis = match crate::ffi::eis::EisKeyboardSession::connect_and_bind(stream) {
            Ok(session) => session,
            Err(err) => {
                close_portal_object_best_effort(&conn, &session_path, PORTAL_SESSION_IFACE);
                return Err(PlatformError::InputSimulation(format!(
                    "EIS keyboard session handshake failed: {err}"
                )));
            }
        };

        Ok(CachedRemoteDesktopEis {
            conn,
            session_path,
            eis,
        })
    }

    pub(crate) fn send_wayland_portal_eis_steps(
        steps: &[crate::ffi::eis::EisKeyStep],
    ) -> Result<(), PlatformError> {
        let mut guard = CACHED_REMOTE_DESKTOP_EIS.lock().map_err(|_| {
            PlatformError::InputSimulation("Wayland EIS session mutex poisoned".to_owned())
        })?;

        if let Some(active) = guard.as_mut() {
            if active.eis.send_key_steps(steps).is_ok() {
                return Ok(());
            }
            *guard = None;
        }

        let mut fresh = establish_remote_desktop_eis(true)?;
        fresh.eis.send_key_steps(steps).map_err(|err| {
            PlatformError::InputSimulation(format!("Wayland EIS key injection failed: {err}"))
        })?;
        *guard = Some(fresh);
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn portal_counts_only_shortcuts_with_usable_triggers()
        -> Result<(), Box<dyn std::error::Error>> {
            let props = |value| HashMap::from([("trigger_description".to_owned(), value)]);
            let requested = [
                (
                    PORTAL_SHORTCUT_ID_TOGGLE,
                    HotkeyEventKind::TogglePanelPressed,
                    "Ctrl+F6",
                ),
                (
                    PORTAL_SHORTCUT_ID_QUEUE,
                    HotkeyEventKind::AdvancePasteQueuePressed,
                    "Ctrl+F9",
                ),
            ];
            for unusable in [
                HashMap::new(),
                props(OwnedValue::try_from(Value::from(""))?),
                props(OwnedValue::try_from(Value::from(" \t"))?),
                props(OwnedValue::from(0_u32)),
            ] {
                let bound = portal_bindings(vec![
                    (
                        PORTAL_SHORTCUT_ID_TOGGLE.to_owned(),
                        props(OwnedValue::try_from(Value::from("Ctrl+F6"))?),
                    ),
                    (PORTAL_SHORTCUT_ID_QUEUE.to_owned(), unusable.clone()),
                    (PORTAL_SHORTCUT_ID_PAUSE.to_owned(), unusable),
                ]);
                assert_eq!(
                    bound,
                    vec![(PORTAL_SHORTCUT_ID_TOGGLE.to_owned(), "Ctrl+F6".to_owned())]
                );
                let ids = bound.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>();
                let issues = evaluate_portal_bound_shortcuts(&requested, &ids, 0)?;
                assert_eq!(issues.len(), 1);
                assert_eq!(
                    issues[0].slot,
                    Some(HotkeyEventKind::AdvancePasteQueuePressed)
                );
            }
            Ok(())
        }
    }
}
