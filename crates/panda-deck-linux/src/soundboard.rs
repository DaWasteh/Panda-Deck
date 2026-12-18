use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use libpulse_binding::sample::{Format, Spec};
use libpulse_binding::stream::Direction;
use libpulse_simple_binding::Simple;
use panda_deck_core::SoundboardMode;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use uuid::Uuid;

const SAMPLE_RATE: u32 = 44_100;
const CHANNELS: u8 = 2;

#[derive(Clone)]
struct ActiveClip {
    cancel: Arc<AtomicBool>,
    progress_milli: Arc<AtomicU32>,
}

/// Multi-channel Linux Soundboard backed by `symphonia` decoding + `libpulse-simple` playback.
#[derive(Clone)]
pub struct SoundboardEngine {
    active: Arc<Mutex<HashMap<Uuid, Vec<ActiveClip>>>>,
}

impl Default for SoundboardEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SoundboardEngine {
    pub fn new() -> Self {
        Self {
            active: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn trigger(
        &self,
        slot_id: Uuid,
        path: &str,
        preset: Option<&str>,
        volume_pct: u8,
        mode: SoundboardMode,
    ) -> Result<(), String> {
        // Check toggle stop first
        if matches!(mode, SoundboardMode::Toggle | SoundboardMode::Loop) {
            if let Ok(mut map) = self.active.lock() {
                if let Some(clips) = map.get_mut(&slot_id) {
                    let any_alive = clips.iter().any(|c| !c.cancel.load(Ordering::Relaxed));
                    if any_alive {
                        for c in clips.drain(..) {
                            c.cancel.store(true, Ordering::Relaxed);
                        }
                        return Ok(());
                    }
                }
            }
        }

        let samples = load_or_synth_stereo_f32(path, preset)?;
        if samples.is_empty() {
            return Err("decoded soundboard sample buffer is empty".to_string());
        }

        let gain = (volume_pct as f32 / 100.0).clamp(0.0, 2.0);
        let cancel = Arc::new(AtomicBool::new(false));
        let progress_milli = Arc::new(AtomicU32::new(0));
        let clip = ActiveClip {
            cancel: Arc::clone(&cancel),
            progress_milli: Arc::clone(&progress_milli),
        };

        if let Ok(mut map) = self.active.lock() {
            map.entry(slot_id).or_default().push(clip.clone());
        }

        let active_map = Arc::clone(&self.active);
        let loop_playback = mode == SoundboardMode::Loop;

        thread::spawn(move || {
            let spec = Spec {
                format: Format::FLOAT32NE,
                channels: CHANNELS,
                rate: SAMPLE_RATE,
            };
            let pulse = Simple::new(
                None,
                "Panda Deck Soundboard",
                Direction::Playback,
                None,
                "Soundboard",
                &spec,
                None,
                None,
            )
            .ok();

            let chunk_floats = (SAMPLE_RATE as usize / 40) * CHANNELS as usize; // 25ms slices
            let total_chunks = samples.chunks(chunk_floats).len().max(1);

            loop {
                for (chunk_idx, chunk) in samples.chunks(chunk_floats).enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let mut scaled_bytes = Vec::with_capacity(chunk.len() * 4);
                    for &s in chunk {
                        let clamped = (s * gain).clamp(-1.0, 1.0);
                        scaled_bytes.extend_from_slice(&clamped.to_ne_bytes());
                    }
                    if let Some(ref simple) = pulse {
                        if simple.write(&scaled_bytes).is_err() {
                            thread::sleep(Duration::from_millis(25));
                        }
                    } else {
                        thread::sleep(Duration::from_millis(25));
                    }
                    let prog = (((chunk_idx + 1) as f32 / total_chunks as f32) * 1000.0)
                        .round()
                        .clamp(0.0, 1000.0) as u32;
                    progress_milli.store(prog, Ordering::Relaxed);
                }

                if !loop_playback || cancel.load(Ordering::Relaxed) {
                    break;
                }
            }

            if let Some(ref simple) = pulse {
                if !cancel.load(Ordering::Relaxed) {
                    let _ = simple.drain();
                }
            }
            cancel.store(true, Ordering::Relaxed);
            if let Ok(mut map) = active_map.lock() {
                if let Some(list) = map.get_mut(&slot_id) {
                    list.retain(|c| !Arc::ptr_eq(&c.cancel, &cancel));
                    if list.is_empty() {
                        map.remove(&slot_id);
                    }
                }
            }
        });

        Ok(())
    }

    pub fn stop_all(&self) {
        if let Ok(map) = self.active.lock() {
            for list in map.values() {
                for c in list {
                    c.cancel.store(true, Ordering::Relaxed);
                }
            }
        }
        // Wait briefly for libpulse-simple playback threads to exit cleanly before teardown
        for _ in 0..40 {
            if self.active_count() == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn active_progress_map(&self) -> HashMap<Uuid, f32> {
        let mut out = HashMap::new();
        if let Ok(map) = self.active.lock() {
            for (&id, list) in map.iter() {
                if let Some(last) = list.last() {
                    if !last.cancel.load(Ordering::Relaxed) {
                        let p = last.progress_milli.load(Ordering::Relaxed) as f32 / 1000.0;
                        out.insert(id, p.clamp(0.0, 1.0));
                    }
                }
            }
        }
        out
    }

    pub fn active_count(&self) -> usize {
        self.active
            .lock()
            .map(|m| m.values().map(|v| v.len()).sum())
            .unwrap_or(0)
    }
}

fn load_or_synth_stereo_f32(path: &str, preset: Option<&str>) -> Result<Vec<f32>, String> {
    let trimmed = path.trim();
    if !trimmed.is_empty() && Path::new(trimmed).is_file() {
        return decode_audio_file_stereo_44k(Path::new(trimmed));
    }
    let preset_name = preset.unwrap_or("chime");
    Ok(synthesize_preset(preset_name))
}

/// Decodes WAV/MP3/OGG/FLAC using `symphonia` into stereo 44.1 kHz `f32` interleaved PCM.
pub fn decode_audio_file_stereo_44k(path: &Path) -> Result<Vec<f32>, String> {
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("probe {}: {e}", path.display()))?;

    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| "no audio track found".to_string())?;
    let track_id = track.id;
    let codec_params = track.codec_params.clone();
    let src_rate = codec_params.sample_rate.unwrap_or(SAMPLE_RATE);
    let src_channels = codec_params.channels.map(|c| c.count()).unwrap_or(2);

    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &DecoderOptions::default())
        .map_err(|e| format!("decoder init failed: {e}"))?;

