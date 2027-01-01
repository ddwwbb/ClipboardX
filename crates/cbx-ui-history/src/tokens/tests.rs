use super::*;
use cbx_host::test_support::{IsolatedTestDir, build_test_runtime};
use cbx_ui_core::test_support::{
    acquire_headless_ui_test_lock, click_debug_selector, redraw_headless,
};
use gpui_kit::{Modifiers, VisualTestContext, size};

#[cfg_attr(
    not(debug_assertions),
    ignore = "debug selectors are stripped in release"
)]
#[gpui_kit::test]
fn empty_add_requires_confirmation_and_reopens_without_a_passphrase(
    cx: &mut gpui_kit::TestAppContext,
) {
    token_flow(cx, false);
}

#[cfg_attr(
    not(debug_assertions),
    ignore = "debug selectors are stripped in release"
)]
#[gpui_kit::test]
fn device_tokens_need_no_passphrase_and_survive_panel_reopen(cx: &mut gpui_kit::TestAppContext) {
    token_flow(cx, true);
}

fn token_flow(cx: &mut gpui_kit::TestAppContext, quick_add: bool) {
    let _lock = acquire_headless_ui_test_lock();
    cx.update(gpui_kit::init);
    let dir = IsolatedTestDir::new("token-ui");
    let runtime = build_test_runtime(&dir).expect("isolated runtime");
    let host = cbx_client::Host::new(runtime.clone());
    let slot = Rc::new(RefCell::new(None));
    let result = slot.clone();
    let pasted = Rc::new(std::cell::Cell::new(0));
    let after = pasted.clone();
    let handle = cx.open_window(size(px(480.), px(580.)), move |window, cx| {
        let panel = cx.new(|cx| {
            HistoryPanel::new(
                crate::ports::test_ports_from_host(&host),
                Rc::new(ImageRegistry::new(
                    host.query_capability().history(),
                    host.desktop(),
                )),
                Rc::new(move |req| {
                    if matches!(req, PanelRequest::AfterPaste) {
                        after.set(after.get() + 1);
                    }
                }),
                window,
                cx,
            )
        });
        *result.borrow_mut() = Some(panel.clone());
        cbx_ui_primitives::BorderlessWindowRoot::new(panel, window, cx)
    });
    let panel = slot.borrow_mut().take().expect("panel");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let click = |vcx: &mut VisualTestContext, key: &'static str| {
        redraw_headless(vcx);
        assert!(vcx.debug_bounds(key).is_some(), "missing {key}");
        click_debug_selector(vcx, key, Modifiers::none());
        vcx.run_until_parked();
        redraw_headless(vcx);
    };
    let fill = |vcx: &mut VisualTestContext, first: &str, second: &str| {
        vcx.update(|window, cx| {
            panel.update(cx, |p, cx| {
                let f = p.tokens.fields.as_ref().expect("token fields");
                f.first
                    .update(cx, |s, cx| s.set_value(first.to_owned(), window, cx));
                f.second
                    .update(cx, |s, cx| s.set_value(second.to_owned(), window, cx));
            })
        });
    };
    click(&mut vcx, "tab-filter.tokens");
    let encrypted_path = runtime.data_dir().join("authenticator.enc");
    assert!(
        vcx.debug_bounds("token-pass").is_none(),
        "local mode must not prompt for a passphrase"
    );
    assert!(vcx.debug_bounds("token-device-notice").is_some());
    for key in [
        "token-lock-0",
        "token-protected-0",
        "token-pass",
        "token-repeat",
    ] {
        assert!(vcx.debug_bounds(key).is_none(), "unexpected {key}");
    }
    click(
        &mut vcx,
        if quick_add {
            "token-add-0"
        } else {
            "token-empty-add-0"
        },
    );
    click(&mut vcx, "token-label");
    vcx.simulate_input("a");
    vcx.run_until_parked();
    vcx.read(|cx| {
        let h = panel.read(cx);
        assert!(
            h.tokens
                .fields
                .as_ref()
                .is_some_and(|f| !f.first.read(cx).value().is_empty())
        );
        assert!(h.search_input.read(cx).value().is_empty());
    });
    assert!(vcx.debug_bounds("token-camera-0").is_some());
    assert!(vcx.debug_bounds("token-image-0").is_some());
    fill(&mut vcx, "Example", "JBSWY3DPEHPK3PXP");
    click(&mut vcx, "token-submit-0");
    vcx.read(|cx| {
        let h = panel.read(cx);
        assert!(h.tokens.page == Page::Review);
        assert!(
            h.tokens
                .store
                .as_ref()
                .is_some_and(|s| s.rows(59).is_empty())
        );
        assert!(h.search_query.is_empty());
    });
    click(&mut vcx, "token-submit-0");
    assert!(vcx.debug_bounds("token-code-0").is_some());
    assert!(vcx.debug_bounds("token-copy-0").is_none());
    assert!(vcx.debug_bounds("token-edit-0").is_none());
    let row = vcx
        .debug_bounds("token-row-0")
        .expect("compact account row");
    assert!(row.size.height <= px(48.));
    for id in [
        "token-account-0",
        "token-code-0",
        "token-seconds-0",
        "token-more-0",
    ] {
        assert!(row.contains(&vcx.debug_bounds(id).expect("same row").center()));
    }
    click(&mut vcx, "token-more-0");
    assert!(vcx.debug_bounds("token-edit-0").is_some());
    assert!(vcx.debug_bounds("tokens.copied").is_none());
    click(&mut vcx, "token-more-0");
    assert!(vcx.debug_bounds("token-edit-0").is_none());
    click(&mut vcx, "token-search-0");
    assert!(vcx.debug_bounds("token-find").is_some());
    fill(&mut vcx, "no-such-account", "");
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert!(vcx.debug_bounds("token-code-0").is_none());
    click(&mut vcx, "token-search-0");
    click(&mut vcx, "token-code-0");
    assert!(vcx.debug_bounds("tokens.copied").is_some());
    assert!(runtime.history().render_snapshot().clips.is_empty());
    vcx.update(|window, cx| panel.update(cx, |h, cx| h.reclaim_light_idle_caches(window, cx)));
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    {
        assert!(vcx.debug_bounds("token-code-0").is_some());
        click(&mut vcx, "tab-filter.files");
        click(&mut vcx, "tab-filter.tokens");
        assert!(vcx.debug_bounds("token-code-0").is_some());
        assert!(
            !encrypted_path
                .try_exists()
                .expect("inspect isolated test directory")
        );
        assert!(
            runtime.data_dir().join("authenticator.local.enc").is_file(),
            "confirmed tokens must survive application exit"
        );
        assert!(vcx.debug_bounds("token-protected-0").is_none());
        assert!(vcx.debug_bounds("token-pass").is_none());
    }
    click(&mut vcx, "token-account-0");
    assert_eq!(pasted.get(), 0);
    let pos = vcx
        .debug_bounds("token-account-0")
        .expect("visible account")
        .center();
    vcx.simulate_event(gpui_kit::MouseDownEvent {
        button: MouseButton::Left,
        position: pos,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    vcx.simulate_event(gpui_kit::MouseUpEvent {
        button: MouseButton::Left,
        position: pos,
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    vcx.run_until_parked();
    redraw_headless(&mut vcx);
    assert_eq!(pasted.get(), 1);
    click(&mut vcx, "tab-filter.files");
    if quick_add {
        click(&mut vcx, "tab-filter.tokens");
        for suffix in ['A', 'B', 'C', 'D', 'E', 'F'] {
            click(&mut vcx, "token-add-0");
            fill(
                &mut vcx,
                "Example long account name that should truncate before the digits",
                &format!("JBSWY3DPEHPK3PX{suffix}"),
            );
            click(&mut vcx, "token-submit-0");
            click(&mut vcx, "token-submit-0");
        }
        let slim = vcx.read(|cx| panel.read(cx).is_slim);
        vcx.simulate_resize(size(px(800.), px(580.)));
        vcx.update(|_, cx| {
            panel.update(cx, |h, cx| {
                h.is_slim = false;
                cx.notify();
            })
        });
        vcx.run_until_parked();
        redraw_headless(&mut vcx);
        assert!(vcx.debug_bounds("token-code-0").is_some());
        assert!(vcx.debug_bounds("token-code-1").is_none());
        assert!(vcx.debug_bounds("token-row-code-0").is_some());
        assert!(vcx.debug_bounds("token-row-code-1").is_some());
        click(&mut vcx, "token-row-1");
        assert!(vcx.debug_bounds("token-code-0").is_none());
        let search = vcx
            .debug_bounds("token-find")
            .expect("always visible account search");
        let pane = vcx.debug_bounds("token-detail-pane").expect("right column");
        let heading = vcx
            .debug_bounds("token-detail-account")
            .expect("account name");
        let progress = vcx.debug_bounds("token-progress").expect("expiry bar");
        let copy = vcx.debug_bounds("token-copy-1").expect("copy code");
        let account = vcx.debug_bounds("token-row-1").expect("selected account");
        let detail = vcx.debug_bounds("token-code-1").expect("selected code");
        assert!(account.right() < detail.left());
        assert!(search.right() <= account.right());
        assert!(heading.bottom() <= detail.top());
        assert!(detail.bottom() <= progress.top());
        assert!(progress.bottom() <= copy.top());
        for element in [heading, detail, progress, copy] {
            assert!(pane.contains(&element.center()));
            assert!((pane.center().x - element.center().x).abs() <= px(1.));
        }
        vcx.read(|cx| assert!(panel.read(cx).tokens.copied_account.is_none()));
        click(&mut vcx, "token-copy-1");
        vcx.read(|cx| assert_eq!(panel.read(cx).tokens.copied_account, Some(1)));
        assert!(runtime.history().render_snapshot().clips.is_empty());
        click(&mut vcx, "token-search-0");
        fill(&mut vcx, "no-such-account", "");
        vcx.run_until_parked();
        redraw_headless(&mut vcx);
        assert!(vcx.debug_bounds("token-code-1").is_none());
        assert!(vcx.debug_bounds("token-copy-1").is_none());
        click(&mut vcx, "token-search-0");
        click(&mut vcx, "token-row-1");
        click(&mut vcx, "token-down-1");
        assert!(vcx.debug_bounds("token-code-2").is_some());
        click(&mut vcx, "token-up-2");
        assert!(vcx.debug_bounds("token-code-1").is_some());
        vcx.simulate_resize(size(px(480.), px(580.)));
        vcx.update(|_, cx| {
            panel.update(cx, |h, cx| {
                h.is_slim = slim;
                cx.notify();
            })
        });
        vcx.run_until_parked();
        redraw_headless(&mut vcx);
        let first = vcx.debug_bounds("token-row-0").expect("first row");
        let last = vcx.debug_bounds("token-row-6").expect("seventh row");
        assert!(last.bottom() - first.top() <= px(7. * 48.));
        assert!(last.bottom() <= px(580.));
        let name = vcx.debug_bounds("token-account-1").expect("account");
        let code = vcx.debug_bounds("token-code-1").expect("visible code");
        assert!(name.right() <= code.left());
        click(&mut vcx, "token-more-1");
        for id in [
            "token-edit-1",
            "token-up-1",
            "token-down-1",
            "token-pin-1",
            "token-paste-1",
        ] {
            assert!(vcx.debug_bounds(id).is_some());
        }
        click(&mut vcx, "token-pin-1");
        assert!(vcx.debug_bounds("token-edit-1").is_none());
        let local = runtime.data_dir().join("authenticator.local.enc");
        let before = std::fs::read(&local).expect("isolated encrypted tokens");
        runtime
            .config()
            .update_config(|c| c.portable.tokens_enabled = false);
        vcx.update(|window, cx| {
            panel.update(cx, |h, cx| {
                h.refresh_items(cx);
                assert_eq!(h.active_tab, FilterTab::All);
                assert!(h.tokens.store.is_none());
                h.switch_filter_tab(FilterTab::Tokens, cx);
                assert_eq!(h.active_tab, FilterTab::All);
                for (key, tab) in [
                    (cbx_domain::ShortcutAction::PrevFilterTab, FilterTab::Files),
                    (cbx_domain::ShortcutAction::NextFilterTab, FilterTab::All),
                ] {
                    assert!(h.dispatch_shortcut_action(key, false, true, window, cx));
                    assert_eq!(h.active_tab, tab);
                }
            })
        });
        vcx.run_until_parked();
        redraw_headless(&mut vcx);
        assert!(vcx.debug_bounds("tab-filter.tokens").is_none());
        assert!(vcx.debug_bounds("token-code-0").is_none());
        runtime
            .config()
            .update_config(|c| c.portable.tokens_enabled = true);
        vcx.update(|_, cx| panel.update(cx, |h, cx| h.refresh_items(cx)));
        vcx.run_until_parked();
        click(&mut vcx, "tab-filter.tokens");
        assert!(vcx.debug_bounds("token-code-6").is_some());
        assert_eq!(
            before,
            std::fs::read(&local).expect("retained encrypted tokens")
        );
        click(&mut vcx, "tab-filter.files");
    }
    vcx.read(|cx| assert!(panel.read(cx).tokens.store.is_none()));
    assert!(runtime.history().render_snapshot().clips.is_empty());
    runtime.shell().shutdown_gracefully();
    runtime.history().shutdown();
}
