use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State as AxumState};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde::{Deserialize, Serialize};
use tauri::State;
use tokio::sync::{broadcast, oneshot};

const PORT: u16 = 17890;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteLabelColor {
    pub background: String,
    pub color: String,
}

impl RemoteLabelColor {
    fn is_valid_hex(value: &str) -> bool {
        let bytes = value.as_bytes();
        bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
    }

    fn is_valid(&self) -> bool {
        Self::is_valid_hex(&self.background) && Self::is_valid_hex(&self.color)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteChannel {
    pub index: usize,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_color: Option<RemoteLabelColor>,
    pub connected: bool,
    pub fader_db: Option<f32>,
    pub peaks_db: Vec<Option<f32>>,
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
    pub pfm: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteBus {
    pub name: String,
    pub stereo: bool,
    pub selectable: bool,
    pub has_destination: bool,
    pub hide_unused: bool,
    pub master_db: Option<f32>,
    pub master_peaks_db: Vec<Option<f32>>,
    pub channels: Vec<RemoteChannel>,
}

#[derive(Clone, Debug, Serialize)]
struct BusTab {
    index: usize,
    name: String,
    has_destination: bool,
}

#[derive(Clone)]
struct Device {
    node: String,
    buses: Vec<RemoteBus>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RemoteAction {
    Master { value: Option<f32> },
    Fader { channel: usize, value: Option<f32> },
    Pan { channel: usize, value: f32 },
    Mute { channel: usize, value: bool },
    Solo { channel: usize, value: bool },
    Pfm { channel: usize, value: bool },
}

#[derive(Clone, Debug, Serialize)]
pub struct RemoteControl {
    node: String,
    bus: usize,
    action: RemoteAction,
}

type Emitter = Arc<dyn Fn(RemoteControl) -> Result<(), String> + Send + Sync>;

struct Shared {
    devices: Mutex<HashMap<String, Device>>,
    open_nodes: Mutex<HashMap<String, String>>,
    updates: broadcast::Sender<String>,
    emitter: Emitter,
    enabled: AtomicBool,
}

pub struct RemoteServer {
    shared: Arc<Shared>,
    running: tokio::sync::Mutex<Option<(oneshot::Sender<()>, tauri::async_runtime::JoinHandle<()>)>>,
}

impl RemoteServer {
    pub fn new<F>(emitter: F) -> Self
    where
        F: Fn(RemoteControl) -> Result<(), String> + Send + Sync + 'static,
    {
        let (updates, _) = broadcast::channel(256);
        Self {
            shared: Arc::new(Shared {
                devices: Mutex::new(HashMap::new()), open_nodes: Mutex::new(HashMap::new()),
                updates, emitter: Arc::new(emitter), enabled: AtomicBool::new(false),
            }),
            running: tokio::sync::Mutex::new(None),
        }
    }

    pub async fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        let mut running = self.running.lock().await;
        if enabled && running.is_some() && !self.is_enabled() {
            if let Some((_, task)) = running.take() {
                task.await.map_err(|error| format!("Remote server task failed: {error}"))?;
            }
        }
        if enabled && running.is_none() {
            let listener = tokio::net::TcpListener::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT))
                .await.map_err(|error| format!("Could not start remote server on port {PORT}: {error}"))?;
            let (stop, receiver) = oneshot::channel();
            let router = Router::new()
                .route("/", get(index))
                .route("/theme.css", get(theme_css))
                .route("/ws/{guid}/{bus}", get(websocket))
                .with_state(self.shared.clone());
            self.shared.enabled.store(true, Ordering::Release);
            let shared = self.shared.clone();
            let task = tauri::async_runtime::spawn(async move {
                if let Err(error) = axum::serve(listener, router)
                    .with_graceful_shutdown(async { let _ = receiver.await; }).await {
                    eprintln!("Remote server stopped: {error}");
                }
                shared.enabled.store(false, Ordering::Release);
                let _ = shared.updates.send(String::new());
            });
            *running = Some((stop, task));
        } else if !enabled {
            if let Some((stop, task)) = running.take() {
                self.shared.enabled.store(false, Ordering::Release);
                let _ = self.shared.updates.send(String::new());
                let _ = stop.send(());
                task.await.map_err(|error| format!("Could not stop remote server: {error}"))?;
            }
        }
        Ok(())
    }

    pub fn is_enabled(&self) -> bool {
        self.shared.enabled.load(Ordering::Acquire)
    }

    pub fn open(&self, node: &str, guid: &str) -> Result<(), String> {
        self.shared.open_nodes.lock().map_err(|error| format!("Remote window lock failed: {error}"))?
            .insert(node.to_owned(), guid.to_owned());
        Ok(())
    }

    pub fn forget(&self, node: &str) {
        match self.shared.open_nodes.lock() {
            Ok(mut nodes) => { nodes.remove(node); }
            Err(error) => eprintln!("Could not remove remote window: {error}"),
        }
        match self.shared.devices.lock() {
            Ok(mut devices) => {
                devices.retain(|_, device| device.node != node);
                let _ = self.shared.updates.send(node.to_owned());
            }
            Err(error) => eprintln!("Could not remove remote device: {error}"),
        }
    }
}

async fn index() -> Html<&'static str> {
    Html(include_str!("remote.html"))
}

