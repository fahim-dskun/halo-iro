Version 1.1 adds experimental keyboard, mouse and fan drivers, and installs later versions from the app.

### Which file should I download?

- **halo-iro-win-Setup.exe** installs halo-iro for your Windows account. Later versions install from the app. Leave **Auto updates** on.
- **halo-iro-v1.1.0-windows-x64-portable.zip** runs from an extracted folder. Keep both executables together and launch **halo-iro.exe**. Portable copies still need a new ZIP for the next version.

The other three files are for the updater. The Windows binaries are unsigned. Quit halo-iro from the tray before installing over an older copy, and keep a copy of your settings.

### What's new

- Installed copies check GitHub Releases on their own. An open window offers **Update and restart**. In the tray, halo-iro installs the checked package and restarts. **Settings > Updates** can check manually or include prereleases.
- Experimental USB drivers, from OpenRGB's protocol notes and not yet confirmed on hardware:
  - Corsair keyboards, mice, the MM800 and the ST100 (37 models). Corsair V2 hardware (27) and software mode (15), including the K100 and the Slipstream receiver.
  - Cooler Master V2 keyboards (15), EVision keyboards (14), Cherry MX Board, G80 and MV Board (25), and Redragon mice (12).
  - ASUS ROG and TUF mice (42) and keyboards (28). The ROG Claymore is not supported yet.
  - Thermaltake Riing fan controllers (51), Corsair Hydro Platinum, Pro XT and Elite coolers (13), and DRGB controllers (32).
- NZXT Hue 2 family controllers are detected again, including Smart Device V2 and Kraken X3, and their color reports match the controller.
- Start with Windows stays on by default, including the administrator sign-in task used for RAM lighting. RAM discovery waits for PawnIO to finish starting.

These new device drivers appear only while **Settings > Experimental / unverified devices** is on.

If a device is missing, tell us its model and what you tried. **About > Copy Diagnostics** gives you a report to review before posting.

[fahim-dskun](https://github.com/fahim-dskun) and [iimochiko](https://github.com/iimochiko)
