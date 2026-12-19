//! Roccat Horde Aimo keyboard.
//!
//! Reports follow OpenRGB `RoccatHordeAimoController` (GPL-2.0-or-later).
//! Open sends the 8-byte feature report `13 08 01`. Direct color is a
//! 24-byte feature report that starts `18 18 FF FF`, then red, green, and
//! blue for six LEDs. Bytes `22` and `23` are the little-endian sum of the
//! first 22 bytes. A 3-byte feature read follows each color write. The six
//! LEDs are zones, so the positions are a single row. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoccatHordeAimoKeyboardControllers";

const LEDS: usize = 6;
const INIT: [u8; 8] = [0x13, 0x08, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Horde Aimo: {err}"))
}

fn color_packet(colors: &[Color]) -> [u8; 24] {
    let mut report = [0u8; 24];
    report[0] = 0x18;
    report[1] = 24;
    report[2] = 0xFF;
    report[3] = 0xFF;
    for (index, color) in colors.iter().enumerate().take(LEDS) {
        report[4 + index * 3] = color.r;
        report[5 + index * 3] = color.g;
        report[6 + index * 3] = color.b;
    }
    let crc = report[..22]
        .iter()
        .fold(0u16, |sum, byte| sum.wrapping_add(u16::from(*byte)));
    report[22] = crc as u8;
    report[23] = (crc >> 8) as u8;
    report
}

fn positions() -> Vec<Point2D> {
    (0..LEDS)
        .map(|index| Point2D {
            x: index as f32 / (LEDS - 1) as f32,
            y: 0.5,
        })
        .collect()
}

pub struct RoccatHorde {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl RoccatHorde {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        device.send_feature_report(&INIT).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "roccat-horde-aimo".into(),
                vendor: "Roccat".into(),
                model: "Roccat Horde Aimo".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Keyboard".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            positions: positions(),
        })
    }
}

impl RgbDevice for RoccatHorde {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&color_packet(colors))
            .map_err(io)?;
        let mut reply = [0x18, 0x00, 0x00];
        let _ = device.get_feature_report(&mut reply);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_packet_matches_openrgb() {
        let mut colors = [Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let packet = color_packet(&colors);
        assert_eq!(&packet[..7], &[0x18, 24, 0xFF, 0xFF, 1, 2, 3]);
        let crc = packet[..22]
            .iter()
            .fold(0u16, |sum, byte| sum.wrapping_add(u16::from(*byte)));
        assert_eq!(packet[22], crc as u8);
        assert_eq!(packet[23], (crc >> 8) as u8);
        assert_eq!(positions().len(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_horde() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1E7D);
        assert_eq!(found[0].1, 0x303E);
        assert_eq!(found[0].2, 1);
    }
}
