Version 1.1.2 adds the OpenRGB device ports that were still missing for ASUS monitors, Cooler Master, and Razer, and fixes the Nollie and Corsair iCUE Link hubs. Installed copies pick this up from the app when Auto updates is on.

### Which file should I download?

- **halo-iro-win-Setup.exe** installs halo-iro for your Windows account. Later versions install from the app. Leave **Auto updates** on.
- **halo-iro-v1.1.2-windows-x64-portable.zip** runs from an extracted folder. Keep both executables together and launch **halo-iro.exe**. Portable copies still need a new ZIP for the next version.

The other three files are for the updater. The Windows binaries are unsigned. Quit halo-iro from the tray before installing over an older copy, and keep a copy of your settings.

### What's new

- ASUS Aura monitor backlights (7 models) and the newer ROG monitors plus the Aura light bar (7 models). Direct color only.
- Cooler Master mice, mouse pads, the RGB controller, the RX 6000 and RX 6900, the GM27-FQS and GM34-CWQ, the GD160 desk, the Small ARGB controller, the MasterKeys Pro L, Pro S, and Pro L White, the CK351, CK721, CK721 LINE, and MK721, and the ARGB Gen 2 A1 hubs.
- Razer Kraken 7.1 through V4, including the Kitty editions, the Hanbo Chroma, and the Chroma Addressable RGB Controller.
- GaiZhongGai, Logitech Lightspeed, Areson, Lenovo four-zone, Lenovo Legion generations 7 through 10, and A4Tech Bloody.
- Corsair iCUE Link System Hub now uses its own protocol, one channel per attached device, and returns to its own lighting when halo-iro closes.
- Nollie 16 and 32 channel hubs no longer show up as 8 channels, and the smaller hubs get the right color packets.

These new device drivers appear only while **Settings > Experimental / unverified devices** is on. The [device gap list](device-gaps.md) now covers 98 of 268 OpenRGB USB families and 888 of 1124 named models. The ASUS ROG Claymore is still unsupported.

If a device is missing, tell us its model and what you tried. **About > Copy Diagnostics** gives you a report to review before posting.

[fahim-dskun](https://github.com/fahim-dskun) and [iimochiko](https://github.com/iimochiko)
