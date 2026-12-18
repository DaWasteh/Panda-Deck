use std::collections::HashMap;
use std::net::TcpStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use panda_deck_core::{ObsAction, ObsRuntimeState, ObsSceneTarget};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tungstenite::{Message, WebSocket};
use uuid::Uuid;

enum ObsCmd {
    Configure {
        host: String,
        port: u16,
        password: String,
    },
    Execute(ObsAction, i8, Option<mpsc::Sender<Result<String, String>>>),
    Refresh(Option<mpsc::Sender<ObsRuntimeState>>),
    Shutdown,
}

/// Native OBS Studio WebSocket v5 client with SHA-256 challenge auth and live state synchronization.
pub struct ObsClient {
    tx: Sender<ObsCmd>,
    state: Arc<RwLock<ObsRuntimeState>>,
    worker: Option<JoinHandle<()>>,
}

impl ObsClient {
    pub fn new(host: String, port: u16, password: String) -> Self {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(RwLock::new(ObsRuntimeState::default()));
        let state_bg = Arc::clone(&state);

        let worker = thread::spawn(move || obs_worker_loop(rx, state_bg, host, port, password));
        Self {
            tx,
            state,
            worker: Some(worker),
        }
    }

    pub fn state(&self) -> ObsRuntimeState {
        self.state.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn configure(&self, host: String, port: u16, password: String) {
        let _ = self.tx.send(ObsCmd::Configure {
            host,
            port,
            password,
        });
    }

    pub fn refresh_blocking(&self) -> ObsRuntimeState {
        let (rtx, rrx) = mpsc::channel();
        let _ = self.tx.send(ObsCmd::Refresh(Some(rtx)));
        rrx.recv_timeout(Duration::from_secs(2))
            .unwrap_or_else(|_| self.state())
    }

    pub fn execute(&self, action: ObsAction, ticks: i8) -> Result<String, String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(ObsCmd::Execute(action, ticks, Some(rtx)))
            .map_err(|e| e.to_string())?;
        rrx.recv_timeout(Duration::from_secs(2))
            .map_err(|_| "OBS command timeout".to_string())?
    }
}

impl Drop for ObsClient {
    fn drop(&mut self) {
        let _ = self.tx.send(ObsCmd::Shutdown);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

fn obs_worker_loop(
    rx: Receiver<ObsCmd>,
    state: Arc<RwLock<ObsRuntimeState>>,
    mut host: String,
    mut port: u16,
    mut password: String,
) {
    let mut conn: Option<ObsWsSession> = None;
    let mut last_reconnect_try = Instant::now() - Duration::from_secs(10);

    loop {
        if conn.is_none() && last_reconnect_try.elapsed() >= Duration::from_secs(3) {
            last_reconnect_try = Instant::now();
            if let Ok(mut session) = ObsWsSession::connect(&host, port, &password) {
                session.refresh_all(&state);
                conn = Some(session);
            } else if let Ok(mut g) = state.write() {
                g.connected = false;
            }
        }

        if let Some(ref mut session) = conn {
            if !session.drain_events(&state) {
                conn = None;
                if let Ok(mut g) = state.write() {
                    g.connected = false;
                }
            }
        }

        let cmd = match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(c) => c,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };

        match cmd {
            ObsCmd::Shutdown => break,
            ObsCmd::Configure {
                host: h,
                port: p,
                password: pw,
            } => {
                host = h;
                port = p;
                password = pw;
                conn = None;
                last_reconnect_try = Instant::now() - Duration::from_secs(10);
            }
            ObsCmd::Refresh(reply) => {
                if conn.is_none() {
                    if let Ok(mut session) = ObsWsSession::connect(&host, port, &password) {
                        session.refresh_all(&state);
                        conn = Some(session);
                    }
                } else if let Some(ref mut session) = conn {
                    session.refresh_all(&state);
                }
                let snap = state.read().map(|g| g.clone()).unwrap_or_default();
                if let Some(r) = reply {
                    let _ = r.send(snap);
                }
            }
            ObsCmd::Execute(action, ticks, reply) => {
                if conn.is_none() {
                    if let Ok(mut session) = ObsWsSession::connect(&host, port, &password) {
                        session.refresh_all(&state);
                        conn = Some(session);
                    }
                }
                let res = match conn.as_mut() {
                    Some(session) => session.run_action(&action, ticks, &state),
                    None => Err(format!("OBS WebSocket offline ({host}:{port})")),
                };
                if res.is_err() {
                    // Check if socket died
                    if let Some(ref session) = conn {
                        if !session.alive {
                            conn = None;
                            if let Ok(mut g) = state.write() {
                                g.connected = false;
                            }
                        }
                    }
                }
                if let Some(r) = reply {
                    let _ = r.send(res);
                }
            }
        }
    }
}

struct ObsWsSession {
    ws: WebSocket<TcpStream>,
    pending_responses: HashMap<String, Value>,
    alive: bool,
}

impl ObsWsSession {
    fn connect(host: &str, port: u16, password: &str) -> Result<Self, String> {
        let addr = format!("{host}:{port}");
        let url = format!("ws://{addr}");
        let stream = TcpStream::connect_timeout(
            &addr.parse().map_err(|e| format!("bad OBS addr {addr}: {e}"))?,
            Duration::from_millis(350),
        )
        .map_err(|e| e.to_string())?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));

