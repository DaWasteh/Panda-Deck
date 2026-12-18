use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use panda_deck_hid::{DialStripLayout, KeyIconKind};
use serde_json::Value;
use thiserror::Error;
use uuid::Uuid;

use crate::model::{
    ActionKind, AudioTargetMatcher, CameraControlParam, DiscordControlKind, DialSlot,
    EncoderBinding, KeySlot, MediaAction, MultiActionStep, ObsAction, ObsSceneTarget, Page,
    Profile, SoundboardMode,
};

#[derive(Debug, Error)]
pub enum ImportError {
    #[error("I/O error reading profile: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON parse error in {file}: {source}")]
    Json {
        file: String,
        source: serde_json::Error,
    },
    #[error("missing top-level manifest.json in {0}")]
    MissingTopManifest(String),
}

/// Imports an Elgato Stream Deck `ProfilesV3` `.sdProfile` directory into a native Panda Deck `Profile`.
/// Read-only on the source `.sdProfile`; custom key icons are copied into `asset_cache_dir`.
pub fn import_sd_profile(
    sd_profile_dir: &Path,
    asset_cache_dir: &Path,
) -> Result<Profile, ImportError> {
    let top_manifest_path = sd_profile_dir.join("manifest.json");
    if !top_manifest_path.is_file() {
        return Err(ImportError::MissingTopManifest(
            sd_profile_dir.display().to_string(),
        ));
    }

    let top = read_json_bom_safe(&top_manifest_path)?;
    let profile_id = Uuid::new_v4();
    let name = top
        .get("Name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Imported Elgato Profile")
        .to_string();
    let device_model = top
        .get("Device")
        .and_then(|d| d.get("Model"))
        .and_then(|m| m.as_str())
        .unwrap_or("20GBD9901")
        .to_string();

    let profiles_sub = sd_profile_dir.join("Profiles");
    let page_dirs = index_page_dirs(&profiles_sub)?;
    let asset_dir = asset_cache_dir.join(profile_id.to_string());
    let _ = fs::create_dir_all(&asset_dir);

    let root_page_ids: Vec<String> = top
        .get("Pages")
        .and_then(|p| p.get("Pages"))
        .and_then(|arr| arr.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_ascii_lowercase()))
                .collect()
        })
        .unwrap_or_default();

    let mut folder_uuids: HashMap<String, Uuid> = HashMap::new();
    let mut folders: HashMap<Uuid, Page> = HashMap::new();
    let mut root_pages = Vec::new();

    for page_key in &root_page_ids {
        if let Some(dir) = page_dirs.get(page_key) {
            let page = parse_elgato_page(
                dir,
                &format!("Page {}", root_pages.len() + 1),
                &asset_dir,
                &mut folder_uuids,
            )?;
            // Skip completely empty blank default placeholder page if other populated pages exist
            root_pages.push(page);
        }
    }

    // Drop trailing completely empty page only if at least one populated page exists
    if root_pages.len() > 1 {
        let non_empty: Vec<Page> = root_pages
            .iter()
            .filter(|p| {
                p.keys.iter().any(|k| k.is_some()) || p.dials.iter().any(|d| d.is_some())
            })
            .cloned()
            .collect();
        if !non_empty.is_empty() {
            root_pages = non_empty;
        }
    }

    if root_pages.is_empty() {
        root_pages.push(Page::new("Page 1"));
    }

    // Iteratively resolve nested folder pages referenced by `openchild`
    let mut pending_folders: Vec<(String, Uuid)> = folder_uuids.iter().map(|(k, v)| (k.clone(), *v)).collect();
    while let Some((elgato_uuid, assigned_uuid)) = pending_folders.pop() {
        if folders.contains_key(&assigned_uuid) {
            continue;
        }
        if let Some(dir) = page_dirs.get(&elgato_uuid.to_ascii_lowercase()) {
            let mut newly_discovered = HashMap::new();
            let mut folder_page = parse_elgato_page(dir, "Folder", &asset_dir, &mut newly_discovered)?;
            folder_page.id = assigned_uuid;
            folders.insert(assigned_uuid, folder_page);
            for (sub_k, sub_v) in newly_discovered {
                let target_uuid = *folder_uuids.entry(sub_k.clone()).or_insert(sub_v);
                if !folders.contains_key(&target_uuid) {
                    pending_folders.push((sub_k, target_uuid));
                }
            }
        }
    }

    Ok(Profile {
        id: profile_id,
        name,
        device_model,
        brightness: 80,
        window_match_regex: None,
        root_pages,
        folders,
    })
}

