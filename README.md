<p align="center">
  <img src="packaging/icons/panda-deck.png" alt="Panda Deck Logo" width="96" height="96" />
</p>

<h1 align="center">Panda Deck</h1>

<p align="center">
  <strong>Native Open-Source-Linux-Alternative für das Elgato Stream Deck + (<code>VID 0x0FD9</code>, <code>PID 0x0084</code>) — geschrieben in Rust mit <code>egui</code>.</strong>
</p>

<p align="center">
  <a href="https://github.com/DaWasteh/Panda-Deck/releases/latest"><img src="https://img.shields.io/badge/version-0.1.0-4da3ff?style=flat-square" alt="Version 0.1.0" /></a>
  <a href="https://github.com/DaWasteh/Panda-Deck/actions/workflows/ci.yml"><img src="https://github.com/DaWasteh/Panda-Deck/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/DaWasteh/Panda-Deck/actions/workflows/release.yml"><img src="https://github.com/DaWasteh/Panda-Deck/actions/workflows/release.yml/badge.svg" alt="Release" /></a>
  <a href="https://github.com/DaWasteh/Panda-Deck/actions/workflows/security.yml"><img src="https://github.com/DaWasteh/Panda-Deck/actions/workflows/security.yml/badge.svg" alt="Security Audit" /></a>
  <img src="https://img.shields.io/badge/platform-Linux%20(Ubuntu%2024.04%2B)-lightgrey?style=flat-square" alt="Platform: Linux (Ubuntu 24.04+)" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green?style=flat-square" alt="License: MIT" /></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/workbench-light.png" />
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/workbench-dark.png" />
    <img src="docs/screenshots/workbench-dark.png" alt="Panda Deck — Native Linux Workbench für das Elgato Stream Deck +" width="100%" />
  </picture>
</p>

---

## Überblick

**Panda Deck** ersetzt die Windows-only Stream-Deck-Software unter Linux/Ubuntu nativ — inklusive voller Unterstützung für das **800×100 Capacitive Touch Strip**, die **4 Push-Rotary Encoders (Dials)**, **8 LCD Keys (`120×120`)**, **Dial Stacks**, **Multi-Actions / Zwei-Zustands-Switches**, **Elgato `ProfilesV3` (`.sdProfile`) Import**, **Stream Deck SDK v2 Plugins** sowie alle genutzten Streaming- & Audio-Erweiterungen **ohne Wine oder Windows-Wrapper**.

---

## Architektur & Crates

| Crate | Zweck |
| :--- | :--- |
| [`panda-deck-hid`](crates/panda-deck-hid) | Byte-exaktes USB-HID-Protokoll (`0x0FD9:0x0084` via `hidapi` `linux-static-hidraw`), `120×120` Key- & `800×100`/`200×100` Strip-JPEG-Renderer (`ab_glyph` + eingebettete DejaVu-Fonts) und vollständiger `VirtualStreamDeckPlus`-Hardware-Simulator |
| [`panda-deck-core`](crates/panda-deck-core) | Profile, Pages, verschachtelte Ordner (`openchild`/`backtoparent`), Dial Stacks, Multi-Action-Abläufe inkl. Delays & Toggle-Switches, Sleep/Wake, Smart Profiles (`window_match_regex`) und nativer Elgato `ProfilesV3` (`.sdProfile`)-Importer |
| [`panda-deck-linux`](crates/panda-deck-linux) | Alle nativen Linux-Subsysteme (uinput, PipeWire/PulseAudio, Soundboard, OBS WebSocket v5, MPRIS2, Twitch Helix, V4L2 Facecam Pro, sysfs-Topologie) |
| [`panda-deck-sdk`](crates/panda-deck-sdk) | Lokaler Elgato Stream Deck SDK v2 WebSocket-Host (`registerPlugin`, `keyDown`/`Up`, `dialRotate`/`Down`/`Up`, `touchTap`, `setTitle`, `setImage`, `setFeedback`, `setFeedbackLayout`) |
| [`panda-deck-app`](crates/panda-deck-app) | Native Desktop-Workbench (`eframe`/`egui` für Wayland & X11, Dark & Light Theme) + Headless-Daemon (`--daemon`) & CLI |

