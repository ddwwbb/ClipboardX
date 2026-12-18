//! Headless GPUI regression tests for search input focus, drawer layout transitions,
//! and slim-mode external context menu row-anchor locking and dwell handover.

use std::cell::RefCell;
use std::rc::Rc;

use cbx_model::{PasteActionMode, SettingsTab};
use cbx_shell_fsm::SearchFocusTrigger;
use gpui_kit::{AppContext, Modifiers, Styled, TestAppContext, VisualTestContext, point, px, size};

use crate::headless_ui_tests::{
    IsolatedTestDir, acquire_headless_ui_test_lock, build_test_runtime, click_debug_selector,
    ingest_text, redraw_headless,
};
use crate::shell::AppWorkspaceView;

#[gpui_kit::test]
fn counterexample_headless_search_opt_in_focus_and_slim_context_anchor_lock(
    cx: &mut TestAppContext,
) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("search_focus_and_slim_ctx_anchor");
    let Some(runtime) = build_test_runtime(&dir) else {
        return;
    };
    let prior_clip = runtime.platform.read_clipboard_snapshot().ok().flatten();
    runtime.update_config(|c| {
        c.is_compact_mode = true;
        c.paste_mode = PasteActionMode::CopyOnly;
        c.smooth_collapse_animation = false;
    });

    ingest_text(&runtime, "row-zero-clip", "Notes", 1_700_000_001_000);
    ingest_text(&runtime, "row-one-clip", "Editor", 1_700_000_002_000);
    ingest_text(&runtime, "row-two-clip", "Browser", 1_700_000_003_000);

    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(360.0), px(540.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let Some(workspace) = ws_slot.borrow_mut().take() else {
        return;
    };
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // 1. Default open state must immediately focus the search input for direct typing.
    let focused_on_boot =
        vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx));
    assert!(
        focused_on_boot,
        "search input must claim keyboard focus automatically on panel creation"
    );

    // 2. Hiding blurs search back to panel root; explicit left-click on `topbar-search-box`
    //    re-focuses search cleanly.
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| h.focus_panel_host(window, cx));
    });
    redraw_headless(&mut vcx);
    let focused_after_hide =
        vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx));
    assert!(
        !focused_after_hide,
        "hiding panel must blur search input back to panel root"
    );

    click_debug_selector(&mut vcx, "topbar-search-box", Modifiers::none());
    redraw_headless(&mut vcx);
    let focused_after_click =
        vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx));
    assert!(
        focused_after_click,
        "explicit pointer click on search bar must focus search input"
    );

    // 3. Explicit shortcut trigger (`Ctrl/Cmd+F`) focuses search, and pressing `Esc` to clear a
    //    non-empty search query clears both the query text and the search input focus.
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| {
            h.focus_for_trigger(SearchFocusTrigger::ExplicitShortcut, window, cx);
        });
    });
    redraw_headless(&mut vcx);
    assert!(vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)));

    vcx.simulate_input("Editor");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_search_query_str().to_owned()),
        ""
    );
    assert!(
        !vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)),
        "clearing search via Escape must return focus to panel root"
    );

    // 4. Returning from Settings restores immediate search focus, while dismissing an inline modal
    //    returns focus to panel root so item shortcuts remain responsive when a query exists.
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_settings(Some(SettingsTab::GeneralPaste), window, cx);
        });
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert!(
        vcx.read(|cx| workspace.read(cx).is_on_settings()),
        "opening Settings from slim panel must finish entering Settings before exit"
    );
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.exit_settings(window, cx);
        });
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert!(
        !vcx.read(|cx| workspace.read(cx).is_on_settings()),
        "exiting Settings must return workspace to History"
    );
    let focused_after_settings =
        vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx));
    assert!(
        focused_after_settings,
        "exiting Settings must restore keyboard focus to search input"
    );

    if let Some(top_id) = vcx.read(|cx| history.read(cx).test_first_clip_id()) {
        vcx.update(|window, cx| {
            history.update(cx, |h, cx| {
                h.test_open_tag_modal_for_clip(top_id, window, cx)
            });
        });
        redraw_headless(&mut vcx);
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        redraw_headless(&mut vcx);
        let focused_after_modal =
            vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx));
        assert!(
            !focused_after_modal,
            "dismissing an inline modal must not push focus into search input"
        );
    }

    // 5. Slim external context menu anchor locks row highlight until >= 200ms dwell switches row
    //    and emits the target row's hover preview request.
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| {
            h.apply_slim_mode(true, window, cx);
            h.set_external_context_anchor_row(Some(0), cx);
        });
    });
    redraw_headless(&mut vcx);
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_external_context_anchor_row()),
        Some(0)
    );

    let switched_req = vcx
        .update(|_, cx| history.update(cx, |h, cx| h.apply_external_context_hover_switch(2, cx)));
    assert!(
        switched_req.is_some_and(|req| req.row_index == 2 && !req.immediate),
        "expected dwell handover to row 2 to produce non-immediate hover preview request"
    );
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(2));
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_external_context_anchor_row()),
        None
    );

    if let Some(prev) = prior_clip {
        let _ = runtime.platform.write_clipboard(&prev);
    }
    runtime.shutdown_gracefully();
    runtime.engine.shutdown();
}

