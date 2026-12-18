use std::io::Cursor;
use std::sync::Arc;

use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageBuffer, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::protocol::{
    ProtocolError, KEY_HEIGHT_PX, KEY_WIDTH_PX, STREAM_DECK_PLUS_DIALS, STRIP_HEIGHT_PX,
    STRIP_WIDTH_PX, STRIP_ZONE_WIDTH_PX,
};

pub const FONT_REGULAR_BYTES: &[u8] = include_bytes!("../../../assets/fonts/DejaVuSans.ttf");
const FONT_BOLD_BYTES: &[u8] = include_bytes!("../../../assets/fonts/DejaVuSans-Bold.ttf");

/// Vector icon glyphs rendered cleanly onto the 120x120 keys and 800x100 touch strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum KeyIconKind {
    #[default]
    Generic,
    ObsScene,
    Record,
    Stream,
    Mic,
    Speaker,
    Spotify,
    PlayPause,
    Next,
    Prev,
    Shuffle,
    Repeat,
    Soundboard,
    Twitch,
    Camera,
    Folder,
    Back,
    PageNext,
    PagePrev,
    Hotkey,
    Text,
    Web,
    App,
    Timer,
    Clock,
    Brightness,
    Sleep,
    MultiAction,
    Plugin,
}

/// Visual state specification for one 120x120 Stream Deck + LCD key.
#[derive(Debug, Clone)]
pub struct KeyVisualSpec {
    pub title: String,
    pub badge: Option<String>,
    pub bg_top: [u8; 3],
    pub bg_bottom: [u8; 3],
    pub accent: [u8; 3],
    pub icon: KeyIconKind,
    pub active: bool,
    pub progress: Option<f32>,
    pub custom_icon: Option<Arc<RgbaImage>>,
}

impl Default for KeyVisualSpec {
    fn default() -> Self {
        Self {
            title: String::new(),
            badge: None,
            bg_top: [26, 30, 42],
            bg_bottom: [14, 16, 24],
            accent: [76, 175, 245],
            icon: KeyIconKind::Generic,
            active: false,
            progress: None,
            custom_icon: None,
        }
    }
}

/// Layout variants for one 200x100 zone on the Stream Deck + LCD touch strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DialStripLayout {
    #[default]
    MeterBar,
    DualValue,
    MediaCard,
    CameraParam,
    StackCard,
}

/// Visual specification for a single 200x100 dial zone on the touch strip.
#[derive(Debug, Clone)]
pub struct DialStripCardSpec {
    pub title: String,
    pub value_text: String,
    pub secondary_text: Option<String>,
    pub accent: [u8; 3],
    pub normalized: Option<f32>,
    pub muted: bool,
    pub layout: DialStripLayout,
    pub stack_badge: Option<(usize, usize)>,
    pub icon: KeyIconKind,
}

impl Default for DialStripCardSpec {
    fn default() -> Self {
        Self {
            title: "Empty".to_string(),
            value_text: "--".to_string(),
            secondary_text: None,
            accent: [88, 166, 255],
            normalized: None,
            muted: false,
            layout: DialStripLayout::MeterBar,
            stack_badge: None,
            icon: KeyIconKind::Generic,
        }
    }
}

/// Pure-Rust renderer for Stream Deck + 120x120 keys and 800x100 / 200x100 touch strip windows.
#[derive(Clone)]
pub struct HardwareRenderer {
    font_regular: FontArc,
    font_bold: FontArc,
}

impl Default for HardwareRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl HardwareRenderer {
    pub fn new() -> Self {
        let font_regular =
            FontArc::try_from_slice(FONT_REGULAR_BYTES).expect("embedded DejaVuSans.ttf valid");
        let font_bold =
            FontArc::try_from_slice(FONT_BOLD_BYTES).expect("embedded DejaVuSans-Bold.ttf valid");
        Self {
            font_regular,
            font_bold,
        }
    }

