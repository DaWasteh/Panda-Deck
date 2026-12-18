use std::fs;

use panda_deck_core::{
    create_default_config, create_default_starter_profile, import_sd_profile, load_or_init_config,
    save_config, ActionKind, AudioTargetMatcher, ExecutionCommand, Navigator, ObsAction,
};
use panda_deck_hid::{HardwareEvent, StreamDeckDriver, VirtualStreamDeckPlus};
use tempfile::tempdir;

#[test]
fn test_navigator_folders_swipes_dial_stacks_sleep_and_multiaction() {
    let mut cfg = create_default_config();
    let (transport, handle) = VirtualStreamDeckPlus::new("TEST_SERIAL");
    let mut driver = StreamDeckDriver::new(Box::new(transport));
    let mut nav = Navigator::new();

    // Render starter page 1 onto VirtualStreamDeckPlus
    nav.render_to_driver(cfg.active_profile().unwrap(), &mut driver)
        .unwrap();
    assert_eq!(nav.active_page_index, 0);

    // 1. Key 0 opens Sounds folder
    let cmds = nav.handle_hardware_event(&mut cfg, HardwareEvent::KeyDown(0), 1000);
    assert!(cmds.is_empty());
    assert_eq!(nav.folder_stack.len(), 1);
    assert!(nav.breadcrumb(cfg.active_profile().unwrap()).contains("Sounds"));

    // Inside folder, key 0 is BackToParent
    nav.handle_hardware_event(&mut cfg, HardwareEvent::KeyDown(0), 1100);
    assert!(nav.folder_stack.is_empty());

    // 2. Touch strip horizontal swipe left flips to Page 2
    nav.handle_hardware_event(
        &mut cfg,
        HardwareEvent::TouchSwipe {
            x0: 680,
            y0: 50,
            x1: 120,
            y1: 50,
        },
        1200,
    );
    assert_eq!(nav.active_page_index, 1);

    // Swipe right returns to Page 1
    nav.handle_hardware_event(
        &mut cfg,
        HardwareEvent::TouchSwipe {
            x0: 120,
            y0: 50,
            x1: 680,
            y1: 50,
        },
        1300,
    );
    assert_eq!(nav.active_page_index, 0);

    // 3. Dial 3 is a Dial Stack (MIC OBS -> Master Out). Rotate emits OBS mixer first, tap cycles to Master Out
    let rot1 = nav.handle_hardware_event(
        &mut cfg,
        HardwareEvent::DialRotate { dial: 3, ticks: 2 },
        1400,
    );
    assert!(matches!(
        &rot1[0],
        ExecutionCommand::TriggerAction {
            action: ActionKind::Obs(ObsAction::MixerVolume { .. }),
            ticks: 2,
            ..
        }
    ));

    // Touch tap on zone 3 (x=700) cycles Dial Stack
    nav.handle_hardware_event(
        &mut cfg,
        HardwareEvent::TouchTap {
            x: 700,
            y: 50,
            zone: 3,
        },
        1500,
    );
    let rot2 = nav.handle_hardware_event(
        &mut cfg,
        HardwareEvent::DialRotate { dial: 3, ticks: -1 },
        1600,
    );
    assert!(matches!(
        &rot2[0],
        ExecutionCommand::TriggerAction {
            action: ActionKind::AudioVolume {
                target: AudioTargetMatcher::DefaultSink,
                ..
            },
            ticks: -1,
            ..
        }
    ));

    // 4. Two-state MultiActionSwitch on Key 4 toggles cleanly between state_a and state_b
    let m1 = nav.handle_hardware_event(&mut cfg, HardwareEvent::KeyDown(4), 1700);
    assert!(matches!(
        &m1[0],
        ExecutionCommand::TriggerAction { slot_label, .. } if slot_label == "Facecam Off"
    ));
    let m2 = nav.handle_hardware_event(&mut cfg, HardwareEvent::KeyDown(4), 1800);
    assert!(matches!(
        &m2[0],
        ExecutionCommand::TriggerAction { slot_label, .. } if slot_label == "Facecam On"
    ));

    // 5. Sleep & Wake swallows wake key press cleanly
    nav.handle_hardware_event(
        &mut cfg,
        HardwareEvent::TouchSwipe {
            x0: 100,
            y0: 50,
            x1: 680,
            y1: 50,
        },
        1900,
    ); // page 3
    let sleep_cmds = nav.handle_hardware_event(&mut cfg, HardwareEvent::KeyDown(6), 2000);
    assert!(matches!(sleep_cmds[0], ExecutionCommand::SetBrightness(0)));
    assert!(nav.sleeping);
    let wake_cmds = nav.handle_hardware_event(&mut cfg, HardwareEvent::KeyDown(4), 2100);
    assert!(!nav.sleeping);
    assert!(matches!(wake_cmds[0], ExecutionCommand::SetBrightness(80)));
    assert_eq!(wake_cmds.len(), 1); // hotkey on key 4 did NOT fire during wake

    nav.render_to_driver(cfg.active_profile().unwrap(), &mut driver)
        .unwrap();
    let snap = handle.snapshot().unwrap();
    assert_eq!(snap.keys.len(), 8);
}

