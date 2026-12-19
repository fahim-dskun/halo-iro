//! MSI 3-Zone laptop keyboard.
//!
//! Reports follow OpenRGB `MSI3ZoneController` (GPL-2.0-or-later).
//! Each zone is an 8-byte feature report. Byte `00` is `01`, byte `01`
//! is `02`, byte `02` is `40`, byte `03` is the zone, the color is at
//! bytes `04` through `06`, and byte `07` is `EC`. Zones `01` through
//! `03` are keyboard left, middle, and right. Zone `04` is Aux. Zones
//! `05` through `07` are sent again with the Aux color. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectMSI3ZoneControllers";

const KEYBOARD_LEDS: usize = 3;
const POSITIONS: [Point2D; KEYBOARD_LEDS] = [
    Point2D { x: 0.0, y: 0.5 },
    Point2D { x: 0.5, y: 0.5 },
    Point2D { x: 1.0, y: 0.5 },
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("MSI 3-Zone: {err}"))
}

fn zone_report(zone: u8, color: Color) -> [u8; 8] {
    [0x01, 0x02, 0x40, zone, color.r, color.g, color.b, 0xEC]
}

fn led_reports(keyboard: [Color; KEYBOARD_LEDS], aux: Color) -> [[u8; 8]; 7] {
    [
        zone_report(1, keyboard[0]),
        zone_report(2, keyboard[1]),
        zone_report(3, keyboard[2]),
        zone_report(4, aux),
        zone_report(5, aux),
        zone_report(6, aux),
        zone_report(7, aux),
    ]
}

pub struct Msi3Zone {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    keyboard: [Color; KEYBOARD_LEDS],
    aux: Color,
}

impl Msi3Zone {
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
                id: "msi-3zone".into(),
                vendor: "MSI".into(),
                model: "MSI 3-Zone Laptop".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![channel(0, "Keyboard", KEYBOARD_LEDS), channel(1, "Aux", 1)],
            },
            device: Mutex::new(device),
            keyboard: [Color::BLACK; KEYBOARD_LEDS],
            aux: Color::BLACK,
        })
    }

    fn apply(&self) -> Result<(), DeviceError> {
        let device = self.device.lock().map_err(io)?;
        for report in led_reports(self.keyboard, self.aux) {
            device.send_feature_report(&report).map_err(io)?;
        }
        Ok(())
    }
}

impl RgbDevice for Msi3Zone {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &POSITIONS
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        match index {
            0 => {
                if colors.len() != KEYBOARD_LEDS {
                    return Err(io("unexpected LED count"));
                }
                self.keyboard.copy_from_slice(colors);
            }
            1 => {
                if colors.len() != 1 {
                    return Err(io("unexpected LED count"));
                }
                self.aux = colors[0];
            }
            _ => return Err(DeviceError::InvalidChannel(index)),
        }
        self.apply()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_reports_match_openrgb() {
        let reports = led_reports(
            [
                Color::new(1, 2, 3),
                Color::new(4, 5, 6),
                Color::new(7, 8, 9),
            ],
            Color::new(10, 11, 12),
        );
        assert_eq!(reports[0], [0x01, 0x02, 0x40, 0x01, 1, 2, 3, 0xEC]);
        assert_eq!(reports[1], [0x01, 0x02, 0x40, 0x02, 4, 5, 6, 0xEC]);
        assert_eq!(reports[2], [0x01, 0x02, 0x40, 0x03, 7, 8, 9, 0xEC]);
        assert_eq!(reports[3], [0x01, 0x02, 0x40, 0x04, 10, 11, 12, 0xEC]);
        assert_eq!(reports[4], [0x01, 0x02, 0x40, 0x05, 10, 11, 12, 0xEC]);
        assert_eq!(reports[5], [0x01, 0x02, 0x40, 0x06, 10, 11, 12, 0xEC]);
        assert_eq!(reports[6], [0x01, 0x02, 0x40, 0x07, 10, 11, 12, 0xEC]);
    }

    #[test]
    fn the_catalog_row_is_the_3zone_laptop() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x1770, 0xFF00, "MSI 3-Zone Laptop")
        );
    }
}