---

## Unterstützte Hardware & Erweiterungen

### Hardware
- **Elgato Stream Deck + (`0FD9:0084`)**: 8 LCD-Tasten (`120×120` JPEG), `800×100` Touch-Strip (`0x02 0x0C` Voll- & `200×100` Partial-Zone-Updates, Tap, Long-Press, Horizontal-Swipe zum Seitenwechsel), 4 Rotary Dials (Rotation + Druck), Helligkeit (`0x03 0x08`) & Logo-Reset (`0x03 0x02`).
- **Elgato Stream Deck Katalog (`0FD9:*`)**: MK.2 (`0080`), Original v2 (`006D`), XL / XL v2 (`006C`/`008F`), Mini / Mini v2 (`0063`/`0090`), Neo (`009A`), Pedal (`0086`).
- **Elgato Facecam Pro (`0FD9:0079`)**: Direktsteuerung über Linux V4L2 `ioctl` (`Zoom`, `Pan`, `Tilt`, `Exposure`, `Gain`, `White Balance Kelvin`, `Focus`, `Brightness`, `Contrast`, `Saturation`).
- **USB-Hubs & Audiogeräte**: `sysfs`-USB-Topologie- & `hidraw`/`uinput`/`video*`-Berechtigungsscan sowie PipeWire/PulseAudio-Erkennung für angeschlossene Mikrofone / XLR-Docks.

### Erweiterungen (nativ auf Ubuntu / Linux)
- **System & Navigation**: Ordner, Seiten (inkl. Touch-Strip-Swipe), Profile, Smart Profiles (X11 `_NET_ACTIVE_WINDOW`), Multi-Actions & Zwei-Zustands-Switches (`multiactions.routine`), Dial Stacks, Hotkeys & Text-Snippets (`/dev/uinput` für Wayland + X11, `libXtst`-Fallback), Website (`xdg-open`), App/Befehl starten, Timer mit Live-Fortschrittsring, Digitaluhr, Helligkeit, Sleep/Wake.
- **Volume Controller & Discord (`libpulse-binding`)**: Direkte Steuerung von PipeWire-Pulse / PulseAudio Sinks, Mikrofon-Sources und einzelnen App-Streams (`Discord`, `Spotify`, `OBS`, `Firefox`, …) + `$XDG_RUNTIME_DIR/discord-ipc-0`-Erkennung.
- **Soundboard (`symphonia` + `libpulse-simple-binding`)**: Mehrkanal-Wiedergabe von MP3, WAV, OGG, FLAC sowie eingebauten Synth-Presets (`fanfare`, `chime`, `airhorn`, `beep`) im `Overlap`-, `Toggle`- oder `Loop`-Modus mit Live-Fortschrittsbalken.
- **OBS Studio (WebSocket v5)**: Direkte Verbindung zu `ws://127.0.0.1:4455` inkl. SHA-256 Challenge-Auth, Szenenwechsel (Program/Preview), Quellen-Sichtbarkeit (`ToggleSource`), Stream/Record/ReplayBuffer sowie Live-Audio-Mixer auf den Rotary Dials.
- **Spotify & Media (`zbus` D-Bus MPRIS2)**: Steuerung von `org.mpris.MediaPlayer2.spotify` & beliebigen MPRIS2-Playern (Play/Pause, Next, Previous, Shuffle, LoopStatus, Lautstärke, Track-Metadaten auf Touch-Strip & Keys).
- **Twitch (Helix API via `ureq` + `rustls`)**: `Create Clip`, `Stream Marker`, `Chat Announcement` und Live-Viewer-Badge.
- **Stream Deck SDK v2 Plugins**: Lokaler WebSocket-Host scannt `~/.config/panda-deck/plugins/*.sdPlugin` für Linux-kompatible Drittanbieter-Plugins.

---

