# Changelog

All notable changes to **Panda Deck** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-18

Initial public release of **Panda Deck** — native open-source Linux/Ubuntu desktop workbench and headless daemon for the **Elgato Stream Deck + (`VID 0x0FD9`, `PID 0x0084`)** and companion streaming hardware, built in pure Rust without Wine or proprietary Windows wrappers.

### Added
- **USB HID Driver & Hardware Renderer (`panda-deck-hid`)**
  - Native `hidapi` (`linux-static-hidraw`) wire-protocol implementation for **Elgato Stream Deck + (`0x0FD9:0x0084`)**: 8 LCD keys (`120×120` upright JPEG via `0x02 0x07`), `800×100` capacitive Touch Strip full & `200×100` partial-zone updates (`0x02 0x0C`), 4 push-rotary encoders (press + signed rotation), touch tap / long-press / horizontal swipe events, brightness control (`0x03 0x08`), logo reset (`0x03 0x02`), and firmware/serial feature reports.
  - Extended Elgato hardware catalog (`0x0FD9:*`) covering Stream Deck MK.2, Original v2, XL / XL v2, Mini / Mini v2, Neo, Pedal, and Facecam Pro.
  - Built-in CPU framebuffer renderer (`ab_glyph` + bundled DejaVu fonts) for crisp LCD key icons, progress rings, status badges, and Touch Strip cards (`MeterBar`, `MediaCard`, `CameraParam`).
  - Full `VirtualStreamDeckPlus` in-memory loopback hardware simulator for offline testing and GUI prototyping without physical hardware connected.
- **Profile Engine & Elgato Importer (`panda-deck-core`)**
  - Multi-profile, multi-page navigation with nested folders (`openchild` / `backtoparent`), horizontal touch-strip page swiping, Dial Stacks (tap strip zone to cycle stack layers), Multi-Actions & two-state Multi-Action switches with delays, display Sleep/Wake, and Smart Profiles (`window_match_regex`).
  - Native **Elgato `ProfilesV3` (`.sdProfile`) importer** supporting UTF-8 BOM JSON manifests, nested folder structures, `Keypad` + `Encoder` mappings, two-state `multiactions.routine` switches, and custom icons.
  - Ready-to-use 3-page starter profile (*Streaming & OBS*, *Spotify & Audio*, *Facecam Pro & System*) plus nested *Sounds* folder and JSON profile import/export.
- **Native Linux Subsystems (`panda-deck-linux`)**
  - **Input Synthesis**: Wayland & X11 hotkeys, media keys, and text snippets via `/dev/uinput` with `libXtst` fallback, plus URL/app launch (`xdg-open`) and active X11 window detection (`_NET_ACTIVE_WINDOW`).
  - **Volume Controller & Discord**: Direct PipeWire-Pulse / PulseAudio control (`libpulse-binding`) for default sinks, microphone sources, and per-application streams (`Discord`, `Spotify`, `OBS`, `Firefox`, …), plus `$XDG_RUNTIME_DIR/discord-ipc-0` detection.
  - **Soundboard**: Multi-channel playback (`symphonia` + `libpulse-simple-binding`) for MP3, WAV, OGG, FLAC and built-in synth presets (`fanfare`, `chime`, `airhorn`, `beep`) supporting `Overlap`, `Toggle`, and `Loop` modes with live progress bars.
  - **OBS Studio WebSocket v5**: Direct `ws://127.0.0.1:4455` client with SHA-256 challenge authentication, Program/Preview scene switching, source visibility toggling, Stream/Record/ReplayBuffer toggles, and live rotary audio mixer control.
  - **Spotify & Media (MPRIS2)**: D-Bus MPRIS2 controller (`zbus`) for Spotify and other Linux media players (Play/Pause, Next/Previous, Shuffle, Repeat, Volume, and live track metadata).
  - **Twitch Helix API**: Pure-Rust REST client (`ureq` + `rustls`) for `Create Clip`, stream markers, chat announcements, and live viewer count badges.
  - **Elgato Facecam Pro (`0FD9:0079`)**: Pure-Rust Linux V4L2 `ioctl` control for Zoom, Pan, Tilt, Exposure, Gain, White Balance (Kelvin), Focus, Brightness, Contrast, and Saturation.
  - **Hardware Topology & Permissions Diagnostics**: Scans `/sys/bus/usb/devices`, `/dev/hidraw*`, `/dev/uinput`, `/dev/video*`, PulseAudio, and MPRIS2.
- **Stream Deck SDK v2 Local Plugin Host (`panda-deck-sdk`)**
  - Localhost WebSocket server scanning `~/.config/panda-deck/plugins/*.sdPlugin` manifests with support for `registerPlugin`, `keyDown`/`keyUp`, `dialRotate`/`dialDown`/`dialUp`, `touchTap`, `setTitle`, `setImage`, `setFeedback`, and `setFeedbackLayout`.
- **Native Desktop Workbench, Daemon & Ubuntu Packaging (`panda-deck-app`)**
  - Interactive `eframe`/`egui` workbench (Wayland & X11) with **Dark & Light themes**, live Stream Deck + hardware replica (clickable LCD keys, touch-strip swipe/tap, rotary dial controls), searchable Action Library, Slot Property Inspector, bottom telemetry/packet drawer, and Hardware/udev & Integrations modals.
  - Headless background daemon (`--daemon`) and CLI (`--virtual`, `--usb`, `--version`, `devices`, `import-profile`, `udev-rules`).
  - Ubuntu packaging assets: `udev` rules (`60-panda-deck.rules`), `systemd --user` service (`panda-deck.service`), `.desktop` launcher, SVG/PNG icons, `install-ubuntu.sh`, `panda-deck.sh`, and portable `PandaDeck-WSL.bat`.
  - GitHub Actions CI, Release packaging (`PandaDeck-Linux-x64.tar.gz` + `SHA256SUMS.txt` + cross-distro Docker smoke tests), and RustSec Security Audit workflows.
