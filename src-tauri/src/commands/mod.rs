use crate::families::dice_eap::{self, DiceGlobalState};
use crate::families::dice_eap::matrix::{MatrixCellUpdate, MatrixState, MatrixStore};
use crate::families::dice_eap::mixer::{self, MixerSessions, MixerState, RestoreStatus};
use crate::families::dice_eap::monitor::{MonitorCommand, MonitorSessions, MonitorState};
use crate::families::bebob::projectmix::{MixerCommand, MixerViewState, ProjectMixSessions};
use crate::families::dice_eap::router::{self, RouterState};
use crate::transport::discovery::{self, DeviceInfo};
use std::sync::Arc;
use tauri::State;

#[derive(serde::Serialize)]
pub struct SavedMixerState {
    mixer: Option<MixerState>,
    revision: u64,
}

#[derive(serde::Serialize)]
pub struct DevicePreferences {
    hide_unused: bool,
    loaded_preset: Option<String>,
}

#[derive(serde::Serialize)]
pub struct LoadedPreset {
    sample_rate: Option<u32>,
    loaded_preset: Option<String>,
    hide_unused: bool,
    mixer: MixerState,
    revision: u64,
    matrix: MatrixState,
}

#[tauri::command]
pub fn list_devices() -> Result<Vec<DeviceInfo>, String> {
    discovery::list_devices()
}

#[tauri::command]
pub fn get_debug_log() -> String {
    crate::debug_log::contents()
}

#[tauri::command]
pub async fn get_mixer_state(
    sessions: State<'_, Arc<ProjectMixSessions>>,
    node: String,
) -> Result<MixerViewState, String> {
    let sessions = sessions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || sessions.access(&node, None))
        .await
        .map_err(|error| format!("ProjectMix state task failed: {error}"))?
}

#[tauri::command]
pub async fn set_mixer_control(
    sessions: State<'_, Arc<ProjectMixSessions>>,
    node: String,
    command: MixerCommand,
) -> Result<MixerViewState, String> {
    let sessions = sessions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || sessions.access(&node, Some(command)))
        .await
        .map_err(|error| format!("ProjectMix control task failed: {error}"))?
}

#[tauri::command]
pub async fn get_monitor_state(sessions: State<'_, Arc<MonitorSessions>>, node: String) -> Result<MonitorState, String> {
    let sessions = sessions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || sessions.access(&node, None))
        .await.map_err(|error| format!("Monitor read task failed: {error}"))?
}

#[tauri::command]
pub async fn set_monitor_control(sessions: State<'_, Arc<MonitorSessions>>, node: String, command: MonitorCommand) -> Result<MonitorState, String> {
    let sessions = sessions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || sessions.access(&node, Some(command)))
        .await.map_err(|error| format!("Monitor update task failed: {error}"))?
}

#[tauri::command]
pub async fn save_monitor_configuration(
    sessions: State<'_, Arc<MonitorSessions>>, mixer: State<'_, Arc<MixerSessions>>,
    store: State<'_, Arc<MatrixStore>>, status: State<'_, Arc<RestoreStatus>>, node: String,
) -> Result<(), String> {
    let (sessions, mixer, store, status) = (sessions.inner().clone(), mixer.inner().clone(), store.inner().clone(), status.inner().clone());
    tauri::async_runtime::spawn_blocking(move || mixer.save_monitor(&node, &store, &status, &sessions))
        .await.map_err(|error| format!("Monitor save task failed: {error}"))?
}

#[tauri::command]
pub fn get_dice_global_state(node: String) -> Result<DiceGlobalState, String> {
    dice_eap::get_global_state(&node)
}

#[tauri::command]
pub async fn get_dice_status(node: String) -> Result<dice_eap::DiceStatus, String> {
    dice_eap::get_status(&node)
}

#[tauri::command]
pub fn set_dice_nickname(node: String, name: String) -> Result<DiceGlobalState, String> {
    dice_eap::set_nickname(&node, &name)
}

#[tauri::command]
pub fn set_dice_clock_source(node: String, source: String) -> Result<DiceGlobalState, String> {
    dice_eap::set_clock_source(&node, &source)
}

#[tauri::command]
pub async fn get_pfire2626_settings(node: String) -> Result<dice_eap::pfire::ProFire2626Settings, String> {
    tauri::async_runtime::spawn_blocking(move || dice_eap::pfire::get_settings(&node))
        .await
        .map_err(|error| format!("ProFire 2626 settings task failed: {error}"))?
}

#[tauri::command]
pub async fn set_pfire2626_settings(
    node: String,
    settings: dice_eap::pfire::ProFire2626Settings,
) -> Result<dice_eap::pfire::ProFire2626Settings, String> {
    tauri::async_runtime::spawn_blocking(move || dice_eap::pfire::set_settings(&node, settings))
        .await
        .map_err(|error| format!("ProFire 2626 settings task failed: {error}"))?
}

