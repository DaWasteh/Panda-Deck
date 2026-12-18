use std::collections::HashMap;
use std::fs;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use image::RgbaImage;
use panda_deck_core::{SdkInputEvent, SdkSlotOverride};
use panda_deck_hid::DialStripLayout;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;
use tungstenite::{accept, Message, WebSocket};

#[derive(Debug, Error)]
pub enum SdkHostError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredSdkAction {
    pub uuid: String,
    pub name: String,
    pub tooltip: String,
    pub controllers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredSdkPlugin {
    pub uuid: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub code_path: String,
    pub root_dir: PathBuf,
    pub actions: Vec<DiscoveredSdkAction>,
    pub linux_supported: bool,
}

#[derive(Debug, Clone)]
pub struct SdkHostSnapshot {
    pub listen_port: u16,
    pub discovered_plugins: Vec<DiscoveredSdkPlugin>,
    pub connected_plugin_uuids: Vec<String>,
    pub slot_overrides: HashMap<String, SdkSlotOverride>,
    pub plugin_logs: Vec<String>,
}

enum OutboundEvent {
    SendToPlugin { plugin_uuid: String, payload: Value },
    Shutdown,
}

/// Elgato Stream Deck SDK v2-compatible local WebSocket plugin host.
pub struct SdkPluginHost {
    listen_port: u16,
    plugins: Arc<RwLock<Vec<DiscoveredSdkPlugin>>>,
    connected: Arc<RwLock<HashMap<String, Sender<Value>>>>,
    overrides: Arc<RwLock<HashMap<String, SdkSlotOverride>>>,
    logs: Arc<RwLock<Vec<String>>>,
    children: Arc<RwLock<Vec<Child>>>,
    shutdown_tx: Sender<OutboundEvent>,
    accept_thread: Option<JoinHandle<()>>,
}

impl SdkPluginHost {
    pub fn start(plugins_dir: &Path) -> Result<Self, SdkHostError> {
        let discovered = scan_sdk_plugins(plugins_dir);
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let listen_port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;

        let plugins = Arc::new(RwLock::new(discovered));
        let connected = Arc::new(RwLock::new(HashMap::new()));
        let overrides = Arc::new(RwLock::new(HashMap::new()));
        let logs = Arc::new(RwLock::new(Vec::new()));
        let children = Arc::new(RwLock::new(Vec::new()));
        let (shutdown_tx, shutdown_rx) = mpsc::channel::<OutboundEvent>();

        let conn_bg = Arc::clone(&connected);
        let ov_bg = Arc::clone(&overrides);
        let logs_bg = Arc::clone(&logs);

        let accept_thread = thread::spawn(move || {
            host_accept_loop(listener, shutdown_rx, conn_bg, ov_bg, logs_bg);
        });

        Ok(Self {
            listen_port,
            plugins,
            connected,
            overrides,
            logs,
            children,
            shutdown_tx,
            accept_thread: Some(accept_thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.listen_port
    }

    pub fn rescan_plugins(&self, plugins_dir: &Path) {
        let list = scan_sdk_plugins(plugins_dir);
        if let Ok(mut g) = self.plugins.write() {
            *g = list;
        }
    }

    /// Launches any Linux-executable `.sdPlugin` binaries found in the plugin catalog.
    pub fn launch_linux_plugins(&self) {
        let list = self.plugins.read().map(|g| g.clone()).unwrap_or_default();
        for p in list {
            if !p.linux_supported || p.code_path.is_empty() {
                continue;
            }
            let exe = p.root_dir.join(&p.code_path);
            if !exe.is_file() {
                continue;
            }
            let info_json = json!({
                "application": {
                    "font": "DejaVu Sans",
                    "language": "en",
                    "platform": "linux",
                    "platformVersion": "ubuntu",
                    "version": "6.5.0"
                },
                "plugin": {
                    "uuid": p.uuid,
                    "version": p.version
                },
                "devices": [{
                    "id": "panda-deck-plus",
                    "name": "Stream Deck +",
                    "size": { "columns": 4, "rows": 2 },
                    "type": 7
                }]
            });
            let cmd_res = if p.code_path.ends_with(".js") {
                Command::new("node")
                    .arg(&exe)
                    .args([
                        "-port",
                        &self.listen_port.to_string(),
                        "-pluginUUID",
                        &p.uuid,
                        "-registerEvent",
                        "registerPlugin",
                        "-info",
                        &info_json.to_string(),
                    ])
                    .spawn()
            } else {
                Command::new(&exe)
                    .args([
                        "-port",
                        &self.listen_port.to_string(),
                        "-pluginUUID",
                        &p.uuid,
                        "-registerEvent",
                        "registerPlugin",
                        "-info",
                        &info_json.to_string(),
                    ])
                    .spawn()
            };
            if let Ok(child) = cmd_res {
                if let Ok(mut ch) = self.children.write() {
                    ch.push(child);
                }
            }
        }
    }

    pub fn send_key_event(
        &self,
        plugin_uuid: &str,
        action_uuid: &str,
        context: &str,
        down: bool,
        settings: &Value,
    ) {
        let ev = if down { "keyDown" } else { "keyUp" };
        let msg = json!({
            "event": ev,
            "action": action_uuid,
            "context": context,
            "device": "panda-deck-plus",
            "payload": {
                "settings": settings,
                "coordinates": { "column": 0, "row": 0 },
                "isInMultiAction": false
            }
        });
        let _ = self.shutdown_tx.send(OutboundEvent::SendToPlugin {
            plugin_uuid: plugin_uuid.to_string(),
            payload: msg,
        });
    }

    pub fn send_dial_event(
        &self,
        plugin_uuid: &str,
        action_uuid: &str,
        context: &str,
        event: SdkInputEvent,
        settings: &Value,
    ) {
        let msg = match event {
            SdkInputEvent::DialRotate(ticks) => json!({
                "event": "dialRotate",
                "action": action_uuid,
                "context": context,
                "device": "panda-deck-plus",
                "payload": {
                    "settings": settings,
                    "controller": "Encoder",
                    "ticks": ticks,
                    "pressed": false
                }
            }),
            SdkInputEvent::DialDown => json!({
                "event": "dialDown",
                "action": action_uuid,
                "context": context,
                "device": "panda-deck-plus",
                "payload": {
                    "settings": settings,
                    "controller": "Encoder"
                }
            }),
            SdkInputEvent::DialUp => json!({
                "event": "dialUp",
                "action": action_uuid,
                "context": context,
                "device": "panda-deck-plus",
                "payload": {
                    "settings": settings,
                    "controller": "Encoder"
                }
            }),
        };
        let _ = self.shutdown_tx.send(OutboundEvent::SendToPlugin {
            plugin_uuid: plugin_uuid.to_string(),
            payload: msg,
        });
    }

    pub fn send_touch_event(
        &self,
        plugin_uuid: &str,
        action_uuid: &str,
        context: &str,
        pos: (u16, u16),
        long_press: bool,
        settings: &Value,
    ) {
        let (x, y) = pos;
        let msg = json!({
            "event": "touchTap",
            "action": action_uuid,
            "context": context,
            "device": "panda-deck-plus",
            "payload": {
                "settings": settings,
                "controller": "Encoder",
                "tapPos": [x, y],
                "hold": long_press
            }
        });
        let _ = self.shutdown_tx.send(OutboundEvent::SendToPlugin {
            plugin_uuid: plugin_uuid.to_string(),
            payload: msg,
        });
    }

    pub fn snapshot(&self) -> SdkHostSnapshot {
        SdkHostSnapshot {
            listen_port: self.listen_port,
            discovered_plugins: self.plugins.read().map(|g| g.clone()).unwrap_or_default(),
            connected_plugin_uuids: self
                .connected
                .read()
                .map(|g| g.keys().cloned().collect())
                .unwrap_or_default(),
            slot_overrides: self.overrides.read().map(|g| g.clone()).unwrap_or_default(),
            plugin_logs: self.logs.read().map(|g| g.clone()).unwrap_or_default(),
        }
    }
}

impl Drop for SdkPluginHost {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(OutboundEvent::Shutdown);
        if let Some(h) = self.accept_thread.take() {
            let _ = h.join();
        }
        if let Ok(mut ch) = self.children.write() {
            for mut child in ch.drain(..) {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

fn host_accept_loop(
    listener: TcpListener,
    rx: Receiver<OutboundEvent>,
    connected: Arc<RwLock<HashMap<String, Sender<Value>>>>,
    overrides: Arc<RwLock<HashMap<String, SdkSlotOverride>>>,
    logs: Arc<RwLock<Vec<String>>>,
) {
    loop {
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                OutboundEvent::Shutdown => return,
                OutboundEvent::SendToPlugin {
                    plugin_uuid,
                    payload,
                } => {
                    if let Ok(map) = connected.read() {
                        if let Some(tx) = map.get(&plugin_uuid) {
                            let _ = tx.send(payload);
                        }
                    }
                }
            }
        }

        match listener.accept() {
            Ok((stream, _)) => {
                let conn_c = Arc::clone(&connected);
                let ov_c = Arc::clone(&overrides);
                let logs_c = Arc::clone(&logs);
                thread::spawn(move || handle_plugin_ws(stream, conn_c, ov_c, logs_c));
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
}

fn handle_plugin_ws(
    stream: TcpStream,
    connected: Arc<RwLock<HashMap<String, Sender<Value>>>>,
    overrides: Arc<RwLock<HashMap<String, SdkSlotOverride>>>,
    logs: Arc<RwLock<Vec<String>>>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(25)));
    let Ok(mut ws) = accept(stream) else {
        return;
    };
    let (out_tx, out_rx) = mpsc::channel::<Value>();
    let mut registered_uuid: Option<String> = None;

    loop {
        while let Ok(val) = out_rx.try_recv() {
            if ws.send(Message::Text(val.to_string().into())).is_err() {
                break;
            }
        }

        match ws.read() {
            Ok(Message::Text(txt)) => {
                if let Ok(msg) = serde_json::from_str::<Value>(&txt) {
                    process_plugin_message(
                        &msg,
                        &out_tx,
                        &mut registered_uuid,
                        &connected,
                        &overrides,
                        &logs,
                    );
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(ref e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }

    if let Some(uuid) = registered_uuid {
        if let Ok(mut map) = connected.write() {
            map.remove(&uuid);
        }
    }
}

fn process_plugin_message(
    msg: &Value,
    out_tx: &Sender<Value>,
    registered_uuid: &mut Option<String>,
    connected: &Arc<RwLock<HashMap<String, Sender<Value>>>>,
    overrides: &Arc<RwLock<HashMap<String, SdkSlotOverride>>>,
    logs: &Arc<RwLock<Vec<String>>>,
) {
    let ev = msg.get("event").and_then(|v| v.as_str()).unwrap_or("");
    let context = msg.get("context").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let payload = msg.get("payload").unwrap_or(&Value::Null);

    match ev {
        "registerPlugin" => {
            if let Some(uuid) = msg.get("uuid").and_then(|v| v.as_str()) {
                *registered_uuid = Some(uuid.to_string());
                if let Ok(mut map) = connected.write() {
                    map.insert(uuid.to_string(), out_tx.clone());
                }
                push_log(logs, format!("SDK plugin registered: {uuid}"));
            }
        }
        "setTitle" => {
            if !context.is_empty() {
                let title = payload.get("title").and_then(|v| v.as_str()).map(|s| s.to_string());
                if let Ok(mut ov) = overrides.write() {
                    let entry = ov.entry(context).or_default();
                    entry.title = title;
                }
            }
        }
        "setState" => {
            if !context.is_empty() {
                let state = payload.get("state").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
                if let Ok(mut ov) = overrides.write() {
                    ov.entry(context).or_default().state = state;
                }
            }
        }
        "setImage" => {
            if !context.is_empty() {
                if let Some(data_uri) = payload.get("image").and_then(|v| v.as_str()) {
                    if let Some(img) = decode_data_uri_image(data_uri) {
                        if let Ok(mut ov) = overrides.write() {
                            ov.entry(context).or_default().image = Some(Arc::new(img));
                        }
                    }
                }
            }
        }
        "setFeedback" => {
            if !context.is_empty() {
                if let Ok(mut ov) = overrides.write() {
                    let entry = ov.entry(context).or_default();
                    if let Some(t) = payload.get("title").and_then(|v| v.as_str()) {
                        entry.strip_title = Some(t.to_string());
                    }
                    if let Some(v) = payload.get("value").and_then(|v| v.as_str()) {
                        entry.strip_value = Some(v.to_string());
                    } else if let Some(v) = payload.get("value").and_then(|v| v.as_f64()) {
                        entry.strip_value = Some(format!("{v:.0}"));
                    }
                    if let Some(ind) = payload
                        .get("indicator")
                        .and_then(|i| i.get("value").or(Some(i)))
                        .and_then(|v| v.as_f64())
                    {
                        entry.strip_indicator = Some((ind as f32 / 100.0).clamp(0.0, 1.0));
                    }
                }
            }
        }
        "setFeedbackLayout" => {
            if !context.is_empty() {
                let lay_str = payload.get("layout").and_then(|v| v.as_str()).unwrap_or("$X1");
                let layout = match lay_str {
                    "$A0" => DialStripLayout::MediaCard,
                    "$A1" | "$B2" => DialStripLayout::DualValue,
                    "$B1" => DialStripLayout::MeterBar,
                    "$C1" => DialStripLayout::CameraParam,
                    _ => DialStripLayout::StackCard,
                };
                if let Ok(mut ov) = overrides.write() {
                    ov.entry(context).or_default().strip_layout = Some(layout);
                }
            }
        }
        "logMessage" => {
            if let Some(m) = payload.get("message").and_then(|v| v.as_str()) {
                push_log(logs, format!("[SDK] {m}"));
            }
        }
        _ => {}
    }
}

/// Scans `~/.config/panda-deck/plugins` for `.sdPlugin` directories & parses their `manifest.json`.
pub fn scan_sdk_plugins(plugins_dir: &Path) -> Vec<DiscoveredSdkPlugin> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(plugins_dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("manifest.json");
        if !manifest_path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')) else {
            continue;
        };
        let uuid = json
            .get("UUID")
            .and_then(|v| v.as_str())
            .unwrap_or_else(|| {
                dir.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("plugin")
            })
            .to_string();
        let name = json
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or(&uuid)
            .to_string();
        let version = json
            .get("Version")
            .and_then(|v| v.as_str())
            .unwrap_or("1.0")
            .to_string();
        let author = json
            .get("Author")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string();
        let description = json
            .get("Description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let code_path = json
            .get("CodePathLin")
            .or_else(|| json.get("CodePath"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let linux_supported = json
            .get("OS")
            .and_then(|o| o.as_array())
            .map(|arr| {
                arr.iter().any(|item| {
                    item.get("Platform")
                        .and_then(|p| p.as_str())
                        .map(|p| p.eq_ignore_ascii_case("linux"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false)
            || code_path.ends_with(".js")
            || (!code_path.ends_with(".exe") && dir.join(&code_path).is_file());

        let actions = json
            .get("Actions")
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|a| DiscoveredSdkAction {
                        uuid: a.get("UUID").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        name: a.get("Name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        tooltip: a.get("Tooltip").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        controllers: a
                            .get("Controllers")
                            .and_then(|c| c.as_array())
                            .map(|cs| {
                                cs.iter()
                                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                    .collect()
                            })
                            .unwrap_or_else(|| vec!["Keypad".to_string()]),
                    })
                    .collect()
            })
            .unwrap_or_default();

        out.push(DiscoveredSdkPlugin {
            uuid,
            name,
            version,
            author,
            description,
            code_path,
            root_dir: dir,
            actions,
            linux_supported,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn decode_data_uri_image(uri: &str) -> Option<RgbaImage> {
    let b64 = uri.split("base64,").nth(1)?;
    let bytes = BASE64.decode(b64.trim()).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    Some(img.to_rgba8())
}

fn push_log(logs: &Arc<RwLock<Vec<String>>>, line: String) {
    if let Ok(mut g) = logs.write() {
        if g.len() >= 100 {
            g.remove(0);
        }
        g.push(line);
    }
}

/// Kept for clean unused warning suppression when unused in downstream tests.
pub fn _ws_helper(_: &mut WebSocket<TcpStream>) {}
