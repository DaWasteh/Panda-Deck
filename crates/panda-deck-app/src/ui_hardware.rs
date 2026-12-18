use egui::{
    Align2, Color32, ColorImage, CornerRadius, FontId, Margin, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2,
};
use image::RgbaImage;
use panda_deck_hid::{
    HardwareEvent, STREAM_DECK_PLUS_DIALS, STREAM_DECK_PLUS_KEYS, STRIP_HEIGHT_PX, STRIP_WIDTH_PX,
};

use crate::runtime::PandaDeckRuntime;
use crate::theme::{status_pill, PandaPalette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedSlot {
    Key(usize),
    Dial(usize),
}

pub struct HardwareTextures {
    pub keys: [Option<TextureHandle>; STREAM_DECK_PLUS_KEYS],
    pub strip: Option<TextureHandle>,
    pub dial_angles: [f32; STREAM_DECK_PLUS_DIALS],
}

impl Default for HardwareTextures {
    fn default() -> Self {
        Self {
            keys: std::array::from_fn(|_| None),
            strip: None,
            dial_angles: [0.0; STREAM_DECK_PLUS_DIALS],
        }
    }
}

impl HardwareTextures {
    pub fn sync_from_runtime(&mut self, ctx: &egui::Context, rt: &PandaDeckRuntime) {
        for (idx, slot_tex) in self.keys.iter_mut().enumerate().take(STREAM_DECK_PLUS_KEYS) {
            let rgba = rt.hardware_key_rgba(idx);
            let ci = rgba_to_color_image(&rgba);
            match slot_tex {
                Some(handle) => handle.set(ci, TextureOptions::LINEAR),
                None => {
                    *slot_tex =
                        Some(ctx.load_texture(format!("hw_key_{idx}"), ci, TextureOptions::LINEAR));
                }
            }
        }
        let strip_rgba = rt.hardware_strip_rgba();
        let strip_ci = rgba_to_color_image(&strip_rgba);
        match &mut self.strip {
            Some(handle) => handle.set(strip_ci, TextureOptions::LINEAR),
            None => {
                self.strip = Some(ctx.load_texture("hw_strip", strip_ci, TextureOptions::LINEAR));
            }
        }
    }
}

fn rgba_to_color_image(rgba: &RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_hardware_center_panel(
    ui: &mut egui::Ui,
    pal: &PandaPalette,
    rt: &mut PandaDeckRuntime,
    textures: &mut HardwareTextures,
    selected: &mut SelectedSlot,
    live_trigger_on_click: &mut bool,
    copied_key_json: &mut Option<String>,
    open_context_key: &mut Option<usize>,
) {
    ui.vertical_centered(|ui| {
        let profile = rt.config.active_profile().cloned();
        let Some(profile) = profile else {
            ui.label("No profile loaded.");
            return;
        };

        // Hardware chassis frame
        egui::Frame::NONE
            .fill(pal.bg_chassis)
            .stroke(Stroke::new(1.5_f32, pal.border))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.set_min_width(590.0);
                ui.set_max_width(640.0);

                // Top status strip inside chassis
                ui.horizontal(|ui| {
                    let breadcrumb = rt.navigator.breadcrumb(&profile);
                    let bc_fg = if pal.dark {
                        pal.text_primary
                    } else {
                        Color32::from_rgb(20, 26, 38)
                    };
                    ui.label(
                        egui::RichText::new(breadcrumb)
                            .strong()
                            .size(13.5)
                            .color(bc_fg),
                    );
                    if !rt.navigator.folder_stack.is_empty() && ui.button("◀ Parent Folder").clicked() {
                        rt.inject_virtual_or_sim_event(HardwareEvent::KeyDown(0));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let hw_badge = if rt.driver.is_virtual() {
                            ("SIMULATOR 0FD9:0084", pal.accent, pal.accent_fg)
                        } else {
                            ("USB LIVE 0FD9:0084", pal.ok, Color32::WHITE)
                        };
                        status_pill(ui, hw_badge.0, hw_badge.1, hw_badge.2);
                        ui.checkbox(live_trigger_on_click, "Trigger on Click");
                    });
                });

                ui.add_space(10.0);

                // 2x4 LCD Key Matrix
                let key_size = Vec2::splat(94.0);
                let mut key_action_to_run: Option<HardwareEvent> = None;

                for row in 0..2 {
                    ui.horizontal(|ui| {
                        let avail = ui.available_width();
                        let row_w = 4.0 * key_size.x + 3.0 * 16.0;
                        let pad = ((avail - row_w) * 0.5).max(0.0);
                        ui.add_space(pad);

                        for col in 0..4 {
                            let idx = row * 4 + col;
                            let is_sel = *selected == SelectedSlot::Key(idx);
                            let (rect, resp) = ui.allocate_exact_size(key_size, Sense::click());

                            // Paint bezel
                            let border_col = if is_sel {
                                pal.accent
                            } else if resp.hovered() {
                                pal.text_muted
                            } else {
                                Color32::from_rgb(48, 56, 74)
                            };
                            ui.painter().rect(
                                rect.expand(2.5),
                                CornerRadius::same(12),
                                Color32::from_rgb(10, 12, 18),
                                Stroke::new(if is_sel { 2.5_f32 } else { 1.2_f32 }, border_col),
                                egui::StrokeKind::Outside,
                            );

                            if let Some(ref tex) = textures.keys[idx] {
                                ui.painter().image(
                                    tex.id(),
                                    rect,
                                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            }

                            if resp.clicked() {
                                *selected = SelectedSlot::Key(idx);
                                if *live_trigger_on_click {
                                    key_action_to_run = Some(HardwareEvent::KeyDown(idx as u8));
                                }
                            } else if resp.double_clicked() {
                                *selected = SelectedSlot::Key(idx);
                                key_action_to_run = Some(HardwareEvent::KeyDown(idx as u8));
                            }

                            if resp.secondary_clicked() {
                                *selected = SelectedSlot::Key(idx);
                                *open_context_key = Some(idx);
                            }

                            resp.context_menu(|ui| {
                                render_key_context_menu(
                                    ui,
                                    idx,
                                    rt,
                                    copied_key_json,
                                    &mut key_action_to_run,
                                );
                            });

                            if col < 3 {
                                ui.add_space(16.0);
                            }
                        }
                    });
                    if row == 0 {
                        ui.add_space(12.0);
                    }
                }

                ui.add_space(14.0);

                // Live 800x100 Capacitive Touch Strip + Swipe Buttons
                ui.horizontal(|ui| {
                    let strip_w = 500.0;
                    let strip_h = strip_w * (STRIP_HEIGHT_PX as f32 / STRIP_WIDTH_PX as f32);
                    let total_row_w = strip_w + 68.0;
                    let pad = ((ui.available_width() - total_row_w) * 0.5).max(0.0);
                    ui.add_space(pad);

                    if ui
                        .add_sized([28.0, strip_h], egui::Button::new("◀"))
                        .on_hover_text("Swipe Strip Right (Previous Page)")
                        .clicked()
                    {
                        key_action_to_run = Some(HardwareEvent::TouchSwipe {
                            x0: 120,
                            y0: 50,
                            x1: 680,
                            y1: 50,
                        });
                    }

                    let (strip_rect, strip_resp) =
                        ui.allocate_exact_size(Vec2::new(strip_w, strip_h), Sense::click_and_drag());
                    ui.painter().rect(
                        strip_rect.expand(2.0),
                        CornerRadius::same(8),
                        Color32::from_rgb(8, 10, 16),
                        Stroke::new(1.5_f32, pal.border),
                        egui::StrokeKind::Outside,
                    );
                    if let Some(ref tex) = textures.strip {
                        ui.painter().image(
                            tex.id(),
                            strip_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }

                    // Highlight active dial zone outline on touch strip
                    if let SelectedSlot::Dial(d) = *selected {
                        let zw = strip_rect.width() / 4.0;
                        let zrect = egui::Rect::from_min_size(
                            egui::pos2(strip_rect.left() + d as f32 * zw, strip_rect.top()),
                            Vec2::new(zw, strip_rect.height()),
                        );
                        ui.painter().rect_stroke(
                            zrect,
                            CornerRadius::same(4),
                            Stroke::new(2.0_f32, pal.accent),
                            egui::StrokeKind::Inside,
                        );
                    }

                    if strip_resp.clicked() {
                        if let Some(pos) = strip_resp.interact_pointer_pos() {
                            let rel_x = ((pos.x - strip_rect.left()) / strip_rect.width())
                                .clamp(0.0, 0.999);
                            let x_hw = (rel_x * STRIP_WIDTH_PX as f32) as u16;
                            let zone = ((x_hw / 200) as usize).min(3);
                            *selected = SelectedSlot::Dial(zone);
                            key_action_to_run = Some(HardwareEvent::TouchTap {
                                x: x_hw,
                                y: 50,
                                zone: zone as u8,
                            });
                        }
                    } else if strip_resp.secondary_clicked() {
                        if let Some(pos) = strip_resp.interact_pointer_pos() {
                            let rel_x = ((pos.x - strip_rect.left()) / strip_rect.width())
                                .clamp(0.0, 0.999);
                            let x_hw = (rel_x * STRIP_WIDTH_PX as f32) as u16;
                            let zone = ((x_hw / 200) as usize).min(3);
                            *selected = SelectedSlot::Dial(zone);
                            key_action_to_run = Some(HardwareEvent::TouchLongPress {
                                x: x_hw,
                                y: 50,
                                zone: zone as u8,
                            });
                        }
                    } else if strip_resp.drag_stopped() {
                        let delta_x = strip_resp.drag_delta().x;
                        if delta_x.abs() > 16.0 {
                            let (x0, x1) = if delta_x < 0.0 { (680, 120) } else { (120, 680) };
                            key_action_to_run = Some(HardwareEvent::TouchSwipe {
                                x0,
                                y0: 50,
                                x1,
                                y1: 50,
                            });
                        }
                    }

                    if ui
                        .add_sized([28.0, strip_h], egui::Button::new("▶"))
                        .on_hover_text("Swipe Strip Left (Next Page)")
                        .clicked()
                    {
                        key_action_to_run = Some(HardwareEvent::TouchSwipe {
                            x0: 680,
                            y0: 50,
                            x1: 120,
                            y1: 50,
                        });
                    }
                });

                ui.add_space(14.0);

                // 4 Rotary Encoder Dials
                let dial_col_w = 118.0;
                let dial_gap = 12.0;
                ui.horizontal(|ui| {
                    let row_w = 4.0 * dial_col_w + 3.0 * dial_gap;
                    let pad = ((ui.available_width() - row_w) * 0.5).max(0.0);
                    ui.add_space(pad);

                    let page_ref = rt.navigator.current_page(&profile);

                    for dial_idx in 0..STREAM_DECK_PLUS_DIALS {
                        let is_sel = *selected == SelectedSlot::Dial(dial_idx);
                        let slot_opt = page_ref.and_then(|p| p.dials[dial_idx].as_ref());
                        let title = slot_opt
                            .and_then(|s| s.active())
                            .map(|b| b.title.as_str())
                            .unwrap_or("Unassigned");
                        let stack_cnt = slot_opt.map(|s| s.items.len()).unwrap_or(0);
                        let stack_idx = slot_opt.map(|s| s.active_index + 1).unwrap_or(0);

                        ui.vertical(|ui| {
                            ui.set_width(dial_col_w);
                            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                                let (knob_rect, knob_resp) =
                                    ui.allocate_exact_size(Vec2::splat(64.0), Sense::click());
                                let center = knob_rect.center();
                                let r = 29.0;
                                let p = ui.painter();

                                p.circle_filled(center, r, Color32::from_rgb(24, 28, 38));
                                p.circle_stroke(
                                    center,
                                    r,
                                    Stroke::new(
                                        if is_sel { 2.8_f32 } else { 1.8_f32 },
                                        if is_sel { pal.accent } else { pal.dial_ring },
                                    ),
                                );
                                p.circle_filled(center, r - 7.0, Color32::from_rgb(38, 44, 58));

                                // Rotation tick dot
                                let ang = textures.dial_angles[dial_idx] - std::f32::consts::FRAC_PI_2;
                                let dot_pos = egui::pos2(
                                    center.x + ang.cos() * (r - 13.0),
                                    center.y + ang.sin() * (r - 13.0),
                                );
                                p.circle_filled(dot_pos, 3.8, pal.accent);

                                // Dial number inside center
                                p.text(
                                    center,
                                    Align2::CENTER_CENTER,
                                    format!("D{}", dial_idx + 1),
                                    FontId::proportional(11.5),
                                    Color32::from_rgb(220, 228, 242),
                                );

                                if knob_resp.clicked() {
                                    *selected = SelectedSlot::Dial(dial_idx);
                                    if *live_trigger_on_click {
                                        key_action_to_run = Some(HardwareEvent::DialDown(dial_idx as u8));
                                    }
                                }
                                if knob_resp.hovered() {
                                    let scroll_y = ui.input(|i| i.raw_scroll_delta.y);
                                    if scroll_y.abs() > 1.0 {
                                        let ticks = if scroll_y > 0.0 { 1 } else { -1 };
                                        textures.dial_angles[dial_idx] += ticks as f32 * 0.35;
                                        key_action_to_run = Some(HardwareEvent::DialRotate {
                                            dial: dial_idx as u8,
                                            ticks,
                                        });
                                    }
                                }

                                ui.label(
                                    egui::RichText::new(title)
                                        .size(12.0)
                                        .strong()
                                        .color(if pal.dark {
                                            pal.text_primary
                                        } else {
                                            Color32::from_rgb(24, 30, 44)
                                        }),
                                );

                                ui.horizontal(|ui| {
                                    if ui.small_button("⟲").on_hover_text("Rotate CCW (-1)").clicked() {
                                        *selected = SelectedSlot::Dial(dial_idx);
                                        textures.dial_angles[dial_idx] -= 0.4;
                                        key_action_to_run = Some(HardwareEvent::DialRotate {
                                            dial: dial_idx as u8,
                                            ticks: -1,
                                        });
                                    }
                                    if ui.small_button("Push").on_hover_text("Press Encoder").clicked() {
                                        *selected = SelectedSlot::Dial(dial_idx);
                                        key_action_to_run = Some(HardwareEvent::DialDown(dial_idx as u8));
                                    }
                                    if ui.small_button("⟳").on_hover_text("Rotate CW (+1)").clicked() {
                                        *selected = SelectedSlot::Dial(dial_idx);
                                        textures.dial_angles[dial_idx] += 0.4;
                                        key_action_to_run = Some(HardwareEvent::DialRotate {
                                            dial: dial_idx as u8,
                                            ticks: 1,
                                        });
                                    }
                                });

                                if stack_cnt > 1 {
                                    ui.label(
                                        egui::RichText::new(format!("Stack {stack_idx}/{stack_cnt}"))
                                            .size(10.5)
                                            .color(pal.accent),
                                    );
                                }
                            });
                        });
                        if dial_idx < 3 {
                            ui.add_space(dial_gap);
                        }
                    }
                });

                if let Some(ev) = key_action_to_run {
                    rt.inject_virtual_or_sim_event(ev);
                }
            });
    });
}

