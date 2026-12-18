use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use image::RgbaImage;
use panda_deck_core::{
    export_profile_json, import_sd_profile, load_or_init_config, resolve_config_dir, save_config,
    ActionKind, AppConfig, AudioTargetMatcher, DiscordControlKind, ExecutionCommand, Navigator,
};
use panda_deck_hid::{
    DialStripCardSpec, HardwareEvent, HidPacketLogEntry, KeyVisualSpec, PhysicalHidTransport,
    StreamDeckDriver, VirtualDeviceHandle, VirtualStreamDeckPlus, STREAM_DECK_PLUS_DIALS,
    STREAM_DECK_PLUS_KEYS,
};
use panda_deck_linux::{
    close_active_window, launch_app, open_url_in_browser, query_active_x11_window_class,
    scan_linux_hardware_topology, CameraController, HardwareDiagnosticsReport, InputSynthesizer,
    MprisController, ObsClient, PulseMixer, PulseSnapshot, SoundboardEngine, TwitchClient,
    TwitchCredentials,
};
use panda_deck_sdk::{SdkHostSnapshot, SdkPluginHost};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareConnectionMode {
    AutoOrVirtual,
    ForceVirtual,
    PhysicalUsbOnly,
}

#[derive(Debug, Clone)]
pub struct ActionLogEntry {
    pub time_str: String,
    pub message: String,
}

/// Complete runtime engine binding HID hardware/simulator, Navigator, and all Linux extension subsystems.
pub struct PandaDeckRuntime {
    pub config_dir: PathBuf,
    pub config: AppConfig,
    pub navigator: Navigator,
    pub driver: StreamDeckDriver,
    pub virtual_handle: Option<VirtualDeviceHandle>,
    pub connection_mode: HardwareConnectionMode,
    pub input_synth: InputSynthesizer,
    pub soundboard: SoundboardEngine,
    pub pulse_mixer: PulseMixer,
    pub pulse_snapshot: PulseSnapshot,
    pub obs_client: ObsClient,
    pub mpris: MprisController,
    pub twitch: TwitchClient,
    pub camera: CameraController,
    pub sdk_host: SdkPluginHost,
    pub diagnostics: HardwareDiagnosticsReport,
    pub action_log: VecDeque<ActionLogEntry>,
    pub last_cached_keys: [KeyVisualSpec; STREAM_DECK_PLUS_KEYS],
    pub last_cached_dials: [DialStripCardSpec; STREAM_DECK_PLUS_DIALS],
    last_1hz_tick: Instant,
    last_250ms_sync: Instant,
    last_3s_diag: Instant,
}

