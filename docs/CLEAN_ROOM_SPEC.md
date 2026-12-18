# Panda Deck — Clean-Room Reverse-Engineering Evidence Dossier (`v0.0.1`)

This document captures the clean-room architectural, USB HID wire-protocol, profile schema, and Linux subsystem evidence gathered using **Study → Build → Check → Refine** principles (clean-room specification from official public Elgato Maker documentation, public Stream Deck SDK v2 specifications, host USB hardware topology inspection, and non-proprietary `ProfilesV3` JSON schema observation).

---

## 1. Detected Host Hardware & Peripherals

| Device | VID | PID | Model / Notes | Linux Interface |
| :--- | :--- | :--- | :--- | :--- |
| **Elgato Stream Deck +** | `0x0FD9` | `0x0084` | `20GBD9901` — 8 LCD Keys (`120×120`), `800×100` Touch Strip, 4 Push-Rotary Encoders | `/dev/hidraw*` (`hidapi` `linux-static-hidraw`) |
| **Elgato Facecam Pro** | `0x0FD9` | `0x0079` | UVC 4K60 Camera (`Zoom`, `Pan`, `Tilt`, `Exposure`, `Gain`, `WB Kelvin`, `Focus`) | `/dev/video*` (`V4L2` ioctl) |
| **Host USB Hub Tree** | `0x0BDA` | `0x0420` / `0x5420` | 4-Port USB 3.0 / 2.0 Hub hosting Stream Deck + & audio peripherals (and optional SD+ USB Hub / XLR Dock audio endpoints) | `/sys/bus/usb/devices/*` + PipeWire/PulseAudio |

### Extended Supported Elgato Stream Deck Device Catalog (`VID 0x0FD9`)
- `0x0084`: **Stream Deck +** (8 keys `4×2`, `120×120` JPEG, `800×100` Touch Strip, 4 Rotary Dials)
- `0x0080`: **Stream Deck MK.2** (15 keys `5×3`, `72×72` JPEG)
- `0x006D`: **Stream Deck Original v2** (15 keys `5×3`, `72×72` JPEG)
- `0x006C` / `0x008F`: **Stream Deck XL / XL v2** (32 keys `8×4`, `96×96` JPEG)
- `0x0063` / `0x0090`: **Stream Deck Mini / Mini v2** (6 keys `3×2`, `80×80` BMP)
- `0x009A`: **Stream Deck Neo** (8 keys `4×2`, `96×96` JPEG, `248×58` Info Bar + 2 Touch Points)
- `0x0086`: **Stream Deck Pedal** (3 switches, input-only)

---

## 2. Stream Deck + (`VID 0x0FD9`, `PID 0x0084`) USB HID Wire Protocol

All numeric multi-byte fields are **little-endian (`LE`)**. Stream Deck + uses **0° (upright) JPEG** orientation for both keys and touch strip windows.

### 2.1 Input Reports (Device → Host, `Report ID 0x01`, max 512 bytes)

| Byte Offset | Type | Field |
| :--- | :--- | :--- |
| `+0x00` | `u8` | Report ID (`0x01`) |
| `+0x01` | `u8` | Command (`0x00` = Keys, `0x02` = Touchscreen, `0x03` = Rotary Encoders) |
| `+0x02..+0x04` | `u16 LE` | Payload length |
| `+0x04..` | `u8[]` | Command-specific payload |

- **Command `0x00` — Keypad Keys** (`len == 8`):
  - `payload[0..8]`: one byte per key (`0x00` released, `0x01` pressed), row-major (`col + row * 4`).
- **Command `0x02` — LCD Touch Strip (`800×100`)**:
  - `payload[0]` (`+0x04`): Gesture sub-type:
    - `0x01`: Short Tap (`+0x05` fingers, `+0x06..0x08` `x: u16`, `+0x08..0x0A` `y: u16`)
    - `0x02`: Long Press (`+0x05` fingers, `+0x06..0x08` `x: u16`, `+0x08..0x0A` `y: u16`)
    - `0x03`: Swipe / Flick (`+0x05` fingers, `+0x06..0x08` `x0: u16`, `+0x08..0x0A` `y0: u16`, `+0x0A..0x0C` `x1: u16`, `+0x0C..0x0E` `y1: u16`)
- **Command `0x03` — Rotary Encoders (4 Dials)** (`len == 5`):
  - `payload[0]` (`+0x04`) == `0x00`: Dial Push State (`payload[1..5]` = `[u8; 4]`, `0x00`/`0x01`)
  - `payload[0]` (`+0x04`) == `0x01`: Dial Rotation (`payload[1..5]` = `[i8; 4]`, signed ticks per dial)

