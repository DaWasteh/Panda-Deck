# Ubuntu Sanity Check — Checkliste für den echten Hardware-Test

Alle Software-Module, das USB-HID-Protokoll (`0FD9:0084`), die JPEG-Chunk-Übertragung (`120×120` Keys & `800×100` / `200×100` Touch-Strip), der `ProfilesV3`-Importer, PulseAudio/Soundboard, D-Bus MPRIS2, OBS WebSocket v5, V4L2-Kamera, SDK-v2-Host sowie die Live-WSLg-Oberfläche (Dark & Light Theme) wurden bereits in WSL Ubuntu 24.04 verifiziert.

Auf deinem nativen **Ubuntu-System** fehlt nur noch der physische Hardware-Sanity-Check mit dem echten **Stream Deck + (`0FD9:0084`)**, der **Facecam Pro (`0FD9:0079`)** und deinem **USB-Hub**:

---

## Schritt 1: Installation & `udev`-Rechte einrichten
```bash
cd "/pfad/zu/Panda Deck"
./install-ubuntu.sh --install-udev
```
Stream Deck + einmal kurz abstecken & wieder anstecken (oder `sudo udevadm trigger`), damit `uaccess` aktiv wird.

## Schritt 2: Hardware- & Berechtigungs-Diagnose prüfen
```bash
~/.local/bin/panda-deck devices
```
Erwartete Ausgabe:
- **Elgato HID devices**: `Elgato Stream Deck + (0x0FD9:0x0084, SN: <DEINE-SERIENNUMMER>) -> /dev/hidrawX`
- **Device Node Permissions**:
  - `/dev/uinput` → `r=true, w=true`
  - `/dev/hidrawX` → `r=true, w=true`
  - `/dev/videoX` (Facecam Pro) → `r=true, w=true`
- **USB Sysfs Nodes**: `0fd9:0084`, `0fd9:0079` und dein USB-Hub (`0bda:0420` / `5420`).
- **PulseAudio**: `connected=true` (PipeWire-Pulse / PulseAudio).

## Schritt 3: Dein echtes Windows-`.sdProfile` importieren
Kopiere den Ordner `<PROFILE-UUID>.sdProfile` (aus `%APPDATA%\Elgato\StreamDeck\ProfilesV3\`) oder greife direkt auf die Windows-Partition zu:
```bash
~/.local/bin/panda-deck import-profile "/pfad/zu/<PROFILE-UUID>.sdProfile"
```
*(Hinweis: Bei importierten Soundboard-Clips zeigen Windows-Pfade wie `C:\Users\<User>\Music\fanfare.mp3` noch auf Windows-Laufwerke — im rechten Slot-Inspector über `Browse` einmalig den Linux-Pfad der `.mp3`/`.wav`-Datei wählen oder eines der eingebauten Presets testen.)*

## Schritt 4: GUI starten & Hardware-Funktionen live testen
```bash
~/.local/bin/panda-deck
```
Prüfe am echten Stream Deck +:
1. **8 LCD-Tasten (`120×120`)**: Alle Icons & Beschriftungen sind scharf und richtig herum (0° Orientierung).
2. **800×100 Touch-Strip**:
   - Alle 4 Dial-Zonen (`DC MIC`, `Discord`, `Spotify`, `MIC`) werden flüssig gerendert.
   - **Horizontaler Wisch (Swipe links/rechts)** über den Touch-Strip wechselt zwischen Page 1 (`Streaming`) und Page 2 (`Spotify`).
   - **Tippen (Tap)** auf eine Dial-Stack-Zone schaltet zwischen Stack-Ebenen um (`1/2` -> `2/2`).
3. **4 Rotary Dials**:
   - Drehen links/rechts ändert Lautstärke / OBS-Mixer / Facecam-Zoom in Echtzeit auf dem Touch-Strip.
   - Drücken (Push) mutet den jeweiligen Kanal oder setzt den Facecam-Parameter auf `Auto`.
4. **Ordner & Multi-Action**:
   - Taste `0,0` (`Sounds`) öffnet den Soundboard-Ordner; `Parent Folder` springt zurück.
   - `NOTAUS` (Multi-Action-Switch) schaltet zwischen Zustand A & B.
5. **OBS Studio / Spotify / Discord / Facecam Pro**:
   - OBS WebSocket v5 in OBS aktivieren (`Tools -> WebSocket Server Settings`, Port `4455`), Host/Passwort in `Integrations` eintragen → grüner Status `OBS Connected`.
   - Spotify unter Ubuntu öffnen → MPRIS2 steuert Play/Pause/Shuffle/Repeat/Volume automatisch.
   - Facecam Pro auf Page 3 (`Cam Zoom`, `Exposure`, `WB Kelvin`, `Focus`) testen.

## Schritt 5: Dauerbetrieb als Hintergrund-Daemon (optional)
```bash
systemctl --user enable --now panda-deck.service
```
Damit läuft das Stream Deck + automatisch ab jedem Ubuntu-Login im Hintergrund, auch wenn das Workbench-Fenster geschlossen ist.
