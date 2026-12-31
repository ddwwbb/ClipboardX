use super::*;

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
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
    let runtime = build_test_runtime(&dir).expect("bootstrap isolated runtime");
    runtime.config().update_config(|c| {
        c.window.is_compact_mode = true;
        c.portable.paste_mode = PasteActionMode::CopyOnly;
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
    let workspace = ws_slot.borrow_mut().take().expect("mount test entity");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // 1. Passive overlay summon must not request OS active-input promotion on creation.
    assert!(
        !take_active_input_promotion_request(),
        "passive overlay creation must not request OS foreground activation"
    );

    // 2. Clicking the search bar automatically requests promotion to `ActiveInput`.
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

    // A native hand-off attaches the editor without requesting a second activation.
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| h.focus_search_for_typing(window, cx));
    });
    assert!(vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)));
    assert!(!take_active_input_promotion_request());
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| h.focus_panel_host(window, cx));
    });

    // An explicit focus action can arrive before the summon release callback.
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| {
            assert!(h.dispatch_shortcut_action(
                cbx_domain::ShortcutAction::FocusSearch,
                false,
                true,
                window,
                cx,
            ));
        });
    });
    assert!(
        take_active_input_promotion_request(),
        "explicit search lost its activation request"
    );
    assert!(vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)));
    assert!(cbx_ui_primitives::is_hotkey_held());
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| h.focus_panel_host(window, cx));
    });
    redraw_headless(&mut vcx);
    click_debug_selector(&mut vcx, "topbar-search-box", Modifiers::none());
    redraw_headless(&mut vcx);
    assert!(take_active_input_promotion_request());
    assert!(vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)));
    assert!(cbx_ui_primitives::is_hotkey_held());
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| h.focus_panel_host(window, cx));
    });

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

    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn counterexample_headless_summon_focuses_search_and_resets_down_navigation_after_new_copies(
    cx: &mut TestAppContext,
) {
    use cbx_ui_primitives::{
        arm_hotkey_hold, poll_hotkey_physical_release, reset_window_input_arbiter,
        take_active_input_promotion_request,
    };

    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("summon_focus_and_reset_down_after_copies");
    let runtime = build_test_runtime(&dir).expect("bootstrap isolated runtime");
    runtime.config().update_config(|c| {
        c.window.is_compact_mode = false;
        c.portable.dual_click_previews = false;
        c.portable.paste_mode = PasteActionMode::CopyOnly;
    });
    for idx in 1..=3 {
        ingest_text(
            &runtime,
            &format!("older-clip-{idx}"),
            "Editor",
            1_700_000_000_000 + idx * 1_000,
        );
    }

    reset_window_input_arbiter();
    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(860.0), px(540.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let workspace = ws_slot.borrow_mut().take().expect("mount test entity");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // 1. Ingest 4 newer clips while hidden/standing by, then summon using the shell's reset path.
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| {
            h.focus_panel_host(window, cx);
        });
    });
    let previous_top = vcx.read(|cx| history.read(cx).test_first_clip_id());
    for idx in 1..=4 {
        ingest_text(
            &runtime,
            &format!("newer-clip-{idx}"),
            "Browser",
            1_700_000_010_000 + idx * 1_000,
        );
    }
    let _ = runtime.history().sync_barrier();
    let newest = runtime.history().render_snapshot().clips[0].id;
    assert_ne!(previous_top, Some(newest));

    let _ = take_active_input_promotion_request();
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.reset_history_for_panel_summon(cx);
            ws.update_history(cx, |h, cx| {
                h.focus_for_trigger(SearchFocusTrigger::PanelSummonOrRestore, window, cx);
            });
        });
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);

    assert_eq!(
        vcx.read(|cx| history.read(cx).test_first_clip_id()),
        Some(newest),
        "re-summoning after background copies must surface the newest trusted first screen"
    );
    assert!(
        vcx.update(|window, cx| history.read(cx).test_is_search_focused(window, cx)),
        "re-summoning panel must focus search input locally"
    );
    assert!(
        !take_active_input_promotion_request(),
        "local search focus on summon must not request OS active-input promotion"
    );
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_active_index()),
        Some(0),
        "re-summoning after background copies must reset selection to row 0"
    );

    // 2. Stationary pointer over row 3 must not hijack active_index; Down moves strictly 0 -> 1.
    let row = vcx.debug_bounds("clip-row-ix-3");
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
        "pressing Down once after summon must step 0 -> 1"
    );

    // 3. Moving >= 2 logical px inside the same row recovers hover immediately; 1px stays blocked.
    vcx.simulate_mouse_move(center, None, Modifiers::none());
    redraw_headless(&mut vcx);
    vcx.simulate_mouse_move(
        center + gpui_kit::point(px(1.0), px(0.0)),
        None,
        Modifiers::none(),
    );
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(1));
    vcx.simulate_mouse_move(
        center + gpui_kit::point(px(3.0), px(0.0)),
        None,
        Modifiers::none(),
    );
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(3));

    // Keyboard navigation must re-arm the 2px guard instead of unconditionally clearing it.
    vcx.simulate_keystrokes("down");
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(4));
    vcx.simulate_mouse_move(
        center + gpui_kit::point(px(3.0), px(0.0)),
        None,
        Modifiers::none(),
    );
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(4));
    vcx.simulate_mouse_move(
        center + gpui_kit::point(px(6.0), px(0.0)),
        None,
        Modifiers::none(),
    );
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(3));

    // 4. Hotkey hold guard keeps focus off search until physical release, then focuses locally
    //    without promoting OS active input.
    let _ = take_active_input_promotion_request();
    assert!(arm_hotkey_hold("Cmd+Shift+V"));
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| {
            h.focus_for_trigger(SearchFocusTrigger::PanelSummonOrRestore, window, cx);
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
        "releasing the summon hotkey must hand focus locally to the search input"
    );
    assert!(
        !take_active_input_promotion_request(),
        "main-key release must not request OS active-input promotion"
    );

    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn dual_click_previews_selects_on_single_click_and_activates_on_double_click(
    cx: &mut TestAppContext,
) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("dual_click_previews");
    let runtime = build_test_runtime(&dir).expect("bootstrap isolated runtime");
    runtime.config().update_config(|c| {
        c.window.is_compact_mode = false;
        c.portable.dual_click_previews = true;
        c.portable.paste_mode = PasteActionMode::CopyOnly;
    });
    ingest_text(&runtime, "first-item", "Editor", 1_700_000_001_000);
    ingest_text(&runtime, "second-item", "Browser", 1_700_000_002_000);
    ingest_text(&runtime, "third-item", "Terminal", 1_700_000_003_000);
    let _ = runtime.history().sync_barrier();

    let requests: Rc<RefCell<Vec<cbx_ui_history::PanelRequest>>> =
        Rc::new(RefCell::new(Vec::new()));
    let req_sink = Rc::clone(&requests);
    let panel_slot: Rc<RefCell<Option<gpui_kit::Entity<cbx_ui_history::HistoryPanel>>>> =
        Rc::new(RefCell::new(None));
    let panel_capture = Rc::clone(&panel_slot);
    let rt = Rc::clone(&runtime);
    cx.update(gpui_kit::init);
    let handle = cx.open_window(size(px(860.0), px(540.0)), move |window, cx| {
        cbx_ui_primitives::sync_component_theme(
            &cbx_ui_primitives::ThemePalette::resolve_for_config(
                &rt.config().snapshot_config(),
                window.appearance(),
            ),
            Some(window),
            cx,
        );
        let view = cx.new(|cx| {
            crate::headless_harness_tests::test_history_panel(
                &rt,
                Rc::new(move |req| req_sink.borrow_mut().push(req)),
                window,
                cx,
            )
        });
        *panel_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let history = panel_slot.borrow_mut().take().expect("mount test entity");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);

    // Hovering row 2 must NOT steal active_index from row 0 while dual_click_previews is enabled.
    let row2 = vcx.debug_bounds("clip-row-ix-2").expect("row 2 bounds");
    vcx.simulate_mouse_move(row2.center(), None, Modifiers::none());
    redraw_headless(&mut vcx);
    vcx.simulate_mouse_move(
        row2.center() + gpui_kit::point(px(4.0), px(0.0)),
        None,
        Modifiers::none(),
    );
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(0));

    // Single click on row 2 selects it without activating/pasting.
    click_debug_selector(&mut vcx, "clip-row-ix-2", Modifiers::none());
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(2));
    assert!(
        !requests
            .borrow()
            .iter()
            .any(|r| matches!(r, cbx_ui_history::PanelRequest::AfterPaste)),
        "single click in dual-pane preview mode must not activate paste"
    );

    // A virtual list can move under the pointer while GPUI still reports a double click.
    ingest_text(&runtime, "newest-item", "Notes", 1_700_000_004_000);
    assert!(runtime.history().sync_barrier().is_ok());
    vcx.update(|_, cx| history.update(cx, |panel, cx| panel.reset_to_top_on_summon(true, cx)));
    redraw_headless(&mut vcx);
    let row1 = vcx.debug_bounds("clip-row-ix-1");
    assert!(row1.is_some());
    let Some(row1) = row1 else { return };
    vcx.simulate_event(gpui_kit::MouseDownEvent {
        button: gpui_kit::MouseButton::Left,
        position: row1.center(),
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    vcx.simulate_event(gpui_kit::MouseUpEvent {
        button: gpui_kit::MouseButton::Left,
        position: row1.center(),
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert!(
        !requests
            .borrow()
            .iter()
            .any(|r| matches!(r, cbx_ui_history::PanelRequest::AfterPaste)),
        "a second click on another clip must only preview"
    );
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(1));
    click_debug_selector(&mut vcx, "clip-row-ix-2", Modifiers::none());
    redraw_headless(&mut vcx);
    // Double click on row 2 activates it via the versioned intent pipeline.
    vcx.simulate_event(gpui_kit::MouseDownEvent {
        button: gpui_kit::MouseButton::Left,
        position: row2.center(),
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    vcx.simulate_event(gpui_kit::MouseUpEvent {
        button: gpui_kit::MouseButton::Left,
        position: row2.center(),
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert!(
        requests
            .borrow()
            .iter()
            .any(|r| matches!(r, cbx_ui_history::PanelRequest::AfterPaste)),
        "double click in dual-pane preview mode must emit AfterPaste"
    );

    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "GPUI debug selectors stripped in release"
)]
#[gpui_kit::test]
fn late_summon_response_preserves_user_selection_after_down_press(cx: &mut TestAppContext) {
    let _serial_guard = acquire_headless_ui_test_lock();
    let dir = IsolatedTestDir::new("late_summon_preserves_user_selection");
    let runtime = build_test_runtime(&dir).expect("bootstrap isolated runtime");
    runtime.config().update_config(|c| {
        c.window.is_compact_mode = false;
        c.portable.paste_mode = PasteActionMode::CopyOnly;
    });
    for idx in 1..=24 {
        ingest_text(
            &runtime,
            &format!("seed-clip-{idx}"),
            "Editor",
            1_700_000_000_000 + idx * 1_000,
        );
    }
    let _ = runtime.history().sync_barrier();

    cx.update(gpui_kit::init);
    let ws_slot: Rc<RefCell<Option<gpui_kit::Entity<AppWorkspaceView>>>> =
        Rc::new(RefCell::new(None));
    let ws_capture = Rc::clone(&ws_slot);
    let rt = Rc::clone(&runtime);
    let handle = cx.open_window(size(px(860.0), px(540.0)), move |window, cx| {
        let view = cx.new(|cx| AppWorkspaceView::new_standalone(rt, window, cx));
        *ws_capture.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx).bg(gpui_kit::transparent_black())
    });
    let workspace = ws_slot.borrow_mut().take().expect("mount test entity");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    redraw_headless(&mut vcx);
    let history = vcx.read(|cx| workspace.read(cx).test_history());

    // Simulate hidden capture so first-screen projection advances past the retained snapshot.
    runtime.engine.set_ui_visible(false);
    ingest_text(&runtime, "hidden-clip-25", "Browser", 1_700_000_100_000);
    let _ = runtime.history().sync_barrier();

    // Latch the writer so the summon async query completes after the user has navigated down.
    let latch = cbx_host::test_support::pause_engine_writer(&runtime, Duration::from_secs(5));

    // Summon renders the provisional first screen (`hidden-clip-25` at index 0) and queues an
    // async full query with `reset_scroll = true` without waiting for the latched writer.
    vcx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.reset_history_for_panel_summon(cx);
        });
        let _ = window.draw(cx);
    });
    assert_eq!(vcx.read(|cx| history.read(cx).test_active_index()), Some(0));
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_logical_scroll_top_item()),
        0
    );
    assert_eq!(
        vcx.read(|cx| {
            history
                .read(cx)
                .test_first_clip_summary()
                .map(|s| s.preview_text)
        }),
        Some("hidden-clip-25".to_owned()),
        "provisional summon projection must show hidden-clip-25 before late query completes"
    );

    // User navigates Down 12 times directly on the window before the late async response returns,
    // advancing both selection and scroll offset while the writer latch is still held.
    vcx.update(|window, cx| {
        history.update(cx, |h, cx| {
            h.focus_for_trigger(
                cbx_shell_fsm::SearchFocusTrigger::ExplicitShortcut,
                window,
                cx,
            );
        });
        let down = gpui_kit::Keystroke::parse("down").expect("parse down keystroke");
        for _ in 0..12 {
            window.dispatch_keystroke(down.clone(), cx);
        }
        let _ = window.draw(cx);
    });
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_active_index()),
        Some(12)
    );
    let chosen_id = vcx
        .read(|cx| history.read(cx).test_selected_clip_id())
        .expect("selected clip after user navigation");
    let scroll_before = vcx.read(|cx| history.read(cx).test_logical_scroll_top_item());
    assert!(
        scroll_before > 0,
        "navigating down 12 rows must scroll past the top before the late query returns"
    );

    // Release the writer so the late summon response arrives.
    latch.release();
    vcx.run_until_parked();
    redraw_headless(&mut vcx);

    assert_eq!(
        vcx.read(|cx| history.read(cx).test_selected_clip_id()),
        Some(chosen_id),
        "late async summon response must keep selection anchored on the user-chosen clip"
    );
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_active_index()),
        Some(12),
        "late async summon response must preserve active row index"
    );
    assert_eq!(
        vcx.read(|cx| history.read(cx).test_logical_scroll_top_item()),
        scroll_before,
        "late async summon response must not reset scroll back to top after user navigation"
    );

    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}
