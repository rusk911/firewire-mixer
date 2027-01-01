use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::State;

const SETTINGS_FILE: &str = "app-settings.json";

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FontSize {
    #[default]
    Small,
    Medium,
    Large,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct AppSettings {
    compatibility_mode: bool,
    font_size: FontSize,
    websockets_enabled: bool,
    mackie_enabled: bool,
    mackie_device: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct DeviceStartupSettings {
    pub open_on_startup: bool,
    pub start_minimized: bool,
}

#[derive(Serialize)]
pub struct SettingsState {
    compatibility_mode: bool,
    restart_required: bool,
    font_size: FontSize,
    websockets_enabled: bool,
    mackie_enabled: bool,
    mackie_device: Option<String>,
}

pub struct SettingsRuntime {
    startup_compatibility_mode: bool,
    lock: Mutex<()>,
}

impl SettingsRuntime {
    pub fn new(startup_compatibility_mode: bool) -> Self {
        Self {
            startup_compatibility_mode,
            lock: Mutex::new(()),
        }
    }

    fn state(&self, settings: AppSettings) -> SettingsState {
        SettingsState {
            compatibility_mode: settings.compatibility_mode,
            restart_required: settings.compatibility_mode != self.startup_compatibility_mode,
            font_size: settings.font_size,
            websockets_enabled: settings.websockets_enabled,
            mackie_enabled: settings.mackie_enabled,
            mackie_device: settings.mackie_device,
        }
    }
}

fn settings_directory() -> Result<PathBuf, String> {
    dirs::config_dir()
        .map(|path| path.join("firemix"))
        .ok_or_else(|| "Could not determine the configuration directory".to_owned())
}

fn load(directory: &Path) -> Result<AppSettings, String> {
    let path = directory.join(SETTINGS_FILE);
    match fs::read(&path) {
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|error| format!("Invalid application settings {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(AppSettings::default()),
        Err(error) => Err(format!("Could not read application settings {}: {error}", path.display())),
    }
}

fn save(directory: &Path, settings: &AppSettings) -> Result<(), String> {
    save_json(&directory.join(SETTINGS_FILE), settings)
}

fn save_json(path: &Path, settings: &impl Serialize) -> Result<(), String> {
    let directory = path.parent().ok_or_else(|| format!("Invalid settings path: {}", path.display()))?;
    let data = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
    fs::create_dir_all(directory)
        .map_err(|error| format!("Could not create configuration directory: {error}"))?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?.as_nanos();
    let temporary = directory.join(format!(".firemix-settings.{}.{}.tmp", std::process::id(), nonce));
    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(&data)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|error| format!("Could not save application settings {}: {error}", path.display()))
}

pub fn startup_compatibility_mode() -> Result<bool, String> {
    Ok(load(&settings_directory()?)?.compatibility_mode)
}

pub fn startup_websockets_enabled() -> Result<bool, String> {
    Ok(load(&settings_directory()?)?.websockets_enabled)
}

/// Returns the persisted Mackie Control settings as `(enabled, device)`.
pub fn startup_mackie() -> Result<(bool, Option<String>), String> {
    let settings = load(&settings_directory()?)?;
    Ok((settings.mackie_enabled, settings.mackie_device))
}

fn device_settings_path(directory: &Path, guid: &str) -> Result<PathBuf, String> {
    if guid.len() != 16 || !guid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Invalid device GUID".to_owned());
    }
    Ok(directory.join(format!("{}-window-settings.json", guid.to_ascii_lowercase())))
}

fn load_device_startup(directory: &Path, guid: &str) -> Result<DeviceStartupSettings, String> {
    let path = device_settings_path(directory, guid)?;
    match fs::read(&path) {
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|error| format!("Invalid device window settings {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(DeviceStartupSettings::default()),
        Err(error) => Err(format!("Could not read device window settings {}: {error}", path.display())),
    }
}

pub fn device_startup(runtime: &SettingsRuntime, guid: &str) -> Result<DeviceStartupSettings, String> {
    let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
    load_device_startup(&settings_directory()?, guid)
}

fn update_settings(
    runtime: &SettingsRuntime,
    change: impl FnOnce(&mut AppSettings),
) -> Result<(AppSettings, SettingsState), String> {
    let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
    let directory = settings_directory()?;
    let mut settings = load(&directory)?;
    change(&mut settings);
    save(&directory, &settings)?;
    let state = runtime.state(settings.clone());
    Ok((settings, state))
}

fn apply_mackie<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    surface: &crate::surface::SurfaceManager,
    settings: &AppSettings,
) -> Result<(), String> {
    match (&settings.mackie_enabled, &settings.mackie_device) {
        (true, Some(device)) => surface.start(app, device),
        _ => { surface.stop(); Ok(()) }
    }
}

#[tauri::command]
pub async fn set_mackie_enabled<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    runtime: State<'_, SettingsRuntime>,
    surface: State<'_, Arc<crate::surface::SurfaceManager>>,
    enabled: bool,
) -> Result<SettingsState, String> {
    let (settings, state) = update_settings(&runtime, |settings| settings.mackie_enabled = enabled)?;
    // The setting stays saved even if the device cannot be opened right now; the error is shown to the user.
    apply_mackie(app, &surface, &settings)?;
    Ok(state)
}

