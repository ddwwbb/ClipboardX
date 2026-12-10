//! Background worker threads for clipboard event capture, subprocess-isolated OCR, periodic zero-telemetry update checks,
//! and single-instance wakeup / OTP / retention / dual-channel image staging maintenance.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use cbx_engine::{
    ClipboardCoalescer, CoalesceDecision, CoreEngineActor, DEFAULT_IMAGE_STAGING_MAX_BYTES,
    DEFAULT_IMAGE_STAGING_MAX_FILES, DEFAULT_IMAGE_STAGING_MIN_AGE_SECS, ImagePasteStaging,
};
use cbx_model::UpdateClient;
use cbx_model::{
    AppConfig, ClipItemId, ClipKind, ClipboardPayload, SingleInstanceWakeup, SoundCue,
    UpdateChannel,
};
use cbx_ocr::{ChildCommandConfigurator, resolve_active_provider_with_configurator};
use cbx_platform::{
    CaptureGate, ClipboardWatchSubscription, PlatformBundle, clear_stale_single_instance_wakeup,
    load_image_file_as_png_bytes, poll_single_instance_wakeup, single_image_file_path_from_payload,
};
use cbx_shell_fsm::SequentialPasteQueue;
use cbx_updater::GitHubUpdateClient;

use super::config_persister::should_skip_captured_payload;
use super::{UiEvent, UiWakeupSlot, UpdateStatus, trigger_ui_wakeup};

const NATIVE_OCR_WORKER_TIMEOUT: Duration = Duration::from_secs(30);
const UPDATE_CHECK_STARTUP_DELAY: Duration = Duration::from_secs(15);
const UPDATE_CHECK_RETRY_DELAY: Duration = Duration::from_secs(180);
const UPDATE_CHECK_PERIODIC_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

pub(super) struct ClipboardWatcherDeps {
    pub(super) platform: Arc<PlatformBundle>,
    pub(super) gate: CaptureGate,
    pub(super) engine: CoreEngineActor,
    pub(super) config: Arc<Mutex<AppConfig>>,
    pub(super) paused: Arc<AtomicBool>,
    pub(super) ocr_tx: Sender<OcrRequest>,
    pub(super) ocr_queue: Arc<Mutex<OcrQueue>>,
    pub(super) paste_queue: Arc<Mutex<SequentialPasteQueue>>,
    pub(super) ui_tx: Sender<UiEvent>,
    pub(super) ui_wakeup: UiWakeupSlot,
}

/// Starts the background OS clipboard watcher with duplicate-burst coalescing, sensitive/regex
/// skip evaluation, continuous paste-queue recording, automatic image OCR queueing, and post-image
/// working-set trimming.
pub(super) fn start_background_clipboard_watcher(
    deps: ClipboardWatcherDeps,
) -> Option<Box<dyn ClipboardWatchSubscription>> {
    let ClipboardWatcherDeps {
        platform,
        gate,
        engine,
        config,
        paused,
        ocr_tx,
        ocr_queue,
        paste_queue,
        ui_tx,
        ui_wakeup,
    } = deps;
    let platform_for_watch = Arc::clone(&platform);
    let coalescer = Arc::new(Mutex::new(ClipboardCoalescer::default()));

    match platform.start_clipboard_watcher(
        gate,
        Box::new(move |event| {
            if paused.load(Ordering::Acquire) {
                return;
            }
            let fingerprint = payload_coalesce_fingerprint(&event.payload);
            if let Ok(mut guard) = coalescer.lock()
                && matches!(
                    guard.evaluate(
                        &fingerprint,
                        event.source_app_name.as_deref(),
                        event.captured_at_ms
                    ),
                    CoalesceDecision::DropDuplicate
                )
            {
                return;
            }
            let cfg_snap = config
                .lock()
                .map(|c| c.clone())
                .unwrap_or_else(|_| AppConfig::default());
            if should_skip_captured_payload(&event.payload, &cfg_snap) {
                return;
            }
            let is_image_event = event.payload.kind() == ClipKind::Image;
            match engine.ingest_event(event) {
                Ok(Some(id)) => {
                    if cfg_snap.sound_on_copy {
                        platform_for_watch
                            .system
                            .play_sound_cue(SoundCue::CopyCaptured);
                    }
                    let auto_enqueued = paste_queue
                        .lock()
                        .map(|mut q| q.on_captured_clip(id))
                        .unwrap_or(false);
                    if auto_enqueued {
                        let _ = ui_tx.send(UiEvent::HistoryUpdated);
                        trigger_ui_wakeup(&ui_wakeup);
                    }
                    if is_image_event && cfg_snap.ocr_enabled && cfg_snap.auto_ocr_native {
                        enqueue_ocr_request(id, &config, &ocr_queue, &ocr_tx);
                    }
                    if is_image_event {
                        platform_for_watch.system.trim_process_working_set();
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "clipboard event ingestion failed");
                }
            }
        }),
    ) {
        Ok(handle) => Some(handle),
        Err(err) => {
            tracing::warn!(error = %err, "clipboard watcher initialization failed");
            None
        }
    }
}