impl PandaDeckRuntime {
    pub fn initialize(mode: HardwareConnectionMode) -> Self {
        let config_dir = resolve_config_dir();
        let config = load_or_init_config(&config_dir).unwrap_or_else(|e| {
            eprintln!("Warning: failed to load config in {}: {e}", config_dir.display());
            panda_deck_core::create_default_config()
        });

        let (driver, virtual_handle) = open_driver_for_mode(mode);
        let mut navigator = Navigator::new();
        if let Some(p) = config.active_profile() {
            navigator.reset_for_profile(p);
        }

        let obs_client = ObsClient::new(
            config.obs_host.clone(),
            config.obs_port,
            config.obs_password.clone(),
        );
        let mpris = MprisController::new(config.preferred_mpris_player.clone());
        let twitch = TwitchClient::new(TwitchCredentials {
            client_id: config.twitch_client_id.clone(),
            oauth_token: config.twitch_oauth_token.clone(),
            broadcaster_id: config.twitch_broadcaster_id.clone(),
            ..TwitchCredentials::default()
        });
        let camera = CameraController::auto_detect(&config.camera_device_path);
        let plugins_dir = config_dir.join("plugins");
        let _ = std::fs::create_dir_all(&plugins_dir);
        let sdk_host = SdkPluginHost::start(&plugins_dir)
            .unwrap_or_else(|_| SdkPluginHost::start(Path::new("/tmp")).expect("ephemeral sdk port"));
        sdk_host.launch_linux_plugins();

        let pulse_mixer = PulseMixer::new();
        let pulse_snapshot = pulse_mixer.refresh_blocking();
        let diagnostics = scan_linux_hardware_topology();

        let mut rt = Self {
            config_dir,
            config,
            navigator,
            driver,
            virtual_handle,
            connection_mode: mode,
            input_synth: InputSynthesizer::new(),
            soundboard: SoundboardEngine::new(),
            pulse_mixer,
            pulse_snapshot,
            obs_client,
            mpris,
            twitch,
            camera,
            sdk_host,
            diagnostics,
            action_log: VecDeque::with_capacity(120),
            last_cached_keys: std::array::from_fn(|_| KeyVisualSpec::default()),
            last_cached_dials: std::array::from_fn(|_| DialStripCardSpec::default()),
            last_1hz_tick: Instant::now(),
            last_250ms_sync: Instant::now() - Duration::from_secs(1),
            last_3s_diag: Instant::now(),
        };

        rt.load_custom_images_for_active_profile();
        rt.sync_subsystems_into_overlay();
        rt.push_hardware_render();
        rt.push_log(format!(
            "Initialized {} ({} mode)",
            rt.driver.info().name,
            if rt.driver.is_virtual() { "Virtual HID" } else { "Physical USB" }
        ));
        rt
    }

    pub fn switch_hardware_mode(&mut self, mode: HardwareConnectionMode) -> Result<(), String> {
        self.connection_mode = mode;
        let (drv, vhandle) = match mode {
            HardwareConnectionMode::PhysicalUsbOnly => {
                let phys = PhysicalHidTransport::open_first_stream_deck_plus()
                    .map_err(|e| format!("Physical Stream Deck + not accessible: {e}"))?;
                (StreamDeckDriver::new(Box::new(phys)), None)
            }
            _ => open_driver_for_mode(mode),
        };
        self.driver = drv;
        self.virtual_handle = vhandle;
        self.push_hardware_render();
        self.push_log(format!("Switched transport -> {}", self.driver.info().name));
        Ok(())
    }

    pub fn save_config_now(&mut self) {
        if let Err(e) = save_config(&self.config_dir, &self.config) {
            self.push_log(format!("Config save error: {e}"));
        }
    }

    pub fn refresh_diagnostics(&mut self) {
        self.diagnostics = scan_linux_hardware_topology();
        self.pulse_snapshot = self.pulse_mixer.refresh_blocking();
        self.sdk_host.rescan_plugins(&self.config_dir.join("plugins"));
        self.sync_subsystems_into_overlay();
        self.navigator.mark_dirty();
    }

    pub fn select_profile(&mut self, id: Uuid) {
        if self.config.profiles.iter().any(|p| p.id == id) {
            self.config.active_profile_id = id;
            if let Some(p) = self.config.active_profile().cloned() {
                let b = p.brightness;
                self.navigator.reset_for_profile(&p);
                let _ = self.driver.set_brightness(b);
            }
            self.load_custom_images_for_active_profile();
            self.navigator.mark_dirty();
            self.save_config_now();
        }
    }

    pub fn import_elgato_profile_dir(&mut self, dir: &Path) -> Result<String, String> {
        let asset_dir = self.config_dir.join("assets");
        let imported = import_sd_profile(dir, &asset_dir).map_err(|e| e.to_string())?;
        let name = imported.name.clone();
        let id = imported.id;
        self.config.profiles.push(imported);
        self.select_profile(id);
        self.push_log(format!("Imported Elgato .sdProfile '{name}'"));
        Ok(name)
    }

    pub fn export_active_profile(&self, dst: &Path) -> Result<(), String> {
        let p = self
            .config
            .active_profile()
            .ok_or_else(|| "No active profile".to_string())?;
        export_profile_json(p, dst).map_err(|e| e.to_string())
    }

