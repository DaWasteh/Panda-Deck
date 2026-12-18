use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use eframe::egui;
use panda_deck_core::{ActionCategory, Page, Profile};
use panda_deck_hid::HardwareEvent;
use panda_deck_linux::TwitchCredentials;

use crate::runtime::{HardwareConnectionMode, PandaDeckRuntime};
use crate::theme::{apply_panda_theme, status_pill, PandaPalette};
use crate::ui_hardware::{render_hardware_center_panel, HardwareTextures, SelectedSlot};
use crate::ui_inspector::{
    render_bottom_drawer, render_hardware_diagnostics_contents, render_left_action_library,
    render_right_inspector, FilePickerModalState, FilePickerTarget,
};

#[derive(Debug, Clone)]
pub enum UiScriptStep {
    WaitFrames(u32),
    Theme(bool),
    Page(usize),
    SelectKey(usize),
    SelectDial(usize),
    DialRotate(u8, i8),
    SwipeLeft,
    SwipeRight,
    TriggerKey(usize),
    OpenDiagnosticsModal(bool),
    OpenSettingsModal(bool),
    ForceProfilePopup(bool),
    BottomTab(usize),
    TouchMarker(PathBuf),
    Quit,
}

pub fn load_ui_script(path: &std::path::Path) -> VecDeque<UiScriptStep> {
    let mut steps = VecDeque::new();
    let Ok(raw) = fs::read_to_string(path) else {
        return steps;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = trimmed.splitn(3, ' ').collect();
        match parts[0] {
            "wait_frames" => {
                if let Some(n) = parts.get(1).and_then(|s| s.parse().ok()) {
                    steps.push_back(UiScriptStep::WaitFrames(n));
                }
            }
            "theme" => {
                let dark = parts.get(1).map(|s| *s != "light").unwrap_or(true);
                steps.push_back(UiScriptStep::Theme(dark));
            }
            "page" => {
                if let Some(idx) = parts.get(1).and_then(|s| s.parse().ok()) {
                    steps.push_back(UiScriptStep::Page(idx));
                }
            }
            "select_key" => {
                if let Some(idx) = parts.get(1).and_then(|s| s.parse().ok()) {
                    steps.push_back(UiScriptStep::SelectKey(idx));
                }
            }
            "select_dial" => {
                if let Some(idx) = parts.get(1).and_then(|s| s.parse().ok()) {
                    steps.push_back(UiScriptStep::SelectDial(idx));
                }
            }
            "dial_rotate" => {
                if let (Some(d), Some(t)) = (
                    parts.get(1).and_then(|s| s.parse().ok()),
                    parts.get(2).and_then(|s| s.parse().ok()),
                ) {
                    steps.push_back(UiScriptStep::DialRotate(d, t));
                }
            }
            "swipe_left" => steps.push_back(UiScriptStep::SwipeLeft),
            "swipe_right" => steps.push_back(UiScriptStep::SwipeRight),
            "trigger_key" => {
                if let Some(idx) = parts.get(1).and_then(|s| s.parse().ok()) {
                    steps.push_back(UiScriptStep::TriggerKey(idx));
                }
            }
            "open_diagnostics" => steps.push_back(UiScriptStep::OpenDiagnosticsModal(true)),
            "close_diagnostics" => steps.push_back(UiScriptStep::OpenDiagnosticsModal(false)),
            "open_settings" => steps.push_back(UiScriptStep::OpenSettingsModal(true)),
            "close_settings" => steps.push_back(UiScriptStep::OpenSettingsModal(false)),
            "open_profile_popup" => steps.push_back(UiScriptStep::ForceProfilePopup(true)),
            "close_profile_popup" => steps.push_back(UiScriptStep::ForceProfilePopup(false)),
            "bottom_tab" => {
                if let Some(t) = parts.get(1).and_then(|s| s.parse().ok()) {
                    steps.push_back(UiScriptStep::BottomTab(t));
                }
            }
            "touch_marker" => {
                if let Some(p) = parts.get(1) {
                    steps.push_back(UiScriptStep::TouchMarker(PathBuf::from(p)));
                }
            }
            "quit" => steps.push_back(UiScriptStep::Quit),
            _ => {}
        }
    }
    steps
}