    pub fn render_key_image(&self, spec: &KeyVisualSpec) -> RgbaImage {
        let mut img = RgbaImage::new(KEY_WIDTH_PX, KEY_HEIGHT_PX);

        // Vertical gradient background
        for y in 0..KEY_HEIGHT_PX {
            let t = y as f32 / (KEY_HEIGHT_PX - 1) as f32;
            let r = lerp_u8(spec.bg_top[0], spec.bg_bottom[0], t);
            let g = lerp_u8(spec.bg_top[1], spec.bg_bottom[1], t);
            let b = lerp_u8(spec.bg_top[2], spec.bg_bottom[2], t);
            for x in 0..KEY_WIDTH_PX {
                img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }

        // Subtle outer border / active highlight border
        let border_col = if spec.active {
            Rgba([spec.accent[0], spec.accent[1], spec.accent[2], 240])
        } else {
            Rgba([255, 255, 255, 28])
        };
        let border_thickness = if spec.active { 3 } else { 1 };
        draw_rect_outline(&mut img, 1, 1, KEY_WIDTH_PX - 2, KEY_HEIGHT_PX - 2, border_thickness, border_col);

        // Active glow top pill
        if spec.active {
            fill_rounded_rect(
                &mut img,
                16,
                4,
                KEY_WIDTH_PX - 32,
                5,
                2,
                Rgba([spec.accent[0], spec.accent[1], spec.accent[2], 255]),
            );
        }

        // Custom icon or built-in vector icon
        if let Some(ref custom) = spec.custom_icon {
            let target_sz = if spec.title.is_empty() { 76 } else { 54 };
            let resized = image::imageops::resize(
                custom.as_ref(),
                target_sz,
                target_sz,
                image::imageops::FilterType::Triangle,
            );
            let ox = ((KEY_WIDTH_PX - target_sz) / 2) as i32;
            let oy = if spec.title.is_empty() { 22 } else { 16 };
            blit_rgba(&mut img, &resized, ox, oy);
        } else {
            let cy = if spec.title.is_empty() { 60 } else { 43 };
            draw_vector_icon(
                &mut img,
                spec.icon,
                60,
                cy,
                22,
                Rgba([spec.accent[0], spec.accent[1], spec.accent[2], 255]),
            );
        }

        // Optional status badge at top-right (e.g., LIVE, REC, MUTE)
        if let Some(ref badge) = spec.badge {
            if !badge.is_empty() {
                let badge_text = truncate_chars(badge, 7);
                let bw = (badge_text.chars().count() as u32 * 8 + 12).clamp(30, 86);
                let bx = KEY_WIDTH_PX.saturating_sub(bw + 6);
                fill_rounded_rect(
                    &mut img,
                    bx,
                    7,
                    bw,
                    19,
                    5,
                    Rgba([spec.accent[0], spec.accent[1], spec.accent[2], 230]),
                );
                let text_col = contrasting_fg(spec.accent);
                draw_text_centered(
                    &mut img,
                    &self.font_bold,
                    11.5,
                    &badge_text,
                    bx as f32 + bw as f32 / 2.0,
                    16.5,
                    text_col,
                );
            }
        }

        // Optional bottom progress bar (Soundboard / Timer)
        if let Some(prog) = spec.progress {
            let p = prog.clamp(0.0, 1.0);
            fill_rounded_rect(&mut img, 10, 109, KEY_WIDTH_PX - 20, 6, 3, Rgba([255, 255, 255, 36]));
            let fill_w = ((KEY_WIDTH_PX - 20) as f32 * p).round() as u32;
            if fill_w >= 4 {
                fill_rounded_rect(
                    &mut img,
                    10,
                    109,
                    fill_w,
                    6,
                    3,
                    Rgba([spec.accent[0], spec.accent[1], spec.accent[2], 255]),
                );
            }
        }

        // Multi-line label at bottom
        if !spec.title.is_empty() {
            let lines = wrap_lines(&spec.title, 11, 2);
            let y_base = if lines.len() == 1 { 93.0 } else { 84.0 };
            for (i, line) in lines.iter().enumerate() {
                draw_text_centered(
                    &mut img,
                    &self.font_bold,
                    14.5,
                    line,
                    KEY_WIDTH_PX as f32 / 2.0,
                    y_base + i as f32 * 16.0,
                    Rgba([242, 245, 250, 255]),
                );
            }
        }

        img
    }

    pub fn render_key_jpeg(&self, spec: &KeyVisualSpec, quality: u8) -> Result<Vec<u8>, ProtocolError> {
        let img = self.render_key_image(spec);
        encode_jpeg_rgb(&img, quality)
    }

    /// Renders a single 200x100 zone card for the Stream Deck + LCD touch strip.
    pub fn render_strip_zone_image(
        &self,
        spec: &DialStripCardSpec,
        zone_idx: usize,
        page_info: Option<(usize, usize)>,
    ) -> RgbaImage {
        let mut img = RgbaImage::new(STRIP_ZONE_WIDTH_PX, STRIP_HEIGHT_PX);
        let accent = if spec.muted {
            [185, 72, 82]
        } else {
            spec.accent
        };

        // Subtle dark slate gradient per zone
        for y in 0..STRIP_HEIGHT_PX {
            let t = y as f32 / (STRIP_HEIGHT_PX - 1) as f32;
            let top = [20, 24, 34];
            let bot = [11, 13, 20];
            let r = lerp_u8(top[0], bot[0], t);
            let g = lerp_u8(top[1], bot[1], t);
            let b = lerp_u8(top[2], bot[2], t);
            for x in 0..STRIP_ZONE_WIDTH_PX {
                img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }

        // Top accent bar & right divider
        fill_rounded_rect(
            &mut img,
            10,
            5,
            STRIP_ZONE_WIDTH_PX - 20,
            3,
            1,
            Rgba([accent[0], accent[1], accent[2], 230]),
        );
        if zone_idx < STREAM_DECK_PLUS_DIALS - 1 {
            for y in 12..(STRIP_HEIGHT_PX - 12) {
                img.put_pixel(STRIP_ZONE_WIDTH_PX - 1, y, Rgba([255, 255, 255, 32]));
            }
        }

        // Small icon on top-left
        draw_vector_icon(
            &mut img,
            spec.icon,
            20,
            22,
            8,
            Rgba([accent[0], accent[1], accent[2], 255]),
        );

        // Title next to icon
        let title_trunc = truncate_chars(&spec.title, 13);
        draw_text_left(
            &mut img,
            &self.font_bold,
            14.5,
            &title_trunc,
            40.0,
            15.0,
            Rgba([238, 242, 248, 255]),
        );

        // Optional Dial Stack badge (e.g., 1/3)
        if let Some((cur, total)) = spec.stack_badge {
            if total > 1 {
                let badge = format!("{cur}/{total}");
                fill_rounded_rect(&mut img, 158, 12, 34, 17, 4, Rgba([accent[0], accent[1], accent[2], 55]));
                draw_text_centered(
                    &mut img,
                    &self.font_bold,
                    11.0,
                    &badge,
                    175.0,
                    20.5,
                    Rgba([accent[0], accent[1], accent[2], 255]),
                );
            }
        }

        // Value display
        let val_trunc = truncate_chars(&spec.value_text, 16);
        match spec.layout {
            DialStripLayout::MediaCard | DialStripLayout::DualValue => {
                draw_text_left(
                    &mut img,
                    &self.font_bold,
                    15.5,
                    &val_trunc,
                    14.0,
                    41.0,
                    Rgba([250, 252, 255, 255]),
                );
                if let Some(ref sec) = spec.secondary_text {
                    let sec_trunc = truncate_chars(sec, 20);
                    draw_text_left(
                        &mut img,
                        &self.font_regular,
                        12.0,
                        &sec_trunc,
                        14.0,
                        61.0,
                        Rgba([170, 182, 200, 255]),
                    );
                }
            }
            DialStripLayout::MeterBar | DialStripLayout::CameraParam | DialStripLayout::StackCard => {
                draw_text_left(
                    &mut img,
                    &self.font_bold,
                    20.0,
                    &val_trunc,
                    14.0,
                    42.0,
                    if spec.muted {
                        Rgba([245, 118, 126, 255])
                    } else {
                        Rgba([248, 250, 255, 255])
                    },
                );
                if let Some(ref sec) = spec.secondary_text {
                    let sec_trunc = truncate_chars(sec, 12);
                    draw_text_right(
                        &mut img,
                        &self.font_regular,
                        11.5,
                        &sec_trunc,
                        188.0,
                        48.0,
                        Rgba([170, 182, 200, 255]),
                    );
                }
            }
        }

        // Progress / level meter bar at bottom of zone
        if let Some(norm) = spec.normalized {
            let p = norm.clamp(0.0, 1.0);
            let bar_x = 12;
            let bar_y = 75;
            let bar_w = STRIP_ZONE_WIDTH_PX - 24;
            let bar_h = 10;
            fill_rounded_rect(&mut img, bar_x, bar_y, bar_w, bar_h, 4, Rgba([255, 255, 255, 32]));
            let fill_w = (bar_w as f32 * p).round() as u32;
            if fill_w >= 4 {
                fill_rounded_rect(
                    &mut img,
                    bar_x,
                    bar_y,
                    fill_w,
                    bar_h,
                    4,
                    Rgba([accent[0], accent[1], accent[2], 245]),
                );
            }
        }

        // Optional page indicator dots along the bottom edge of zone 1/2
        if let Some((cur_page, total_pages)) = page_info {
            if total_pages > 1 && zone_idx == 1 {
                // small indicator on right edge
                draw_text_right(
                    &mut img,
                    &self.font_regular,
                    10.0,
                    &format!("P{}/{}", cur_page + 1, total_pages),
                    190.0,
                    89.0,
                    Rgba([150, 160, 176, 200]),
                );
            }
        }

        img
    }

    pub fn render_strip_zone_jpeg(
        &self,
        spec: &DialStripCardSpec,
        zone_idx: usize,
        page_info: Option<(usize, usize)>,
        quality: u8,
    ) -> Result<(u16, Vec<u8>), ProtocolError> {
        let img = self.render_strip_zone_image(spec, zone_idx, page_info);
        let x = (zone_idx.min(STREAM_DECK_PLUS_DIALS - 1) as u16) * (STRIP_ZONE_WIDTH_PX as u16);
        let jpeg = encode_jpeg_rgb(&img, quality)?;
        Ok((x, jpeg))
    }

    pub fn render_strip_full_image(
        &self,
        zones: &[DialStripCardSpec; STREAM_DECK_PLUS_DIALS],
        page_idx: usize,
        page_count: usize,
    ) -> RgbaImage {
        let mut full = RgbaImage::new(STRIP_WIDTH_PX, STRIP_HEIGHT_PX);
        for (idx, zone_spec) in zones.iter().enumerate() {
            let zone_img = self.render_strip_zone_image(zone_spec, idx, None);
            blit_rgba(&mut full, &zone_img, (idx as u32 * STRIP_ZONE_WIDTH_PX) as i32, 0);
        }

        // Render centered page dots along bottom margin (y = 92)
        if page_count > 1 {
            let spacing = 14i32;
            let total_w = (page_count as i32 - 1) * spacing;
            let start_x = (STRIP_WIDTH_PX as i32 / 2) - total_w / 2;
            for p in 0..page_count {
                let cx = start_x + p as i32 * spacing;
                let (r, col) = if p == page_idx {
                    (4, Rgba([245, 248, 255, 245]))
                } else {
                    (2, Rgba([160, 172, 192, 130]))
                };
                fill_circle(&mut full, cx, 93, r, col);
            }
        }
        full
    }

    pub fn render_strip_full_jpeg(
        &self,
        zones: &[DialStripCardSpec; STREAM_DECK_PLUS_DIALS],
        page_idx: usize,
        page_count: usize,
        quality: u8,
    ) -> Result<Vec<u8>, ProtocolError> {
        let img = self.render_strip_full_image(zones, page_idx, page_count);
        encode_jpeg_rgb(&img, quality)
    }
}

pub fn encode_jpeg_rgb(img: &RgbaImage, quality: u8) -> Result<Vec<u8>, ProtocolError> {
    let rgb = DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut out = Cursor::new(Vec::new());
    let mut enc = JpegEncoder::new_with_quality(&mut out, quality.clamp(30, 98));
    enc.encode_image(&rgb)
        .map_err(|e| ProtocolError::ImageEncode(e.to_string()))?;
    Ok(out.into_inner())
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let v = a as f32 + (b as f32 - a as f32) * t;
    v.round().clamp(0.0, 255.0) as u8
}

fn contrasting_fg(rgb: [u8; 3]) -> Rgba<u8> {
    let luma = 0.299 * rgb[0] as f32 + 0.587 * rgb[1] as f32 + 0.114 * rgb[2] as f32;
    if luma > 145.0 {
        Rgba([14, 16, 22, 255])
    } else {
        Rgba([248, 250, 255, 255])
    }
}

fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, src: Rgba<u8>) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let alpha = src[3] as f32 / 255.0;
    if alpha <= 0.0 {
        return;
    }
    let dst = *img.get_pixel(x as u32, y as u32);
    let inv = 1.0 - alpha;
    let out = Rgba([
        (src[0] as f32 * alpha + dst[0] as f32 * inv).round() as u8,
        (src[1] as f32 * alpha + dst[1] as f32 * inv).round() as u8,
        (src[2] as f32 * alpha + dst[2] as f32 * inv).round() as u8,
        255,
    ]);
    img.put_pixel(x as u32, y as u32, out);
}

