# Changelog

Notable changes to halo-iro. Release downloads are on [GitHub Releases](https://github.com/fahim-dskun/halo-iro/releases).

## Unreleased

## 1.1.5 (beta)

- Fixed detection of MSI boards that use the common `0DB0:0076` controller and a 185-byte Mystic Light report, including X670E GAMING PLUS WIFI. JRGB and the ARGB headers are read again instead of being probed as 800-series headers.

## 1.1.4 (beta)

- Added an optional local engine for devices the built-in drivers miss.
- Added startup checks for lighting apps and Windows Dynamic Lighting. Closing other apps automatically is opt-in.
- Added onboard effects for supported MSI graphics cards, MSI 800-series header controls and HS80 receiver detection.
- Split Settings into two columns and added hardware probe details to diagnostics.
- Updated USB and PCI matches and filtered out several non-lighting interfaces.

## 1.1.3 (2026-12-18)

See the [v1.1.3 release notes](docs/release-v1.1.3.md).

### Added

- Lenovo Legion Y740, Legion 7 Gen 5, Legion 7S Gen 5, Legion 7 Gen 6, and Legion 7S Gen 6. Per-key color, plus the logo, vents, neon, power button, or USB port lights that model has. The keyboard layout is read from the laptop. Nothing is saved. Closing the device returns lighting to the hardware buttons.
- Instant Microelectronics mice sold as Advanced GTA 250, AntEsports GM600, and the two Anko models. One direct color, sent to every DPI slot. Nothing is saved.
- HyperX Alloy Elite 2, Alloy Elite RGB, Alloy FPS RGB, Alloy Origins Core, Eve 1800, and Origins 2 65. Per-key direct color. The last frame is repeated so the keyboard stays in direct mode. Nothing is saved.
- HyperX Pulsefire Surge, FPS Pro, Core, Haste, and Raid. Direct color, repeated so the mouse stays in direct mode. Nothing is saved.
- HyperX Pulsefire Dart, wired and wireless. Scroll wheel and logo. The mouse can store the color, so an unchanged frame is not written again, and the save command is not sent.
- HyperX QuadCast 2 S. 108 direct LEDs. The microphone can store the color, so an unchanged frame is not written again, and the save command is not sent. Direct color is repeated once a second.
- Logitech G213, G813, G815, G915, and G915 TKL, including the wired connection and the second receiver. Per-key or five-zone color. These keyboards store the color, so an unchanged frame is not written again.
- Logitech G203 Prodigy, G203 Lightsync, G303, G403 HERO, G Pro, G Pro HERO, and G600. Direct color for the logo, and the DPI light where the mouse has one. The G600 does not store the color. The others do, so an unchanged frame is not written again.
- Logitech G933 headset. Logo and light strip, direct color, nothing stored.
- Logitech X56 joystick and throttle. One color at full brightness. The stick can store it, so an unchanged color is not written again, and the save command is not sent.
- ASUS ROG Throne and Throne QI headset stands. 18 LEDs in two reports. The stand stores the color, so an unchanged frame is not written again, and the save command is not sent.
- ASUS ROG Balteus and Balteus Qi. 15 LEDs. The mat stores the color, so an unchanged frame is not written again, and the save command is not sent.
- ASUS ROG Ryuo and Ryujin. 12 LEDs on the Ryuo and 5 on the Ryujin. The cooler stores the color, so an unchanged frame is not written again.
- ASUS ROG Spatha, wired and wireless. Side, scroll wheel, and logo. The mouse stores the color, so an unchanged frame is not written again, and the profile save is not sent.
- ASUS ROG Strix Evolve. One underglow color, sent as three updates. The mouse stores it, so an unchanged color is not written again.
- ASUS ROG Ally and Ally X. Four stick LEDs. The handheld stores the color, so an unchanged frame is not written again, and the save command is not sent.
- ASUS ROG Strix LC. Four direct LEDs. Nothing is saved.
- ASUS Aura Core. Four static keyboard zones, or 20 direct LEDs on the GA15DH. Nothing is saved. A report that answers neither id is left alone.
- ASUS ROG Strix SCAR 15 and SCAR 17. Per-key direct color from the 15-inch and 17-inch key tables, ANSI layout. Lid and light-bar zones that depend on the mainboard name are not included. Nothing is saved.
- ASUS Cerberus Mech. Per-key color on the first profile. The keyboard stores it, so an unchanged frame is not written again.
- ASUS Sagaris GK1100. One 4-bit color, then static mode. The keyboard stores it, so an unchanged color is not written again.
- ASUS ROG Strix Claw. The scroll wheel and the logo are on or off. There is no color byte. The mouse stores that state, so an unchanged frame is not written again.
- ASUS ROG Aura Terminal and ROG Strix LC III. Both use the existing Aura motherboard path. The LC III now gets the same direct-mode setup as the other Aura mainboards.
- MSI laptop keyboard, the Raider light bar, and the GE68HX keyboard and light bar. Per-key or per-zone direct color. Nothing is saved.
- Das Keyboard 4Q, 5Q, and 5QS. Per-key direct color, including the Q button. Nothing is saved. The key map follows the firmware layout, and falls back to the EU map when the firmware does not say.
- EVision V2 keyboards, including the 75% board and the KeebMonkey WK870, and the Endorfy Omnis. Per-key direct color. A short refresh holds direct mode, and nothing is saved.
- Fnatic Streak, miniStreak, and Streak65. Per-key direct color on the Streak and miniStreak. The Streak65 report carries the first LED. A keepalive holds direct mode, and nothing is saved.
- Gigabyte Aorus 15, 16, and 17 laptop keyboard and backlight. The keyboard writes the 101-key custom frame. The backlight uses the seven-color palette, and black turns the brightness off. An unchanged frame is not written again.
- Realtek RTL9201, RTL9210, and RTL9220 bridge strips. Direct color for the LEDs the bridge reports. Closing the device drops software control. Nothing is saved.
- Epomaker TH80 Pro, wired and wireless, and the Attack Shark K86. One always-on color. The keyboard stores it, so an unchanged color is not written again. A 3151:4015 board whose name says Akko is left alone.
- Glorious Model O, Model D, and the Everest GT-100. One static color, stored by the mouse as red, blue, green. An unchanged color is not written again.

### Fixed

- HyperX Alloy Origins, Origins 60, and Origins 65. LED counts and the Origins blank-key list now match OpenRGB, and the last frame is repeated so direct color stays on. Nothing is saved.

The [device gap list](docs/device-gaps.md) now covers 151 of 268 OpenRGB USB families and 988 of 1124 named models. The next family is Corsair Void. The ASUS ROG Claymore is still the one missing model inside a family halo-iro already handles.

## 1.1.2 (2026-12-18)

See the [v1.1.2 release notes](docs/release-v1.1.2.md).

### Added

- GaiZhongGai keyboards, keypads, the dial, the light board and both RGB hubs (9 models). Colors are GRB and are not saved. Closing the device restores its own effect. The numpads and the dial only expose the LEDs that are actually sent.
- Logitech Lightspeed wireless mice and the Powerplay mat (9 models). Each light is its own zone. Feature page 0x8070 is direct and is not saved. Feature page 0x8071 keeps OpenRGB's persistence bit, so that page stays in Static Only and an unchanged color is not written again.
- Areson mice sold as Redragon and ZET GAMING (8 models). One static color. The mouse saves it, so an unchanged color is not written again.
- Lenovo Legion and IdeaPad four-zone keyboards (8 models). Direct color only, four zones left to right. Nothing is saved.
- ASUS Aura monitor backlights (7 models). Three LEDs, sent as red, blue, then green. The XG279Q uses a different address. Nothing is saved.
- Newer ASUS ROG monitors and the Aura monitor light bar (7 models). The LED count is read from the monitor. Direct color only, and nothing is saved.
- Lenovo Legion keyboards from generation 7 through 10 (7 models). Direct color per key, plus the neon strip and, on some models, the logo and vents. Generation 10 repeats the direct-mode command before each frame. The Legion 5 Gen 10 has no direct mode, so its colors are static and an unchanged frame is not written again.
- A4Tech Bloody mice and the MP 50RS mouse pad (5 models). Direct color, placed by each model's LED slot. Nothing is saved.
- Cooler Master MM530, MM720, and MM730. Direct color for the wheel, the buttons on the MM530, and the logo. Nothing is saved.
- Cooler Master MM711. Direct color for the wheel and the logo. The mouse saves it, so an unchanged frame is not written again.
- Cooler Master MM712. One logo LED. Direct mode is enabled first. The mouse saves the color, so an unchanged frame is not written again.
- Cooler Master MP750 Medium, Large, and XL. One static color. The pad saves it, so an unchanged color is not written again.
- Cooler Master RGB controller. Four ports, sent as Multiple mode. The controller saves them, so an unchanged frame is not written again.
- Cooler Master Radeon RX 6000 and RX 6900. One logo LED in direct mode. The RX 6900 also sends that color as its second colour. Nothing is saved.
- Cooler Master GM27-FQS and GM34-CWQ. 47-LED direct color. The monitor saves it, so an unchanged frame is not written again.
- Cooler Master GD160. Front and back, 96 LEDs each. The desk is reset on open, then software mode carries the color. It saves the color, so an unchanged frame is not written again.
- Cooler Master Small ARGB controller. The strip length is sent before the color, from 1 to 48 LEDs. The controller saves it, so an unchanged frame is not written again.
- Cooler Master MasterKeys Pro L, Pro S, and Pro L White. Per-key color. The Pro L White uses the Pro S map. The keyboard saves the colors, so an unchanged frame is not written again.
- Cooler Master CK351, CK721, CK721 LINE, and MK721, including the wireless dongles. Per-key color. Dongle reports are the shorter size and wait between packets. The keyboard saves the colors, so an unchanged frame is not written again.
- Cooler Master ARGB Gen 2 A1, A1 V2, and A1 Mini. Ports are discovered as Gen 1 or Gen 2. Direct color repeats every 40 ms, because the hub drops it when the reports stop. Closing the hub leaves realtime mode. Nothing is saved.
- Razer Kraken 7.1, 7.1 Chroma, 7.1 V2, and Ultimate. One static color. The original 7.1 only sends the effect byte. The headset saves the color, so an unchanged frame is not written again.
- Razer Kraken V3, V3 X, V3 HyperSense, Kitty V2 Pro, and Kitty Black Edition V2. Direct color, one LED on the V3 models and four on the Kitty editions. Nothing is saved.
- Razer Kraken V4 and Kitty V3 Pro, wired and wireless. Nine headset LEDs, plus one ear LED on the Kitty. Wireless reports set the wireless flag. Nothing is saved.
- Razer Hanbo Chroma. Pump and three fans, sent as green, red, blue after the direct-mode handshake. The cooler saves the colors, so an unchanged zone is not written again.
- Razer Chroma Addressable RGB Controller. Six resizable channels, up to 80 LEDs each. Channel lengths go out on the command interface and colors on the second interface. The controller saves the frame, so an unchanged frame is not written again.

### Fixed

- Corsair iCUE Link System Hub: it was sent Commander Core commands it does not understand. It now has its own protocol, shows one channel per attached fan, pump, or cooler with the right LED count, and returns to its own lighting when halo-iro closes. Not yet confirmed on hardware.
- Nollie hubs: the 16 and 32 channel models showed up with 8 channels, the one-channel models with 8, and color packets were malformed on the smaller hubs. Channel counts, channel order, and packets now follow OpenRGB for all 16 models. Not yet confirmed on hardware.

The [device gap list](docs/device-gaps.md) now covers 98 of 268 OpenRGB USB families and 888 of 1124 named models. The next family is Lenovo Legion USB. The ASUS ROG Claymore is still the one missing model inside a family halo-iro already handles.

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
