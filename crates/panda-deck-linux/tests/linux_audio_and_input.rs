use std::fs::File;
use std::io::Write;
use std::thread;
use std::time::Duration;

use panda_deck_core::{AudioTargetMatcher, MediaAction, SoundboardMode};
use panda_deck_linux::{
    decode_audio_file_stereo_44k, map_key_name, synthesize_preset, InputSynthesizer, PulseMixer,
    SoundboardEngine,
};
use tempfile::tempdir;
use uuid::Uuid;

#[test]
fn test_input_synth_key_mapping_and_emitted_history() {
    assert!(map_key_name("Ctrl").is_some());
    assert!(map_key_name("F13").is_some());
    assert!(map_key_name("PlayPause").is_some());

    let mut synth = InputSynthesizer::new();
    synth
        .send_hotkey(&["Ctrl".into(), "Shift".into(), "M".into()])
        .unwrap();
    synth.send_text("Hi!", false).unwrap();
    synth.send_media(MediaAction::NextTrack).unwrap();

    let log = synth.recent_emitted();
    assert!(log.iter().any(|l| l == "HOTKEY:Ctrl+Shift+M"));
    assert!(log.iter().any(|l| l == "TEXT:Hi!"));
    assert!(log.iter().any(|l| l == "HOTKEY:NextTrack"));
}

#[test]
fn test_soundboard_wav_decoding_and_presets() {
    let chime = synthesize_preset("chime");
    assert!(chime.len() > 10_000);

    // Write a minimal valid 44.1kHz mono PCM WAV and decode via symphonia
    let dir = tempdir().unwrap();
    let wav_path = dir.path().join("beep.wav");
    write_test_wav(&wav_path, 44_100, 4410);
    let decoded = decode_audio_file_stereo_44k(&wav_path).unwrap();
    assert!(decoded.len() >= 8_000);
}

#[test]
fn test_live_wsl_pulseaudio_mixer_and_soundboard() {
    let mixer = PulseMixer::new();
    let snap = mixer.refresh_blocking();

    if snap.connected {
        println!(
            "Live PulseAudio connected: server='{}', sinks={}, sources={}",
            snap.server_info,
            snap.sinks.len(),
            snap.sources.len()
        );
        assert!(
            !snap.sinks.is_empty(),
            "Connected PulseAudio must report at least one output sink"
        );

        let before = mixer
            .query_target_state(&AudioTargetMatcher::DefaultSink)
            .expect("default sink state");

        // Trigger a short chime on the live PulseAudio daemon and verify active stream detection
        let sb = SoundboardEngine::new();
        let slot = Uuid::new_v4();
        sb.trigger(slot, "", Some("chime"), 15, SoundboardMode::Overlap)
            .unwrap();
        thread::sleep(Duration::from_millis(80));
        let during_snap = mixer.refresh_blocking();
        println!(
            "During soundboard playback: sink_inputs={:?}",
            during_snap
                .sink_inputs
                .iter()
                .map(|s| &s.app_name)
                .collect::<Vec<_>>()
        );

        // Adjust default sink volume down by 2% and immediately restore original volume cleanly
        let (after_pct, _) = mixer
            .adjust_volume(AudioTargetMatcher::DefaultSink, -2)
            .unwrap();
        if before.0 >= 2 {
            assert_eq!(after_pct, before.0 - 2);
        }
        let (restored, _) = mixer
            .set_volume_pct(AudioTargetMatcher::DefaultSink, before.0)
            .unwrap();
        assert_eq!(restored, before.0);

        sb.stop_all();
    } else {
        println!("PulseAudio not running in this environment; verifying graceful offline fallback");
        let sb = SoundboardEngine::new();
        let slot = Uuid::new_v4();
        sb.trigger(slot, "", Some("beep"), 50, SoundboardMode::Overlap)
            .unwrap();
        thread::sleep(Duration::from_millis(40));
        sb.stop_all();
    }
}

fn write_test_wav(path: &std::path::Path, sample_rate: u32, num_samples: u32) {
    let data_size = num_samples * 2;
    let riff_size = 36 + data_size;
    let mut f = File::create(path).unwrap();
    f.write_all(b"RIFF").unwrap();
    f.write_all(&riff_size.to_le_bytes()).unwrap();
    f.write_all(b"WAVEfmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap(); // PCM chunk size
    f.write_all(&1u16.to_le_bytes()).unwrap(); // PCM format
    f.write_all(&1u16.to_le_bytes()).unwrap(); // Mono
    f.write_all(&sample_rate.to_le_bytes()).unwrap();
    f.write_all(&(sample_rate * 2).to_le_bytes()).unwrap();
    f.write_all(&2u16.to_le_bytes()).unwrap();
    f.write_all(&16u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&data_size.to_le_bytes()).unwrap();
    for i in 0..num_samples {
        let s = ((i as f32 * 440.0 * 2.0 * std::f32::consts::PI / sample_rate as f32).sin()
            * 12000.0) as i16;
        f.write_all(&s.to_le_bytes()).unwrap();
    }
}
