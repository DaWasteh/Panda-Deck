use std::path::PathBuf;

use egui::Ui;
use panda_deck_core::{
    action_library_catalog, ActionCategory, ActionKind, AudioTargetMatcher, CameraControlParam,
    DialSlot, DiscordControlKind, EncoderBinding, KeySlot, ObsAction, ObsSceneTarget, Page,
    SoundboardMode,
};
use panda_deck_hid::{DialStripLayout, KeyIconKind};
use uuid::Uuid;

use crate::runtime::PandaDeckRuntime;
use crate::theme::{status_pill, PandaPalette};
use crate::ui_hardware::SelectedSlot;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilePickerTarget {
    SoundboardSlot(usize),
    ImportElgatoProfile,
    ExportPandaProfile,
}

pub struct FilePickerModalState {
    pub open: bool,
    pub current_dir: PathBuf,
    pub target: FilePickerTarget,
    pub filter_ext: Option<String>,
}

impl Default for FilePickerModalState {
    fn default() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        Self {
            open: false,
            current_dir: home,
            target: FilePickerTarget::ImportElgatoProfile,
            filter_ext: None,
        }
    }
}

pub fn render_left_action_library(
    ui: &mut Ui,
    pal: &PandaPalette,
    rt: &mut PandaDeckRuntime,
    selected: SelectedSlot,
    search_query: &mut String,
    cat_filter: &mut Option<ActionCategory>,
) {
    ui.heading("Actions & Extensions");
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(search_query)
                .desired_width(185.0)
                .hint_text("Search actions..."),
        );
        if ui.button("X").on_hover_text("Clear search").clicked() {
            search_query.clear();
        }
    });

    let selected_cat_label = cat_filter
        .map(|c| c.label())
        .unwrap_or("All Categories");
    egui::ComboBox::from_id_salt("lib_cat_combo")
        .width(220.0)
        .selected_text(selected_cat_label)
        .show_ui(ui, |ui| {
            ui.selectable_value(cat_filter, None, "All Categories");
            for &cat in ActionCategory::all() {
                ui.selectable_value(cat_filter, Some(cat), cat.label());
            }
        });

    ui.separator();

    let query = search_query.trim().to_ascii_lowercase();
    let catalog = action_library_catalog();

    egui::ScrollArea::vertical()
        .id_salt("action_library_scroll")
        .show(ui, |ui| {
            for tmpl in catalog {
                if let Some(cf) = cat_filter {
                    if tmpl.category != *cf {
                        continue;
                    }
                }
                if !query.is_empty()
                    && !tmpl.name.to_ascii_lowercase().contains(&query)
                    && !tmpl.description.to_ascii_lowercase().contains(&query)
                    && !tmpl.category.label().to_ascii_lowercase().contains(&query)
                {
                    continue;
                }

                egui::Frame::NONE
                    .fill(pal.bg_card)
                    .stroke(egui::Stroke::new(1.0_f32, pal.border))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let col = egui::Color32::from_rgb(
                                tmpl.accent[0],
                                tmpl.accent[1],
                                tmpl.accent[2],
                            );
                            let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot.center(), 4.5, col);
                            ui.label(
                                egui::RichText::new(&tmpl.name)
                                    .strong()
                                    .size(13.0)
                                    .color(pal.text_primary),
                            );
                        });
                        ui.label(
                            egui::RichText::new(&tmpl.description)
                                .size(11.0)
                                .color(pal.text_muted),
                        );
                        ui.horizontal(|ui| {
                            match selected {
                                SelectedSlot::Key(k) if tmpl.supports_key => {
                                    if ui.small_button(format!("Assign Key {}", k + 1)).clicked() {
                                        assign_template_to_key(rt, k, &tmpl);
                                    }
                                }
                                SelectedSlot::Dial(d) if tmpl.supports_dial => {
                                    if ui.small_button(format!("Assign Dial {}", d + 1)).clicked() {
                                        if let Some(ref b) = tmpl.dial_binding {
                                            assign_binding_to_dial(rt, d, b.clone());
                                        }
                                    }
                                }
                                _ => {
                                    if tmpl.supports_key && ui.small_button("Key").clicked() {
                                        let target = match selected {
                                            SelectedSlot::Key(k) => k,
                                            _ => 0,
                                        };
                                        assign_template_to_key(rt, target, &tmpl);
                                    }
                                    if tmpl.supports_dial && ui.small_button("Dial").clicked() {
                                        let target = match selected {
                                            SelectedSlot::Dial(d) => d,
                                            _ => 0,
                                        };
                                        if let Some(ref b) = tmpl.dial_binding {
                                            assign_binding_to_dial(rt, target, b.clone());
                                        }
                                    }
                                }
                            }
                        });
                    });
                ui.add_space(4.0);
            }
        });
}

