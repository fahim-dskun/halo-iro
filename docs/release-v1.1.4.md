This Windows beta looks for more lighting devices automatically. The built-in drivers get first choice. The Extended Hardware Engine checks for additional controllers and runs locally.

- At startup, halo-iro checks for competing lighting apps and Windows Dynamic Lighting. You can close the apps, open Windows Settings or continue without changing anything. Automatic closing is off by default.
- On supported single-zone MSI graphics cards, open Device Studio and choose **Hardware Effect**. Try Rainbow, Gradient, Whirling, Breathing or Stacking. Choose **Live Canvas Sync** to return to the scene.
- This build adds MSI 800-series header support, checks for paired HS80 headsets and filters out several devices without lighting.
- Settings now uses two columns. If something is missing, copy diagnostics and review the report before sharing it. The new hardware paths still need testing on physical devices.

**Installed copies** can turn on **Settings > Updates > Opt-in for beta updates** and check for updates. For a new install, use **halo-iro-win-Setup.exe**.

**Portable copies** should extract **halo-iro-v1.1.4-windows-x64-portable.zip** into a fresh folder. Keep both executables and the engine folder together. The other three files are for the updater. Windows binaries are unsigned.
