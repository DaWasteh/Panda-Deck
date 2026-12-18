use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use libpulse_binding::callbacks::ListResult;
use libpulse_binding::context::{Context, FlagSet as ContextFlagSet, State as ContextState};
use libpulse_binding::mainloop::standard::{IterateResult, Mainloop};
use libpulse_binding::operation::{Operation, State as OpState};
use libpulse_binding::proplist::Proplist;
use libpulse_binding::volume::{ChannelVolumes, Volume};
use panda_deck_core::AudioTargetMatcher;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub index: u32,
    pub name: String,
    pub description: String,
    pub volume_pct: u8,
    pub muted: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioStreamInfo {
    pub index: u32,
    pub app_name: String,
    pub binary: String,
    pub media_name: String,
    pub volume_pct: u8,
    pub muted: bool,
    pub is_input: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PulseSnapshot {
    pub connected: bool,
    pub server_info: String,
    pub default_sink_name: String,
    pub default_source_name: String,
    pub sinks: Vec<AudioDeviceInfo>,
    pub sources: Vec<AudioDeviceInfo>,
    pub sink_inputs: Vec<AudioStreamInfo>,
    pub source_outputs: Vec<AudioStreamInfo>,
    pub discord_ipc_present: bool,
}

enum MixerCmd {
    Refresh(Option<mpsc::Sender<PulseSnapshot>>),
    AdjustVolume(AudioTargetMatcher, i8, Option<mpsc::Sender<Result<(u8, bool), String>>>),
    SetVolumePct(AudioTargetMatcher, u8, Option<mpsc::Sender<Result<(u8, bool), String>>>),
    ToggleMute(AudioTargetMatcher, Option<mpsc::Sender<Result<(u8, bool), String>>>),
    Shutdown,
}

/// Live PipeWire-Pulse / PulseAudio mixer for Volume Controller and Discord Voice controls.
pub struct PulseMixer {
    tx: Sender<MixerCmd>,
    snapshot: Arc<RwLock<PulseSnapshot>>,
    worker: Option<JoinHandle<()>>,
}

impl Default for PulseMixer {
    fn default() -> Self {
        Self::new()
    }
}

impl PulseMixer {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<MixerCmd>();
        let snapshot = Arc::new(RwLock::new(PulseSnapshot::default()));
        let snap_clone = Arc::clone(&snapshot);

        let worker = thread::spawn(move || pulse_worker_loop(rx, snap_clone));

        Self {
            tx,
            snapshot,
            worker: Some(worker),
        }
    }

    pub fn snapshot(&self) -> PulseSnapshot {
        self.snapshot
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn refresh_blocking(&self) -> PulseSnapshot {
        let (reply_tx, reply_rx) = mpsc::channel();
        let _ = self.tx.send(MixerCmd::Refresh(Some(reply_tx)));
        reply_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or_else(|_| self.snapshot())
    }

    pub fn refresh_async(&self) {
        let _ = self.tx.send(MixerCmd::Refresh(None));
    }

    pub fn adjust_volume(
        &self,
        target: AudioTargetMatcher,
        delta_pct: i8,
    ) -> Result<(u8, bool), String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(MixerCmd::AdjustVolume(target, delta_pct, Some(reply_tx)))
            .map_err(|e| e.to_string())?;
        reply_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "PulseAudio timeout".to_string())?
    }

    pub fn set_volume_pct(&self, target: AudioTargetMatcher, pct: u8) -> Result<(u8, bool), String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(MixerCmd::SetVolumePct(target, pct, Some(reply_tx)))
            .map_err(|e| e.to_string())?;
        reply_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "PulseAudio timeout".to_string())?
    }

    pub fn toggle_mute(&self, target: AudioTargetMatcher) -> Result<(u8, bool), String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(MixerCmd::ToggleMute(target, Some(reply_tx)))
            .map_err(|e| e.to_string())?;
        reply_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "PulseAudio timeout".to_string())?
    }

    pub fn query_target_state(&self, target: &AudioTargetMatcher) -> Option<(u8, bool)> {
        let snap = self.snapshot();
        match target {
            AudioTargetMatcher::DefaultSink => snap
                .sinks
                .iter()
                .find(|s| s.is_default)
                .or_else(|| snap.sinks.first())
                .map(|s| (s.volume_pct, s.muted)),
            AudioTargetMatcher::DefaultSource => snap
                .sources
                .iter()
                .find(|s| s.is_default)
                .or_else(|| snap.sources.first())
                .map(|s| (s.volume_pct, s.muted)),
            AudioTargetMatcher::AppName(pat) => {
                let needle = pat.to_ascii_lowercase();
                snap.sink_inputs
                    .iter()
                    .find(|s| {
                        s.app_name.to_ascii_lowercase().contains(&needle)
                            || s.binary.to_ascii_lowercase().contains(&needle)
                            || s.media_name.to_ascii_lowercase().contains(&needle)
                    })
                    .or_else(|| {
                        snap.source_outputs.iter().find(|s| {
                            s.app_name.to_ascii_lowercase().contains(&needle)
                                || s.binary.to_ascii_lowercase().contains(&needle)
                        })
                    })
                    .map(|s| (s.volume_pct, s.muted))
            }
        }
    }
}