### 2.2 Output Reports (Host → Device, `Report ID 0x02`, fixed 1024 bytes zero-padded)

- **Command `0x07` — Update Key Image (`120×120` upright JPEG, max 1016 bytes/chunk)**:
  - `+0x00`: `0x02`, `+0x01`: `0x07`, `+0x02`: `key_index (0..7)`, `+0x03`: `is_last (0|1)`
  - `+0x04..+0x06`: `chunk_len (u16 LE)`, `+0x06..+0x08`: `chunk_index (u16 LE)`
  - `+0x08..`: JPEG payload bytes
- **Command `0x0C` — Update Touch Strip Window Image (`800×100` full or `200×100` zone JPEG, max 1008 bytes/chunk)**:
  - `+0x00`: `0x02`, `+0x01`: `0x0C`
  - `+0x02..+0x04`: `x (u16 LE)`, `+0x04..+0x06`: `y (u16 LE)`
  - `+0x06..+0x08`: `width (u16 LE)`, `+0x08..+0x0A`: `height (u16 LE)`
  - `+0x0A`: `is_last (0|1)`, `+0x0B..+0x0D`: `chunk_index (u16 LE)`
  - `+0x0D..+0x0F`: `chunk_len (u16 LE)`, `+0x0F`: `0x00` (reserved)
  - `+0x10..`: JPEG payload bytes

### 2.3 Feature Reports (32 bytes)

- **Set Brightness**: `[0x03, 0x08, pct (0..=100), 0..]`
- **Reset to Logo**: `[0x03, 0x02, 0..]`
- **Get Firmware Version (`ID 0x05`)**: ASCII string starting at offset `6`
- **Get Serial Number (`ID 0x06`)**: ASCII string starting at offset `2`

---

## 3. Observed Extensions & Ubuntu Native Subsystem Mapping

1. **System, Folders, Pages, Profiles, Multi-Actions, Dial Stacks**: Native `panda-deck-core` state machine + Linux `/dev/uinput` (Wayland + X11) / `libXtst` fallback, `xdg-open`, `Timer`, `DigitalTime`, X11 `_NET_ACTIVE_WINDOW` Smart Profile matching.
2. **Elgato `ProfilesV3` (`.sdProfile`)**: Direct JSON importer reading `Controllers` (`Keypad` + `Encoder`), `openchild` / `backtoparent` nested folder pages, two-state `multiactions.routine` switches (`Actions` override states `0`/`1`), custom icons, and per-action UUID/Settings.
3. **Volume Controller (`com.elgato.volume-controller.*`) & Discord (`com.elgato.discord.volumecontrol`)**: `libpulse-binding` connecting live to PipeWire-Pulse / PulseAudio sinks, sources, and per-app sink inputs (`Discord`, `Spotify`, `OBS`, `Firefox`) + optional `$XDG_RUNTIME_DIR/discord-ipc-0`.
4. **Soundboard (`com.elgato.streamdeck.soundboard.*`)**: `symphonia` + `libpulse-simple-binding` multi-channel audio playback (`Overlap`, `Toggle`, `Loop`, gain scaling, live progress bar on LCD key).
5. **OBS Studio (`com.elgato.obsstudio.*`)**: Native WebSocket v5 (`ws://127.0.0.1:4455`) with SHA-256 auth, scene switching (program/preview), source visibility toggle, stream/record toggles, and real-time rotary dial Audio Mixer (`mixeraudio.volume` / `mixeraudio`).
6. **Spotify & Media (`com.elgato.spotify.*`)**: Native D-Bus MPRIS2 (`zbus`) controlling `org.mpris.MediaPlayer2.spotify` & active MPRIS players (`PlayPause`, `Next`, `Previous`, `Shuffle`, `LoopStatus`, `Volume`, artwork + metadata).
7. **Twitch (`com.elgato.twitch.*`)**: Pure-Rust Helix REST client (`ureq` + `rustls`) for `Create Clip`, stream markers, chat announcements, and live stream viewer status.
8. **Camera Hub (`com.elgato.camerahub.*`, Facecam Pro `0FD9:0079`)**: Pure-Rust Linux V4L2 `ioctl` control over Zoom, Pan, Tilt, Exposure, Gain, White Balance (Kelvin), and Focus.
9. **Stream Deck SDK v2 Plugins**: Localhost WebSocket server (`panda-deck-sdk`) supporting `.sdPlugin` manifests, `registerPlugin`, `willAppear`, `keyDown`/`keyUp`, `dialRotate`/`dialDown`, `touchTap`, `setImage`, `setTitle`, `setFeedback`, and `setFeedbackLayout`.
