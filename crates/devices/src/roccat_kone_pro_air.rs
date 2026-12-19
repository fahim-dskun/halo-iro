//! Roccat Kone Pro Air, wireless and wired.
//!
//! Reports follow OpenRGB `RoccatKoneProAirController` (GPL-2.0-or-later).
//! Direct color is one 16-byte write that starts `00 10 10 0B 00 09`. Both
//! LED brightness bytes and the global brightness are `0x64`, and speed is
//! `0x0B`. The two button colors follow as red, green, blue. OpenRGB marks
//! the mouse as saving on its own, so an unchanged frame is not written again.
//! The settings read used by the saved modes is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoccatKoneProAirControllers";

const LEDS: usize = 2;
const BRIGHTNESS: u8 = 0x64;
const SPEED: u8 = 0x0B;
const DIRECT: u8 = 0x09;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Kone Pro Air: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x2C8E => Some("Roccat Kone Pro Air"),
        0x2C92 => Some("Roccat Kone Pro Air (Wired)"),
        _ => None,
    }
}

fn direct_report(colors: &[Color]) -> [u8; 16] {
    let mut report = [0u8; 16];
    report[1] = 0x10;
    report[2] = 0x10;
    report[3] = 0x0B;
    report[5] = DIRECT;
    report[6] = BRIGHTNESS;
    report[7] = BRIGHTNESS;
    report[8] = BRIGHTNESS;
    report[9] = SPEED;
    for (index, color) in colors.iter().take(LEDS).enumerate() {
        let offset = 10 + index * 3;
        report[offset] = color.r;
        report[offset + 1] = color.g;
        report[offset + 2] = color.b;
    }
    report
}

pub struct RoccatKoneProAir {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<[Color; LEDS]>,
}

impl RoccatKoneProAir {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("roccat-kone-pro-air-{:04x}", info.product_id()),
                vendor: "Roccat".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Mouse".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            last: None,
        })
    }
}

impl RgbDevice for RoccatKoneProAir {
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
        let frame = [colors[0], colors[1]];
        if self.last == Some(frame) {
            return Ok(());
        }
        let report = direct_report(&frame);
        self.device.lock().map_err(io)?.write(&report).map_err(io)?;
        self.last = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_report_matches_openrgb() {
        let report = direct_report(&[Color::new(1, 2, 3), Color::new(4, 5, 6)]);
        assert_eq!(
            report,
            [0x00, 0x10, 0x10, 0x0B, 0x00, 0x09, 0x64, 0x64, 0x64, 0x0B, 1, 2, 3, 4, 5, 6]
        );
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in &found {
            assert_eq!(row.0, 0x1E7D);
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
        let wireless = found.iter().find(|row| row.1 == 0x2C8E).unwrap();
        assert_eq!((wireless.2, wireless.4, wireless.5), (2, 0xFF00, 1));
        let wired = found.iter().find(|row| row.1 == 0x2C92).unwrap();
        assert_eq!((wired.2, wired.4, wired.5), (1, 0xFF13, 1));
    }
}
