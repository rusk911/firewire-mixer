use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LINES: usize = 1200;
const MAX_FILE_BYTES: u64 = 1024 * 1024;

struct LogState {
    lines: VecDeque<String>,
    path: Option<PathBuf>,
}

static LOG: OnceLock<Mutex<LogState>> = OnceLock::new();

fn state() -> &'static Mutex<LogState> {
    LOG.get_or_init(|| Mutex::new(LogState { lines: VecDeque::new(), path: None }))
}

pub fn initialize() {
    let path = dirs::config_dir().map(|directory| directory.join("firemix").join("debug.log"));
    let mut previous = VecDeque::new();
    if let Some(path) = &path {
        if let Ok(file) = File::open(path) {
            previous.extend(BufReader::new(file).lines().map_while(Result::ok));
            while previous.len() > MAX_LINES {
                previous.pop_front();
            }
        }
        if let Some(directory) = path.parent() {
            let _ = fs::create_dir_all(directory);
        }
    }
    if let Ok(mut log) = state().lock() {
        log.lines = previous;
        log.path = path;
    }
    record("INFO", "app", format!(
        "FireMix {} starting on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    ));
}

pub fn record(level: &str, component: &str, message: impl AsRef<str>) {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let line = format!("{timestamp} {level} [{component}] {}", message.as_ref());
    let Ok(mut log) = state().lock() else { return };
    log.lines.push_back(line.clone());
    while log.lines.len() > MAX_LINES {
        log.lines.pop_front();
    }

    let Some(path) = log.path.as_ref() else { return };
    let file_size = fs::metadata(path).map(|metadata| metadata.len()).unwrap_or(0);
    if file_size > MAX_FILE_BYTES {
        if let Ok(mut file) = File::create(path) {
            for entry in &log.lines {
                let _ = writeln!(file, "{entry}");
            }
        }
    } else if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
}

pub fn contents() -> String {
    state()
        .lock()
        .map(|log| log.lines.iter().cloned().collect::<Vec<_>>().join("\n"))
        .unwrap_or_else(|_| "Debug log is unavailable: lock poisoned".to_owned())
}