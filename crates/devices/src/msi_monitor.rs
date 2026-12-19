//! MSI monitor gaming controller.
//!
//! Reports follow OpenRGB `MSIMonitorController` (GPL-2.0-or-later).
//! A 64-byte query `01 B0` returns the layout version at reply byte
//! `03` when byte `01` is `5A`. Versions in the 0x72 table use a
//! 168-byte feature report. Byte `00` is `72`, and the control blocks
//! at bytes `01` and `0C` carry static mode `01`, the first color,
//! speed `00`, brightness `100`, and user palette `80`. Per-LED colors
//! start at byte `5F`. Right-to-left layouts reverse that array. Byte
//! `A7` stays `00` so the frame is not saved. Other versions use the
//! 78-byte `71` report. Mode `01` is at byte `0C`, nine placeholder
//! triples `FF 00 00` start at byte `17`, colors start at byte `32`,
//! and byte `4D` stays `00` in direct mode. Each feature write waits
//! 5 ms. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectMSIMonitorController";

const PIPE_IDLE: Duration = Duration::from_millis(5);
const LEGACY_LEDS: usize = 9;
const ARRAY_SLOTS: usize = 24;
const ARRAY_B: usize = 95;
const STORE_INDEX: usize = 167;

#[derive(Clone, Copy)]
enum Layout {
    Legacy,
    Block72 { leds: usize, reverse: bool },
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("MSI monitor: {err}"))
}

fn layout_for(version: u8) -> Layout {
    let (leds, reverse) = match version {
        34 | 10 | 12 | 28 | 36 | 44 | 46 => (9, false),
        5 => (12, true),
        24 | 40 => (12, false),
        8 | 22 | 25 => (24, false),
        14 => (14, false),
        17 => (8, true),
        20 => (12, false),
        21 => (18, false),
        29 => (24, true),
        30 => (21, true),
        32 | 33 => (7, false),
        37 => (22, false),
        38 => (20, false),
        39 => (8, true),
        41 => (14, true),
        42 => (22, false),
        43 => (21, false),
        _ => return Layout::Legacy,
    };
    Layout::Block72 { leds, reverse }
}

fn query_packet() -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 0x01;
    packet[1] = 0xB0;
    packet
}

fn version_from_reply(reply: &[u8]) -> u8 {
    if reply.len() < 4 || reply[1] != 0x5A {
        0
    } else {
        reply[3]
    }
}

fn legacy_packet(colors: &[Color]) -> [u8; 78] {
    let mut packet = [0u8; 78];
    packet[0] = 0x71;
    packet[1] = 0x01;
    packet[5] = 0x01;
    packet[6] = 0x64;
    packet[12] = 0x01;
    packet[16] = 0x01;
    packet[17] = 0x64;
    for slot in 0..9 {
        let offset = 23 + slot * 3;
        packet[offset] = 0xFF;
    }
    for (index, color) in colors.iter().take(LEGACY_LEDS).enumerate() {
        let offset = 50 + index * 3;
        packet[offset] = color.r;
        packet[offset + 1] = color.g;
        packet[offset + 2] = color.b;
    }
    packet
}

fn block72_packet(colors: &[Color], reverse: bool) -> [u8; 168] {
    let mut packet = [0u8; 168];
    packet[0] = 0x72;
    let first = colors.first().copied().unwrap_or(Color::BLACK);
    for base in [1usize, 12] {
        packet[base] = 0x01;
        packet[base + 1] = first.r;
        packet[base + 2] = first.g;
        packet[base + 3] = first.b;
        packet[base + 5] = 100;
        packet[base + 9] = 0x80;
    }
    let mut ordered = colors.to_vec();
    if reverse {
        ordered.reverse();
    }
    for (slot, color) in ordered.iter().take(ARRAY_SLOTS).enumerate() {
        let offset = ARRAY_B + slot * 3;
        packet[offset] = color.r;
        packet[offset + 1] = color.g;
        packet[offset + 2] = color.b;
    }
    packet[STORE_INDEX] = 0x00;
    packet
}