#[gpui_kit::test]
fn history_panel_new_does_not_resync_already_synced_component_theme(cx: &mut TestAppContext) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("history_no_resync_theme");
    let Some(runtime) = build_test_runtime(&dir) else {
        return;
    };
    let sentinel = gpui_kit::Hsla {
        h: 0.33,
        s: 0.77,
        l: 0.44,
        a: 0.91,
    };

    cx.update(gpui_kit::init);
    let caret_slot: Rc<RefCell<Option<gpui_kit::Hsla>>> = Rc::new(RefCell::new(None));
    let caret_capture = Rc::clone(&caret_slot);
    let rt = Rc::clone(&runtime);
    let _handle = cx.open_window(size(px(680.0), px(420.0)), move |window, cx| {
        gpui_kit::component::Theme::global_mut(cx).caret = sentinel;
        let view = cx.new(|cx| crate::history::HistoryPanel::new(rt, Rc::new(|_| {}), window, cx));
        *caret_capture.borrow_mut() = Some(gpui_kit::component::Theme::global(cx).caret);
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });

    assert_eq!(
        *caret_slot.borrow(),
        Some(sentinel),
        "HistoryPanel::new must rely on AppWorkspaceView's prior sync_component_theme instead of re-invoking ComponentTheme::change"
    );

    runtime.shutdown_gracefully();
    runtime.engine.shutdown();
}