fn assign_template_to_key(
    rt: &mut PandaDeckRuntime,
    key_idx: usize,
    tmpl: &panda_deck_core::ActionTemplate,
) {
    let mut action = tmpl.key_action.clone();
    if let ActionKind::OpenFolder { ref mut folder_id } = action {
        let fid = Uuid::new_v4();
        *folder_id = fid;
        let mut folder = Page::new("New Folder");
        folder.id = fid;
        folder.keys[0] = Some(KeySlot::new(
            "Back",
            KeyIconKind::Back,
            [160, 175, 195],
            ActionKind::BackToParent,
        ));
        if let Some(p) = rt.config.active_profile_mut() {
            p.folders.insert(fid, folder);
        }
    }
    let slot = KeySlot::new(&tmpl.name, tmpl.icon, tmpl.accent, action);
    let nav = &mut rt.navigator;
    if let Some(p) = rt.config.active_profile_mut() {
        if let Some(pg) = nav.current_page_mut(p) {
            pg.keys[key_idx] = Some(slot);
        }
    }
    rt.navigator.mark_dirty();
    rt.save_config_now();
}

fn assign_binding_to_dial(rt: &mut PandaDeckRuntime, dial_idx: usize, mut b: EncoderBinding) {
    b.id = Uuid::new_v4();
    let nav = &mut rt.navigator;
    if let Some(p) = rt.config.active_profile_mut() {
        if let Some(pg) = nav.current_page_mut(p) {
            pg.dials[dial_idx] = Some(DialSlot::single(b));
        }
    }
    rt.navigator.mark_dirty();
    rt.save_config_now();
}

pub fn render_right_inspector(
    ui: &mut Ui,
    pal: &PandaPalette,
    rt: &mut PandaDeckRuntime,
    selected: SelectedSlot,
    file_picker: &mut FilePickerModalState,
) {
    let header_title = match selected {
        SelectedSlot::Key(k) => format!("Inspector · Key {} ({},{})", k + 1, k % 4, k / 4),
        SelectedSlot::Dial(d) => format!("Inspector · Rotary Dial {}", d + 1),
    };
    ui.heading(header_title);
    ui.separator();

    egui::ScrollArea::vertical()
        .id_salt("inspector_scroll")
        .show(ui, |ui| match selected {
            SelectedSlot::Key(idx) => render_key_inspector(ui, pal, rt, idx, file_picker),
            SelectedSlot::Dial(idx) => render_dial_inspector(ui, pal, rt, idx),
        });
}