/// Fast, zero-dependency 64-bit FNV-1a payload fingerprint for `ClipboardCoalescer` debouncing.
fn payload_coalesce_fingerprint(payload: &ClipboardPayload) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    match payload {
        ClipboardPayload::Text { plain } => {
            mix(b"T:");
            mix(plain.as_bytes());
            format!("t:{}:{hash:016x}", plain.len())
        }
        ClipboardPayload::RichText { plain, html, rtf } => {
            mix(b"R:");
            mix(plain.as_bytes());
            if let Some(h) = html {
                mix(h.as_bytes());
            }
            if let Some(r) = rtf {
                mix(r.as_bytes());
            }
            format!("r:{}:{hash:016x}", plain.len())
        }
        ClipboardPayload::Image {
            png_bytes,
            width,
            height,
        } => {
            mix(b"I:");
            mix(&width.to_le_bytes());
            mix(&height.to_le_bytes());
            mix(png_bytes);
            format!("i:{width}x{height}:{}:{hash:016x}", png_bytes.len())
        }
        ClipboardPayload::Files { paths } => {
            mix(b"F:");
            for p in paths {
                mix(p.as_bytes());
                mix(b"\0");
            }
            format!("f:{}:{hash:016x}", paths.len())
        }
    }
}

fn next_periodic_update_delay(is_first_attempt: bool, failed: bool) -> Duration {
    if is_first_attempt && failed {
        UPDATE_CHECK_RETRY_DELAY
    } else {
        UPDATE_CHECK_PERIODIC_INTERVAL
    }
}

pub(super) fn spawn_periodic_update_check(
    platform: Arc<PlatformBundle>,
    config: Arc<Mutex<AppConfig>>,
    status_arc: Arc<Mutex<UpdateStatus>>,
    ui_tx: Sender<UiEvent>,
    ui_wakeup: UiWakeupSlot,
) {
    thread::Builder::new()
        .name("clipboardx-periodic-update".to_owned())
        .spawn(move || {
            let mut next_sleep = UPDATE_CHECK_STARTUP_DELAY;
            let mut is_first_attempt = true;

            loop {
                thread::sleep(next_sleep);

                let (enabled, channel, ignored_version) = config
                    .lock()
                    .map(|c| {
                        (
                            c.background_auto_update,
                            c.update_channel,
                            c.ignored_update_version.clone(),
                        )
                    })
                    .unwrap_or((false, UpdateChannel::Stable, None));

                let already_actionable = status_arc.lock().is_ok_and(|s| {
                    matches!(
                        *s,
                        UpdateStatus::Checking
                            | UpdateStatus::Available(_)
                            | UpdateStatus::Downloading(_)
                            | UpdateStatus::ReadyToRestart { .. }
                    )
                });

                if !enabled || already_actionable {
                    is_first_attempt = false;
                    next_sleep = UPDATE_CHECK_PERIODIC_INTERVAL;
                    continue;
                }

                let client = GitHubUpdateClient::new(env!("CARGO_PKG_VERSION"));
                let failed = match client.check_latest(channel) {
                    Ok(Some(info)) => {
                        let clean_found = info.version.trim().trim_start_matches(['v', 'V']);
                        let is_ignored = ignored_version.as_deref().is_some_and(|ign| {
                            ign.trim()
                                .trim_start_matches(['v', 'V'])
                                .eq_ignore_ascii_case(clean_found)
                        });
                        if !is_ignored {
                            if let Ok(mut s) = status_arc.lock() {
                                *s = UpdateStatus::Available(info);
                            }
                            let _ = ui_tx.send(UiEvent::UpdateStateChanged);
                            trigger_ui_wakeup(&ui_wakeup);
                        }
                        false
                    }
                    Ok(None) => false,
                    Err(err) => {
                        tracing::debug!(error = %err, "background update check skipped");
                        true
                    }
                };

                platform.system.trim_process_working_set();
                next_sleep = next_periodic_update_delay(is_first_attempt, failed);
                is_first_attempt = false;
            }
        })
        .ok();
}