pub struct PandaDeckEframeApp {
    rt: PandaDeckRuntime,
    textures: HardwareTextures,
    selected: SelectedSlot,
    live_trigger_on_click: bool,
    copied_key_json: Option<String>,
    open_context_key: Option<usize>,
    search_query: String,
    cat_filter: Option<ActionCategory>,
    bottom_tab: usize,
    show_diagnostics_modal: bool,
    show_settings_modal: bool,
    force_profile_popup: bool,
    file_picker: FilePickerModalState,
    script_steps: VecDeque<UiScriptStep>,
    script_wait_frames: u32,
    pending_marker: Option<PathBuf>,
}

impl PandaDeckEframeApp {
    pub fn new(mode: HardwareConnectionMode, script: VecDeque<UiScriptStep>) -> Self {
        let rt = PandaDeckRuntime::initialize(mode);
        Self {
            rt,
            textures: HardwareTextures::default(),
            selected: SelectedSlot::Key(0),
            live_trigger_on_click: false,
            copied_key_json: None,
            open_context_key: None,
            search_query: String::new(),
            cat_filter: None,
            bottom_tab: 0,
            show_diagnostics_modal: false,
            show_settings_modal: false,
            force_profile_popup: false,
            file_picker: FilePickerModalState::default(),
            script_steps: script,
            script_wait_frames: 0,
            pending_marker: None,
        }
    }

    fn process_ui_script(&mut self, ctx: &egui::Context) {
        if let Some(marker) = self.pending_marker.take() {
            let _ = fs::write(marker, "ready\n");
        }
        if self.script_wait_frames > 0 {
            self.script_wait_frames -= 1;
            return;
        }
        while let Some(step) = self.script_steps.pop_front() {
            match step {
                UiScriptStep::WaitFrames(n) => {
                    self.script_wait_frames = n;
                    return;
                }
                UiScriptStep::Theme(dark) => {
                    self.rt.config.theme_dark = dark;
                }
                UiScriptStep::Page(idx) => {
                    if let Some(p) = self.rt.config.active_profile().cloned() {
                        self.rt.navigator.select_page(&p, idx);
                        self.rt.push_hardware_render();
                    }
                }
                UiScriptStep::SelectKey(idx) => {
                    self.selected = SelectedSlot::Key(idx.min(7));
                }
                UiScriptStep::SelectDial(idx) => {
                    self.selected = SelectedSlot::Dial(idx.min(3));
                }
                UiScriptStep::DialRotate(dial, ticks) => {
                    self.textures.dial_angles[dial.min(3) as usize] += ticks as f32 * 0.4;
                    self.rt.inject_virtual_or_sim_event(HardwareEvent::DialRotate { dial, ticks });
                }
                UiScriptStep::SwipeLeft => {
                    self.rt.inject_virtual_or_sim_event(HardwareEvent::TouchSwipe {
                        x0: 680,
                        y0: 50,
                        x1: 120,
                        y1: 50,
                    });
                }
                UiScriptStep::SwipeRight => {
                    self.rt.inject_virtual_or_sim_event(HardwareEvent::TouchSwipe {
                        x0: 120,
                        y0: 50,
                        x1: 680,
                        y1: 50,
                    });
                }
                UiScriptStep::TriggerKey(idx) => {
                    self.rt.inject_virtual_or_sim_event(HardwareEvent::KeyDown(idx as u8));
                }
                UiScriptStep::OpenDiagnosticsModal(open) => {
                    if open {
                        self.rt.refresh_diagnostics();
                    }
                    self.show_diagnostics_modal = open;
                }
                UiScriptStep::OpenSettingsModal(open) => {
                    self.show_settings_modal = open;
                }
                UiScriptStep::ForceProfilePopup(open) => {
                    self.force_profile_popup = open;
                }
                UiScriptStep::BottomTab(tab) => {
                    self.bottom_tab = tab.min(3);
                }
                UiScriptStep::TouchMarker(path) => {
                    // Write marker after this frame renders
                    self.pending_marker = Some(path);
                    return;
                }
                UiScriptStep::Quit => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
        }
    }
}

impl eframe::App for PandaDeckEframeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_ui_script(ctx);
        self.rt.step_runtime();
        self.textures.sync_from_runtime(ctx, &self.rt);

