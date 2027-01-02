use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::State;

const SETTINGS_FILE: &str = "app-settings.json";
const THEMES_DIRECTORY: &str = "themes";

const BUILTIN_THEMES: &[(&str, &str, &str)] = &[
	("dark-gray", "Dark Gray", include_str!("themes/dark-gray.css")),
	("light-ivory", "Light Ivory", include_str!("themes/light-ivory.css")),
	("blue-aqua", "Blue Aqua", include_str!("themes/blue-aqua.css")),
	("green-forest", "Green Forest", include_str!("themes/green-forest.css")),
	("breeze", "Breeze", include_str!("themes/breeze.css")),
	("catppuccin", "Catppuccin", include_str!("themes/catppuccin.css")),
	("dark", "Classic Dark", include_str!("themes/dark.css")),
	("everforest", "Everforest", include_str!("themes/everforest.css")),
	("gruvbox", "Gruvbox", include_str!("themes/gruvbox.css")),
	("high-contrast", "High Contrast", include_str!("themes/high-contrast.css")),
	("light", "Light", include_str!("themes/light.css")),
	("midnight", "Midnight Blue", include_str!("themes/midnight.css")),
	("nordic", "Nordic", include_str!("themes/nordic.css")),
	("tokyo-night", "Tokyo Night", include_str!("themes/tokyo-night.css")),
];

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FontSize {
    #[default]
    Small,
    Medium,
    Large,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct AppSettings {
    compatibility_mode: bool,
    font_size: FontSize,
    #[serde(default = "default_theme")]
    theme: String,
    websockets_enabled: bool,
    mackie_enabled: bool,
    mackie_device: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            compatibility_mode: false,
            font_size: FontSize::default(),
            theme: default_theme(),
            websockets_enabled: false,
            mackie_enabled: false,
            mackie_device: None,
        }
    }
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
    theme: String,
    websockets_enabled: bool,
    mackie_enabled: bool,
    mackie_device: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ThemeInfo {
    id: String,
    name: String,
    builtin: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ThemeSelection {
    id: String,
    css: String,
}

fn default_theme() -> String {
    "green-forest".to_owned()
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
            theme: settings.theme,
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

fn themes_directory() -> Result<PathBuf, String> {
    Ok(settings_directory()?.join(THEMES_DIRECTORY))
}

fn builtin_theme(id: &str) -> Option<(&'static str, &'static str)> {
    BUILTIN_THEMES.iter().find_map(|(theme_id, name, css)| (*theme_id == id).then_some((*name, *css)))
}

fn theme_id(name: &str) -> Result<String, String> {
    let mut id = String::new();
    for character in name.trim().chars() {
        if character.is_ascii_alphanumeric() {
            id.push(character.to_ascii_lowercase());
        } else if character.is_whitespace() || character == '-' || character == '_' {
            if !id.is_empty() && !id.ends_with('-') {
                id.push('-');
            }
        } else {
            return Err("Theme names may contain only letters, numbers, spaces, hyphens, and underscores".to_owned());
        }
    }
    while id.ends_with('-') {
        id.pop();
    }
    if id.is_empty() {
        return Err("Theme name cannot be empty".to_owned());
    }
    Ok(id)
}

fn load_theme_css(id: &str) -> Result<String, String> {
    if let Some((_, css)) = builtin_theme(id) {
        return Ok(css.to_owned());
    }
    let id = theme_id(id)?;
    let path = themes_directory()?.join(format!("{id}.css"));
    fs::read_to_string(&path)
        .map_err(|error| format!("Could not read theme {}: {error}", path.display()))
}

pub fn selected_theme_css() -> Result<String, String> {
    let settings = load(&settings_directory()?)?;
    load_theme_css(&settings.theme)
}

#[tauri::command]
pub fn get_theme_catalog(runtime: State<'_, SettingsRuntime>) -> Result<(String, Vec<ThemeInfo>), String> {
	let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
	let settings = load(&settings_directory()?)?;
	let mut themes = BUILTIN_THEMES.iter().map(|(id, name, _)| ThemeInfo {
		id: (*id).to_owned(),
		name: (*name).to_owned(),
		builtin: true,
	}).collect::<Vec<_>>();

	let directory = themes_directory()?;

	match fs::read_dir(directory) {
		Ok(entries) => {
			for entry in entries {
				let entry = entry.map_err(|error| format!("Could not list user themes: {error}"))?;

				if !entry.file_type().map_err(|error| format!("Could not inspect user theme: {error}"))?.is_file()
					|| entry.path().extension().and_then(|extension| extension.to_str()) != Some("css") {
					continue;
				}

				let path = entry.path();
				let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
					continue;
				};

				if theme_id(id).ok().as_deref() != Some(id) || builtin_theme(id).is_some() {
					continue;
				}

				let name = id
					.split('-')
					.map(|word| {
						let mut chars = word.chars();
						match chars.next() {
							Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
							None => String::new(),
						}
					})
					.collect::<Vec<_>>()
					.join(" ");

				themes.push(ThemeInfo {
					id: id.to_owned(),
					name,
					builtin: false,
				});
			}
		},
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
		Err(error) => return Err(format!("Could not list user themes: {error}")),
	}

	themes.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));

	Ok((settings.theme, themes))
}

