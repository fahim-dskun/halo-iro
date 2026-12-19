//! Roccat Kone Pro mouse.
//!
//! Reports follow OpenRGB `RoccatKoneProController` (GPL-2.0-or-later).
//! Open takes software control with the 6-byte feature report
//! `0E 06 01 01 00 FF`. Direct color is an 11-byte feature report that
//! starts `0D 0B`, then red, green, and blue for the left and right
//! buttons. The mouse stores the frame, so an unchanged frame is not
//! written again. The flash mode write is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoccatKoneProControllers";

const LEDS: usize = 2;
const CONTROL: [u8; 6] = [0x0E, 0x06, 0x01, 0x01, 0x00, 0xFF];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Kone Pro: {err}"))
}

fn direct_packet(colors: &[Color]) -> [u8; 11] {
    let mut report = [0u8; 11];
    report[0] = 0x0D;
    report[1] = 0x0B;
    for (index, color) in colors.iter().enumerate().take(LEDS) {
        report[2 + index * 3] = color.r;
        report[3 + index * 3] = color.g;
        report[4 + index * 3] = color.b;
    }
    report
}

pub struct RoccatKonePro {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<[Color; LEDS]>,
}

impl RoccatKonePro {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 3 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        device.send_feature_report(&CONTROL).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "roccat-kone-pro".into(),
                vendor: "Roccat".into(),
                model: "Roccat Kone Pro".into(),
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

impl RgbDevice for RoccatKonePro {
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
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&direct_packet(&frame))
            .map_err(io)?;
        drop(device);
        self.last = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packet_matches_openrgb() {
        assert_eq!(CONTROL, [0x0E, 0x06, 0x01, 0x01, 0x00, 0xFF]);
        let packet = direct_packet(&[Color::new(1, 2, 3), Color::new(4, 5, 6)]);
        assert_eq!(&packet[..8], &[0x0D, 0x0B, 1, 2, 3, 4, 5, 6]);
        assert!(packet[8..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_catalog_row_is_the_kone_pro() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1E7D);
        assert_eq!(found[0].1, 0x2C88);
        assert_eq!(found[0].2, 3);
    }
}
