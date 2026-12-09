#![cfg(target_os = "linux")]

use std::error::Error;
use std::process::Command;
use std::sync::Arc;

use cbx_platform_linux::LinuxX11InputBackend;
use cbx_platform_shared::{HotkeySubscription, InputBackend, parse_hotkey};
use global_hotkey::GlobalHotKeyManager;

const ISOLATED_DISPLAY: &str = "CBX_TEST_X11_HOTKEY_REBIND";
const SPECS: [&str; 4] = [
    "Ctrl+Shift+F6",
    "Ctrl+Shift+F7",
    "Ctrl+Shift+F8",
    "Ctrl+Shift+F9",
];

#[test]
#[ignore = "requires xvfb-run and xauth for an isolated X11 server"]
fn x11_releases_grabs_before_immediate_rebind() -> Result<(), Box<dyn Error>> {
    if std::env::var_os(ISOLATED_DISPLAY).is_none() {
        let output = Command::new("xvfb-run")
            .args(["-a", "-s", "-nolisten tcp"])
            .arg(std::env::current_exe()?)
            .args([
                "--ignored",
                "--exact",
                "x11_releases_grabs_before_immediate_rebind",
            ])
            .env(ISOLATED_DISPLAY, "1")
            .output()?;
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return Ok(());
    }

    let input = LinuxX11InputBackend::new();
    let register = |specs: [&str; 4]| -> Result<Box<dyn HotkeySubscription>, _> {
        input.register_hotkeys_with_queue(
            specs[0],
            specs[1],
            specs[2],
            Some(specs[3]),
            None,
            Arc::new(|issue| panic!("unexpected registration issue: {issue:?}")),
        )
    };
    let mut sub = register(SPECS)?;
    for cleared in 1..16 {
        sub.close()?;
        drop(sub);
        sub = register(std::array::from_fn(|i| {
            if cleared & (1 << i) == 0 {
                SPECS[i]
            } else {
                ""
            }
        }))?;
    }
    sub.close()?;
    drop(sub);

    let mut sub = register(SPECS)?;
    sub.close()?;
    drop(sub);
    let mut edited = SPECS;
    edited[0] = "Ctrl+Shift+F10";
    let mut sub = register(edited)?;
    let competitor = GlobalHotKeyManager::new()?;
    competitor.register(parse_hotkey(SPECS[0])?)?;
    sub.close()?;
    drop(sub);
    for spec in edited {
        competitor.register(parse_hotkey(spec)?)?;
    }
    Ok(())
}
