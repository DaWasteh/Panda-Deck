pub mod input_synth;
pub mod pulse_mixer;
pub mod soundboard;
pub mod system_actions;

pub use input_synth::{map_key_name, query_active_x11_window_class, InputBackendKind, InputSynthesizer};
pub use pulse_mixer::{
    detect_discord_ipc_socket, AudioDeviceInfo, AudioStreamInfo, PulseMixer, PulseSnapshot,
};
pub use soundboard::{decode_audio_file_stereo_44k, synthesize_preset, SoundboardEngine};
pub use system_actions::{close_active_window, launch_app, open_url_in_browser};