/// Prunes `data_dir/paste_staging` against the default file-count and total-byte budgets while
/// protecting recently staged `.png` files modified within the minimum protection window.
pub(super) fn prune_paste_staging_dir(data_dir: &Path) -> usize {
    ImagePasteStaging::prune_budget(
        &data_dir.join("paste_staging"),
        DEFAULT_IMAGE_STAGING_MAX_FILES,
        DEFAULT_IMAGE_STAGING_MAX_BYTES,
        DEFAULT_IMAGE_STAGING_MIN_AGE_SECS,
    )
}

pub(super) fn spawn_background_maintenance(
    platform: Arc<PlatformBundle>,
    engine: CoreEngineActor,
    config: Arc<Mutex<AppConfig>>,
    data_dir: PathBuf,
    ui_tx: Sender<UiEvent>,
    ui_wakeup: UiWakeupSlot,
) {
    clear_stale_single_instance_wakeup(&data_dir);
    thread::Builder::new()
        .name("clipboardx-maintenance".to_owned())
        .spawn(move || {
            let mut ticks: u64 = 0;
            loop {
                thread::sleep(Duration::from_millis(280));
                ticks = ticks.wrapping_add(1);
                if let Some(signal) = poll_single_instance_wakeup(&data_dir) {
                    let ev = match signal {
                        SingleInstanceWakeup::Toggle => UiEvent::TogglePanelFromCli,
                        SingleInstanceWakeup::Wake => UiEvent::ActivateExistingInstance,
                    };
                    let _ = ui_tx.send(ev);
                    trigger_ui_wakeup(&ui_wakeup);
                }
                if ticks.is_multiple_of(18) {
                    let otp_ttl = config
                        .lock()
                        .map(|c| c.auto_expire_otp_seconds)
                        .unwrap_or(0);
                    if otp_ttl > 0
                        && let Ok(burned) = engine.purge_expired_otp()
                        && burned > 0
                    {
                        let _ = ui_tx.send(UiEvent::HistoryUpdated);
                        trigger_ui_wakeup(&ui_wakeup);
                    }
                }
                if ticks == 30 || ticks.is_multiple_of(6400) {
                    if let Ok(pruned) = engine.prune_retention()
                        && pruned > 0
                    {
                        let _ = ui_tx.send(UiEvent::HistoryUpdated);
                        trigger_ui_wakeup(&ui_wakeup);
                    }
                    let _ = prune_paste_staging_dir(&data_dir);
                    platform.system.trim_process_working_set();
                }
            }
        })
        .ok();
}

pub(super) struct OcrWorkerDeps {
    pub(super) platform: Arc<PlatformBundle>,
    pub(super) engine: CoreEngineActor,
    pub(super) config: Arc<Mutex<AppConfig>>,
    pub(super) plugins_dir: PathBuf,
    pub(super) ocr_queue: Arc<Mutex<OcrQueue>>,
    pub(super) ui_tx: Sender<UiEvent>,
    pub(super) ui_wakeup: UiWakeupSlot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OcrRequest {
    item_id: ClipItemId,
    generation: u64,
}

#[derive(Default)]
pub(super) struct OcrQueue {
    generation: u64,
    pending: HashSet<ClipItemId>,
}

impl OcrQueue {
    pub(super) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending.clear();
    }