#[gpui_kit::test]
fn counterexample_headless_ctrl_t_pins_to_screen_ctrl_p_pins_top_and_ctrl_s_favorites_with_toast(
    cx: &mut TestAppContext,
) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("ctrl_t_p_s_chord_alignment");
    let Some(runtime) = build_test_runtime(&dir) else {
        return;
    };
    let is_cmd = runtime.capabilities().primary_modifier_is_command;
    let (chord_c, chord_t, chord_p, chord_s, badge_c, badge_t, badge_p, badge_s) = if is_cmd {
        ("cmd-c", "cmd-t", "cmd-p", "cmd-s", "⌘C", "⌘T", "⌘P", "⌘S")
    } else {
        (
            "ctrl-c", "ctrl-t", "ctrl-p", "ctrl-s", "^C", "^T", "^P", "^S",
        )
    };

    ingest_text(&runtime, "sticker-target-clip", "Editor", 1_700_000_020_000);
    let _ = runtime.engine.cas_thumb_bytes();

    cx.update(gpui_kit::init);
    let requests: Rc<RefCell<Vec<crate::view_types::PanelRequest>>> =
        Rc::new(RefCell::new(Vec::new()));
    let req_sink = Rc::clone(&requests);
    let panel_slot: Rc<RefCell<Option<gpui_kit::Entity<crate::history::HistoryPanel>>>> =
        Rc::new(RefCell::new(None));
    let panel_capture = Rc::clone(&panel_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(760.0), px(480.0)), move |window, cx| {
        cbx_ui_primitives::sync_component_theme(
            &cbx_ui_primitives::ThemePalette::resolve_for_config(
                &rt.snapshot_config(),
                window.appearance(),
            ),
            Some(window),
            cx,
        );
        let view = cx.new(|cx| {
            let p = crate::history::HistoryPanel::new(
                rt,
                Rc::new(move |req| req_sink.borrow_mut().push(req)),
                window,
                cx,
            );
            p.focus_for_trigger(SearchFocusTrigger::PanelSummonOrRestore, window, cx);
            p
        });
        *panel_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let Some(history) = panel_slot.borrow_mut().take() else {
        return;
    };
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);

    let first_clip = vcx.read(|cx| history.read(cx).test_first_clip_summary());
    assert!(first_clip.is_some());
    let Some(clip) = first_clip else {
        return;
    };

    // 1. Verify context menu shortcut badges match the unified T/P/S contract in both slim & dual menus.
    let built_menu = vcx.read(|cx| history.read(cx).build_context_menu_for_row(0));
    assert!(built_menu.is_some());
    if let Some(menu) = built_menu {
        let find_shortcut = |id: &str| -> Option<String> {
            menu.sections
                .iter()
                .flat_map(|sec| sec.items().iter())
                .find(|item| item.id == id)
                .and_then(|item| item.shortcut.clone())
        };
        assert_eq!(find_shortcut("ctx-copy-only").as_deref(), Some(badge_c));
        assert_eq!(find_shortcut("ctx-pin-screen").as_deref(), Some(badge_t));
        assert_eq!(find_shortcut("ctx-top-pin").as_deref(), Some(badge_p));
        assert_eq!(find_shortcut("ctx-favorite").as_deref(), Some(badge_s));
    }

    // 1b. Pressing Ctrl/Cmd+C copies only without hiding the panel or emitting AfterPaste.
    vcx.simulate_keystrokes(chord_c);
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_visible_clip_count()), 1);
    assert!(
        !requests
            .borrow()
            .iter()
            .any(|req| matches!(req, crate::view_types::PanelRequest::AfterPaste)),
        "Ctrl/Cmd+C must copy without dismissing the panel via AfterPaste"
    );

    // 2. Pressing Ctrl/Cmd+T emits `PanelRequest::PinToScreen` and NEVER hides the item into Favorites.
    vcx.simulate_keystrokes(chord_t);
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_visible_clip_count()), 1);
    assert!(
        requests.borrow().iter().any(
            |req| matches!(req, crate::view_types::PanelRequest::PinToScreen(id) if *id == clip.id)
        ),
        "Ctrl/Cmd+T must emit PanelRequest::PinToScreen for the active clip"
    );

    // 3. Pressing Ctrl/Cmd+P toggles top-pin (`pin_order`) while keeping the item visible in All.
    vcx.simulate_keystrokes(chord_p);
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_visible_clip_count()), 1);
    assert!(
        vcx.read(|cx| {
            history
                .read(cx)
                .test_first_clip_summary()
                .is_some_and(|s| s.is_top_pinned() && !s.is_pinned)
        }),
        "Ctrl/Cmd+P must pin the item to the top without marking it as a favorite"
    );
    vcx.simulate_keystrokes(chord_p);
    redraw_headless(&mut vcx);
    assert!(vcx.read(|cx| {
        history
            .read(cx)
            .test_first_clip_summary()
            .is_some_and(|s| !s.is_top_pinned())
    }));

    // 4. Pressing Ctrl/Cmd+S moves the item to Favorites (under default `hide_favorites_in_all = true`)
    //    and displays an explicit Toast so the user knows where it went.
    vcx.simulate_keystrokes(chord_s);
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_visible_clip_count()), 0);
    assert!(
        vcx.read(|cx| {
            history
                .read(cx)
                .test_toast_message()
                .is_some_and(|m| !m.trim().is_empty())
        }),
        "favoriting an item hidden from All must display a clarifying Toast"
    );

    runtime.shutdown_gracefully();
    runtime.engine.shutdown();
}

