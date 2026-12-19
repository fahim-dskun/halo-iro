//! Gigabyte Aorus M2 mouse.
//!
//! Reports follow OpenRGB `GigabyteAorusMouseController` (GPL-2.0-or-later).
//! Direct color is an 8-byte feature report. Byte 0 is `CD`, and red,
//! green, and blue sit at bytes 2 through 4. Brightness is not part of
//! that report. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectGigabyteAorusMouseControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Gigabyte Aorus M2: {err}"))
}

fn direct_report(color: Color) -> [u8; 8] {
    [0xCD, 0x00, color.r, color.g, color.b, 0x00, 0x00, 0x00]
}

pub struct AorusMouse {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl AorusMouse {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "aorus-m2".into(),
                vendor: "Gigabyte".into(),
                model: "Gigabyte Aorus M2".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Mouse".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for AorusMouse {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&direct_report(colors[0]))
            .map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_report_matches_openrgb() {
        assert_eq!(
            direct_report(Color::new(1, 2, 3)),
            [0xCD, 0x00, 1, 2, 3, 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn the_catalog_row_is_the_m2() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x1044, 0x7A40, 3, 0xFF01, 1, "Gigabyte Aorus M2")
        );
    }
}
