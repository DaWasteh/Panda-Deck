use std::collections::HashMap;

use panda_deck_hid::{DialStripLayout, KeyIconKind};
use uuid::Uuid;

use crate::model::{
    ActionCategory, ActionKind, AppConfig, AudioTargetMatcher, CameraControlParam,
    DiscordControlKind, DialSlot, EncoderBinding, KeySlot, MediaAction, MultiActionStep,
    ObsAction, ObsSceneTarget, Page, Profile, SoundboardMode,
};

#[derive(Debug, Clone)]
pub struct ActionTemplate {
    pub category: ActionCategory,
    pub name: String,
    pub description: String,
    pub icon: KeyIconKind,
    pub accent: [u8; 3],
    pub supports_key: bool,
    pub supports_dial: bool,
    pub key_action: ActionKind,
    pub dial_binding: Option<EncoderBinding>,
}

/// Generates a rich starter profile tailored to Stream Deck + hardware & Linux extensions.
pub fn create_default_starter_profile() -> Profile {
    let profile_id = Uuid::new_v4();
    let sound_folder_id = Uuid::new_v4();

    // --- Page 1: Streaming & OBS ---
    let mut page1 = Page::new("Streaming & OBS");
    page1.keys[0] = Some(KeySlot::new(
        "Sounds",
        KeyIconKind::Folder,
        [245, 166, 35],
        ActionKind::OpenFolder {
            folder_id: sound_folder_id,
        },
    ));
    page1.keys[1] = Some(KeySlot::new(
        "Stream",
        KeyIconKind::Stream,
        [235, 87, 87],
        ActionKind::Obs(ObsAction::ToggleStream),
    ));
    page1.keys[2] = Some(KeySlot::new(
        "Twitch Clip",
        KeyIconKind::Twitch,
        [145, 70, 255],
        ActionKind::TwitchCreateClip,
    ));
    page1.keys[3] = Some(KeySlot::new(
        "Record",
        KeyIconKind::Record,
        [240, 71, 71],
        ActionKind::Obs(ObsAction::ToggleRecord),
    ));
    page1.keys[4] = Some(KeySlot::new(
        "NOTAUS Cam",
        KeyIconKind::MultiAction,
        [255, 120, 70],
        ActionKind::MultiActionSwitch {
            state_a: vec![MultiActionStep::Action {
                label: "Facecam Off".to_string(),
                action: Box::new(ActionKind::Obs(ObsAction::ToggleSource {
                    scene: "Just Chatting".to_string(),
                    source: "FaceCam Pro".to_string(),
                })),
            }],
            state_b: vec![MultiActionStep::Action {
                label: "Facecam On".to_string(),
                action: Box::new(ActionKind::Obs(ObsAction::ToggleSource {
                    scene: "Just Chatting".to_string(),
                    source: "FaceCam Pro".to_string(),
                })),
            }],
        },
    ));
    page1.keys[5] = Some(KeySlot::new(
        "BRB",
        KeyIconKind::ObsScene,
        [76, 175, 245],
        ActionKind::Obs(ObsAction::SwitchScene {
            scene: "BRB".to_string(),
            target: ObsSceneTarget::Program,
        }),
    ));
    page1.keys[6] = Some(KeySlot::new(
        "GAMING",
        KeyIconKind::ObsScene,
        [46, 204, 113],
        ActionKind::Obs(ObsAction::SwitchScene {
            scene: "GAMING".to_string(),
            target: ObsSceneTarget::Program,
        }),
    ));
    page1.keys[7] = Some(KeySlot::new(
        "Next Page",
        KeyIconKind::PageNext,
        [160, 175, 195],
        ActionKind::NextPage,
    ));

    page1.dials[0] = Some(DialSlot::single(EncoderBinding::new(
        "DC MIC",
        KeyIconKind::Mic,
        [114, 137, 218],
        DialStripLayout::MeterBar,
        ActionKind::DiscordVoice {
            control: DiscordControlKind::InputVolume,
            step_pct: 3,
        },
        ActionKind::DiscordVoice {
            control: DiscordControlKind::ToggleMute,
            step_pct: 0,
        },
    )));
    page1.dials[1] = Some(DialSlot::single(EncoderBinding::new(
        "Discord",
        KeyIconKind::Speaker,
        [88, 166, 255],
        DialStripLayout::MeterBar,
        ActionKind::Obs(ObsAction::MixerVolume {
            input: "Discord".to_string(),
            step_pct: 3.0,
        }),
        ActionKind::Obs(ObsAction::MixerMute {
            input: "Discord".to_string(),
        }),
    )));
    page1.dials[2] = Some(DialSlot::single(EncoderBinding::new(
        "Spotify",
        KeyIconKind::Spotify,
        [30, 215, 96],
        DialStripLayout::MeterBar,
        ActionKind::Obs(ObsAction::MixerVolume {
            input: "Spotify".to_string(),
            step_pct: 3.0,
        }),
        ActionKind::Obs(ObsAction::MixerMute {
            input: "Spotify".to_string(),
        }),
    )));
    page1.dials[3] = Some(DialSlot::stack(vec![
        EncoderBinding::new(
            "MIC OBS",
            KeyIconKind::Mic,
            [245, 110, 90],
            DialStripLayout::MeterBar,
            ActionKind::Obs(ObsAction::MixerVolume {
                input: "Mikrofon-/AUX-Audio".to_string(),
                step_pct: 2.5,
            }),
            ActionKind::Obs(ObsAction::MixerMute {
                input: "Mikrofon-/AUX-Audio".to_string(),
            }),
        ),
        EncoderBinding::new(
            "Master Out",
            KeyIconKind::Speaker,
            [72, 188, 255],
            DialStripLayout::MeterBar,
            ActionKind::AudioVolume {
                target: AudioTargetMatcher::DefaultSink,
                step_pct: 4,
            },
            ActionKind::AudioMute {
                target: AudioTargetMatcher::DefaultSink,
            },
        ),
    ]));

    // --- Page 2: Spotify & Soundboard ---
    let mut page2 = Page::new("Spotify & Audio");
    page2.keys[0] = Some(KeySlot::new(
        "Play/Pause",
        KeyIconKind::PlayPause,
        [30, 215, 96],
        ActionKind::SpotifyMedia {
            command: MediaAction::PlayPause,
            double_press: Some(MediaAction::NextTrack),
            long_press: Some(MediaAction::PrevTrack),
            triple_press: None,
            prefer_volume: false,
            volume_step: 5,
            show_artwork: true,
        },
    ));
    page2.keys[1] = Some(KeySlot::new(
        "Shuffle",
        KeyIconKind::Shuffle,
        [30, 215, 96],
        ActionKind::SpotifyMedia {
            command: MediaAction::ShuffleToggle,
            double_press: None,
            long_press: None,
            triple_press: None,
            prefer_volume: false,
            volume_step: 5,
            show_artwork: false,
        },
    ));
    page2.keys[2] = Some(KeySlot::new(
        "Repeat",
        KeyIconKind::Repeat,
        [30, 215, 96],
        ActionKind::SpotifyMedia {
            command: MediaAction::RepeatCycle,
            double_press: None,
            long_press: None,
            triple_press: None,
            prefer_volume: false,
            volume_step: 5,
            show_artwork: false,
        },
    ));
    page2.keys[3] = Some(KeySlot::new(
        "Stop SFX",
        KeyIconKind::Soundboard,
        [235, 87, 87],
        ActionKind::SoundboardStopAll,
    ));
    page2.keys[4] = Some(KeySlot::new(
        "Fanfare",
        KeyIconKind::Soundboard,
        [255, 190, 60],
        ActionKind::SoundboardPlay {
            path: String::new(),
            preset: Some("fanfare".to_string()),
            volume_pct: 60,
            mode: SoundboardMode::Overlap,
        },
    ));
    page2.keys[5] = Some(KeySlot::new(
        "Chime",
        KeyIconKind::Soundboard,
        [90, 200, 250],
        ActionKind::SoundboardPlay {
            path: String::new(),
            preset: Some("chime".to_string()),
            volume_pct: 65,
            mode: SoundboardMode::Overlap,
        },
    ));
    page2.keys[6] = Some(KeySlot::new(
        "Airhorn",
        KeyIconKind::Soundboard,
        [255, 110, 70],
        ActionKind::SoundboardPlay {
            path: String::new(),
            preset: Some("airhorn".to_string()),
            volume_pct: 55,
            mode: SoundboardMode::Toggle,
        },
    ));
    page2.keys[7] = Some(KeySlot::new(
        "Prev Page",
        KeyIconKind::PagePrev,
        [160, 175, 195],
        ActionKind::PrevPage,
    ));

    page2.dials[0] = Some(DialSlot::single(EncoderBinding::new(
        "Spotify",
        KeyIconKind::Spotify,
        [30, 215, 96],
        DialStripLayout::MediaCard,
        ActionKind::SpotifyMedia {
            command: MediaAction::VolumeStep(5),
            double_press: Some(MediaAction::NextTrack),
            long_press: None,
            triple_press: Some(MediaAction::PrevTrack),
            prefer_volume: true,
            volume_step: 5,
            show_artwork: true,
        },
        ActionKind::SpotifyMedia {
            command: MediaAction::PlayPause,
            double_press: None,
            long_press: None,
            triple_press: None,
            prefer_volume: false,
            volume_step: 5,
            show_artwork: true,
        },
    )));
    page2.dials[1] = Some(DialSlot::single(EncoderBinding::new(
        "Master Out",
        KeyIconKind::Speaker,
        [76, 175, 245],
        DialStripLayout::MeterBar,
        ActionKind::AudioVolume {
            target: AudioTargetMatcher::DefaultSink,
            step_pct: 4,
        },
        ActionKind::AudioMute {
            target: AudioTargetMatcher::DefaultSink,
        },
    )));
    page2.dials[2] = Some(DialSlot::single(EncoderBinding::new(
        "Mic In",
        KeyIconKind::Mic,
        [245, 166, 35],
        DialStripLayout::MeterBar,
        ActionKind::AudioVolume {
            target: AudioTargetMatcher::DefaultSource,
            step_pct: 4,
        },
        ActionKind::AudioMute {
            target: AudioTargetMatcher::DefaultSource,
        },
    )));
    page2.dials[3] = Some(DialSlot::single(EncoderBinding::new(
        "Browser",
        KeyIconKind::Web,
        [155, 120, 255],
        DialStripLayout::MeterBar,
        ActionKind::AudioVolume {
            target: AudioTargetMatcher::AppName("Firefox".to_string()),
            step_pct: 5,
        },
        ActionKind::AudioMute {
            target: AudioTargetMatcher::AppName("Firefox".to_string()),
        },
    )));

    // --- Page 3: Facecam Pro & System ---
    let mut page3 = Page::new("Facecam Pro & System");
    page3.keys[0] = Some(KeySlot::new(
        "Clock",
        KeyIconKind::Clock,
        [88, 166, 255],
        ActionKind::DigitalTime { show_seconds: true },
    ));
    page3.keys[1] = Some(KeySlot::new(
        "Timer 5m",
        KeyIconKind::Timer,
        [245, 166, 35],
        ActionKind::Timer { duration_secs: 300 },
    ));
    page3.keys[2] = Some(KeySlot::new(
        "Cam 100%",
        KeyIconKind::Camera,
        [72, 200, 180],
        ActionKind::CameraPreset {
            param: CameraControlParam::Zoom,
            value: 100,
        },
    ));
    page3.keys[3] = Some(KeySlot::new(
        "Cam 160%",
        KeyIconKind::Camera,
        [72, 200, 180],
        ActionKind::CameraPreset {
            param: CameraControlParam::Zoom,
            value: 160,
        },
    ));
    page3.keys[4] = Some(KeySlot::new(
        "Mute Hotkey",
        KeyIconKind::Hotkey,
        [180, 140, 255],
        ActionKind::Hotkey {
            keys: vec!["Ctrl".into(), "Shift".into(), "M".into()],
        },
    ));
    page3.keys[5] = Some(KeySlot::new(
        "Bright +",
        KeyIconKind::Brightness,
        [255, 210, 90],
        ActionKind::Brightness { step_pct: 15 },
    ));
    page3.keys[6] = Some(KeySlot::new(
        "Sleep",
        KeyIconKind::Sleep,
        [120, 140, 175],
        ActionKind::SleepDisplay,
    ));
    page3.keys[7] = Some(KeySlot::new(
        "Page 1",
        KeyIconKind::PageNext,
        [160, 175, 195],
        ActionKind::NextPage,
    ));

    page3.dials[0] = Some(DialSlot::single(EncoderBinding::new(
        "Cam Zoom",
        KeyIconKind::Camera,
        [72, 200, 180],
        DialStripLayout::CameraParam,
        ActionKind::CameraAdjust {
            param: CameraControlParam::Zoom,
            step: 10,
            push_resets_auto: true,
        },
        ActionKind::CameraPreset {
            param: CameraControlParam::Zoom,
            value: 100,
        },
    )));
    page3.dials[1] = Some(DialSlot::single(EncoderBinding::new(
        "Exposure",
        KeyIconKind::Brightness,
        [255, 195, 75],
        DialStripLayout::CameraParam,
        ActionKind::CameraAdjust {
            param: CameraControlParam::Exposure,
            step: 5,
            push_resets_auto: true,
        },
        ActionKind::CameraAdjust {
            param: CameraControlParam::Exposure,
            step: 0,
            push_resets_auto: true,
        },
    )));
    page3.dials[2] = Some(DialSlot::single(EncoderBinding::new(
        "WB Kelvin",
        KeyIconKind::Camera,
        [110, 190, 255],
        DialStripLayout::CameraParam,
        ActionKind::CameraAdjust {
            param: CameraControlParam::WhiteBalanceKelvin,
            step: 150,
            push_resets_auto: true,
        },
        ActionKind::CameraPreset {
            param: CameraControlParam::WhiteBalanceKelvin,
            value: 5200,
        },
    )));
    page3.dials[3] = Some(DialSlot::single(EncoderBinding::new(
        "Focus",
        KeyIconKind::Camera,
        [210, 140, 255],
        DialStripLayout::CameraParam,
        ActionKind::CameraAdjust {
            param: CameraControlParam::Focus,
            step: 5,
            push_resets_auto: true,
        },
        ActionKind::CameraAdjust {
            param: CameraControlParam::Focus,
            step: 0,
            push_resets_auto: true,
        },
    )));

    // --- Nested Soundboard Folder ---
    let mut sound_folder = Page::new("Sounds");
    sound_folder.id = sound_folder_id;
    sound_folder.keys[0] = Some(KeySlot::new(
        "Back",
        KeyIconKind::Back,
        [170, 182, 200],
        ActionKind::BackToParent,
    ));
    for (idx, (title, preset, col)) in [
        ("Fanfahren", "fanfare", [255, 190, 60]),
        ("Chime", "chime", [90, 200, 250]),
        ("Airhorn", "airhorn", [255, 110, 70]),
        ("Beep", "beep", [100, 220, 140]),
    ]
    .into_iter()
    .enumerate()
    {
        sound_folder.keys[idx + 1] = Some(KeySlot::new(
            title,
            KeyIconKind::Soundboard,
            col,
            ActionKind::SoundboardPlay {
                path: String::new(),
                preset: Some(preset.to_string()),
                volume_pct: 60,
                mode: SoundboardMode::Overlap,
            },
        ));
    }
    sound_folder.keys[7] = Some(KeySlot::new(
        "Stop All",
        KeyIconKind::Soundboard,
        [235, 87, 87],
        ActionKind::SoundboardStopAll,
    ));

    let mut folders = HashMap::new();
    folders.insert(sound_folder_id, sound_folder);

    Profile {
        id: profile_id,
        name: "Streaming & Ubuntu Studio".to_string(),
        device_model: "20GBD9901".to_string(),
        brightness: 80,
        window_match_regex: None,
        root_pages: vec![page1, page2, page3],
        folders,
    }
}