fn render_key_inspector(
    ui: &mut Ui,
    pal: &PandaPalette,
    rt: &mut PandaDeckRuntime,
    key_idx: usize,
    file_picker: &mut FilePickerModalState,
) {
    let mut slot_opt = {
        let Some(profile) = rt.config.active_profile() else {
            return;
        };
        rt.navigator
            .current_page(profile)
            .and_then(|p| p.keys[key_idx].clone())
    };

    let Some(ref mut slot) = slot_opt else {
        ui.label(
            egui::RichText::new("Empty key slot. Pick an action from the left library to assign it here.")
                .color(pal.text_muted),
        );
        return;
    };

    let mut changed = false;
    let mut preview_sound: Option<(String, Option<String>, u8)> = None;

    ui.label("Title");
    if ui.text_edit_singleline(&mut slot.title).changed() {
        changed = true;
    }

    ui.horizontal(|ui| {
        ui.label("Icon:");
        egui::ComboBox::from_id_salt("key_icon_combo")
            .selected_text(format!("{:?}", slot.icon))
            .show_ui(ui, |ui| {
                for ic in all_icons() {
                    if ui.selectable_value(&mut slot.icon, *ic, format!("{ic:?}")).changed() {
                        changed = true;
                    }
                }
            });
    });

    if render_accent_swatches(ui, &mut slot.accent) {
        changed = true;
    }

    ui.separator();
    ui.label(egui::RichText::new("Action Configuration").strong());
    ui.add_space(4.0);

    match &mut slot.action {
        ActionKind::Hotkey { keys } => {
            let mut joined = keys.join("+");
            ui.label("Key Combo (e.g. Ctrl+Shift+M):");
            if ui.text_edit_singleline(&mut joined).changed() {
                *keys = joined
                    .split('+')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                changed = true;
            }
        }
        ActionKind::TextSnippet { text, send_enter } => {
            ui.label("Text Snippet:");
            if ui.text_edit_multiline(text).changed() {
                changed = true;
            }
            if ui.checkbox(send_enter, "Press Enter after typing").changed() {
                changed = true;
            }
        }
        ActionKind::OpenUrl { url } => {
            ui.label("Website URL:");
            if ui.text_edit_singleline(url).changed() {
                changed = true;
            }
        }
        ActionKind::OpenApp { command, args } => {
            ui.label("Command / Binary:");
            if ui.text_edit_singleline(command).changed() {
                changed = true;
            }
            let mut args_str = args.join(" ");
            ui.label("Arguments:");
            if ui.text_edit_singleline(&mut args_str).changed() {
                *args = args_str.split_whitespace().map(|s| s.to_string()).collect();
                changed = true;
            }
        }
        ActionKind::Timer { duration_secs } => {
            let mut secs = *duration_secs as i64;
            if ui.add(egui::DragValue::new(&mut secs).range(5..=7200).suffix(" s")).changed() {
                *duration_secs = secs.max(5) as u64;
                changed = true;
            }
        }
        ActionKind::DigitalTime { show_seconds } => {
            if ui.checkbox(show_seconds, "Show Seconds").changed() {
                changed = true;
            }
        }
        ActionKind::SoundboardPlay {
            path,
            preset,
            volume_pct,
            mode,
        } => {
            let preset_str = preset.as_deref().unwrap_or("(Custom File)");
            egui::ComboBox::from_id_salt("sb_preset_combo")
                .selected_text(preset_str)
                .show_ui(ui, |ui| {
                    for p in ["fanfare", "chime", "airhorn", "beep"] {
                        let is_sel = preset.as_deref() == Some(p);
                        if ui.selectable_label(is_sel, p).clicked() {
                            *preset = Some(p.to_string());
                            changed = true;
                        }
                    }
                    if ui.selectable_label(preset.is_none(), "(Custom File)").clicked() {
                        *preset = None;
                        changed = true;
                    }
                });

            ui.label("Audio File Path (WAV/MP3/OGG/FLAC):");
            ui.horizontal(|ui| {
                if ui
                    .add(egui::TextEdit::singleline(path).desired_width(195.0))
                    .changed()
                {
                    if !path.is_empty() {
                        *preset = None;
                    }
                    changed = true;
                }
                if ui.button("Browse").clicked() {
                    file_picker.open = true;
                    file_picker.target = FilePickerTarget::SoundboardSlot(key_idx);
                    file_picker.filter_ext = Some("audio".to_string());
                }
            });

            let mut vol = *volume_pct as u32;
            if ui.add(egui::Slider::new(&mut vol, 0..=150).text("Volume %")).changed() {
                *volume_pct = vol as u8;
                changed = true;
            }
            egui::ComboBox::from_id_salt("sb_mode_combo")
                .selected_text(format!("{mode:?}"))
                .show_ui(ui, |ui| {
                    for m in [SoundboardMode::Overlap, SoundboardMode::Toggle, SoundboardMode::Loop] {
                        if ui.selectable_value(mode, m, format!("{m:?}")).changed() {
                            changed = true;
                        }
                    }
                });
            if ui.button("▶ Preview Sound").clicked() {
                preview_sound = Some((path.clone(), preset.clone(), *volume_pct));
            }
        }
        ActionKind::Obs(obs_act) => {
            render_obs_action_editor(ui, obs_act, &mut changed);
        }
        ActionKind::AudioMute { target } | ActionKind::AudioVolume { target, .. } => {
            render_audio_target_editor(ui, target, &rt.pulse_snapshot, &mut changed);
        }
        ActionKind::CameraPreset { param, value } => {
            egui::ComboBox::from_id_salt("cam_preset_param")
                .selected_text(param.label())
                .show_ui(ui, |ui| {
                    for p in all_camera_params() {
                        if ui.selectable_value(param, *p, p.label()).changed() {
                            changed = true;
                        }
                    }
                });
            if ui.add(egui::DragValue::new(value).prefix("Value: ")).changed() {
                changed = true;
            }
        }
        ActionKind::MultiAction { steps } => {
            ui.label(format!("{} sequential steps:", steps.len()));
            for (i, st) in steps.iter().enumerate() {
                ui.label(egui::RichText::new(format!("{}. {:?}", i + 1, st)).size(11.0).color(pal.text_muted));
            }
        }
        ActionKind::MultiActionSwitch { state_a, state_b } => {
            ui.label(format!("State A: {} steps · State B: {} steps", state_a.len(), state_b.len()));
        }
        ActionKind::SdkPluginAction {
            plugin_uuid,
            action_uuid,
            settings,
        } => {
            ui.label(format!("Plugin: {plugin_uuid}"));
            ui.label(format!("Action: {action_uuid}"));
            ui.label(
                egui::RichText::new(serde_json::to_string_pretty(settings).unwrap_or_default())
                    .monospace()
                    .size(11.0),
            );
        }
        other => {
            ui.label(
                egui::RichText::new(format!("Action: {other:?}"))
                    .size(11.5)
                    .color(pal.text_muted),
            );
        }
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.button("▶ Test Slot").clicked() {
            rt.inject_virtual_or_sim_event(panda_deck_hid::HardwareEvent::KeyDown(key_idx as u8));
        }
        if ui.button("Remove").clicked() {
            let nav = &mut rt.navigator;
            if let Some(p) = rt.config.active_profile_mut() {
                if let Some(pg) = nav.current_page_mut(p) {
                    pg.keys[key_idx] = None;
                }
            }
            rt.navigator.mark_dirty();
            rt.save_config_now();
        }
    });

    if let Some((path, preset, vol)) = preview_sound {
        let _ = rt.soundboard.trigger(
            Uuid::new_v4(),
            &path,
            preset.as_deref(),
            vol,
            SoundboardMode::Overlap,
        );
    }

    if changed {
        let nav = &mut rt.navigator;
        if let Some(p) = rt.config.active_profile_mut() {
            if let Some(pg) = nav.current_page_mut(p) {
                pg.keys[key_idx] = slot_opt;
            }
        }
        rt.navigator.mark_dirty();
        rt.save_config_now();
    }
}