    pub fn inject_virtual_or_sim_event(&mut self, ev: HardwareEvent) {
        if let Some(ref vh) = self.virtual_handle {
            match ev {
                HardwareEvent::KeyDown(k) => {
                    vh.inject_key_press(k, true);
                    vh.inject_key_press(k, false);
                }
                HardwareEvent::KeyUp(k) => vh.inject_key_press(k, false),
                HardwareEvent::DialDown(d) => {
                    vh.inject_dial_press(d, true);
                    vh.inject_dial_press(d, false);
                }
                HardwareEvent::DialUp(d) => vh.inject_dial_press(d, false),
                HardwareEvent::DialRotate { dial, ticks } => vh.inject_dial_rotate(dial, ticks),
                HardwareEvent::TouchTap { x, y, .. } => vh.inject_touch_tap(x, y, false),
                HardwareEvent::TouchLongPress { x, y, .. } => vh.inject_touch_tap(x, y, true),
                HardwareEvent::TouchSwipe { x0, y0, x1, y1 } => vh.inject_touch_swipe(x0, y0, x1, y1),
            }
            // Immediately poll back through the real 512-byte HID protocol path!
            self.step_runtime();
        } else {
            let cmds = self.navigator.handle_hardware_event(&mut self.config, ev, now_ms());
            self.execute_commands(cmds);
            self.push_hardware_render();
        }
    }

    /// Runs one tick of hardware polling, delayed multi-actions, subsystem sync, and LCD rendering.
    pub fn step_runtime(&mut self) {
        // 1. Poll physical or virtual HID input reports
        match self.driver.poll_events(0) {
            Ok(events) => {
                for ev in events {
                    let cmds = self.navigator.handle_hardware_event(&mut self.config, ev, now_ms());
                    self.execute_commands(cmds);
                }
            }
            Err(e) => {
                self.push_log(format!("HID poll error: {e}"));
            }
        }

        // 2. Poll delayed multi-action steps
        let due = self.navigator.poll_due_commands(now_ms());
        if !due.is_empty() {
            self.execute_commands(due);
        }

        // 3. 1 Hz timers, clock, Smart Profile check
        if self.last_1hz_tick.elapsed() >= Duration::from_secs(1) {
            self.last_1hz_tick = Instant::now();
            self.navigator.tick_1hz();
            if let Some(cls) = query_active_x11_window_class() {
                if cls != self.navigator.overlay.active_window_class {
                    self.navigator.overlay.active_window_class = cls.clone();
                    if let Some(matched) = self
                        .navigator
                        .find_smart_profile_match(&self.config.profiles, &cls)
                    {
                        if matched != self.config.active_profile_id {
                            self.select_profile(matched);
                            self.push_log(format!("Smart Profile matched window '{cls}'"));
                        }
                    }
                }
            }
        }

        // 4. 250ms live overlay sync (Soundboard progress, Pulse, OBS, MPRIS, Camera, SDK)
        if self.last_250ms_sync.elapsed() >= Duration::from_millis(250) {
            self.last_250ms_sync = Instant::now();
            self.sync_subsystems_into_overlay();
        }

        // 5. 3s background topology / pulse refresh
        if self.last_3s_diag.elapsed() >= Duration::from_secs(3) {
            self.last_3s_diag = Instant::now();
            self.pulse_mixer.refresh_async();
            self.pulse_snapshot = self.pulse_mixer.snapshot();
        }

        // 6. Push LCD framebuffers if dirty
        if self.navigator.take_dirty() {
            self.push_hardware_render();
        }
    }

    pub fn push_hardware_render(&mut self) {
        if let Some(profile) = self.config.active_profile() {
            let (keys, dials) = self.navigator.build_page_visuals(profile);
            self.last_cached_keys = keys;
            self.last_cached_dials = dials;
            let _ = self.navigator.render_to_driver(profile, &mut self.driver);
        }
    }