fn read_version(device: &HidDevice) -> u8 {
    let mut reply = [0u8; 64];
    while device.read_timeout(&mut reply, 0).unwrap_or(0) > 0 {}
    if device.write(&query_packet()).is_err() {
        return 0;
    }
    reply = [0u8; 64];
    if device.read_timeout(&mut reply, 500).unwrap_or(0) == 0 {
        return 0;
    }
    version_from_reply(&reply)
}

pub struct MsiMonitor {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    layout: Layout,
    leds: usize,
}

impl MsiMonitor {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 || info.usage_page() != 0x0001 || info.usage() != 0x0000 {
            return Err(io("unexpected collection"));
        }
        let device = info.open_device(api).map_err(io)?;
        let layout = layout_for(read_version(&device));
        let leds = match layout {
            Layout::Legacy => LEGACY_LEDS,
            Layout::Block72 { leds, .. } => leds,
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "msi-monitor".into(),
                vendor: "MSI".into(),
                model: "MSI Monitor (Gaming Controller)".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Rear".into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            layout,
            leds,
        })
    }
}

impl RgbDevice for MsiMonitor {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != self.leds {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        match self.layout {
            Layout::Legacy => device
                .send_feature_report(&legacy_packet(colors))
                .map_err(io)?,
            Layout::Block72 { reverse, .. } => device
                .send_feature_report(&block72_packet(colors, reverse))
                .map_err(io)?,
        }
        thread::sleep(PIPE_IDLE);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        assert_eq!(&query_packet()[..2], &[0x01, 0xB0]);
        assert_eq!(version_from_reply(&[0x01, 0x5A, 0x00, 34]), 34);
        assert_eq!(version_from_reply(&[0x01, 0x00, 0x00, 34]), 0);
        let colors = [Color::new(1, 2, 3); LEGACY_LEDS];
        let legacy = legacy_packet(&colors);
        assert_eq!(&legacy[..7], &[0x71, 0x01, 0x00, 0x00, 0x00, 0x01, 0x64]);
        assert_eq!(legacy[12], 0x01);
        assert_eq!(&legacy[23..26], &[0xFF, 0x00, 0x00]);
        assert_eq!(&legacy[50..53], &[1, 2, 3]);
        assert_eq!(legacy[77], 0x00);
        let block = block72_packet(&[Color::new(4, 5, 6), Color::new(7, 8, 9)], true);
        assert_eq!(block[0], 0x72);
        assert_eq!(&block[1..6], &[0x01, 4, 5, 6, 0x00]);
        assert_eq!(block[6], 100);
        assert_eq!(block[10], 0x80);
        assert_eq!(&block[12..16], &[0x01, 4, 5, 6]);
        assert_eq!(&block[95..98], &[7, 8, 9]);
        assert_eq!(&block[98..101], &[4, 5, 6]);
        assert_eq!(block[167], 0x00);
    }

    #[test]
    fn layout_versions_match_openrgb() {
        assert!(matches!(
            layout_for(34),
            Layout::Block72 {
                leds: 9,
                reverse: false
            }
        ));
        assert!(matches!(
            layout_for(5),
            Layout::Block72 {
                leds: 12,
                reverse: true
            }
        ));
        assert!(matches!(
            layout_for(8),
            Layout::Block72 {
                leds: 24,
                reverse: false
            }
        ));
        assert!(matches!(layout_for(1), Layout::Legacy));
        assert!(matches!(layout_for(11), Layout::Legacy));
        assert!(matches!(layout_for(0), Layout::Legacy));
    }

    #[test]
    fn the_catalog_row_is_the_msi_monitor() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (
                0x1462,
                0x3FA4,
                0x0000,
                0x0001,
                0x0000,
                "MSI Monitor (Gaming Controller)"
            )
        );
    }
}