        let (mut ws, _) = tungstenite::client(url, stream).map_err(|e| e.to_string())?;

        // OpCode 0: Hello
        let hello = read_ws_json(&mut ws)?;
        if hello.get("op").and_then(|v| v.as_u64()) != Some(0) {
            return Err("expected OBS Hello (op=0)".to_string());
        }
        let mut identify_d = json!({
            "rpcVersion": 1,
            "eventSubscriptions": 1023
        });

        if let Some(auth) = hello.get("d").and_then(|d| d.get("authentication")) {
            let challenge = auth.get("challenge").and_then(|v| v.as_str()).unwrap_or("");
            let salt = auth.get("salt").and_then(|v| v.as_str()).unwrap_or("");
            let auth_str = compute_obs_auth(password, salt, challenge);
            identify_d["authentication"] = Value::String(auth_str);
        }

        // OpCode 1: Identify
        let identify = json!({ "op": 1, "d": identify_d });
        ws.send(Message::Text(identify.to_string().into()))
            .map_err(|e| e.to_string())?;

        // OpCode 2: Identified
        let identified = read_ws_json(&mut ws)?;
        if identified.get("op").and_then(|v| v.as_u64()) != Some(2) {
            return Err("OBS authentication/identify failed".to_string());
        }

        // Switch to short non-blocking read cadence for event polling
        let _ = ws
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(12)));

        Ok(Self {
            ws,
            pending_responses: HashMap::new(),
            alive: true,
        })
    }

    fn request(&mut self, request_type: &str, request_data: Option<Value>) -> Result<Value, String> {
        let req_id = Uuid::new_v4().to_string();
        let mut d = json!({
            "requestType": request_type,
            "requestId": req_id,
        });
        if let Some(data) = request_data {
            d["requestData"] = data;
        }
        let msg = json!({ "op": 6, "d": d });
        self.ws
            .send(Message::Text(msg.to_string().into()))
            .map_err(|e| {
                self.alive = false;
                e.to_string()
            })?;

        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if let Some(resp) = self.pending_responses.remove(&req_id) {
                return extract_request_result(resp);
            }
            match self.ws.read() {
                Ok(Message::Text(txt)) => {
                    if let Ok(val) = serde_json::from_str::<Value>(&txt) {
                        if val.get("op").and_then(|v| v.as_u64()) == Some(7) {
                            let id = val
                                .get("d")
                                .and_then(|d| d.get("requestId"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            if id == req_id {
                                return extract_request_result(val);
                            }
                            self.pending_responses.insert(id, val);
                        }
                    }
                }
                Ok(Message::Close(_)) => {
                    self.alive = false;
                    return Err("OBS closed connection".to_string());
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(ref err))
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(e) => {
                    self.alive = false;
                    return Err(e.to_string());
                }
            }
        }
        Err(format!("OBS request {request_type} timed out"))
    }

    fn drain_events(&mut self, state: &Arc<RwLock<ObsRuntimeState>>) -> bool {
        for _ in 0..16 {
            match self.ws.read() {
                Ok(Message::Text(txt)) => {
                    if let Ok(val) = serde_json::from_str::<Value>(&txt) {
                        match val.get("op").and_then(|v| v.as_u64()) {
                            Some(5) => apply_obs_event(&val, state),
                            Some(7) => {
                                if let Some(id) = val
                                    .get("d")
                                    .and_then(|d| d.get("requestId"))
                                    .and_then(|v| v.as_str())
                                {
                                    self.pending_responses.insert(id.to_string(), val);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Ok(Message::Close(_)) => return false,
                Ok(_) => {}
                Err(tungstenite::Error::Io(ref err))
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    break;
                }
                Err(_) => return false,
            }
        }
        true
    }

    fn refresh_all(&mut self, state: &Arc<RwLock<ObsRuntimeState>>) {
        if let Ok(mut g) = state.write() {
            g.connected = true;
        }
        if let Ok(scenes) = self.request("GetSceneList", None) {
            if let Ok(mut g) = state.write() {
                if let Some(cur) = scenes.get("currentProgramSceneName").and_then(|v| v.as_str()) {
                    g.current_scene = cur.to_string();
                }
                if let Some(pvw) = scenes.get("currentPreviewSceneName").and_then(|v| v.as_str()) {
                    g.preview_scene = pvw.to_string();
                }
            }
        }
        if let Ok(st) = self.request("GetStreamStatus", None) {
            if let Ok(mut g) = state.write() {
                g.streaming = st.get("outputActive").and_then(|v| v.as_bool()).unwrap_or(false);
            }
        }
        if let Ok(rec) = self.request("GetRecordStatus", None) {
            if let Ok(mut g) = state.write() {
                g.recording = rec.get("outputActive").and_then(|v| v.as_bool()).unwrap_or(false);
                g.record_paused = rec.get("outputPaused").and_then(|v| v.as_bool()).unwrap_or(false);
            }
        }
        if let Ok(inputs) = self.request("GetInputList", None) {
            if let Some(arr) = inputs.get("inputs").and_then(|v| v.as_array()) {
                for inp in arr {
                    let Some(name) = inp.get("inputName").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let vol = self
                        .request("GetInputVolume", Some(json!({ "inputName": name })))
                        .ok()
                        .and_then(|v| v.get("inputVolumeMul").and_then(|m| m.as_f64()))
                        .unwrap_or(0.75) as f32;
                    let muted = self
                        .request("GetInputMute", Some(json!({ "inputName": name })))
                        .ok()
                        .and_then(|v| v.get("inputMuted").and_then(|m| m.as_bool()))
                        .unwrap_or(false);
                    if let Ok(mut g) = state.write() {
                        g.mixer_levels.insert(name.to_string(), (vol.clamp(0.0, 1.0), muted));
                    }
                }
            }
        }
    }

    fn run_action(
        &mut self,
        action: &ObsAction,
        ticks: i8,
        state: &Arc<RwLock<ObsRuntimeState>>,
    ) -> Result<String, String> {
        match action {
            ObsAction::SwitchScene { scene, target } => {
                let req = match target {
                    ObsSceneTarget::Program => "SetCurrentProgramScene",
                    ObsSceneTarget::Preview => "SetCurrentPreviewScene",
                };
                self.request(req, Some(json!({ "sceneName": scene })))?;
                if let Ok(mut g) = state.write() {
                    match target {
                        ObsSceneTarget::Program => g.current_scene = scene.clone(),
                        ObsSceneTarget::Preview => g.preview_scene = scene.clone(),
                    }
                }
                Ok(format!("OBS Scene -> {scene}"))
            }
            ObsAction::ToggleSource { scene, source } => {
                let scene_name = if scene.is_empty() {
                    state.read().map(|g| g.current_scene.clone()).unwrap_or_default()
                } else {
                    scene.clone()
                };
                let id_res = self.request(
                    "GetSceneItemId",
                    Some(json!({ "sceneName": scene_name, "sourceName": source })),
                )?;
                let item_id = id_res
                    .get("sceneItemId")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| format!("OBS scene item '{source}' not found"))?;
                let en_res = self.request(
                    "GetSceneItemEnabled",
                    Some(json!({ "sceneName": scene_name, "sceneItemId": item_id })),
                )?;
                let curr = en_res.get("sceneItemEnabled").and_then(|v| v.as_bool()).unwrap_or(true);
                let next = !curr;
                self.request(
                    "SetSceneItemEnabled",
                    Some(json!({
                        "sceneName": scene_name,
                        "sceneItemId": item_id,
                        "sceneItemEnabled": next
                    })),
                )?;
                Ok(format!("OBS Source '{source}' -> {}", if next { "ON" } else { "OFF" }))
            }
            ObsAction::ToggleStream => {
                let res = self.request("ToggleStream", None)?;
                let active = res.get("outputActive").and_then(|v| v.as_bool()).unwrap_or(false);
                if let Ok(mut g) = state.write() {
                    g.streaming = active;
                }
                Ok(format!("OBS Stream -> {}", if active { "LIVE" } else { "OFF" }))
            }
            ObsAction::ToggleRecord => {
                let res = self.request("ToggleRecord", None)?;
                let active = res.get("outputActive").and_then(|v| v.as_bool()).unwrap_or(false);
                if let Ok(mut g) = state.write() {
                    g.recording = active;
                }
                Ok(format!("OBS Record -> {}", if active { "REC" } else { "STOPPED" }))
            }
            ObsAction::ToggleRecordPause => {
                self.request("ToggleRecordPause", None)?;
                Ok("OBS Record Pause toggled".to_string())
            }
            ObsAction::SaveReplayBuffer => {
                self.request("SaveReplayBuffer", None)?;
                Ok("OBS Replay Buffer saved".to_string())
            }
            ObsAction::MixerVolume { input, step_pct } => {
                let cur_mul = state
                    .read()
                    .ok()
                    .and_then(|g| g.mixer_levels.get(input).map(|x| x.0))
                    .unwrap_or_else(|| {
                        self.request("GetInputVolume", Some(json!({ "inputName": input })))
                            .ok()
                            .and_then(|v| v.get("inputVolumeMul").and_then(|m| m.as_f64()))
                            .unwrap_or(0.75) as f32
                    });
                let delta = (*step_pct / 100.0) * (ticks as f32);
                let next_mul = (cur_mul + delta).clamp(0.0, 1.0);
                self.request(
                    "SetInputVolume",
                    Some(json!({ "inputName": input, "inputVolumeMul": next_mul })),
                )?;
                if let Ok(mut g) = state.write() {
                    let muted = g.mixer_levels.get(input).map(|x| x.1).unwrap_or(false);
                    g.mixer_levels.insert(input.clone(), (next_mul, muted));
                }
                Ok(format!("OBS '{input}' -> {}%", (next_mul * 100.0).round() as u8))
            }
            ObsAction::MixerMute { input } => {
                let res = self.request("ToggleInputMute", Some(json!({ "inputName": input })))?;
                let muted = res.get("inputMuted").and_then(|v| v.as_bool()).unwrap_or(false);
                if let Ok(mut g) = state.write() {
                    let vol = g.mixer_levels.get(input).map(|x| x.0).unwrap_or(0.75);
                    g.mixer_levels.insert(input.clone(), (vol, muted));
                }
                Ok(format!("OBS '{input}' -> {}", if muted { "MUTED" } else { "UNMUTED" }))
            }
        }
    }
}

pub fn compute_obs_auth(password: &str, salt: &str, challenge: &str) -> String {
    let mut h1 = Sha256::new();
    h1.update(password.as_bytes());
    h1.update(salt.as_bytes());
    let b64_secret = BASE64.encode(h1.finalize());

    let mut h2 = Sha256::new();
    h2.update(b64_secret.as_bytes());
    h2.update(challenge.as_bytes());
    BASE64.encode(h2.finalize())
}

fn read_ws_json(ws: &mut WebSocket<TcpStream>) -> Result<Value, String> {
    match ws.read().map_err(|e| e.to_string())? {
        Message::Text(txt) => serde_json::from_str(&txt).map_err(|e| e.to_string()),
        other => Err(format!("unexpected WS frame: {other:?}")),
    }
}

fn extract_request_result(resp: Value) -> Result<Value, String> {
    let d = resp.get("d").ok_or_else(|| "missing 'd' in OBS response".to_string())?;
    let ok = d
        .get("requestStatus")
        .and_then(|s| s.get("result"))
        .and_then(|r| r.as_bool())
        .unwrap_or(false);
    if ok {
        Ok(d.get("responseData").cloned().unwrap_or(Value::Null))
    } else {
        let comment = d
            .get("requestStatus")
            .and_then(|s| s.get("comment"))
            .and_then(|c| c.as_str())
            .unwrap_or("OBS request failed");
        Err(comment.to_string())
    }
}

fn apply_obs_event(val: &Value, state: &Arc<RwLock<ObsRuntimeState>>) {
    let Some(d) = val.get("d") else {
        return;
    };
    let ev_type = d.get("eventType").and_then(|v| v.as_str()).unwrap_or("");
    let ed = d.get("eventData").unwrap_or(&Value::Null);
    if let Ok(mut g) = state.write() {
        match ev_type {
            "CurrentProgramSceneChanged" => {
                if let Some(s) = ed.get("sceneName").and_then(|v| v.as_str()) {
                    g.current_scene = s.to_string();
                }
            }
            "CurrentPreviewSceneChanged" => {
                if let Some(s) = ed.get("sceneName").and_then(|v| v.as_str()) {
                    g.preview_scene = s.to_string();
                }
            }
            "StreamStateChanged" => {
                if let Some(a) = ed.get("outputActive").and_then(|v| v.as_bool()) {
                    g.streaming = a;
                }
            }
            "RecordStateChanged" => {
                if let Some(a) = ed.get("outputActive").and_then(|v| v.as_bool()) {
                    g.recording = a;
                }
            }
            "InputVolumeChanged" => {
                if let (Some(name), Some(mul)) = (
                    ed.get("inputName").and_then(|v| v.as_str()),
                    ed.get("inputVolumeMul").and_then(|v| v.as_f64()),
                ) {
                    let muted = g.mixer_levels.get(name).map(|x| x.1).unwrap_or(false);
                    g.mixer_levels.insert(name.to_string(), ((mul as f32).clamp(0.0, 1.0), muted));
                }
            }
            "InputMuteStateChanged" => {
                if let (Some(name), Some(muted)) = (
                    ed.get("inputName").and_then(|v| v.as_str()),
                    ed.get("inputMuted").and_then(|v| v.as_bool()),
                ) {
                    let vol = g.mixer_levels.get(name).map(|x| x.0).unwrap_or(0.75);
                    g.mixer_levels.insert(name.to_string(), (vol, muted));
                }
            }
            _ => {}
        }
    }
}