impl Drop for PulseMixer {
    fn drop(&mut self) {
        let _ = self.tx.send(MixerCmd::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn pulse_worker_loop(rx: Receiver<MixerCmd>, snapshot_out: Arc<RwLock<PulseSnapshot>>) {
    let mut session = PulseSession::connect();

    // Perform an initial refresh if connected
    if let Some(ref mut s) = session {
        let snap = s.collect_snapshot();
        if let Ok(mut g) = snapshot_out.write() {
            *g = snap;
        }
    }

    loop {
        let cmd = match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(c) => c,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(ref mut s) = session {
                    let _ = s.pump_once();
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };

        if matches!(cmd, MixerCmd::Shutdown) {
            break;
        }

        if session.is_none() {
            session = PulseSession::connect();
        }

        match cmd {
            MixerCmd::Refresh(reply) => {
                let snap = if let Some(ref mut s) = session {
                    if !s.is_ready() {
                        session = PulseSession::connect();
                    }
                    if let Some(ref mut active) = session {
                        active.collect_snapshot()
                    } else {
                        disconnected_snapshot()
                    }
                } else {
                    disconnected_snapshot()
                };
                if let Ok(mut g) = snapshot_out.write() {
                    *g = snap.clone();
                }
                if let Some(r) = reply {
                    let _ = r.send(snap);
                }
            }
            MixerCmd::AdjustVolume(target, delta_pct, reply) => {
                let res = match session.as_mut() {
                    Some(s) => s.apply_target_volume(&target, VolumeChange::Delta(delta_pct)),
                    None => Err("PulseAudio not connected".to_string()),
                };
                if let Some(ref mut s) = session {
                    let snap = s.collect_snapshot();
                    if let Ok(mut g) = snapshot_out.write() {
                        *g = snap;
                    }
                }
                if let Some(r) = reply {
                    let _ = r.send(res);
                }
            }
            MixerCmd::SetVolumePct(target, pct, reply) => {
                let res = match session.as_mut() {
                    Some(s) => s.apply_target_volume(&target, VolumeChange::Absolute(pct)),
                    None => Err("PulseAudio not connected".to_string()),
                };
                if let Some(ref mut s) = session {
                    let snap = s.collect_snapshot();
                    if let Ok(mut g) = snapshot_out.write() {
                        *g = snap;
                    }
                }
                if let Some(r) = reply {
                    let _ = r.send(res);
                }
            }
            MixerCmd::ToggleMute(target, reply) => {
                let res = match session.as_mut() {
                    Some(s) => s.toggle_target_mute(&target),
                    None => Err("PulseAudio not connected".to_string()),
                };
                if let Some(ref mut s) = session {
                    let snap = s.collect_snapshot();
                    if let Ok(mut g) = snapshot_out.write() {
                        *g = snap;
                    }
                }
                if let Some(r) = reply {
                    let _ = r.send(res);
                }
            }
            MixerCmd::Shutdown => break,
        }
    }
}

enum VolumeChange {
    Delta(i8),
    Absolute(u8),
}

// `context` MUST be declared before `mainloop` so Rust drops `context` first!
struct PulseSession {
    context: Context,
    mainloop: Mainloop,
}

impl Drop for PulseSession {
    fn drop(&mut self) {
        self.context.disconnect();
        let _ = self.mainloop.iterate(false);
    }
}

impl PulseSession {
    fn connect() -> Option<Self> {
        let mut proplist = Proplist::new()?;
        let _ = proplist.set_str(
            libpulse_binding::proplist::properties::APPLICATION_NAME,
            "Panda Deck",
        );

        let mut mainloop = Mainloop::new()?;
        let mut context = Context::new_with_proplist(&mainloop, "PandaDeckMixer", &proplist)?;
        if context.connect(None, ContextFlagSet::NOFLAGS, None).is_err() {
            return None;
        }

        let deadline = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < deadline {
            match mainloop.iterate(false) {
                IterateResult::Quit(_) | IterateResult::Err(_) => return None,
                IterateResult::Success(_) => {}
            }
            match context.get_state() {
                ContextState::Ready => {
                    return Some(Self { context, mainloop });
                }
                ContextState::Failed | ContextState::Terminated => return None,
                _ => thread::sleep(Duration::from_millis(5)),
            }
        }
        None
    }

    fn is_ready(&self) -> bool {
        self.context.get_state() == ContextState::Ready
    }

    fn pump_once(&mut self) -> bool {
        matches!(self.mainloop.iterate(false), IterateResult::Success(_))
    }

    fn wait_op<T: ?Sized>(&mut self, op: Operation<T>) {
        let deadline = Instant::now() + Duration::from_millis(1000);
        while op.get_state() == OpState::Running && Instant::now() < deadline {
            match self.mainloop.iterate(false) {
                IterateResult::Quit(_) | IterateResult::Err(_) => break,
                IterateResult::Success(_) => thread::sleep(Duration::from_millis(2)),
            }
        }
    }

    fn collect_snapshot(&mut self) -> PulseSnapshot {
        let mut snap = disconnected_snapshot();
        snap.connected = self.is_ready();
        if !snap.connected {
            return snap;
        }

        let intro = self.context.introspect();
        let def_sink = Rc::new(RefCell::new(String::new()));
        let def_src = Rc::new(RefCell::new(String::new()));
        let srv_str = Rc::new(RefCell::new(String::new()));
        {
            let ds = Rc::clone(&def_sink);
            let dsrc = Rc::clone(&def_src);
            let ss = Rc::clone(&srv_str);
            let op = intro.get_server_info(move |info| {
                if let Some(s) = info.default_sink_name.as_ref() {
                    *ds.borrow_mut() = s.to_string();
                }
                if let Some(s) = info.default_source_name.as_ref() {
                    *dsrc.borrow_mut() = s.to_string();
                }
                let srv_name = info
                    .server_name
                    .as_ref()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "PulseAudio".to_string());
                let srv_ver = info
                    .server_version
                    .as_ref()
                    .map(|c| c.to_string())
                    .unwrap_or_default();
                *ss.borrow_mut() = format!("{srv_name} {srv_ver}").trim().to_string();
            });
            self.wait_op(op);
        }
        snap.default_sink_name = def_sink.borrow().clone();
        snap.default_source_name = def_src.borrow().clone();
        snap.server_info = srv_str.borrow().clone();

        let sinks_acc = Rc::new(RefCell::new(Vec::new()));
        {
            let acc = Rc::clone(&sinks_acc);
            let ds_name = snap.default_sink_name.clone();
            let op = intro.get_sink_info_list(move |res| {
                if let ListResult::Item(item) = res {
                    let name = item.name.as_ref().map(|c| c.to_string()).unwrap_or_default();
                    let desc = item
                        .description
                        .as_ref()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| name.clone());
                    acc.borrow_mut().push(AudioDeviceInfo {
                        index: item.index,
                        is_default: name == ds_name,
                        name,
                        description: desc,
                        volume_pct: vols_to_pct(&item.volume),
                        muted: item.mute,
                    });
                }
            });
            self.wait_op(op);
        }
        snap.sinks = sinks_acc.borrow().clone();

        let sources_acc = Rc::new(RefCell::new(Vec::new()));
        {
            let acc = Rc::clone(&sources_acc);
            let dsrc_name = snap.default_source_name.clone();
            let op = intro.get_source_info_list(move |res| {
                if let ListResult::Item(item) = res {
                    let name = item.name.as_ref().map(|c| c.to_string()).unwrap_or_default();
                    if name.ends_with(".monitor") {
                        return;
                    }
                    let desc = item
                        .description
                        .as_ref()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| name.clone());
                    acc.borrow_mut().push(AudioDeviceInfo {
                        index: item.index,
                        is_default: name == dsrc_name,
                        name,
                        description: desc,
                        volume_pct: vols_to_pct(&item.volume),
                        muted: item.mute,
                    });
                }
            });
            self.wait_op(op);
        }
        snap.sources = sources_acc.borrow().clone();

        let sink_inputs_acc = Rc::new(RefCell::new(Vec::new()));
        {
            let acc = Rc::clone(&sink_inputs_acc);
            let op = intro.get_sink_input_info_list(move |res| {
                if let ListResult::Item(item) = res {
                    let app_name = item
                        .proplist
                        .get_str(libpulse_binding::proplist::properties::APPLICATION_NAME)
                        .unwrap_or_else(|| "App".to_string());
                    let binary = item
                        .proplist
                        .get_str(libpulse_binding::proplist::properties::APPLICATION_PROCESS_BINARY)
                        .unwrap_or_default();
                    let media_name = item
                        .proplist
                        .get_str(libpulse_binding::proplist::properties::MEDIA_NAME)
                        .or_else(|| item.name.as_ref().map(|c| c.to_string()))
                        .unwrap_or_default();
                    acc.borrow_mut().push(AudioStreamInfo {
                        index: item.index,
                        app_name,
                        binary,
                        media_name,
                        volume_pct: vols_to_pct(&item.volume),
                        muted: item.mute,
                        is_input: true,
                    });
                }
            });
            self.wait_op(op);
        }
        snap.sink_inputs = sink_inputs_acc.borrow().clone();

        let source_outputs_acc = Rc::new(RefCell::new(Vec::new()));
        {
            let acc = Rc::clone(&source_outputs_acc);
            let op = intro.get_source_output_info_list(move |res| {
                if let ListResult::Item(item) = res {
                    let app_name = item
                        .proplist
                        .get_str(libpulse_binding::proplist::properties::APPLICATION_NAME)
                        .unwrap_or_else(|| "Input Stream".to_string());
                    let binary = item
                        .proplist
                        .get_str(libpulse_binding::proplist::properties::APPLICATION_PROCESS_BINARY)
                        .unwrap_or_default();
                    let media_name = item
                        .proplist
                        .get_str(libpulse_binding::proplist::properties::MEDIA_NAME)
                        .or_else(|| item.name.as_ref().map(|c| c.to_string()))
                        .unwrap_or_default();
                    acc.borrow_mut().push(AudioStreamInfo {
                        index: item.index,
                        app_name,
                        binary,
                        media_name,
                        volume_pct: vols_to_pct(&item.volume),
                        muted: item.mute,
                        is_input: false,
                    });
                }
            });
            self.wait_op(op);
        }
        snap.source_outputs = source_outputs_acc.borrow().clone();

        snap
    }

