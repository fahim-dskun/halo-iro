//! Gigabyte AORUS C300 GLASS case.
//!
//! Reports follow OpenRGB `GigabyteAorusPCCaseController` (GPL-2.0-or-later).
//! Custom color is three 9-byte feature reports. The color report is
//! `00 01 C8` with red, green, and blue, then `08 01`. The mode report is
//! `00 01 C9 01`, brightness `09`, speed `09`, then `01 08`. The commit
//! report is `00 01 B6`. OpenRGB applies that sequence from the mode
//! update, because LED updates do nothing. The port sends the same
//! sequence when a channel color is written. The case saves the color,
//! so an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectGigabyteAorusPCCaseControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Gigabyte AORUS C300 GLASS: {err}"))
}

fn custom_packets(color: Color) -> [[u8; 9]; 3] {
    [
        [
            0x00, 0x01, 0xC8, color.r, color.g, color.b, 0x08, 0x01, 0x00,
        ],
        [0x00, 0x01, 0xC9, 0x01, 0x09, 0x09, 0x01, 0x08, 0x00],
        [0x00, 0x01, 0xB6, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    ]
}

pub struct AorusC300 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<Color>,
}

impl AorusC300 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "aorus-c300-glass".into(),
                vendor: "Gigabyte".into(),
                model: "Gigabyte AORUS C300 GLASS".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Case".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            last: None,
        })
    }
}

impl RgbDevice for AorusC300 {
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
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        if self.last == Some(colors[0]) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        for packet in custom_packets(colors[0]) {
            device.send_feature_report(&packet).map_err(io)?;
        }
        self.last = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_reports_match_openrgb() {
        assert_eq!(
            custom_packets(Color::new(1, 2, 3)),
            [
                [0x00, 0x01, 0xC8, 1, 2, 3, 0x08, 0x01, 0x00],
                [0x00, 0x01, 0xC9, 0x01, 0x09, 0x09, 0x01, 0x08, 0x00],
                [0x00, 0x01, 0xB6, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
            ]
        );
    }

    #[test]
    fn the_catalog_row_is_the_c300() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x1044, 0x7A30, 0, 0xFF01, 1, "Gigabyte AORUS C300 GLASS")
        );
    }
}
