//! ThingM blink(1) mk2.
//!
//! Reports follow OpenRGB `BlinkController` (GPL-2.0-or-later). Each LED is
//! a 9-byte feature report: report id `01`, command `63`, red, green, blue,
//! a zero fade time, and the LED index. LED A is index 1 and LED B is
//! index 2. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectThingMBlink";

const LEDS: usize = 2;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("ThingM blink(1): {err}"))
}

fn fade_report(led: u8, color: Color) -> [u8; 9] {
    [0x01, 0x63, color.r, color.g, color.b, 0x00, 0x00, led, 0x00]
}

pub struct ThingMBlink {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl ThingMBlink {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.usage_page() != 0xFF00 || info.usage() != 0x01 {
            return Err(io("unexpected usage"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "thingm-blink1-mk2".into(),
                vendor: "ThingM".into(),
                model: "ThingM blink(1) mk2".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "blink(1) mk2".into(),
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

impl RgbDevice for ThingMBlink {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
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
        let device = self.device.lock().map_err(io)?;
        for (led, color) in colors.iter().enumerate() {
            device
                .send_feature_report(&fade_report((led + 1) as u8, *color))
                .map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fade_reports_match_openrgb() {
        assert_eq!(
            fade_report(1, Color::new(1, 2, 3)),
            [0x01, 0x63, 1, 2, 3, 0x00, 0x00, 0x01, 0x00]
        );
        assert_eq!(fade_report(2, Color::BLACK)[7], 2);
    }

    #[test]
    fn the_catalog_row_is_the_blink() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x27B8);
        assert_eq!(found[0].1, 0x01ED);
        assert_eq!(found[0].4, 0xFF00);
        assert_eq!(found[0].5, 0x01);
    }
}
