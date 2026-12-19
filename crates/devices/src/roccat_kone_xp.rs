//! Roccat Kone XP mouse.
//!
//! Reports follow OpenRGB `RoccatKoneXPController` (GPL-2.0-or-later).
//! Direct color is a 122-byte feature report that starts `0D 7A`. Each of
//! the 20 LEDs is six bytes: red, green, blue, then `FF FF FF`. Software
//! control is the 6-byte feature report `0E 06 01 01 00 FF`. OpenRGB LED
//! updates send direct colors only when Direct is already the active mode.
//! The port enables software control before the first color write. The
//! mouse stores the frame, so an unchanged frame is not written again.
//! The profile mode write is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoccatKoneXPControllers";

const LEDS: usize = 20;
const CONTROL: [u8; 6] = [0x0E, 0x06, 0x01, 0x01, 0x00, 0xFF];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Kone XP: {err}"))
}

fn direct_packet(colors: &[Color]) -> [u8; 0x7A] {
    let mut report = [0u8; 0x7A];
    report[0] = 0x0D;
    report[1] = 0x7A;
    for (index, color) in colors.iter().enumerate().take(LEDS) {
        let offset = 2 + index * 6;
        report[offset] = color.r;
        report[offset + 1] = color.g;
        report[offset + 2] = color.b;
        report[offset + 3] = 0xFF;
        report[offset + 4] = 0xFF;
        report[offset + 5] = 0xFF;
    }
    report
}

fn channel(index: usize, label: &str, leds: usize) -> ChannelInfo {
    ChannelInfo {
        index,
        default_sync_mode: DeviceSyncMode::StaticOnly,
        hardware_label: label.into(),
        default_led_count: leds,
        max_led_count: leds,
        resizable: false,
        requires_user_mapping: false,
    }
}

pub struct RoccatKoneXp {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    frame: [Color; LEDS],
    last: Option<[Color; LEDS]>,
    direct: bool,
}

impl RoccatKoneXp {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 3 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "roccat-kone-xp".into(),
                vendor: "Roccat".into(),
                model: "Roccat Kone XP".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![
                    channel(0, "Left", 9),
                    channel(1, "Right", 9),
                    channel(2, "Scrollwheel", 1),
                    channel(3, "DPI button", 1),
                ],
            },
            device: Mutex::new(device),
            frame: [Color::BLACK; LEDS],
            last: None,
            direct: false,
        })
    }
}

impl RgbDevice for RoccatKoneXp {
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
        let (start, count) = match index {
            0 => (0, 9),
            1 => (9, 9),
            2 => (18, 1),
            3 => (19, 1),
            _ => return Err(DeviceError::InvalidChannel(index)),
        };
        if colors.len() != count {
            return Err(io("unexpected LED count"));
        }
        self.frame[start..start + count].copy_from_slice(colors);
        if self.last == Some(self.frame) {
            return Ok(());
        }
        let need_direct = !self.direct;
        {
            let device = self.device.lock().map_err(io)?;
            if need_direct {
                device.send_feature_report(&CONTROL).map_err(io)?;
            }
            device
                .send_feature_report(&direct_packet(&self.frame))
                .map_err(io)?;
        }
        self.direct = true;
        self.last = Some(self.frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packet_matches_openrgb() {
        let mut colors = [Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let packet = direct_packet(&colors);
        assert_eq!(&packet[..8], &[0x0D, 0x7A, 1, 2, 3, 0xFF, 0xFF, 0xFF]);
        assert_eq!(CONTROL, [0x0E, 0x06, 0x01, 0x01, 0x00, 0xFF]);
    }

    #[test]
    fn the_catalog_row_is_the_kone_xp() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1E7D);
        assert_eq!(found[0].1, 0x2C8B);
        assert_eq!(found[0].2, 3);
    }
}