    pub fn sync_subsystems_into_overlay(&mut self) {
        // Soundboard progress
        let sb_prog = self.soundboard.active_progress_map();
        if !sb_prog.is_empty() || !self.navigator.overlay.soundboard_progress.is_empty() {
            self.navigator.overlay.soundboard_progress = sb_prog;
            self.navigator.mark_dirty();
        }

        // PulseAudio state
        self.pulse_snapshot = self.pulse_mixer.snapshot();
        for matcher in [
            AudioTargetMatcher::DefaultSink,
            AudioTargetMatcher::DefaultSource,
            AudioTargetMatcher::AppName("Discord".into()),
            AudioTargetMatcher::AppName("Spotify".into()),
            AudioTargetMatcher::AppName("Firefox".into()),
        ] {
            if let Some((pct, muted)) = self.pulse_mixer.query_target_state(&matcher) {
                self.navigator.overlay.audio_levels.insert(matcher.label(), (pct, muted));
            }
        }
        if let Some(st) = self
            .pulse_mixer
            .query_target_state(&AudioTargetMatcher::AppName("Discord".into()))
        {
            self.navigator.overlay.audio_levels.insert("Discord Input".into(), st);
        }

        // OBS live state
        self.navigator.overlay.obs = self.obs_client.state();

        // Camera V4L2 live bounds
        self.navigator.overlay.camera = self.camera.snapshot();

        // MPRIS2 live track
        if let Some(media) = self.mpris.poll_state() {
            self.navigator.overlay.media = media;
        }

        // SDK v2 overrides
        let sdk_snap = self.sdk_host.snapshot();
        self.navigator.overlay.sdk_overrides = sdk_snap.slot_overrides;
    }

    pub fn execute_commands(&mut self, cmds: Vec<ExecutionCommand>) {
        for cmd in cmds {
            match cmd {
                ExecutionCommand::SetBrightness(b) => {
                    let _ = self.driver.set_brightness(b);
                    self.push_log(format!("Brightness -> {b}%"));
                }
                ExecutionCommand::SwitchProfile(pid) => {
                    self.select_profile(pid);
                }
                ExecutionCommand::NotifySdkKey {
                    plugin_uuid,
                    action_uuid,
                    context,
                    down,
                    settings,
                } => {
                    self.sdk_host
                        .send_key_event(&plugin_uuid, &action_uuid, &context, down, &settings);
                }
                ExecutionCommand::NotifySdkDial {
                    plugin_uuid,
                    action_uuid,
                    context,
                    event,
                    settings,
                } => {
                    self.sdk_host
                        .send_dial_event(&plugin_uuid, &action_uuid, &context, event, &settings);
                }
                ExecutionCommand::NotifySdkTouch {
                    plugin_uuid,
                    action_uuid,
                    context,
                    x,
                    y,
                    long_press,
                    settings,
                } => {
                    self.sdk_host.send_touch_event(
                        &plugin_uuid,
                        &action_uuid,
                        &context,
                        (x, y),
                        long_press,
                        &settings,
                    );
                }
                ExecutionCommand::TriggerAction {
                    slot_label,
                    action,
                    ticks,
                } => {
                    self.execute_action(&slot_label, &action, ticks);
                }
            }
        }
        self.sync_subsystems_into_overlay();
        self.navigator.mark_dirty();
    }

