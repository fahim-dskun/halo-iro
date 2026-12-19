//! GameSir Nova 2 Lite gamepad, wired and wireless.
//!
//! Reports follow OpenRGB `GameSirController` (GPL-2.0-or-later). One 65-byte
//! write carries the color: `00 05 08 0A 01 03` then red, green, blue, a zero,
//! and a checksum. The checksum is the low byte of the sum of bytes 1 through
//! 9. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectGameSirControllers";

const REPORT_SIZE: usize = 65;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("GameSir: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x100F => Some("GameSir Nova 2 Lite"),
        0x1098 => Some("GameSir Nova 2 Lite (Wireless)"),
        _ => None,
    }
}

fn color_report(color: Color) -> [u8; REPORT_SIZE] {
    let mut report = [0u8; REPORT_SIZE];
    report[1] = 0x05;
    report[2] = 0x08;
    report[3] = 0x0A;
    report[4] = 0x01;
    report[5] = 0x03;
    report[6] = color.r;
    report[7] = color.g;
    report[8] = color.b;
    let checksum: u32 = report[1..10].iter().map(|byte| u32::from(*byte)).sum();
    report[10] = (checksum & 0xFF) as u8;
    report
}

pub struct GameSir {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl GameSir {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("gamesir-{:04x}", info.product_id()),
                vendor: "GameSir".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Main LED".into(),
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

impl RgbDevice for GameSir {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        let color = colors.first().copied().unwrap_or(Color::BLACK);
        self.device
            .lock()
            .map_err(io)?
            .write(&color_report(color))
            .map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_report_matches_openrgb() {
        let report = color_report(Color::new(0x11, 0x22, 0x33));
        assert_eq!(
            &report[..11],
            &[0x00, 0x05, 0x08, 0x0A, 0x01, 0x03, 0x11, 0x22, 0x33, 0x00, 0x81]
        );
        assert_eq!(report.len(), 65);
        assert!(report[11..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in found {
            assert_eq!(row.0, 0x3537);
            assert_eq!(row.2, 2);
            assert_eq!(row.4, 0xFF7A);
            assert_eq!(row.5, 0x0001);
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
    }
}