#[tauri::command]
pub async fn get_saffire_pro40_settings(node: String) -> Result<dice_eap::saffire::SaffirePro40Settings, String> {
    tauri::async_runtime::spawn_blocking(move || dice_eap::saffire::get_settings(&node))
        .await
        .map_err(|error| format!("Saffire PRO 40 settings task failed: {error}"))?
}

#[tauri::command]
pub async fn set_saffire_pro40_settings(
    node: String,
    settings: dice_eap::saffire::SaffirePro40Settings,
) -> Result<dice_eap::saffire::SaffirePro40Settings, String> {
    tauri::async_runtime::spawn_blocking(move || dice_eap::saffire::set_settings(&node, settings))
        .await
        .map_err(|error| format!("Saffire PRO 40 settings task failed: {error}"))?
}

    #[tauri::command]
    pub async fn set_saffire_pro40_output_pad(node: String, enabled: bool) -> Result<bool, String> {
        tauri::async_runtime::spawn_blocking(move || dice_eap::saffire::set_output_pad(&node, enabled))
        .await
        .map_err(|error| format!("Saffire PRO 40 output pad task failed: {error}"))?
    }

#[tauri::command]
pub async fn set_dice_sample_rate(node: String, rate: u32) -> Result<DiceGlobalState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let previous = dice_eap::get_global_state(&node)?;
        let updated = dice_eap::set_sample_rate(&node, rate)?;
        if previous.sample_rate != updated.sample_rate {
            mixer::clear_loaded_preset(&node)?;
        }
        Ok(updated)
    })
    .await
    .map_err(|error| format!("Sample-rate update task failed: {error}"))?
}

#[tauri::command]
pub async fn get_matrix_state(
    matrix_store: State<'_, Arc<MatrixStore>>,
    node: String,
) -> Result<MatrixState, String> {
    let matrix_store = matrix_store.inner().clone();
    let loader = Arc::clone(&matrix_store);
    let matrix_node = node.clone();
    let state = tauri::async_runtime::spawn_blocking(move || loader.get_state(&matrix_node))
        .await
        .map_err(|error| format!("Matrix load task failed: {error}"))??;
    Ok(state)
}

#[tauri::command]
pub async fn set_matrix_cell(
    matrix_store: State<'_, Arc<MatrixStore>>,
    node: String,
    row: usize,
    col: usize,
    db: f32,
) -> Result<MatrixState, String> {
    let matrix_store = matrix_store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || matrix_store.set_cell(&node, row, col, db))
        .await
        .map_err(|error| format!("Matrix update task failed: {error}"))?
}

#[tauri::command]
pub async fn set_matrix_cells(
    matrix_store: State<'_, Arc<MatrixStore>>,
    node: String,
    updates: Vec<MatrixCellUpdate>,
) -> Result<MatrixState, String> {
    let matrix_store = matrix_store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || matrix_store.set_cells(&node, &updates))
        .await
        .map_err(|error| format!("Matrix update task failed: {error}"))?
}

#[tauri::command]
pub async fn start_meter_polling(
    matrix_store: State<'_, Arc<MatrixStore>>,
    node: String,
) -> Result<(), String> {
    let matrix_store = matrix_store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        matrix_store.get_state(&node)?;
        matrix_store.start_peak_polling(&node)
    })
    .await
    .map_err(|error| format!("Meter start task failed: {error}"))?
}

#[tauri::command]
pub fn stop_meter_polling(matrix_store: State<'_, Arc<MatrixStore>>, node: String) {
    matrix_store.stop_peak_polling(&node);
}

#[tauri::command]
pub async fn get_router_state(node: String) -> Result<RouterState, String> {
    tauri::async_runtime::spawn_blocking(move || router::get_router_state(&node))
        .await
        .map_err(|error| format!("Router load task failed: {error}"))?
}

#[tauri::command]
pub async fn get_router_routes(
    router_lock: State<'_, Arc<tokio::sync::Mutex<()>>>,
    node: String,
) -> Result<router::RouterRoutesSnapshot, String> {
    let _guard = router_lock.lock().await;
    tauri::async_runtime::spawn_blocking(move || router::get_router_routes(&node))
        .await
        .map_err(|error| format!("Router route refresh task failed: {error}"))?
}

#[tauri::command]
pub async fn set_route(
    router_lock: State<'_, Arc<tokio::sync::Mutex<()>>>,
    node: String,
    destination_id: String,
    source_id: Option<String>,
) -> Result<RouterState, String> {
    let _guard = router_lock.lock().await;
    tauri::async_runtime::spawn_blocking(move || {
        router::set_route(&node, &destination_id, source_id.as_deref())
    })
    .await
    .map_err(|error| format!("Router update task failed: {error}"))?
}

#[tauri::command]
pub async fn get_saved_mixer_state(status: State<'_, Arc<RestoreStatus>>, sessions: State<'_, Arc<MixerSessions>>, node: String) -> Result<SavedMixerState, String> {
    status.check(&node)?;
    let (revision, current) = sessions.current(&node).unwrap_or((0, None));
    if current.is_some() {
        return Ok(SavedMixerState { mixer: current, revision });
    }
    tauri::async_runtime::spawn_blocking(move || {
        mixer::read_configuration(&node).map(|snapshot| SavedMixerState { mixer: snapshot.map(|snapshot| snapshot.mixer), revision })
    })
    .await
    .map_err(|error| format!("Mixer configuration load task failed: {error}"))?
}