    fn execute_action(&mut self, label: &str, action: &ActionKind, ticks: i8) {
        match action {
            ActionKind::Hotkey { keys } => match self.input_synth.send_hotkey(keys) {
                Ok(()) => self.push_log(format!("[{label}] Hotkey {}", keys.join("+"))),
                Err(e) => self.push_log(format!("[{label}] Hotkey err: {e}")),
            },
            ActionKind::TextSnippet { text, send_enter } => {
                let _ = self.input_synth.send_text(text, *send_enter);
                self.push_log(format!("[{label}] Typed snippet"));
            }
            ActionKind::OpenUrl { url } => match open_url_in_browser(url) {
                Ok(()) => self.push_log(format!("[{label}] Opened {url}")),
                Err(e) => self.push_log(format!("[{label}] Open URL err: {e}")),
            },
            ActionKind::OpenApp { command, args } => match launch_app(command, args) {
                Ok(()) => self.push_log(format!("[{label}] Launched {command}")),
                Err(e) => self.push_log(format!("[{label}] Launch err: {e}")),
            },
            ActionKind::CloseActiveWindow => {
                let _ = close_active_window(&mut self.input_synth);
                self.push_log(format!("[{label}] Close Window"));
            }
            ActionKind::Multimedia { cmd } => {
                let _ = self.input_synth.send_media(*cmd);
                self.push_log(format!("[{label}] Media {cmd:?}"));
            }
            ActionKind::AudioVolume { target, step_pct } => {
                let delta = step_pct.saturating_mul(ticks);
                match self.pulse_mixer.adjust_volume(target.clone(), delta) {
                    Ok((pct, muted)) => {
                        self.navigator.sync_audio_hint(target, pct, muted);
                        self.push_log(format!("[{label}] {} -> {pct}%", target.label()));
                    }
                    Err(e) => {
                        // Graceful local level fallback when stream not yet running
                        let key = target.label();
                        let cur = self.navigator.overlay.audio_levels.get(&key).copied().unwrap_or((75, false));
                        let next = (cur.0 as i16 + delta as i16).clamp(0, 100) as u8;
                        self.navigator.overlay.audio_levels.insert(key, (next, cur.1));
                        self.push_log(format!("[{label}] Volume {next}% ({e})"));
                    }
                }
            }
            ActionKind::AudioMute { target } => {
                match self.pulse_mixer.toggle_mute(target.clone()) {
                    Ok((pct, muted)) => {
                        self.navigator.sync_audio_hint(target, pct, muted);
                        self.push_log(format!(
                            "[{label}] {} {}",
                            target.label(),
                            if muted { "MUTED" } else { "UNMUTED" }
                        ));
                    }
                    Err(e) => {
                        let key = target.label();
                        let cur = self.navigator.overlay.audio_levels.get(&key).copied().unwrap_or((75, false));
                        self.navigator.overlay.audio_levels.insert(key, (cur.0, !cur.1));
                        self.push_log(format!("[{label}] Mute toggled ({e})"));
                    }
                }
            }
            ActionKind::DiscordVoice { control, step_pct } => {
                let matcher = AudioTargetMatcher::AppName("Discord".into());
                let key = match control {
                    DiscordControlKind::InputVolume | DiscordControlKind::ToggleMute => "Discord Input",
                    DiscordControlKind::OutputVolume | DiscordControlKind::ToggleDeafen => "Discord",
                };
                match control {
                    DiscordControlKind::InputVolume | DiscordControlKind::OutputVolume => {
                        let delta = step_pct.saturating_mul(ticks);
                        let res = self.pulse_mixer.adjust_volume(matcher, delta);
                        let (pct, muted) = match res {
                            Ok(v) => v,
                            Err(_) => {
                                let cur = self.navigator.overlay.audio_levels.get(key).copied().unwrap_or((80, false));
                                ((cur.0 as i16 + delta as i16).clamp(0, 100) as u8, cur.1)
                            }
                        };
                        self.navigator.overlay.audio_levels.insert(key.to_string(), (pct, muted));
                        self.push_log(format!("[{label}] {key} -> {pct}%"));
                    }
                    DiscordControlKind::ToggleMute | DiscordControlKind::ToggleDeafen => {
                        let (pct, muted) = match self.pulse_mixer.toggle_mute(matcher) {
                            Ok(v) => v,
                            Err(_) => {
                                let cur = self.navigator.overlay.audio_levels.get(key).copied().unwrap_or((80, false));
                                (cur.0, !cur.1)
                            }
                        };
                        self.navigator.overlay.audio_levels.insert(key.to_string(), (pct, muted));
                        self.push_log(format!("[{label}] {key} {}", if muted { "MUTED" } else { "LIVE" }));
                    }
                }
            }
            ActionKind::SoundboardPlay {
                path,
                preset,
                volume_pct,
                mode,
            } => {
                let id = Uuid::new_v4();
                match self
                    .soundboard
                    .trigger(id, path, preset.as_deref(), *volume_pct, *mode)
                {
                    Ok(()) => self.push_log(format!("[{label}] Soundboard play")),
                    Err(e) => self.push_log(format!("[{label}] Soundboard err: {e}")),
                }
            }
            ActionKind::SoundboardStopAll => {
                self.soundboard.stop_all();
                self.push_log(format!("[{label}] Soundboard Stop All"));
            }
            ActionKind::Obs(obs_act) => match self.obs_client.execute(obs_act.clone(), ticks) {
                Ok(msg) => self.push_log(format!("[{label}] {msg}")),
                Err(e) => {
                    // Also preview volume dial changes visually in offline mode
                    if let panda_deck_core::ObsAction::MixerVolume { input, step_pct } = obs_act {
                        let cur = self
                            .navigator
                            .overlay
                            .obs
                            .mixer_levels
                            .get(input)
                            .copied()
                            .unwrap_or((0.75, false));
                        let next = (cur.0 + (*step_pct / 100.0) * (ticks as f32)).clamp(0.0, 1.0);
                        self.navigator
                            .overlay
                            .obs
                            .mixer_levels
                            .insert(input.clone(), (next, cur.1));
                    }
                    self.push_log(format!("[{label}] OBS: {e}"));
                }
            },
            ActionKind::SpotifyMedia {
                command, volume_step, ..
            } => {
                let actual = match command {
                    panda_deck_core::MediaAction::VolumeStep(_) => {
                        panda_deck_core::MediaAction::VolumeStep(*volume_step)
                    }
                    other => *other,
                };
                match self.mpris.execute(actual, ticks) {
                    Ok(st) => {
                        self.navigator.overlay.media = st;
                        self.push_log(format!("[{label}] MPRIS {actual:?}"));
                    }
                    Err(e) => {
                        if let panda_deck_core::MediaAction::VolumeStep(s) = actual {
                            let cur = self.navigator.overlay.media.volume_pct;
                            self.navigator.overlay.media.volume_pct =
                                (cur as i16 + (s * ticks) as i16).clamp(0, 100) as u8;
                        }
                        self.push_log(format!("[{label}] Spotify/MPRIS: {e}"));
                    }
                }
            }
            ActionKind::TwitchCreateClip => match self.twitch.create_clip() {
                Ok(c) => self.push_log(format!("[{label}] Twitch Clip created: {}", c.edit_url)),
                Err(e) => self.push_log(format!("[{label}] Twitch: {e}")),
            },
            ActionKind::TwitchMarker { description } => {
                match self.twitch.create_marker(description) {
                    Ok(m) => self.push_log(format!("[{label}] {m}")),
                    Err(e) => self.push_log(format!("[{label}] Twitch: {e}")),
                }
            }
            ActionKind::TwitchChatAnnouncement { message } => {
                match self.twitch.send_announcement(message) {
                    Ok(m) => self.push_log(format!("[{label}] {m}")),
                    Err(e) => self.push_log(format!("[{label}] Twitch: {e}")),
                }
            }
            ActionKind::TwitchViewerCount => match self.twitch.fetch_viewer_count() {
                Ok(v) => {
                    self.navigator.overlay.twitch_viewers = v;
                    self.push_log(format!("[{label}] Viewers: {v:?}"));
                }
                Err(e) => self.push_log(format!("[{label}] Twitch: {e}")),
            },
            ActionKind::CameraAdjust {
                param,
                step,
                push_resets_auto,
            } => match self.camera.adjust(*param, *step, ticks, *push_resets_auto) {
                Ok(val) => self.push_log(format!("[{label}] Camera {} -> {val}", param.label())),
                Err(e) => self.push_log(format!("[{label}] Camera err: {e}")),
            },
            ActionKind::CameraPreset { param, value } => match self.camera.set_preset(*param, *value) {
                Ok(val) => self.push_log(format!("[{label}] Camera {} = {val}", param.label())),
                Err(e) => self.push_log(format!("[{label}] Camera err: {e}")),
            },
            _ => {}
        }
    }

