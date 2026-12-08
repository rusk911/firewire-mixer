//! Hardware-agnostic control-surface support. The frontend publishes a generic
//! [`SurfaceContext`] for the focused window/tab and receives [`SurfaceCommand`]s back.

mod mackie;
mod midi;

use std::sync::Mutex;
use std::sync::mpsc::Sender;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Runtime, State};

pub use midi::{SurfaceDevice, list_devices};

pub const COMMAND_EVENT: &str = "surface-command";

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct SurfaceStrip {
    pub id: String,
    pub name: String,
    /// Fader position in dB; -60 or lower means -inf.
    pub fader_db: f32,
    /// -1.0 (left) ..= 1.0 (right); `None` when the strip has no pan.
    pub pan: Option<f32>,
    /// Aux send level in dB; `None` when the strip has no aux send.
    pub aux_db: Option<f32>,
    pub muted: bool,
    pub solo: bool,
    pub selected: bool,
    /// Peak level in dB.
    pub meter_db: Option<f32>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct SurfaceContext {
    pub strips: Vec<SurfaceStrip>,
    /// Bound to the surface master fader; when absent the master fader does nothing.
    #[serde(default)]
    pub master: Option<SurfaceStrip>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SurfaceAction {
    Fader { value_db: f32 },
    Aux { value_db: f32 },
    Pan { value: f32 },
    Mute { enabled: bool },
    Solo { enabled: bool },
    Select,
}

#[derive(Clone, Debug, Serialize)]
pub struct SurfaceCommand {
    pub owner: String,
    pub strip: String,
    #[serde(flatten)]
    pub action: SurfaceAction,
}

pub(crate) enum WorkerMessage {
    Context { owner: String, context: Option<SurfaceContext> },
    Stop,
}

struct Running {
    sender: Sender<WorkerMessage>,
    handle: std::thread::JoinHandle<()>,
}

#[derive(Default)]
pub struct SurfaceManager {
    running: Mutex<Option<Running>>,
    // Remembered so a worker restarted with another device starts with the current context.
    last_context: Mutex<Option<(String, SurfaceContext)>>,
}

impl SurfaceManager {
    pub fn start<R: Runtime>(&self, app: AppHandle<R>, device: &str) -> Result<(), String> {
        self.stop();
        let (sender, handle) = mackie::spawn(device, move |command| {
            if let Err(error) = app.emit(COMMAND_EVENT, command) {
                crate::debug_log::record("ERROR", "surface", format!("could not emit surface command: {error}"));
            }
        })?;
        if let Some((owner, context)) = self.last_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            let _ = sender.send(WorkerMessage::Context { owner, context: Some(context) });
        }
        *self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Running { sender, handle });
        Ok(())
    }

    pub fn stop(&self) {
        let running = self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(Running { sender, handle }) = running {
            let _ = sender.send(WorkerMessage::Stop);
            let _ = handle.join();
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    fn publish(&self, owner: String, context: Option<SurfaceContext>) {
        {
            let mut last = self.last_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &context {
                Some(context) => *last = Some((owner.clone(), context.clone())),
                None if last.as_ref().is_some_and(|(current, _)| *current == owner) => *last = None,
                None => {}
            }
        }
        if let Some(running) = self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
            let _ = running.sender.send(WorkerMessage::Context { owner, context });
        }
    }
}

#[tauri::command]
pub fn list_surface_devices() -> Result<Vec<SurfaceDevice>, String> {
    list_devices()
}

#[tauri::command]
pub fn surface_publish(
    manager: State<'_, std::sync::Arc<SurfaceManager>>,
    owner: String,
    context: Option<SurfaceContext>,
) {
    manager.publish(owner, context);
}