        let pal = apply_panda_theme(ctx, self.rt.config.theme_dark);

        // Top Bar
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg_panel)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .stroke(egui::Stroke::new(1.0_f32, pal.border)),
            )
            .show(ctx, |ui| {
                self.render_top_toolbar(ui, &pal);
            });

        // Bottom Telemetry Drawer
        egui::TopBottomPanel::bottom("bottom_drawer")
            .resizable(true)
            .default_height(150.0)
            .min_height(96.0)
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg_panel)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .stroke(egui::Stroke::new(1.0_f32, pal.border)),
            )
            .show(ctx, |ui| {
                render_bottom_drawer(ui, &pal, &mut self.rt, &mut self.bottom_tab, &mut self.file_picker);
            });

        // Left Action Library (bounded max width so center hardware chassis is never squeezed)
        egui::SidePanel::left("left_library")
            .resizable(true)
            .default_width(255.0)
            .min_width(225.0)
            .max_width(300.0)
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg_panel)
                    .inner_margin(egui::Margin::same(10))
                    .stroke(egui::Stroke::new(1.0_f32, pal.border)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(280.0);
                render_left_action_library(
                    ui,
                    &pal,
                    &mut self.rt,
                    self.selected,
                    &mut self.search_query,
                    &mut self.cat_filter,
                );
            });

        // Right Slot Property Inspector
        egui::SidePanel::right("right_inspector")
            .resizable(true)
            .default_width(300.0)
            .min_width(265.0)
            .max_width(340.0)
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg_panel)
                    .inner_margin(egui::Margin::same(10))
                    .stroke(egui::Stroke::new(1.0_f32, pal.border)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(320.0);
                render_right_inspector(ui, &pal, &mut self.rt, self.selected, &mut self.file_picker);
            });

        // Center Interactive Stream Deck + Hardware Replica
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg_canvas)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::both().show(ui, |ui| {
                    render_hardware_center_panel(
                        ui,
                        &pal,
                        &mut self.rt,
                        &mut self.textures,
                        &mut self.selected,
                        &mut self.live_trigger_on_click,
                        &mut self.copied_key_json,
                        &mut self.open_context_key,
                    );
                });
            });

        // Optional forced popup overlay for deterministic UI dropdown testing or profile menu
        if self.force_profile_popup {
            render_profile_dropdown_overlay(ctx, &pal, &mut self.rt, &mut self.force_profile_popup);
        }

        // Modals
        if self.show_diagnostics_modal {
            self.render_diagnostics_modal(ctx, &pal);
        }
        if self.show_settings_modal {
            self.render_settings_modal(ctx, &pal);
        }
        if self.file_picker.open {
            self.render_file_picker_modal(ctx, &pal);
        }

        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

impl PandaDeckEframeApp {
    fn render_top_toolbar(&mut self, ui: &mut egui::Ui, pal: &PandaPalette) {
        // Row 1: Brand, Hardware, Profile, Global Controls (never collides with page tabs)
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Panda Deck")
                    .size(16.0)
                    .strong()
                    .color(pal.accent),
            );
            status_pill(
                ui,
                &format!("v{}", env!("CARGO_PKG_VERSION")),
                pal.bg_card,
                pal.text_primary,
            );

            ui.separator();

