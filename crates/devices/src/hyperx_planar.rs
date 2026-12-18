//! HyperX Alloy Origins and Alloy Origins 60/65.
//!
//! OpenRGB `HyperXAlloyOriginsController` and `HyperXAlloyOrigins60and65Controller`
//! (`DetectHyperXAlloyOrigins`, `DetectHyperXAlloyOrigins60and65`). Both are 65-byte
//! feature reports. The init report is `04 F2` with the packet count at byte 9.
//! Each color is `81 R G B`, at most 16 per report. Origins inserts a black LED at
//! fixed indexes before sending nine reports. The 60 and 65 send their keys in order
//! across five reports. A partial last report does not fill the unused slots, and a
//! report past the end of the color list carries one black LED.
//!
//! Direct color is dropped when the reports stop, so a thread repeats the last frame
//! after 50 ms. Nothing is written to flash.

use crate::plugin_loader::{DevicePluginManifest, PluginProtocol};
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DETECT_ORIGINS: &str = "DetectHyperXAlloyOrigins";
pub const DETECT_ORIGINS_60_65: &str = "DetectHyperXAlloyOrigins60and65";

const ORIGINS_SKIPS: &[usize] = &[
    23, 29, 41, 47, 59, 70, 71, 87, 88, 93, 99, 100, 102, 108, 113, 114, 120, 123, 124,
];

#[derive(Clone, Copy)]
struct BuiltinHyperxModel {
    vid: u16,
    pid: u16,
    name: &'static str,
    packets: u8,
    led_count: usize,
    skips: &'static [usize],
}

const BUILTIN_MODELS: &[BuiltinHyperxModel] = &[
    BuiltinHyperxModel {
        vid: 0x0951,
        pid: 0x16e5,
        name: "HyperX Alloy Origins",
        packets: 9,
        led_count: 107,
        skips: ORIGINS_SKIPS,
    },
    BuiltinHyperxModel {
        vid: 0x03f0,
        pid: 0x0591,
        name: "HyperX Alloy Origins",
        packets: 9,
        led_count: 107,
        skips: ORIGINS_SKIPS,
    },
    BuiltinHyperxModel {
        vid: 0x0951,
        pid: 0x1734,
        name: "HyperX Alloy Origins 60",
        packets: 5,
        led_count: 71,
        skips: &[],
    },
    BuiltinHyperxModel {
        vid: 0x03f0,
        pid: 0x0c8e,
        name: "HyperX Alloy Origins 60",
        packets: 5,
        led_count: 71,
        skips: &[],
    },
    BuiltinHyperxModel {
        vid: 0x03f0,
        pid: 0x038f,
        name: "HyperX Alloy Origins 65",
        packets: 5,
        led_count: 77,
        skips: &[],
    },
];

enum SendMode {
    /// Plugin layouts keep the packed 16-color reports.
    Slots { chunks: u8, wire: Vec<u16> },
    /// OpenRGB Origins / 60 / 65 direct mode.
    Direct {
        packets: u8,
        skips: &'static [usize],
    },
}

struct PlanarState {
    handle: HidDevice,
    mode: SendMode,
    last: Option<Vec<Color>>,
    sent: Instant,
}

pub struct HyperxPlanarKeyboard {
    shared: Arc<Mutex<PlanarState>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    positions: Vec<Point2D>,
    descriptor: DeviceDescriptor,
}

fn io_err(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(e.to_string())
}

pub fn build_planar_reports(chunks: u8, wire_indices: &[u16], leds: &[Color]) -> Vec<[u8; 65]> {
    let total_slots = usize::from(chunks) * 16;
    let mut slots = vec![Color::BLACK; total_slots];
    for (i, &c) in leds.iter().enumerate() {
        let slot = wire_indices.get(i).copied().unwrap_or(i as u16) as usize;
        if slot < total_slots {
            slots[slot] = c;
        }
    }

    let mut reports = Vec::with_capacity(1 + usize::from(chunks));
    let mut init = [0u8; 65];
    init[1] = 0x04;
    init[2] = 0xf2;
    init[9] = chunks;
    reports.push(init);

    for chunk in slots.chunks(16) {
        let mut pkt = [0u8; 65];
        for (j, c) in chunk.iter().enumerate() {
            let off = 1 + j * 4;
            pkt[off] = 0x81;
            pkt[off + 1] = c.r;
            pkt[off + 2] = c.g;
            pkt[off + 3] = c.b;
        }
        reports.push(pkt);
    }
    reports
}

