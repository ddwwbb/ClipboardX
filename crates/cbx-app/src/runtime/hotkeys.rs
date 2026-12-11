//! Global shortcut settings, OS registration transactions, and Wayland authorization.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use cbx_model::{AppConfig, HotkeyEventKind};
use cbx_platform::{
    HotkeyRegistrationIssue, HotkeySubscription, PlatformBundle, is_reserved_system_hotkey,
    parse_hotkey,
};

use super::{AppRuntime, UiEvent, UiWakeupSlot, trigger_ui_wakeup};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeySlot {
    Toggle,
    Compact,
    Pause,
    QueueAdvance,
}

impl HotkeySlot {
    const ALL: [Self; 4] = [Self::Toggle, Self::Compact, Self::Pause, Self::QueueAdvance];

    fn event(self) -> HotkeyEventKind {
        match self {
            Self::Toggle => HotkeyEventKind::TogglePanelPressed,
            Self::Compact => HotkeyEventKind::ToggleCompactPressed,
            Self::Pause => HotkeyEventKind::TogglePausePressed,
            Self::QueueAdvance => HotkeyEventKind::AdvancePasteQueuePressed,
        }
    }

    pub fn label(self) -> String {
        let key = match self {
            Self::Toggle => "settings.hotkeys.toggle_card",
            Self::Compact => "settings.hotkeys.compact_card",
            Self::Pause => "settings.hotkeys.pause_card",
            Self::QueueAdvance => "settings.hotkeys.queue_advance_card",
        };
        crate::i18n::translate(key).into_owned()
    }

