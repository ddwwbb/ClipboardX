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
    let register = |specs: [&str; 4]| -> Result<Box<dyn HotkeySubscription>, Box<dyn Error>> {
        let (tx, rx) = std::sync::mpsc::channel();
        let slots = cbx_platform_shared::GlobalHotkeySlots {
            toggle: specs[0].into(),
            compact: Some(specs[1].into()),
            pause: Some(specs[2].into()),
            queue_paste: Some(specs[3].into()),
            ..Default::default()
        };
        let sub = input.register_global_hotkeys(
            &slots,
            None,
            Arc::new(move |issue| {
                let _ = tx.send(issue);
            }),
        )?;
        if let Ok(issue) = rx.try_recv() {
            return Err(format!("unexpected registration issue: {issue:?}").into());
        }
        Ok(sub)
    };
    for cleared in 0..16 {
        let specs = std::array::from_fn(|i| {
            if cleared & (1 << i) == 0 {
                SPECS[i]
            } else {
                ""
            }
        });
        drop(register(specs)?);
        drop(register(SPECS)?);
    }
    let mut edited = SPECS;
    edited[0] = "Ctrl+Shift+F10";
    let sub = register(edited)?;
    let competitor = GlobalHotKeyManager::new()?;
    competitor.register(parse_hotkey(SPECS[0])?)?;
    drop(sub);
    for spec in edited {
        competitor.register(parse_hotkey(spec)?)?;
    }
    Ok(())
}