#[gpui_kit::test]
fn counterexample_headless_passive_overlay_active_input_promotion_and_type_to_search(
    cx: &mut TestAppContext,
) {
    use cbx_ui_primitives::{
        arm_hotkey_hold, poll_hotkey_physical_release, reset_window_input_arbiter,
        take_active_input_promotion_request,
    };

    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("passive_overlay_promotion_and_type_search");
    let Some(runtime) = build_test_runtime(&dir) else {
        return;
    };
    runtime.update_config(|c| {
        c.is_compact_mode = true;
        c.paste_mode = PasteActionMode::CopyOnly;
    });
    ingest_text(&runtime, "quick-open-item", "IntelliJ", 1_700_000_050_000);

    reset_window_input_arbiter();
    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(360.0), px(540.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let Some(workspace) = ws_slot.borrow_mut().take() else {
        return;
    };
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // 1. Local search focus must preserve the external foreground paste target.
    assert!(
        !take_active_input_promotion_request(),
        "opening history must not request OS foreground activation"
    );
    assert!(vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)));

    // 2. Blurring to panel host and clicking the search bar requests promotion to `ActiveInput`.
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| h.focus_panel_host(window, cx));
    });
    let _ = take_active_input_promotion_request();
    click_debug_selector(&mut vcx, "topbar-search-box", Modifiers::none());
    redraw_headless(&mut vcx);
    assert!(
        take_active_input_promotion_request(),
        "clicking the search input must request promotion to ActiveInput"
    );
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| h.focus_panel_host(window, cx));
    });
    let _ = take_active_input_promotion_request();

    // 3. Residual auto-repeat of the summon hotkey main character (`'v'` after `Win+V`) must be
    //    swallowed without polluting or focusing the search bar or requesting active-input promotion.
    assert!(arm_hotkey_hold("Win+V"));
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| h.promote_and_type_into_search('v', window, cx));
    });
    redraw_headless(&mut vcx);
    assert!(!take_active_input_promotion_request());
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_search_query_str().to_owned()),
        ""
    );
    assert!(!vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)));

    // 4. Once the summon key is released, typing any printable character promotes focus to search,
    //    seeds the query immediately, and leaves the caret at the end so subsequent typing appends cleanly.
    let _ = poll_hotkey_physical_release(false);
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| h.promote_and_type_into_search('q', window, cx));
    });
    redraw_headless(&mut vcx);
    assert!(take_active_input_promotion_request());
    assert!(vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)));
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_search_query_str().to_owned()),
        "q"
    );
    vcx.simulate_input("uick");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        history.update(cx, |h, cx| {
            let _ = h.flush_pending_search(cx);
        });
    });
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_search_query_str().to_owned()),
        "quick"
    );

    runtime.shutdown_gracefully();
    runtime.engine.shutdown();
}

#[gpui_kit::test]
fn counterexample_headless_dual_to_slim_then_immediate_hide_preserves_slim_on_reopen(
    cx: &mut TestAppContext,
) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("dual_to_slim_immediate_hide_reopen");
    let Some(runtime) = build_test_runtime(&dir) else {
        return;
    };
    runtime.update_config(|c| {
        c.is_compact_mode = false;
        c.remember_compact_mode = true;
        c.smooth_collapse_animation = true;
        c.paste_mode = PasteActionMode::CopyOnly;
    });
    ingest_text(&runtime, "dual-to-slim-item", "Editor", 1_700_000_080_000);

    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(796.0), px(540.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let Some(workspace) = ws_slot.borrow_mut().take() else {
        return;
    };
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // 1. Starts in dual-pane mode (`is_slim == false`).
    assert!(!vcx.read(|cx| history.read(cx).is_slim()));

    // 2. Mid-animation double-toggle seamlessly reverses back to dual-pane (`is_slim == false`).
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.toggle_compact_animated(window, cx);
            assert!(ws.test_history().read(cx).is_slim());
            ws.toggle_compact_animated(window, cx);
            assert!(!ws.test_history().read(cx).is_slim());
        });
    });

    // 3. Collapsing Dual -> Slim commits compact mode immediately at frame 0 even if geometry is
    //    cancelled before the 180ms drawer spring settles.
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.toggle_compact_animated(window, cx);
        });
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);

    assert!(
        vcx.read(|cx| history.read(cx).is_slim()),
        "collapsing dual-pane to slim must commit slim state immediately at frame 0"
    );
    assert!(
        runtime.snapshot_config().is_compact_mode,
        "persisted config must record compact mode immediately at frame 0"
    );

    runtime.shutdown_gracefully();
    runtime.engine.shutdown();
}

