use std::fs;
use std::path::{Path, PathBuf};

use glib::KeyFileFlags;
use serde::Serialize;

const DESKTOP_FILE: &str = "firemix.desktop";
const AUTOSTART_FILE: &str = "firemix-managed-autostart.desktop";
const ICON: &[u8] = include_bytes!("../icons/icon.png");

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IntegrationStatus {
    Unavailable,
    Add,
    Fix,
    Integrated,
}

pub struct DesktopIntegration {
    appimage: Option<PathBuf>,
}

impl DesktopIntegration {
    pub fn new() -> Self {
        Self { appimage: std::env::var_os("APPIMAGE").map(PathBuf::from) }
    }

    fn paths(&self) -> Result<Option<(PathBuf, PathBuf, &Path)>, String> {
        let Some(appimage) = self.appimage.as_deref() else {
            return Ok(None);
        };
        if !appimage.is_absolute() {
            return Err("The AppImage path is not absolute".to_owned());
        }
        let data = dirs::data_dir().ok_or_else(|| "Could not determine the user data directory".to_owned())?;
        Ok(Some((
            data.join("applications").join(DESKTOP_FILE),
            data.join("icons/hicolor/128x128/apps/firemix.png"),
            appimage,
        )))
    }

    fn status(&self) -> Result<IntegrationStatus, String> {
        match self.paths()? {
            Some((desktop, _, appimage)) => integration_status(&desktop, appimage),
            None => Ok(IntegrationStatus::Unavailable),
        }
    }

    fn launcher(&self) -> Result<Option<PathBuf>, String> {
        if let Some((desktop, _, _)) = self.paths()? {
            return find_launcher(&[desktop]);
        }
        let data = dirs::data_dir().ok_or_else(|| "Could not determine the user data directory".to_owned())?;
        let system_dirs = std::env::var_os("XDG_DATA_DIRS")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let mut directories = vec![data];
        directories.extend(std::env::split_paths(&system_dirs).filter(|path| path.is_absolute()));
        let candidates = directories.into_iter()
            .flat_map(|directory| ["FireMix.desktop", DESKTOP_FILE].map(|name| directory.join("applications").join(name)))
            .collect::<Vec<_>>();
        find_launcher(&candidates)
    }
}

fn find_launcher(candidates: &[PathBuf]) -> Result<Option<PathBuf>, String> {
    for path in candidates {
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => return Ok(Some(path.clone())),
            Ok(_) => return Err(format!("Desktop entry {} is not a file", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("Could not inspect desktop entry {}: {error}", path.display())),
        }
    }
    Ok(None)
}

fn autostart_path() -> Result<PathBuf, String> {
    dirs::config_dir()
        .map(|path| path.join("autostart").join(AUTOSTART_FILE))
        .ok_or_else(|| "Could not determine the configuration directory".to_owned())
}

fn autostart_enabled(autostart: &Path, launcher: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(autostart) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("Could not inspect startup entry {}: {error}", autostart.display())),
        Ok(metadata) if metadata.file_type().is_symlink() => {
            let target = fs::read_link(autostart)
                .map_err(|error| format!("Could not read startup entry {}: {error}", autostart.display()))?;
            if target == launcher {
                Ok(true)
            } else {
                Err(format!("Startup entry {} points to a different launcher", autostart.display()))
            }
        }
        Ok(_) => Err(format!("Startup entry {} already exists and is not managed by FireMix", autostart.display())),
    }
}

fn set_autostart(autostart: &Path, launcher: &Path, enabled: bool) -> Result<bool, String> {
    let current = autostart_enabled(autostart, launcher)?;
    if enabled == current {
        return Ok(current);
    }
    if enabled {
        let parent = autostart.parent().ok_or_else(|| format!("Invalid startup path: {}", autostart.display()))?;
        fs::create_dir_all(parent).map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
        std::os::unix::fs::symlink(launcher, autostart)
            .map_err(|error| format!("Could not create startup entry {}: {error}", autostart.display()))?;
    } else {
        fs::remove_file(autostart)
            .map_err(|error| format!("Could not remove startup entry {}: {error}", autostart.display()))?;
    }
    Ok(enabled)
}

