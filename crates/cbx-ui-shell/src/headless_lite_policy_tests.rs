//! Headless integration tests verifying `ProductPolicy::LITE` product reductions while
//! preserving persisted user files, color text recognition, and core clipboard workflows.

use std::cell::RefCell;
use std::rc::Rc;

use cbx_domain::{FilterTab, PasteActionMode, SettingsTab, ShortcutAction, VaultEntryDraft};
use cbx_host::test_support::{IsolatedTestDir, build_test_runtime, ingest_text};
use cbx_ui_core::test_support::{acquire_headless_ui_test_lock, redraw_headless};
use gpui_kit::{AppContext, Styled, TestAppContext, VisualTestContext, px, size};

use crate::AppWorkspaceView;

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn lite_policy_hides_password_vault_ui_navigation_and_shortcuts_while_preserving_disk_data(
    cx: &mut TestAppContext,
) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("lite_policy_vault_hidden");
    let runtime = build_test_runtime(&dir).expect("bootstrap isolated runtime");
    runtime.config().update_config(|c| {
        c.window.is_compact_mode = false;
        c.portable.paste_mode = PasteActionMode::CopyOnly;
        c.portable.smooth_collapse_animation = false;
    });
    ingest_text(&runtime, "plain-note", "Notes", 1_700_600_001_000);
    // Pre-existing encrypted vault data on disk must remain readable by storage/engine layers
    // even while the Lite UI hides every vault entry point.
    assert!(
        runtime
            .history()
            .init_vault_with_passphrase(b"KeepExistingVault#2026", false)
            .is_ok()
    );
    assert!(
        runtime
            .history()
            .create_vault_entry(VaultEntryDraft::basic(
                "PersistedAccount",
                "alice@example.test",
                "Secret#2026",
                "retained on disk",
                false,
            ))
            .is_ok()
    );
    let _ = runtime.history().sync_barrier();

    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(820.0), px(540.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let workspace = ws_slot.borrow_mut().take().expect("mount workspace");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // 1. Filter bar hides Accounts and keeps the 7 non-vault tabs (including Color).
    assert!(vcx.debug_bounds("tab-filter.accounts").is_none());
    for visible_key in [
        "tab-filter.all",
        "tab-filter.favorites",
        "tab-filter.text",
        "tab-filter.image",
        "tab-filter.code",
        "tab-filter.color",
        "tab-filter.files",
    ] {
        assert!(
            vcx.debug_bounds(visible_key).is_some(),
            "Lite filter strip must retain {visible_key}"
        );
    }

    // 2. Direct switch to Accounts and NewVaultEntry shortcut normalize/block cleanly.
    vcx.update(|window, cx| {
        history.update(cx, |panel, cx| {
            panel.test_switch_filter_tab(FilterTab::Accounts, cx);
            assert_eq!(panel.test_active_tab(), FilterTab::All);
            assert!(
                !panel.dispatch_shortcut_action(
                    ShortcutAction::NewVaultEntry,
                    false,
                    true,
                    window,
                    cx
                ),
                "NewVaultEntry must be blocked under Lite"
            );
            assert_eq!(panel.test_active_tab(), FilterTab::All);
        });
    });

    // 3. Cycling forward across all 7 tabs never lands on Accounts.
    vcx.update(|window, cx| {
        history.update(cx, |panel, cx| {
            for _ in 0..7 {
                assert!(panel.dispatch_shortcut_action(
                    ShortcutAction::NextFilterTab,
                    false,
                    true,
                    window,
                    cx
                ));
                assert_ne!(panel.test_active_tab(), FilterTab::Accounts);
            }
            assert_eq!(panel.test_active_tab(), FilterTab::All);
        });
    });

    // 4. Settings sidebar hides AccountVault and requesting it normalizes to GeneralPaste.
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_settings(Some(SettingsTab::AccountVault), window, cx);
        });
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    let settings = vcx
        .read(|cx| workspace.read(cx).test_settings())
        .expect("settings view mounted");
    assert_eq!(
        vcx.read(|cx| settings.read(cx).active_tab),
        SettingsTab::GeneralPaste
    );
    assert!(
        vcx.debug_bounds("settings-nav-settings.nav.account_vault")
            .is_none()
    );
    assert!(
        vcx.debug_bounds("settings-nav-settings.nav.privacy_filter")
            .is_some()
    );

    // 5. Underlying vault database remains intact on disk.
    assert!(runtime.history().render_snapshot().vault_exists);

    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}
