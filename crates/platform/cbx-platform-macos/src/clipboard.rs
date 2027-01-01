//! macOS AppKit `NSPasteboard` native clipboard backend (`ClipboardBackend`) with zero third-party
//! clipboard crate.
//!
//! Directly reads, writes, clears, and monitors `NSPasteboard.generalPasteboard` (`changeCount`),
//! honoring password-manager concealed/transient UTIs and Microsoft Word deferred link-object
//! promises (`com.microsoft.Link-Source` + `com.microsoft.ObjectLink`).

#[cfg(any(target_os = "macos", test))]
use std::sync::{Arc, Condvar, Mutex};
#[cfg(target_os = "macos")]
use std::thread::{self, JoinHandle};
#[cfg(any(target_os = "macos", test))]
use std::time::{Duration, Instant};

use cbx_domain::{ClipboardEventHandler, ClipboardPayload, ClipboardWriteBatch, PlatformError};
use cbx_platform_shared::{
    CaptureGate, ClipboardBackend, ClipboardWatchSubscription, ForegroundWindowProbe,
    SelfWriteSuppressor, is_macos_confidential_pasteboard_type,
};
#[cfg(target_os = "macos")]
use cbx_platform_shared::{
    ClipboardReadOutcome, MAX_CLIP_TEXT_BYTES, NativeChangeProcessor, NativeClipboardProbe,
    RawClipboardData, classify_raw_clipboard_data, execute_suppressed_clear,
    execute_suppressed_write, execute_suppressed_write_batch,
};

#[cfg(target_os = "macos")]
use crate::ffi::appkit;
#[cfg(any(target_os = "macos", test))]
use cbx_platform_shared::{
    ClipboardCaptureOutcome, ClipboardReadRevision, ClipboardSequenceTracker,
};

/// Native macOS pasteboard UTI carrying raw PNG image data.
pub const MACOS_NATIVE_PNG_UTI: &str = "public.png";

/// Microsoft Word pasteboard type advertised for bookmarked or cross-referenced selections.
pub const MICROSOFT_WORD_LINK_SOURCE_TYPE: &str = "com.microsoft.Link-Source";

/// Microsoft Word companion pasteboard type paired with [`MICROSOFT_WORD_LINK_SOURCE_TYPE`] on
/// deferred image/PDF promises whose eager materialization deadlocks Word.
pub const MICROSOFT_WORD_OBJECT_LINK_TYPE: &str = "com.microsoft.ObjectLink";

#[cfg(target_os = "macos")]
const MAX_MACOS_IMAGE_BYTES: usize = 64 * 1024 * 1024;
#[cfg(target_os = "macos")]
const MACOS_CHANGE_POLL_MS: u64 = 180;
#[cfg(target_os = "macos")]
const MACOS_COALESCE_MS: u64 = 50;
#[cfg(any(target_os = "macos", test))]
const MACOS_CAPTURE_ATTEMPTS: u8 = 5;

#[cfg(any(target_os = "macos", test))]
fn capture_pasteboard_change(
    tracker: &mut ClipboardSequenceTracker,
    observed: Option<u64>,
    capture: impl FnOnce() -> (ClipboardCaptureOutcome, Option<u64>),
    latest: impl FnOnce() -> Option<u64>,
) -> Option<u64> {
    if !tracker.should_process(observed) {
        return None;
    }
    let (outcome, consumed) = capture();
    // Settle only on the count actually consumed inside the capture. On a retryable failure, a
    // newer count observed afterwards remains unsettled for the next cycle instead of being
    // settled prematurely (which would cause the watchdog to skip that write).
    let latest_after = if outcome == ClipboardCaptureOutcome::RetryableFailure {
        latest().or(consumed)
    } else {
        consumed
    };
    tracker.record_outcome(consumed, latest_after, outcome);
    // Once a non-retryable outcome settled on the verified consumed sequence, drop the outer
    // candidate so a stale pre-read count (e.g. 101 after consuming 102) never re-triggers.
    if outcome != ClipboardCaptureOutcome::RetryableFailure && consumed.is_some() {
        return None;
    }
    if tracker.should_process(latest_after) {
        latest_after
    } else if tracker.should_process(observed) {
        observed
    } else {
        None
    }
}

#[cfg(any(target_os = "macos", test))]
fn settle_macos_read_revision(
    revision: &mut ClipboardReadRevision,
    verified_change_count: Option<u64>,
) -> Result<(), &'static str> {
    let Some(seq) = verified_change_count.filter(|&v| v != 0) else {
        return Err("NSPasteboard changeCount unavailable during read");
    };
    if let Some(expected) = revision.current()
        && expected != seq
    {
        return Err("NSPasteboard changeCount changed during read");
    }
    revision.observe_locked(Some(seq));
    Ok(())
}

#[cfg(target_os = "macos")]
fn install_change_timer<T>(
    tracker: &ClipboardSequenceTracker,
    start: impl FnOnce(Option<u64>) -> Option<T>,
) -> Option<T> {
    // A fresh read would consume copies made since the last poll without dispatching them.
    start(tracker.settled_seq())
}

