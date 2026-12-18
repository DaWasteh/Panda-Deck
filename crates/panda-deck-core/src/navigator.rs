use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use chrono::Local;
use image::RgbaImage;
use panda_deck_hid::{
    DialStripCardSpec, DialStripLayout, HardwareEvent, KeyIconKind, KeyVisualSpec,
    StreamDeckDriver, STREAM_DECK_PLUS_DIALS, STREAM_DECK_PLUS_KEYS,
};
use uuid::Uuid;

use crate::model::{
    ActionKind, AppConfig, AudioTargetMatcher, CameraControlParam, DiscordControlKind,
    MultiActionStep, ObsAction, Page, Profile,
};

#[derive(Debug, Clone)]
pub enum ExecutionCommand {
    TriggerAction {
        slot_label: String,
        action: ActionKind,
        ticks: i8,
    },
    SetBrightness(u8),
    SwitchProfile(Uuid),
    NotifySdkDial {
        plugin_uuid: String,
        action_uuid: String,
        context: String,
        event: SdkInputEvent,
        settings: serde_json::Value,
    },
    NotifySdkKey {
        plugin_uuid: String,
        action_uuid: String,
        context: String,
        down: bool,
        settings: serde_json::Value,
    },
    NotifySdkTouch {
        plugin_uuid: String,
        action_uuid: String,
        context: String,
        x: u16,
        y: u16,
        long_press: bool,
        settings: serde_json::Value,
    },
}

#[derive(Debug, Clone, Copy)]
pub enum SdkInputEvent {
    DialRotate(i8),
    DialDown,
    DialUp,
}

#[derive(Debug, Clone)]
pub struct TimerRuntimeState {
    pub total_secs: u64,
    pub remaining_secs: u64,
    pub running: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ObsRuntimeState {
    pub connected: bool,
    pub current_scene: String,
    pub preview_scene: String,
    pub streaming: bool,
    pub recording: bool,
    pub record_paused: bool,
    pub mixer_levels: HashMap<String, (f32, bool)>, // input -> (0.0..=1.0, muted)
}

#[derive(Debug, Clone, Default)]
pub struct MediaRuntimeState {
    pub player_name: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat_mode: String,
    pub volume_pct: u8,
}

#[derive(Debug, Clone, Default)]
pub struct CameraRuntimeState {
    pub connected: bool,
    pub values: HashMap<CameraControlParam, (i32, i32, i32, bool)>, // (val, min, max, is_auto)
}

#[derive(Debug, Clone, Default)]
pub struct SdkSlotOverride {
    pub title: Option<String>,
    pub image: Option<Arc<RgbaImage>>,
    pub state: u8,
    pub strip_title: Option<String>,
    pub strip_value: Option<String>,
    pub strip_indicator: Option<f32>,
    pub strip_layout: Option<DialStripLayout>,
}

#[derive(Debug, Clone)]
pub struct RuntimeOverlayState {
    pub clock_hhmmss: String,
    pub clock_hhmm: String,
    pub timers: HashMap<Uuid, TimerRuntimeState>,
    pub toggle_states: HashMap<Uuid, bool>,
    pub audio_levels: HashMap<String, (u8, bool)>, // target label -> (pct, muted)
    pub soundboard_progress: HashMap<Uuid, f32>,
    pub obs: ObsRuntimeState,
    pub media: MediaRuntimeState,
    pub camera: CameraRuntimeState,
    pub twitch_viewers: Option<u32>,
    pub sdk_overrides: HashMap<String, SdkSlotOverride>,
    pub custom_image_cache: HashMap<String, Arc<RgbaImage>>,
    pub active_window_class: String,
}

impl Default for RuntimeOverlayState {
    fn default() -> Self {
        Self {
            clock_hhmmss: Local::now().format("%H:%M:%S").to_string(),
            clock_hhmm: Local::now().format("%H:%M").to_string(),
            timers: HashMap::new(),
            toggle_states: HashMap::new(),
            audio_levels: HashMap::new(),
            soundboard_progress: HashMap::new(),
            obs: ObsRuntimeState::default(),
            media: MediaRuntimeState::default(),
            camera: CameraRuntimeState::default(),
            twitch_viewers: None,
            sdk_overrides: HashMap::new(),
            custom_image_cache: HashMap::new(),
            active_window_class: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct DelayedAction {
    due_ms: u64,
    label: String,
    action: ActionKind,
}

/// Stateful navigation, folder stack, sleep/wake, Dial Stack, and action dispatcher.
pub struct Navigator {
    pub active_page_index: usize,
    pub folder_stack: Vec<Uuid>,
    pub sleeping: bool,
    pub saved_brightness: u8,
    pub overlay: RuntimeOverlayState,
    delayed_queue: VecDeque<DelayedAction>,
    last_render_dirty: bool,
}

impl Default for Navigator {
    fn default() -> Self {
        Self::new()
    }
}

impl Navigator {
    pub fn new() -> Self {
        Self {
            active_page_index: 0,
            folder_stack: Vec::new(),
            sleeping: false,
            saved_brightness: 80,
            overlay: RuntimeOverlayState::default(),
            delayed_queue: VecDeque::new(),
            last_render_dirty: true,
        }
    }

    pub fn mark_dirty(&mut self) {
        self.last_render_dirty = true;
    }

    pub fn take_dirty(&mut self) -> bool {
        let d = self.last_render_dirty;
        self.last_render_dirty = false;
        d
    }

    pub fn reset_for_profile(&mut self, profile: &Profile) {
        self.active_page_index = 0;
        self.folder_stack.clear();
        self.sleeping = false;
        self.saved_brightness = profile.brightness;
        self.last_render_dirty = true;
    }

    pub fn current_page<'a>(&self, profile: &'a Profile) -> Option<&'a Page> {
        if let Some(folder_id) = self.folder_stack.last() {
            if let Some(folder) = profile.folders.get(folder_id) {
                return Some(folder);
            }
        }
        profile.root_pages.get(self.active_page_index).or_else(|| profile.root_pages.first())
    }

    pub fn current_page_mut<'a>(&mut self, profile: &'a mut Profile) -> Option<&'a mut Page> {
        if let Some(folder_id) = self.folder_stack.last().copied() {
            if profile.folders.contains_key(&folder_id) {
                return profile.folders.get_mut(&folder_id);
            }
        }
        let idx = self.active_page_index.min(profile.root_pages.len().saturating_sub(1));
        self.active_page_index = idx;
        profile.root_pages.get_mut(idx)
    }

