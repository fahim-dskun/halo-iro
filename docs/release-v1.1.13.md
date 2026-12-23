This Windows beta makes Yeelight bulbs keep up with effects and lets plugin files drive more devices.

- Yeelight bulbs follow effects smoothly instead of changing about once a second. This is confirmed on a Yeelight 1S. LAN Control must be on in the Yeelight app.
- Yeelight bulbs turn off for black instead of keeping their last color.
- Plugin files now work for QMK and VIA keyboards, Razer Chroma matrix devices, and MSI or PNY RTX 50-series cards. If a Razer device lights up wrong, a plugin file can set its grid size and transaction ID. See [device plugin files](https://github.com/fahim-dskun/halo-iro/blob/main/docs/device-plugins.md).
- Plugin files with a mistake are skipped, and the diagnostics show why.

Windows Firewall may ask about halo-iro when you use a Yeelight bulb. Allow it on private networks, because the bulb connects back to your PC. If it's blocked, the bulb still works but changes color more slowly.

The new plugin protocols haven't been confirmed on hardware yet. Please [open an issue](https://github.com/fahim-dskun/halo-iro/issues) if your device doesn't behave.

**Installed copies** with **Settings > Updates > Opt-in for beta updates** can check for updates. For a new install, use **halo-iro-win-Setup.exe**.

**Portable copies** should extract **halo-iro-v1.1.13-windows-x64-portable.zip** into a fresh folder. Keep both executables and the engine folder together. The other three files are for the updater. Windows binaries are unsigned.
