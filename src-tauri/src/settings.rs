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
}

#[derive(Serialize)]
pub struct SettingsState {
    compatibility_mode: bool,
    restart_required: bool,
    font_size: FontSize,
    websockets_enabled: bool,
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
    let path = directory.join(SETTINGS_FILE);
    let data = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
    fs::create_dir_all(directory)
        .map_err(|error| format!("Could not create configuration directory: {error}"))?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?.as_nanos();
    let temporary = directory.join(format!(".app-settings.{}.{}.tmp", std::process::id(), nonce));
    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(&data)?;
        file.sync_all()?;
        fs::rename(&temporary, &path)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_default() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let directory = std::env::temp_dir().join(format!("firemix-settings-{}-{nonce}", std::process::id()));
        assert_eq!(load(&directory).expect("missing settings"), AppSettings::default());
        let enabled = AppSettings { compatibility_mode: true, font_size: FontSize::Large, websockets_enabled: true };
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