fn blit_rgba(dst: &mut RgbaImage, src: &RgbaImage, ox: i32, oy: i32) {
    for y in 0..src.height() {
        for x in 0..src.width() {
            blend_pixel(dst, ox + x as i32, oy + y as i32, *src.get_pixel(x, y));
        }
    }
}

fn draw_rect_outline(
    img: &mut RgbaImage,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    thickness: u32,
    col: Rgba<u8>,
) {
    for t in 0..thickness {
        let x0 = (x + t) as i32;
        let y0 = (y + t) as i32;
        let x1 = (x + w - 1 - t) as i32;
        let y1 = (y + h - 1 - t) as i32;
        for px in x0..=x1 {
            blend_pixel(img, px, y0, col);
            blend_pixel(img, px, y1, col);
        }
        for py in y0..=y1 {
            blend_pixel(img, x0, py, col);
            blend_pixel(img, x1, py, col);
        }
    }
}

fn fill_rounded_rect(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, radius: u32, col: Rgba<u8>) {
    let r = radius.min(w / 2).min(h / 2) as i32;
    for py in 0..h as i32 {
        for px in 0..w as i32 {
            let mut inside = true;
            if px < r && py < r {
                let dx = r - px;
                let dy = r - py;
                inside = dx * dx + dy * dy <= r * r;
            } else if px >= w as i32 - r && py < r {
                let dx = px - (w as i32 - r - 1);
                let dy = r - py;
                inside = dx * dx + dy * dy <= r * r;
            } else if px < r && py >= h as i32 - r {
                let dx = r - px;
                let dy = py - (h as i32 - r - 1);
                inside = dx * dx + dy * dy <= r * r;
            } else if px >= w as i32 - r && py >= h as i32 - r {
                let dx = px - (w as i32 - r - 1);
                let dy = py - (h as i32 - r - 1);
                inside = dx * dx + dy * dy <= r * r;
            }
            if inside {
                blend_pixel(img, x as i32 + px, y as i32 + py, col);
            }
        }
    }
}

