# halo-iro Parity Roadmap (OpenRGB + SignalRGB Audit)

Baseline references audited:
- **OpenRGB (`OpenRGB-master`):** 204 controller modules (`931` PCI, `1204` HID, `10` I2C bindings in `crates/devices/src/generated_ids.rs`).
- **SignalRGB (`VortxEngine app-2.5.86`):** 480 plugin files across 68 brand folders, HTML5 Canvas shader effects, Screen Ambience presets, process conflict monitor, LAN discovery.
- **halo-iro (`v1.0`):** 11 Rust crates (`bus-nvapi`, `bus-pawnio`, `bus-hid`, `bus-lamparray`, `bus-ble`, `conflict-guard`, `core-types`, `effect-engine`, `devices`, `daemon`, `discovery-cli`) + React/Tauri v2 UI.

---

## 1. Device Support Matrix (Transport & Controller Families)

| Category / Transport | OpenRGB / SignalRGB Baseline | Current `halo-iro` Status | Priority & Target |
| :--- | :--- | :--- | :--- |
| **NVIDIA GPUs (I2C & Illum)** | MSI V1/V2/Blackwell/Lovelace, ASUS Aura/ENE, Gigabyte Fusion/Fusion2/Blackwell, EVGA GP102/Pascal/Turing/V3, Zotac Turing/V2/Blackwell, Palit V1/V2, Gainward, PNY Epic-X/Lovelace/Blackwell, Colorful Turing/iGame, Galax V1/V2, Manli, NVIDIA ClientIllum | **Supported:** MSI V1/V2/Blackwell (`6`/`15`/`23` LEDs), ASUS Aura/ENE, Gigabyte Fusion/Fusion2/Blackwell, EVGA, Zotac, Palit/PNY Epic-X/Lovelace, Colorful, Galax, Manli, NVIDIA FE. **Gap:** PNY Blackwell (`0x02`/`0x04` 41-LED dual-strand), MSI Lovelace (`0x49` 136-byte) | **Phase 2:** Add `PnyBlackwell` (41-LED dual-strand `[30, 13]` layout) & data-driven GPU plugin descriptors |
| **AMD GPUs (ADLX / ADL I2C)** | Sapphire Nitro+ V1/V3, PowerColor Red Devil V1/V2, ASRock Polychrome GPU | **Supported:** Sapphire V1/V3, PowerColor V1/V2. **Gap:** ASRock AMD/Intel GPU | **Backlog:** Hardware verification for ASRock GPU I2C |
| **Intel GPUs** | Intel Arc A770 Limited Edition (`2516:01b5`) | **Supported:** 5 channels (`Fan 1/2`, `Backplate`, `Ring`, `Logo`, 91 LEDs) | Done |
| **SMBus RAM (`bus-pawnio`)** | ENE Aura DRAM (`0x70..=0x76`), Corsair Vengeance/Dominator/Titanium DDR4/DDR5, Kingston Fury DDR4/DDR5, Crucial Ballistix, HyperX Predator, Patriot Viper, Gigabyte Fusion 2 DRAM, ASRock Polychrome SMBus | **Supported:** All 8 controller families with mandatory `Global\Access_SMBUS.HTP.Method` mutex + DDR5 SPD `MR11` page preservation | Done |
| **Motherboards (USB & SMBus)** | ASUS Aura USB (`19AF` Gen2 + legacy `18xx..1BED`) + ENE SMBus (`0x40/0x4E/0x4F`), Gigabyte ITE (`048D:5702/5711/8297/8950`), MSI Mystic Light (64/185/761-byte USB + SMBus), ASRock Polychrome USB & SMBus | **Supported:** ASUS Aura USB + ENE SMBus, Gigabyte ITE Legacy + X870 (`5711`), MSI USB (excl. SMBus-only MSIMysticLight), ASRock USB & SMBus | **Backlog:** MSI SMBus motherboard controller (pending SuperIO hardware validation) |
| **ARGB / Fan Hubs (USB HID)** | Corsair LNP / Core / Commander Pro / Core / XT / iCUE Link, NZXT Hue 2 / Smart Device V1/V2 / Kraken, Nollie 8/16/32, Lian Li UNI HUB / Strimer / SL-Inf, Cooler Master Gen2/Small ARGB, Aqua Computer Farbwerk, Thermaltake Riing/LEDBOX | **Supported:** Corsair LNP/Commander Core/XT, NZXT Hue 2, Nollie 8/16/32, Lian Li UNI HUB/Strimer, Cooler Master ARGB. **Gap:** Corsair iCUE Link (`0x0c00`+), NZXT Smart Device V2, Thermaltake Riing | **Phase 2:** Add extensible hub descriptor path + iCUE Link / NZXT Smart Device V2 IDs where safe |
| **Keyboards & Peripherals (USB HID)** | Razer Chroma (Matrix + Single-zone + ARGB), Logitech HID++ & Legacy `8080`, SteelSeries Apex/Rival, Wooting v3, Sony DualSense/DS4, DrunkDeer A75, MCHOSE Ace 68 Turbo 16K and Mix 87-III, QMK/VIA/Keychron Per-Key/VialRGB/OpenRGB, HyperX Planar (`04 F2` / `A8`), Corsair Bragi/Legacy, Anne Pro 2, Roccat/Turtle Beach | **Supported:** Razer, Logitech HID++, SteelSeries, Wooting, DualSense/DS4, DrunkDeer A75, Roccat and Turtle Beach Vulcan keyboards (14, experimental), MCHOSE Ace 68 Turbo 16K and Mix 87-III (experimental), QMK/VIA/Keychron Per-Key/VialRGB/OpenRGB, Windows LampArray. **Gap:** HyperX planar keyboards (`0951`/`03F0`), Data-driven user JSON layouts for SignalRGB-style LED grids | **Phase 2:** Add reusable HyperX planar driver (`0x04 0xF2` + 3 RGB planes) & SignalRGB-compatible JSON Plugin Descriptor Loader |
| **Smart / Network & BLE** | WLED (DRGB/WARLS/DDP), E1.31 sACN, LIFX, Philips Wiz, Govee LAN, Yeelight, Elgato Key Light/Strip, Nanoleaf, Philips Hue, TP-Link Kasa, WinRT BLE ELK-BLEDOM/Govee/SP110E | **Supported:** All 11 LAN protocols + BLE GATT strips. **Gap:** LAN auto-discovery (UDP broadcast / SSDP) to populate hosts without manual IP entry | **Phase 2/3:** Add `discover_network_lights` LAN scanner (Wiz, Govee, Yeelight, LIFX, WLED) + UI Scan button |