/// Origins direct reports. Blacks are inserted at `skips` first. Each report holds
/// at most 16 colors, and a report with nothing left sends a single black LED.
pub fn origins_direct_reports(packets: u8, skips: &[usize], leds: &[Color]) -> Vec<[u8; 65]> {
    let mut colors = leds.to_vec();
    for &skip in skips {
        if skip <= colors.len() {
            colors.insert(skip, Color::BLACK);
        }
    }
    let mut reports = Vec::with_capacity(1 + usize::from(packets));
    let mut init = [0u8; 65];
    init[1] = 0x04;
    init[2] = 0xF2;
    init[9] = packets;
    reports.push(init);

    let mut sent = 0usize;
    for _ in 0..packets {
        let mut pkt = [0u8; 65];
        let count = if colors.len().saturating_sub(sent) > 16 {
            16
        } else if sent < colors.len() {
            colors.len() - sent
        } else {
            1
        };
        for i in 0..count {
            let color = colors.get(sent + i).copied().unwrap_or(Color::BLACK);
            let off = 1 + i * 4;
            pkt[off] = 0x81;
            pkt[off + 1] = color.r;
            pkt[off + 2] = color.g;
            pkt[off + 3] = color.b;
        }
        if sent < colors.len() {
            sent += count;
        }
        reports.push(pkt);
    }
    reports
}

fn transmit(state: &mut PlanarState, leds: &[Color]) -> Result<(), DeviceError> {
    let reports = match &state.mode {
        SendMode::Slots { chunks, wire } => build_planar_reports(*chunks, wire, leds),
        SendMode::Direct { packets, skips } => origins_direct_reports(*packets, skips, leds),
    };
    for pkt in reports {
        state.handle.send_feature_report(&pkt).map_err(io_err)?;
    }
    state.last = Some(leds.to_vec());
    state.sent = Instant::now();
    Ok(())
}

fn keepalive(shared: &Mutex<PlanarState>, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
        let Ok(mut state) = shared.lock() else {
            return;
        };
        let Some(frame) = state.last.clone() else {
            continue;
        };
        if state.sent.elapsed() < Duration::from_millis(50) {
            continue;
        }
        if let Err(err) = transmit(&mut state, &frame) {
            eprintln!("HyperX planar keepalive: {err}");
        }
    }
}

impl RgbDevice for HyperxPlanarKeyboard {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        Some(info.default_led_count)
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let mut state = self.shared.lock().map_err(io_err)?;
        transmit(&mut state, leds)
    }
}