fn fill_circle(img: &mut RgbaImage, cx: i32, cy: i32, r: i32, col: Rgba<u8>) {
    let r2 = r * r;
    for dy in -r..=r {
        for dx in -r..=r {
            if dx * dx + dy * dy <= r2 {
                blend_pixel(img, cx + dx, cy + dy, col);
            }
        }
    }
}

fn draw_ring(img: &mut RgbaImage, cx: i32, cy: i32, r_outer: i32, r_inner: i32, col: Rgba<u8>) {
    let ro2 = r_outer * r_outer;
    let ri2 = r_inner * r_inner;
    for dy in -r_outer..=r_outer {
        for dx in -r_outer..=r_outer {
            let d2 = dx * dx + dy * dy;
            if d2 <= ro2 && d2 >= ri2 {
                blend_pixel(img, cx + dx, cy + dy, col);
            }
        }
    }
}

fn draw_line(img: &mut RgbaImage, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, col: Rgba<u8>) {
    let dx = (x1 - x0) as f32;
    let dy = (y1 - y0) as f32;
    let steps = dx.abs().max(dy.abs()).max(1.0) as i32 * 2;
    let rad = (thickness / 2).max(1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let px = (x0 as f32 + dx * t).round() as i32;
        let py = (y0 as f32 + dy * t).round() as i32;
        fill_circle(img, px, py, rad, col);
    }
}