    pub fn spec(self, cfg: &AppConfig) -> &str {
        match self {
            Self::Toggle => &cfg.toggle_hotkey,
            Self::Compact => &cfg.compact_hotkey,
            Self::Pause => &cfg.pause_hotkey,
            Self::QueueAdvance => &cfg.queue_paste_hotkey,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct HotkeyBindings([String; 4]);

impl HotkeyBindings {
    fn from_config(cfg: &AppConfig) -> Self {
        Self(HotkeySlot::ALL.map(|slot| slot.spec(cfg).to_owned()))
    }

    fn spec(&self, slot: HotkeySlot) -> &str {
        &self.0[slot as usize]
    }

    fn slots(&self) -> impl Iterator<Item = HotkeySlot> {
        HotkeySlot::ALL
            .into_iter()
            .filter(|&slot| !self.spec(slot).trim().is_empty())
    }

    fn write_to(self, cfg: &mut AppConfig) {
        [
            cfg.toggle_hotkey,
            cfg.compact_hotkey,
            cfg.pause_hotkey,
            cfg.queue_paste_hotkey,
        ] = self.0;
    }

    fn validate(&self, changed_slot: Option<HotkeySlot>) -> Result<(), String> {
        let mut parsed = Vec::with_capacity(4);
        // Check the edited slot last so its error names the action already using the shortcut.
        for slot in self
            .slots()
            .filter(|slot| Some(*slot) != changed_slot)
            .chain(changed_slot.filter(|&slot| !self.spec(slot).trim().is_empty()))
        {
            let spec = self.spec(slot);
            let hotkey = parse_hotkey(spec).map_err(|err| err.to_string())?;
            if is_reserved_system_hotkey(spec) {
                return Err(
                    crate::t!("settings.general.hotkey_err_reserved", hotkey = spec).into_owned(),
                );
            }
            if let Some((_, other)) = parsed.iter().find(|(key, _)| *key == hotkey) {
                return Err(crate::t!(
                    "settings.hotkeys.in_app_conflict",
                    shortcut = spec,
                    action = HotkeySlot::label(*other)
                )
                .into_owned());
            }
            parsed.push((hotkey, slot));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct RegisteredHotkeys {
    sub: Option<Box<dyn HotkeySubscription>>,
    active: Vec<HotkeySlot>,
    issues: Vec<HotkeyRegistrationIssue>,
}

impl RegisteredHotkeys {
    fn register(platform: &PlatformBundle, bindings: &HotkeyBindings) -> Result<Self, String> {
        if bindings.slots().next().is_none() {
            return Ok(Self::default());
        }
        let issues = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&issues);
        let sub = platform
            .input
            .register_hotkeys_with_queue(
                bindings.spec(HotkeySlot::Toggle),
                bindings.spec(HotkeySlot::Compact),
                bindings.spec(HotkeySlot::Pause),
                Some(bindings.spec(HotkeySlot::QueueAdvance)),
                None,
                Arc::new(move |issue| {
                    if let Ok(mut issues) = sink.lock() {
                        issues.push(issue);
                    }
                }),
            )
            .map_err(|err| err.to_string())?;
        let issues = std::mem::take(&mut *issues.lock().map_err(|err| err.to_string())?);
        let active = bindings
            .slots()
            .filter(|slot| !issues.iter().any(|issue| issue.slot == Some(slot.event())))
            .collect();
        Ok(Self {
            sub: Some(sub),
            active,
            issues,
        })
    }

    pub(super) fn poll_event(&self) -> Option<HotkeyEventKind> {
        self.sub.as_ref().and_then(|sub| sub.poll_event())
    }

    fn is_active(&self, slot: HotkeySlot) -> bool {
        if let Some(portal) = self.portal_shortcuts() {
            return portal.iter().any(|(event, _)| *event == slot.event());
        }
        self.active.contains(&slot)
    }

    fn portal_shortcuts(&self) -> Option<Vec<(HotkeyEventKind, String)>> {
        self.sub.as_ref().and_then(|sub| sub.portal_shortcuts())
    }

    fn require(&self, slots: &[HotkeySlot], bindings: &HotkeyBindings) -> Result<(), String> {
        let missing = slots
            .iter()
            .filter(|&&slot| !self.is_active(slot))
            .map(|&slot| {
                let detail = self
                    .issues
                    .iter()
                    .find(|issue| issue.slot == Some(slot.event()));
                let slot_label = slot.label();
                let spec = bindings.spec(slot);
                match detail {
                    Some(issue) => format!("{slot_label} ({spec}) — {}", issue.reason),
                    None => format!("{slot_label} ({spec})"),
                }
            })
            .collect::<Vec<_>>();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(missing.join("\n"))
        }
    }

    fn close(&mut self) -> Result<(), String> {
        if let Some(sub) = self.sub.as_mut() {
            sub.close().map_err(|err| err.to_string())?;
        }
        self.sub = None;
        Ok(())
    }

    fn issue_text(&self) -> Option<String> {
        (!self.issues.is_empty()).then(|| {
            self.issues
                .iter()
                .map(|issue| format!("{}: {}", issue.shortcut, issue.reason))
                .collect::<Vec<_>>()
                .join("\n")
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HotkeyUpdate {
    Single(HotkeySlot),
    Reset,
}

fn replace_hotkeys(
    current: &mut RegisteredHotkeys,
    previous: &HotkeyBindings,
    next: &HotkeyBindings,
    update: HotkeyUpdate,
    register: impl Fn(&HotkeyBindings) -> Result<RegisteredHotkeys, String>,
    update_system: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let previously_active = previous
        .slots()
        .filter(|&slot| current.is_active(slot))
        .collect::<Vec<_>>();
    let required = next
        .slots()
        .filter(|&slot| {
            update == HotkeyUpdate::Reset
                || update == HotkeyUpdate::Single(slot)
                || previously_active.contains(&slot)
        })
        .collect::<Vec<_>>();

    if current.sub.is_none() && required.is_empty() {
        // No OS subscriptions exist and this edit only removes inactive preferences.
        return update_system();
    }
    current.close().map_err(|reason| {
        crate::t!("settings.hotkeys.release_failed", reason = reason).into_owned()
    })?;

    let attempt = register(next).and_then(|mut candidate| {
        let result = candidate
            .require(&required, next)
            .and_then(|()| update_system());
        if let Err(reason) = result {
            return match candidate.close() {
                Ok(()) => Err(reason),
                Err(close_error) => Err(format!("{reason}\n{close_error}")),
            };
        }
        Ok(candidate)
    });
    match attempt {
        Ok(candidate) => {
            *current = candidate;
            Ok(())
        }
        Err(reason) => {
            let mut restore = previous.clone();
            for slot in HotkeySlot::ALL {
                if !previously_active.contains(&slot) {
                    restore.0[slot as usize].clear();
                }
            }
            let restoration = register(&restore).and_then(|restored| {
                let result = restored.require(&previously_active, &restore);
                // Retain any slots restored even when the OS could not restore all of them.
                *current = restored;
                result
            });
            let error =
                crate::t!("settings.hotkeys.registration_failed", reason = reason).into_owned();
            match restoration {
                Ok(()) => Err(error),
                Err(reason) => Err(format!(
                    "{error}\n{}",
                    crate::t!("settings.hotkeys.restore_failed", reason = reason),
                )),
            }
        }
    }
}

type PortalBindings = Vec<(HotkeyEventKind, String)>;

struct PortalHotkeyChange {
    previous: HotkeyBindings,
    next: HotkeyBindings,
    update: Option<HotkeyUpdate>,
}

pub(super) struct PortalHotkeys {
    changes: Sender<PortalHotkeyChange>,
    results: Receiver<(Result<(), String>, Option<String>)>,
    events: Receiver<HotkeyEventKind>,
    bindings: Arc<Mutex<PortalBindings>>,
    pending: Option<HotkeyBindings>,
}

impl PortalHotkeys {
    fn spawn(
        register: impl Fn(&HotkeyBindings) -> Result<RegisteredHotkeys, String> + Send + 'static,
        ui_tx: Sender<UiEvent>,
        wakeup: UiWakeupSlot,
    ) -> Result<Self, String> {
        let (changes, requests) = mpsc::channel::<PortalHotkeyChange>();
        let (result_tx, results) = mpsc::channel();
        let (event_tx, events) = mpsc::sync_channel(32);
        let bindings = Arc::new(Mutex::new(Vec::new()));
        let shared_bindings = Arc::clone(&bindings);
        thread::Builder::new()
            .name("clipboardx-portal-hotkeys".to_owned())
            .spawn(move || {
                let mut current = RegisteredHotkeys::default();
                loop {
                    let mut result = None;
                    match requests.recv_timeout(Duration::from_millis(15)) {
                        Ok(change) => {
                            result = Some(match change.update {
                                Some(update) => replace_hotkeys(
                                    &mut current,
                                    &change.previous,
                                    &change.next,
                                    update,
                                    &register,
                                    || Ok(()),
                                ),
                                None => {
                                    register(&change.next).map(|registered| current = registered)
                                }
                            });
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    if let Some(event) = current.poll_event()
                        && event_tx.try_send(event).is_ok()
                    {
                        trigger_ui_wakeup(&wakeup);
                    }
                    let actual = current.portal_shortcuts().unwrap_or_default();
                    let changed = if let Ok(mut bindings) = shared_bindings.lock() {
                        let changed = *bindings != actual;
                        *bindings = actual;
                        changed
                    } else {
                        false
                    };
                    let completed = result.is_some();
                    if let Some(result) = result
                        && result_tx.send((result, current.issue_text())).is_err()
                    {
                        break;
                    }
                    if changed || completed {
                        let _ = ui_tx.send(UiEvent::ConfigUpdated);
                        trigger_ui_wakeup(&wakeup);
                    }
                }
                if let Err(err) = current.close() {
                    tracing::warn!(error = %err, "failed to close global shortcut portal session");
                }
            })
            .map_err(|err| err.to_string())?;

        Ok(Self {
            changes,
            results,
            events,
            bindings,
            pending: None,
        })
    }
}

impl AppRuntime {
    pub(super) fn init_hotkeys(&self, cfg: &AppConfig) {
        let bindings = HotkeyBindings::from_config(cfg);
        if self.portal_hotkeys_enabled {
            if bindings.slots().next().is_some()
                && let Err(err) = self.request_portal_hotkeys(bindings.clone(), bindings, None)
            {
                self.set_hotkey_issue(Some(err));
            }
        } else {
            match RegisteredHotkeys::register(&self.platform, &bindings) {
                Ok(registered) => {
                    if let Some(issue) = registered
                        .issues
                        .iter()
                        .find(|issue| issue.slot == Some(HotkeyEventKind::TogglePanelPressed))
                    {
                        self.push_toast(
                            crate::t!(
                                "toast.toggle_hotkey_conflict",
                                shortcut = issue.shortcut.as_str()
                            )
                            .into_owned(),
                        );
                    }
                    self.set_hotkey_issue(registered.issue_text());
                    *self.hotkey_sub.borrow_mut() = registered;
                }
                Err(err) => self.set_hotkey_issue(Some(err)),
            }
        }
    }

    fn set_hotkey_issue(&self, issue: Option<String>) {
        if let Some(reason) = issue.as_ref() {
            tracing::warn!(%reason, "global shortcut registration issue");
        }
        *self.last_hotkey_issue.borrow_mut() = issue;
    }

    pub fn last_hotkey_issue(&self) -> Option<String> {
        self.last_hotkey_issue.borrow().clone()
    }

    pub fn hotkey_registration_pending(&self) -> bool {
        self.portal_hotkeys
            .borrow()
            .as_ref()
            .is_some_and(|worker| worker.pending.is_some())
    }

    /// The outer option identifies portal-backed registration; the inner option means bound.
    pub fn portal_hotkey_trigger(&self, slot: HotkeySlot) -> Option<Option<String>> {
        self.portal_hotkeys_enabled.then(|| {
            self.portal_hotkeys.borrow().as_ref().and_then(|worker| {
                worker
                    .bindings
                    .lock()
                    .ok()?
                    .iter()
                    .find(|(event, _)| *event == slot.event())
                    .map(|(_, description)| description.clone())
            })
        })
    }

    fn request_portal_hotkeys(
        &self,
        previous: HotkeyBindings,
        next: HotkeyBindings,
        update: Option<HotkeyUpdate>,
    ) -> Result<(), String> {
        let mut portal = self.portal_hotkeys.borrow_mut();
        if portal.is_none() {
            let platform = Arc::clone(&self.platform);
            *portal = Some(PortalHotkeys::spawn(
                move |bindings| RegisteredHotkeys::register(&platform, bindings),
                self.ui_tx.clone(),
                Arc::clone(&self.ui_wakeup),
            )?);
        }
        let worker = portal
            .as_mut()
            .ok_or_else(|| "portal shortcuts worker unavailable".to_owned())?;
        if worker.pending.is_some() {
            return Err(crate::t!("settings.hotkeys.waiting_for_portal").into_owned());
        }
        while worker.events.try_recv().is_ok() {}
        worker
            .changes
            .send(PortalHotkeyChange {
                previous,
                next: next.clone(),
                update,
            })
            .map_err(|err| err.to_string())?;
        worker.pending = Some(next);
        self.set_hotkey_issue(None);
        Ok(())
    }

    pub(super) fn poll_registered_hotkey(&self) -> Option<HotkeyEventKind> {
        let mut portal = self.portal_hotkeys.borrow_mut();
        let Some(worker) = portal.as_mut() else {
            return self.hotkey_sub.borrow().poll_event();
        };
        if worker.pending.is_some() {
            let (outcome, issue) = match worker.results.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => (
                    Err("Wayland shortcut registration worker stopped".to_owned()),
                    None,
                ),
            };
            let next = worker.pending.take();
            drop(portal);
            match outcome {
                Ok(()) => {
                    self.set_hotkey_issue(issue);
                    if let Some(next) = next
                        && next != HotkeyBindings::from_config(&self.snapshot_config())
                    {
                        self.persist_hotkeys(next);
                    }
                }
                Err(err) => self.set_hotkey_issue(Some(err)),
            }
            self.notify_ui(UiEvent::ConfigUpdated);
            None
        } else {
            worker.events.try_recv().ok()
        }
    }

    pub fn is_hotkey_hook_active(&self) -> bool {
        self.hotkey_sub
            .borrow()
            .sub
            .as_ref()
            .is_some_and(|sub| sub.is_system_hook_active())
    }

    pub fn update_hotkey(&self, slot: HotkeySlot, new_spec: String) -> Result<(), String> {
        let previous = HotkeyBindings::from_config(&self.snapshot_config());
        let mut next = previous.clone();
        next.0[slot as usize] = new_spec.trim().to_owned();
        next.validate(Some(slot))?;
        self.apply_hotkeys(previous, next, HotkeyUpdate::Single(slot), None)
    }

    pub fn reset_default_hotkeys(&self) -> Result<(), String> {
        let previous = HotkeyBindings::from_config(&self.snapshot_config());
        let defaults = AppConfig::default_for_capabilities(&self.capabilities());
        let next = HotkeyBindings::from_config(&defaults);
        next.validate(None)?;
        self.apply_hotkeys(previous, next, HotkeyUpdate::Reset, None)
    }

    pub fn set_win_v_takeover(&self, enabled: bool) -> Result<(), String> {
        let previous = HotkeyBindings::from_config(&self.snapshot_config());
        let mut next = previous.clone();
        next.0[HotkeySlot::Toggle as usize] = if enabled {
            "Win+V".to_owned()
        } else {
            AppConfig::default_for_capabilities(&self.capabilities()).toggle_hotkey
        };
        next.validate(Some(HotkeySlot::Toggle))?;
        self.apply_hotkeys(
            previous,
            next,
            HotkeyUpdate::Single(HotkeySlot::Toggle),
            Some(enabled),
        )
    }

    fn apply_hotkeys(
        &self,
        previous: HotkeyBindings,
        next: HotkeyBindings,
        update: HotkeyUpdate,
        takeover: Option<bool>,
    ) -> Result<(), String> {
        if self.portal_hotkeys_enabled {
            return self.request_portal_hotkeys(previous, next, Some(update));
        }

        let release_win_v = self.platform.supports_native_win_v_takeover()
            && is_win_v(previous.spec(HotkeySlot::Toggle))
            && !is_win_v(next.spec(HotkeySlot::Toggle));
        let mut current = self.hotkey_sub.borrow_mut();
        replace_hotkeys(
            &mut current,
            &previous,
            &next,
            update,
            |bindings| RegisteredHotkeys::register(&self.platform, bindings),
            || match takeover.or(release_win_v.then_some(false)) {
                Some(enabled) => self
                    .platform
                    .set_native_win_v_takeover(enabled)
                    .map_err(|err| {
                        crate::t!("settings.hotkeys.win_v_update_failed", reason = err).into_owned()
                    }),
                None => Ok(()),
            },
        )?;
        let issue = current.issue_text();
        drop(current);
        self.set_hotkey_issue(issue);
        self.persist_hotkeys(next);
        Ok(())
    }

    fn persist_hotkeys(&self, next: HotkeyBindings) {
        self.update_config(|cfg| {
            if cfg.toggle_hotkey != next.spec(HotkeySlot::Toggle)
                && let Ok(mut trigger) = self.trigger_sm.lock()
            {
                *trigger = cbx_platform::HotkeyTriggerStateMachine::new();
            }
            next.write_to(cfg);
        });
    }
}

pub(crate) fn is_win_v(spec: &str) -> bool {
    match (parse_hotkey(spec), parse_hotkey("Win+V")) {
        (Ok(spec), Ok(win_v)) => spec == win_v,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    struct LocalSubscription {
        _thread_local: Rc<()>,
        event: Cell<Option<HotkeyEventKind>>,
        dropped: Arc<AtomicBool>,
    }

    impl HotkeySubscription for LocalSubscription {
        fn poll_event(&self) -> Option<HotkeyEventKind> {
            self.event.take()
        }

        fn portal_shortcuts(&self) -> Option<PortalBindings> {
            Some(vec![(
                HotkeyEventKind::TogglePausePressed,
                "Ctrl+P".to_owned(),
            )])
        }
    }

    impl Drop for LocalSubscription {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::Release);
        }
    }

    #[test]
    fn portal_worker_waits_for_registration_and_bridges_non_send_handle() -> Result<(), String> {
        let (allow, authorized) = mpsc::sync_channel::<()>(1);
        let authorized = Mutex::new(authorized);
        let (ui_tx, _) = mpsc::channel();
        let dropped = Arc::new(AtomicBool::new(false));
        let dropped_on_worker = Arc::clone(&dropped);
        let worker = PortalHotkeys::spawn(
            move |_| {
                authorized
                    .lock()
                    .map_err(|err| err.to_string())?
                    .recv_timeout(Duration::from_secs(2))
                    .map_err(|err| err.to_string())?;
                Ok(RegisteredHotkeys {
                    sub: Some(Box::new(LocalSubscription {
                        _thread_local: Rc::new(()),
                        event: Cell::new(Some(HotkeyEventKind::TogglePausePressed)),
                        dropped: Arc::clone(&dropped_on_worker),
                    })),
                    ..RegisteredHotkeys::default()
                })
            },
            ui_tx,
            Arc::new(Mutex::new(None)),
        )?;
        let previous = HotkeyBindings::from_config(&AppConfig::default());
        worker
            .changes
            .send(PortalHotkeyChange {
                previous: previous.clone(),
                next: previous,
                update: None,
            })
            .map_err(|err| err.to_string())?;
        assert!(matches!(
            worker.results.try_recv(),
            Err(TryRecvError::Empty)
        ));
        assert!(matches!(worker.events.try_recv(), Err(TryRecvError::Empty)));

        allow.send(()).map_err(|err| err.to_string())?;
        worker
            .results
            .recv_timeout(Duration::from_secs(2))
            .map_err(|err| err.to_string())?
            .0?;
        assert_eq!(
            worker.events.recv_timeout(Duration::from_secs(2)).ok(),
            Some(HotkeyEventKind::TogglePausePressed)
        );
        assert_eq!(
            *worker.bindings.lock().map_err(|err| err.to_string())?,
            [(HotkeyEventKind::TogglePausePressed, "Ctrl+P".to_owned())]
        );
        drop(worker);
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !dropped.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(dropped.load(Ordering::Acquire));
        Ok(())
    }

    #[test]
    fn clear_rejects_partial_replacement_and_reports_partial_restore() {
        let previous = HotkeyBindings::from_config(&AppConfig::default());
        let mut next = previous.clone();
        next.0[HotkeySlot::Toggle as usize].clear();
        let mut current = RegisteredHotkeys {
            active: HotkeySlot::ALL.to_vec(),
            ..RegisteredHotkeys::default()
        };
        let attempted = Cell::new(0);
        let result = replace_hotkeys(
            &mut current,
            &previous,
            &next,
            HotkeyUpdate::Single(HotkeySlot::Toggle),
            |requested| {
                attempted.set(attempted.get() + 1);
                if attempted.get() == 1 {
                    assert!(requested.spec(HotkeySlot::Toggle).is_empty());
                    Ok(RegisteredHotkeys {
                        active: vec![HotkeySlot::Compact, HotkeySlot::QueueAdvance],
                        ..RegisteredHotkeys::default()
                    })
                } else {
                    assert!(*requested == previous);
                    Ok(RegisteredHotkeys {
                        active: vec![
                            HotkeySlot::Toggle,
                            HotkeySlot::Pause,
                            HotkeySlot::QueueAdvance,
                        ],
                        ..RegisteredHotkeys::default()
                    })
                }
            },
            || panic!("do not change system state after a failed registration"),
        );

        assert_eq!(attempted.get(), 2);
        let Err(error) = result else {
            panic!("partial registration and partial restoration must be reported");
        };
        assert!(error.contains(previous.spec(HotkeySlot::Pause)));
        assert!(error.contains(previous.spec(HotkeySlot::Compact)));
        assert!(current.is_active(HotkeySlot::Toggle));
        assert!(current.is_active(HotkeySlot::Pause));
        assert!(current.is_active(HotkeySlot::QueueAdvance));
        assert!(!current.is_active(HotkeySlot::Compact));
    }

    #[test]
    fn retrying_the_same_shortcut_requires_a_new_registration_result() {
        let previous = HotkeyBindings::from_config(&AppConfig::default());
        let mut current = RegisteredHotkeys::default();
        let attempt = Cell::new(false);
        let result = replace_hotkeys(
            &mut current,
            &previous,
            &previous,
            HotkeyUpdate::Single(HotkeySlot::Pause),
            |requested| {
                if requested.slots().next().is_none() {
                    return Ok(RegisteredHotkeys::default());
                }
                attempt.set(true);
                Ok(RegisteredHotkeys::default())
            },
            || panic!("the desktop did not bind the retried shortcut"),
        );
        assert!(attempt.get());
        assert!(result.is_err());
    }

    #[test]
    fn conflict_names_the_existing_action_even_with_a_different_modifier_alias() {
        let mut bindings = HotkeyBindings::from_config(&AppConfig::default());
        bindings.0[HotkeySlot::QueueAdvance as usize] = "control+ALT+p".to_owned();
        let result = bindings.validate(Some(HotkeySlot::QueueAdvance));
        assert!(
            result.is_err_and(|err| ["zh-CN", "en-US"].into_iter().any(|locale| {
                let label = crate::i18n::translate_in_locale(locale, "settings.hotkeys.pause_card");
                err.contains(label.as_ref())
            }))
        );
        bindings.0[HotkeySlot::QueueAdvance as usize].clear();
        assert!(bindings.validate(Some(HotkeySlot::QueueAdvance)).is_ok());
        assert!(is_win_v("super+v"));
        assert!(!is_win_v("Win+Shift+V"));
        assert!(!is_win_v(""));
    }
}