fn render_dial_inspector(
    ui: &mut Ui,
    pal: &PandaPalette,
    rt: &mut PandaDeckRuntime,
    dial_idx: usize,
) {
    let mut dial_opt = {
        let Some(profile) = rt.config.active_profile() else {
            return;
        };
        rt.navigator
            .current_page(profile)
            .and_then(|p| p.dials[dial_idx].clone())
    };

    let Some(ref mut dial_slot) = dial_opt else {
        ui.label(
            egui::RichText::new("Empty Dial slot. Select a dial action on the left to bind it.")
                .color(pal.text_muted),
        );
        return;
    };

    let mut changed = false;

    // Dial Stack selector & controls
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(format!("Dial Stack ({} layer/s)", dial_slot.items.len())).strong());
        if ui.small_button("+ Add Layer").clicked() {
            dial_slot.items.push(EncoderBinding::new(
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
            ));
            dial_slot.active_index = dial_slot.items.len() - 1;
            changed = true;
        }
    });

    if dial_slot.items.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            for i in 0..dial_slot.items.len() {
                let lbl = format!("{}: {}", i + 1, dial_slot.items[i].title);
                if ui.selectable_label(dial_slot.active_index == i, lbl).clicked() {
                    dial_slot.active_index = i;
                    changed = true;
                }
            }
        });
    }

    let pulse_snap = rt.pulse_snapshot.clone();
    if let Some(binding) = dial_slot.active_mut() {
        ui.separator();
        ui.label("Label");
        if ui.text_edit_singleline(&mut binding.title).changed() {
            changed = true;
        }
        ui.horizontal(|ui| {
            ui.label("Strip Layout:");
            egui::ComboBox::from_id_salt("dial_layout_combo")
                .selected_text(format!("{:?}", binding.layout))
                .show_ui(ui, |ui| {
                    for lay in [
                        DialStripLayout::MeterBar,
                        DialStripLayout::MediaCard,
                        DialStripLayout::CameraParam,
                        DialStripLayout::DualValue,
                        DialStripLayout::StackCard,
                    ] {
                        if ui.selectable_value(&mut binding.layout, lay, format!("{lay:?}")).changed() {
                            changed = true;
                        }
                    }
                });
        });

        if render_accent_swatches(ui, &mut binding.accent) {
            changed = true;
        }

        ui.separator();
        match &mut binding.rotate_action {
            ActionKind::AudioVolume { target, step_pct } => {
                render_audio_target_editor(ui, target, &pulse_snap, &mut changed);
                let mut st = *step_pct as i32;
                if ui.add(egui::Slider::new(&mut st, 1..=15).text("Step %")).changed() {
                    *step_pct = st as i8;
                    changed = true;
                }
            }
            ActionKind::Obs(obs_act) => {
                render_obs_action_editor(ui, obs_act, &mut changed);
            }
            ActionKind::DiscordVoice { control, step_pct } => {
                egui::ComboBox::from_id_salt("dc_ctrl_combo")
                    .selected_text(format!("{control:?}"))
                    .show_ui(ui, |ui| {
                        for c in [
                            DiscordControlKind::InputVolume,
                            DiscordControlKind::OutputVolume,
                        ] {
                            if ui.selectable_value(control, c, format!("{c:?}")).changed() {
                                changed = true;
                            }
                        }
                    });
                let mut st = *step_pct as i32;
                if ui.add(egui::Slider::new(&mut st, 1..=15).text("Step %")).changed() {
                    *step_pct = st as i8;
                    changed = true;
                }
            }
            ActionKind::SpotifyMedia {
                volume_step,
                show_artwork,
                ..
            } => {
                let mut st = *volume_step as i32;
                if ui.add(egui::Slider::new(&mut st, 1..=15).text("Vol Step %")).changed() {
                    *volume_step = st as i8;
                    changed = true;
                }
                if ui.checkbox(show_artwork, "Show Track Artwork").changed() {
                    changed = true;
                }
            }
            ActionKind::CameraAdjust {
                param,
                step,
                push_resets_auto,
            } => {
                egui::ComboBox::from_id_salt("cam_dial_param")
                    .selected_text(param.label())
                    .show_ui(ui, |ui| {
                        for p in all_camera_params() {
                            if ui.selectable_value(param, *p, p.label()).changed() {
                                changed = true;
                            }
                        }
                    });
                if ui.add(egui::DragValue::new(step).prefix("Step: ")).changed() {
                    changed = true;
                }
                if ui.checkbox(push_resets_auto, "Dial push toggles Auto / resets").changed() {
                    changed = true;
                }
            }
            other => {
                ui.label(
                    egui::RichText::new(format!("{other:?}"))
                        .size(11.0)
                        .color(pal.text_muted),
                );
            }
        }
    }

    if changed {
        let nav = &mut rt.navigator;
        if let Some(p) = rt.config.active_profile_mut() {
            if let Some(pg) = nav.current_page_mut(p) {
                pg.dials[dial_idx] = dial_opt;
            }
        }
        rt.navigator.mark_dirty();
        rt.save_config_now();
    }
}