    pub(super) fn contains(&self, item_id: ClipItemId) -> bool {
        self.pending.contains(&item_id)
    }

    fn is_current(&self, request: OcrRequest) -> bool {
        self.generation == request.generation && self.contains(request.item_id)
    }
}

pub(super) fn enqueue_ocr_request(
    item_id: ClipItemId,
    config: &Mutex<AppConfig>,
    queue: &Mutex<OcrQueue>,
    tx: &Sender<OcrRequest>,
) -> bool {
    let Ok(config) = config.lock() else {
        return false;
    };
    if !config.ocr_enabled {
        return false;
    }
    let Ok(mut queue) = queue.lock() else {
        return false;
    };
    if !queue.pending.insert(item_id) {
        return false;
    }
    let request = OcrRequest {
        item_id,
        generation: queue.generation,
    };
    if tx.send(request).is_err() {
        queue.pending.remove(&item_id);
        return false;
    }
    true
}

fn process_ocr_request<Recognize>(
    queue: &Mutex<OcrQueue>,
    request: OcrRequest,
    prepare: impl FnOnce() -> Option<Recognize>,
    store: impl FnOnce(String),
) -> bool
where
    Recognize: FnOnce() -> Option<String>,
{
    let is_current = || queue.lock().is_ok_and(|queue| queue.is_current(request));
    if !is_current() {
        return false;
    }
    let recognized = prepare()
        .filter(|_| is_current())
        .and_then(|recognize| recognize());

    let Ok(mut queue) = queue.lock() else {
        return false;
    };
    if !queue.is_current(request) {
        return false;
    }
    // Serialize result storage with disabling OCR. Image preparation and recognition run unlocked.
    if let Some(full_text) = recognized.filter(|text| !text.trim().is_empty()) {
        store(full_text);
    }
    queue.pending.remove(&request.item_id);
    true
}

pub(super) fn spawn_background_ocr_worker(deps: OcrWorkerDeps, ocr_rx: Receiver<OcrRequest>) {
    let OcrWorkerDeps {
        platform,
        engine,
        config,
        plugins_dir,
        ocr_queue,
        ui_tx,
        ui_wakeup,
    } = deps;
    thread::Builder::new()
        .name("clipboardx-ocr-worker".to_owned())
        .spawn(move || {
            let system_for_hook = Arc::clone(&platform.system);
            let cmd_hook: ChildCommandConfigurator = Arc::new(move |cmd| {
                system_for_hook.configure_background_child_command(cmd);
            });

            while let Ok(request) = ocr_rx.recv() {
                let item_id = request.item_id;
                let platform = platform.as_ref();
                let completed = process_ocr_request(
                    &ocr_queue,
                    request,
                    || {
                        let active_plugin = config.lock().ok()?.active_ocr_plugin.clone();
                        let png_bytes = match engine.load_paste_payload(item_id, false) {
                            Ok(ClipboardPayload::Image { png_bytes, .. }) => Some(png_bytes),
                            Ok(payload) => single_image_file_path_from_payload(&payload)
                                .and_then(|path| load_image_file_as_png_bytes(&path)),
                            Err(_) => None,
                        }?;
                        let isolate_native = active_plugin.is_none()
                            && platform.capabilities().os_kind().is_windows();
                        let provider = (!isolate_native).then(|| {
                            resolve_active_provider_with_configurator(
                                active_plugin.as_deref(),
                                &plugins_dir,
                                platform.system.native_ocr_provider(),
                                Some(Arc::clone(&cmd_hook)),
                            )
                        });
                        if let Some(provider) = &provider
                            && !provider.is_available()
                        {
                            tracing::info!(
                                item_id = item_id.0,
                                provider = provider.display_name(),
                                "OCR skipped because no available engine is configured"
                            );
                            return None;
                        }
                        Some(move || match provider {
                            Some(provider) => provider
                                .recognize_png(&png_bytes, None)
                                .ok()
                                .map(|out| out.full_text),
                            None => run_isolated_native_ocr(platform, &png_bytes),
                        })
                    },
                    |full_text| {
                        if let Err(err) = engine.update_ocr_text(item_id, full_text) {
                            tracing::warn!(error = %err, "failed to store OCR text");
                        }
                    },
                );
                if completed {
                    let _ = ui_tx.send(UiEvent::HistoryUpdated);
                    trigger_ui_wakeup(&ui_wakeup);
                }
                platform.system.trim_process_working_set();
            }
        })
        .ok();
}