#[gpui_kit::test]
fn search_box_width_is_continuous_during_drawer_collapse(cx: &mut TestAppContext) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("search_box_drawer_collapse");
    let runtime = build_test_runtime(&dir).expect("test runtime");
    runtime.update_config(|c| c.is_compact_mode = false);
    cx.update(gpui_kit::init);
    let ws_slot = Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(796.0), px(540.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let workspace = ws_slot.borrow_mut().take().expect("workspace view");
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // Freeze the viewport to isolate discrete reflows from the shell's continuous resize.
    let mut widths_at = |open: Option<f32>| {
        vcx.update(|_, cx| {
            history.update(cx, |panel, cx| {
                panel.set_drawer_transition(
                    open.map(|open| crate::history::DrawerTransitionVisual {
                        open,
                        current_w: 768.0,
                        slim_w: 336.0,
                        dual_w: 768.0,
                    }),
                    cx,
                );
            });
        });
        redraw_headless(&mut vcx);
        ["topbar-search-box", "topbar-search-input-slot"]
            .map(|selector| f32::from(vcx.debug_bounds(selector).expect(selector).size.width))
    };
    let settled_dual = widths_at(None);
    let last_frame = widths_at(Some(0.0));
    let frames = [1.0, 0.9999, 0.5, 0.0201, 0.02, 0.0101, 0.01, 0.0001]
        .map(|open| (open, widths_at(Some(open))));
    runtime.shutdown_gracefully();
    runtime.engine.shutdown();

    for (open, [box_width, input_width]) in frames {
        let [expected_box, expected_input] =
            std::array::from_fn(|i| last_frame[i] + (settled_dual[i] - last_frame[i]) * open);
        assert!(
            (box_width - expected_box).abs() <= 2.0 && (input_width - expected_input).abs() <= 2.0,
            "search widths at openness {open}: box {box_width} vs {expected_box}, input {input_width} vs {expected_input}",
        );
    }
}