fn render_audio_target_editor(
    ui: &mut Ui,
    target: &mut AudioTargetMatcher,
    pulse: &panda_deck_linux::PulseSnapshot,
    changed: &mut bool,
) {
    ui.label("Audio Target:");
    egui::ComboBox::from_id_salt("pulse_target_combo")
        .width(250.0)
        .selected_text(target.label())
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(matches!(target, AudioTargetMatcher::DefaultSink), "Master Output (Default Sink)")
                .clicked()
            {
                *target = AudioTargetMatcher::DefaultSink;
                *changed = true;
            }
            if ui
                .selectable_label(matches!(target, AudioTargetMatcher::DefaultSource), "Microphone (Default Source)")
                .clicked()
            {
                *target = AudioTargetMatcher::DefaultSource;
                *changed = true;
            }
            for stream in &pulse.sink_inputs {
                let lbl = format!("App: {}", stream.app_name);
                let is_sel = matches!(target, AudioTargetMatcher::AppName(n) if n == &stream.app_name);
                if ui.selectable_label(is_sel, lbl).clicked() {
                    *target = AudioTargetMatcher::AppName(stream.app_name.clone());
                    *changed = true;
                }
            }
            for preset_app in ["Discord", "Spotify", "Firefox", "OBS"] {
                let is_sel = matches!(target, AudioTargetMatcher::AppName(n) if n == preset_app);
                if ui
                    .selectable_label(is_sel, format!("App Preset: {preset_app}"))
                    .clicked()
                {
                    *target = AudioTargetMatcher::AppName(preset_app.to_string());
                    *changed = true;
                }
            }
        });
}

