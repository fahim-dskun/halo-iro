//! AOC GM500 mouse.
//!
//! Reports follow OpenRGB `AOCMouseController` (GPL-2.0-or-later). Direct
//! color is a 60-byte feature report starting `20 03 01`. The mode is static
//! `00`, speed `02`, brightness `03`, and direction `00`. The logo color is
//! at byte `0x33` and the scroll wheel color is at byte `0x36`. Nothing is
//! saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectAOCMouseControllers";

const LEDS: usize = 2;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("AOC mouse: {err}"))
}

fn direct_report(logo: Color, wheel: Color) -> [u8; 60] {
    let mut report = [0u8; 60];
    report[0x00] = 0x20;
    report[0x01] = 0x03;
    report[0x02] = 0x01;
    report[0x03] = 0x00;
    report[0x04] = 0x02;
    report[0x05] = 0x03;
    report[0x06] = 0x00;
    report[0x07] = 0x01;
    report[0x08] = 0x02;
    report[0x09] = 0xFF;
    report[0x0D] = 0x01;
    report[0x0E] = 0x03;
    report[0x0F] = 0xFF;
    report[0x10] = 0x7F;
    report[0x13] = 0x01;
    report[0x14] = 0x04;
    report[0x17] = 0xFF;
    report[0x19] = 0x01;
    report[0x1A] = 0x05;
    report[0x1C] = 0xFF;
    report[0x1F] = 0x01;
    report[0x20] = 0x06;
    report[0x21] = 0xFF;
    report[0x23] = 0xFF;
    report[0x25] = 0x01;
    report[0x26] = 0x07;
    report[0x27] = 0xFF;
    report[0x28] = 0xFF;
    report[0x2C] = 0x0A;
    report[0x2D] = 0x0A;
    report[0x30] = 0x14;
    report[0x31] = 0x08;
    report[0x33] = logo.r;
    report[0x34] = logo.g;
    report[0x35] = logo.b;
    report[0x36] = wheel.r;
    report[0x37] = wheel.g;
    report[0x38] = wheel.b;
    report[0x3A] = 0x32;
    report[0x3B] = 0x32;
    report
}

pub struct AocMouse {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl AocMouse {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "aoc-gm500".into(),
                vendor: "AOC".into(),
                model: "AOC GM500".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Mouse".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for AocMouse {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        self.device
            .lock()
            .map_err(io)?
            .send_feature_report(&direct_report(colors[0], colors[1]))
            .map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_report_matches_openrgb() {
        let report = direct_report(Color::new(1, 2, 3), Color::new(4, 5, 6));
        assert_eq!(
            &report[..10],
            &[0x20, 0x03, 0x01, 0x00, 0x02, 0x03, 0x00, 0x01, 0x02, 0xFF]
        );
        assert_eq!(&report[0x33..0x39], &[1, 2, 3, 4, 5, 6]);
        assert_eq!(&report[0x3A..0x3C], &[0x32, 0x32]);
        assert_eq!(report.len(), 60);
    }

    #[test]
    fn the_catalog_row_is_the_gm500() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x3938, 0x1179, 1, 0xFF19, 0xFF19, "AOC GM500")
        );
    }
}
