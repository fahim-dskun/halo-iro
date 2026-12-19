//! Acer Nitro HID keyboard and onboard LED.
//!
//! Reports follow OpenRGB `AcerNitroHidKeyboardController` (GPL-2.0-or-later).
//! OpenRGB's direct path still sends static mode. Each zone is an 11-byte
//! feature report `A4`, device id, mode `02`, brightness `100`, speed `0`,
//! direction `1`, red, green, blue, zone bit, and `0`. The keyboard uses
//! device id `0x21` and zone bits `1`, `2`, `4`, and `8`. The onboard LED
//! uses device id `0x65` and zone bit `1`. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectAcerHIDControllers";

const KEYBOARD_ID: u8 = 0x21;
const LED_ID: u8 = 0x65;
const KEYBOARD_LEDS: usize = 4;
const BRIGHTNESS: u8 = 100;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Acer Nitro HID: {err}"))
}

fn zone_report(device_id: u8, zone: u8, color: Color) -> [u8; 11] {
    [
        0xA4, device_id, 0x02, BRIGHTNESS, 0, 1, color.r, color.g, color.b, zone, 0,
    ]
}

pub struct AcerHid {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl AcerHid {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        let channel = |index, label: &str, leds| ChannelInfo {
            index,
            default_sync_mode: DeviceSyncMode::FullDynamic,
            hardware_label: label.into(),
            default_led_count: leds,
            max_led_count: leds,
            resizable: false,
            requires_user_mapping: false,
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "acer-nitro-hid".into(),
                vendor: "Acer".into(),
                model: "Acer Nitro HID Keyboard".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![channel(0, "Keyboard", KEYBOARD_LEDS), channel(1, "LED", 1)],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for AcerHid {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let (device_id, expected) = match index {
            0 => (KEYBOARD_ID, KEYBOARD_LEDS),
            1 => (LED_ID, 1),
            _ => return Err(DeviceError::InvalidChannel(index)),
        };
        if colors.len() != expected {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        for (led, color) in colors.iter().enumerate() {
            device
                .send_feature_report(&zone_report(device_id, 1 << led, *color))
                .map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_reports_match_openrgb() {
        assert_eq!(
            zone_report(KEYBOARD_ID, 1, Color::new(1, 2, 3)),
            [0xA4, 0x21, 0x02, 100, 0, 1, 1, 2, 3, 1, 0]
        );
        assert_eq!(zone_report(KEYBOARD_ID, 8, Color::BLACK)[9], 8);
        assert_eq!(
            zone_report(LED_ID, 1, Color::new(4, 5, 6)),
            [0xA4, 0x65, 0x02, 100, 0, 1, 4, 5, 6, 1, 0]
        );
    }

    #[test]
    fn the_catalog_row_is_the_nitro_hid() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (
                0x0CF2,
                0x5130,
                0xFF5A,
                0x0001,
                "AcerNitroHidKeyboardController"
            )
        );
    }
}