fn render_key_context_menu(
    ui: &mut egui::Ui,
    key_idx: usize,
    rt: &mut PandaDeckRuntime,
    copied_key_json: &mut Option<String>,
    pending_ev: &mut Option<HardwareEvent>,
) {
    if ui.button("Trigger Key Action").clicked() {
        *pending_ev = Some(HardwareEvent::KeyDown(key_idx as u8));
        ui.close_menu();
    }
    if ui.button("Copy Slot").clicked() {
        if let Some(p) = rt.config.active_profile() {
            if let Some(Some(slot)) = rt.navigator.current_page(p).and_then(|pg| pg.keys.get(key_idx)) {
                if let Ok(json) = serde_json::to_string(slot) {
                    *copied_key_json = Some(json);
                }
            }
        }
        ui.close_menu();
    }
    if let Some(ref json) = copied_key_json {
        if ui.button("Paste Slot").clicked() {
            if let Ok(mut pasted) = serde_json::from_str::<panda_deck_core::KeySlot>(json) {
                pasted.id = uuid::Uuid::new_v4();
                let nav = &mut rt.navigator;
                if let Some(p) = rt.config.active_profile_mut() {
                    if let Some(pg) = nav.current_page_mut(p) {
                        pg.keys[key_idx] = Some(pasted);
                    }
                }
                rt.navigator.mark_dirty();
                rt.save_config_now();
            }
            ui.close_menu();
        }
    }
    if ui.button("Clear Slot").clicked() {
        let nav = &mut rt.navigator;
        if let Some(p) = rt.config.active_profile_mut() {
            if let Some(pg) = nav.current_page_mut(p) {
                pg.keys[key_idx] = None;
            }
        }
        rt.navigator.mark_dirty();
        rt.save_config_now();
        ui.close_menu();
    }
}