#[gpui_kit::test]
fn counterexample_headless_brand_pin_slot_hovers_pins_unpins_and_resets_on_escape_with_two_right_buttons(
    cx: &mut TestAppContext,
) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("brand_pin_slot_headless");
    let Some(runtime) = build_test_runtime(&dir) else {
        return;
    };
    runtime.update_config(|c| {
        c.is_compact_mode = true;
        c.smooth_collapse_animation = false;
    });

    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(820.0), px(860.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let Some(workspace) = ws_slot.borrow_mut().take() else {
        return;
    };
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);

    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // 1. Default resting state: top-left renders brand logo, right side renders strictly 2 buttons.
    assert!(vcx.debug_bounds("topbar-brand-pin-btn").is_some());
    assert!(vcx.debug_bounds("topbar-brand-logo-icon").is_some());
    assert!(vcx.debug_bounds("topbar-brand-pin-hover-icon").is_none());
    assert!(vcx.debug_bounds("topbar-brand-pin-active-icon").is_none());
    assert!(vcx.debug_bounds("btn-compact").is_some());
    assert!(vcx.debug_bounds("btn-settings").is_some());
    assert!(!vcx.read(|cx| workspace.read(cx).is_blur_exempt(cx)));

    // 2. Hovering over the 26x26 brand slot swaps the brand logo to the hover pin icon.
    if let Some(brand_bounds) = vcx.debug_bounds("topbar-brand-pin-btn") {
        vcx.simulate_mouse_move(brand_bounds.center(), None, Modifiers::none());
        vcx.run_until_parked();
        redraw_headless(&mut vcx);
    }
    assert!(
        vcx.debug_bounds("topbar-brand-pin-hover-icon").is_some(),
        "hovering over the top-left brand icon must reveal the pin icon"
    );
    assert!(vcx.debug_bounds("topbar-brand-logo-icon").is_none());

    // 3. Clicking pins the window: blue active pin icon stays visible even after pointer moves away,
    //    and `is_blur_exempt` becomes true so blur / paste does not collapse the panel.
    click_debug_selector(&mut vcx, "topbar-brand-pin-btn", Modifiers::none());
    vcx.simulate_mouse_move(point(px(220.0), px(220.0)), None, Modifiers::none());
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert!(vcx.read(|cx| history.read(cx).is_window_pinned()));
    assert!(
        vcx.read(|cx| workspace.read(cx).is_blur_exempt(cx)),
        "pinned window must be exempt from passive blur dismissal"
    );
    assert!(vcx.debug_bounds("topbar-brand-pin-active-icon").is_some());
    assert!(vcx.debug_bounds("topbar-brand-logo-icon").is_none());

    // 4. Clicking a second time unpins and restores the resting brand logo.
    click_debug_selector(&mut vcx, "topbar-brand-pin-btn", Modifiers::none());
    vcx.simulate_mouse_move(point(px(220.0), px(220.0)), None, Modifiers::none());
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert!(!vcx.read(|cx| history.read(cx).is_window_pinned()));
    assert!(!vcx.read(|cx| workspace.read(cx).is_blur_exempt(cx)));
    assert!(vcx.debug_bounds("topbar-brand-logo-icon").is_some());

    // 5. Pinning again and pressing `Esc` resets the temporary pin back to the brand logo.
    click_debug_selector(&mut vcx, "topbar-brand-pin-btn", Modifiers::none());
    redraw_headless(&mut vcx);
    assert!(vcx.read(|cx| history.read(cx).is_window_pinned()));
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert!(
        !vcx.read(|cx| history.read(cx).is_window_pinned()),
        "explicit Esc dismiss must clear temporary window pin"
    );
    assert!(vcx.debug_bounds("topbar-brand-logo-icon").is_some());

    // 6. Settings -> Window & Sticker keeps popup positioning and omits retired floating-capsule controls.
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_settings(Some(SettingsTab::WindowSticker), window, cx);
        });
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert!(vcx.debug_bounds("popup-pos-seg-0").is_some());
    assert!(
        vcx.debug_bounds("win-blur-seg-0").is_none(),
        "retired floating-capsule blur behavior selector must not appear in Settings"
    );
    assert!(
        vcx.debug_bounds("capsule-expand-seg-0").is_none(),
        "retired floating-capsule expand trigger selector must not appear in Settings"
    );
    assert!(
        vcx.debug_bounds("capsule-delay-seg-0").is_none(),
        "retired floating-capsule collapse delay selector must not appear in Settings"
    );
    assert!(
        vcx.debug_bounds("toggle-edge-snap").is_none(),
        "retired floating-capsule edge snap toggle must not appear in Settings"
    );
    assert!(
        vcx.debug_bounds("toggle-hide-capsule-fullscreen").is_none(),
        "retired fullscreen capsule toggle must not appear in Settings"
    );

    // 7. Settings -> General & Paste exposes opt-in copy & paste sound cue switches (off by default).
    assert!(!runtime.snapshot_config().sound_on_copy);
    assert!(!runtime.snapshot_config().sound_on_paste);
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_settings(Some(SettingsTab::GeneralPaste), window, cx);
        });
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert!(vcx.debug_bounds("toggle-sound-on-copy").is_some());
    assert!(vcx.debug_bounds("toggle-sound-on-paste").is_some());

    click_debug_selector(&mut vcx, "toggle-sound-on-copy", Modifiers::none());
    redraw_headless(&mut vcx);
    assert!(runtime.snapshot_config().sound_on_copy);
    assert!(!runtime.snapshot_config().sound_on_paste);

    click_debug_selector(&mut vcx, "toggle-sound-on-paste", Modifiers::none());
    redraw_headless(&mut vcx);
    assert!(runtime.snapshot_config().sound_on_copy);
    assert!(runtime.snapshot_config().sound_on_paste);

    click_debug_selector(&mut vcx, "toggle-sound-on-copy", Modifiers::none());
    click_debug_selector(&mut vcx, "toggle-sound-on-paste", Modifiers::none());
    redraw_headless(&mut vcx);
    assert!(!runtime.snapshot_config().sound_on_copy);
    assert!(!runtime.snapshot_config().sound_on_paste);

    runtime.shutdown_gracefully();
    runtime.engine.shutdown();
}