    pub fn breadcrumb(&self, profile: &Profile) -> String {
        if self.folder_stack.is_empty() {
            let page_name = profile
                .root_pages
                .get(self.active_page_index)
                .map(|p| p.name.as_str())
                .unwrap_or("Page 1");
            format!("{} / {}", profile.name, page_name)
        } else {
            let mut parts = vec![profile.name.clone()];
            for fid in &self.folder_stack {
                let name = profile
                    .folders
                    .get(fid)
                    .map(|f| f.name.clone())
                    .unwrap_or_else(|| "Folder".to_string());
                parts.push(name);
            }
            parts.join(" / ")
        }
    }

    pub fn select_page(&mut self, profile: &Profile, index: usize) {
        if !profile.root_pages.is_empty() {
            self.folder_stack.clear();
            self.active_page_index = index.min(profile.root_pages.len() - 1);
            self.last_render_dirty = true;
        }
    }

    pub fn next_page(&mut self, profile: &Profile) {
        if profile.root_pages.len() > 1 {
            self.folder_stack.clear();
            self.active_page_index = (self.active_page_index + 1) % profile.root_pages.len();
            self.last_render_dirty = true;
        }
    }

    pub fn prev_page(&mut self, profile: &Profile) {
        if profile.root_pages.len() > 1 {
            self.folder_stack.clear();
            self.active_page_index = if self.active_page_index == 0 {
                profile.root_pages.len() - 1
            } else {
                self.active_page_index - 1
            };
            self.last_render_dirty = true;
        }
    }

