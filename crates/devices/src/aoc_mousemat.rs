//! AOC AGON AMM700 mousemat.
//!
//! Reports follow OpenRGB `AOCMousematController` (GPL-2.0-or-later). Direct
//! color is a 32-byte feature report starting `20`. Brightness is `03`, speed
//! is `02`, direction is `00`, and the mode is static `00`. The color is at
//! bytes 6 through 8. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectAOCMousematControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("AOC mousemat: {err}"))
}

fn direct_report(color: Color) -> [u8; 32] {
    let mut report = [0u8; 32];
    report[0x00] = 0x20;
    report[0x01] = 0x03;
    report[0x02] = 0x02;
    report[0x03] = 0x00;
    report[0x04] = 0x01;
    report[0x05] = 0x00;
    report[0x06] = color.r;
    report[0x07] = color.g;
    report[0x08] = color.b;
    report[0x09] = 0xFF;
    report[0x0C] = 0xFF;
    report[0x0D] = 0x3F;
    report[0x0F] = 0xFF;
    report[0x10] = 0xFF;
    report[0x13] = 0xFF;
    report[0x17] = 0xFF;
    report[0x19] = 0xFF;
    report[0x1A] = 0xFF;
    report[0x1B] = 0xFF;
    report[0x1D] = 0xFF;
    report[0x1E] = 0x32;
    report[0x1F] = 0x32;
    report
}

pub struct AocMousemat {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl AocMousemat {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "aoc-amm700".into(),
                vendor: "AOC".into(),
                model: "AOC AGON AMM700".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Mousemat".into(),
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

impl RgbDevice for AocMousemat {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::DeskMat)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        self.device
            .lock()
            .map_err(io)?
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
        let report = direct_report(Color::new(1, 2, 3));
        assert_eq!(&report[..9], &[0x20, 0x03, 0x02, 0x00, 0x01, 0x00, 1, 2, 3]);
        assert_eq!(report[0x09], 0xFF);
        assert_eq!(report[0x0D], 0x3F);
        assert_eq!(&report[0x1E..], &[0x32, 0x32]);
        assert_eq!(report.len(), 32);
    }

    #[test]
    fn the_catalog_row_is_the_amm700() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x3938, 0x1162, 1, 0xFF19, 0xFF19, "AOC AGON AMM700")
        );
    }
}