    fn apply_target_volume(
        &mut self,
        target: &AudioTargetMatcher,
        change: VolumeChange,
    ) -> Result<(u8, bool), String> {
        let snap = self.collect_snapshot();
        let mut intro = self.context.introspect();

        match target {
            AudioTargetMatcher::DefaultSink => {
                let dev = snap
                    .sinks
                    .iter()
                    .find(|s| s.is_default)
                    .or_else(|| snap.sinks.first())
                    .ok_or_else(|| "No PulseAudio output sink found".to_string())?;
                let next_pct = compute_next_pct(dev.volume_pct, &change);
                let vols = pct_to_vols(next_pct, 2);
                let op = intro.set_sink_volume_by_index(dev.index, &vols, None);
                self.wait_op(op);
                Ok((next_pct, dev.muted))
            }
            AudioTargetMatcher::DefaultSource => {
                let dev = snap
                    .sources
                    .iter()
                    .find(|s| s.is_default)
                    .or_else(|| snap.sources.first())
                    .ok_or_else(|| "No PulseAudio input source found".to_string())?;
                let next_pct = compute_next_pct(dev.volume_pct, &change);
                let vols = pct_to_vols(next_pct, 2);
                let op = intro.set_source_volume_by_index(dev.index, &vols, None);
                self.wait_op(op);
                Ok((next_pct, dev.muted))
            }
            AudioTargetMatcher::AppName(pat) => {
                let needle = pat.to_ascii_lowercase();
                if let Some(stream) = snap.sink_inputs.iter().find(|s| stream_matches(s, &needle)) {
                    let next_pct = compute_next_pct(stream.volume_pct, &change);
                    let vols = pct_to_vols(next_pct, 2);
                    let op = intro.set_sink_input_volume(stream.index, &vols, None);
                    self.wait_op(op);
                    return Ok((next_pct, stream.muted));
                }
                if let Some(stream) = snap.source_outputs.iter().find(|s| stream_matches(s, &needle)) {
                    let next_pct = compute_next_pct(stream.volume_pct, &change);
                    let vols = pct_to_vols(next_pct, 2);
                    let op = intro.set_source_output_volume(stream.index, &vols, None);
                    self.wait_op(op);
                    return Ok((next_pct, stream.muted));
                }
                Err(format!("No active PulseAudio stream matching '{pat}'"))
            }
        }
    }