#[tauri::command]
pub async fn set_mackie_device<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    runtime: State<'_, SettingsRuntime>,
    surface: State<'_, Arc<crate::surface::SurfaceManager>>,
    device: Option<String>,
) -> Result<SettingsState, String> {
    let (settings, state) = update_settings(&runtime, |settings| settings.mackie_device = device)?;
    apply_mackie(app, &surface, &settings)?;
    Ok(state)
}

#[tauri::command]
pub async fn set_websockets_enabled(
    runtime: State<'_, SettingsRuntime>,
    server: State<'_, Arc<crate::remote::RemoteServer>>,
    enabled: bool,
) -> Result<SettingsState, String> {
    let was_enabled = server.is_enabled();
    server.set_enabled(enabled).await?;
    let result = (|| {
        let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
        let directory = settings_directory()?;
        let mut settings = load(&directory)?;
        settings.websockets_enabled = enabled;
        save(&directory, &settings)?;
        Ok(runtime.state(settings))
    })();
    if result.is_err() {
        server.set_enabled(was_enabled).await?;
    }
    result
}

#[tauri::command]
pub fn get_app_settings(runtime: State<'_, SettingsRuntime>) -> Result<SettingsState, String> {
    let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
    Ok(runtime.state(load(&settings_directory()?)?))
}

#[tauri::command]
pub fn set_compatibility_mode(
    runtime: State<'_, SettingsRuntime>,
    enabled: bool,
) -> Result<SettingsState, String> {
    let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
    let directory = settings_directory()?;
    let mut settings = load(&directory)?;
    settings.compatibility_mode = enabled;
    save(&directory, &settings)?;
    Ok(runtime.state(settings))
}

#[tauri::command]
pub fn set_font_size(
    runtime: State<'_, SettingsRuntime>,
    size: FontSize,
) -> Result<SettingsState, String> {
    let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
    let directory = settings_directory()?;
    let mut settings = load(&directory)?;
    settings.font_size = size;
    save(&directory, &settings)?;
    Ok(runtime.state(settings))
}

#[tauri::command]
pub fn get_device_startup_settings(
    runtime: State<'_, SettingsRuntime>,
    guid: String,
) -> Result<DeviceStartupSettings, String> {
    device_startup(&runtime, &guid)
}

#[tauri::command]
pub fn set_device_startup_settings(
    runtime: State<'_, SettingsRuntime>,
    guid: String,
    settings: DeviceStartupSettings,
) -> Result<DeviceStartupSettings, String> {
    let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
    let path = device_settings_path(&settings_directory()?, &guid)?;
    save_json(&path, &settings)?;
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_default() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let directory = std::env::temp_dir().join(format!("firemix-settings-{}-{nonce}", std::process::id()));
        assert_eq!(load(&directory).expect("missing settings"), AppSettings::default());
        let enabled = AppSettings {
            compatibility_mode: true, font_size: FontSize::Large, websockets_enabled: true,
            mackie_enabled: true, mackie_device: Some("hw:0,0,0".to_owned()),
        };
        save(&directory, &enabled).expect("save settings");
        assert_eq!(load(&directory).expect("load settings"), enabled);
        save(&directory, &AppSettings::default()).expect("disable settings");
        assert_eq!(load(&directory).expect("load disabled"), AppSettings::default());
        fs::remove_file(directory.join(SETTINGS_FILE)).expect("remove settings");
        fs::remove_dir(&directory).expect("remove test directory");
    }

    #[test]
    fn older_settings_default_font_size_to_small() {
        let settings: AppSettings = serde_json::from_str(r#"{"compatibility_mode":true}"#).expect("load older settings");
        assert_eq!(settings.font_size, FontSize::Small);
    }

    #[test]
    fn device_window_settings_are_independent_and_persistent() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let directory = std::env::temp_dir().join(format!("firemix-device-settings-{}-{nonce}", std::process::id()));
        let first = "00130e0401408671";
        let second = "00130e0401408672";
        let settings = DeviceStartupSettings { open_on_startup: true, start_minimized: true };
        assert_eq!(load_device_startup(&directory, first).expect("default"), DeviceStartupSettings::default());
        save_json(&device_settings_path(&directory, first).expect("path"), &settings).expect("save");
        assert_eq!(load_device_startup(&directory, first).expect("saved"), settings);
        assert_eq!(load_device_startup(&directory, second).expect("other device"), DeviceStartupSettings::default());
        assert!(device_settings_path(&directory, "../not-a-guid").is_err());
        fs::write(device_settings_path(&directory, second).expect("path"), "{invalid").expect("write invalid");
        assert!(load_device_startup(&directory, second).is_err());
        fs::remove_dir_all(directory).expect("cleanup");
    }

    #[test]
    fn invalid_settings_are_reported() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let directory = std::env::temp_dir().join(format!("firemix-settings-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).expect("create test directory");
        fs::write(directory.join(SETTINGS_FILE), "{invalid").expect("write invalid settings");
        assert!(load(&directory).expect_err("invalid settings").contains("Invalid application settings"));
        fs::remove_file(directory.join(SETTINGS_FILE)).expect("remove settings");
        fs::remove_dir(&directory).expect("remove test directory");
    }

    #[test]
    fn restart_is_needed_only_when_setting_differs_from_startup() {
        let runtime = SettingsRuntime::new(false);
        assert!(!runtime.state(AppSettings::default()).restart_required);
        assert!(runtime.state(AppSettings { compatibility_mode: true, ..AppSettings::default() }).restart_required);
        assert!(!SettingsRuntime::new(true).state(AppSettings { compatibility_mode: true, ..AppSettings::default() }).restart_required);
    }
}
