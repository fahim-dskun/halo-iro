//! Roccat Kone XTD mouse.
//!
//! Reports follow OpenRGB `RoccatKoneXTDController` (GPL-2.0-or-later).
//! Direct color is a 16-byte feature report `10 10 02 01`, then red,
//! green, and blue for four LEDs. Closing the device sends
//! `10 10 00 FF` so the mouse returns to the profile lighting. The
//! profile write is not sent. Direct frames are not saved, and an
//! unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoccatKoneXTDControllers";

const LEDS: usize = 4;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Kone XTD: {err}"))
}

fn direct_packet(colors: &[Color]) -> [u8; 16] {
    let mut report = [0u8; 16];
    report[0] = 0x10;
    report[1] = 0x10;
    report[2] = 0x02;
    report[3] = 0x01;
    for (index, color) in colors.iter().enumerate().take(LEDS) {
        report[4 + index * 3] = color.r;
        report[5 + index * 3] = color.g;
        report[6 + index * 3] = color.b;
    }
    report
}

fn release_packet() -> [u8; 16] {
    let mut report = [0u8; 16];
    report[0] = 0x10;
    report[1] = 0x10;
    report[2] = 0x00;
    report[3] = 0xFF;
    report
}

pub struct RoccatKoneXtd {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<[Color; LEDS]>,
    direct: bool,
}

impl RoccatKoneXtd {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        let mut info_report = [0u8; 6];
        info_report[0] = 0x09;
        let _ = device.get_feature_report(&mut info_report);
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "roccat-kone-xtd".into(),
                vendor: "Roccat".into(),
                model: "Roccat Kone XTD".into(),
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
            direct: false,
        })
    }
}

impl RgbDevice for RoccatKoneXtd {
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
        let frame = [colors[0], colors[1], colors[2], colors[3]];
        if self.last == Some(frame) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&direct_packet(&frame))
            .map_err(io)?;
        drop(device);
        self.direct = true;
        self.last = Some(frame);
        Ok(())
    }
}

impl Drop for RoccatKoneXtd {
    fn drop(&mut self) {
        if self.direct {
            if let Ok(device) = self.device.lock() {
                let _ = device.send_feature_report(&release_packet());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        let packet = direct_packet(&[
            Color::new(1, 2, 3),
            Color::new(4, 5, 6),
            Color::BLACK,
            Color::BLACK,
        ]);
        assert_eq!(&packet[..7], &[0x10, 0x10, 0x02, 0x01, 1, 2, 3]);
        assert_eq!(&packet[7..10], &[4, 5, 6]);
        assert_eq!(&release_packet()[..4], &[0x10, 0x10, 0x00, 0xFF]);
    }

    #[test]
    fn the_catalog_row_is_the_kone_xtd() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1E7D);
        assert_eq!(found[0].1, 0x2E22);
        assert_eq!(found[0].2, 0);
    }
}