#[tauri::command]
pub fn get_selected_theme(runtime: State<'_, SettingsRuntime>) -> Result<ThemeSelection, String> {
    let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
    let settings = load(&settings_directory()?)?;
    Ok(ThemeSelection { id: settings.theme.clone(), css: load_theme_css(&settings.theme)? })
}

#[tauri::command]
pub fn set_theme(runtime: State<'_, SettingsRuntime>, id: String) -> Result<ThemeSelection, String> {
    let id = theme_id(&id)?;
    let css = load_theme_css(&id)?;
    let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
    let directory = settings_directory()?;
    let mut settings = load(&directory)?;
    settings.theme = id.clone();
    save(&directory, &settings)?;
    Ok(ThemeSelection { id, css })
}

#[tauri::command]
pub fn export_theme(runtime: State<'_, SettingsRuntime>, source_id: String, name: String) -> Result<ThemeInfo, String> {
    let source_id = theme_id(&source_id)?;
    let id = theme_id(&name)?;
    if builtin_theme(&id).is_some() {
        return Err("Choose a name other than a built-in theme".to_owned());
    }
    let _guard = runtime.lock.lock().map_err(|error| format!("Application settings lock failed: {error}"))?;
    let css = load_theme_css(&source_id)?;
    let directory = themes_directory()?;
    fs::create_dir_all(&directory).map_err(|error| format!("Could not create themes directory: {error}"))?;
    let path = directory.join(format!("{id}.css"));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&path)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                format!("Theme {id} already exists")
            } else {
                format!("Could not export theme {}: {error}", path.display())
            }
        })?;
    if let Err(error) = file.write_all(css.as_bytes()).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(&path);
        return Err(format!("Could not export theme {}: {error}", path.display()));
    }
    Ok(ThemeInfo { id: id.clone(), name: id.replace('-', " "), builtin: false })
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
            compatibility_mode: true, font_size: FontSize::Large, theme: "blue-aqua".to_owned(), websockets_enabled: true,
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
        assert_eq!(settings.theme, "green-forest");
    }

    #[test]
    fn theme_names_are_safe_file_stems_and_builtins_are_embedded() {
        assert_eq!(theme_id(" My Theme ").expect("valid theme"), "my-theme");
        assert_eq!(theme_id("one__two").expect("collapsed separators"), "one-two");
        assert!(theme_id("../outside").is_err());
        assert_eq!(BUILTIN_THEMES.len(), 4);
        assert!(BUILTIN_THEMES.iter().all(|(_, _, css)| css.contains("--theme-bg")));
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