async fn theme_css() -> Response {
    match crate::settings::selected_theme_css() {
        Ok(css) => ([(CONTENT_TYPE, "text/css; charset=utf-8"), (CACHE_CONTROL, "no-store")], css).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error).into_response(),
    }
}

async fn websocket(
    AxumState(shared): AxumState<Arc<Shared>>,
    Path((guid, bus)): Path<(String, usize)>,
    ws: WebSocketUpgrade,
) -> Response {
    match snapshot(&shared, &guid, bus) {
        Ok(_) => ws.on_upgrade(move |socket| handle_socket(shared, guid, bus, socket)),
        Err(error) => (StatusCode::NOT_FOUND, error).into_response(),
    }
}

fn snapshot(shared: &Shared, guid: &str, bus: usize) -> Result<(String, RemoteBus, Vec<BusTab>), String> {
    if !shared.enabled.load(Ordering::Acquire) {
        return Err("Remote server is disabled".to_owned());
    }
    let devices = shared.devices.lock().map_err(|error| format!("Remote state lock failed: {error}"))?;
    let device = devices.get(guid).ok_or("Device window is not open")?;
    let state = device.buses.get(bus).filter(|state| state.selectable).ok_or("Mixer bus is not available")?;
    let tabs = device.buses.iter().enumerate().filter(|(_, entry)| entry.selectable)
        .map(|(index, entry)| BusTab { index, name: entry.name.clone(), has_destination: entry.has_destination }).collect();
    Ok((device.node.clone(), state.clone(), tabs))
}

fn validate_action(bus: &RemoteBus, action: &RemoteAction) -> Result<(), String> {
    let (channel, valid) = match action {
        RemoteAction::Master { value } => (None, value.is_none_or(|v| v.is_finite() && (-59.9..=6.0).contains(&v))),
        RemoteAction::Fader { channel, value } => (Some(*channel), value.is_none_or(|v| v.is_finite() && (-59.9..=6.0).contains(&v))),
        RemoteAction::Pan { channel, value } => (Some(*channel), bus.stereo && value.is_finite() && (-1.0..=1.0).contains(value)),
        RemoteAction::Mute { channel, .. } | RemoteAction::Solo { channel, .. } | RemoteAction::Pfm { channel, .. } => (Some(*channel), true),
    };
    if !valid || channel.is_some_and(|index| !bus.channels.iter().any(|entry| entry.index == index)) {
        return Err("Invalid mixer action".to_owned());
    }
    Ok(())
}

async fn handle_socket(shared: Arc<Shared>, guid: String, bus: usize, mut socket: WebSocket) {
    let mut updates = shared.updates.subscribe();
    loop {
        let (node, state, tabs) = match snapshot(&shared, &guid, bus) {
            Ok(value) => value,
            Err(error) => {
                let _ = socket.send(Message::Text(serde_json::json!({"error": error}).to_string().into())).await;
                break;
            }
        };
        if socket.send(Message::Text(serde_json::json!({"state": state, "tabs": tabs}).to_string().into())).await.is_err() {
            break;
        }
        loop {
            tokio::select! {
                update = updates.recv() => match update {
                    Ok(changed) if changed == node || changed.is_empty() => break,
                    Ok(_) => {},
                    Err(broadcast::error::RecvError::Lagged(_)) => break,
                    Err(_) => return,
                },
                incoming = socket.recv() => match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let result = serde_json::from_str::<RemoteAction>(&text)
                            .map_err(|error| format!("Invalid action: {error}"))
                            .and_then(|action| {
                                let (node, state, _) = snapshot(&shared, &guid, bus)?;
                                validate_action(&state, &action)?;
                                (shared.emitter)(RemoteControl { node, bus, action })
                            });
                        if let Err(error) = result {
                            if socket.send(Message::Text(serde_json::json!({"error": error}).to_string().into())).await.is_err() { return; }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                    _ => {}
                }
            }
        }
    }
}