fn index_page_dirs(profiles_sub: &Path) -> Result<HashMap<String, PathBuf>, ImportError> {
    let mut map = HashMap::new();
    if !profiles_sub.is_dir() {
        return Ok(map);
    }
    for entry in fs::read_dir(profiles_sub)? {
        let entry = entry?;
        let p = entry.path();
        if p.is_dir() {
            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                map.insert(name.to_ascii_lowercase(), p);
            }
        }
    }
    Ok(map)
}

fn parse_elgato_page(
    page_dir: &Path,
    default_name: &str,
    asset_dir: &Path,
    folder_uuids: &mut HashMap<String, Uuid>,
) -> Result<Page, ImportError> {
    let manifest_path = page_dir.join("manifest.json");
    let json = read_json_bom_safe(&manifest_path)?;
    let page_name = json
        .get("Name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_name)
        .to_string();

    let mut page = Page::new(page_name);

    if let Some(controllers) = json.get("Controllers").and_then(|c| c.as_array()) {
        for ctrl in controllers {
            let ctype = ctrl.get("Type").and_then(|t| t.as_str()).unwrap_or("");
            let Some(actions) = ctrl.get("Actions").and_then(|a| a.as_object()) else {
                continue;
            };
            match ctype {
                "Keypad" => {
                    for (coord, act_val) in actions {
                        if let Some((col, row)) = parse_coord(coord) {
                            let idx = row * 4 + col;
                            if idx < 8 {
                                let slot = convert_keypad_action(
                                    act_val,
                                    page_dir,
                                    asset_dir,
                                    folder_uuids,
                                );
                                page.keys[idx] = Some(slot);
                            }
                        }
                    }
                }
                "Encoder" => {
                    for (coord, act_val) in actions {
                        if let Some((col, _row)) = parse_coord(coord) {
                            if col < 4 {
                                let binding = convert_encoder_action(act_val);
                                page.dials[col] = Some(DialSlot::single(binding));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    Ok(page)
}

fn convert_keypad_action(
    val: &Value,
    page_dir: &Path,
    asset_dir: &Path,
    folder_uuids: &mut HashMap<String, Uuid>,
) -> KeySlot {
    let uuid_str = val.get("UUID").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let settings = val.get("Settings").cloned().unwrap_or(Value::Null);
    let title = extract_title(val, &uuid_str);
    let custom_icon_path = copy_state_image(val, page_dir, asset_dir);

    let (action, icon, accent) = map_elgato_action(val, &uuid_str, &settings, folder_uuids);

    let mut slot = KeySlot::new(title, icon, accent, action);
    slot.custom_icon_path = custom_icon_path;
    slot.raw_elgato_uuid = Some(uuid_str);
    slot.raw_elgato_settings = Some(settings);
    slot
}

fn convert_encoder_action(val: &Value) -> EncoderBinding {
    let uuid_str = val.get("UUID").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let settings = val.get("Settings").cloned().unwrap_or(Value::Null);
    let title = extract_title(val, &uuid_str);

    let (rotate_action, push_action, icon, accent, layout, step) = match uuid_str.as_str() {
        "com.elgato.discord.volumecontrol" => {
            let dev = settings.get("device").and_then(|v| v.as_str()).unwrap_or("input");
            let step = settings.get("volValue").and_then(|v| v.as_i64()).unwrap_or(3) as i8;
            let (ctrl, mute_ctrl, ic) = if dev.eq_ignore_ascii_case("output") {
                (
                    DiscordControlKind::OutputVolume,
                    DiscordControlKind::ToggleDeafen,
                    KeyIconKind::Speaker,
                )
            } else {
                (
                    DiscordControlKind::InputVolume,
                    DiscordControlKind::ToggleMute,
                    KeyIconKind::Mic,
                )
            };
            (
                ActionKind::DiscordVoice {
                    control: ctrl,
                    step_pct: step,
                },
                ActionKind::DiscordVoice {
                    control: mute_ctrl,
                    step_pct: 0,
                },
                ic,
                [114, 137, 218],
                DialStripLayout::MeterBar,
                step,
            )
        }
        "com.elgato.obsstudio.mixeraudio.volume" | "com.elgato.obsstudio.mixeraudio" => {
            let source = settings
                .get("source")
                .and_then(|v| v.as_str())
                .unwrap_or("Mic/Aux")
                .to_string();
            let step = settings.get("step").and_then(|v| v.as_f64()).unwrap_or(2.0) as f32;
            let ic = if source.to_lowercase().contains("mic") || source.to_lowercase().contains("mikro") {
                KeyIconKind::Mic
            } else if source.to_lowercase().contains("spot") {
                KeyIconKind::Spotify
            } else {
                KeyIconKind::Speaker
            };
            (
                ActionKind::Obs(ObsAction::MixerVolume {
                    input: source.clone(),
                    step_pct: step.max(1.0),
                }),
                ActionKind::Obs(ObsAction::MixerMute { input: source }),
                ic,
                [88, 166, 255],
                DialStripLayout::MeterBar,
                step as i8,
            )
        }
        "com.elgato.spotify.multimedia" | "com.elgato.spotify.volume" => {
            let step = settings.get("volumeStep").and_then(|v| v.as_i64()).unwrap_or(5) as i8;
            let prefer_vol = settings.get("preferVolume").and_then(|v| v.as_bool()).unwrap_or(false);
            (
                ActionKind::SpotifyMedia {
                    command: MediaAction::VolumeStep(step),
                    double_press: Some(MediaAction::NextTrack),
                    long_press: None,
                    triple_press: Some(MediaAction::PrevTrack),
                    prefer_volume: prefer_vol,
                    volume_step: step,
                    show_artwork: settings.get("showArtwork").and_then(|v| v.as_bool()).unwrap_or(true),
                },
                ActionKind::SpotifyMedia {
                    command: MediaAction::PlayPause,
                    double_press: None,
                    long_press: None,
                    triple_press: None,
                    prefer_volume: false,
                    volume_step: step,
                    show_artwork: true,
                },
                KeyIconKind::Spotify,
                [30, 215, 96],
                DialStripLayout::MediaCard,
                step,
            )
        }
        u if u.starts_with("com.elgato.volume-controller") => {
            let app = settings
                .get("application")
                .or_else(|| settings.get("target"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let target = if app.is_empty() {
                AudioTargetMatcher::DefaultSink
            } else {
                AudioTargetMatcher::AppName(app)
            };
            (
                ActionKind::AudioVolume {
                    target: target.clone(),
                    step_pct: 4,
                },
                ActionKind::AudioMute { target },
                KeyIconKind::Speaker,
                [76, 175, 245],
                DialStripLayout::MeterBar,
                4,
            )
        }
        u if u.starts_with("com.elgato.camerahub") => (
            ActionKind::CameraAdjust {
                param: CameraControlParam::Zoom,
                step: 10,
                push_resets_auto: true,
            },
            ActionKind::CameraPreset {
                param: CameraControlParam::Zoom,
                value: 100,
            },
            KeyIconKind::Camera,
            [72, 200, 180],
            DialStripLayout::CameraParam,
            5,
        ),
        _ => (
            ActionKind::SdkPluginAction {
                plugin_uuid: val
                    .get("Plugin")
                    .and_then(|p| p.get("UUID"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(&uuid_str)
                    .to_string(),
                action_uuid: uuid_str.clone(),
                settings: settings.clone(),
            },
            ActionKind::NoOp,
            KeyIconKind::Plugin,
            [160, 170, 190],
            DialStripLayout::MeterBar,
            1,
        ),
    };

    let mut binding = EncoderBinding::new(title, icon, accent, layout, rotate_action, push_action);
    binding.step_size = step.max(1);
    binding.raw_elgato_uuid = Some(uuid_str);
    binding.raw_elgato_settings = Some(settings);
    binding
}

fn map_elgato_action(
    val: &Value,
    uuid_str: &str,
    settings: &Value,
    folder_uuids: &mut HashMap<String, Uuid>,
) -> (ActionKind, KeyIconKind, [u8; 3]) {
    match uuid_str {
        "com.elgato.streamdeck.profile.openchild" => {
            let child_str = settings
                .get("ProfileUUID")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let folder_id = *folder_uuids.entry(child_str).or_insert_with(Uuid::new_v4);
            (ActionKind::OpenFolder { folder_id }, KeyIconKind::Folder, [245, 166, 35])
        }
        "com.elgato.streamdeck.profile.backtoparent" => {
            (ActionKind::BackToParent, KeyIconKind::Back, [160, 175, 195])
        }
        "com.elgato.streamdeck.page.next" => {
            (ActionKind::NextPage, KeyIconKind::PageNext, [160, 175, 195])
        }
        "com.elgato.streamdeck.page.previous" => {
            (ActionKind::PrevPage, KeyIconKind::PagePrev, [160, 175, 195])
        }
        "com.elgato.streamdeck.system.pagination" => {
            (ActionKind::PageIndicator, KeyIconKind::Generic, [130, 145, 170])
        }
        "com.elgato.streamdeck.soundboard.playaudio" => {
            let path = settings.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let vol = settings.get("volume").and_then(|v| v.as_u64()).unwrap_or(50).min(200) as u8;
            let mode = match settings.get("actionType").and_then(|v| v.as_u64()).unwrap_or(0) {
                1 => SoundboardMode::Overlap,
                2 => SoundboardMode::Toggle,
                3 => SoundboardMode::Loop,
                _ => SoundboardMode::Overlap,
            };
            (
                ActionKind::SoundboardPlay {
                    path,
                    preset: None,
                    volume_pct: vol,
                    mode,
                },
                KeyIconKind::Soundboard,
                [255, 190, 60],
            )
        }
        "com.elgato.streamdeck.soundboard.stopall" | "com.elgato.streamdeck.soundboard" => {
            (ActionKind::SoundboardStopAll, KeyIconKind::Soundboard, [235, 87, 87])
        }
        "com.elgato.obsstudio.scene" => {
            let scene = settings.get("scene").and_then(|v| v.as_str()).unwrap_or("Scene").to_string();
            let target = if settings.get("target").and_then(|v| v.as_str()) == Some("preview") {
                ObsSceneTarget::Preview
            } else {
                ObsSceneTarget::Program
            };
            (
                ActionKind::Obs(ObsAction::SwitchScene { scene, target }),
                KeyIconKind::ObsScene,
                [76, 175, 245],
            )
        }
        "com.elgato.obsstudio.source" => {
            let scene = settings
                .get("scene")
                .or_else(|| settings.get("toplevelscene"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let source = settings
                .get("sceneitemname")
                .and_then(|v| v.as_str())
                .unwrap_or("Source")
                .to_string();
            (
                ActionKind::Obs(ObsAction::ToggleSource { scene, source }),
                KeyIconKind::ObsScene,
                [100, 185, 255],
            )
        }
        "com.elgato.obsstudio.stream" => {
            (ActionKind::Obs(ObsAction::ToggleStream), KeyIconKind::Stream, [235, 87, 87])
        }
        "com.elgato.obsstudio.record" => {
            (ActionKind::Obs(ObsAction::ToggleRecord), KeyIconKind::Record, [240, 71, 71])
        }
        "com.elgato.obsstudio.mixeraudio" | "com.elgato.obsstudio.mixeraudio.volume" => {
            let source = settings.get("source").and_then(|v| v.as_str()).unwrap_or("Mic/Aux").to_string();
            (
                ActionKind::Obs(ObsAction::MixerMute { input: source }),
                KeyIconKind::Mic,
                [88, 166, 255],
            )
        }
        "com.elgato.twitch.createclip" => {
            (ActionKind::TwitchCreateClip, KeyIconKind::Twitch, [145, 70, 255])
        }
        "com.elgato.spotify.player-control" => (
            ActionKind::SpotifyMedia {
                command: MediaAction::PlayPause,
                double_press: Some(MediaAction::NextTrack),
                long_press: Some(MediaAction::PrevTrack),
                triple_press: None,
                prefer_volume: false,
                volume_step: settings.get("volumeStep").and_then(|v| v.as_i64()).unwrap_or(5) as i8,
                show_artwork: settings.get("showArtwork").and_then(|v| v.as_bool()).unwrap_or(true),
            },
            KeyIconKind::PlayPause,
            [30, 215, 96],
        ),
        "com.elgato.spotify.shuffle" => (
            ActionKind::SpotifyMedia {
                command: MediaAction::ShuffleToggle,
                double_press: None,
                long_press: None,
                triple_press: None,
                prefer_volume: false,
                volume_step: 5,
                show_artwork: false,
            },
            KeyIconKind::Shuffle,
            [30, 215, 96],
        ),
        "com.elgato.spotify.repeat-windows" | "com.elgato.spotify.repeat" => (
            ActionKind::SpotifyMedia {
                command: MediaAction::RepeatCycle,
                double_press: None,
                long_press: None,
                triple_press: None,
                prefer_volume: false,
                volume_step: 5,
                show_artwork: false,
            },
            KeyIconKind::Repeat,
            [30, 215, 96],
        ),
        "com.elgato.spotify.volume" => {
            let step = settings.get("volumeStep").and_then(|v| v.as_i64()).unwrap_or(5) as i8;
            (
                ActionKind::SpotifyMedia {
                    command: MediaAction::VolumeStep(step),
                    double_press: None,
                    long_press: None,
                    triple_press: None,
                    prefer_volume: true,
                    volume_step: step,
                    show_artwork: false,
                },
                KeyIconKind::Speaker,
                [30, 215, 96],
            )
        }
        "com.elgato.streamdeck.multiactions.routine" | "com.elgato.streamdeck.multiactions" => {
            let groups = val
                .get("Actions")
                .and_then(|a| a.as_array())
                .cloned()
                .unwrap_or_default();
            if groups.len() >= 2 {
                let state_a = parse_multi_steps(&groups[0], folder_uuids);
                let state_b = parse_multi_steps(&groups[1], folder_uuids);
                (
                    ActionKind::MultiActionSwitch { state_a, state_b },
                    KeyIconKind::MultiAction,
                    [255, 120, 70],
                )
            } else if let Some(first) = groups.first() {
                let steps = parse_multi_steps(first, folder_uuids);
                (ActionKind::MultiAction { steps }, KeyIconKind::MultiAction, [255, 120, 70])
            } else {
                (ActionKind::MultiAction { steps: vec![] }, KeyIconKind::MultiAction, [255, 120, 70])
            }
        }
        "com.elgato.streamdeck.system.website" => {
            let url = settings.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            (ActionKind::OpenUrl { url }, KeyIconKind::Web, [88, 166, 255])
        }
        "com.elgato.streamdeck.system.text" => {
            let text = settings.get("pastedText").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let enter = settings.get("sendEnter").and_then(|v| v.as_bool()).unwrap_or(false);
            (
                ActionKind::TextSnippet {
                    text,
                    send_enter: enter,
                },
                KeyIconKind::Text,
                [130, 180, 255],
            )
        }
        "com.elgato.streamdeck.system.open" | "com.elgato.streamdeck.system.openapp" => {
            let cmd = settings.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            (
                ActionKind::OpenApp {
                    command: cmd,
                    args: vec![],
                },
                KeyIconKind::App,
                [110, 200, 150],
            )
        }
        "com.elgato.streamdeck.system.multimedia" => (
            ActionKind::Multimedia {
                cmd: MediaAction::PlayPause,
            },
            KeyIconKind::PlayPause,
            [90, 200, 250],
        ),
        "com.elgato.streamdeck.system.keybrightness" => {
            (ActionKind::Brightness { step_pct: 15 }, KeyIconKind::Brightness, [255, 210, 90])
        }
        "com.elgato.streamdeck.system.sleep" => {
            (ActionKind::SleepDisplay, KeyIconKind::Sleep, [120, 140, 175])
        }
        "com.elgato.streamdeck.system.digitaltime" => (
            ActionKind::DigitalTime { show_seconds: true },
            KeyIconKind::Clock,
            [88, 166, 255],
        ),
        "com.elgato.streamdeck.timer" => (
            ActionKind::Timer { duration_secs: 300 },
            KeyIconKind::Timer,
            [245, 166, 35],
        ),
        _ => (
            ActionKind::SdkPluginAction {
                plugin_uuid: val
                    .get("Plugin")
                    .and_then(|p| p.get("UUID"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(uuid_str)
                    .to_string(),
                action_uuid: uuid_str.to_string(),
                settings: settings.clone(),
            },
            KeyIconKind::Plugin,
            [160, 170, 190],
        ),
    }
}

fn parse_multi_steps(
    group_val: &Value,
    folder_uuids: &mut HashMap<String, Uuid>,
) -> Vec<MultiActionStep> {
    let mut steps = Vec::new();
    let Some(arr) = group_val.get("Actions").and_then(|a| a.as_array()) else {
        return steps;
    };
    for item in arr {
        let uuid_str = item.get("UUID").and_then(|v| v.as_str()).unwrap_or("");
        let settings = item.get("Settings").cloned().unwrap_or(Value::Null);
        if uuid_str == "com.elgato.streamdeck.multiactions.delay" {
            let ms = settings.get("delay").and_then(|v| v.as_u64()).unwrap_or(250);
            steps.push(MultiActionStep::DelayMs(ms));
        } else {
            let label = extract_title(item, uuid_str);
            let (action, _, _) = map_elgato_action(item, uuid_str, &settings, folder_uuids);
            steps.push(MultiActionStep::Action {
                label,
                action: Box::new(action),
            });
        }
    }
    steps
}

fn extract_title(val: &Value, fallback_uuid: &str) -> String {
    if let Some(states) = val.get("States").and_then(|s| s.as_array()) {
        for st in states {
            if let Some(t) = st.get("Title").and_then(|v| v.as_str()) {
                let clean = t.replace('\n', " ").trim().to_string();
                if !clean.is_empty() {
                    return clean;
                }
            }
        }
    }
    if let Some(actions) = val.get("Actions").and_then(|a| a.as_array()) {
        if let Some(first_group) = actions.first() {
            if let Some(sub_arr) = first_group.get("Actions").and_then(|a| a.as_array()) {
                for sub in sub_arr {
                    if let Some(states) = sub.get("States").and_then(|s| s.as_array()) {
                        for st in states {
                            if let Some(t) = st.get("Title").and_then(|v| v.as_str()) {
                                let clean = t.replace('\n', " ").trim().to_string();
                                if !clean.is_empty() {
                                    return clean;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(scene) = val
        .get("Settings")
        .and_then(|s| s.get("scene"))
        .and_then(|v| v.as_str())
    {
        if !scene.is_empty() {
            return scene.to_string();
        }
    }
    val.get("Name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            fallback_uuid
                .rsplit('.')
                .next()
                .unwrap_or("Action")
                .to_string()
        })
}

fn copy_state_image(val: &Value, page_dir: &Path, asset_dir: &Path) -> Option<String> {
    let img_rel = val
        .get("States")
        .and_then(|s| s.as_array())
        .and_then(|arr| arr.first())
        .and_then(|st| st.get("Image"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())?;

    let candidate = page_dir.join(img_rel);
    let src = if candidate.is_file() {
        candidate
    } else {
        page_dir.join("Images").join(img_rel)
    };
    if !src.is_file() {
        return None;
    }
    let file_name = src.file_name()?.to_string_lossy().to_string();
    let dst = asset_dir.join(format!("{}_{}", Uuid::new_v4(), file_name));
    if fs::copy(&src, &dst).is_ok() {
        Some(dst.to_string_lossy().to_string())
    } else {
        None
    }
}

fn parse_coord(coord: &str) -> Option<(usize, usize)> {
    let mut parts = coord.split(',');
    let col: usize = parts.next()?.trim().parse().ok()?;
    let row: usize = parts.next()?.trim().parse().ok()?;
    Some((col, row))
}

fn read_json_bom_safe(path: &Path) -> Result<Value, ImportError> {
    let raw = fs::read_to_string(path)?;
    let trimmed = raw.trim_start_matches('\u{feff}');
    serde_json::from_str(trimmed).map_err(|source| ImportError::Json {
        file: path.display().to_string(),
        source,
    })
}