    pub fn hardware_key_rgba(&self, idx: usize) -> RgbaImage {
        if let Some(ref vh) = self.virtual_handle {
            if let Ok(snap) = vh.snapshot() {
                if let Some(img) = snap.keys.get(idx) {
                    return img.clone();
                }
            }
        }
        self.driver.renderer().render_key_image(&self.last_cached_keys[idx])
    }

    pub fn hardware_strip_rgba(&self) -> RgbaImage {
        if let Some(ref vh) = self.virtual_handle {
            if let Ok(snap) = vh.snapshot() {
                return snap.strip;
            }
        }
        let page_count = self
            .config
            .active_profile()
            .map(|p| p.root_pages.len().max(1))
            .unwrap_or(1);
        self.driver.renderer().render_strip_full_image(
            &self.last_cached_dials,
            self.navigator.active_page_index,
            page_count,
        )
    }

    pub fn recent_packets(&self) -> Vec<HidPacketLogEntry> {
        if let Some(ref vh) = self.virtual_handle {
            if let Ok(snap) = vh.snapshot() {
                return snap.packet_log;
            }
        }
        self.driver.recent_packets()
    }

    pub fn sdk_snapshot(&self) -> SdkHostSnapshot {
        self.sdk_host.snapshot()
    }

    pub fn push_log(&mut self, msg: impl Into<String>) {
        if self.action_log.len() >= 120 {
            self.action_log.pop_front();
        }
        self.action_log.push_back(ActionLogEntry {
            time_str: chrono::Local::now().format("%H:%M:%S").to_string(),
            message: msg.into(),
        });
    }