impl Drop for HyperxPlanarKeyboard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn discover(
    api: &HidApi,
    yielded: &impl Fn(u16, u16) -> bool,
    claimed: &mut Vec<String>,
    plugins: &[DevicePluginManifest],
    out: &mut Vec<Box<dyn RgbDevice>>,
) {
    let mut seen: HashSet<(u16, u16)> = HashSet::new();

    for info in api.device_list() {
        let (vid, pid) = (info.vendor_id(), info.product_id());
        if yielded(vid, pid) || seen.contains(&(vid, pid)) {
            continue;
        }

        let plugin_match = plugins.iter().find(|p| {
            p.protocol == PluginProtocol::HyperxPlanar
                && p.vid_u16() == Some(vid)
                && p.pid_u16() == Some(pid)
                && p.matches_interface(info.interface_number(), info.usage_page(), info.usage())
        });
        let builtin = BUILTIN_MODELS
            .iter()
            .find(|m| info.interface_number() == 3 && (m.vid, m.pid) == (vid, pid));

        let (name, vendor, led_count, mode, positions, sync_mode) = if let Some(p) = plugin_match {
            let n = p.led_count();
            let max_slot = p.wire_indices.iter().copied().max().unwrap_or(127) as usize + 1;
            let chunks = (max_slot.div_ceil(16)).clamp(5, 9) as u8;
            (
                p.name.clone(),
                p.vendor.clone(),
                n,
                SendMode::Slots {
                    chunks,
                    wire: if p.wire_indices.len() == n {
                        p.wire_indices.clone()
                    } else {
                        (0..n as u16).collect()
                    },
                },
                p.normalized_positions(),
                p.sync_mode.unwrap_or(DeviceSyncMode::FullDynamic),
            )
        } else if let Some(b) = builtin {
            (
                b.name.to_string(),
                "HyperX".to_string(),
                b.led_count,
                SendMode::Direct {
                    packets: b.packets,
                    skips: b.skips,
                },
                vec![],
                DeviceSyncMode::FullDynamic,
            )
        } else {
            continue;
        };

        let Ok(handle) = info.open_device(api) else {
            continue;
        };
        seen.insert((vid, pid));
        claimed.push(format!("{vid:04x}:{pid:04x}"));
        let shared = Arc::new(Mutex::new(PlanarState {
            handle,
            mode,
            last: None,
            sent: Instant::now(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
            std::thread::spawn(move || keepalive(&shared, &stop))
        };
        out.push(Box::new(HyperxPlanarKeyboard {
            shared,
            stop,
            worker: Some(worker),
            positions,
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: sync_mode,
                id: format!("hyperx-{vid:04x}-{pid:04x}"),
                vendor,
                model: name.clone(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: true,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: sync_mode,
                    hardware_label: format!("{name} Keys"),
                    default_led_count: led_count,
                    max_led_count: led_count,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planar_reports_pack_init_and_key_slots() {
        let reports = build_planar_reports(
            5,
            &[0, 17],
            &[Color::new(10, 20, 30), Color::new(40, 50, 60)],
        );
        assert_eq!(reports.len(), 6);
        assert_eq!(reports[0][1..10], [0x04, 0xf2, 0, 0, 0, 0, 0, 0, 5]);
        assert_eq!(reports[1][1..5], [0x81, 10, 20, 30]);
        assert_eq!(reports[2][5..9], [0x81, 40, 50, 60]);
    }

    #[test]
    fn origins_inserts_the_skip_indexes() {
        let mut leds = vec![Color::new(1, 2, 3); 107];
        leds[0] = Color::new(9, 8, 7);
        let reports = origins_direct_reports(9, ORIGINS_SKIPS, &leds);
        assert_eq!(reports.len(), 10);
        assert_eq!(reports[0][9], 9);
        assert_eq!(reports[1][1..5], [0x81, 9, 8, 7]);
        // Skip 23 is the 8th color of the second color report, and it is black.
        assert_eq!(reports[2][1 + 7 * 4..5 + 7 * 4], [0x81, 0, 0, 0]);
        // 107 colors plus 19 blanks is 126. Report 8 carries the last 14, report 9 one black.
        assert_eq!(reports[8][1 + 13 * 4], 0x81);
        assert_eq!(reports[8][1 + 14 * 4], 0);
        assert_eq!(reports[9][1..5], [0x81, 0, 0, 0]);
        assert_eq!(reports[9][5], 0);
    }

    #[test]
    fn origins_60_sends_five_partial_reports() {
        let reports = origins_direct_reports(5, &[], &[Color::new(4, 5, 6); 71]);
        assert_eq!(reports.len(), 6);
        assert_eq!(reports[0][9], 5);
        assert_eq!(reports[5][1 + 6 * 4], 0x81);
        assert_eq!(reports[5][1 + 7 * 4], 0);
    }

    #[test]
    fn detector_names_match_openrgb() {
        assert_eq!(DETECT_ORIGINS, "DetectHyperXAlloyOrigins");
        assert_eq!(DETECT_ORIGINS_60_65, "DetectHyperXAlloyOrigins60and65");
        let origins: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECT_ORIGINS)
            .collect();
        let compact: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECT_ORIGINS_60_65)
            .collect();
        assert_eq!(origins.len(), 4);
        assert_eq!(compact.len(), 6);
        for row in origins.iter().chain(compact.iter()) {
            assert!(
                BUILTIN_MODELS
                    .iter()
                    .any(|model| model.vid == row.0 as u16 && model.pid == row.1 as u16),
                "{:#06x}:{:#06x}",
                row.0,
                row.1
            );
        }
    }
}
