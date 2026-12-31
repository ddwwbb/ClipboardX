//! Replace the whole registration and publish only events from its current generation.

use super::AppRuntime;
use cbx_domain::{AppConfig, HotkeyEventKind, PlatformError, QuickPasteHotkeyPrefix};
use cbx_ipc::host::{HotkeySlot, hotkey::HotkeyStatus};
use cbx_platform::GlobalHotkeySlots;
use cbx_platform_shared::{is_reserved_system_hotkey_for_os, validate_global_hotkey_slots};

const EVENTS: [HotkeyEventKind; 4] = [
    HotkeyEventKind::TogglePanelPressed,
    HotkeyEventKind::ToggleCompactPressed,
    HotkeyEventKind::TogglePausePressed,
    HotkeyEventKind::AdvancePasteQueuePressed,
];

pub(super) struct Registration {
    pub generation: u64,
    pub issue: Option<String>,
    states: [HotkeyStatus; 4],
}

impl Registration {
    pub fn new(slots: &GlobalHotkeySlots) -> Self {
        let mut state = Self {
            generation: 0,
            issue: None,
            states: [HotkeyStatus::Unbound; 4],
        };
        state.begin(slots);
        state
    }
    pub fn begin(&mut self, slots: &GlobalHotkeySlots) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.issue = None;
        let entries = slots.core_entries();
        self.states = EVENTS.map(|kind| {
            if entries.iter().any(|(k, _)| *k == kind) {
                HotkeyStatus::Pending
            } else {
                HotkeyStatus::Unbound
            }
        });
        self.generation
    }

    pub fn report(
        &mut self,
        generation: u64,
        slot: Option<HotkeyEventKind>,
        status: HotkeyStatus,
        reason: String,
    ) -> bool {
        if self.generation != generation {
            return false;
        }
        for (kind, state) in EVENTS.iter().zip(&mut self.states) {
            if *state != HotkeyStatus::Unbound && slot.is_none_or(|s| s == *kind) {
                *state = status;
            }
        }
        if status != HotkeyStatus::Bound {
            self.issue = Some(reason);
        } else if self
            .states
            .iter()
            .all(|s| matches!(s, HotkeyStatus::Unbound | HotkeyStatus::Bound))
        {
            self.issue = None;
        }
        true
    }
    pub fn finish(&mut self, generation: u64, portal: bool, error: Option<&PlatformError>) {
        if self.generation != generation {
            return;
        }
        if let Some(error) = error {
            let status = if matches!(error, PlatformError::Unsupported(_)) {
                HotkeyStatus::Unsupported
            } else {
                HotkeyStatus::Failed
            };
            self.report(generation, None, status, error.to_string());
        } else if !portal {
            for state in &mut self.states {
                if *state == HotkeyStatus::Pending {
                    *state = HotkeyStatus::Bound;
                }
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum RebindError {
    Invalid(String),
    Restored(String),
    RestoreFailed(String, String),
}

fn replace_registration<T>(
    active: &mut Option<T>,
    next: &GlobalHotkeySlots,
    prev: &GlobalHotkeySlots,
    finalize: impl FnOnce() -> Result<(), String>,
    mut install: impl FnMut(&GlobalHotkeySlots) -> Result<T, String>,
) -> Result<(), RebindError> {
    validate_global_hotkey_slots(next).map_err(|err| RebindError::Invalid(err.to_string()))?;
    drop(active.take());
    let candidate = if next.configured_entries().is_empty() {
        Ok(None)
    } else {
        install(next).map(Some)
    };
    match candidate.and_then(|sub| finalize().map(|()| sub)) {
        Ok(sub) => {
            *active = sub;
            Ok(())
        }
        Err(reason) => {
            if prev.configured_entries().is_empty() {
                return Err(RebindError::Restored(reason));
            }
            match install(prev) {
                Ok(old) => {
                    *active = Some(old);
                    Err(RebindError::Restored(reason))
                }
                Err(rollback) => Err(RebindError::RestoreFailed(reason, rollback)),
            }
        }
    }
}

fn reconcile_win_v(
    toggle: &str,
    edit_toggle: bool,
    managed: bool,
    write: impl FnOnce(bool) -> Result<bool, PlatformError>,
) -> Result<bool, PlatformError> {
    use cbx_platform_shared::parse_hotkey;
    let wants_v = matches!((parse_hotkey(toggle), parse_hotkey("Win+V")), (Ok(a), Ok(b)) if a == b);
    if edit_toggle && wants_v {
        let changed = write(true)?;
        return Ok(managed || changed);
    }
    if managed && !wants_v {
        write(false)?;
        return Ok(false);
    }
    Ok(managed)
}

impl AppRuntime {
    pub fn hotkey_status(&self, slot: HotkeySlot) -> HotkeyStatus {
        self.registration
            .lock()
            .map(|s| s.states[slot as usize])
            .unwrap_or(HotkeyStatus::Failed)
    }

    pub fn update_hotkey(&self, slot: HotkeySlot, new_spec: String) -> Result<(), String> {
        let spec = new_spec.trim();
        if !spec.is_empty() && is_reserved_system_hotkey_for_os(self.capabilities().os_kind(), spec)
        {
            return Err(format!(
                "reserved system security shortcut '{spec}' cannot be overridden"
            ));
        }
        let mut next = (*self.snapshot_config()).clone();
        let field = match slot {
            HotkeySlot::Toggle => &mut next.portable.toggle_hotkey,
            HotkeySlot::Compact => &mut next.portable.compact_hotkey,
            HotkeySlot::Pause => &mut next.portable.pause_hotkey,
            HotkeySlot::QueueAdvance => &mut next.portable.queue_paste_hotkey,
        };
        *field = spec.to_owned();
        self.apply_hotkeys(&next, slot == HotkeySlot::Toggle)
    }

    pub fn update_quick_paste_hotkey_prefix(
        &self,
        next_prefix: QuickPasteHotkeyPrefix,
    ) -> Result<(), String> {
        let mut next = (*self.snapshot_config()).clone();
        next.portable.quick_paste_hotkey_prefix = next_prefix;
        self.apply_hotkeys(&next, false)
    }

    pub fn reset_default_hotkeys(&self) -> Result<(), String> {
        self.apply_hotkeys(
            &AppConfig::default_for_capabilities(&self.capabilities()),
            false,
        )
    }

    pub(super) fn apply_hotkeys(
        &self,
        config: &AppConfig,
        edit_toggle: bool,
    ) -> Result<(), String> {
        let managed = self.rebind_hotkeys(config, edit_toggle)?;
        self.update_config(|current| {
            current.local.win_v_managed = managed;
            let p = &mut current.portable;
            p.toggle_hotkey.clone_from(&config.portable.toggle_hotkey);
            p.compact_hotkey.clone_from(&config.portable.compact_hotkey);
            p.pause_hotkey.clone_from(&config.portable.pause_hotkey);
            p.queue_paste_hotkey
                .clone_from(&config.portable.queue_paste_hotkey);
            p.quick_paste_hotkey_prefix = config.portable.quick_paste_hotkey_prefix;
        });
        Ok(())
    }

    pub(super) fn rebind_hotkeys(
        &self,
        config: &AppConfig,
        edit_toggle: bool,
    ) -> Result<bool, String> {
        let next = GlobalHotkeySlots::from_config(config);
        let current = self.snapshot_config();
        let prev = GlobalHotkeySlots::from_config(&current);
        let mut managed = current.local.win_v_managed;
        let mut active = self
            .hotkey_sub
            .lock()
            .map_err(|_| "hotkey mutex poisoned")?;

        let finalize = || {
            if self.platform.supports_native_win_v_takeover() {
                managed = reconcile_win_v(&next.toggle, edit_toggle, managed, |enable| {
                    self.platform.set_native_win_v_takeover(enable)
                })
                .map_err(|e| e.to_string())?;
            }
            Ok(())
        };
        let result = replace_registration(&mut active, &next, &prev, finalize, |slots| {
            let sub = self
                .register_hotkeys_with_slot(slots, None)
                .map_err(|e| e.to_string())?;
            let state = self
                .registration
                .lock()
                .map_err(|_| "hotkey state poisoned")?;
            if !self.async_portal_hotkey_init
                && state.states.contains(&HotkeyStatus::Rejected)
                && let Some(issue) = &state.issue
            {
                return Err(issue.clone());
            }
            Ok(sub)
        });
        let result = match result {
            Ok(()) => Ok(()),
            Err(RebindError::Invalid(reason)) => return Err(reason),
            Err(RebindError::Restored(reason)) => {
                Err(cbx_config::t!("settings.hotkeys.restored", reason = reason).into_owned())
            }
            Err(RebindError::RestoreFailed(reason, rollback)) => Err(cbx_config::t!(
                "settings.hotkeys.restore_failed",
                reason = reason,
                rollback = rollback
            )
            .into_owned()),
        };
        if active.is_none() {
            let mut state = self
                .registration
                .lock()
                .map_err(|_| "hotkey state poisoned")?;
            let generation = state.begin(if result.is_ok() { &next } else { &prev });
            if let Err(err) = &result {
                state.report(generation, None, HotkeyStatus::Failed, err.clone());
            }
        }
        result.map(|()| managed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_win_v_releases_only_owned_entries() -> Result<(), PlatformError> {
        for owned in [false, true] {
            let managed = reconcile_win_v("Win+V", true, false, |enabled| {
                assert!(enabled);
                Ok(owned)
            })?;
            assert_eq!(managed, owned);
            for next in ["", "Ctrl+F6"] {
                let mut released = false;
                assert!(!reconcile_win_v(next, true, managed, |enabled| {
                    assert!(!enabled);
                    released = true;
                    Ok(true)
                })?);
                assert_eq!(released, owned);
            }
        }
        Ok(())
    }

    #[test]
    fn hotkey_conflict_keeps_subscription_and_rollback_is_explicit() {
        let prev = GlobalHotkeySlots::from_config(&AppConfig::default());
        let mut next = prev.clone();
        next.compact = Some(prev.toggle.clone());
        let mut active = Some(1);
        assert!(replace_registration(&mut active, &next, &prev, || Ok(()), |_| Ok(2)).is_err());
        assert_eq!(active, Some(1));
        next.compact = None;
        let rejected = replace_registration(
            &mut active,
            &next,
            &prev,
            || Err("registry denied".into()),
            |slots| Ok(if slots == &prev { 1 } else { 2 }),
        );
        assert_eq!(
            rejected,
            Err(RebindError::Restored("registry denied".into()))
        );
        assert_eq!(active, Some(1));
        let result = replace_registration(
            &mut active,
            &next,
            &prev,
            || Ok(()),
            |s| {
                if s == &prev {
                    Ok(3)
                } else {
                    Err("busy".into())
                }
            },
        );
        assert_eq!(result, Err(RebindError::Restored("busy".to_owned())));
        assert_eq!(active, Some(3));
        let result = replace_registration(
            &mut active,
            &next,
            &prev,
            || Ok(()),
            |s| Err(if s == &prev { "lost" } else { "busy" }.into()),
        );
        assert_eq!(
            result,
            Err(RebindError::RestoreFailed("busy".into(), "lost".into()))
        );
        assert_eq!(active, None);
        active = Some(4);
        assert!(
            replace_registration(
                &mut active,
                &GlobalHotkeySlots::default(),
                &prev,
                || Ok(()),
                |_| Err("must not register".into())
            )
            .is_ok()
        );
        assert_eq!(active, None);
    }

    #[test]
    fn portal_hotkey_changes_clear_stale_conflicts_and_ignore_retired_sessions() {
        let slots = GlobalHotkeySlots::from_config(&AppConfig::default());
        let mut state = Registration::new(&slots);
        let generation = state.generation;
        state.report(generation, None, HotkeyStatus::Rejected, "cancelled".into());
        assert_eq!(state.states, [HotkeyStatus::Rejected; 4]);
        for event in EVENTS {
            state.report(generation, Some(event), HotkeyStatus::Bound, String::new());
        }
        assert!(state.issue.is_none());
        state.report(generation, None, HotkeyStatus::Failed, "timed out".into());
        assert_eq!(state.states, [HotkeyStatus::Failed; 4]);
        state.begin(&GlobalHotkeySlots::default());
        assert!(!state.report(generation, None, HotkeyStatus::Bound, String::new()));
        assert_eq!(state.states, [HotkeyStatus::Unbound; 4]);
    }

    #[test]
    fn hotkey_reports_are_scoped_to_current_registration() {
        let slots = GlobalHotkeySlots::from_config(&AppConfig::default());
        let mut state = Registration::new(&slots);
        let old = state.generation;
        let current = state.begin(&slots);
        assert!(!state.report(old, None, HotkeyStatus::Failed, "expired".into()));
        state.finish(current, true, None);
        assert_eq!(state.states[0], HotkeyStatus::Pending);
        assert!(state.report(
            current,
            Some(EVENTS[1]),
            HotkeyStatus::Rejected,
            "conflict".into()
        ));
        state.finish(current, false, None);
        assert_eq!(
            state.states,
            [
                HotkeyStatus::Bound,
                HotkeyStatus::Rejected,
                HotkeyStatus::Bound,
                HotkeyStatus::Bound
            ]
        );
        state.begin(&GlobalHotkeySlots::default());
        assert_eq!(state.states, [HotkeyStatus::Unbound; 4]);
        assert!(state.issue.is_none());
    }
}