pub fn create_default_config() -> AppConfig {
    let starter = create_default_starter_profile();
    let active_id = starter.id;
    AppConfig {
        profiles: vec![starter],
        active_profile_id: active_id,
        theme_dark: true,
        obs_host: "127.0.0.1".to_string(),
        obs_port: 4455,
        obs_password: String::new(),
        twitch_client_id: String::new(),
        twitch_oauth_token: String::new(),
        twitch_broadcaster_id: String::new(),
        preferred_mpris_player: "spotify".to_string(),
        camera_device_path: "/dev/video0".to_string(),
        sleep_timeout_secs: 0,
    }
}

pub fn action_library_catalog() -> Vec<ActionTemplate> {
    vec![
        // Navigation
        ActionTemplate {
            category: ActionCategory::Navigation,
            name: "Create Folder".into(),
            description: "Opens a nested 8-key + 4-dial folder".into(),
            icon: KeyIconKind::Folder,
            accent: [245, 166, 35],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::OpenFolder {
                folder_id: Uuid::new_v4(),
            },
            dial_binding: None,
        },
        ActionTemplate {
            category: ActionCategory::Navigation,
            name: "Next Page".into(),
            description: "Switch to next page in current profile".into(),
            icon: KeyIconKind::PageNext,
            accent: [160, 175, 195],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::NextPage,
            dial_binding: None,
        },
        ActionTemplate {
            category: ActionCategory::Navigation,
            name: "Previous Page".into(),
            description: "Switch to previous page in current profile".into(),
            icon: KeyIconKind::PagePrev,
            accent: [160, 175, 195],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::PrevPage,
            dial_binding: None,
        },
        // System
        ActionTemplate {
            category: ActionCategory::System,
            name: "Hotkey".into(),
            description: "Emit Linux Wayland/X11 key combination via uinput".into(),
            icon: KeyIconKind::Hotkey,
            accent: [175, 130, 255],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::Hotkey {
                keys: vec!["Ctrl".into(), "Shift".into(), "M".into()],
            },
            dial_binding: None,
        },
        ActionTemplate {
            category: ActionCategory::System,
            name: "Text Snippet".into(),
            description: "Type predefined text snippet with optional Enter".into(),
            icon: KeyIconKind::Text,
            accent: [130, 180, 255],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::TextSnippet {
                text: "Hello Stream!".into(),
                send_enter: true,
            },
            dial_binding: None,
        },
        ActionTemplate {
            category: ActionCategory::System,
            name: "Open App / Command".into(),
            description: "Launch an application or shell command on Ubuntu".into(),
            icon: KeyIconKind::App,
            accent: [110, 200, 150],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::OpenApp {
                command: "obs".into(),
                args: vec![],
            },
            dial_binding: None,
        },
        ActionTemplate {
            category: ActionCategory::System,
            name: "Website".into(),
            description: "Open a URL in the default browser".into(),
            icon: KeyIconKind::Web,
            accent: [88, 166, 255],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::OpenUrl {
                url: "https://dashboard.twitch.tv".into(),
            },
            dial_binding: None,
        },
        ActionTemplate {
            category: ActionCategory::System,
            name: "Timer".into(),
            description: "Countdown timer with live LCD progress ring".into(),
            icon: KeyIconKind::Timer,
            accent: [245, 166, 35],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::Timer { duration_secs: 300 },
            dial_binding: None,
        },
        ActionTemplate {
            category: ActionCategory::System,
            name: "Digital Clock".into(),
            description: "Live HH:MM:SS clock on hardware key".into(),
            icon: KeyIconKind::Clock,
            accent: [88, 166, 255],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::DigitalTime { show_seconds: true },
            dial_binding: None,
        },
        ActionTemplate {
            category: ActionCategory::System,
            name: "Brightness".into(),
            description: "Adjust hardware LCD backlight brightness".into(),
            icon: KeyIconKind::Brightness,
            accent: [255, 210, 90],
            supports_key: true,
            supports_dial: true,
            key_action: ActionKind::Brightness { step_pct: 15 },
            dial_binding: Some(EncoderBinding::new(
                "Brightness",
                KeyIconKind::Brightness,
                [255, 210, 90],
                DialStripLayout::MeterBar,
                ActionKind::Brightness { step_pct: 5 },
                ActionKind::SleepDisplay,
            )),
        },
        ActionTemplate {
            category: ActionCategory::System,
            name: "Sleep Display".into(),
            description: "Dim & sleep Stream Deck + until next press".into(),
            icon: KeyIconKind::Sleep,
            accent: [120, 140, 175],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::SleepDisplay,
            dial_binding: None,
        },
        // Volume Controller
        ActionTemplate {
            category: ActionCategory::VolumeController,
            name: "App / Device Volume".into(),
            description: "Control PipeWire/PulseAudio sink, mic, or app stream".into(),
            icon: KeyIconKind::Speaker,
            accent: [76, 175, 245],
            supports_key: true,
            supports_dial: true,
            key_action: ActionKind::AudioMute {
                target: AudioTargetMatcher::DefaultSink,
            },
            dial_binding: Some(EncoderBinding::new(
                "Master Out",
                KeyIconKind::Speaker,
                [76, 175, 245],
                DialStripLayout::MeterBar,
                ActionKind::AudioVolume {
                    target: AudioTargetMatcher::DefaultSink,
                    step_pct: 4,
                },
                ActionKind::AudioMute {
                    target: AudioTargetMatcher::DefaultSink,
                },
            )),
        },
        // Soundboard
        ActionTemplate {
            category: ActionCategory::Soundboard,
            name: "Play Audio".into(),
            description: "Play audio file or built-in synth sound via Symphonia & PulseAudio".into(),
            icon: KeyIconKind::Soundboard,
            accent: [255, 190, 60],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::SoundboardPlay {
                path: String::new(),
                preset: Some("fanfare".into()),
                volume_pct: 60,
                mode: SoundboardMode::Overlap,
            },
            dial_binding: None,
        },
        ActionTemplate {
            category: ActionCategory::Soundboard,
            name: "Stop All Audio".into(),
            description: "Immediately stop all active Soundboard clips".into(),
            icon: KeyIconKind::Soundboard,
            accent: [235, 87, 87],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::SoundboardStopAll,
            dial_binding: None,
        },
        // OBS Studio
        ActionTemplate {
            category: ActionCategory::ObsStudio,
            name: "OBS Scene".into(),
            description: "Switch OBS Studio Program or Preview scene".into(),
            icon: KeyIconKind::ObsScene,
            accent: [76, 175, 245],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::Obs(ObsAction::SwitchScene {
                scene: "GAMING".into(),
                target: ObsSceneTarget::Program,
            }),
            dial_binding: None,
        },
        ActionTemplate {
            category: ActionCategory::ObsStudio,
            name: "OBS Audio Mixer".into(),
            description: "Rotary volume & mute for any OBS audio source".into(),
            icon: KeyIconKind::Speaker,
            accent: [88, 166, 255],
            supports_key: true,
            supports_dial: true,
            key_action: ActionKind::Obs(ObsAction::MixerMute {
                input: "Mic/Aux".into(),
            }),
            dial_binding: Some(EncoderBinding::new(
                "OBS Mixer",
                KeyIconKind::Speaker,
                [88, 166, 255],
                DialStripLayout::MeterBar,
                ActionKind::Obs(ObsAction::MixerVolume {
                    input: "Mic/Aux".into(),
                    step_pct: 3.0,
                }),
                ActionKind::Obs(ObsAction::MixerMute {
                    input: "Mic/Aux".into(),
                }),
            )),
        },
        ActionTemplate {
            category: ActionCategory::ObsStudio,
            name: "OBS Stream / Record".into(),
            description: "Toggle OBS live stream or recording".into(),
            icon: KeyIconKind::Record,
            accent: [235, 87, 87],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::Obs(ObsAction::ToggleRecord),
            dial_binding: None,
        },
        // Spotify & MPRIS2
        ActionTemplate {
            category: ActionCategory::SpotifyMedia,
            name: "Spotify / MPRIS2 Dial".into(),
            description: "Control playback, track skips, and Spotify volume".into(),
            icon: KeyIconKind::Spotify,
            accent: [30, 215, 96],
            supports_key: true,
            supports_dial: true,
            key_action: ActionKind::SpotifyMedia {
                command: MediaAction::PlayPause,
                double_press: Some(MediaAction::NextTrack),
                long_press: Some(MediaAction::PrevTrack),
                triple_press: None,
                prefer_volume: false,
                volume_step: 5,
                show_artwork: true,
            },
            dial_binding: Some(EncoderBinding::new(
                "Spotify",
                KeyIconKind::Spotify,
                [30, 215, 96],
                DialStripLayout::MediaCard,
                ActionKind::SpotifyMedia {
                    command: MediaAction::VolumeStep(5),
                    double_press: Some(MediaAction::NextTrack),
                    long_press: None,
                    triple_press: Some(MediaAction::PrevTrack),
                    prefer_volume: true,
                    volume_step: 5,
                    show_artwork: true,
                },
                ActionKind::SpotifyMedia {
                    command: MediaAction::PlayPause,
                    double_press: None,
                    long_press: None,
                    triple_press: None,
                    prefer_volume: false,
                    volume_step: 5,
                    show_artwork: true,
                },
            )),
        },
        // Discord
        ActionTemplate {
            category: ActionCategory::Discord,
            name: "Discord Voice Dial".into(),
            description: "Adjust Discord mic/output volume & toggle mute".into(),
            icon: KeyIconKind::Mic,
            accent: [114, 137, 218],
            supports_key: true,
            supports_dial: true,
            key_action: ActionKind::DiscordVoice {
                control: DiscordControlKind::ToggleMute,
                step_pct: 0,
            },
            dial_binding: Some(EncoderBinding::new(
                "Discord Mic",
                KeyIconKind::Mic,
                [114, 137, 218],
                DialStripLayout::MeterBar,
                ActionKind::DiscordVoice {
                    control: DiscordControlKind::InputVolume,
                    step_pct: 3,
                },
                ActionKind::DiscordVoice {
                    control: DiscordControlKind::ToggleMute,
                    step_pct: 0,
                },
            )),
        },
        // Twitch
        ActionTemplate {
            category: ActionCategory::Twitch,
            name: "Twitch Create Clip".into(),
            description: "Create a Twitch clip & optionally add stream marker".into(),
            icon: KeyIconKind::Twitch,
            accent: [145, 70, 255],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::TwitchCreateClip,
            dial_binding: None,
        },
        // Camera Hub
        ActionTemplate {
            category: ActionCategory::CameraHub,
            name: "Facecam Pro Control".into(),
            description: "V4L2 Zoom, Pan/Tilt, Exposure, Kelvin WB & Focus".into(),
            icon: KeyIconKind::Camera,
            accent: [72, 200, 180],
            supports_key: true,
            supports_dial: true,
            key_action: ActionKind::CameraPreset {
                param: CameraControlParam::Zoom,
                value: 140,
            },
            dial_binding: Some(EncoderBinding::new(
                "Cam Zoom",
                KeyIconKind::Camera,
                [72, 200, 180],
                DialStripLayout::CameraParam,
                ActionKind::CameraAdjust {
                    param: CameraControlParam::Zoom,
                    step: 10,
                    push_resets_auto: true,
                },
                ActionKind::CameraPreset {
                    param: CameraControlParam::Zoom,
                    value: 100,
                },
            )),
        },
        // Multi-Action
        ActionTemplate {
            category: ActionCategory::MultiAction,
            name: "Multi-Action Routine".into(),
            description: "Run a sequence of actions & delays".into(),
            icon: KeyIconKind::MultiAction,
            accent: [255, 130, 80],
            supports_key: true,
            supports_dial: false,
            key_action: ActionKind::MultiAction {
                steps: vec![
                    MultiActionStep::Action {
                        label: "Play Chime".into(),
                        action: Box::new(ActionKind::SoundboardPlay {
                            path: String::new(),
                            preset: Some("chime".into()),
                            volume_pct: 60,
                            mode: SoundboardMode::Overlap,
                        }),
                    },
                    MultiActionStep::DelayMs(250),
                ],
            },
            dial_binding: None,
        },
    ]
}
