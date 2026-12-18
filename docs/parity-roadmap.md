# halo-iro Parity Roadmap (OpenRGB + SignalRGB Audit)

Last checked against the source on 2026-12-18, at v1.1.1 plus unreleased work. "Supported" means a driver exists in the code, not that it has been confirmed on hardware.

Baseline references audited:
- **OpenRGB (`OpenRGB-master`):** 204 controller modules (`931` PCI, `1204` HID, `10` I2C bindings in `crates/devices/src/generated_ids.rs`).
- **SignalRGB (`VortxEngine app-2.5.86`):** 480 plugin files across 68 brand folders, HTML5 Canvas shader effects, Screen Ambience presets, process conflict monitor, LAN discovery.
- **halo-iro (`v1.1.1`):** 11 Rust crates (`bus-nvapi`, `bus-pawnio`, `bus-hid`, `bus-lamparray`, `bus-ble`, `conflict-guard`, `core-types`, `effect-engine`, `devices`, `daemon`, `discovery-cli`) + React/Tauri v2 UI.

---

## 1. Device Support Matrix (Transport & Controller Families)

| Category / Transport | OpenRGB / SignalRGB Baseline | Current `halo-iro` Status | Priority & Target |
| :--- | :--- | :--- | :--- |
| **NVIDIA GPUs (I2C & Illum)** | MSI V1/V2/Blackwell/Lovelace, ASUS Aura/ENE, Gigabyte Fusion/Fusion2/Blackwell, EVGA GP102/Pascal/Turing/V3, Zotac Turing/V2/Blackwell, Palit V1/V2, Gainward, PNY Epic-X/Lovelace/Blackwell, Colorful Turing/iGame, Galax V1/V2, Manli, NVIDIA ClientIllum | **Supported:** MSI V1/V2/Blackwell, ASUS Aura/ENE, Gigabyte Fusion/Fusion2/Blackwell, EVGA Pascal/GP102/Turing/V3, Zotac Turing/V2/Blackwell, Palit, PNY Lovelace/Epic-X/Blackwell (41 LEDs), Colorful, Galax, Manli, NVIDIA ClientIllum. **Gap:** MSI Lovelace per-LED (`0x49`, 136-byte) | **Open:** MSI Lovelace per-LED |
| **AMD GPUs (ADLX / ADL I2C)** | Sapphire Nitro+ V1/V3, PowerColor Red Devil V1/V2, ASRock Polychrome GPU | **Supported:** Sapphire V1/V3, PowerColor V1/V2. **Gap:** ASRock GPUs (`DetectASRockGPUSMBusControllers`, 9 catalog rows) | **Open:** ASRock GPU I2C, needs hardware |
| **Intel GPUs** | Intel Arc A770 Limited Edition (`2516:01b5`) | **Supported:** 5 channels (`Fan 1/2`, `Backplate`, `Ring`, `Logo`, 91 LEDs) | Done |
| **SMBus RAM (`bus-pawnio`)** | ENE Aura DRAM (`0x70..=0x76`), Corsair Vengeance/Dominator/Titanium DDR4/DDR5, Kingston Fury DDR4/DDR5, Crucial Ballistix, HyperX Predator, Patriot Viper, Gigabyte Fusion 2 DRAM, ASRock Polychrome SMBus | **Supported:** All 8 controller families with mandatory `Global\Access_SMBUS.HTP.Method` mutex + DDR5 SPD `MR11` page preservation | Done |
| **Motherboards (USB & SMBus)** | ASUS Aura USB (`19AF` Gen2 + legacy `18xx..1BED`) + ENE SMBus (`0x40/0x4E/0x4F`), Gigabyte ITE (`048D:5702/5711/8297/8950`), MSI Mystic Light (64/185/761-byte USB + SMBus), ASRock Polychrome USB & SMBus | **Supported:** ASUS Aura USB + ENE SMBus, Gigabyte ITE legacy + X870 (`5711`), MSI Mystic Light USB, ASRock USB + SMBus. **Gap:** SMBus boards from MSI (`DetectMSIMysticLightSMBusControllers`), Gigabyte (`DetectGigabyteRGBFusionControllers`, `DetectGigabyteRGBFusion2SMBusControllers`) and EVGA (`DetectAcx30SMBusControllers`) | **Open:** MSI, Gigabyte and EVGA SMBus boards, need hardware |
| **ARGB / Fan Hubs (USB HID)** | Corsair LNP / Core / Commander Pro / Core / XT / iCUE Link, NZXT Hue 2 / Smart Device V1/V2 / Kraken, Nollie 8/16/32, Lian Li UNI HUB / Strimer / SL-Inf, Cooler Master Gen2/Small ARGB, Aqua Computer Farbwerk, Thermaltake Riing/LEDBOX | **Supported:** Corsair Lighting Node/Commander Pro/Commander Core/XT, NZXT Hue 2 family (including Smart Device V2 and Kraken X3/2024), Nollie, Lian Li UNI HUB/Strimer, Cooler Master ARGB, Thermaltake Riing/Quad/Trio, Corsair Hydro Platinum, DRGB. **Broken or partial:** the Corsair iCUE Link hub (`1b1c:0c3f`) is detected but sent 65-byte Commander Core packets, while OpenRGB uses a separate 513-byte protocol. Nollie 16 and 32 channel hubs (`4716`, `4714`, `2a16`, `2a32`) are treated as 8 channels because the PID match does not list them. **Gap:** Lian Li GA II Trinity (`0416:7371/7373`), Aqua Computer Farbwerk, Thermaltake LEDBOX | **Open:** iCUE Link protocol, Nollie channel counts, then the gaps |
| **Keyboards & Peripherals (USB HID)** | Razer Chroma (Matrix + Single-zone + ARGB), Logitech HID++ & Legacy `8080`, SteelSeries Apex/Rival, Wooting v3, Sony DualSense/DS4, DrunkDeer A75, MCHOSE Ace 68 Turbo 16K and Mix 87-III, QMK/VIA/Keychron Per-Key/VialRGB/OpenRGB, HyperX Planar (`04 F2` / `A8`), Corsair Bragi/Legacy, Anne Pro 2, Roccat/Turtle Beach | **Supported:** Razer, Logitech HID++, SteelSeries, Wooting, DualSense/DS4, DrunkDeer A75, HyperX Alloy Origins/Elite 2 planar keyboards, MCHOSE Ace 68 Turbo 16K and Mix 87-III, QMK/VIA/Keychron/VialRGB, Windows LampArray. **Experimental ports from OpenRGB:** Corsair peripherals and V2, ASUS mice and keyboards, Cherry, Redragon, EVision, Cooler Master, Roccat/Turtle Beach Vulcan and others; the [changelog](../CHANGELOG.md) lists each one. **Gap:** Anne Pro 2, ASUS ROG Claymore, and the families in the [device gap list](device-gaps.md) | **Ongoing:** port from the device gap list |
| **Smart / Network & BLE** | WLED (DRGB/WARLS/DDP), E1.31 sACN, LIFX, Philips Wiz, Govee LAN, Yeelight, Elgato Key Light/Strip, Nanoleaf, Philips Hue, TP-Link Kasa, WinRT BLE ELK-BLEDOM/Govee/SP110E | **Supported:** all 11 LAN protocols + BLE GATT strips. **Scan LAN** finds Wiz, Govee, Yeelight, LIFX, WLED and Nanoleaf. **Gap:** scanning for Elgato, Philips Hue and Kasa, which need a manual IP; Yeelight music mode, without which its command rate limit can stall fast effects | **Open:** Yeelight music mode, wider scanning |