/// Returns `true` when `types` contains both `com.microsoft.Link-Source` and
/// `com.microsoft.ObjectLink`, signaling a deferred Word link object whose image promise
/// must not be materialized eagerly.
pub fn has_deferred_word_link_object_types(types: &[&str]) -> bool {
    let mut has_link_source = false;
    let mut has_object_link = false;
    for raw in types {
        let ty = raw.trim();
        if ty == MICROSOFT_WORD_LINK_SOURCE_TYPE {
            has_link_source = true;
        } else if ty == MICROSOFT_WORD_OBJECT_LINK_TYPE {
            has_object_link = true;
        }
        if has_link_source && has_object_link {
            return true;
        }
    }
    false
}

/// Returns `true` when any pasteboard UTI in `types` matches a known macOS confidential or
/// transient password-manager marker.
pub fn has_any_confidential_pasteboard_type(types: &[&str]) -> bool {
    types
        .iter()
        .any(|ty| is_macos_confidential_pasteboard_type(ty))
}

/// macOS `NSPasteboard` backend implementing [`ClipboardBackend`].
#[derive(Debug, Default, Clone, Copy)]
pub struct MacosClipboardBackend;

impl MacosClipboardBackend {
    pub const fn new() -> Self {
        Self
    }
}

#[cfg(target_os = "macos")]
fn probe_macos_pasteboard(
    revision: Option<&mut ClipboardReadRevision>,
    check_confidential: bool,
    collect_native_raw: bool,
    source_app_name: Option<&str>,
    source_app_id: Option<&str>,
) -> NativeClipboardProbe {
    let expected_revision = revision.as_ref().and_then(|rev| rev.current());
    let raw_pb = match appkit::read_pasteboard_raw(
        expected_revision,
        check_confidential,
        MAX_CLIP_TEXT_BYTES,
        MAX_MACOS_IMAGE_BYTES,
        collect_native_raw,
    ) {
        appkit::MacosPasteboardReadResult::Ready(raw) => raw,
        appkit::MacosPasteboardReadResult::ConfidentialBlocked(seq) => {
            if let Some(rev) = revision {
                rev.observe_locked(seq);
            }
            return NativeClipboardProbe::ConfidentialBlocked;
        }
        appkit::MacosPasteboardReadResult::TornChangeCount => {
            return NativeClipboardProbe::Busy(
                "NSPasteboard changeCount changed during read".to_owned(),
            );
        }
        appkit::MacosPasteboardReadResult::Unavailable => {
            return NativeClipboardProbe::Busy("NSPasteboard unavailable".to_owned());
        }
    };
    if let Some(rev) = revision
        && let Err(reason) = settle_macos_read_revision(rev, raw_pb.change_count)
    {
        return NativeClipboardProbe::Busy(reason.to_owned());
    }
    let os_confidential = raw_pb.os_confidential;
    let deferred_word = raw_pb.deferred_word_link_object;
    let raw_tiff = raw_pb.raw_tiff;
    let has_image = raw_pb.native_png.is_some() || raw_tiff.is_some();

    let mut raw = RawClipboardData {
        formats: raw_pb.formats.clone(),
        files: raw_pb.files,
        atomic_text: None,
        plain_text: raw_pb.plain_text,
        html: raw_pb.html,
        rtf: raw_pb.rtf,
        has_image,
        native_png: raw_pb.native_png,
        deferred_word_link_object: deferred_word,
        native_formats: raw_pb.native_formats,
    };
    let captured_native_formats = std::mem::take(&mut raw.native_formats);
    let outcome = classify_raw_clipboard_data(
        raw,
        source_app_name,
        source_app_id,
        || None,
        move || {
            raw_tiff
                .as_deref()
                .and_then(|tiff| appkit::convert_tiff_to_png_with_dims(tiff, MAX_MACOS_IMAGE_BYTES))
        },
    );
    let ready_native_formats = if matches!(outcome, ClipboardReadOutcome::Captured(..)) {
        captured_native_formats
    } else {
        Vec::new()
    };

    NativeClipboardProbe::Ready {
        formats: raw_pb.formats,
        native_formats: ready_native_formats,
        os_confidential,
        outcome,
    }
}

#[cfg(any(target_os = "macos", test))]
struct WatcherWakeState {
    pending_change: Option<u64>,
    stopped: bool,
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatcherWakeOutcome {
    Changed(u64),
    Timeout,
    Stopped,
}

/// Lock-free-when-idle wakeup primitive shared between the main-queue GCD pasteboard timer,
/// `MacosWatcherSubscription::stop()`, and the sleeping `cbx-macos-pasteboard-watcher` thread.
#[cfg(any(target_os = "macos", test))]
struct WatcherWakeup {
    state: Mutex<WatcherWakeState>,
    cvar: Condvar,
}

#[cfg(any(target_os = "macos", test))]
impl WatcherWakeup {
    fn new() -> Self {
        Self {
            state: Mutex::new(WatcherWakeState {
                pending_change: None,
                stopped: false,
            }),
            cvar: Condvar::new(),
        }
    }

    fn notify_change(&self, count: u64) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.stopped {
            return;
        }
        guard.pending_change = Some(count);
        self.cvar.notify_one();
    }

