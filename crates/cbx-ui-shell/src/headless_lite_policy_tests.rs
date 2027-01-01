//! Headless integration tests verifying `ProductPolicy::LITE` product reductions while
//! preserving persisted user files, color text recognition, and core clipboard workflows.

use std::cell::RefCell;
use std::rc::Rc;

use cbx_domain::{
    FilterTab, PasteActionMode, SettingsTab, ShortcutAction, SmartSubtype, VaultEntryDraft,
};
use cbx_host::test_support::{IsolatedTestDir, build_test_runtime, ingest_text};
use cbx_ui_core::test_support::{
    acquire_headless_ui_test_lock, click_debug_selector, redraw_headless,
};
use gpui_kit::{AppContext, Modifiers, Styled, TestAppContext, VisualTestContext, px, size};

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
    // Disabled ports must not initialize a vault, even through direct host calls.
    assert!(
        runtime
            .history()
            .init_vault_with_passphrase(b"KeepExistingVault#2026", false)
            .is_err()
    );
    assert!(
        runtime
            .history()
            .create_vault_entry(VaultEntryDraft::basic(
                "PersistedAccount",
                "alice@example.test",
                "Secret#2026",
                "retained on disk",
                false
            ))
            .is_err()
    );
    assert!(runtime.vault().reset_vault_session().is_err());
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

    // 1. The Lite filter bar omits both Accounts and Color.
    assert!(vcx.debug_bounds("tab-filter.accounts").is_none());
    assert!(vcx.debug_bounds("tab-filter.color").is_none());
    for visible_key in [
        "tab-filter.all",
        "tab-filter.favorites",
        "tab-filter.text",
        "tab-filter.image",
        "tab-filter.code",
        "tab-filter.files",
        "tab-filter.tokens",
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

    // 3. Keyboard navigation follows the visible strip.
    vcx.update(|window, cx| {
        history.update(cx, |panel, cx| {
            for expected in [
                FilterTab::Favorites,
                FilterTab::Text,
                FilterTab::Image,
                FilterTab::Code,
                FilterTab::Files,
                FilterTab::Tokens,
                FilterTab::All,
            ] {
                assert!(panel.dispatch_shortcut_action(
                    ShortcutAction::NextFilterTab,
                    false,
                    true,
                    window,
                    cx
                ));
                assert_eq!(panel.test_active_tab(), expected);
            }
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

    assert!(vcx.debug_bounds("toggle-tokens").is_some());
    for enabled in [false, true] {
        click_debug_selector(&mut vcx, "toggle-tokens", Modifiers::none());
        vcx.run_until_parked();
        redraw_headless(&mut vcx);
        assert_eq!(
            runtime.config().snapshot_config().portable.tokens_enabled,
            enabled
        );
    }

    // 5. No vault state is disclosed through the Lite projection.
    let snapshot = runtime.history().render_snapshot();
    assert!(!snapshot.vault_exists && !snapshot.vault_unlocked && !snapshot.vault_has_passphrase);

    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn lite_policy_disables_screen_color_picker_entry_while_keeping_color_text_recognition(
    cx: &mut TestAppContext,
) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("lite_policy_color_picker_disabled");
    let runtime = build_test_runtime(&dir).expect("bootstrap isolated runtime");
    runtime.config().update_config(|c| {
        c.window.is_compact_mode = false;
        c.portable.paste_mode = PasteActionMode::CopyOnly;
        c.portable.smooth_collapse_animation = false;
    });
    ingest_text(&runtime, "plain-text-entry", "Notes", 1_700_610_001_000);
    ingest_text(&runtime, "#2563EB", "Figma", 1_700_610_002_000);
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

    // 1. Toolbox omits screen color picker button under Lite.
    click_debug_selector(&mut vcx, "topbar-toolbox-btn", Modifiers::none());
    redraw_headless(&mut vcx);
    assert!(vcx.debug_bounds("topbar-color-picker-btn").is_none());
    click_debug_selector(&mut vcx, "topbar-toolbox-btn", Modifiers::none());
    redraw_headless(&mut vcx);

    // 2. A previously selected Color tab falls back to All without losing color recognition.
    vcx.update(|window, cx| {
        history.update(cx, |panel, cx| {
            panel.test_switch_filter_tab(FilterTab::Color, cx);
            assert_eq!(panel.test_active_tab(), FilterTab::All);
        });
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_visible_row_count()), 2);
    let first = vcx
        .read(|cx| history.read(cx).test_first_clip_summary())
        .expect("color clip summary");
    assert_eq!(first.preview_text, "#2563EB");
    assert_eq!(first.subtype, SmartSubtype::Color);

    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn lite_policy_disables_in_app_updater_ui_and_runtime_operations(cx: &mut TestAppContext) {
    use cbx_domain::UpdateReleaseInfo;
    use cbx_host::runtime::UpdateState;

    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("lite_policy_updater_disabled");
    let sample_release = UpdateReleaseInfo {
        version: "9.9.9".to_owned(),
        published_at: "2026-12-31T00:00:00Z".to_owned(),
        release_url: "https://github.com/GXSZone/ClipboardX/releases/tag/v9.9.9".to_owned(),
        notes: "### Test release\n- Synthetic release note".to_owned(),
        download_url: "https://example.invalid/ClipboardX-9.9.9.zip".to_owned(),
        sha256_hex: "a".repeat(64),
        signature_hex: "b".repeat(128),
    };
    // Even if a fresh pending_update.json exists on disk, Lite startup stays Idle.
    cbx_host::runtime::save_or_clear_pending_update(&dir.path(), Some(&sample_release));
    let runtime = build_test_runtime(&dir).expect("bootstrap isolated runtime");
    assert!(
        matches!(runtime.update_status(), UpdateState::Idle),
        "Lite startup must not load pending_update.json into UpdateState::Available"
    );

    // Manual check, download, and apply are all strict no-ops under Lite.
    runtime.check_updates_manual();
    assert!(matches!(runtime.update_status(), UpdateState::Idle));
    runtime.download_update_async(sample_release.clone());
    assert!(matches!(runtime.update_status(), UpdateState::Idle));
    assert_eq!(
        runtime.apply_staged_update_and_handoff().ok(),
        Some(false),
        "apply_staged_update_and_handoff must fail closed to false under Lite"
    );

    // Even if an Available state is injected in memory, Lite UI suppresses update cards and switches.
    runtime.test_set_update_status(UpdateState::Available(sample_release));
    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(860.0), px(620.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let workspace = ws_slot.borrow_mut().take().expect("mount workspace");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);

    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_settings(Some(SettingsTab::AboutUpdates), window, cx);
        });
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);

    assert!(
        vcx.debug_bounds("about-release-notes-summary-well")
            .is_none()
    );
    assert!(vcx.debug_bounds("toggle-bg-update").is_none());
    assert!(vcx.debug_bounds("about-channel-seg-0").is_none());
    assert!(vcx.debug_bounds("about-copy-diagnostics-btn").is_some());
    assert!(vcx.debug_bounds("about-open-logs-btn").is_some());

    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn paper_theme_rows_select_light_and_dark_independently(cx: &mut TestAppContext) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("lite_paper_themes");
    let runtime = build_test_runtime(&dir).expect("bootstrap isolated runtime");
    runtime.config().update_config(|c| {
        c.window.is_compact_mode = false;
        c.portable.smooth_collapse_animation = false;
    });

    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(860.0), px(640.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let workspace = ws_slot.borrow_mut().take().expect("mount workspace");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_settings(Some(SettingsTab::AppearanceTheme), window, cx)
        });
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    let mut right = [px(0.); 2];
    for &id in cbx_domain::ThemeId::ALL {
        let selector = id.display_name();
        let bounds = vcx.debug_bounds(selector).expect("visible preset");
        let row = usize::from(id.is_dark());
        assert!(bounds.left() >= right[row] && bounds.right() <= px(860.));
        assert!(bounds.size.width >= px(50.) && bounds.bottom() <= px(640.));
        right[row] = bounds.right();
    }
    click_debug_selector(
        &mut vcx,
        cbx_domain::ThemeId::PineLight.display_name(),
        Modifiers::none(),
    );
    redraw_headless(&mut vcx);
    click_debug_selector(
        &mut vcx,
        cbx_domain::ThemeId::BerryDark.display_name(),
        Modifiers::none(),
    );
    redraw_headless(&mut vcx);
    let cfg = runtime.config().snapshot_config();
    assert_eq!(cfg.portable.theme_mode, cbx_domain::ThemeMode::System);
    assert_eq!(
        cbx_ui_primitives::resolve_theme_id(&cfg, gpui_kit::WindowAppearance::Light),
        cbx_domain::ThemeId::PineLight
    );
    assert_eq!(
        cbx_ui_primitives::resolve_theme_id(&cfg, gpui_kit::WindowAppearance::Dark),
        cbx_domain::ThemeId::BerryDark
    );
    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn independent_font_scale_controls_and_shortcuts_adjust_without_resizing_window(
    cx: &mut TestAppContext,
) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("lite_independent_font_scale");
    let runtime = build_test_runtime(&dir).expect("bootstrap isolated runtime");
    runtime.config().update_config(|c| {
        c.window.is_compact_mode = false;
        c.portable.smooth_collapse_animation = false;
    });
    let initial_dual_w = runtime.config().snapshot_config().effective_dual_width();

    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(860.0), px(640.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let workspace = ws_slot.borrow_mut().take().expect("mount workspace");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // 1. History shortcuts increase, decrease, and reset independent font_scale_percent.
    vcx.update(|window, cx| {
        history.update(cx, |panel, cx| {
            assert!(panel.dispatch_shortcut_action(
                ShortcutAction::FontScaleIncrease,
                false,
                true,
                window,
                cx
            ));
            assert!(panel.dispatch_shortcut_action(
                ShortcutAction::FontScaleIncrease,
                false,
                true,
                window,
                cx
            ));
        });
    });
    assert_eq!(
        runtime
            .config()
            .snapshot_config()
            .normalized_font_scale_percent(),
        110
    );
    assert_eq!(
        runtime.config().snapshot_config().effective_dual_width(),
        initial_dual_w
    );
    let chords = if runtime.shell().capabilities().primary_modifier_is_command {
        ["cmd-=", "cmd-+", "cmd--", "cmd-0"]
    } else {
        ["ctrl-=", "ctrl-+", "ctrl--", "ctrl-0"]
    };
    click_debug_selector(&mut vcx, "topbar-search-box", Modifiers::none());
    redraw_headless(&mut vcx);
    vcx.simulate_input("f");
    vcx.run_until_parked();
    assert!(vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)));
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_search_query_str().to_owned()),
        "f"
    );
    let scale = || {
        runtime
            .config()
            .snapshot_config()
            .normalized_font_scale_percent()
    };
    for chord in chords {
        vcx.simulate_keystrokes(chord);
        assert_eq!(scale(), 110, "{chord} must yield to search");
    }
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    click_debug_selector(&mut vcx, "topbar-search-box", Modifiers::none());
    redraw_headless(&mut vcx);
    for (chord, expected) in chords.into_iter().zip([115, 120, 115, 100]) {
        vcx.simulate_keystrokes(chord);
        assert_eq!(scale(), expected, "{chord} in empty search");
    }
    vcx.simulate_keystrokes(chords[0]);
    vcx.simulate_keystrokes(chords[0]);
    assert_eq!(scale(), 110);

    vcx.update(|window, cx| {
        history.update(cx, |panel, cx| {
            assert!(panel.dispatch_shortcut_action(
                ShortcutAction::FontScaleDecrease,
                false,
                true,
                window,
                cx
            ));
        });
    });
    assert_eq!(
        runtime
            .config()
            .snapshot_config()
            .normalized_font_scale_percent(),
        105
    );

    vcx.update(|window, cx| {
        history.update(cx, |panel, cx| {
            assert!(panel.dispatch_shortcut_action(
                ShortcutAction::FontScaleReset,
                false,
                true,
                window,
                cx
            ));
        });
    });
    assert_eq!(
        runtime
            .config()
            .snapshot_config()
            .normalized_font_scale_percent(),
        100
    );

    // Settings keeps both steppers visible and previews the current body size.
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_settings(Some(SettingsTab::AppearanceTheme), window, cx);
        });
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);

    assert!(vcx.debug_bounds("font-scale-card").is_some());
    assert!(vcx.debug_bounds("font-scale-live-preview").is_some());
    assert!(vcx.debug_bounds("ui-font-scale-seg-0").is_none());
    assert!(vcx.debug_bounds("ui-font-scale-seg-4").is_none());
    assert!(vcx.debug_bounds("ui-scale-preset-seg-0").is_none());
    assert_eq!(
        runtime
            .config()
            .snapshot_config()
            .scaled_font_px(cbx_domain::DsType::BODY_PX),
        12.
    );
    for controls in [
        [
            "font-scale-dec",
            "font-scale-value",
            "font-scale-inc",
            "font-scale-reset",
        ],
        [
            "ui-scale-dec",
            "ui-scale-value",
            "ui-scale-inc",
            "ui-scale-reset",
        ],
    ] {
        let mut right = px(0.);
        for selector in controls {
            let bounds = vcx.debug_bounds(selector).expect("stepper control");
            assert!(bounds.left() >= right);
            assert!(bounds.size.width > px(0.));
            right = bounds.right();
        }
    }
    click_debug_selector(&mut vcx, "font-scale-dec", Modifiers::none());
    redraw_headless(&mut vcx);
    assert_eq!(
        runtime
            .config()
            .snapshot_config()
            .normalized_font_scale_percent(),
        95
    );
    for _ in 0..7 {
        click_debug_selector(&mut vcx, "font-scale-inc", Modifiers::none());
        redraw_headless(&mut vcx);
    }
    assert_eq!(
        runtime
            .config()
            .snapshot_config()
            .normalized_font_scale_percent(),
        130
    );
    assert!(vcx.debug_bounds("font-scale-reset").is_some());

    click_debug_selector(&mut vcx, "font-scale-inc", Modifiers::none());
    redraw_headless(&mut vcx);
    assert_eq!(
        runtime
            .config()
            .snapshot_config()
            .normalized_font_scale_percent(),
        135
    );

    click_debug_selector(&mut vcx, "font-scale-reset", Modifiers::none());
    redraw_headless(&mut vcx);
    assert_eq!(
        runtime
            .config()
            .snapshot_config()
            .normalized_font_scale_percent(),
        100
    );
    assert_eq!(
        runtime.config().snapshot_config().effective_dual_width(),
        initial_dual_w
    );

    // Scroll the second card clear of the window's lower inset before testing its controls.
    let position = vcx
        .debug_bounds("font-scale-card")
        .expect("font row")
        .center();
    vcx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position,
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-160.))),
                ..Default::default()
            }),
            cx,
        );
    });
    redraw_headless(&mut vcx);
    for (button, percent) in [
        ("ui-scale-dec", 95),
        ("ui-scale-inc", 100),
        ("ui-scale-inc", 105),
        ("ui-scale-reset", 100),
    ] {
        assert!(vcx.debug_bounds(button).expect("scale button").bottom() < px(640.));
        click_debug_selector(&mut vcx, button, Modifiers::none());
        redraw_headless(&mut vcx);
        let config = runtime.config().snapshot_config();
        assert_eq!(config.normalized_ui_scale_percent(), percent);
        assert_eq!(config.normalized_font_scale_percent(), 100);
    }

    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn token_entry_is_separate_from_history_filters_in_both_layouts(cx: &mut TestAppContext) {
    let _guard = acquire_headless_ui_test_lock();
    cx.update(gpui_kit::init);
    for (compact, width) in [(true, 288.), (false, 820.)] {
        let dir = IsolatedTestDir::new("token-entry-layout");
        let runtime = build_test_runtime(&dir).expect("isolated runtime");
        runtime.config().update_config(|cfg| {
            cfg.window.is_compact_mode = compact;
        });
        let rt = runtime.clone();
        let handle = cx.open_window(size(px(width), px(540.)), move |window, cx| {
            let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
            gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        redraw_headless(&mut vcx);
        let original = vcx
            .debug_bounds("tab-filter.tokens")
            .expect("history token tab");
        for selector in ["tab-filter.tokens", "tab-filter.files"] {
            let files = vcx.debug_bounds("tab-filter.files").expect("Files");
            let token = vcx.debug_bounds("tab-filter.tokens").expect("Tokens");
            assert!(
                token.left() >= files.right() + px(6.),
                "separate token button: {files:?} {token:?}"
            );
            assert!(token.right() <= px(width));
            assert_eq!(token.center().y, files.center().y);
            assert_eq!(token.size.height, files.size.height);
            assert!(
                token.size.width >= px(24.) && token.size.width <= px(34.),
                "compact key-icon button: {files:?} {token:?}"
            );
            assert_eq!(original, token, "switching tabs must not move the strip");
            click_debug_selector(&mut vcx, selector, Modifiers::none());
            vcx.run_until_parked();
            redraw_headless(&mut vcx);
            assert_eq!(
                vcx.debug_bounds("token-add-0").is_some(),
                selector == "tab-filter.tokens"
            );
            assert!(vcx.debug_bounds("token-pass").is_none());
            if selector == "tab-filter.tokens" {
                assert_eq!(vcx.debug_bounds("token-detail-pane").is_some(), !compact);
                assert!(vcx.debug_bounds("btn-compact").is_some());
                assert!(vcx.debug_bounds("token-find").is_some());
                click_debug_selector(&mut vcx, "token-empty-add-0", Modifiers::none());
                vcx.run_until_parked();
                redraw_headless(&mut vcx);
                assert!(vcx.debug_bounds("token-label").is_some());
                assert_eq!(vcx.debug_bounds("tab-filter.tokens"), Some(original));
                assert_eq!(vcx.debug_bounds("token-detail-pane").is_some(), !compact);
            }
        }
        runtime.shell().shutdown_gracefully();
        runtime.history().shutdown();
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn history_background_matches_preview_with_and_without_rows(cx: &mut TestAppContext) {
    use cbx_domain::ThemeMode::{AlwaysDark, AlwaysLight};
    let _guard = acquire_headless_ui_test_lock();
    cx.update(gpui_kit::init);
    for (compact, mode, vibrancy, alpha) in [
        (false, AlwaysLight, true, 0.64),
        (false, AlwaysDark, true, 0.64),
        (true, AlwaysLight, true, 0.64),
        (true, AlwaysDark, true, 0.64),
        (false, AlwaysLight, false, 1.0),
    ] {
        let dir = IsolatedTestDir::new("history-pane-background");
        let runtime = build_test_runtime(&dir).expect("isolated runtime");
        runtime.config().update_config(|cfg| {
            cfg.window.is_compact_mode = compact;
            cfg.portable.window_vibrancy = vibrancy;
            cfg.portable.theme_mode = mode;
            cfg.portable.smooth_collapse_animation = false;
        });
        ingest_text(&runtime, "history surface", "Notes", 1_700_600_001_000);
        runtime.history().sync_barrier().expect("history ready");
        let rt = runtime.clone();
        let width = if compact { 300. } else { 820. };
        let handle = cx.open_window(size(px(width), px(540.)), move |window, cx| {
            let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
            gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        redraw_headless(&mut vcx);
        for has_rows in [true, false] {
            if !has_rows {
                click_debug_selector(&mut vcx, "tab-filter.favorites", Modifiers::none());
                vcx.run_until_parked();
                redraw_headless(&mut vcx);
            }
            assert_eq!(vcx.debug_bounds("clip-row-ix-0").is_some(), has_rows);
            let list = vcx
                .debug_bounds("history-list-surface")
                .expect("history surface");
            let preview = vcx.debug_bounds("history-preview-surface");
            assert_eq!(preview.is_some(), !compact);
            vcx.update(|window, _| {
                let quads = window.painted_quads();
                let pane_fill = |bounds: gpui_kit::Bounds<gpui_kit::Pixels>| {
                    let scaled = bounds.scale(window.scale_factor());
                    // GPUI splits rounded fills into an interior and disjoint edge strips.
                    let mut fills = quads.iter().filter(|q| q.bounds == scaled).filter_map(|q| {
                        let color = q.background.as_solid().filter(|c| c.a > 0.0)?;
                        Some((color, scaled.intersect(&q.content_mask.bounds)))
                    });
                    let (fill, first) = fills.next().expect("full pane background");
                    let mut regions = vec![first];
                    for (color, region) in fills {
                        assert_eq!(color, fill);
                        assert!(
                            regions.iter().all(|r| r.intersect(&region).is_empty()),
                            "pane background painted twice"
                        );
                        regions.push(region);
                    }
                    // Count physical pixels between shared mask edges, which can be fractional.
                    let area: f32 = regions
                        .iter()
                        .map(|r| {
                            (r.right().0.round() - r.left().0.round())
                                * (r.bottom().0.round() - r.top().0.round())
                        })
                        .sum();
                    assert_eq!(area, scaled.size.width.0 * scaled.size.height.0);
                    fill
                };
                let fill = pane_fill(list);
                assert!((fill.a - alpha).abs() < 0.001, "{fill:?}");
                if let Some(preview) = preview {
                    assert_eq!(fill, pane_fill(preview));
                }
            });
        }
        runtime.shell().shutdown_gracefully();
        runtime.history().shutdown();
    }
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn drawer_keeps_search_controls_and_first_row_stationary(cx: &mut TestAppContext) {
    let _guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("drawer-search-bounds");
    let runtime = build_test_runtime(&dir).expect("isolated runtime");
    runtime.config().update_config(|cfg| {
        cfg.window.is_compact_mode = false;
        cfg.portable.window_vibrancy = true;
        cfg.window.remembered_slim_width = Some(350.0);
        cfg.window.remembered_dual_width = Some(820.0);
    });
    ingest_text(&runtime, "test 1", "Notes", 1_700_600_001_000);
    runtime.history().sync_barrier().expect("history ready");
    cx.update(gpui_kit::init);
    let mounted = Rc::new(RefCell::new(None));
    let slot = mounted.clone();
    let rt = runtime.clone();
    let handle = cx.open_window(size(px(820.), px(540.)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *slot.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let workspace = mounted.borrow_mut().take().expect("workspace");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());
    click_debug_selector(&mut vcx, "topbar-search-box", Modifiers::none());
    vcx.simulate_keystrokes("1");
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    let selectors = [
        "topbar-search-box",
        "topbar-toolbox-btn",
        "btn-compact",
        "clip-row-ix-0",
        "topbar-listening-status-pill",
    ];
    let initial = selectors.map(|s| vcx.debug_bounds(s).expect(s));
    for (slim, open) in [
        (true, Some(1.0)),
        (true, Some(0.55)),
        (true, Some(0.02)),
        (true, None),
        (false, Some(0.0)),
        (false, Some(0.8)),
        (false, None),
    ] {
        vcx.update(|window, cx| {
            history.update(cx, |h, cx| {
                if h.is_slim() != slim {
                    h.apply_slim_mode(slim, window, cx);
                }
                h.set_drawer_transition(
                    open.map(|open| cbx_ui_history::DrawerTransitionVisual {
                        open,
                        current_w: 350.0 + 470.0 * open,
                        slim_w: 350.,
                        dual_w: 820.,
                    }),
                    cx,
                );
            })
        });
        redraw_headless(&mut vcx);
        for (selector, before) in selectors.into_iter().zip(initial) {
            let after = vcx.debug_bounds(selector).expect(selector);
            assert_eq!(before.origin, after.origin, "{selector}, open={open:?}");
            if selector != "clip-row-ix-0" {
                assert_eq!(before.size, after.size, "{selector}, open={open:?}");
            }
        }
        assert!(vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)));
    }
    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}