            // Hardware mode selector
            let mode_lbl = match self.rt.connection_mode {
                HardwareConnectionMode::AutoOrVirtual => {
                    if self.rt.driver.is_virtual() {
                        "Hardware: Auto (Virtual)"
                    } else {
                        "Hardware: USB Live"
                    }
                }
                HardwareConnectionMode::ForceVirtual => "Hardware: Simulator",
                HardwareConnectionMode::PhysicalUsbOnly => "Hardware: Physical USB",
            };
            egui::ComboBox::from_id_salt("hw_mode_combo")
                .width(170.0)
                .selected_text(mode_lbl)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(
                            self.rt.connection_mode == HardwareConnectionMode::AutoOrVirtual,
                            "Auto (USB or Virtual)",
                        )
                        .clicked()
                    {
                        let _ = self.rt.switch_hardware_mode(HardwareConnectionMode::AutoOrVirtual);
                    }
                    if ui
                        .selectable_label(
                            self.rt.connection_mode == HardwareConnectionMode::ForceVirtual,
                            "Virtual Stream Deck + Simulator",
                        )
                        .clicked()
                    {
                        let _ = self.rt.switch_hardware_mode(HardwareConnectionMode::ForceVirtual);
                    }
                    if ui
                        .selectable_label(
                            self.rt.connection_mode == HardwareConnectionMode::PhysicalUsbOnly,
                            "Physical USB Only (0FD9:0084)",
                        )
                        .clicked()
                    {
                        if let Err(e) = self.rt.switch_hardware_mode(HardwareConnectionMode::PhysicalUsbOnly) {
                            self.rt.push_log(e);
                        }
                    }
                });

            // Profile selector
            let active_name = self
                .rt
                .config
                .active_profile()
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "Profile".to_string());
            let mut switch_to = None;
            egui::ComboBox::from_id_salt("profile_combo")
                .width(210.0)
                .selected_text(format!("Profile: {active_name}"))
                .show_ui(ui, |ui| {
                    for p in &self.rt.config.profiles {
                        if ui
                            .selectable_label(p.id == self.rt.config.active_profile_id, &p.name)
                            .clicked()
                        {
                            switch_to = Some(p.id);
                        }
                    }
                });
            if let Some(id) = switch_to {
                self.rt.select_profile(id);
            }

            if ui.button("+ Profile").clicked() {
                let p = Profile::new(format!("Profile {}", self.rt.config.profiles.len() + 1));
                let id = p.id;
                self.rt.config.profiles.push(p);
                self.rt.select_profile(id);
            }
            if ui.button("Import .sdProfile").clicked() {
                self.file_picker.open = true;
                self.file_picker.target = FilePickerTarget::ImportElgatoProfile;
                self.file_picker.filter_ext = None;
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let theme_lbl = if self.rt.config.theme_dark {
                    "☀ Light"
                } else {
                    "🌙 Dark"
                };
                if ui.button(theme_lbl).clicked() {
                    self.rt.config.theme_dark = !self.rt.config.theme_dark;
                    self.rt.save_config_now();
                }
                if ui.button("Hardware & udev").clicked() {
                    self.rt.refresh_diagnostics();
                    self.show_diagnostics_modal = true;
                }
                if ui.button("Integrations").clicked() {
                    self.show_settings_modal = true;
                }
                if let Some(p) = self.rt.config.active_profile_mut() {
                    let mut br = p.brightness as u32;
                    if ui
                        .add(egui::Slider::new(&mut br, 5..=100).show_value(true).suffix("%"))
                        .on_hover_text("Hardware Backlight Brightness")
                        .changed()
                    {
                        let b = br as u8;
                        p.brightness = b;
                        let _ = self.rt.driver.set_brightness(b);
                        self.rt.save_config_now();
                    }
                    ui.label(egui::RichText::new("Brightness:").size(12.0).color(pal.text_muted));
                }
            });
        });

        ui.add_space(4.0);

        // Row 2: Page Switcher Tabs & Live Subsystem Pills
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Pages:").size(12.5).strong().color(pal.text_muted));
            if let Some(profile) = self.rt.config.active_profile().cloned() {
                for (i, pg) in profile.root_pages.iter().enumerate() {
                    let is_curr =
                        self.rt.navigator.folder_stack.is_empty() && self.rt.navigator.active_page_index == i;
                    if ui.selectable_label(is_curr, format!("{}: {}", i + 1, pg.name)).clicked() {
                        self.rt.navigator.select_page(&profile, i);
                        self.rt.push_hardware_render();
                    }
                }
                if ui.small_button("+ Page").clicked() {
                    if let Some(p) = self.rt.config.active_profile_mut() {
                        let next_n = p.root_pages.len() + 1;
                        p.root_pages.push(Page::new(format!("Page {next_n}")));
                        let cloned = p.clone();
                        self.rt.navigator.select_page(&cloned, next_n - 1);
                        self.rt.push_hardware_render();
                        self.rt.save_config_now();
                    }
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pulse_ok = self.rt.pulse_snapshot.connected;
                status_pill(
                    ui,
                    if pulse_ok { "PulseAudio Live" } else { "PulseAudio Offline" },
                    if pulse_ok { pal.ok } else { pal.border },
                    if pulse_ok { egui::Color32::WHITE } else { pal.text_primary },
                );
                let obs_ok = self.rt.navigator.overlay.obs.connected;
                status_pill(
                    ui,
                    if obs_ok { "OBS Connected" } else { "OBS Standby" },
                    if obs_ok { pal.ok } else { pal.bg_card },
                    if obs_ok { egui::Color32::WHITE } else { pal.text_muted },
                );
            });
        });
    }

    fn render_diagnostics_modal(&mut self, ctx: &egui::Context, pal: &PandaPalette) {
        let mut open = self.show_diagnostics_modal;
        egui::Window::new("Hardware, USB Hub & udev Diagnostics")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([720.0, 440.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    render_hardware_diagnostics_contents(ui, pal, &mut self.rt);
                });
            });
        self.show_diagnostics_modal = open;
    }

    fn render_settings_modal(&mut self, ctx: &egui::Context, _pal: &PandaPalette) {
        let mut open = self.show_settings_modal;
        let mut apply = false;
        egui::Window::new("Extensions & Integrations Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_size([460.0, 360.0])
            .show(ctx, |ui| {
                ui.heading("OBS Studio WebSocket v5");
                ui.horizontal(|ui| {
                    ui.label("Host:");
                    ui.text_edit_singleline(&mut self.rt.config.obs_host);
                    ui.label("Port:");
                    ui.add(egui::DragValue::new(&mut self.rt.config.obs_port));
                });
                ui.horizontal(|ui| {
                    ui.label("Password:");
                    ui.add(egui::TextEdit::singleline(&mut self.rt.config.obs_password).password(true));
                });

                ui.separator();
                ui.heading("Spotify / MPRIS2 & Facecam Pro");
                ui.horizontal(|ui| {
                    ui.label("Preferred MPRIS2 Player:");
                    ui.text_edit_singleline(&mut self.rt.config.preferred_mpris_player);
                });
                ui.horizontal(|ui| {
                    ui.label("V4L2 Camera Device:");
                    ui.text_edit_singleline(&mut self.rt.config.camera_device_path);
                });

                ui.separator();
                ui.heading("Twitch Helix API");
                ui.horizontal(|ui| {
                    ui.label("Client ID:");
                    ui.text_edit_singleline(&mut self.rt.config.twitch_client_id);
                });
                ui.horizontal(|ui| {
                    ui.label("OAuth Token:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.rt.config.twitch_oauth_token)
                            .password(true),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Broadcaster ID:");
                    ui.text_edit_singleline(&mut self.rt.config.twitch_broadcaster_id);
                });

                ui.add_space(8.0);
                if ui.button("Apply & Reconnect").clicked() {
                    apply = true;
                }
            });

        if apply {
            self.rt.obs_client.configure(
                self.rt.config.obs_host.clone(),
                self.rt.config.obs_port,
                self.rt.config.obs_password.clone(),
            );
            self.rt
                .mpris
                .set_preferred_player(self.rt.config.preferred_mpris_player.clone());
            self.rt.twitch.set_credentials(TwitchCredentials {
                client_id: self.rt.config.twitch_client_id.clone(),
                oauth_token: self.rt.config.twitch_oauth_token.clone(),
                broadcaster_id: self.rt.config.twitch_broadcaster_id.clone(),
                ..TwitchCredentials::default()
            });
            self.rt.save_config_now();
            self.rt.push_log("Saved & applied integration settings");
            open = false;
        }
        self.show_settings_modal = open;
    }

    fn render_file_picker_modal(&mut self, ctx: &egui::Context, pal: &PandaPalette) {
        let mut open = self.file_picker.open;
        let title = match self.file_picker.target {
            FilePickerTarget::SoundboardSlot(_) => "Select Audio File (WAV/MP3/OGG/FLAC)",
            FilePickerTarget::ImportElgatoProfile => "Select Elgato .sdProfile Folder",
            FilePickerTarget::ExportPandaProfile => "Export Profile JSON",
        };
        let mut chosen: Option<PathBuf> = None;

        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([560.0, 400.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Up").clicked() {
                        if let Some(parent) = self.file_picker.current_dir.parent() {
                            self.file_picker.current_dir = parent.to_path_buf();
                        }
                    }
                    ui.label(
                        egui::RichText::new(self.file_picker.current_dir.display().to_string())
                            .monospace()
                            .size(11.5),
                    );
                });

                if self.file_picker.target == FilePickerTarget::ImportElgatoProfile
                    && self.file_picker.current_dir.join("manifest.json").is_file()
                    && ui.button("Import This .sdProfile Folder").clicked()
                {
                    chosen = Some(self.file_picker.current_dir.clone());
                }

                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Ok(entries) = fs::read_dir(&self.file_picker.current_dir) {
                        let mut list: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                        list.sort();
                        for path in list {
                            let name = path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("")
                                .to_string();
                            if name.starts_with('.') {
                                continue;
                            }
                            if path.is_dir() {
                                ui.horizontal(|ui| {
                                    if ui.button(format!("[DIR] {name}")).clicked() {
                                        self.file_picker.current_dir = path.clone();
                                    }
                                    if self.file_picker.target == FilePickerTarget::ImportElgatoProfile
                                        && name.ends_with(".sdProfile")
                                        && ui.small_button("Import").clicked()
                                    {
                                        chosen = Some(path);
                                    }
                                });
                            } else if self.file_picker.filter_ext.as_deref() == Some("audio") {
                                let lower = name.to_ascii_lowercase();
                                if lower.ends_with(".wav")
                                    || lower.ends_with(".mp3")
                                    || lower.ends_with(".ogg")
                                    || lower.ends_with(".flac")
                                {
                                    if ui.button(format!("[AUDIO] {name}")).clicked() {
                                        chosen = Some(path);
                                    }
                                } else {
                                    ui.label(egui::RichText::new(name).color(pal.text_muted).size(11.5));
                                }
                            }
                        }
                    }
                });
            });

        if let Some(path) = chosen {
            match self.file_picker.target {
                FilePickerTarget::SoundboardSlot(kidx) => {
                    let nav = &mut self.rt.navigator;
                    if let Some(p) = self.rt.config.active_profile_mut() {
                        if let Some(pg) = nav.current_page_mut(p) {
                            if let Some(Some(slot)) = pg.keys.get_mut(kidx) {
                                if let panda_deck_core::ActionKind::SoundboardPlay {
                                    path: ref mut pstr,
                                    ref mut preset,
                                    ..
                                } = slot.action
                                {
                                    *pstr = path.to_string_lossy().to_string();
                                    *preset = None;
                                }
                            }
                        }
                    }
                    self.rt.navigator.mark_dirty();
                    self.rt.save_config_now();
                }
                FilePickerTarget::ImportElgatoProfile => {
                    if let Err(e) = self.rt.import_elgato_profile_dir(&path) {
                        self.rt.push_log(format!("Import failed: {e}"));
                    }
                }
                FilePickerTarget::ExportPandaProfile => {
                    let _ = self.rt.export_active_profile(&path);
                }
            }
            open = false;
        }
        self.file_picker.open = open;
    }
}

fn render_profile_dropdown_overlay(
    ctx: &egui::Context,
    pal: &PandaPalette,
    rt: &mut PandaDeckRuntime,
    open: &mut bool,
) {
    egui::Area::new(egui::Id::new("profile_dropdown_overlay"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(360.0, 44.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .fill(pal.bg_panel)
                .stroke(egui::Stroke::new(1.5_f32, pal.accent))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(240.0);
                    ui.label(egui::RichText::new("Switch / Manage Profiles").strong());
                    ui.separator();
                    let mut chosen = None;
                    for p in &rt.config.profiles {
                        if ui
                            .selectable_label(p.id == rt.config.active_profile_id, &p.name)
                            .clicked()
                        {
                            chosen = Some(p.id);
                        }
                    }
                    if let Some(id) = chosen {
                        rt.select_profile(id);
                        *open = false;
                    }
                    ui.separator();
                    if ui.button("Close Menu").clicked() {
                        *open = false;
                    }
                });
        });
}