---

## 2. Core Feature Parity Matrix

| Feature Area | OpenRGB / SignalRGB Capability | Current `halo-iro` Status | Action |
| :--- | :--- | :--- | :--- |
| **Async Bus Decoupling** | SignalRGB independent device threads (~28–60 FPS); OpenRGB SDK direct mode | **Implemented:** Per-device `DeviceWorkerHandle` threads with single-slot coalescing; GPU/SMBus never stall 60 FPS HID | Verified |
| **Data-Driven Device Plugins** | SignalRGB JS plugins with `[x, y]` grid coordinates + VID/PID/PCI binding | **Partial:** `%APPDATA%\halo-iro\plugins\*.json` loads and validates manifests, but only the `hyperx_planar` protocol drives a device. `qmk_via`, `razer_matrix`, `msi_blackwell` and `pny_blackwell` are accepted and then ignored | **Open:** connect the other four protocols |
| **Canvas & Zone Management** | Free pan/zoom, Canvas Lock toggle, Individual Device Lock, Mirror/Rotate/Scale, LED Count Calibration Wizard, Per-LED Brush/Fill/Gradient/Eyedropper, `Full Animation` vs `Static Only` | **Implemented:** Full parity across canvas, studio, lock toggles, calibration, and sync modes | Maintained |
| **Effect Library** | Built-in gradients, waves, stars, music, screen mirror, Neon Shift, Plasma, Fire/Ember, Digital Rain | **Implemented:** `HaloIro`, `HaloIroV2`, `PastelDiffusion`, `RainbowCycle`, `SpectrumWave`, `BreathingHalo`, `SolidColor`, `StaticColor`, `AuroraDrift`, `WarmCandle`, `Starlight`, `ColorShift`, `NeonShift`, `PlasmaFlow`, `FireEmber`, `DigitalRain`, `AmbientScreen`, `Music`, plus painted `CustomLeds` | Maintained |
| **Screen Ambience** | Real-time display grid sampling + Picture Modes (`Standard`, `Vivid`, `Cinema`), smoothing/blur | **Implemented:** DXGI/GDI capture grid, `Standard`/`Vivid`/`Cinema` picture modes, frame smoothing, static 5s ambient filter | Maintained |
| **Audio Visualizer** | WASAPI loopback multi-band reactive lighting (Bass Pulse & Spectrum) | **Implemented:** 8-band FFT + `sensitivity`, `bass_pulse`/`spectrum`, `rainbow`/`primary_secondary` | Maintained |
| **Conflict Detection** | Detect competing RGB engines & vendor bloatware, safe Pause/Yield/Ignore policies | **Implemented (17 rules):** includes Armoury Socket, L-Connect, MasterPlus+, Swarm, Wootility, PredatorSense and HYTE Nexus | Maintained |
| **Profiles, Scheduling & Tray** | Presets, time-of-day profile schedule, `--minimized` tray hide/teardown, onboard quit handoff | **Implemented:** TOML atomic config, profiles, scheduler, tray icon, suspend blackout, volatile onboard handoff, start with Windows on by default through an elevated sign-in task | Maintained |
| **OpenRGB SDK & CLI Parity** | `ORGB` TCP server v0–v6 (`127.0.0.1:6742`), headless CLI control | **Implemented:** TCP v0–v6 SDK server + `halo-iro-cli`, including the newer effects | Maintained |
| **Hardware Sensors / Fan Curves** | Out of lightweight RGB controller scope unless explicitly needed (keep daemon ~10–25 MB RAM) | **Out of scope** (keep minimal memory/CPU footprint per architectural goal) | Documented |

---

## 3. Execution Checklist
- [x] **Phase 1:** Repository-wide audit & `docs/parity-roadmap.md` created
- [x] **Phase 2:** PNY Blackwell 41-LED GPU, HyperX planar keyboards, LAN smart-light scanner, plugin manifest loader (`plugins/*.json`, HyperX planar only so far)
- [x] **Phase 3:** New effects (`NeonShift`, `PlasmaFlow`, `FireEmber`, `DigitalRain`), `AmbientScreen` picture modes, expanded `conflict-guard` rules, CLI + UI wiring + `discover_network_lights` Scan LAN button
- [x] **Phase 4:** Full workspace formatting/clippy/test verification, live RTX 5070 hardware test, release packaging into `release-out/`
- [ ] **Phase 5:** OpenRGB USB family ports, tracked in the [device gap list](device-gaps.md)
- [ ] **Phase 6:** Open items from the tables above: iCUE Link protocol, Nollie 16/32 channel counts, remaining plugin protocols, Yeelight music mode, SMBus motherboards, ASRock and MSI Lovelace GPUs