## Installation auf Linux / Ubuntu (24.04+)

### Option A: Vorgefertigtes GitHub-Release (empfohlen, kein Rust nötig)

Lade `PandaDeck-Linux-x64.tar.gz` (und optional `SHA256SUMS.txt`) von den [GitHub Releases](https://github.com/DaWasteh/Panda-Deck/releases/latest) herunter:

```bash
tar -xzf PandaDeck-Linux-x64.tar.gz
cd PandaDeck
./install.sh --install-udev --enable-service
```

### Option B: Selbst aus dem Quellcode bauen

#### 1. Abhängigkeiten installieren (Ubuntu / Debian)
```bash
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libudev-dev libpulse-dev libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-dev libxcb1-dev libegl1-mesa-dev
```
*(Hinweis: Unter Wayland läuft `panda-deck` direkt ohne `libxkbcommon-x11-0`; für reine X11-Desktops wird `libxkbcommon-x11-0` benötigt.)*

#### 2. Kompilieren & Installieren inkl. `udev`-Regeln & Daemon
```bash
git clone https://github.com/DaWasteh/Panda-Deck.git
cd Panda-Deck
./install-ubuntu.sh --install-udev --enable-service
```

Damit werden in beiden Optionen:
- das Release-Binary nach `~/.local/bin/panda-deck` installiert,
- Icon & `.desktop`-Starter für das Ubuntu-Anwendungsmenü eingerichtet,
- die `udev`-Regeln ([60-panda-deck.rules](packaging/udev/60-panda-deck.rules)) nach `/etc/udev/rules.d/` kopiert (damit `/dev/hidraw*` für `VID 0x0FD9` und `/dev/uinput` ohne `root` funktionieren),
- der optionale Hintergrunddienst `panda-deck.service` (`systemd --user`) aktiviert.

Danach einmal das USB-Kabel des Stream Deck + abziehen und neu einstecken (oder `sudo udevadm trigger`), dann `panda-deck devices` ausführen.

---

## CLI- & Launcher-Befehle

```bash
panda-deck                          # Desktop-Workbench starten (auto USB oder Virtual Simulator)
panda-deck --virtual                # Workbench explizit im Virtual-Stream-Deck-Simulator starten
panda-deck --usb                    # Physisches Stream Deck + (0FD9:0084) erzwingen
panda-deck --daemon                 # Headless-Hintergrundbetrieb ohne GUI-Fenster
panda-deck devices                  # Hardware-, USB-Hub-, udev-, PulseAudio- & MPRIS2-Check
panda-deck import-profile <pfad>    # Elgato ProfilesV3 (.sdProfile) direkt importieren
panda-deck udev-rules               # udev-Regeln auf stdout ausgeben
panda-deck --version                # Version ausgeben
```

Im Repository stehen zusätzlich `./panda-deck.sh` sowie unter Windows/WSL [`PandaDeck-WSL.bat`](PandaDeck-WSL.bat) bereit.
Weitere Dokumentation:
- [docs/UBUNTU_SANITY_CHECK.md](docs/UBUNTU_SANITY_CHECK.md) — Checkliste für den echten Hardware-Test auf Ubuntu
- [docs/CLEAN_ROOM_SPEC.md](docs/CLEAN_ROOM_SPEC.md) — Clean-Room-Spezifikation des USB-HID-Protokolls & der Subsysteme
- [CHANGELOG.md](CHANGELOG.md) — vollständige Versionshistorie

---

## Lizenz & Hinweise

- **Panda Deck** steht unter der [MIT-Lizenz](LICENSE).
- Eingebettete **DejaVu Fonts** (`assets/fonts/*.ttf`) stehen unter der [Bitstream Vera / DejaVu-Lizenz](assets/fonts/LICENSE-DejaVu.txt).
- *Elgato* und *Stream Deck* sind eingetragene Marken von Corsair Memory, Inc. Panda Deck ist ein unabhängiges Clean-Room-Open-Source-Projekt ohne Verbindung zu Elgato/Corsair.