#[tauri::command]
pub fn get_launch_on_startup(runtime: tauri::State<'_, DesktopIntegration>) -> Result<Option<bool>, String> {
    runtime.launcher()?.map(|launcher| autostart_enabled(&autostart_path()?, &launcher)).transpose()
}

#[tauri::command]
pub fn set_launch_on_startup(runtime: tauri::State<'_, DesktopIntegration>, enabled: bool) -> Result<bool, String> {
    let launcher = runtime.launcher()?.ok_or_else(|| "A FireMix desktop entry is required for startup".to_owned())?;
    set_autostart(&autostart_path()?, &launcher, enabled)
}

fn integration_status(desktop: &Path, appimage: &Path) -> Result<IntegrationStatus, String> {
    let data = match fs::read_to_string(desktop) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(IntegrationStatus::Add),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => return Ok(IntegrationStatus::Fix),
        Err(error) => return Err(format!("Could not read desktop entry {}: {error}", desktop.display())),
    };
    let file = glib::KeyFile::new();
    let matches = file.load_from_data(&data, KeyFileFlags::NONE).is_ok()
        && file.string("Desktop Entry", "Type").is_ok_and(|value| value == "Application")
        && file.string("Desktop Entry", "Exec").ok()
            .and_then(|exec| glib::shell_parse_argv(&exec).ok())
            .and_then(|args| {
                let mut args = args.into_iter();
                let first = args.next()?;
                if first == "/usr/bin/env" { args.next() } else { Some(first) }
            })
            .and_then(|arg| arg.into_string().ok())
            .and_then(|arg| decode_field_codes(&arg))
            .is_some_and(|executable| Path::new(&executable) == appimage);
    Ok(if matches { IntegrationStatus::Integrated } else { IntegrationStatus::Fix })
}

fn decode_field_codes(value: &str) -> Option<String> {
    let mut result = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '%' && chars.next() != Some('%') {
            return None;
        }
        result.push(ch);
    }
    Some(result)
}

fn desktop_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}

fn write_integration(desktop: &Path, icon: &Path, appimage: &Path) -> Result<(), String> {
    let executable = appimage.to_str().ok_or_else(|| "The AppImage path is not valid UTF-8".to_owned())?;
    let icon_path = icon.to_str().ok_or_else(|| "The icon path is not valid UTF-8".to_owned())?;
    if executable.contains(['\n', '\r']) {
        return Err("The AppImage path cannot contain a newline".to_owned());
    }
    let escaped = executable.replace('%', "%%")
        .replace('\\', "\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$");
    let exec = desktop_string(&format!("\"{escaped}\""));
    // GIO checks the executable before expanding %% field codes, so use env as the executable.
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=FireMix\nExec=/usr/bin/env {exec}\nIcon={}\nTerminal=false\nCategories=AudioVideo;Audio;\nStartupWMClass=firemix\n",
        desktop_string(icon_path)
    );
    for path in [icon, desktop] {
        let parent = path.parent().ok_or_else(|| format!("Invalid path: {}", path.display()))?;
        fs::create_dir_all(parent).map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    }
    fs::write(icon, ICON).map_err(|error| format!("Could not write icon {}: {error}", icon.display()))?;
    fs::write(desktop, entry).map_err(|error| format!("Could not write desktop entry {}: {error}", desktop.display()))?;
    Ok(())
}

#[tauri::command]
pub fn get_desktop_integration(runtime: tauri::State<'_, DesktopIntegration>) -> Result<IntegrationStatus, String> {
    runtime.status()
}

#[tauri::command]
pub fn install_desktop_integration(runtime: tauri::State<'_, DesktopIntegration>) -> Result<IntegrationStatus, String> {
    let (desktop, icon, appimage) = runtime.paths()?.ok_or_else(|| "Desktop integration is only available for the AppImage".to_owned())?;
    write_integration(&desktop, &icon, appimage)?;
    let status = integration_status(&desktop, appimage)?;
    if status != IntegrationStatus::Integrated {
        return Err("The desktop entry was written but could not be verified".to_owned());
    }
    Ok(status)
}