    fn stop(&self) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.stopped = true;
        self.cvar.notify_all();
    }

    fn is_stopped(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .stopped
    }

    fn wait_for_change(&self, timeout: Option<Duration>) -> WatcherWakeOutcome {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let deadline = timeout.map(|dur| Instant::now() + dur);
        loop {
            if guard.stopped {
                return WatcherWakeOutcome::Stopped;
            }
            if let Some(count) = guard.pending_change.take() {
                return WatcherWakeOutcome::Changed(count);
            }
            match deadline {
                None => {
                    guard = self
                        .cvar
                        .wait(guard)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                }
                Some(end) => {
                    let Some(rem) = end.checked_duration_since(Instant::now()) else {
                        return WatcherWakeOutcome::Timeout;
                    };
                    let (next_guard, wait_res) = self
                        .cvar
                        .wait_timeout(guard, rem)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard = next_guard;
                    if wait_res.timed_out() && !guard.stopped && guard.pending_change.is_none() {
                        return WatcherWakeOutcome::Timeout;
                    }
                }
            }
        }
    }

    fn wait_coalesce(&self, ms: u64) -> bool {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let deadline = Instant::now() + Duration::from_millis(ms);
        while !guard.stopped {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return true;
            };
            let (next_guard, wait_res) = self
                .cvar
                .wait_timeout(guard, rem)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard = next_guard;
            if wait_res.timed_out() {
                return !guard.stopped;
            }
        }
        false
    }
}