    fn toggle_target_mute(&mut self, target: &AudioTargetMatcher) -> Result<(u8, bool), String> {
        let snap = self.collect_snapshot();
        let mut intro = self.context.introspect();

        match target {
            AudioTargetMatcher::DefaultSink => {
                let dev = snap
                    .sinks
                    .iter()
                    .find(|s| s.is_default)
                    .or_else(|| snap.sinks.first())
                    .ok_or_else(|| "No PulseAudio output sink found".to_string())?;
                let next_mute = !dev.muted;
                let op = intro.set_sink_mute_by_index(dev.index, next_mute, None);
                self.wait_op(op);
                Ok((dev.volume_pct, next_mute))
            }
            AudioTargetMatcher::DefaultSource => {
                let dev = snap
                    .sources
                    .iter()
                    .find(|s| s.is_default)
                    .or_else(|| snap.sources.first())
                    .ok_or_else(|| "No PulseAudio input source found".to_string())?;
                let next_mute = !dev.muted;
                let op = intro.set_source_mute_by_index(dev.index, next_mute, None);
                self.wait_op(op);
                Ok((dev.volume_pct, next_mute))
            }
            AudioTargetMatcher::AppName(pat) => {
                let needle = pat.to_ascii_lowercase();
                if let Some(stream) = snap.sink_inputs.iter().find(|s| stream_matches(s, &needle)) {
                    let next_mute = !stream.muted;
                    let op = intro.set_sink_input_mute(stream.index, next_mute, None);
                    self.wait_op(op);
                    return Ok((stream.volume_pct, next_mute));
                }
                if let Some(stream) = snap.source_outputs.iter().find(|s| stream_matches(s, &needle)) {
                    let next_mute = !stream.muted;
                    let op = intro.set_source_output_mute(stream.index, next_mute, None);
                    self.wait_op(op);
                    return Ok((stream.volume_pct, next_mute));
                }
                Err(format!("No active PulseAudio stream matching '{pat}'"))
            }
        }
    }
}