#[gpui_kit::test]
fn counterexample_headless_passive_overlay_batch_mode_never_flashes_away_and_clears_624_items_async(
    cx: &mut TestAppContext,
) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("passive_batch_clear_624");
    let Some(runtime) = build_test_runtime(&dir) else {
        return;
    };
    runtime.update_config(|c| {
        c.is_compact_mode = false;
        c.smooth_collapse_animation = false;
    });

    ingest_text(&runtime, "keep-top-pinned", "Notes", 1_700_000_000_100);
    ingest_text(&runtime, "keep-favorited", "Notes", 1_700_000_000_200);
    let _ = runtime.engine.cas_thumb_bytes();
    let init_snap = runtime.render_snapshot();
    if let Some(pin_id) = init_snap
        .clips
        .iter()
        .find(|c| c.preview_text.contains("keep-top-pinned"))
        .map(|c| c.id)
    {
        let _ = runtime.engine.pin_item(pin_id);
    }
    if let Some(fav_id) = init_snap
        .clips
        .iter()
        .find(|c| c.preview_text.contains("keep-favorited"))
        .map(|c| c.id)
    {
        let _ = runtime.engine.toggle_favorite(fav_id);
    }
    for idx in 0..624usize {
        ingest_text(
            &runtime,
            &format!("bulk-ephemeral-item-{idx}"),
            "Capture",
            1_700_000_001_000 + idx as i64,
        );
    }
    let _ = runtime.engine.cas_thumb_bytes();

    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(860.0), px(560.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let Some(workspace) = ws_slot.borrow_mut().take() else {
        return;
    };
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // 1. Clicking batch management while in PassiveOverlay (`now_focused == false`) must keep the
    // batch strip and right dock visible across periodic focus-poll ticks without flashing away.
    click_debug_selector(&mut vcx, "topbar-batch-manage-btn", Modifiers::none());
    redraw_headless(&mut vcx);
    assert!(vcx.read(|cx| history.read(cx).test_is_batch_manage_mode()));

    let passive_poll = cbx_shell_fsm::TransientPopoverPollInput {
        focus_mode: cbx_shell_fsm::PanelFocusMode::PassiveOverlay,
        passive_hook_supported: true,
        now_focused: false,
        last_window_focused: false,
        in_open_blur_suppress_window: false,
        clicked_outside: false,
        has_anchor_target: true,
        anchor_still_foreground: true,
        anchor_switch_grace_elapsed: true,
    };
    assert!(
        !cbx_shell_fsm::should_dismiss_transient_popovers_on_poll(passive_poll),
        "PassiveOverlay steady poll must not fire dismiss_transient_popovers"
    );

    // Pinning the window preserves `batch_manage_mode` even when transient popovers are dismissed.
    click_debug_selector(&mut vcx, "topbar-brand-pin-btn", Modifiers::none());
    redraw_headless(&mut vcx);
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            let _ = ws.dismiss_transient_popovers(cx);
        });
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(vcx.read(|cx| history.read(cx).test_is_batch_manage_mode()));
    assert!(vcx.debug_bounds("batch-manage-header-strip").is_some());
    assert!(vcx.debug_bounds("right-pane-batch-dock").is_some());

    // 2. Scoped clear on the Text tab removes all 624 unprotected items asynchronously off the UI
    // thread while dismissing the confirmation modal synchronously on the click frame.
    click_debug_selector(&mut vcx, "tab-filter.text", Modifiers::none());
    redraw_headless(&mut vcx);
    assert!(vcx.read(|cx| history.read(cx).test_is_batch_manage_mode()));

    click_debug_selector(&mut vcx, "batch-clear-unpinned-btn", Modifiers::none());
    redraw_headless(&mut vcx);
    assert!(vcx.debug_bounds("confirm-clear-submit-btn").is_some());

    let rev_before = runtime.render_snapshot().revision;
    click_debug_selector(&mut vcx, "confirm-clear-submit-btn", Modifiers::none());
    vcx.run_until_parked();
    redraw_headless(&mut vcx);

    assert!(vcx.debug_bounds("confirm-clear-submit-btn").is_none());
    assert!(!vcx.read(|cx| history.read(cx).test_is_batch_manage_mode()));
    assert_eq!(vcx.read(|cx| history.read(cx).test_visible_clip_count()), 2);
    assert!(runtime.render_snapshot().revision > rev_before);

    runtime.shutdown_gracefully();
    runtime.engine.shutdown();
}