#[tauri::command]
pub fn publish_remote_buses(server: State<'_, Arc<RemoteServer>>, guid: String, node: String, buses: Vec<RemoteBus>) -> Result<bool, String> {
    if guid.is_empty() {
        return Err("Remote device must be available".to_owned());
    }
    if buses.iter().flat_map(|bus| &bus.channels)
        .filter_map(|channel| channel.label_color.as_ref())
        .any(|color| !color.is_valid())
    {
        return Err("Invalid remote label color".to_owned());
    }
    let open_nodes = server.shared.open_nodes.lock().map_err(|error| format!("Remote window lock failed: {error}"))?;
    if open_nodes.get(&node) != Some(&guid) {
        return Err("Device window is not open".to_owned());
    }
    let mut devices = server.shared.devices.lock().map_err(|error| format!("Remote state lock failed: {error}"))?;
    if buses.is_empty() {
        devices.remove(&guid);
    } else {
        devices.insert(guid, Device { node: node.clone(), buses });
    }
    let _ = server.shared.updates.send(node);
    // Tells the window whether any client is watching, so it can slow down meter publishing.
    Ok(server.shared.updates.receiver_count() > 0)
}

#[tauri::command]
pub async fn remote_url(server: State<'_, Arc<RemoteServer>>, guid: String, bus: usize) -> Result<Option<String>, String> {
    if !server.is_enabled() {
        return Ok(None);
    }
    snapshot(&server.shared, &guid, bus)?;
    let ip = lan_address()?;
    Ok(Some(format!("http://{ip}:{PORT}/?device={guid}&bus={bus}")))
}

fn lan_address() -> Result<Ipv4Addr, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|error| format!("Could not determine LAN address: {error}"))?;
    if socket.connect("192.0.2.1:9").is_ok()
        && let Ok(std::net::SocketAddr::V4(address)) = socket.local_addr()
        && !address.ip().is_loopback() && !address.ip().is_unspecified()
    {
        return Ok(*address.ip());
    }
    let interfaces = if_addrs::get_if_addrs().map_err(|error| format!("Could not enumerate network interfaces: {error}"))?;
    interfaces.into_iter().find_map(|interface| match interface.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() => Some(ip),
        _ => None,
    }).ok_or_else(|| "No LAN address is available".to_owned())
}

