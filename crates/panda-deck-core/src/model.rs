use std::collections::HashMap;

use panda_deck_hid::{DialStripLayout, KeyIconKind};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActionCategory {
    Navigation,
    System,
    VolumeController,
    Soundboard,
    ObsStudio,
    SpotifyMedia,
    Discord,
    Twitch,
    CameraHub,
    MultiAction,
    SdkPlugin,
}

impl ActionCategory {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Navigation => "Navigation & Pages",
            Self::System => "System & Hotkeys",
            Self::VolumeController => "Volume Controller (PipeWire/Pulse)",
            Self::Soundboard => "Soundboard",
            Self::ObsStudio => "OBS Studio",
            Self::SpotifyMedia => "Spotify & Media (MPRIS2)",
            Self::Discord => "Discord",
            Self::Twitch => "Twitch",
            Self::CameraHub => "Camera Hub (Facecam Pro)",
            Self::MultiAction => "Multi-Actions & Dial Stacks",
            Self::SdkPlugin => "SDK v2 Plugins",
        }
    }

    pub fn all() -> &'static [ActionCategory] {
        &[
            Self::Navigation,
            Self::System,
            Self::VolumeController,
            Self::Soundboard,
            Self::ObsStudio,
            Self::SpotifyMedia,
            Self::Discord,
            Self::Twitch,
            Self::CameraHub,
            Self::MultiAction,
            Self::SdkPlugin,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioTargetMatcher {
    DefaultSink,
    DefaultSource,
    AppName(String),
}

impl AudioTargetMatcher {
    pub fn label(&self) -> String {
        match self {
            Self::DefaultSink => "Master Output".to_string(),
            Self::DefaultSource => "Microphone Input".to_string(),
            Self::AppName(name) => name.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaAction {
    PlayPause,
    NextTrack,
    PrevTrack,
    ShuffleToggle,
    RepeatCycle,
    VolumeStep(i8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ObsSceneTarget {
    #[default]
    Program,
    Preview,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ObsAction {
    SwitchScene {
        scene: String,
        target: ObsSceneTarget,
    },
    ToggleSource {
        scene: String,
        source: String,
    },
    ToggleStream,
    ToggleRecord,
    ToggleRecordPause,
    SaveReplayBuffer,
    MixerVolume {
        input: String,
        step_pct: f32,
    },
    MixerMute {
        input: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CameraControlParam {
    Zoom,
    Pan,
    Tilt,
    Exposure,
    Gain,
    WhiteBalanceKelvin,
    Focus,
    Brightness,
    Contrast,
    Saturation,
}

impl CameraControlParam {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Zoom => "Zoom",
            Self::Pan => "Pan",
            Self::Tilt => "Tilt",
            Self::Exposure => "Exposure",
            Self::Gain => "Gain / ISO",
            Self::WhiteBalanceKelvin => "WB Kelvin",
            Self::Focus => "Focus",
            Self::Brightness => "Brightness",
            Self::Contrast => "Contrast",
            Self::Saturation => "Saturation",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SoundboardMode {
    #[default]
    Overlap,
    Toggle,
    Loop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiscordControlKind {
    InputVolume,
    OutputVolume,
    ToggleMute,
    ToggleDeafen,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MultiActionStep {
    Action {
        label: String,
        action: Box<ActionKind>,
    },
    DelayMs(u64),
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub enum ActionKind {
    #[default]
    NoOp,
    OpenFolder {
        folder_id: Uuid,
    },
    BackToParent,
    NextPage,
    PrevPage,
    PageIndicator,
    SwitchProfile {
        profile_id: Uuid,
    },
    Hotkey {
        keys: Vec<String>,
    },
    HotkeySwitch {
        first: Vec<String>,
        second: Vec<String>,
    },
    TextSnippet {
        text: String,
        send_enter: bool,
    },
    OpenUrl {
        url: String,
    },
    OpenApp {
        command: String,
        args: Vec<String>,
    },
    CloseActiveWindow,
    Multimedia {
        cmd: MediaAction,
    },
    Brightness {
        step_pct: i8,
    },
    SleepDisplay,
    Timer {
        duration_secs: u64,
    },
    DigitalTime {
        show_seconds: bool,
    },
    AudioVolume {
        target: AudioTargetMatcher,
        step_pct: i8,
    },
    AudioMute {
        target: AudioTargetMatcher,
    },
    DiscordVoice {
        control: DiscordControlKind,
        step_pct: i8,
    },
    SoundboardPlay {
        path: String,
        preset: Option<String>,
        volume_pct: u8,
        mode: SoundboardMode,
    },
    SoundboardStopAll,
    Obs(ObsAction),
    SpotifyMedia {
        command: MediaAction,
        double_press: Option<MediaAction>,
        long_press: Option<MediaAction>,
        triple_press: Option<MediaAction>,
        prefer_volume: bool,
        volume_step: i8,
        show_artwork: bool,
    },
    TwitchCreateClip,
    TwitchMarker {
        description: String,
    },
    TwitchChatAnnouncement {
        message: String,
    },
    TwitchViewerCount,
    CameraAdjust {
        param: CameraControlParam,
        step: i32,
        push_resets_auto: bool,
    },
    CameraPreset {
        param: CameraControlParam,
        value: i32,
    },
    MultiAction {
        steps: Vec<MultiActionStep>,
    },
    MultiActionSwitch {
        state_a: Vec<MultiActionStep>,
        state_b: Vec<MultiActionStep>,
    },
    SdkPluginAction {
        plugin_uuid: String,
        action_uuid: String,
        settings: serde_json::Value,
    },
}

impl ActionKind {
    pub fn category(&self) -> ActionCategory {
        match self {
            Self::OpenFolder { .. }
            | Self::BackToParent
            | Self::NextPage
            | Self::PrevPage
            | Self::PageIndicator
            | Self::SwitchProfile { .. } => ActionCategory::Navigation,
            Self::Hotkey { .. }
            | Self::HotkeySwitch { .. }
            | Self::TextSnippet { .. }
            | Self::OpenUrl { .. }
            | Self::OpenApp { .. }
            | Self::CloseActiveWindow
            | Self::Multimedia { .. }
            | Self::Brightness { .. }
            | Self::SleepDisplay
            | Self::Timer { .. }
            | Self::DigitalTime { .. }
            | Self::NoOp => ActionCategory::System,
            Self::AudioVolume { .. } | Self::AudioMute { .. } => ActionCategory::VolumeController,
            Self::SoundboardPlay { .. } | Self::SoundboardStopAll => ActionCategory::Soundboard,
            Self::Obs(_) => ActionCategory::ObsStudio,
            Self::SpotifyMedia { .. } => ActionCategory::SpotifyMedia,
            Self::DiscordVoice { .. } => ActionCategory::Discord,
            Self::TwitchCreateClip
            | Self::TwitchMarker { .. }
            | Self::TwitchChatAnnouncement { .. }
            | Self::TwitchViewerCount => ActionCategory::Twitch,
            Self::CameraAdjust { .. } | Self::CameraPreset { .. } => ActionCategory::CameraHub,
            Self::MultiAction { .. } | Self::MultiActionSwitch { .. } => ActionCategory::MultiAction,
            Self::SdkPluginAction { .. } => ActionCategory::SdkPlugin,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeySlot {
    pub id: Uuid,
    pub title: String,
    pub badge: Option<String>,
    pub bg_top: [u8; 3],
    pub bg_bottom: [u8; 3],
    pub accent: [u8; 3],
    pub icon: KeyIconKind,
    pub custom_icon_path: Option<String>,
    pub action: ActionKind,
    pub raw_elgato_uuid: Option<String>,
    pub raw_elgato_settings: Option<serde_json::Value>,
}

impl KeySlot {
    pub fn new(title: impl Into<String>, icon: KeyIconKind, accent: [u8; 3], action: ActionKind) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            badge: None,
            bg_top: [26, 32, 46],
            bg_bottom: [13, 16, 24],
            accent,
            icon,
            custom_icon_path: None,
            action,
            raw_elgato_uuid: None,
            raw_elgato_settings: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncoderBinding {
    pub id: Uuid,
    pub title: String,
    pub accent: [u8; 3],
    pub icon: KeyIconKind,
    pub layout: DialStripLayout,
    pub step_size: i8,
    pub rotate_action: ActionKind,
    pub push_action: ActionKind,
    pub touch_tap_action: Option<ActionKind>,
    pub raw_elgato_uuid: Option<String>,
    pub raw_elgato_settings: Option<serde_json::Value>,
}

impl EncoderBinding {
    pub fn new(
        title: impl Into<String>,
        icon: KeyIconKind,
        accent: [u8; 3],
        layout: DialStripLayout,
        rotate_action: ActionKind,
        push_action: ActionKind,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            accent,
            icon,
            layout,
            step_size: 2,
            rotate_action,
            push_action,
            touch_tap_action: None,
            raw_elgato_uuid: None,
            raw_elgato_settings: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialSlot {
    pub items: Vec<EncoderBinding>,
    pub active_index: usize,
}

impl DialSlot {
    pub fn single(binding: EncoderBinding) -> Self {
        Self {
            items: vec![binding],
            active_index: 0,
        }
    }

    pub fn stack(items: Vec<EncoderBinding>) -> Self {
        Self {
            items,
            active_index: 0,
        }
    }

    pub fn active(&self) -> Option<&EncoderBinding> {
        if self.items.is_empty() {
            None
        } else {
            Some(&self.items[self.active_index % self.items.len()])
        }
    }

    pub fn active_mut(&mut self) -> Option<&mut EncoderBinding> {
        if self.items.is_empty() {
            None
        } else {
            let idx = self.active_index % self.items.len();
            self.active_index = idx;
            self.items.get_mut(idx)
        }
    }

    pub fn is_stack(&self) -> bool {
        self.items.len() > 1
    }

    pub fn cycle_next(&mut self) {
        if !self.items.is_empty() {
            self.active_index = (self.active_index + 1) % self.items.len();
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page {
    pub id: Uuid,
    pub name: String,
    pub keys: [Option<KeySlot>; 8],
    pub dials: [Option<DialSlot>; 4],
}

impl Page {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            keys: std::array::from_fn(|_| None),
            dials: std::array::from_fn(|_| None),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: Uuid,
    pub name: String,
    pub device_model: String,
    pub brightness: u8,
    pub window_match_regex: Option<String>,
    pub root_pages: Vec<Page>,
    pub folders: HashMap<Uuid, Page>,
}

impl Profile {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            device_model: "20GBD9901".to_string(),
            brightness: 80,
            window_match_regex: None,
            root_pages: vec![Page::new("Page 1")],
            folders: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub profiles: Vec<Profile>,
    pub active_profile_id: Uuid,
    pub theme_dark: bool,
    pub obs_host: String,
    pub obs_port: u16,
    pub obs_password: String,
    pub twitch_client_id: String,
    pub twitch_oauth_token: String,
    pub twitch_broadcaster_id: String,
    pub preferred_mpris_player: String,
    pub camera_device_path: String,
    pub sleep_timeout_secs: u64,
}

impl AppConfig {
    pub fn active_profile(&self) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|p| p.id == self.active_profile_id)
            .or_else(|| self.profiles.first())
    }

    pub fn active_profile_mut(&mut self) -> Option<&mut Profile> {
        let id = self.active_profile_id;
        if self.profiles.iter().any(|p| p.id == id) {
            self.profiles.iter_mut().find(|p| p.id == id)
        } else {
            self.profiles.first_mut()
        }
    }
}