fn draw_triangle(img: &mut RgbaImage, pts: [(i32, i32); 3], col: Rgba<u8>) {
    let [(x0, y0), (x1, y1), (x2, y2)] = pts;
    let min_x = x0.min(x1).min(x2);
    let max_x = x0.max(x1).max(x2);
    let min_y = y0.min(y1).min(y2);
    let max_y = y0.max(y1).max(y2);
    let edge = |ax: i32, ay: i32, bx: i32, by: i32, cx: i32, cy: i32| {
        (cx - ax) * (by - ay) - (cy - ay) * (bx - ax)
    };
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let e0 = edge(x0, y0, x1, y1, x, y);
            let e1 = edge(x1, y1, x2, y2, x, y);
            let e2 = edge(x2, y2, x0, y0, x, y);
            if (e0 >= 0 && e1 >= 0 && e2 >= 0) || (e0 <= 0 && e1 <= 0 && e2 <= 0) {
                blend_pixel(img, x, y, col);
            }
        }
    }
}

fn draw_vector_icon(img: &mut RgbaImage, kind: KeyIconKind, cx: i32, cy: i32, r: i32, col: Rgba<u8>) {
    match kind {
        KeyIconKind::Record => {
            draw_ring(img, cx, cy, r, r - 3, col);
            fill_circle(img, cx, cy, (r * 55) / 100, col);
        }
        KeyIconKind::Stream | KeyIconKind::Twitch => {
            fill_circle(img, cx, cy + 2, (r * 28) / 100, col);
            draw_ring(img, cx, cy + 2, (r * 62) / 100, (r * 46) / 100, col);
            draw_ring(img, cx, cy + 2, r, (r * 84) / 100, col);
        }
        KeyIconKind::ObsScene => {
            let rx = (r * 85) / 100;
            let ry = (r * 62) / 100;
            draw_rect_outline(
                img,
                (cx - rx) as u32,
                (cy - ry) as u32,
                (rx * 2) as u32,
                (ry * 2) as u32,
                3,
                col,
            );
            fill_circle(img, cx, cy, (r * 25) / 100, col);
        }
        KeyIconKind::Mic => {
            let w = (r * 46) / 100;
            let h = (r * 85) / 100;
            fill_rounded_rect(
                img,
                (cx - w / 2) as u32,
                (cy - r + 2) as u32,
                w as u32,
                h as u32,
                (w / 2) as u32,
                col,
            );
            draw_line(img, cx, cy + 2, cx, cy + r - 2, 2, col);
            draw_line(img, cx - w, cy + r - 2, cx + w, cy + r - 2, 2, col);
        }
        KeyIconKind::Speaker => {
            let bw = (r * 4) / 10;
            fill_rounded_rect(img, (cx - r + 2) as u32, (cy - bw) as u32, (bw * 2) as u32, (bw * 2) as u32, 2, col);
            draw_triangle(img, [(cx - bw, cy), (cx + 3, cy - r + 4), (cx + 3, cy + r - 4)], col);
            draw_line(img, cx + 8, cy - 5, cx + 11, cy + 5, 2, col);
        }
        KeyIconKind::Spotify | KeyIconKind::Soundboard => {
            draw_ring(img, cx, cy, r, r - 3, col);
            draw_line(img, cx - r / 2, cy - r / 4, cx + r / 2, cy - r / 6, 3, col);
            draw_line(img, cx - r / 2 + 2, cy + 1, cx + r / 2 - 2, cy + 3, 2, col);
            draw_line(img, cx - r / 3, cy + r / 3, cx + r / 3, cy + r / 3 + 1, 2, col);
        }
        KeyIconKind::PlayPause => {
            draw_triangle(img, [(cx - r / 2 - 2, cy - r / 2), (cx - r / 2 - 2, cy + r / 2), (cx + 2, cy)], col);
            fill_rounded_rect(img, (cx + 5) as u32, (cy - r / 2) as u32, 4, r as u32, 1, col);
            fill_rounded_rect(img, (cx + 12) as u32, (cy - r / 2) as u32, 4, r as u32, 1, col);
        }
        KeyIconKind::Next | KeyIconKind::PageNext => {
            draw_triangle(img, [(cx - r / 2, cy - r / 2), (cx - r / 2, cy + r / 2), (cx + r / 3, cy)], col);
            fill_rounded_rect(img, (cx + r / 3 + 2) as u32, (cy - r / 2) as u32, 4, r as u32, 1, col);
        }
        KeyIconKind::Prev | KeyIconKind::PagePrev | KeyIconKind::Back => {
            draw_triangle(img, [(cx + r / 2, cy - r / 2), (cx + r / 2, cy + r / 2), (cx - r / 3, cy)], col);
            fill_rounded_rect(img, (cx - r / 3 - 6) as u32, (cy - r / 2) as u32, 4, r as u32, 1, col);
        }
        KeyIconKind::Shuffle => {
            draw_line(img, cx - r + 2, cy - r / 2, cx + r - 2, cy + r / 2, 2, col);
            draw_line(img, cx - r + 2, cy + r / 2, cx + r - 2, cy - r / 2, 2, col);
        }
        KeyIconKind::Repeat => {
            draw_ring(img, cx, cy, (r * 80) / 100, (r * 58) / 100, col);
        }
        KeyIconKind::Camera => {
            let w = (r * 16) / 10;
            let h = (r * 12) / 10;
            draw_rect_outline(img, (cx - w / 2) as u32, (cy - h / 2) as u32, w as u32, h as u32, 3, col);
            draw_ring(img, cx, cy, (r * 45) / 100, (r * 25) / 100, col);
        }
        KeyIconKind::Folder => {
            let w = (r * 17) / 10;
            let h = (r * 12) / 10;
            fill_rounded_rect(img, (cx - w / 2) as u32, (cy - h / 2 - 4) as u32, (w / 2) as u32, 8, 2, col);
            fill_rounded_rect(img, (cx - w / 2) as u32, (cy - h / 2) as u32, w as u32, h as u32, 4, col);
        }
        KeyIconKind::Timer | KeyIconKind::Clock => {
            draw_ring(img, cx, cy, r, r - 3, col);
            draw_line(img, cx, cy, cx, cy - (r * 55) / 100, 2, col);
            draw_line(img, cx, cy, cx + (r * 45) / 100, cy + 2, 2, col);
        }
        KeyIconKind::Hotkey | KeyIconKind::Text | KeyIconKind::App => {
            let s = (r * 15) / 10;
            draw_rect_outline(img, (cx - s / 2) as u32, (cy - s / 2) as u32, s as u32, s as u32, 3, col);
            fill_rounded_rect(img, (cx - s / 4) as u32, (cy - 2) as u32, (s / 2) as u32, 4, 1, col);
        }
        KeyIconKind::Web => {
            draw_ring(img, cx, cy, r, r - 3, col);
            draw_line(img, cx - r + 2, cy, cx + r - 2, cy, 2, col);
            draw_line(img, cx, cy - r + 2, cx, cy + r - 2, 2, col);
        }
        KeyIconKind::Brightness => {
            fill_circle(img, cx, cy, (r * 45) / 100, col);
            for ang in 0..8 {
                let a = ang as f32 * std::f32::consts::FRAC_PI_4;
                let x0 = cx + (a.cos() * (r as f32 * 0.65)).round() as i32;
                let y0 = cy + (a.sin() * (r as f32 * 0.65)).round() as i32;
                let x1 = cx + (a.cos() * (r as f32 * 0.95)).round() as i32;
                let y1 = cy + (a.sin() * (r as f32 * 0.95)).round() as i32;
                draw_line(img, x0, y0, x1, y1, 2, col);
            }
        }
        KeyIconKind::Sleep => {
            fill_circle(img, cx, cy, (r * 75) / 100, col);
            fill_circle(img, cx + r / 3, cy - r / 4, (r * 62) / 100, Rgba([18, 22, 32, 255]));
        }
        KeyIconKind::MultiAction => {
            fill_rounded_rect(img, (cx - r + 2) as u32, (cy - r + 2) as u32, (r - 2) as u32, (r - 2) as u32, 3, col);
            fill_rounded_rect(img, (cx + 2) as u32, (cy - r + 2) as u32, (r - 2) as u32, (r - 2) as u32, 3, col);
            fill_rounded_rect(img, (cx - r + 2) as u32, (cy + 2) as u32, (r - 2) as u32, (r - 2) as u32, 3, col);
            fill_rounded_rect(img, (cx + 2) as u32, (cy + 2) as u32, (r - 2) as u32, (r - 2) as u32, 3, col);
        }
        KeyIconKind::Plugin | KeyIconKind::Generic => {
            let d = (r * 75) / 100;
            draw_line(img, cx, cy - d, cx + d, cy, 3, col);
            draw_line(img, cx + d, cy, cx, cy + d, 3, col);
            draw_line(img, cx, cy + d, cx - d, cy, 3, col);
            draw_line(img, cx - d, cy, cx, cy - d, 3, col);
            fill_circle(img, cx, cy, (r * 28) / 100, col);
        }
    }
}