#[tauri::command]
pub fn remote_server_running(server: State<'_, Arc<RemoteServer>>) -> bool {
    server.is_enabled()
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio::time::{Duration, timeout};
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    fn bus(name: &str) -> RemoteBus {
        RemoteBus {
            name: name.to_owned(), stereo: true, selectable: true, master_db: Some(0.0), master_peaks_db: vec![Some(-8.0), None],
            has_destination: true, hide_unused: false,
            channels: vec![RemoteChannel {
                index: 0, name: "Input".to_owned(),
                label_color: Some(RemoteLabelColor { background: "#8b1e2d".to_owned(), color: "#ffe8eb".to_owned() }),
                fader_db: Some(-12.0), peaks_db: vec![Some(-20.0)],
                connected: true,
                pan: 0.0, muted: false, solo: false, pfm: false,
            }],
        }
    }

    #[test]
    fn invalid_label_colors_are_rejected() {
        assert!(RemoteLabelColor { background: "#8b1e2d".to_owned(), color: "#ffe8eb".to_owned() }.is_valid());
        assert!(!RemoteLabelColor { background: "red".to_owned(), color: "#ffe8eb".to_owned() }.is_valid());
        assert!(!RemoteLabelColor { background: "#8b1e2d".to_owned(), color: "#fff".to_owned() }.is_valid());
    }

    #[test]
    fn invalid_actions_are_rejected() {
        let state = bus("Mix");
        assert!(validate_action(&state, &RemoteAction::Fader { channel: 0, value: None }).is_ok());
        assert!(validate_action(&state, &RemoteAction::Fader { channel: 1, value: Some(0.0) }).is_err());
        assert!(validate_action(&state, &RemoteAction::Master { value: Some(12.0) }).is_err());
        assert!(validate_action(&state, &RemoteAction::Pan { channel: 0, value: f32::NAN }).is_err());
        let mut mono = state;
        mono.stereo = false;
        assert!(validate_action(&mono, &RemoteAction::Pan { channel: 0, value: 0.0 }).is_err());
    }

    #[tokio::test]
    async fn websocket_routes_actions_and_tracks_open_device() {
        let (actions, mut received) = tokio::sync::mpsc::unbounded_channel();
        let server = RemoteServer::new(move |action| actions.send(action).map_err(|error| error.to_string()));
        server.shared.enabled.store(true, Ordering::Release);
        server.open("/dev/fw1", "device-guid").expect("register window");
        server.shared.devices.lock().expect("lock").insert("device-guid".to_owned(), Device {
            node: "/dev/fw1".to_owned(), buses: vec![bus("First"), bus("Second")],
        });
        let router = Router::new().route("/ws/{guid}/{bus}", get(websocket)).with_state(server.shared.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let address = listener.local_addr().expect("address");
        let task = tokio::spawn(async move { axum::serve(listener, router).await.expect("serve") });
        let (mut client, _) = tokio_tungstenite::connect_async(format!("ws://{address}/ws/device-guid/1"))
            .await.expect("connect");
        let first = timeout(Duration::from_secs(2), client.next()).await.expect("snapshot timeout")
            .expect("snapshot").expect("websocket").into_text().expect("text");
        let first: serde_json::Value = serde_json::from_str(&first).expect("json");
        assert_eq!(first["state"]["name"], "Second");
        assert_eq!(first["state"]["hide_unused"], false);
        assert_eq!(first["state"]["channels"][0]["connected"], true);
        assert_eq!(first["state"]["channels"][0]["label_color"]["background"], "#8b1e2d");
        assert_eq!(first["state"]["channels"][0]["label_color"]["color"], "#ffe8eb");
        assert_eq!(first["state"]["channels"][0]["peaks_db"][0], -20.0);
        assert_eq!(first["state"]["master_peaks_db"][0], -8.0);
        assert!(first["state"]["master_peaks_db"][1].is_null());
        assert_eq!(first["tabs"].as_array().expect("tabs").len(), 2);
        assert_eq!(first["tabs"][0]["has_destination"], true);
        let (mut other, _) = tokio_tungstenite::connect_async(format!("ws://{address}/ws/device-guid/0"))
            .await.expect("connect second client");
        let initial_other = timeout(Duration::from_secs(2), other.next()).await.expect("snapshot timeout")
            .expect("snapshot").expect("websocket").into_text().expect("text");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&initial_other).expect("json")["state"]["name"], "First");

        client.send(ClientMessage::Text(r#"{"type":"fader","channel":0,"value":-6}"#.into())).await.expect("send");
        let action = timeout(Duration::from_secs(2), received.recv()).await.expect("action timeout").expect("action");
        assert_eq!(action.node, "/dev/fw1");
        assert_eq!(action.bus, 1);
        assert!(matches!(action.action, RemoteAction::Fader { channel: 0, value: Some(-6.0) }));

        client.send(ClientMessage::Text(r#"{"type":"fader","channel":1,"value":-6}"#.into())).await.expect("send invalid");
        let invalid = timeout(Duration::from_secs(2), client.next()).await.expect("error timeout")
            .expect("error").expect("websocket").into_text().expect("text");
        assert!(invalid.contains("Invalid mixer action"));
        assert!(received.try_recv().is_err());

        server.shared.devices.lock().expect("lock").get_mut("device-guid").expect("device").buses[1].master_db = Some(-3.0);
        server.shared.devices.lock().expect("lock").get_mut("device-guid").expect("device").buses[1].channels[0].peaks_db[0] = Some(-6.0);
        server.shared.updates.send("/dev/fw1".to_owned()).expect("broadcast");
        let update = timeout(Duration::from_secs(2), client.next()).await.expect("update timeout")
            .expect("update").expect("websocket").into_text().expect("text");
        let update: serde_json::Value = serde_json::from_str(&update).expect("json");
        assert_eq!(update["state"]["master_db"], -3.0);
        assert_eq!(update["state"]["channels"][0]["peaks_db"][0], -6.0);
        let other_update = timeout(Duration::from_secs(2), other.next()).await.expect("update timeout")
            .expect("update").expect("websocket").into_text().expect("text");
        let other_update: serde_json::Value = serde_json::from_str(&other_update).expect("json");
        assert_eq!(other_update["state"]["name"], "First");
        assert_eq!(other_update["state"]["master_db"], 0.0);

        server.shared.enabled.store(false, Ordering::Release);
        server.shared.updates.send(String::new()).expect("broadcast shutdown");
        let closed = timeout(Duration::from_secs(2), client.next()).await.expect("close timeout")
            .expect("message").expect("websocket").into_text().expect("text");
        assert!(closed.contains("Remote server is disabled"));
        let closed_other = timeout(Duration::from_secs(2), other.next()).await.expect("close timeout")
            .expect("message").expect("websocket").into_text().expect("text");
        assert!(closed_other.contains("Remote server is disabled"));
        server.shared.enabled.store(true, Ordering::Release);
        let (mut reconnected, _) = tokio_tungstenite::connect_async(format!("ws://{address}/ws/device-guid/1"))
            .await.expect("reconnect");
        timeout(Duration::from_secs(2), reconnected.next()).await.expect("snapshot timeout")
            .expect("snapshot").expect("websocket");
        server.forget("/dev/fw1");
        let closed = timeout(Duration::from_secs(2), reconnected.next()).await.expect("close timeout")
            .expect("message").expect("websocket").into_text().expect("text");
        assert!(closed.contains("Device window is not open"));
        assert!(snapshot(&server.shared, "device-guid", 1).is_err());
        task.abort();
    }
}
