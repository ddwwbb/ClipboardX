//! Shell-side routing of drained [`UiEvent`] batches through the exhaustive [`UiEventRoute`] table.
//!
//! Keeping the match here (instead of ad-hoc `contains` checks) means a newly added [`UiEvent`]
//! variant fails to compile in [`cbx_host::runtime::classify_ui_event`] until it has an explicit route.

use cbx_ui_core::platform_bridge::{mount_borderless_window_root, window_options_for_role};
use cbx_ui_primitives::ThemePalette;
use gpui_kit::{App, AppContext, Context, Render, Window, WindowBounds, div, prelude::*, px, size};

use super::{ShellController, is_panel_visible_on_target_monitor};
use cbx_host::runtime::{UiEventRoute, classify_ui_event};
use cbx_ipc::host::UiEvent;

/// Coalesced refresh flags produced by draining one UI event batch.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct UiEventDispatchOutcome {
    pub(super) config_changed: bool,
    pub(super) history_changed: bool,
    pub(super) update_changed: bool,
    pub(super) toast_changed: bool,
    pub(super) shutdown_requested: bool,
}

/// Routes every drained [`UiEvent`] to its single shell side effect and returns coalesced flags.
pub(super) fn dispatch_ui_events(
    shell: &mut ShellController,
    updates: &[UiEvent],
    follow_cursor_monitor: bool,
    cx: &mut App,
) -> UiEventDispatchOutcome {
    let mut outcome = UiEventDispatchOutcome::default();

    let mut manual_paste = false;
    let mut cli_toggle_panel = false;
    let mut cli_activate_existing = false;
    for ev in updates {
        match classify_ui_event(*ev) {
            UiEventRoute::Shutdown => {
                shell.shutdown_and_quit(cx);
                outcome.shutdown_requested = true;
                return outcome;
            }

            UiEventRoute::CliQuickPasteSlot(slot) => shell.trigger_quick_paste_slot(slot, cx),
            UiEventRoute::CliTogglePanel => cli_toggle_panel = true,
            UiEventRoute::CliActivateExistingInstance => cli_activate_existing = true,
            UiEventRoute::RefreshHistory => outcome.history_changed = true,
            UiEventRoute::RefreshConfig => outcome.config_changed = true,
            UiEventRoute::RefreshUpdate => outcome.update_changed = true,
            UiEventRoute::ManualPasteRequired => manual_paste = true,
            UiEventRoute::RefreshToast => outcome.toast_changed = true,
        }
    }

    if manual_paste {
        shell.show_manual_paste_notice(cx);
    }
    if cli_toggle_panel {
        if is_panel_visible_on_target_monitor(shell, follow_cursor_monitor, cx) {
            shell.dismiss_panel_explicitly(360, cx);
        } else {
            shell.show_panel(cx);
        }
    } else if cli_activate_existing {
        shell.show_panel(cx);
    }
    outcome
}

/// A paste may dismiss the panel before the next frame. Never queue this message
/// on a history view that can be hidden or entirely absent.
struct ManualPasteNotice(ThemePalette);

impl Render for ManualPasteNotice {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "manual-paste-notice".to_owned())
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(self.0.bg_window)
            .text_color(self.0.text_primary)
            .text_size(px(15.0))
            .child(cbx_config::t!("footer.manual_paste").into_owned())
    }
}

impl ShellController {
    fn show_manual_paste_notice(&self, cx: &mut App) {
        let open = self.manual_paste_notice_open.clone();
        if open.replace(true) {
            return;
        }
        let bounds = WindowBounds::centered(None, size(px(388.0), px(56.0)), cx);
        let options = window_options_for_role(
            cbx_domain::WindowRole::HoverPreview,
            bounds,
            false,
            cx.compositor_name(),
        );
        let cfg = self.ports.config().snapshot_config();
        let pending = crate::window_session::open_window(cx, options, move |window, cx| {
            let palette = ThemePalette::resolve_for_config(&cfg, window.appearance());
            let view = cx.new(|_| ManualPasteNotice(palette));
            mount_borderless_window_root(view, 12.0, window, cx)
        });
        cx.spawn(async move |cx| {
            match pending.await {
                Ok(window) => {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(3))
                        .await;
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
                Err(error) => tracing::warn!(%error, "manual paste notice could not open"),
            }
            open.set(false);
        })
        .detach();
    }
}
