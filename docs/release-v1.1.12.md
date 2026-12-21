This Windows beta fixes Corsair RAM colors, still colors that dropped out, and several devices that didn't light up.

- Corsair Vengeance and Dominator RAM changes color. This is confirmed on Vengeance DDR5. RAM lighting needs PawnIO.
- Lian Li Uni Hub and Strimer L Connect, Corsair Commander Core, Cooler Master ARGB, SteelSeries devices other than the Rival 3, and the two legacy Wooting keyboards now use the extended engine. Keep **Extended Hardware Engine** on in Settings for these.
- Still colors stay on for Corsair Lighting Node and Commander Pro, the LG 27GN950-B, WLED, DDP and E1.31.
- Yeelight, Philips Hue, Nanoleaf, Elgato and TP-Link Kasa lights no longer miss the last color after quick changes.
- Look up your hardware in the new [supported devices list](https://github.com/fahim-dskun/halo-iro/blob/main/docs/supported-devices.md).

Apart from the Vengeance DDR5 fix, these changes haven't been confirmed on hardware yet. Please [open an issue](https://github.com/fahim-dskun/halo-iro/issues) if your device doesn't behave.

**Installed copies** with **Settings > Updates > Opt-in for beta updates** can check for updates. For a new install, use **halo-iro-win-Setup.exe**.

**Portable copies** should extract **halo-iro-v1.1.12-windows-x64-portable.zip** into a fresh folder. Keep both executables and the engine folder together. The other three files are for the updater. Windows binaries are unsigned.
