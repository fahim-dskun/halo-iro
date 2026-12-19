//! Roccat Sense Aimo Mid and Sense Aimo XXL mousepads.
//!
//! Reports follow OpenRGB `RoccatSenseAimoController` (GPL-2.0-or-later).
//! Direct color is a 9-byte feature report that starts with `03`. Each of the
//! two LEDs is red, green, blue, and alpha `0xFF`. Entering direct mode first
//! reads the 19-byte mode report `02`, then writes that report back with mode
//! `0x0B` on both LEDs, keeping the profile and speed. Brightness is `0xFF`
//! so the direct colors stay visible. OpenRGB
//! marks the pad as saving on its own, so an unchanged frame is not written
//! again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoccatSenseAimoControllers";

const LEDS: usize = 2;
const MODE_DIRECT: u8 = 0x0B;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Sense Aimo: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x343A => Some("Roccat Sense Aimo Mid"),
        0x343B => Some("Roccat Sense Aimo XXL"),
        _ => None,
    }
}

fn direct_report(left: Color, right: Color) -> [u8; 9] {
    let mut report = [0u8; 9];
    report[0] = 0x03;
    report[1] = left.r;
    report[2] = left.g;
    report[3] = left.b;
    report[4] = 0xFF;
    report[5] = right.r;
    report[6] = right.g;
    report[7] = right.b;
    report[8] = 0xFF;
    report
}

fn mode_report(profile: u8, speed: u8, brightness: u8, left: Color, right: Color) -> [u8; 19] {
    let mut report = [0u8; 19];
    report[0] = 0x02;
    report[1] = profile;
    for (index, color) in [left, right].into_iter().enumerate() {
        let base = 2 + index * 8;
        report[base] = MODE_DIRECT;
        report[base + 1] = speed;
        report[base + 2] = brightness;
        report[base + 4] = color.r;
        report[base + 5] = color.g;
        report[base + 6] = color.b;
        report[base + 7] = 0xFF;
    }
    report
}

pub struct RoccatSenseAimo {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    entered: bool,
    last: Option<[Color; LEDS]>,
}

impl RoccatSenseAimo {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("roccat-sense-aimo-{:04x}", info.product_id()),
                vendor: "Roccat".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Mousepad".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            entered: false,
            last: None,
        })
    }

    fn enter_direct(device: &HidDevice, left: Color, right: Color) -> Result<(), DeviceError> {
        let mut current = [0u8; 19];
        current[0] = 0x02;
        let (profile, speed) = if device.get_feature_report(&mut current).is_ok() {
            (current[1], current[3])
        } else {
            (0, 0)
        };
        device
            .send_feature_report(&mode_report(profile, speed, 0xFF, left, right))
            .map_err(io)
    }
}

impl RgbDevice for RoccatSenseAimo {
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
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let frame = [colors[0], colors[1]];
        if self.last == Some(frame) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        if !self.entered {
            Self::enter_direct(&device, frame[0], frame[1])?;
        }
        device
            .send_feature_report(&direct_report(frame[0], frame[1]))
            .map_err(io)?;
        drop(device);
        self.entered = true;
        self.last = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_and_mode_reports_match_openrgb() {
        assert_eq!(
            direct_report(Color::new(1, 2, 3), Color::new(4, 5, 6)),
            [0x03, 1, 2, 3, 0xFF, 4, 5, 6, 0xFF]
        );
        let mode = mode_report(2, 7, 9, Color::new(1, 2, 3), Color::new(4, 5, 6));
        assert_eq!(mode[0], 0x02);
        assert_eq!(mode[1], 2);
        assert_eq!(&mode[2..10], &[0x0B, 7, 9, 0, 1, 2, 3, 0xFF]);
        assert_eq!(&mode[10..18], &[0x0B, 7, 9, 0, 4, 5, 6, 0xFF]);
        assert_eq!(mode[18], 0);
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
            assert_eq!((row.2, row.4, row.5), (0, 0xFF01, 1));
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
    }
}