    let mut stereo_raw: Vec<f32> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(symphonia::core::errors::Error::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(_) => break,
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(_) => continue,
        };
        let spec = *decoded.spec();
        let ch_count = spec.channels.count().max(1);
        let mut sbuf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        sbuf.copy_interleaved_ref(decoded);
        let samples = sbuf.samples();
        for frame in samples.chunks(ch_count) {
            let l = frame[0];
            let r = if ch_count > 1 { frame[1] } else { frame[0] };
            stereo_raw.push(l);
            stereo_raw.push(r);
        }
        let _ = src_channels;
    }

    if src_rate == SAMPLE_RATE || stereo_raw.is_empty() {
        return Ok(stereo_raw);
    }

    // Linear resampling to 44.1 kHz
    let src_frames = stereo_raw.len() / 2;
    let dst_frames = ((src_frames as u64 * SAMPLE_RATE as u64) / src_rate as u64).max(1) as usize;
    let mut out = Vec::with_capacity(dst_frames * 2);
    for i in 0..dst_frames {
        let pos = (i as f64) * (src_rate as f64 / SAMPLE_RATE as f64);
        let idx0 = (pos.floor() as usize).min(src_frames - 1);
        let idx1 = (idx0 + 1).min(src_frames - 1);
        let frac = (pos - idx0 as f64) as f32;
        let l = stereo_raw[idx0 * 2] * (1.0 - frac) + stereo_raw[idx1 * 2] * frac;
        let r = stereo_raw[idx0 * 2 + 1] * (1.0 - frac) + stereo_raw[idx1 * 2 + 1] * frac;
        out.push(l);
        out.push(r);
    }
    Ok(out)
}

/// Built-in crisp procedural Soundboard synth presets when no external file path is provided.
pub fn synthesize_preset(name: &str) -> Vec<f32> {
    let key = name.trim().to_ascii_lowercase();
    match key.as_str() {
        "fanfare" => synth_notes(&[(523.25, 0.12), (659.25, 0.12), (783.99, 0.14), (1046.5, 0.35)], 0.25),
        "airhorn" => synth_chord(&[311.13, 392.00, 466.16], 0.42, 0.28, true),
        "beep" => synth_notes(&[(880.0, 0.14)], 0.22),
        _ => synth_notes(&[(587.33, 0.10), (880.0, 0.22)], 0.22), // "chime"
    }
}

fn synth_notes(notes: &[(f32, f32)], amp: f32) -> Vec<f32> {
    let mut buf = Vec::new();
    for &(freq, dur) in notes {
        let frames = (dur * SAMPLE_RATE as f32) as usize;
        for i in 0..frames {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = (t / 0.015).min(1.0) * ((dur - t) / 0.04).clamp(0.0, 1.0);
            let s = ((2.0 * std::f32::consts::PI * freq * t).sin()
                + 0.3 * (2.0 * std::f32::consts::PI * freq * 2.0 * t).sin())
                * amp
                * env;
            buf.push(s);
            buf.push(s);
        }
    }
    buf
}

fn synth_chord(freqs: &[f32], dur: f32, amp: f32, sawtooth: bool) -> Vec<f32> {
    let frames = (dur * SAMPLE_RATE as f32) as usize;
    let mut buf = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / SAMPLE_RATE as f32;
        let env = (t / 0.01).min(1.0) * ((dur - t) / 0.05).clamp(0.0, 1.0);
        let mut sum = 0.0f32;
        for &f in freqs {
            if sawtooth {
                let phase = (t * f) % 1.0;
                sum += phase * 2.0 - 1.0;
            } else {
                sum += (2.0 * std::f32::consts::PI * f * t).sin();
            }
        }
        let s = (sum / freqs.len().max(1) as f32) * amp * env;
        buf.push(s);
        buf.push(s);
    }
    buf
}