---

## 2. Core Feature Parity Matrix

| Feature Area | OpenRGB / SignalRGB Capability | Current `halo-iro` Status | Action |
| :--- | :--- | :--- | :--- |
| **Async Bus Decoupling** | SignalRGB independent device threads (~28–60 FPS); OpenRGB SDK direct mode | **Implemented:** Per-device `DeviceWorkerHandle` threads with single-slot coalescing; GPU/SMBus never stall 60 FPS HID | Verified |
| **Data-Driven Device Plugins** | SignalRGB JS plugins with `[x, y]` grid coordinates + VID/PID/PCI binding | **Missing** | **Phase 2:** `%APPDATA%\halo-iro\plugins\*.json` loader mapping coordinates + protocol families dynamically |
| **Canvas & Zone Management** | Free pan/zoom, Canvas Lock toggle, Individual Device Lock, Mirror/Rotate/Scale, LED Count Calibration Wizard, Per-LED Brush/Fill/Gradient/Eyedropper, `Full Animation` vs `Static Only` | **Implemented:** Full parity across canvas, studio, lock toggles, calibration, and sync modes | Maintained |
| **Effect Library** | Built-in gradients, waves, stars, music, screen mirror, Neon Shift, Plasma, Fire/Ember, Digital Rain | **Partial (12 effects):** `HaloIro`, `PastelDiffusion`, `RainbowCycle`, `SpectrumWave`, `BreathingHalo`, `SolidColor`, `StaticColor`, `AuroraDrift`, `WarmCandle`, `Starlight`, `ColorShift`, `AmbientScreen`, `Music`. **Gap:** Neon Shift, Plasma, Fire & Ember, Digital Rain | **Phase 3:** Implement all 4 in Rust (`effect-engine`) + TS (`effects.ts`) + CLI + Studio UI |
| **Screen Ambience** | Real-time display grid sampling + Picture Modes (`Standard`, `Vivid`, `Cinema`), smoothing/blur | **Partial:** Direct DXGI/GDI screen capture grid + static 5s ambient filter. **Gap:** Picture modes (`Standard`, `Vivid`, `Cinema`) & frame smoothing | **Phase 3:** Add `picture_mode` (`#[serde(default)]`) & smoothing in `AmbientScreen` |
| **Audio Visualizer** | WASAPI loopback multi-band reactive lighting (Bass Pulse & Spectrum) | **Implemented:** 8-band FFT + `sensitivity`, `bass_pulse`/`spectrum`, `rainbow`/`primary_secondary` | Maintained |
| **Conflict Detection** | Detect competing RGB engines & vendor bloatware, safe Pause/Yield/Ignore policies | **Partial (10 rules):** Missing `ArmourySocketServer`, `Lian Li L-Connect`, `Cooler Master MasterPlus`, `ROCCAT Swarm`, `Wootility`, `PredatorSense`, `HYTE Nexus` | **Phase 3:** Add missing vendor rules to `halo-conflict-guard` |
| **Profiles, Scheduling & Tray** | Presets, time-of-day profile schedule, `--minimized` tray hide/teardown, onboard quit handoff | **Implemented:** TOML atomic config, profiles, scheduler, tray icon, suspend blackout, volatile onboard handoff | Maintained |
| **OpenRGB SDK & CLI Parity** | `ORGB` TCP server v0–v6 (`127.0.0.1:6742`), headless CLI control | **Implemented:** TCP v0–v6 SDK server + `halo-iro-cli` | Phase 3: extend CLI mode list for new effects |
| **Hardware Sensors / Fan Curves** | Out of lightweight RGB controller scope unless explicitly needed (keep daemon ~10–25 MB RAM) | **Out of scope** (keep minimal memory/CPU footprint per architectural goal) | Documented |

---

## 3. Execution Checklist
- [x] **Phase 1:** Repository-wide audit & `docs/parity-roadmap.md` created
- [x] **Phase 2:** Data-driven plugin descriptor loader (`plugins/*.json`), PNY Blackwell 41-LED GPU, HyperX Planar USB HID keyboard family, LAN Smart-Light Auto-Discovery scanner
- [x] **Phase 3:** New effects (`NeonShift`, `PlasmaFlow`, `FireEmber`, `DigitalRain`), `AmbientScreen` picture modes, expanded `conflict-guard` rules, CLI + UI wiring + `discover_network_lights` Scan LAN button
- [x] **Phase 4:** Full workspace formatting/clippy/test verification, live RTX 5070 hardware test, release packaging into `release-out/`