#[cfg(target_os = "macos")]
struct MacosWatcherSubscription {
    wakeup: Arc<WatcherWakeup>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

#[cfg(target_os = "macos")]
impl ClipboardWatchSubscription for MacosWatcherSubscription {
    fn stop(&mut self) {
        self.wakeup.stop();
        if let Ok(mut slot) = self.worker.lock()
            && let Some(handle) = slot.take()
            && handle.thread().id() != thread::current().id()
        {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for MacosWatcherSubscription {
    fn drop(&mut self) {
        self.stop();
    }
}

impl ClipboardBackend for MacosClipboardBackend {
    #[cfg(target_os = "macos")]
    fn write_owned_confidential_text(
        &self,
        text: &str,
        expected: Option<u64>,
        suppressor: &SelfWriteSuppressor,
    ) -> Result<cbx_platform_shared::ClipboardWriteReceipt, PlatformError> {
        if expected.is_some() {
            return Err(PlatformError::unsupported(
                "macOS cannot conditionally replace credentials",
            ));
        }
        appkit::write_owned_confidential_text(text, suppressor)
    }

    #[cfg(target_os = "macos")]
    fn finish_confidential_write(
        &self,
        receipt: cbx_platform_shared::ClipboardWriteReceipt,
        restore: Option<&ClipboardWriteBatch>,
        suppressor: &SelfWriteSuppressor,
    ) -> Result<bool, PlatformError> {
        if restore.is_some() {
            return Err(PlatformError::unsupported(
                "macOS cannot conditionally restore credentials",
            ));
        }
        appkit::clear_owned_confidential_text(receipt, suppressor)
    }

    fn sequence_number(&self) -> Option<u64> {
        #[cfg(target_os = "macos")]
        {
            appkit::general_pasteboard_change_count()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    fn has_confidential_marker(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            let owned = appkit::read_general_pasteboard_types();
            let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
            has_any_confidential_pasteboard_type(&refs)
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    fn has_deferred_word_link_object(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            let owned = appkit::read_general_pasteboard_types();
            let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
            has_deferred_word_link_object_types(&refs)
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    fn native_png_format_name(&self) -> &'static str {
        MACOS_NATIVE_PNG_UTI
    }

    fn read_snapshot(&self) -> Result<Option<ClipboardPayload>, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            match probe_macos_pasteboard(None, false, false, None, None) {
                NativeClipboardProbe::Ready {
                    outcome: ClipboardReadOutcome::Captured(payload, _),
                    ..
                } => Ok(Some(payload)),
                NativeClipboardProbe::Ready { .. } | NativeClipboardProbe::ConfidentialBlocked => {
                    Ok(None)
                }
                NativeClipboardProbe::Busy(err) => Err(PlatformError::clipboard(err)),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(PlatformError::unsupported(
                "macOS pasteboard backend is unavailable on non-macOS targets".to_owned(),
            ))
        }
    }

    fn read_batch_snapshot(&self) -> Result<Option<ClipboardWriteBatch>, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            match probe_macos_pasteboard(None, false, true, None, None) {
                NativeClipboardProbe::Ready {
                    formats,
                    native_formats,
                    os_confidential,
                    outcome: ClipboardReadOutcome::Captured(payload, _),
                } => {
                    let mut batch =
                        ClipboardWriteBatch::with_native_formats(payload, native_formats);
                    let is_confidential = os_confidential
                        || formats
                            .iter()
                            .any(|fmt| is_macos_confidential_pasteboard_type(fmt));
                    if is_confidential {
                        batch.sensitivity = cbx_domain::ClipboardSensitivity::Confidential;
                    }
                    Ok(Some(batch))
                }
                NativeClipboardProbe::Ready { .. } | NativeClipboardProbe::ConfidentialBlocked => {
                    Ok(None)
                }
                NativeClipboardProbe::Busy(err) => Err(PlatformError::clipboard(err)),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(PlatformError::unsupported(
                "macOS pasteboard backend is unavailable on non-macOS targets".to_owned(),
            ))
        }
    }

    fn write_payload(
        &self,
        payload: &ClipboardPayload,
        suppressor: &SelfWriteSuppressor,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            execute_suppressed_write(self, payload, suppressor, || {
                appkit::write_pasteboard_payload(payload)
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (payload, suppressor);
            Err(PlatformError::unsupported(
                "macOS pasteboard backend is unavailable on non-macOS targets".to_owned(),
            ))
        }
    }

    fn write_batch(
        &self,
        batch: &ClipboardWriteBatch,
        suppressor: &SelfWriteSuppressor,
    ) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            execute_suppressed_write_batch(self, batch, suppressor, || {
                appkit::write_pasteboard_batch(batch)
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (batch, suppressor);
            Err(PlatformError::unsupported(
                "macOS pasteboard backend is unavailable on non-macOS targets".to_owned(),
            ))
        }
    }

    fn clear(&self, suppressor: &SelfWriteSuppressor) -> Result<(), PlatformError> {
        #[cfg(target_os = "macos")]
        {
            execute_suppressed_clear(self, suppressor, appkit::clear_general_pasteboard)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = suppressor;
            Err(PlatformError::unsupported(
                "macOS pasteboard backend is unavailable on non-macOS targets".to_owned(),
            ))
        }
    }

    fn start_watcher(
        &self,
        gate: CaptureGate,
        suppressor: SelfWriteSuppressor,
        foreground_probe: ForegroundWindowProbe,
        on_event: ClipboardEventHandler,
    ) -> Result<Box<dyn ClipboardWatchSubscription>, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            let processor = NativeChangeProcessor::new(
                Arc::new(*self),
                gate,
                suppressor,
                foreground_probe,
                on_event,
            );
            let wakeup = Arc::new(WatcherWakeup::new());
            let worker_wakeup = Arc::clone(&wakeup);
            let handle = thread::Builder::new()
                .name("cbx-macos-pasteboard-watcher".to_owned())
                .spawn(move || {
                    let initial_count = appkit::general_pasteboard_change_count();
                    let mut tracker =
                        ClipboardSequenceTracker::new(initial_count, MACOS_CAPTURE_ATTEMPTS);
                    let mut main_timer: Option<appkit::MacosPasteboardChangeTimer> = None;
                    let mut pending_retry_seq: Option<u64> = None;

                    loop {
                        if main_timer.is_none() && appkit::is_appkit_main_runloop_active() {
                            let timer_wakeup = Arc::clone(&worker_wakeup);
                            main_timer = install_change_timer(&tracker, |baseline| {
                                appkit::MacosPasteboardChangeTimer::start(baseline, move |count| {
                                    timer_wakeup.notify_change(count)
                                })
                            });
                        }

                        let candidate = if main_timer.is_some() {
                            let timeout = pending_retry_seq
                                .map(|_| Duration::from_millis(MACOS_CHANGE_POLL_MS));
                            match worker_wakeup.wait_for_change(timeout) {
                                WatcherWakeOutcome::Stopped => break,
                                WatcherWakeOutcome::Changed(count) => Some(count),
                                WatcherWakeOutcome::Timeout => pending_retry_seq,
                            }
                        } else {
                            match worker_wakeup
                                .wait_for_change(Some(Duration::from_millis(MACOS_CHANGE_POLL_MS)))
                            {
                                WatcherWakeOutcome::Stopped => break,
                                WatcherWakeOutcome::Changed(count) => Some(count),
                                WatcherWakeOutcome::Timeout => {
                                    appkit::general_pasteboard_change_count()
                                }
                            }
                        };

                        if tracker.should_process(candidate) {
                            if !worker_wakeup.wait_coalesce(MACOS_COALESCE_MS) {
                                break;
                            }
                            let observed = appkit::general_pasteboard_change_count().or(candidate);
                            if worker_wakeup.is_stopped() {
                                break;
                            }
                            pending_retry_seq = capture_pasteboard_change(
                                &mut tracker,
                                observed,
                                || {
                                    processor.process_change_tracked(
                                        MACOS_COALESCE_MS,
                                        |check_conf, app_name, app_id, revision| {
                                            probe_macos_pasteboard(
                                                Some(revision),
                                                check_conf,
                                                true,
                                                app_name,
                                                app_id,
                                            )
                                        },
                                    )
                                },
                                appkit::general_pasteboard_change_count,
                            );
                        } else {
                            pending_retry_seq = None;
                        }
                    }
                    drop(main_timer);
                })
                .map_err(|err| {
                    PlatformError::clipboard(format!(
                        "spawn macOS pasteboard watcher failed: {err}"
                    ))
                })?;

            Ok(Box::new(MacosWatcherSubscription {
                wakeup,
                worker: Mutex::new(Some(handle)),
            }))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (gate, suppressor, foreground_probe, on_event);
            Err(PlatformError::unsupported(
                "macOS pasteboard watcher is unavailable on non-macOS targets".to_owned(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use cbx_platform_shared::MACOS_CONFIDENTIAL_PASTEBOARD_TYPES;

    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn confidential_code_on_private_board_only_clears_the_owned_revision()
    -> Result<(), PlatformError> {
        let backend = MacosClipboardBackend::new();
        let guard = SelfWriteSuppressor::new();
        let first = backend.write_owned_confidential_text("123456", None, &guard)?;
        appkit::check_private_board(Some(("123456", true)))?;
        assert!(guard.should_ignore_sequence(Some(first.sequence)));
        assert!(
            backend
                .write_owned_confidential_text("111111", Some(first.sequence), &guard)
                .is_err()
        );
        let second = backend.write_owned_confidential_text("12345678", None, &guard)?;
        assert_ne!(first, second);
        assert!(!backend.finish_confidential_write(first, None, &guard)?);
        assert!(!backend.finish_confidential_write(
            cbx_platform_shared::ClipboardWriteReceipt {
                owner: first.owner,
                ..second
            },
            None,
            &guard,
        )?);
        appkit::check_private_board(Some(("12345678", true)))?;
        appkit::replace_private_board()?;
        assert!(!backend.finish_confidential_write(second, None, &guard)?);
        appkit::check_private_board(Some(("later", false)))?;
        let second = backend.write_owned_confidential_text("12345678", None, &guard)?;
        assert!(backend.finish_confidential_write(second, None, &guard)?);
        assert!(!backend.finish_confidential_write(second, None, &guard)?);
        appkit::check_private_board(None)?;
        Ok(())
    }

    #[test]
    fn watcher_deadline_is_interrupted_by_shutdown() {
        let wakeup = Arc::new(WatcherWakeup::new());
        assert!(wakeup.wait_coalesce(0));
        assert_eq!(
            wakeup.wait_for_change(Some(Duration::from_millis(1))),
            WatcherWakeOutcome::Timeout
        );

        // Blocking wait receives pasteboard count updates without polling.
        let waiter = Arc::clone(&wakeup);
        let change_worker = std::thread::spawn(move || waiter.wait_for_change(None));
        wakeup.notify_change(42);
        assert_eq!(
            change_worker.join().ok(),
            Some(WatcherWakeOutcome::Changed(42))
        );

        // Shutdown wakes both blocking wait and coalesce wait immediately.
        assert!(!wakeup.is_stopped());
        let stop_waiter = Arc::clone(&wakeup);
        let stop_worker = std::thread::spawn(move || stop_waiter.wait_for_change(None));
        wakeup.stop();
        assert!(wakeup.is_stopped());
        assert_eq!(stop_worker.join().ok(), Some(WatcherWakeOutcome::Stopped));
        assert!(!wakeup.wait_coalesce(2_000));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn timer_install_preserves_unsettled_changes_and_filters_once() {
        use crate::ffi::objc_abi::{PASTEBOARD_COUNT_UNSET, step_pasteboard_poll_cadence};
        use ClipboardCaptureOutcome::{Captured, RetryableFailure, SkippedByPolicy};
        let initial = Some(100);
        let mut tracker = ClipboardSequenceTracker::new(initial, MACOS_CAPTURE_ATTEMPTS);
        let mut accepted = Vec::new();
        for (seq, outcome) in [
            (101, Captured),
            (102, SkippedByPolicy),
            (103, SkippedByPolicy),
            (104, Captured),
        ] {
            // One failed installation and a polling read during the transition.
            assert!(install_change_timer(&tracker, |_| None::<u64>).is_none());
            if seq == 104 {
                tracker.record_outcome(Some(seq), Some(seq), RetryableFailure);
            }
            let installed = install_change_timer(&tracker, |baseline| baseline);
            let first = step_pasteboard_poll_cadence(
                installed.unwrap_or(PASTEBOARD_COUNT_UNSET),
                seq,
                100,
                0,
                false,
            );
            assert!(first.changed, "missed sequence {seq}");
            let mut reads = 0;
            for _ in 0..2 {
                capture_pasteboard_change(
                    &mut tracker,
                    Some(seq),
                    || {
                        reads += 1;
                        if outcome == Captured {
                            accepted.push(seq);
                        }
                        (outcome, Some(seq))
                    },
                    || Some(seq),
                );
            }
            assert_eq!(reads, 1);
            assert_eq!(tracker.settled_seq(), Some(seq));
            assert_eq!(
                install_change_timer(&tracker, |baseline| baseline),
                Some(seq)
            );
        }
        assert_eq!(accepted, [101, 104]);
    }

    #[test]
    fn pasteboard_capture_retries_busy_counts_and_preserves_newer_counts() {
        use ClipboardCaptureOutcome::{Captured, RetryableFailure, SkippedByPolicy};
        let mut tracker = ClipboardSequenceTracker::new(Some(10), MACOS_CAPTURE_ATTEMPTS);
        for _ in 1..MACOS_CAPTURE_ATTEMPTS {
            capture_pasteboard_change(
                &mut tracker,
                Some(11),
                || (RetryableFailure, Some(11)),
                || Some(11),
            );
            assert!(tracker.should_process(Some(11)));
        }
        capture_pasteboard_change(
            &mut tracker,
            Some(11),
            || (RetryableFailure, Some(11)),
            || Some(11),
        );
        assert!(!tracker.should_process(Some(11)));
        capture_pasteboard_change(
            &mut tracker,
            Some(12),
            || (RetryableFailure, Some(12)),
            || Some(13),
        );
        assert!(tracker.should_process(Some(13)));
        capture_pasteboard_change(
            &mut tracker,
            Some(13),
            || (SkippedByPolicy, Some(13)),
            || Some(14),
        );
        assert!(!tracker.should_process(Some(13)));
        assert!(tracker.should_process(Some(14)));
        capture_pasteboard_change(&mut tracker, Some(14), || (Captured, Some(14)), || Some(15));
        assert!(!tracker.should_process(Some(14)));
        assert!(tracker.should_process(Some(15)));
    }

    #[test]
    fn macos_capture_with_timed_out_entry_seq_settles_verified_count_and_avoids_duplicate_dispatch()
    {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use cbx_domain::ActiveWindowInfo;
        use cbx_platform_shared::{
            ClipboardReadOutcome, NativeChangeProcessor, NativeClipboardProbe,
        };

        struct TimeoutSeqBackend;
        impl ClipboardBackend for TimeoutSeqBackend {
            fn sequence_number(&self) -> Option<u64> {
                None
            }
            fn has_confidential_marker(&self) -> bool {
                false
            }
            fn has_deferred_word_link_object(&self) -> bool {
                false
            }
            fn native_png_format_name(&self) -> &'static str {
                "public.png"
            }
            fn read_snapshot(&self) -> Result<Option<ClipboardPayload>, PlatformError> {
                Ok(None)
            }
            fn read_batch_snapshot(&self) -> Result<Option<ClipboardWriteBatch>, PlatformError> {
                Ok(None)
            }
            fn write_payload(
                &self,
                _payload: &ClipboardPayload,
                _suppressor: &SelfWriteSuppressor,
            ) -> Result<(), PlatformError> {
                Ok(())
            }
            fn clear(&self, _suppressor: &SelfWriteSuppressor) -> Result<(), PlatformError> {
                Ok(())
            }
            fn start_watcher(
                &self,
                _gate: CaptureGate,
                _suppressor: SelfWriteSuppressor,
                _foreground_probe: ForegroundWindowProbe,
                _on_event: ClipboardEventHandler,
            ) -> Result<Box<dyn ClipboardWatchSubscription>, PlatformError> {
                Err(PlatformError::unsupported("not used".to_owned()))
            }
        }

        let delivered = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&delivered);
        let processor = NativeChangeProcessor::new(
            Arc::new(TimeoutSeqBackend),
            CaptureGate::from_config(&cbx_domain::AppConfig::default()),
            SelfWriteSuppressor::new(),
            Arc::new(ActiveWindowInfo::default),
            Box::new(move |_| {
                sink.fetch_add(1, Ordering::Relaxed);
            }),
        );
        let mut tracker = ClipboardSequenceTracker::new(Some(100), MACOS_CAPTURE_ATTEMPTS);

        // External watcher saw 101, internal sequence_number() timed out (None), while atomic read
        // verified changeCount == 101. Calling the revision helper settles 101 with zero dupes.
        let retry_101 = capture_pasteboard_change(
            &mut tracker,
            Some(101),
            || {
                processor.process_change_tracked(0, |_, _, _, revision| {
                    if let Err(reason) = settle_macos_read_revision(revision, Some(101)) {
                        return NativeClipboardProbe::Busy(reason.to_owned());
                    }
                    let payload = ClipboardPayload::Text {
                        plain: "copied-101".to_owned(),
                    };
                    let hash = cbx_platform_shared::payload_hash(&payload);
                    NativeClipboardProbe::Ready {
                        formats: vec!["public.utf8-plain-text".to_owned()],
                        native_formats: Vec::new(),
                        os_confidential: false,
                        outcome: ClipboardReadOutcome::Captured(payload, hash),
                    }
                })
            },
            || None,
        );
        assert_eq!(delivered.load(Ordering::Relaxed), 1);
        assert_eq!(tracker.settled_seq(), Some(101));
        assert_eq!(retry_101, None);
        assert!(!tracker.should_process(Some(101)));
        assert!(tracker.should_process(Some(102)));

        // If the atomic read cannot verify changeCount (None), it must retry before dispatching
        // and must NEVER settle on the outer candidate (102).
        let mut missing_tracker = ClipboardSequenceTracker::new(Some(101), MACOS_CAPTURE_ATTEMPTS);
        let missing_delivered = Arc::new(AtomicUsize::new(0));
        let missing_sink = Arc::clone(&missing_delivered);
        let missing_processor = NativeChangeProcessor::new(
            Arc::new(TimeoutSeqBackend),
            CaptureGate::from_config(&cbx_domain::AppConfig::default()),
            SelfWriteSuppressor::new(),
            Arc::new(ActiveWindowInfo::default),
            Box::new(move |_| {
                missing_sink.fetch_add(1, Ordering::Relaxed);
            }),
        );
        let retry_missing = capture_pasteboard_change(
            &mut missing_tracker,
            Some(102),
            || {
                missing_processor.process_change_tracked(0, |_, _, _, revision| {
                    if let Err(reason) = settle_macos_read_revision(revision, None) {
                        return NativeClipboardProbe::Busy(reason.to_owned());
                    }
                    let payload = ClipboardPayload::Text {
                        plain: "unknown-seq".to_owned(),
                    };
                    let hash = cbx_platform_shared::payload_hash(&payload);
                    NativeClipboardProbe::Ready {
                        formats: vec!["public.utf8-plain-text".to_owned()],
                        native_formats: Vec::new(),
                        os_confidential: false,
                        outcome: ClipboardReadOutcome::Captured(payload, hash),
                    }
                })
            },
            || None,
        );
        assert_eq!(missing_delivered.load(Ordering::Relaxed), 0);
        assert_eq!(missing_tracker.settled_seq(), Some(101));
        assert!(missing_tracker.should_process(Some(102)));
        assert_eq!(retry_missing, Some(102));

        // If outer observed was 101, internal seq timed out, and atomic read verified 102,
        // settle on 102 and clear pending_retry_seq so stale 101 never re-triggers 102.
        let mut adv_tracker = ClipboardSequenceTracker::new(Some(100), MACOS_CAPTURE_ATTEMPTS);
        let adv_delivered = Arc::new(AtomicUsize::new(0));
        let adv_sink = Arc::clone(&adv_delivered);
        let adv_processor = NativeChangeProcessor::new(
            Arc::new(TimeoutSeqBackend),
            CaptureGate::from_config(&cbx_domain::AppConfig::default()),
            SelfWriteSuppressor::new(),
            Arc::new(ActiveWindowInfo::default),
            Box::new(move |_| {
                adv_sink.fetch_add(1, Ordering::Relaxed);
            }),
        );
        let retry_adv = capture_pasteboard_change(
            &mut adv_tracker,
            Some(101),
            || {
                adv_processor.process_change_tracked(0, |_, _, _, revision| {
                    if let Err(reason) = settle_macos_read_revision(revision, Some(102)) {
                        return NativeClipboardProbe::Busy(reason.to_owned());
                    }
                    let payload = ClipboardPayload::Text {
                        plain: "copied-102".to_owned(),
                    };
                    let hash = cbx_platform_shared::payload_hash(&payload);
                    NativeClipboardProbe::Ready {
                        formats: vec!["public.utf8-plain-text".to_owned()],
                        native_formats: Vec::new(),
                        os_confidential: false,
                        outcome: ClipboardReadOutcome::Captured(payload, hash),
                    }
                })
            },
            || Some(102),
        );
        assert_eq!(adv_delivered.load(Ordering::Relaxed), 1);
        assert_eq!(adv_tracker.settled_seq(), Some(102));
        assert_eq!(retry_adv, None);
        assert!(!adv_tracker.should_process(Some(102)));
        assert!(adv_tracker.should_process(Some(103)));
    }

    #[test]
    fn deferred_word_link_object_detection_requires_both_microsoft_types() {
        assert!(!has_deferred_word_link_object_types(&[]));
        assert!(!has_deferred_word_link_object_types(&[
            "public.utf8-plain-text",
            "public.rtf",
            "public.png",
        ]));
        assert!(!has_deferred_word_link_object_types(&[
            MICROSOFT_WORD_LINK_SOURCE_TYPE,
            "public.utf8-plain-text",
        ]));
        assert!(!has_deferred_word_link_object_types(&[
            MICROSOFT_WORD_OBJECT_LINK_TYPE,
            "com.adobe.pdf",
        ]));
        assert!(has_deferred_word_link_object_types(&[
            "public.utf8-plain-text",
            MICROSOFT_WORD_LINK_SOURCE_TYPE,
            "com.adobe.pdf",
            MICROSOFT_WORD_OBJECT_LINK_TYPE,
        ]));
        assert!(has_deferred_word_link_object_types(&[
            " com.microsoft.ObjectLink ",
            "com.microsoft.Link-Source",
        ]));
    }

    #[test]
    fn confidential_pasteboard_uti_table_and_native_png_format_match_macos_contract() {
        for uti in MACOS_CONFIDENTIAL_PASTEBOARD_TYPES {
            assert!(has_any_confidential_pasteboard_type(&[
                "public.utf8-plain-text",
                uti,
            ]));
        }
        assert!(!has_any_confidential_pasteboard_type(&[
            "public.utf8-plain-text",
            "public.html",
            "public.png",
        ]));

        let backend = MacosClipboardBackend::new();
        assert_eq!(backend.native_png_format_name(), "public.png");
    }

    #[test]
    fn counterexample_macos_read_plan_blocks_confidential_before_any_payload_fetch() {
        use cbx_platform_shared::plan_macos_pasteboard_read;

        for &uti in MACOS_CONFIDENTIAL_PASTEBOARD_TYPES {
            let formats = vec![
                "public.utf8-plain-text".to_owned(),
                "public.html".to_owned(),
                "public.tiff".to_owned(),
                uti.to_owned(),
            ];
            let blocked = plan_macos_pasteboard_read(&formats, true, true);
            assert!(blocked.os_confidential);
            assert!(blocked.block_confidential);
            assert!(!blocked.read_files);
            assert!(!blocked.read_plain_text);
            assert!(!blocked.read_html);
            assert!(!blocked.read_rtf);
            assert!(!blocked.read_png);
            assert!(!blocked.allow_tiff_fallback);
            assert!(!blocked.collect_native_raw);

            // When confidential filtering is disabled (`check_confidential == false`), normal
            // reads proceed while still reporting `os_confidential == true`.
            let allowed = plan_macos_pasteboard_read(&formats, false, true);
            assert!(allowed.os_confidential);
            assert!(!allowed.block_confidential);
            assert!(allowed.read_plain_text);
            assert!(allowed.read_html);
            assert!(allowed.allow_tiff_fallback);
            assert!(allowed.collect_native_raw);
        }
    }

    #[test]
    fn counterexample_macos_read_plan_skips_word_deferred_tiff_and_preserves_photoshop_pure_image()
    {
        use cbx_platform_shared::plan_macos_pasteboard_read;

        // Microsoft Word deferred link object must disable eager `public.tiff` materialization
        // before calling AppKit `dataForType:`.
        let word_formats = vec![
            "public.utf8-plain-text".to_owned(),
            "public.rtf".to_owned(),
            "public.tiff".to_owned(),
            "NeXT TIFF v4.0 pasteboard type".to_owned(),
            MICROSOFT_WORD_LINK_SOURCE_TYPE.to_owned(),
            MICROSOFT_WORD_OBJECT_LINK_TYPE.to_owned(),
        ];
        let word_plan = plan_macos_pasteboard_read(&word_formats, true, true);
        assert!(word_plan.deferred_word_link_object);
        assert!(word_plan.read_plain_text);
        assert!(word_plan.read_rtf);
        assert!(!word_plan.allow_tiff_fallback);
        assert!(
            !word_plan.collect_native_raw,
            "deferred Word link object must also suppress raw custom UTI materialization"
        );

        // Legacy `NeXT TIFF v4.0 pasteboard type` and `com.apple.pict` must be forbidden from
        // `collect_native_raw` so they cannot bypass `allow_tiff_fallback == false`.
        for legacy in [
            "NeXT TIFF v4.0 pasteboard type",
            "com.apple.pict",
            "Apple PICT pasteboard type",
            "com.microsoft.Embed-Source",
            "com.microsoft.Owner-Link",
            "com.microsoft.Link-Source-Descriptor",
            "com.microsoft.Object-Descriptor",
        ] {
            assert!(
                cbx_platform_shared::is_forbidden_native_raw_format(legacy),
                "legacy/deferred macOS pasteboard format `{legacy}` must be excluded from raw native capture"
            );
        }

        // Heavy design app with text skips fallback TIFF; pure design-app image selection without
        // text preserves TIFF capture (including legacy `NeXT TIFF v4.0 pasteboard type`).
        let ps_with_text = vec![
            "Adobe Photoshop Image".to_owned(),
            "public.utf8-plain-text".to_owned(),
            "public.tiff".to_owned(),
            "NeXT TIFF v4.0 pasteboard type".to_owned(),
        ];
        assert!(!plan_macos_pasteboard_read(&ps_with_text, true, false).allow_tiff_fallback);

        let ps_pure_image = vec![
            "Adobe Photoshop Image".to_owned(),
            "NeXT TIFF v4.0 pasteboard type".to_owned(),
        ];
        assert!(plan_macos_pasteboard_read(&ps_pure_image, true, false).allow_tiff_fallback);
    }

    #[test]
    fn counterexample_macos_change_count_torn_and_richtext_write_failure_are_detected() {
        use cbx_platform_shared::{
            is_pasteboard_change_count_torn, validate_macos_richtext_write_outcome,
        };

        assert!(!is_pasteboard_change_count_torn(Some(42), Some(42)));
        assert!(is_pasteboard_change_count_torn(Some(42), Some(43)));
        assert!(!is_pasteboard_change_count_torn(None, Some(43)));
        assert!(!is_pasteboard_change_count_torn(Some(42), None));

        assert!(validate_macos_richtext_write_outcome(false, false, false).is_err());
        assert!(validate_macos_richtext_write_outcome(true, false, false).is_ok());
        assert!(validate_macos_richtext_write_outcome(false, true, false).is_ok());
        assert!(validate_macos_richtext_write_outcome(false, false, true).is_ok());
    }

    #[test]
    fn property_macos_read_plan_enforces_confidential_and_word_tiff_invariants() {
        use cbx_platform_shared::plan_macos_pasteboard_read;

        const UTIS: &[&str] = &[
            "public.file-url",
            "public.utf8-plain-text",
            "public.html",
            "public.rtf",
            "public.png",
            "public.tiff",
            MICROSOFT_WORD_LINK_SOURCE_TYPE,
            MICROSOFT_WORD_OBJECT_LINK_TYPE,
            "org.nspasteboard.ConcealedType",
            "Adobe Photoshop Image",
        ];

        for mask in 0u16..(1u16 << UTIS.len()) {
            let formats: Vec<String> = UTIS
                .iter()
                .enumerate()
                .filter(|&(i, _)| (mask & (1u16 << i)) != 0)
                .map(|(_, &uti)| uti.to_owned())
                .collect();
            for check_conf in [false, true] {
                let plan = plan_macos_pasteboard_read(&formats, check_conf, true);
                if check_conf && plan.os_confidential {
                    assert!(plan.block_confidential);
                    assert!(
                        !plan.read_files
                            && !plan.read_plain_text
                            && !plan.read_html
                            && !plan.read_rtf
                            && !plan.read_png
                            && !plan.allow_tiff_fallback
                            && !plan.collect_native_raw
                    );
                }
                if plan.deferred_word_link_object {
                    assert!(
                        !plan.allow_tiff_fallback,
                        "deferred Word link object must never allow eager TIFF fallback for mask={mask:#012b}"
                    );
                    assert!(
                        !plan.collect_native_raw,
                        "deferred Word link object must never collect raw custom UTIs for mask={mask:#012b}"
                    );
                }
            }
        }
    }
}
