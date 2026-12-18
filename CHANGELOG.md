# Changelog

Notable changes to halo-iro. Release downloads are on [GitHub Releases](https://github.com/fahim-dskun/halo-iro/releases).

## Unreleased

## 1.1.1 (2026-12-18)

See the [v1.1.1 release notes](docs/release-v1.1.1.md).

### Added

- Roccat and Turtle Beach Vulcan keyboards (14 models), per key, direct mode only. Magma is five zones. The Vulcan II Mini remaps its key slots, and the Turtle Beach Vulcan II TKL Pro sends red, green, and blue planes. Nothing is saved to the keyboard.
- MCHOSE Mix 87-III (`3837:300D`) per-key lighting, on the same direct protocol as the Ace 68 Turbo. It appears only while experimental devices are on, and the original lighting effect is restored when halo-iro releases the keyboard.

### Fixed

- MCHOSE Ace 68 Turbo 16K: a still color no longer fades back to white after a moment. The keyboard drops live colors when they stop arriving, so halo-iro now resends the current colors after half a second without a change.

The [device gap list](docs/device-gaps.md) now covers 73 of 268 OpenRGB USB families and 788 of 1124 named models. Roccat Vulcan is no longer on it. The next family is GaiZhongGai. The ASUS ROG Claymore is still the one missing model inside a family halo-iro already handles.

## 1.1.0 (2026-12-18)

See the [v1.1 release notes](docs/release-v1.1.0.md).

### Added

- **Start with Windows is on by default.** halo-iro registers a sign-in task that runs it with administrator rights, so RAM lighting through PawnIO works at every sign-in with no UAC prompt. Creating that task needs administrator rights once. The first time halo-iro runs as administrator, or when you turn the setting on, Windows asks once. Until then halo-iro still starts with Windows, without administrator rights. Turning the setting off removes the task.
- RAM discovery waits up to a minute for the PawnIO driver while it is still starting after boot, so memory modules are no longer missed at sign-in.
- **Updates install from the app.** Auto updates stays on. While the window is open, halo-iro offers the new version and installs it when you choose Update and restart. While the window is in the tray, it downloads the checked package and restarts on its own. Portable copies still use a new ZIP.
- New experimental drivers, ported from OpenRGB's protocol notes and not yet confirmed on hardware:
  - Corsair keyboards, mice, the MM800 mousemat and the ST100 headset stand (37 models), direct mode only. The K55 is three zones. The K95 Platinum light bar is the last 19 LEDs. A board that does not answer the firmware query can take up to ten seconds to open.
  - Corsair V2 hardware keyboards and mice (27 models), including the K100, K95 Platinum XT and the Slipstream receiver, direct mode only. A receiver asks the attached device for its product id. Closing the device hands lighting back to the onboard firmware, because leaving software mode can silence the volume knob. The last frame is sent again after 30 seconds without an update.
  - Corsair V2 software keyboards, mice and the MM700 mousemat (15 models), direct mode only. Colour is sent as red, green and blue planes. The K57 does not wait for a reply. Closing the device hands lighting back to the onboard firmware.
  - EVision keyboards (14 models), per key. The board saves custom colours, so it starts in Static Only and unchanged frames are not written again.
  - Cooler Master V2 keyboards (15 models), per key. Each frame re-runs that model's init, then writes a 193-LED colour map. Direct colour is not stored. The MK850 and both SK620 colours use the same frame even though OpenRGB's detector switch never constructs a controller for them.
  - Thermaltake Riing, Riing Quad and Riing Trio fan controllers (51 models).
  - Corsair Hydro Platinum, Pro XT and Elite RGB coolers (13 models). The cooler takes back its own lighting when halo-iro closes.
  - Cherry MX Board, G80 and MV Board keyboards (25 models), per key, starting in Static Only because the keyboard saves colors on board.
  - Redragon mice on the shared M711/M908 protocol (12 models), starting in Static Only.
  - ASUS ROG and TUF mice (42 models), with direct per-LED color on newer mice and per-zone color on older ones. Nothing is saved to the mouse.
  - ASUS ROG and TUF keyboards (28 models), per key, with the ANSI or ISO layout chosen from what the keyboard reports. The ROG Claymore is not supported yet.
  - DRGB ARGB controllers from Airgoo, YICO and others (32 models), covering all four DRGB firmware generations, with up to 36 channels.
- **MCHOSE Ace 68 Turbo 16K** (`3837:3026`) per-key lighting. All 68 keys and the four spacebar light segments sit at their real positions, so effects and Device Studio painting line up with the board. The keyboard is experimental and appears only while **Settings > Experimental / unverified devices** is on.
  - While halo-iro drives the keyboard, it switches the active onboard profile to its Custom effect. It restores the original lighting settings when it releases the keyboard. Close the MCHOSE M HUB web driver first so the two apps don't fight over the keyboard.

### Fixed

- NZXT controllers were never detected, and their color reports were malformed. halo-iro now finds all 22 NZXT Hue 2 family models, including Smart Device V2, Kraken X3 and 2024, and the RGB & Fan Controllers, and sends reports in the controller's format.
- Building from source now honors `CARGO_TARGET_DIR` for the lighting daemon as well as the app. On Windows, a deeply nested checkout can fail to link with `LNK1104` because paths pass 260 characters. Point `CARGO_TARGET_DIR` at a short folder such as `C:\t` to avoid this. The daemon builds into a `daemon` subfolder of that directory.

The [device gap list](docs/device-gaps.md) shows the OpenRGB USB families halo-iro does not drive yet.

## 1.0.0 (2026-12-17)

First stable release for Windows x64. See the [v1.0 release notes](docs/release-v1.0.md).