fn stream_matches(s: &AudioStreamInfo, needle: &str) -> bool {
    s.app_name.to_ascii_lowercase().contains(needle)
        || s.binary.to_ascii_lowercase().contains(needle)
        || s.media_name.to_ascii_lowercase().contains(needle)
}

fn compute_next_pct(current: u8, change: &VolumeChange) -> u8 {
    match change {
        VolumeChange::Delta(d) => (current as i16 + *d as i16).clamp(0, 150) as u8,
        VolumeChange::Absolute(abs) => (*abs).clamp(0, 150),
    }
}

fn vols_to_pct(vols: &ChannelVolumes) -> u8 {
    let avg = vols.avg().0 as f64;
    let normal = Volume::NORMAL.0 as f64;
    ((avg / normal) * 100.0).round().clamp(0.0, 200.0) as u8
}

fn pct_to_vols(pct: u8, channels: u8) -> ChannelVolumes {
    let mut vols = ChannelVolumes::default();
    let v = Volume(((pct as f64 / 100.0) * Volume::NORMAL.0 as f64).round() as u32);
    vols.set(channels.max(1), v);
    vols
}

fn disconnected_snapshot() -> PulseSnapshot {
    PulseSnapshot {
        discord_ipc_present: detect_discord_ipc_socket().is_some(),
        ..PulseSnapshot::default()
    }
}

pub fn detect_discord_ipc_socket() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    for i in 0..=9 {
        let p = runtime.join(format!("discord-ipc-{i}"));
        if p.exists() {
            return Some(p);
        }
    }
    None
}