fn render_obs_action_editor(ui: &mut Ui, act: &mut ObsAction, changed: &mut bool) {
    match act {
        ObsAction::SwitchScene { scene, target } => {
            ui.label("OBS Scene Name:");
            if ui.text_edit_singleline(scene).changed() {
                *changed = true;
            }
            ui.horizontal(|ui| {
                ui.label("Target:");
                if ui.selectable_value(target, ObsSceneTarget::Program, "Program").changed() {
                    *changed = true;
                }
                if ui.selectable_value(target, ObsSceneTarget::Preview, "Preview").changed() {
                    *changed = true;
                }
            });
        }
        ObsAction::ToggleSource { scene, source } => {
            ui.label("Scene:");
            if ui.text_edit_singleline(scene).changed() {
                *changed = true;
            }
            ui.label("Source Name:");
            if ui.text_edit_singleline(source).changed() {
                *changed = true;
            }
        }
        ObsAction::MixerVolume { input, step_pct } => {
            ui.label("OBS Audio Source:");
            if ui.text_edit_singleline(input).changed() {
                *changed = true;
            }
            if ui.add(egui::Slider::new(step_pct, 1.0..=15.0).text("Step %")).changed() {
                *changed = true;
            }
        }
        ObsAction::MixerMute { input } => {
            ui.label("OBS Audio Source:");
            if ui.text_edit_singleline(input).changed() {
                *changed = true;
            }
        }
        other => {
            ui.label(format!("OBS Mode: {other:?}"));
        }
    }
}

