<p align="center">
  <img src="docs/assets/readme-hero.png" alt="halo-iro" width="820" />
</p>
<p align="center">
  <a href="https://github.com/fahim-dskun/halo-iro/releases"><img alt="Download for Windows" src="https://img.shields.io/badge/Download-Windows_x64-346358?style=flat-square" /></a>
  <a href="https://github.com/fahim-dskun/halo-iro/releases/tag/v1.1.12"><img alt="Release v1.1.12" src="https://img.shields.io/badge/Release-v1.1.12-795D81?style=flat-square" /></a>
  <a href="LICENSE"><img alt="License GPLv3" src="https://img.shields.io/badge/License-GPLv3-945B44?style=flat-square" /></a>
  <img alt="Platform Windows" src="https://img.shields.io/badge/Platform-Windows-38567D?style=flat-square" />
</p>

# halo-iro v1.1.12 (beta)

To try this build, turn on **Opt-in for beta updates** under **Settings > Updates**. Stable users stay on the regular release channel.

halo-iro controls RGB lighting on Windows. You can run one wave across a keyboard, a row of fans and a strip behind your desk, then leave the keyboard a steady white for typing. The background app keeps the lights running when you close the window.

[Getting started](#getting-started) · [Changelog](CHANGELOG.md) · [Hardware](#hardware) · [Updates](#updates) · [Build on Windows](#build-on-windows) · [Report a problem](#report-a-problem)

![Home with device brightness controls, pinned presets and an editable palette](docs/screenshots/home.png)

The screenshots use the app's sample devices. Your list depends on the controllers Windows can see.

## Getting started

1. Download **halo-iro-win-Setup.exe** from [GitHub Releases](https://github.com/fahim-dskun/halo-iro/releases). For a portable copy, extract the entire ZIP and run **halo-iro.exe**. Keep **halo-iro-daemon.exe** and the **engine** folder beside it. The Windows binaries are unsigned.
2. In **Settings**, open **Guided Device Setup**. Select a channel to light it cyan. Give it a name, choose its shape and hide any unused headers.
3. Set the LED count so the last LED on a strip lights up red. If three fans share a mirrored hub, count the LEDs on one fan. The hub sends the same signal to all three.
4. Pick a preset on **Home**. Use the brightness control on a device card to dim just that device. Lock it to keep it out of accidental edits.

## Scenes and presets

On **Home**, pin the presets you use most and collapse sections you rarely open. Right-click a preset to customize its palette, share it or restore a factory preset. Click a swatch to change a color while the animation keeps playing.

Try **Music** with Spectrum or Bass Pulse for audio from Windows playback. **Screen Glow** follows your display and can tint the sampled colors. Other effects include Halo Iro, Halo Iro V2, RGB, Pastel Diffusion, Spectrum Wave, Neon Shift, Starlight, Plasma Flow, Fire Ember and Digital Rain. Save your own combinations as profiles.

### 2D Canvas

Drag, resize and rotate devices to match their positions on your desk. Use the Casing and Peripherals tabs to work on a smaller group. Snap to the grid, fit the layout in view or unlock the bounds to pan freely. Adjust the backdrop separately from the brightness of your LEDs.

![2D Canvas in Forest Grove with a fan, graphics card and memory](docs/screenshots/canvas.png)

### Device Studio

Open a device from Home or double-click it on the canvas. Paint individual LEDs with a brush or a hex color. Box select fills a region, Mirror repeats a stroke and Gradient Fill blends two colors. Use the eyedropper to sample an LED. Undo and redo work across strokes and fills. **Follow scene** brings the device back into the current effect.

![Painting a 12-LED case fan in Device Studio](docs/screenshots/studio.png)

### Color Calibration

If a strip looks pink when the rest of your setup looks white, select that strip and pick **Pure White**. Lower its red channel until the colors match. The correction applies to that device across presets and effects. Calibration also works with supported Bluetooth strips.

![Color Calibration in Slate Dusk with reference colors and RGB adjustments](docs/screenshots/calibration.png)

## Room lights and networking

- **Bluetooth** scans for compatible Lotus Lantern, DuoCo and HappyLighting strips. Close the phone app if a strip is busy. Blink to identify it, test the protocol and check the color order. Group strips, set a daily schedule or sync them with the PC. Hide keeps your settings. Remove forgets the strip and its group memberships.
- **Network lighting** supports WLED DRGB and WARLS, DDP, sACN/E1.31 and selected LAN devices from LIFX, WiZ, Govee, Yeelight, Elgato, Nanoleaf, Philips Hue and TP-Link Kasa. Scan looks for those lights on the local network. Hue and Nanoleaf still need a pairing token.
- The optional **local lighting SDK server** listens on `127.0.0.1:6742` for compatible apps on this PC. It's off by default.

## Hardware

The **Extended Hardware Engine** runs locally and is on by default. The native drivers check first. If you only want those drivers, turn the engine off in Settings. Hardware support varies by model and firmware.

For a compatible MSI GPU, open **Device Studio > Hardware Effect** to run an animation on the card. Use **Live Canvas Sync** to follow your scene again.

At startup, **Smart Conflict Guard** checks for other RGB apps and Windows Dynamic Lighting. **Force Close** stops detected apps and services, then rescans your devices. Save your work first. Automatic closing is off by default. You can change both startup options in Settings.

| Device | What to expect |
| --- | --- |
| Motherboards, ARGB headers, fans, coolers and strips | The controller determines which zones you can address. Passive splitters mirror the signal. |
| Graphics cards | Drivers cover selected NVIDIA and AMD boards, including partner designs from MSI, ASUS, Gigabyte, EVGA, Zotac, Palit and PNY. Support depends on the lighting controller and board revision. |
| DDR4 and DDR5 memory | Supported modules use [PawnIO](https://github.com/namazso/PawnIO). RAM access is optional and requires administrator rights. You can enable it later in Settings. |
| Keyboards, mice and other USB devices | Includes selected HID peripherals, compatible QMK/VIA keyboards, Windows Dynamic Lighting devices and per-key boards such as the DrunkDeer A75, Roccat and Turtle Beach Vulcan keyboards, the MCHOSE Mix 87-III, and the MCHOSE Ace 68 Turbo 16K. The Corsair HS80 RGB Wireless lights over the USB cable or the receiver while experimental devices are on. Generic VIA boards start in Static Only. If the keys stay dark, try the backlight toggle. |

Look up your model in the [supported devices list](docs/supported-devices.md), which also marks what has been confirmed on real hardware. The [device gap list](docs/device-gaps.md) shows the USB families that halo-iro doesn't support yet. A catalog match alone doesn't guarantee control. Single-zone hardware shows one color. Keep **Static Only** on for devices that flicker or write changes to onboard memory. Settings also lets you disable experimental devices.

**Smart Conflict Guard** lists other RGB programs that might be using the same hardware. You can yield a USB device, ask the other program to close or ignore a match. See the [hardware notes](docs/HARDWARE_PLAYBOOK.md) for probe details and protocol references. The daemon also reads [device plugin files](docs/device-plugins.md) from `%APPDATA%\halo-iro\plugins`, which add layouts for QMK keyboards, Razer devices and MSI or PNY graphics cards.

## Everyday controls

- **Appearance** has 14 themes, including Forest Grove, Retro CRT, Cotton Candy and Umber & Driftwood. UI sounds are optional.
- Press **Ctrl+Alt+L** to toggle lighting or **Ctrl+Alt+P** to cycle profiles. halo-iro starts with Windows by default, in the tray and with administrator rights, so RAM lighting works without a UAC prompt at sign-in. Windows asks once to set this up. You can schedule profile changes, dim idle lights and turn them off on lock or sleep.
- **Quit** in the tray can hand animations to supported controllers. Switch off **Keep hardware animating on quit** if you prefer. The controller's built-in effect may look different.
- **Settings > Import, export & backup** saves a full backup or just the categories you choose. Use a preset share link to send a single look. Full backups can contain network tokens. Review the [transfer guide](docs/preset-transfer.md) before sharing.

## Updates

The installer uses Velopack. **Auto updates** is on by default. While the window is open, halo-iro offers the new version and installs it when you choose **Update and restart**. While the window is closed or hidden in the tray, it downloads the checked package and restarts on its own. The app checks GitHub Releases, verifies the full package, stops the lighting daemon and restarts after installation. Your configuration lives in `%APPDATA%\halo-iro\config.toml`.

Use **Settings > Updates > Check for updates** for a manual check. Stable releases are the default. Turn on **Opt-in for beta updates** to include GitHub prereleases. Portable users can check for a new version, quit from the tray and extract the new ZIP into a fresh folder.

Private releases require repository access. For private builds, the updater can read a read-only GitHub token from the process environment variable `HALO_IRO_GITHUB_TOKEN`. Never put a token in a shared file or installer.

## Build on Windows

Install stable Rust for MSVC, the Visual Studio C++ build tools and Windows SDK, WebView2, and Node.js 22.13 or newer with npm. Run these commands from the repository root in PowerShell.

```powershell
cargo fmt --check
cargo test --workspace
cargo clippy --workspace --all-targets
Set-Location ui
npm ci
npm test
npm run build
Set-Location src-tauri
cargo check
cargo test --lib
Set-Location ..
npm run tauri build -- --no-bundle
Set-Location ..
```

If a deeply nested checkout fails to link with `LNK1104`, set `$env:CARGO_TARGET_DIR = "C:\t"` (or another short folder) before building. The daemon then builds into its `daemon` subfolder. The Tauri build stages the daemon alongside the app in `ui\src-tauri\target\release`. For release packaging, install the .NET 8 SDK, run `dotnet tool install --global vpk --version 1.2.161`, then run `.\tools\package-release.ps1`. See the [architecture notes](docs/ARCHITECTURE.md) for the process and update lifecycle.

## Report a problem

[Open an issue](https://github.com/fahim-dskun/halo-iro/issues) with your device model, the effect you tried and what happened. **About > Copy Diagnostics** copies a short report to the clipboard. Review it before posting.

Created by [fahim-dskun](https://github.com/fahim-dskun) and [iimochiko](https://github.com/iimochiko). Visit [dskun.dev](https://dskun.dev).

Released under the [GNU GPLv3 or later](LICENSE). The vendored Tauri single-instance plugin retains its MIT license.

<small>Extended hardware support uses [OpenRGB](https://codeberg.org/OpenRGB/OpenRGB/src/tag/release_1.1) (GPLv2+).</small>