pub fn check_startup(runtime: &DesktopIntegration) {
    if let Err(error) = runtime.status() {
        eprintln!("Could not check desktop integration: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    #[ignore = "requires gio and desktop-file-validate"]
    fn validate_real_launcher() {
        use std::os::unix::fs::PermissionsExt;
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let dir = std::env::temp_dir().join(format!("firemix-launch-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&dir).expect("directory");
        let executable = dir.join("Fire Mix $100%\\\".AppImage");
        let marker = dir.join("launched");
        fs::write(&executable, format!("#!/bin/sh\nprintf done > '{}'\n", marker.display())).expect("script");
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).expect("permissions");
        let desktop = dir.join("firemix.desktop");
        write_integration(&desktop, &dir.join("icon.png"), &executable).expect("install");
        assert!(std::process::Command::new("desktop-file-validate").arg(&desktop).status().expect("validate").success());
        let startup = dir.join("autostart").join(AUTOSTART_FILE);
        set_autostart(&startup, &desktop, true).expect("enable startup");
        assert!(std::process::Command::new("gio").arg("launch").arg(&startup).status().expect("launch").success());
        for _ in 0..100 {
            if marker.exists() { break; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(marker.exists(), "launcher did not execute target");
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn add_fix_and_verify_desktop_integration() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let dir = std::env::temp_dir().join(format!("firemix-desktop-{}-{nonce}", std::process::id()));
        let desktop = dir.join("applications/firemix.desktop");
        let icon = dir.join("icons/firemix.png");
        let appimage = Path::new("/home/user/Fire Mix $100%\\\".AppImage");
        assert_eq!(DesktopIntegration { appimage: None }.status().expect("non-AppImage"), IntegrationStatus::Unavailable);
        assert_eq!(integration_status(&desktop, appimage).expect("missing"), IntegrationStatus::Add);
        write_integration(&desktop, &icon, appimage).expect("install");
        assert_eq!(integration_status(&desktop, appimage).expect("installed"), IntegrationStatus::Integrated);
        assert_eq!(fs::read(&icon).expect("icon"), ICON);
        let moved = Path::new("/home/user/moved.AppImage");
        assert_eq!(integration_status(&desktop, moved).expect("moved"), IntegrationStatus::Fix);
        write_integration(&desktop, &icon, moved).expect("repair");
        assert_eq!(integration_status(&desktop, moved).expect("repaired"), IntegrationStatus::Integrated);
        fs::write(&desktop, "[Desktop Entry]\nType=Application\nExec=\"/home/user/moved.AppImage\" %U\n").expect("direct entry");
        assert_eq!(integration_status(&desktop, moved).expect("direct"), IntegrationStatus::Integrated);
        fs::write(&desktop, "not a desktop entry").expect("corrupt");
        assert_eq!(integration_status(&desktop, moved).expect("invalid"), IntegrationStatus::Fix);
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn startup_tracks_launcher_and_preserves_unmanaged_entries() {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let dir = std::env::temp_dir().join(format!("firemix-autostart-{}-{nonce}", std::process::id()));
        let desktop = dir.join("applications/firemix.desktop");
        let other = dir.join("applications/FireMix.desktop");
        let startup = dir.join("config/autostart").join(AUTOSTART_FILE);
        let icon = dir.join("icon.png");
        assert_eq!(find_launcher(&[desktop.clone(), other.clone()]).expect("no launcher"), None);
        write_integration(&desktop, &icon, Path::new("/old/FireMix.AppImage")).expect("install");
        assert_eq!(find_launcher(&[desktop.clone(), other]).expect("find launcher"), Some(desktop.clone()));
        assert!(!autostart_enabled(&startup, &desktop).expect("initially disabled"));
        assert!(set_autostart(&startup, &desktop, true).expect("enable"));
        assert!(autostart_enabled(&startup, &desktop).expect("enabled"));
        write_integration(&desktop, &icon, Path::new("/new/FireMix.AppImage")).expect("repair");
        assert_eq!(integration_status(&startup, Path::new("/new/FireMix.AppImage")).expect("updated"), IntegrationStatus::Integrated);
        assert!(!set_autostart(&startup, &desktop, false).expect("disable"));
        assert!(!autostart_enabled(&startup, &desktop).expect("disabled"));
        fs::write(&startup, "unmanaged").expect("unmanaged entry");
        assert!(set_autostart(&startup, &desktop, true).is_err());
        assert!(set_autostart(&startup, &desktop, false).is_err());
        assert_eq!(fs::read_to_string(&startup).expect("preserved"), "unmanaged");
        fs::remove_dir_all(dir).expect("cleanup");
    }
}
