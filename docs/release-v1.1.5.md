This Windows beta restores motherboard lighting on MSI boards that use the common `0DB0:0076` controller and the older 185-byte Mystic Light report.

- X670E GAMING PLUS WIFI and the other common-PID boards in that group show JRGB and the ARGB headers again. The 1.1.4 probe treated every one of those boards as an 800-series controller, so those headers never opened.
- MSI 800-series boards still use the newer header path when the older report is not returned.
- Each restored header is still one color. Addressable fans on an ARGB header share that header color.

**Installed copies** with **Settings > Updates > Opt-in for beta updates** can check for updates. For a new install, use **halo-iro-win-Setup.exe**.

**Portable copies** should extract **halo-iro-v1.1.5-windows-x64-portable.zip** into a fresh folder. Keep both executables and the engine folder together. The other three files are for the updater. Windows binaries are unsigned.