    fn load_custom_images_for_active_profile(&mut self) {
        let Some(p) = self.config.active_profile() else {
            return;
        };
        let mut paths = Vec::new();
        for pg in &p.root_pages {
            for k in pg.keys.iter().flatten() {
                if let Some(ref cp) = k.custom_icon_path {
                    paths.push(cp.clone());
                }
            }
        }
        for pg in p.folders.values() {
            for k in pg.keys.iter().flatten() {
                if let Some(ref cp) = k.custom_icon_path {
                    paths.push(cp.clone());
                }
            }
        }
        for path in paths {
            if let std::collections::hash_map::Entry::Vacant(e) =
                self.navigator.overlay.custom_image_cache.entry(path)
            {
                if let Ok(img) = image::open(e.key()) {
                    e.insert(Arc::new(img.to_rgba8()));
                }
            }
        }
    }
}

fn open_driver_for_mode(mode: HardwareConnectionMode) -> (StreamDeckDriver, Option<VirtualDeviceHandle>) {
    if mode != HardwareConnectionMode::ForceVirtual {
        if let Ok(phys) = PhysicalHidTransport::open_first_stream_deck_plus() {
            return (StreamDeckDriver::new(Box::new(phys)), None);
        }
    }
    let (vdev, handle) = VirtualStreamDeckPlus::new("PANDA-VSD-0084");
    (StreamDeckDriver::new(Box::new(vdev)), Some(handle))
}

pub fn run_daemon_loop(mode: HardwareConnectionMode) {
    let mut rt = PandaDeckRuntime::initialize(mode);
    println!(
        "Panda Deck daemon running ({}). Press Ctrl+C to stop.",
        rt.driver.info().name
    );
    loop {
        rt.step_runtime();
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