#[gpui_kit::test]
fn counterexample_headless_summon_focuses_search_and_resets_down_navigation_after_new_copies(
    cx: &mut TestAppContext,
) {
    use crate::runtime::UiEvent;
    use cbx_ui_primitives::{
        arm_hotkey_hold, poll_hotkey_physical_release, reset_window_input_arbiter,
        take_active_input_promotion_request,
    };

    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("summon_search_focus_and_down_reset");
    let Some(runtime) = build_test_runtime(&dir) else {
        return;
    };
    runtime.update_config(|c| {
        c.is_compact_mode = true;
        c.paste_mode = PasteActionMode::CopyOnly;
        c.smooth_collapse_animation = false;
    });

    ingest_text(&runtime, "older-clip-1", "Notes", 1_700_000_001_000);
    ingest_text(&runtime, "older-clip-2", "Notes", 1_700_000_002_000);
    ingest_text(&runtime, "older-clip-3", "Notes", 1_700_000_003_000);

    reset_window_input_arbiter();
    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(360.0), px(540.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let Some(workspace) = ws_slot.borrow_mut().take() else {
        return;
    };
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // 1. Freshly summoned panel focuses search immediately so direct typing filters clips.
    assert!(vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)));
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(0));

    vcx.simulate_input("older-clip-2");
    vcx.run_until_parked();
    assert!(
        take_active_input_promotion_request(),
        "direct typing must activate input"
    );
    vcx.update(|_, cx| {
        history.update(cx, |h, cx| {
            let _ = h.flush_pending_search(cx);
        });
    });
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_search_query_str().to_owned()),
        "older-clip-2"
    );
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    redraw_headless(&mut vcx);

    // 2. Simulate hiding while active_index sits on `older-clip-3` (index 0), copying 4 new clips
    //    externally, and re-summoning: selection must reset to index 0 instead of chasing the old
    //    ClipItemId to index 4, so pressing Down once moves strictly 0 -> 1.
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| {
            h.reset_hover_gate_for_hide();
            h.focus_panel_host(window, cx);
        });
    });
    let _ = runtime.drain_ui_events();
    let previous_top = vcx.read(|cx| history.read(cx).test_first_clip_id());
    for idx in 1..=4 {
        ingest_text(
            &runtime,
            &format!("newer-clip-{idx}"),
            "Browser",
            1_700_000_010_000 + idx * 1_000,
        );
    }

    // Use the shell's actual order: summon before draining queued history notifications.
    let newest = runtime.render_snapshot().clips[0].id;
    assert_ne!(previous_top, Some(newest));
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| ws.prepare_history_for_summon(window, cx));
        assert_eq!(history.read(cx).test_first_clip_id(), Some(newest));
        let events = runtime.drain_ui_events();
        assert!(events.contains(&UiEvent::HistoryUpdated));
        workspace.update(cx, |ws, cx| {
            ws.refresh_events(true, false, false, false, window, cx);
        });
    });
    redraw_headless(&mut vcx);

    assert!(
        vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)),
        "re-summoning panel must focus search input directly"
    );
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_active_index()),
        Some(0),
        "re-summoning after background copies must reset selection to row 0"
    );

    // A single synthesized stationary pointer event over a lower row must not hijack active_index.
    let row = vcx.read(|cx| history.read(cx).list_state.bounds_for_item(3));
    let center = row.expect("fourth row must be rendered").center();
    vcx.simulate_mouse_move(center, None, Modifiers::none());
    redraw_headless(&mut vcx);
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_active_index()),
        Some(0),
        "stationary pointer on summon must not hijack active_index to a lower row"
    );

    vcx.simulate_keystrokes("down");
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_active_index()),
        Some(1),
        "pressing Down once after summon must step 0 -> 1 without skipping multiple items"
    );

    // Moving inside the same row must recover a suppressed hover without an exit/re-entry.
    vcx.simulate_mouse_move(center + point(px(1.0), px(0.0)), None, Modifiers::none());
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(1));
    vcx.simulate_mouse_move(center + point(px(3.0), px(0.0)), None, Modifiers::none());
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(3));
    vcx.simulate_keystrokes("down");
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(4));
    vcx.simulate_mouse_move(center + point(px(6.0), px(0.0)), None, Modifiers::none());
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(3));

    // 3. Hotkey hold guard keeps focus off search until physical release, then hands focus to search.
    let _ = take_active_input_promotion_request();
    assert!(arm_hotkey_hold("Cmd+Shift+V"));
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| {
            h.prepare_for_panel_summon(false, window, cx);
        });
    });
    redraw_headless(&mut vcx);
    assert!(
        !vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)),
        "search input must stay guarded while summon hotkey main key is still physically held"
    );

    assert!(poll_hotkey_physical_release(false));
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| {
            h.restore_root_focus_if_unlocked(window, cx);
        });
    });
    redraw_headless(&mut vcx);
    assert!(
        vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)),
        "releasing the summon hotkey must hand focus directly to the search input"
    );
    assert!(
        !take_active_input_promotion_request(),
        "main-key release must not mark a held modifier as user interaction"
    );

    runtime.shutdown_gracefully();
    runtime.engine.shutdown();
}
