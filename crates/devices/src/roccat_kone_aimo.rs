//! Roccat Kone Aimo and Kone Aimo 16K.
//!
//! Reports follow OpenRGB `RoccatKoneAimoController` (GPL-2.0-or-later).
//! Open reads a 3-byte feature report with report id 0, then sends
//! `0E 06 01 01 00 FF`. Colors are a 46-byte feature report that starts
//! `0D 2E`. Each of the 11 LEDs is red, green, blue, and a zero, starting at
//! byte 2. After the color report, OpenRGB reads 3 bytes back into that same
//! buffer, so the next frame keeps whatever the mouse returned in the first
//! three bytes. LED order is wheel, four left strip LEDs, four right strip
//! LEDs, lower left, lower right. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoccatMouseControllers";

const LEDS: usize = 11;
const REPORT_LEN: usize = 46;
const INIT: [u8; 6] = [0x0E, 0x06, 0x01, 0x01, 0x00, 0xFF];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Kone Aimo: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x2E27 => Some("Roccat Kone Aimo"),
        0x2E2C => Some("Roccat Kone Aimo 16K"),
        _ => None,
    }
}

fn color_report(colors: &[Color]) -> [u8; REPORT_LEN] {
    let mut report = [0u8; REPORT_LEN];
    report[0] = 0x0D;
    report[1] = 0x2E;
    for (index, color) in colors.iter().take(LEDS).enumerate() {
        let offset = 2 + index * 4;
        report[offset] = color.r;
        report[offset + 1] = color.g;
        report[offset + 2] = color.b;
    }
    report
}

pub struct RoccatKoneAimo {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    report: [u8; REPORT_LEN],
}

impl RoccatKoneAimo {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        let mut probe = [0u8; 3];
        let _ = device.get_feature_report(&mut probe);
        device.send_feature_report(&INIT).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("roccat-kone-aimo-{:04x}", info.product_id()),
                vendor: "Roccat".into(),
                model: model.into(),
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
            report: color_report(&[Color::BLACK; LEDS]),
        })
    }
}

impl RgbDevice for RoccatKoneAimo {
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
        for (led, color) in colors.iter().enumerate() {
            let offset = 2 + led * 4;
            self.report[offset] = color.r;
            self.report[offset + 1] = color.g;
            self.report[offset + 2] = color.b;
        }
        let device = self.device.lock().map_err(io)?;
        device.send_feature_report(&self.report).map_err(io)?;
        let mut reply = [0u8; 3];
        reply[0] = self.report[0];
        if device.get_feature_report(&mut reply).is_ok() {
            self.report[..3].copy_from_slice(&reply);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_report_places_each_led_on_a_four_byte_slot() {
        let mut colors = [Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        colors[10] = Color::new(4, 5, 6);
        let report = color_report(&colors);
        assert_eq!(report.len(), 46);
        assert_eq!(&report[..6], &[0x0D, 0x2E, 1, 2, 3, 0]);
        assert_eq!(&report[42..46], &[4, 5, 6, 0]);
        assert_eq!(INIT, [0x0E, 0x06, 0x01, 0x01, 0x00, 0xFF]);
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
            assert_eq!((row.2, row.4, row.5), (0, 0x0B, 0));
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
    }
}