    /// Processes a hardware event against the active profile and returns concrete subsystem commands.
    pub fn handle_hardware_event(
        &mut self,
        config: &mut AppConfig,
        event: HardwareEvent,
        now_ms: u64,
    ) -> Vec<ExecutionCommand> {
        let mut cmds = Vec::new();

        // Any physical press/rotation/touch while sleeping wakes the device immediately
        if self.sleeping {
            let is_wake_trigger = matches!(
                event,
                HardwareEvent::KeyDown(_)
                    | HardwareEvent::DialDown(_)
                    | HardwareEvent::DialRotate { .. }
                    | HardwareEvent::TouchTap { .. }
                    | HardwareEvent::TouchLongPress { .. }
                    | HardwareEvent::TouchSwipe { .. }
            );
            if is_wake_trigger {
                self.sleeping = false;
                let restore = self.saved_brightness.max(15);
                if let Some(p) = config.active_profile_mut() {
                    p.brightness = restore;
                }
                cmds.push(ExecutionCommand::SetBrightness(restore));
                self.last_render_dirty = true;
                return cmds;
            }
            return cmds;
        }

        let Some(profile) = config.active_profile_mut() else {
            return cmds;
        };

        match event {
            HardwareEvent::KeyDown(key_idx) => {
                let Some(slot) = self
                    .current_page(profile)
                    .and_then(|p| p.keys.get(key_idx as usize))
                    .and_then(|o| o.clone())
                else {
                    return cmds;
                };
                self.dispatch_key_action(profile, &slot.id, &slot.title, &slot.action, true, now_ms, &mut cmds);
            }
            HardwareEvent::KeyUp(key_idx) => {
                let Some(slot) = self
                    .current_page(profile)
                    .and_then(|p| p.keys.get(key_idx as usize))
                    .and_then(|o| o.clone())
                else {
                    return cmds;
                };
                if let ActionKind::SdkPluginAction {
                    plugin_uuid,
                    action_uuid,
                    settings,
                } = &slot.action
                {
                    cmds.push(ExecutionCommand::NotifySdkKey {
                        plugin_uuid: plugin_uuid.clone(),
                        action_uuid: action_uuid.clone(),
                        context: slot.id.to_string(),
                        down: false,
                        settings: settings.clone(),
                    });
                }
            }
            HardwareEvent::DialRotate { dial, ticks } => {
                let Some(binding) = self
                    .current_page(profile)
                    .and_then(|p| p.dials.get(dial as usize))
                    .and_then(|d| d.as_ref())
                    .and_then(|d| d.active().cloned())
                else {
                    return cmds;
                };
                if let ActionKind::SdkPluginAction {
                    plugin_uuid,
                    action_uuid,
                    settings,
                } = &binding.rotate_action
                {
                    cmds.push(ExecutionCommand::NotifySdkDial {
                        plugin_uuid: plugin_uuid.clone(),
                        action_uuid: action_uuid.clone(),
                        context: binding.id.to_string(),
                        event: SdkInputEvent::DialRotate(ticks),
                        settings: settings.clone(),
                    });
                } else {
                    cmds.push(ExecutionCommand::TriggerAction {
                        slot_label: binding.title.clone(),
                        action: binding.rotate_action.clone(),
                        ticks,
                    });
                }
                self.last_render_dirty = true;
            }
            HardwareEvent::DialDown(dial) => {
                let (is_stack, binding_opt) = {
                    let page = self.current_page(profile);
                    let slot = page.and_then(|p| p.dials.get(dial as usize)).and_then(|d| d.as_ref());
                    (
                        slot.map(|s| s.is_stack()).unwrap_or(false),
                        slot.and_then(|s| s.active().cloned()),
                    )
                };

                let Some(binding) = binding_opt else {
                    return cmds;
                };

                if matches!(binding.push_action, ActionKind::NoOp) && is_stack {
                    if let Some(page) = self.current_page_mut(profile) {
                        if let Some(Some(slot)) = page.dials.get_mut(dial as usize) {
                            slot.cycle_next();
                            self.last_render_dirty = true;
                        }
                    }
                    return cmds;
                }

                if let ActionKind::SdkPluginAction {
                    plugin_uuid,
                    action_uuid,
                    settings,
                } = &binding.push_action
                {
                    cmds.push(ExecutionCommand::NotifySdkDial {
                        plugin_uuid: plugin_uuid.clone(),
                        action_uuid: action_uuid.clone(),
                        context: binding.id.to_string(),
                        event: SdkInputEvent::DialDown,
                        settings: settings.clone(),
                    });
                } else {
                    self.dispatch_key_action(
                        profile,
                        &binding.id,
                        &binding.title,
                        &binding.push_action,
                        true,
                        now_ms,
                        &mut cmds,
                    );
                }
                self.last_render_dirty = true;
            }
            HardwareEvent::DialUp(dial) => {
                let Some(binding) = self
                    .current_page(profile)
                    .and_then(|p| p.dials.get(dial as usize))
                    .and_then(|d| d.as_ref())
                    .and_then(|d| d.active().cloned())
                else {
                    return cmds;
                };
                if let ActionKind::SdkPluginAction {
                    plugin_uuid,
                    action_uuid,
                    settings,
                } = &binding.push_action
                {
                    cmds.push(ExecutionCommand::NotifySdkDial {
                        plugin_uuid: plugin_uuid.clone(),
                        action_uuid: action_uuid.clone(),
                        context: binding.id.to_string(),
                        event: SdkInputEvent::DialUp,
                        settings: settings.clone(),
                    });
                }
            }
            HardwareEvent::TouchTap { x, y, zone } => {
                let (is_stack, binding_opt) = {
                    let slot = self
                        .current_page(profile)
                        .and_then(|p| p.dials.get(zone as usize))
                        .and_then(|d| d.as_ref());
                    (
                        slot.map(|s| s.is_stack()).unwrap_or(false),
                        slot.and_then(|s| s.active().cloned()),
                    )
                };
                if let Some(binding) = binding_opt {
                    if let Some(ref tap_action) = binding.touch_tap_action {
                        self.dispatch_key_action(
                            profile,
                            &binding.id,
                            &binding.title,
                            tap_action,
                            true,
                            now_ms,
                            &mut cmds,
                        );
                    } else if is_stack {
                        // Tapping a Dial Stack zone cycles to the next stacked tool cleanly
                        if let Some(page) = self.current_page_mut(profile) {
                            if let Some(Some(slot)) = page.dials.get_mut(zone as usize) {
                                slot.cycle_next();
                                self.last_render_dirty = true;
                            }
                        }
                    } else if let ActionKind::SdkPluginAction {
                        plugin_uuid,
                        action_uuid,
                        settings,
                    } = &binding.rotate_action
                    {
                        cmds.push(ExecutionCommand::NotifySdkTouch {
                            plugin_uuid: plugin_uuid.clone(),
                            action_uuid: action_uuid.clone(),
                            context: binding.id.to_string(),
                            x,
                            y,
                            long_press: false,
                            settings: settings.clone(),
                        });
                    } else {
                        self.dispatch_key_action(
                            profile,
                            &binding.id,
                            &binding.title,
                            &binding.push_action,
                            true,
                            now_ms,
                            &mut cmds,
                        );
                    }
                }
            }
            HardwareEvent::TouchLongPress { x, y, zone } => {
                if let Some(binding) = self
                    .current_page(profile)
                    .and_then(|p| p.dials.get(zone as usize))
                    .and_then(|d| d.as_ref())
                    .and_then(|d| d.active().cloned())
                {
                    if let ActionKind::SdkPluginAction {
                        plugin_uuid,
                        action_uuid,
                        settings,
                    } = &binding.rotate_action
                    {
                        cmds.push(ExecutionCommand::NotifySdkTouch {
                            plugin_uuid: plugin_uuid.clone(),
                            action_uuid: action_uuid.clone(),
                            context: binding.id.to_string(),
                            x,
                            y,
                            long_press: true,
                            settings: settings.clone(),
                        });
                    } else if let Some(page) = self.current_page_mut(profile) {
                        if let Some(Some(slot)) = page.dials.get_mut(zone as usize) {
                            if slot.is_stack() {
                                slot.cycle_next();
                                self.last_render_dirty = true;
                            }
                        }
                    }
                }
            }
            HardwareEvent::TouchSwipe { x0, y0, x1, y1 } => {
                let dx = x1 as i32 - x0 as i32;
                let dy = y1 as i32 - y0 as i32;
                if dx.abs() >= 80 && dx.abs() > dy.abs() * 2 {
                    if dx < 0 {
                        // Swipe left -> advance page
                        self.next_page(profile);
                    } else {
                        // Swipe right -> previous page
                        self.prev_page(profile);
                    }
                }
            }
        }

        cmds
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_key_action(
        &mut self,
        profile: &mut Profile,
        slot_id: &Uuid,
        label: &str,
        action: &ActionKind,
        is_down: bool,
        now_ms: u64,
        cmds: &mut Vec<ExecutionCommand>,
    ) {
        if !is_down {
            return;
        }
        match action {
            ActionKind::NoOp | ActionKind::PageIndicator => {}
            ActionKind::OpenFolder { folder_id } => {
                if profile.folders.contains_key(folder_id) {
                    self.folder_stack.push(*folder_id);
                    self.last_render_dirty = true;
                }
            }
            ActionKind::BackToParent => {
                if !self.folder_stack.is_empty() {
                    self.folder_stack.pop();
                    self.last_render_dirty = true;
                }
            }
            ActionKind::NextPage => {
                self.next_page(profile);
            }
            ActionKind::PrevPage => {
                self.prev_page(profile);
            }
            ActionKind::SwitchProfile { profile_id } => {
                cmds.push(ExecutionCommand::SwitchProfile(*profile_id));
            }
            ActionKind::Brightness { step_pct } => {
                let next = (profile.brightness as i16 + *step_pct as i16).clamp(5, 100) as u8;
                profile.brightness = next;
                self.saved_brightness = next;
                cmds.push(ExecutionCommand::SetBrightness(next));
                self.last_render_dirty = true;
            }
            ActionKind::SleepDisplay => {
                self.saved_brightness = profile.brightness.max(15);
                self.sleeping = true;
                cmds.push(ExecutionCommand::SetBrightness(0));
            }
            ActionKind::Timer { duration_secs } => {
                let entry = self.overlay.timers.entry(*slot_id).or_insert(TimerRuntimeState {
                    total_secs: (*duration_secs).max(1),
                    remaining_secs: (*duration_secs).max(1),
                    running: false,
                });
                if entry.remaining_secs == 0 {
                    entry.remaining_secs = entry.total_secs;
                    entry.running = true;
                } else {
                    entry.running = !entry.running;
                }
                self.last_render_dirty = true;
            }
            ActionKind::HotkeySwitch { first, second } => {
                let state = self.overlay.toggle_states.entry(*slot_id).or_insert(false);
                let chosen = if *state { second.clone() } else { first.clone() };
                *state = !*state;
                cmds.push(ExecutionCommand::TriggerAction {
                    slot_label: label.to_string(),
                    action: ActionKind::Hotkey { keys: chosen },
                    ticks: 1,
                });
                self.last_render_dirty = true;
            }
            ActionKind::MultiAction { steps } => {
                self.enqueue_multi_steps(label, steps, now_ms, cmds);
            }
            ActionKind::MultiActionSwitch { state_a, state_b } => {
                let state = self.overlay.toggle_states.entry(*slot_id).or_insert(false);
                let steps = if *state { state_b } else { state_a };
                *state = !*state;
                self.enqueue_multi_steps(label, steps, now_ms, cmds);
                self.last_render_dirty = true;
            }
            ActionKind::SdkPluginAction {
                plugin_uuid,
                action_uuid,
                settings,
            } => {
                cmds.push(ExecutionCommand::NotifySdkKey {
                    plugin_uuid: plugin_uuid.clone(),
                    action_uuid: action_uuid.clone(),
                    context: slot_id.to_string(),
                    down: true,
                    settings: settings.clone(),
                });
            }
            other => {
                cmds.push(ExecutionCommand::TriggerAction {
                    slot_label: label.to_string(),
                    action: other.clone(),
                    ticks: 1,
                });
            }
        }
    }

    fn enqueue_multi_steps(
        &mut self,
        base_label: &str,
        steps: &[MultiActionStep],
        now_ms: u64,
        immediate: &mut Vec<ExecutionCommand>,
    ) {
        let mut offset_ms = 0u64;
        for step in steps {
            match step {
                MultiActionStep::DelayMs(ms) => {
                    offset_ms += *ms;
                }
                MultiActionStep::Action { label, action } => {
                    let step_label = if label.is_empty() {
                        base_label.to_string()
                    } else {
                        label.clone()
                    };
                    if offset_ms == 0 {
                        immediate.push(ExecutionCommand::TriggerAction {
                            slot_label: step_label,
                            action: (**action).clone(),
                            ticks: 1,
                        });
                    } else {
                        self.delayed_queue.push_back(DelayedAction {
                            due_ms: now_ms + offset_ms,
                            label: step_label,
                            action: (**action).clone(),
                        });
                    }
                }
            }
        }
    }

    /// Pops any delayed Multi-Action steps whose delay timer has elapsed.
    pub fn poll_due_commands(&mut self, now_ms: u64) -> Vec<ExecutionCommand> {
        let mut ready = Vec::new();
        let mut remaining = VecDeque::new();
        while let Some(item) = self.delayed_queue.pop_front() {
            if item.due_ms <= now_ms {
                ready.push(ExecutionCommand::TriggerAction {
                    slot_label: item.label,
                    action: item.action,
                    ticks: 1,
                });
            } else {
                remaining.push_back(item);
            }
        }
        self.delayed_queue = remaining;
        ready
    }

    /// Advances active timers and updates live clock text once per second.
    pub fn tick_1hz(&mut self) {
        let now = Local::now();
        let hhmmss = now.format("%H:%M:%S").to_string();
        if self.overlay.clock_hhmmss != hhmmss {
            self.overlay.clock_hhmmss = hhmmss;
            self.overlay.clock_hhmm = now.format("%H:%M").to_string();
            self.last_render_dirty = true;
        }
        for timer in self.overlay.timers.values_mut() {
            if timer.running && timer.remaining_secs > 0 {
                timer.remaining_secs -= 1;
                if timer.remaining_secs == 0 {
                    timer.running = false;
                }
                self.last_render_dirty = true;
            }
        }
    }

    /// Builds visual key specs & dial strip cards for the active page/folder, then transmits to `StreamDeckDriver`.
    pub fn build_page_visuals(
        &self,
        profile: &Profile,
    ) -> ([KeyVisualSpec; STREAM_DECK_PLUS_KEYS], [DialStripCardSpec; STREAM_DECK_PLUS_DIALS]) {
        let page = self.current_page(profile);
        let keys: [KeyVisualSpec; STREAM_DECK_PLUS_KEYS] = std::array::from_fn(|i| {
            let Some(slot) = page.and_then(|p| p.keys[i].as_ref()) else {
                return KeyVisualSpec {
                    title: String::new(),
                    badge: None,
                    bg_top: [16, 19, 27],
                    bg_bottom: [11, 13, 19],
                    accent: [48, 56, 74],
                    icon: KeyIconKind::Generic,
                    active: false,
                    progress: None,
                    custom_icon: None,
                };
            };

            let mut title = slot.title.clone();
            let mut badge = slot.badge.clone();
            let mut active = self.overlay.toggle_states.get(&slot.id).copied().unwrap_or(false);
            let mut progress = self.overlay.soundboard_progress.get(&slot.id).copied();
            let mut accent = slot.accent;
            let mut custom_icon = slot
                .custom_icon_path
                .as_ref()
                .and_then(|p| self.overlay.custom_image_cache.get(p).cloned());

            match &slot.action {
                ActionKind::DigitalTime { show_seconds } => {
                    title = if *show_seconds {
                        self.overlay.clock_hhmmss.clone()
                    } else {
                        self.overlay.clock_hhmm.clone()
                    };
                }
                ActionKind::Timer { duration_secs } => {
                    let st = self.overlay.timers.get(&slot.id);
                    let rem = st.map(|t| t.remaining_secs).unwrap_or(*duration_secs);
                    let tot = st.map(|t| t.total_secs).unwrap_or(*duration_secs).max(1);
                    title = format!("{:02}:{:02}", rem / 60, rem % 60);
                    active = st.map(|t| t.running).unwrap_or(false);
                    badge = Some(if active { "RUN" } else { "PAUSE" }.to_string());
                    progress = Some(rem as f32 / tot as f32);
                }
                ActionKind::PageIndicator => {
                    title = format!(
                        "{}/{}",
                        self.active_page_index + 1,
                        profile.root_pages.len().max(1)
                    );
                }
                ActionKind::Obs(ObsAction::SwitchScene { scene, .. }) => {
                    if self.overlay.obs.current_scene == *scene {
                        active = true;
                        badge = Some("LIVE".to_string());
                        accent = [46, 204, 113];
                    } else if self.overlay.obs.preview_scene == *scene {
                        badge = Some("PVW".to_string());
                    }
                }
                ActionKind::Obs(ObsAction::ToggleStream) => {
                    active = self.overlay.obs.streaming;
                    badge = Some(if active { "ON AIR" } else { "OFF" }.to_string());
                }
                ActionKind::Obs(ObsAction::ToggleRecord) => {
                    active = self.overlay.obs.recording;
                    badge = Some(if active { "REC" } else { "IDLE" }.to_string());
                }
                ActionKind::TwitchViewerCount => {
                    if let Some(v) = self.overlay.twitch_viewers {
                        badge = Some(format!("{v}"));
                    }
                }
                ActionKind::SdkPluginAction { .. } => {
                    if let Some(ov) = self.overlay.sdk_overrides.get(&slot.id.to_string()) {
                        if let Some(ref t) = ov.title {
                            title = t.clone();
                        }
                        if let Some(ref img) = ov.image {
                            custom_icon = Some(Arc::clone(img));
                        }
                        active = ov.state > 0;
                    }
                }
                _ => {}
            }

            KeyVisualSpec {
                title,
                badge,
                bg_top: slot.bg_top,
                bg_bottom: slot.bg_bottom,
                accent,
                icon: slot.icon,
                active,
                progress,
                custom_icon,
            }
        });

        let dials: [DialStripCardSpec; STREAM_DECK_PLUS_DIALS] = std::array::from_fn(|i| {
            let Some(dial_slot) = page.and_then(|p| p.dials[i].as_ref()) else {
                return DialStripCardSpec::default();
            };
            let Some(binding) = dial_slot.active() else {
                return DialStripCardSpec::default();
            };
            let stack_badge = if dial_slot.is_stack() {
                Some((dial_slot.active_index + 1, dial_slot.items.len()))
            } else {
                None
            };

            let mut card = DialStripCardSpec {
                title: binding.title.clone(),
                value_text: "--".to_string(),
                secondary_text: None,
                accent: binding.accent,
                normalized: None,
                muted: false,
                layout: binding.layout,
                stack_badge,
                icon: binding.icon,
            };

            match &binding.rotate_action {
                ActionKind::AudioVolume { target, .. } => {
                    let key = target.label();
                    let (pct, muted) = self.overlay.audio_levels.get(&key).copied().unwrap_or((75, false));
                    card.muted = muted;
                    card.value_text = if muted {
                        "MUTED".to_string()
                    } else {
                        format!("{pct}%")
                    };
                    card.normalized = Some(if muted { 0.0 } else { pct as f32 / 100.0 });
                    card.secondary_text = Some("Pulse".to_string());
                }
                ActionKind::DiscordVoice { control, .. } => {
                    let key = match control {
                        DiscordControlKind::InputVolume | DiscordControlKind::ToggleMute => "Discord Input",
                        DiscordControlKind::OutputVolume | DiscordControlKind::ToggleDeafen => "Discord",
                    };
                    let (pct, muted) = self.overlay.audio_levels.get(key).copied().unwrap_or((80, false));
                    card.muted = muted;
                    card.value_text = if muted {
                        "MUTED".to_string()
                    } else {
                        format!("{pct}%")
                    };
                    card.normalized = Some(if muted { 0.0 } else { pct as f32 / 100.0 });
                    card.secondary_text = Some("Discord".to_string());
                }
                ActionKind::Obs(ObsAction::MixerVolume { input, .. }) => {
                    let (mul, muted) = self
                        .overlay
                        .obs
                        .mixer_levels
                        .get(input)
                        .copied()
                        .unwrap_or((0.75, false));
                    card.muted = muted;
                    let pct = (mul * 100.0).round() as u8;
                    card.value_text = if muted {
                        "MUTED".to_string()
                    } else {
                        format!("{pct}%")
                    };
                    card.normalized = Some(if muted { 0.0 } else { mul.clamp(0.0, 1.0) });
                    card.secondary_text = Some(if self.overlay.obs.connected {
                        "OBS Live".to_string()
                    } else {
                        "OBS Offline".to_string()
                    });
                }
                ActionKind::SpotifyMedia { .. } => {
                    if !self.overlay.media.title.is_empty() {
                        card.value_text = self.overlay.media.title.clone();
                        card.secondary_text = Some(format!(
                            "{} · {}%",
                            if self.overlay.media.artist.is_empty() {
                                &self.overlay.media.player_name
                            } else {
                                &self.overlay.media.artist
                            },
                            self.overlay.media.volume_pct
                        ));
                    } else {
                        card.value_text = format!("{}%", self.overlay.media.volume_pct);
                        card.secondary_text = Some(if self.overlay.media.playing {
                            "Playing".to_string()
                        } else {
                            "Paused".to_string()
                        });
                    }
                    card.normalized = Some(self.overlay.media.volume_pct as f32 / 100.0);
                }
                ActionKind::CameraAdjust { param, .. } => {
                    if let Some(&(val, min, max, is_auto)) = self.overlay.camera.values.get(param) {
                        let span = (max - min).max(1) as f32;
                        card.normalized = Some(((val - min) as f32 / span).clamp(0.0, 1.0));
                        card.value_text = match param {
                            CameraControlParam::WhiteBalanceKelvin => format!("{val}K"),
                            CameraControlParam::Zoom => format!("{val}%"),
                            _ => format!("{val}"),
                        };
                        card.secondary_text = Some(if is_auto { "Auto" } else { "Manual" }.to_string());
                    } else {
                        card.value_text = match param {
                            CameraControlParam::WhiteBalanceKelvin => "5200K".to_string(),
                            CameraControlParam::Zoom => "100%".to_string(),
                            _ => "Auto".to_string(),
                        };
                        card.normalized = Some(0.5);
                        card.secondary_text = Some("V4L2".to_string());
                    }
                }
                ActionKind::Brightness { .. } => {
                    card.value_text = format!("{}%", profile.brightness);
                    card.normalized = Some(profile.brightness as f32 / 100.0);
                    card.secondary_text = Some("LCD".to_string());
                }
                ActionKind::SdkPluginAction { .. } => {
                    if let Some(ov) = self.overlay.sdk_overrides.get(&binding.id.to_string()) {
                        if let Some(ref t) = ov.strip_title {
                            card.title = t.clone();
                        }
                        if let Some(ref v) = ov.strip_value {
                            card.value_text = v.clone();
                        }
                        if let Some(ind) = ov.strip_indicator {
                            card.normalized = Some(ind.clamp(0.0, 1.0));
                        }
                        if let Some(lay) = ov.strip_layout {
                            card.layout = lay;
                        }
                    }
                }
                _ => {
                    card.value_text = binding.title.clone();
                }
            }
            card
        });

        (keys, dials)
    }

    pub fn render_to_driver(
        &self,
        profile: &Profile,
        driver: &mut StreamDeckDriver,
    ) -> Result<(), panda_deck_hid::HidTransportError> {
        let (keys, dials) = self.build_page_visuals(profile);
        for (idx, k) in keys.iter().enumerate() {
            driver.set_key(idx as u8, k)?;
        }
        let page_count = if self.folder_stack.is_empty() {
            profile.root_pages.len().max(1)
        } else {
            1
        };
        let page_idx = if self.folder_stack.is_empty() {
            self.active_page_index
        } else {
            0
        };
        driver.set_strip_full(&dials, page_idx, page_count)?;
        Ok(())
    }

    /// Evaluates Smart Profile window class matching if configured on any profile.
    pub fn find_smart_profile_match(&self, profiles: &[Profile], window_class: &str) -> Option<Uuid> {
        if window_class.is_empty() {
            return None;
        }
        for p in profiles {
            if let Some(ref pat) = p.window_match_regex {
                if !pat.trim().is_empty() {
                    if let Ok(re) = regex::RegexBuilder::new(pat).case_insensitive(true).build() {
                        if re.is_match(window_class) {
                            return Some(p.id);
                        }
                    }
                }
            }
        }
        None
    }

    pub fn sync_audio_hint(&mut self, target: &AudioTargetMatcher, pct: u8, muted: bool) {
        self.overlay.audio_levels.insert(target.label(), (pct, muted));
        self.last_render_dirty = true;
    }
}