#[tauri::command]
pub async fn get_device_preferences(node: String) -> Result<DevicePreferences, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let snapshot = mixer::read_configuration(&node)?;
        Ok(DevicePreferences {
            hide_unused: snapshot.as_ref().is_some_and(|snapshot| snapshot.hide_unused),
            loaded_preset: snapshot.and_then(|snapshot| snapshot.loaded_preset),
        })
    })
    .await
    .map_err(|error| format!("Device preferences load task failed: {error}"))?
}

#[tauri::command]
pub async fn set_device_hide_unused(
    matrix_store: State<'_, Arc<MatrixStore>>,
    status: State<'_, Arc<RestoreStatus>>,
    sessions: State<'_, Arc<MixerSessions>>,
    node: String,
    mixer_state: MixerState,
    hide_unused: bool,
) -> Result<DevicePreferences, String> {
    let (matrix_store, status, sessions) = (
        matrix_store.inner().clone(),
        status.inner().clone(),
        sessions.inner().clone(),
    );
    tauri::async_runtime::spawn_blocking(move || {
        sessions.set_hide_unused(&node, &matrix_store, &status, mixer_state, hide_unused)?;
        Ok(DevicePreferences {
            hide_unused,
            loaded_preset: mixer::read_configuration(&node)?.and_then(|snapshot| snapshot.loaded_preset),
        })
    })
    .await
    .map_err(|error| format!("Device preferences save task failed: {error}"))?
}

#[tauri::command]
pub async fn get_device_preset_catalog(node: String) -> Result<mixer::PresetCatalog, String> {
    tauri::async_runtime::spawn_blocking(move || mixer::preset_catalog(&node))
        .await
        .map_err(|error| format!("Preset list task failed: {error}"))?
}

#[tauri::command]
pub async fn save_device_preset(
    matrix_store: State<'_, Arc<MatrixStore>>,
    sessions: State<'_, Arc<MixerSessions>>,
    node: String,
    mixer_state: MixerState,
    name: String,
    overwrite: bool,
) -> Result<String, String> {
    let (matrix_store, sessions) = (matrix_store.inner().clone(), sessions.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        sessions.save_preset(&node, &matrix_store, mixer_state, &name, overwrite)
    })
    .await
    .map_err(|error| format!("Preset save task failed: {error}"))?
}

#[tauri::command]
pub async fn load_device_preset(
    matrix_store: State<'_, Arc<MatrixStore>>,
    sessions: State<'_, Arc<MixerSessions>>,
    node: String,
    mixer_state: MixerState,
    name: String,
    builtin: bool,
) -> Result<LoadedPreset, String> {
    let (matrix_store, sessions) = (matrix_store.inner().clone(), sessions.inner().clone());
    let preset_store = matrix_store.clone();
    let preset_sessions = sessions.clone();
    let load_node = node.clone();
    let loaded = tauri::async_runtime::spawn_blocking(move || {
        if builtin {
            preset_sessions.load_builtin_preset(&load_node, &preset_store, mixer_state, &name)
        } else {
            preset_sessions.load_user_preset(&load_node, &preset_store, &name)
        }
    })
    .await
    .map_err(|error| format!("Preset load task failed: {error}"))??;
    let (loaded, revision) = loaded;
    let matrix = matrix_store.get_state(&node)?;
    Ok(LoadedPreset {
        sample_rate: loaded.sample_rate,
        loaded_preset: loaded.loaded_preset,
        hide_unused: loaded.hide_unused,
        mixer: loaded.mixer,
        revision,
        matrix,
    })
}

#[tauri::command]
pub async fn save_mixer_configuration(
    matrix_store: State<'_, Arc<MatrixStore>>,
    status: State<'_, Arc<RestoreStatus>>,
    sessions: State<'_, Arc<MixerSessions>>,
    node: String,
    mixer_state: MixerState,
    revision: u64,
) -> Result<(), String> {
    status.check(&node)?;
    let matrix_store = matrix_store.inner().clone();
    let status = status.inner().clone();
    let sessions = sessions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || sessions.save(&node, &matrix_store, &status, revision, mixer_state))
        .await
        .map_err(|error| format!("Mixer configuration save task failed: {error}"))?
}

#[tauri::command]
pub fn stage_mixer_configuration(
    status: State<'_, Arc<RestoreStatus>>,
    sessions: State<'_, Arc<MixerSessions>>,
    node: String,
    revision: u64,
    mixer_state: MixerState,
    updates: Vec<MatrixCellUpdate>,
) -> Result<(), String> {
    status.check(&node)?;
    sessions.stage(&node, revision, mixer_state, updates)
}

#[tauri::command]
pub fn discard_mixer_configuration(sessions: State<'_, Arc<MixerSessions>>, node: String, revision: u64) -> Result<(), String> {
    sessions.discard(&node, revision)
}