fn run_child_with_stdin_and_timeout(
    mut child: std::process::Child,
    input: Vec<u8>,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    use std::io::{Read, Write};

    let writer = child.stdin.take().map(|mut stdin| {
        thread::spawn(move || {
            let _ = stdin.write_all(&input);
            let _ = stdin.flush();
        })
    });
    let stdout_reader = child.stdout.take().map(|mut stdout| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stdout.read_to_end(&mut buf);
            buf
        })
    });
    let stderr_reader = child.stderr.take().map(|mut stderr| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf);
            buf
        })
    });

    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(h) = writer {
                        let _ = h.join();
                    }
                    if let Some(h) = stdout_reader {
                        let _ = h.join();
                    }
                    if let Some(h) = stderr_reader {
                        let _ = h.join();
                    }
                    return Err(format!(
                        "isolated native OCR worker timed out after {}s",
                        timeout.as_secs()
                    ));
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("wait for native OCR worker failed: {err}"));
            }
        }
    };

    if let Some(h) = writer {
        let _ = h.join();
    }
    let stdout = stdout_reader
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = stderr_reader
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn run_isolated_native_ocr(platform: &PlatformBundle, png_bytes: &[u8]) -> Option<String> {
    use std::process::{Command, Stdio};

    let fallback_in_process = |bytes: &[u8]| {
        platform
            .system
            .native_ocr_provider()
            .recognize_png(bytes, None)
            .ok()
            .map(|out| out.full_text.trim().to_owned())
            .filter(|t| !t.is_empty())
    };

    let Ok(exe) = std::env::current_exe() else {
        return fallback_in_process(png_bytes);
    };
    let mut cmd = Command::new(exe);
    cmd.arg("--native-ocr-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    platform.system.configure_background_child_command(&mut cmd);

    let Ok(child) = cmd.spawn() else {
        return fallback_in_process(png_bytes);
    };
    let output = match run_child_with_stdin_and_timeout(
        child,
        png_bytes.to_vec(),
        NATIVE_OCR_WORKER_TIMEOUT,
    ) {
        Ok(output) => output,
        Err(err) => {
            tracing::warn!(error = %err, "isolated native OCR worker aborted");
            return None;
        }
    };
    if !output.status.success() {
        let err_msg = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        tracing::warn!(
            code = output.status.code(),
            error = %err_msg,
            "isolated native OCR worker exited with failure"
        );
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if text.is_empty() { None } else { Some(text) }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, TryRecvError};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn ocr_queue_blocks_when_disabled_and_resumes_when_enabled() {
        let config = Mutex::new(AppConfig {
            ocr_enabled: false,
            ..AppConfig::default()
        });
        let queue = Mutex::new(OcrQueue::default());
        let (tx, rx) = mpsc::channel();
        let id = ClipItemId(1);

        assert!(!enqueue_ocr_request(id, &config, &queue, &tx));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        assert!(!queue.lock().expect("OCR queue").contains(id));

        config.lock().expect("OCR settings").ocr_enabled = true;
        assert!(enqueue_ocr_request(id, &config, &queue, &tx));
        assert!(!enqueue_ocr_request(id, &config, &queue, &tx));
        assert_eq!(rx.try_recv().expect("queued OCR request").item_id, id);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));

        drop(rx);
        let unsent_id = ClipItemId(2);
        assert!(!enqueue_ocr_request(unsent_id, &config, &queue, &tx));
        assert!(!queue.lock().expect("OCR queue").contains(unsent_id));
    }

    #[test]
    fn ocr_disable_invalidates_queued_work_without_clearing_a_retry() {
        use crate::headless_ui_tests::{
            IsolatedTestDir, acquire_headless_ui_test_lock, build_test_runtime,
        };

        let _serial_guard = acquire_headless_ui_test_lock();
        let dir = IsolatedTestDir::new("ocr_queue_invalidation");
        let runtime = build_test_runtime(&dir).expect("isolated runtime");
        let queue = &runtime.ocr_queue;
        let (tx, rx) = mpsc::channel();
        let id = ClipItemId(1);

        assert!(enqueue_ocr_request(id, &runtime.config, queue, &tx));
        let old_request = rx.try_recv().expect("queued OCR request");
        runtime.update_config(|cfg| cfg.ocr_enabled = false);
        assert!(!runtime.is_ocr_running(id));
        runtime.update_config(|cfg| cfg.ocr_enabled = true);
        assert!(enqueue_ocr_request(id, &runtime.config, queue, &tx));
        let retry = rx.try_recv().expect("retried OCR request");

        assert!(!process_ocr_request(
            queue,
            old_request,
            || -> Option<fn() -> Option<String>> { panic!("stale OCR request loaded an image") },
            |_| panic!("stale OCR request stored text"),
        ));
        assert!(runtime.is_ocr_running(id));

        let mut stored = None;
        assert!(process_ocr_request(
            queue,
            retry,
            || Some(|| Some("recognized text".to_owned())),
            |text| stored = Some(text),
        ));
        assert_eq!(stored.as_deref(), Some("recognized text"));
        assert!(!runtime.is_ocr_running(id));
        runtime.shutdown_gracefully();
        runtime.engine.shutdown();
    }

    #[test]
    fn ocr_disable_during_image_preparation_skips_recognition() {
        let queue = Mutex::new(OcrQueue::default());
        let (tx, rx) = mpsc::channel();
        assert!(enqueue_ocr_request(
            ClipItemId(1),
            &Mutex::new(AppConfig::default()),
            &queue,
            &tx,
        ));

        assert!(!process_ocr_request(
            &queue,
            rx.try_recv().expect("queued OCR request"),
            || {
                queue.lock().expect("OCR queue").invalidate();
                Some(|| panic!("OCR started after being disabled"))
            },
            |_| panic!("disabled OCR stored text"),
        ));
    }

    #[test]
    fn ocr_disable_during_recognition_discards_the_result() {
        let config = Mutex::new(AppConfig::default());
        let queue = Mutex::new(OcrQueue::default());
        let (tx, rx) = mpsc::channel();
        let id = ClipItemId(1);
        assert!(enqueue_ocr_request(id, &config, &queue, &tx));

        assert!(!process_ocr_request(
            &queue,
            rx.try_recv().expect("queued OCR request"),
            || {
                Some(|| {
                    queue.lock().expect("OCR queue").invalidate();
                    assert!(enqueue_ocr_request(id, &config, &queue, &tx));
                    Some("obsolete text".to_owned())
                })
            },
            |_| panic!("invalidated OCR stored text"),
        ));
        let retry = rx.try_recv().expect("retried OCR request");
        assert!(queue.lock().expect("OCR queue").is_current(retry));
    }

    #[test]
    fn periodic_update_check_delay_policy_retries_startup_failure_then_runs_every_six_hours() {
        assert_eq!(UPDATE_CHECK_STARTUP_DELAY, Duration::from_secs(15));
        assert_eq!(
            next_periodic_update_delay(true, true),
            Duration::from_secs(180)
        );
        assert_eq!(
            next_periodic_update_delay(true, false),
            Duration::from_secs(6 * 60 * 60)
        );
        assert_eq!(
            next_periodic_update_delay(false, true),
            Duration::from_secs(6 * 60 * 60)
        );
        assert_eq!(
            next_periodic_update_delay(false, false),
            Duration::from_secs(6 * 60 * 60)
        );
    }

    #[test]
    fn prune_paste_staging_dir_preserves_freshly_staged_png() {
        let dir = std::env::temp_dir().join(format!(
            "cbx_bg_staging_test_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let staged = ImagePasteStaging::stage_png(&dir.join("paste_staging"), b"\x89PNG\r\n\x1a\n");
        assert!(staged.is_ok());
        assert_eq!(prune_paste_staging_dir(&dir), 0);
        if let Ok(path) = staged {
            assert!(path.is_file());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
