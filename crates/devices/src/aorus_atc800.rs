//! Gigabyte AORUS ATC800 cooler.
//!
//! Reports follow OpenRGB `ATC800Controller` (GPL-2.0-or-later). Each
//! command is a 9-byte feature report starting at `00`. Custom color uses
//! mode `01`, brightness `3C`, and speed `02`. The top zone first disables
//! the temperature indicator with `BE`, then sends the mode for zone `00`,
//! one color with flag `BC`, and `B6`. The fan zone sends the mode for
//! zone `01`, then four reports `B0` through `B3` with the same color
//! twice, and `B6`. The cooler saves the color, so an unchanged frame is
//! not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectGigabyteAorusCPUCoolerControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Gigabyte AORUS ATC800: {err}"))
}

fn report(bytes: [u8; 8]) -> [u8; 9] {
    let mut packet = [0u8; 9];
    packet[1..].copy_from_slice(&bytes);
    packet
}

fn top_packets(color: Color) -> [[u8; 9]; 4] {
    [
        report([0xBE, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xCC]),
        report([0xC9, 0x01, 0x3C, 0x02, 0x00, 0x00, 0x00, 0x00]),
        report([0xBC, color.r, color.g, color.b, 0x00, 0x00, 0x00, 0x00]),
        report([0xB6, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]),
    ]
}

fn fan_packets(color: Color) -> [[u8; 9]; 6] {
    let pair = [0x01, color.r, color.g, color.b, color.r, color.g, color.b];
    [
        report([0xC9, 0x01, 0x3C, 0x02, 0x00, 0x01, 0x00, 0x00]),
        report([
            0xB0, pair[0], pair[1], pair[2], pair[3], pair[4], pair[5], pair[6],
        ]),
        report([
            0xB1, pair[0], pair[1], pair[2], pair[3], pair[4], pair[5], pair[6],
        ]),
        report([
            0xB2, pair[0], pair[1], pair[2], pair[3], pair[4], pair[5], pair[6],
        ]),
        report([
            0xB3, pair[0], pair[1], pair[2], pair[3], pair[4], pair[5], pair[6],
        ]),
        report([0xB6, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]),
    ]
}

pub struct AorusAtc800 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: [Option<Color>; 2],
}

impl AorusAtc800 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "aorus-atc800".into(),
                vendor: "Gigabyte".into(),
                model: "Gigabyte AORUS ATC800".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![
                    ChannelInfo {
                        index: 0,
                        default_sync_mode: DeviceSyncMode::StaticOnly,
                        hardware_label: "Fan".into(),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                    ChannelInfo {
                        index: 1,
                        default_sync_mode: DeviceSyncMode::StaticOnly,
                        hardware_label: "Top".into(),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                ],
            },
            device: Mutex::new(device),
            last: [None; 2],
        })
    }
}

impl RgbDevice for AorusAtc800 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::AioCooler)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index > 1 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        if self.last[index] == Some(colors[0]) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        if index == 0 {
            for packet in fan_packets(colors[0]) {
                device.send_feature_report(&packet).map_err(io)?;
            }
        } else {
            for packet in top_packets(colors[0]) {
                device.send_feature_report(&packet).map_err(io)?;
            }
        }
        self.last[index] = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_reports_match_openrgb() {
        let top = top_packets(Color::new(1, 2, 3));
        assert_eq!(
            top[0],
            [0x00, 0xBE, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xCC]
        );
        assert_eq!(
            top[1],
            [0x00, 0xC9, 0x01, 0x3C, 0x02, 0x00, 0x00, 0x00, 0x00]
        );
        assert_eq!(top[2], [0x00, 0xBC, 1, 2, 3, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(top[3][1], 0xB6);
        let fan = fan_packets(Color::new(4, 5, 6));
        assert_eq!(
            fan[0],
            [0x00, 0xC9, 0x01, 0x3C, 0x02, 0x00, 0x01, 0x00, 0x00]
        );
        assert_eq!(fan[1], [0x00, 0xB0, 0x01, 4, 5, 6, 4, 5, 6]);
        assert_eq!(fan[4][1], 0xB3);
        assert_eq!(fan[5][1], 0xB6);
    }

    #[test]
    fn the_catalog_row_is_the_atc800() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x1044, 0x7A42, 0, 0xFF01, 1, "Gigabyte AORUS ATC800")
        );
    }
}