fn render_accent_swatches(ui: &mut Ui, accent: &mut [u8; 3]) -> bool {
    let mut changed = false;
    let swatches = [
        [76, 175, 245],
        [30, 215, 96],
        [145, 70, 255],
        [245, 166, 35],
        [235, 87, 87],
        [72, 200, 180],
        [114, 137, 218],
    ];
    ui.horizontal(|ui| {
        ui.label("Accent:");
        for sw in swatches {
            let c = egui::Color32::from_rgb(sw[0], sw[1], sw[2]);
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
            ui.painter().circle_filled(rect.center(), 7.5, c);
            if *accent == sw {
                ui.painter().circle_stroke(rect.center(), 9.0, egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
            }
            if resp.clicked() {
                *accent = sw;
                changed = true;
            }
        }
    });
    changed
}

pub fn render_bottom_drawer(
    ui: &mut Ui,
    pal: &PandaPalette,
    rt: &mut PandaDeckRuntime,
    active_tab: &mut usize,
    file_picker: &mut FilePickerModalState,
) {
    ui.horizontal(|ui| {
        for (idx, lbl) in [
            "HID & Action Log",
            "Audio, OBS & MPRIS Live",
            "Hardware, USB Hub & udev",
            "SDK v2 Plugins & .sdProfile",
        ]
        .into_iter()
        .enumerate()
        {
            if ui.selectable_label(*active_tab == idx, lbl).clicked() {
                *active_tab = idx;
            }
        }
    });
    ui.separator();

    egui::ScrollArea::vertical()
        .id_salt("bottom_drawer_scroll")
        .show(ui, |ui| match *active_tab {
            0 => {
                ui.columns(2, |cols| {
                    cols[0].label(egui::RichText::new("Action Execution Telemetry").strong());
                    for entry in rt.action_log.iter().rev().take(18) {
                        cols[0].label(
                            egui::RichText::new(format!("[{}] {}", entry.time_str, entry.message))
                                .monospace()
                                .size(11.5),
                        );
                    }
                    cols[1].label(egui::RichText::new("USB HID Frame Trace (0x01 IN / 0x02 OUT / 0x03 FEAT)").strong());
                    for pkt in rt.recent_packets().iter().rev().take(18) {
                        cols[1].label(
                            egui::RichText::new(format!(
                                "{:?} {} · {} [{}]",
                                pkt.direction, pkt.command_label, pkt.summary, pkt.bytes_hex_preview
                            ))
                            .monospace()
                            .size(11.0)
                            .color(pal.text_muted),
                        );
                    }
                });
            }
            1 => {
                ui.columns(3, |cols| {
                    cols[0].label(egui::RichText::new("PulseAudio / PipeWire").strong());
                    cols[0].label(format!(
                        "Server: {}",
                        if rt.pulse_snapshot.connected {
                            &rt.pulse_snapshot.server_info
                        } else {
                            "Disconnected"
                        }
                    ));
                    for s in &rt.pulse_snapshot.sinks {
                        cols[0].label(format!("Sink: {} ({}%{})", s.description, s.volume_pct, if s.muted { ", MUTE" } else { "" }));
                    }
                    for inp in &rt.pulse_snapshot.sink_inputs {
                        cols[0].label(format!("App: {} ({}%)", inp.app_name, inp.volume_pct));
                    }

                    cols[1].label(egui::RichText::new("OBS Studio WebSocket v5").strong());
                    cols[1].label(format!(
                        "Status: {} | Scene: {}",
                        if rt.navigator.overlay.obs.connected { "Connected" } else { "Offline" },
                        rt.navigator.overlay.obs.current_scene
                    ));
                    cols[1].label(format!(
                        "Stream: {} | Record: {}",
                        rt.navigator.overlay.obs.streaming,
                        rt.navigator.overlay.obs.recording
                    ));

                    cols[2].label(egui::RichText::new("Spotify / MPRIS2 & Facecam Pro").strong());
                    cols[2].label(format!(
                        "MPRIS Player: {} ({}%)",
                        if rt.navigator.overlay.media.player_name.is_empty() {
                            "None active"
                        } else {
                            &rt.navigator.overlay.media.player_name
                        },
                        rt.navigator.overlay.media.volume_pct
                    ));
                    cols[2].label(format!(
                        "Facecam Pro V4L2: {}",
                        if rt.navigator.overlay.camera.connected { "Hardware" } else { "Mock/WSL" }
                    ));
                });
            }
            2 => {
                render_hardware_diagnostics_contents(ui, pal, rt);
            }
            _ => {
                ui.horizontal(|ui| {
                    if ui.button("Import Elgato .sdProfile Folder...").clicked() {
                        file_picker.open = true;
                        file_picker.target = FilePickerTarget::ImportElgatoProfile;
                        file_picker.filter_ext = None;
                    }
                    if ui.button("Rescan SDK v2 Plugins").clicked() {
                        rt.sdk_host.rescan_plugins(&rt.config_dir.join("plugins"));
                    }
                    ui.label(format!("SDK WebSocket Port: 127.0.0.1:{}", rt.sdk_host.port()));
                });
                let sdk = rt.sdk_snapshot();
                ui.label(format!(
                    "Plugins directory: {} ({} discovered, {} connected)",
                    rt.config_dir.join("plugins").display(),
                    sdk.discovered_plugins.len(),
                    sdk.connected_plugin_uuids.len()
                ));
                for p in &sdk.discovered_plugins {
                    ui.label(format!(
                        "• {} ({}) v{} — {} actions [Linux: {}]",
                        p.name, p.uuid, p.version, p.actions.len(), p.linux_supported
                    ));
                }
            }
        });
}

pub fn render_hardware_diagnostics_contents(
    ui: &mut Ui,
    pal: &PandaPalette,
    rt: &mut PandaDeckRuntime,
) {
    ui.horizontal(|ui| {
        if ui.button("Refresh Hardware & Permissions").clicked() {
            rt.refresh_diagnostics();
        }
        ui.label(
            egui::RichText::new(&rt.diagnostics.udev_rule_hint)
                .size(11.5)
                .color(pal.text_muted),
        );
    });
    ui.add_space(4.0);

    ui.label(egui::RichText::new("Detected Elgato HID Devices (VID 0x0FD9)").strong());
    if rt.diagnostics.elgato_hid_devices.is_empty() {
        ui.label(
            egui::RichText::new("No physical Elgato HID device attached in this session (Virtual Stream Deck + Simulator active).")
                .color(pal.text_muted),
        );
    } else {
        for d in &rt.diagnostics.elgato_hid_devices {
            ui.label(format!(
                "• {} (PID 0x{:04X}, SN: {}) — {}",
                d.product_name, d.pid, d.serial_number, d.path
            ));
        }
    }

    ui.add_space(4.0);
    ui.label(egui::RichText::new("Device Node Permissions (/dev/hidraw*, /dev/uinput, /dev/video*)").strong());
    for perm in &rt.diagnostics.permissions {
        ui.horizontal(|ui| {
            let (lbl, fill, fg) = if perm.readable && perm.writable {
                ("RW OK", pal.ok, egui::Color32::WHITE)
            } else if perm.exists {
                ("NEED UDEV", pal.warn, egui::Color32::BLACK)
            } else {
                ("MISSING", pal.border, pal.text_primary)
            };
            status_pill(ui, lbl, fill, fg);
            ui.label(format!("{} — {}", perm.path, perm.note));
        });
    }

    if !rt.diagnostics.usb_devices.is_empty() {
        ui.add_space(4.0);
        ui.label(egui::RichText::new("Linux sysfs USB Devices & Hubs").strong());
        for u in rt.diagnostics.usb_devices.iter().take(12) {
            ui.label(
                egui::RichText::new(format!(
                    "{}:{}  {} ({}) {} {}",
                    u.vid,
                    u.pid,
                    if u.product.is_empty() { &u.sysfs_name } else { &u.product },
                    u.speed_mbps,
                    if u.is_elgato { "[ELGATO]" } else { "" },
                    if u.is_hub { "[USB HUB]" } else { "" }
                ))
                .monospace()
                .size(11.0),
            );
        }
    }
}

fn all_icons() -> &'static [KeyIconKind] {
    &[
        KeyIconKind::Generic,
        KeyIconKind::ObsScene,
        KeyIconKind::Record,
        KeyIconKind::Stream,
        KeyIconKind::Mic,
        KeyIconKind::Speaker,
        KeyIconKind::Spotify,
        KeyIconKind::PlayPause,
        KeyIconKind::Next,
        KeyIconKind::Prev,
        KeyIconKind::Shuffle,
        KeyIconKind::Repeat,
        KeyIconKind::Soundboard,
        KeyIconKind::Twitch,
        KeyIconKind::Camera,
        KeyIconKind::Folder,
        KeyIconKind::Back,
        KeyIconKind::PageNext,
        KeyIconKind::PagePrev,
        KeyIconKind::Hotkey,
        KeyIconKind::Text,
        KeyIconKind::Web,
        KeyIconKind::App,
        KeyIconKind::Timer,
        KeyIconKind::Clock,
        KeyIconKind::Brightness,
        KeyIconKind::Sleep,
        KeyIconKind::MultiAction,
        KeyIconKind::Plugin,
    ]
}

fn all_camera_params() -> &'static [CameraControlParam] {
    &[
        CameraControlParam::Zoom,
        CameraControlParam::Pan,
        CameraControlParam::Tilt,
        CameraControlParam::Exposure,
        CameraControlParam::Gain,
        CameraControlParam::WhiteBalanceKelvin,
        CameraControlParam::Focus,
        CameraControlParam::Brightness,
        CameraControlParam::Contrast,
        CameraControlParam::Saturation,
    ]
}
