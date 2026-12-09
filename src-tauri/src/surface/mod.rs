//! Hardware-agnostic control-surface support. The frontend publishes a generic
//! [`SurfaceContext`] for the selected mixer window/tab and receives [`SurfaceCommand`]s back.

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

#[derive(Clone)]
struct PublishedContext {
    window: String,
    owner: String,
    context: SurfaceContext,
}

#[derive(Default)]
pub struct SurfaceManager {
    running: Mutex<Option<Running>>,
    // Remembered so a worker restarted with another device starts with the current context.
    last_context: Mutex<Option<PublishedContext>>,
}

impl SurfaceManager {
    pub fn start<R: Runtime>(&self, app: AppHandle<R>, device: &str) -> Result<(), String> {
        self.stop();
        let (sender, handle) = mackie::spawn(device, move |command| {
            if let Err(error) = app.emit(COMMAND_EVENT, command) {
                crate::debug_log::record("ERROR", "surface", format!("could not emit surface command: {error}"));
            }
        })?;
        let last = self.last_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(published) = last.as_ref() {
            Self::send_context(&sender, published.owner.clone(), Some(published.context.clone()));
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

    fn send_context(sender: &Sender<WorkerMessage>, owner: String, context: Option<SurfaceContext>) {
        if let Err(error) = sender.send(WorkerMessage::Context { owner, context }) {
            crate::debug_log::record("ERROR", "surface", format!("could not publish surface context: {error}"));
        }
    }

    fn publish(&self, window: String, owner: String, context: Option<SurfaceContext>, focused: bool) {
        let mut last = self.last_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let is_owner = last.as_ref().is_some_and(|current| current.owner == owner && current.window == window);
        match &context {
            Some(context) if focused || is_owner || last.is_none() => {
                *last = Some(PublishedContext { window, owner: owner.clone(), context: context.clone() });
            }
            None if is_owner => *last = None,
            _ => return,
        }
        // Keep context selection and worker messages in the same order across windows.
        if let Some(running) = self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
            Self::send_context(&running.sender, owner, context);
        }
    }

    pub(crate) fn release_window(&self, window: &str) {
        let mut last = self.last_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if last.as_ref().is_some_and(|current| current.window == window) {
            if let Some(published) = last.take()
                && let Some(running) = self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            {
                Self::send_context(&running.sender, published.owner, None);
            }
        }
    }
}

#[tauri::command]
pub fn list_surface_devices() -> Result<Vec<SurfaceDevice>, String> {
    list_devices()
}

#[tauri::command]
pub fn surface_publish<R: Runtime>(
    window: tauri::WebviewWindow<R>,
    manager: State<'_, std::sync::Arc<SurfaceManager>>,
    owner: String,
    context: Option<SurfaceContext>,
    focused: bool,
) {
    manager.publish(window.label().to_owned(), owner, context, focused);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn context(name: &str) -> SurfaceContext {
        SurfaceContext {
            strips: vec![SurfaceStrip { name: name.to_owned(), ..SurfaceStrip::default() }],
            ..SurfaceContext::default()
        }
    }

    fn publish(manager: &SurfaceManager, window: &str, owner: &str, name: &str, focused: bool) {
        manager.publish(window.to_owned(), owner.to_owned(), Some(context(name)), focused);
    }

    #[test]
    fn background_updates_keep_owner_and_focused_mixer_takes_over() {
        let manager = SurfaceManager::default();
        publish(&manager, "first", "a", "initial", true);
        publish(&manager, "first", "a", "background update", false);
        publish(&manager, "second", "b", "other background", false);
        {
            let last = manager.last_context.lock().unwrap();
            let last = last.as_ref().unwrap();
            assert_eq!(last.owner, "a");
            assert_eq!(last.context, context("background update"));
        }

        publish(&manager, "second", "b", "focused", true);
        publish(&manager, "first", "a", "stale update", false);
        manager.publish("first".into(), "a".into(), None, false);
        let last = manager.last_context.lock().unwrap();
        let last = last.as_ref().unwrap();
        assert_eq!(last.owner, "b");
        assert_eq!(last.context, context("focused"));
    }

    #[test]
    fn closing_only_the_owning_window_releases_surface_and_notifies_worker() {
        let manager = SurfaceManager::default();
        let (sender, receiver) = mpsc::channel();
        *manager.running.lock().unwrap() = Some(Running {
            sender,
            handle: std::thread::spawn(|| {}),
        });
        publish(&manager, "first", "a", "initial", true);
        assert!(matches!(receiver.try_recv(), Ok(WorkerMessage::Context { owner, context: Some(_) }) if owner == "a"));

        manager.release_window("second");
        assert!(receiver.try_recv().is_err());
        manager.release_window("first");
        assert!(matches!(receiver.try_recv(), Ok(WorkerMessage::Context { owner, context: None }) if owner == "a"));
        assert!(manager.last_context.lock().unwrap().is_none());
        publish(&manager, "second", "b", "available", false);
        assert!(matches!(receiver.try_recv(), Ok(WorkerMessage::Context { owner, context: Some(_) }) if owner == "b"));
        manager.stop();
    }

    #[test]
    fn releasing_workspace_clears_only_matching_owner() {
        let manager = SurfaceManager::default();
        publish(&manager, "first", "a", "initial", true);
        manager.publish("second".into(), "a".into(), None, false);
        assert!(manager.last_context.lock().unwrap().is_some());
        manager.publish("first".into(), "a".into(), None, false);
        assert!(manager.last_context.lock().unwrap().is_none());
    }
}
