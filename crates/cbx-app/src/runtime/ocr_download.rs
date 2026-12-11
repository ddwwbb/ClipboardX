//! Background download and installation of the optional RapidOCR plugin.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use cbx_engine::CoreEngineActor;
use cbx_model::AppConfig;
use cbx_ocr::{InstalledOcrPlugin, OcrPluginManager};

use super::config_persister::ConfigPersister;
use super::{OcrDownloadStatus, UiEvent, UiWakeupSlot, trigger_ui_wakeup};

pub(super) fn spawn_rapidocr_download(
    manager: OcrPluginManager,
    status_arc: Arc<Mutex<OcrDownloadStatus>>,
    config_arc: Arc<Mutex<AppConfig>>,
    engine: CoreEngineActor,
    config_persister: ConfigPersister,
    ui_tx: Sender<UiEvent>,
    ui_wakeup: UiWakeupSlot,
) {
    thread::Builder::new()
        .name("clipboardx-rapidocr-download".to_owned())
        .spawn(move || {
            let result =
                download_rapidocr_manifest_and_install(&manager, &status_arc, &ui_tx, &ui_wakeup);
            match result {
                Ok(installed) => {
                    let plugin_id = installed.manifest.id;
                    let mut next_cfg = None;
                    if let Ok(mut cfg) = config_arc.lock() {
                        cfg.active_ocr_plugin = Some(plugin_id);
                        next_cfg = Some(cfg.clone());
                    }
                    if let Some(cfg) = next_cfg {
                        let _ = engine.update_config(cfg);
                    }
                    config_persister.schedule_save(None);
                    if let Ok(mut s) = status_arc.lock() {
                        *s = OcrDownloadStatus::Idle;
                    }
                    let _ = ui_tx.send(UiEvent::ConfigUpdated);
                    trigger_ui_wakeup(&ui_wakeup);
                }
                Err(err) => {
                    if let Ok(mut s) = status_arc.lock() {
                        *s = OcrDownloadStatus::Error(err);
                    }
                    let _ = ui_tx.send(UiEvent::OcrDownloadStateChanged);
                    trigger_ui_wakeup(&ui_wakeup);
                }
            }
        })
        .ok();
}

fn download_rapidocr_manifest_and_install(
    manager: &OcrPluginManager,
    status_arc: &Arc<Mutex<OcrDownloadStatus>>,
    ui_tx: &Sender<UiEvent>,
    ui_wakeup: &UiWakeupSlot,
) -> Result<InstalledOcrPlugin, String> {
    let mut last_emit = std::time::Instant::now()
        .checked_sub(Duration::from_millis(200))
        .unwrap_or_else(std::time::Instant::now);
    let mut last_stage = "";

    manager
        .install_official_rapidocr_with_progress(|downloaded, total, stage| {
            let now = std::time::Instant::now();
            if stage != last_stage || now.duration_since(last_emit) >= Duration::from_millis(80) {
                last_stage = stage;
                last_emit = now;
                if let Ok(mut s) = status_arc.lock() {
                    *s = OcrDownloadStatus::Downloading {
                        stage: stage.to_owned(),
                        downloaded_bytes: downloaded,
                        total_bytes: total,
                    };
                }
                let _ = ui_tx.send(UiEvent::OcrDownloadStateChanged);
                trigger_ui_wakeup(ui_wakeup);
            }
        })
        .map_err(|err| err.to_string())
}