#[test]
fn test_elgato_profiles_v3_importer_and_config_storage() {
    let dir = tempdir().unwrap();
    let sd_dir = dir.path().join("Streaming.sdProfile");
    let page1_id = "d13ea596-354c-4696-93ad-521af88ecce9";
    let page2_id = "9846779c-2779-4b42-b23a-7e7667e2868a";
    let folder_id = "3eda9bfe-2b5c-4956-99ca-186fde2eb3e6";

    fs::create_dir_all(sd_dir.join("Profiles").join(page1_id.to_ascii_uppercase())).unwrap();
    fs::create_dir_all(sd_dir.join("Profiles").join(page2_id.to_ascii_uppercase())).unwrap();
    fs::create_dir_all(sd_dir.join("Profiles").join(folder_id.to_ascii_uppercase())).unwrap();

    // Prefix with UTF-8 BOM to validate BOM-safe parsing
    let top_json = format!(
        "\u{feff}{{\"Device\":{{\"Model\":\"20GBD9901\"}},\"Name\":\"Streaming\",\"Pages\":{{\"Current\":\"{page1_id}\",\"Default\":\"{page1_id}\",\"Pages\":[\"{page1_id}\",\"{page2_id}\"]}},\"Version\":\"3.0\"}}"
    );
    fs::write(sd_dir.join("manifest.json"), top_json).unwrap();

    let p1_json = format!(
        r#"{{
  "Controllers": [
    {{
      "Type": "Keypad",
      "Actions": {{
        "0,0": {{
          "UUID": "com.elgato.streamdeck.profile.openchild",
          "Name": "Create Folder",
          "Settings": {{ "ProfileUUID": "{folder_id}" }},
          "States": [{{ "Title": "Sounds" }}]
        }},
        "1,0": {{
          "UUID": "com.elgato.twitch.createclip",
          "Name": "Create Clip",
          "Settings": {{}},
          "States": [{{ "Title": "Clip" }}]
        }},
        "2,1": {{
          "UUID": "com.elgato.obsstudio.scene",
          "Name": "Scene",
          "Settings": {{ "scene": "GAMING", "target": "program" }},
          "States": [{{}}]
        }},
        "0,1": {{
          "UUID": "com.elgato.streamdeck.multiactions.routine",
          "Name": "Multi Action",
          "Actions": [
            {{ "Actions": [{{ "UUID": "com.elgato.obsstudio.source", "Settings": {{ "scene": "Just Chatting", "sceneitemname": "FaceCam Pro" }}, "States": [{{"Title": "NOTAUS"}}] }}] }},
            {{ "Actions": [{{ "UUID": "com.elgato.obsstudio.source", "Settings": {{ "scene": "Just Chatting", "sceneitemname": "FaceCam Pro" }}, "States": [{{"Title": "CAM ON"}}] }}] }}
          ],
          "States": [{{}}]
        }}
      }}
    }},
    {{
      "Type": "Encoder",
      "Actions": {{
        "0,0": {{
          "UUID": "com.elgato.discord.volumecontrol",
          "Name": "Volume Control",
          "Settings": {{ "device": "input", "volValue": 3 }},
          "States": [{{ "Title": "DC MIC" }}]
        }},
        "1,0": {{
          "UUID": "com.elgato.obsstudio.mixeraudio.volume",
          "Name": "Audio Mixer Volume",
          "Settings": {{ "source": "Discord", "step": 1 }},
          "States": [{{ "Title": "Discord" }}]
        }}
      }}
    }}
  ],
  "Name": "Main"
}}"#
    );
    fs::write(
        sd_dir.join("Profiles").join(page1_id.to_ascii_uppercase()).join("manifest.json"),
        p1_json,
    )
    .unwrap();

    let p2_json = r#"{
  "Controllers": [
    {
      "Type": "Keypad",
      "Actions": {
        "0,0": { "UUID": "com.elgato.spotify.player-control", "Name": "Playback Control", "Settings": { "showArtwork": true }, "States": [{}] }
      }
    },
    {
      "Type": "Encoder",
      "Actions": {
        "0,0": { "UUID": "com.elgato.spotify.multimedia", "Name": "Multimedia", "Settings": { "volumeStep": 5 }, "States": [{}] }
      }
    }
  ]
}"#;
    fs::write(
        sd_dir.join("Profiles").join(page2_id.to_ascii_uppercase()).join("manifest.json"),
        p2_json,
    )
    .unwrap();

    let folder_json = r#"{
  "Controllers": [
    {
      "Type": "Keypad",
      "Actions": {
        "0,0": { "UUID": "com.elgato.streamdeck.profile.backtoparent", "Name": "Parent Folder", "Settings": {}, "States": [{}] },
        "0,1": { "UUID": "com.elgato.streamdeck.soundboard.playaudio", "Name": "Play Audio", "Settings": { "path": "/tmp/fanfare.mp3", "volume": 50, "actionType": 1 }, "States": [{ "Title": "Fanfahren" }] }
      }
    }
  ],
  "Name": "Sounds"
}"#;
    fs::write(
        sd_dir.join("Profiles").join(folder_id.to_ascii_uppercase()).join("manifest.json"),
        folder_json,
    )
    .unwrap();

    let imported = import_sd_profile(&sd_dir, &dir.path().join("assets")).unwrap();
    assert_eq!(imported.name, "Streaming");
    assert_eq!(imported.root_pages.len(), 2);
    assert_eq!(imported.folders.len(), 1);
    assert_eq!(imported.root_pages[0].keys[1].as_ref().unwrap().title, "Clip");
    assert!(matches!(
        imported.root_pages[0].keys[6].as_ref().unwrap().action,
        ActionKind::Obs(ObsAction::SwitchScene { ref scene, .. }) if scene == "GAMING"
    ));
    assert!(matches!(
        imported.root_pages[0].keys[4].as_ref().unwrap().action,
        ActionKind::MultiActionSwitch { .. }
    ));
    assert_eq!(
        imported.root_pages[0].dials[0]
            .as_ref()
            .unwrap()
            .active()
            .unwrap()
            .title,
        "DC MIC"
    );

    // Config save/load persistence roundtrip
    let cfg_dir = dir.path().join("cfg");
    let mut cfg = load_or_init_config(&cfg_dir).unwrap();
    cfg.profiles.push(imported);
    save_config(&cfg_dir, &cfg).unwrap();
    let reloaded = load_or_init_config(&cfg_dir).unwrap();
    assert_eq!(reloaded.profiles.len(), 2);

    // Smart profile regex matching
    let mut starter = create_default_starter_profile();
    starter.window_match_regex = Some("obs|studio".to_string());
    let nav = Navigator::new();
    assert_eq!(
        nav.find_smart_profile_match(&[starter.clone()], "obs64"),
        Some(starter.id)
    );
}