fn measure_text_width(font: &FontArc, px_size: f32, text: &str) -> f32 {
    let scaled = font.as_scaled(PxScale::from(px_size));
    text.chars()
        .map(|c| scaled.h_advance(scaled.glyph_id(c)))
        .sum()
}

fn draw_text_centered(
    img: &mut RgbaImage,
    font: &FontArc,
    px_size: f32,
    text: &str,
    center_x: f32,
    center_y: f32,
    col: Rgba<u8>,
) {
    let w = measure_text_width(font, px_size, text);
    draw_text_left(img, font, px_size, text, center_x - w / 2.0, center_y - px_size * 0.45, col);
}

fn draw_text_right(
    img: &mut RgbaImage,
    font: &FontArc,
    px_size: f32,
    text: &str,
    right_x: f32,
    top_y: f32,
    col: Rgba<u8>,
) {
    let w = measure_text_width(font, px_size, text);
    draw_text_left(img, font, px_size, text, right_x - w, top_y, col);
}

fn draw_text_left(
    img: &mut RgbaImage,
    font: &FontArc,
    px_size: f32,
    text: &str,
    start_x: f32,
    top_y: f32,
    col: Rgba<u8>,
) {
    let scaled = font.as_scaled(PxScale::from(px_size));
    let mut cursor_x = start_x;
    let baseline_y = top_y + scaled.ascent();

    for ch in text.chars() {
        let glyph_id = scaled.glyph_id(ch);
        let glyph = glyph_id.with_scale_and_position(
            PxScale::from(px_size),
            ab_glyph::point(cursor_x, baseline_y),
        );
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                if coverage <= 0.02 {
                    return;
                }
                let px = bounds.min.x.floor() as i32 + gx as i32;
                let py = bounds.min.y.floor() as i32 + gy as i32;
                let a = ((col[3] as f32) * coverage).round().clamp(0.0, 255.0) as u8;
                blend_pixel(img, px, py, Rgba([col[0], col[1], col[2], a]));
            });
        }
        cursor_x += scaled.h_advance(glyph_id);
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if idx >= max_chars {
            break;
        }
        out.push(ch);
    }
    out
}

fn wrap_lines(s: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for word in s.split_whitespace() {
        if lines.is_empty() {
            lines.push(truncate_chars(word, max_chars));
        } else {
            let last = lines.last_mut().unwrap();
            if last.chars().count() + 1 + word.chars().count() <= max_chars {
                last.push(' ');
                last.push_str(word);
            } else if lines.len() < max_lines {
                lines.push(truncate_chars(word, max_chars));
            } else {
                break;
            }
        }
    }
    if lines.is_empty() {
        lines.push(truncate_chars(s, max_chars));
    }
    lines
}

/// Ensures an `ImageBuffer` can also be produced cleanly from raw RGB bytes if needed.
pub fn rgba_from_dynamic(img: DynamicImage) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    img.to_rgba8()
}
