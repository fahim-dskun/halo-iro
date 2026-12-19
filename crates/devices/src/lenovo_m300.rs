//! Lenovo Legion M300 mouse.
//!
//! Reports follow OpenRGB `LenovoM300Controller` (GPL-2.0-or-later).
//! The packet is 65 bytes. Byte `01` is `25`, bytes `03` through `05`
//! are `01 01 0C`, static mode is `03` at byte `06`, and brightness
//! `64` is byte `07`. The color is at bytes `09` through `0B`. Byte
//! `40` is the sum of the first 12 bytes. OpenRGB LED updates send the
//! active mode color. The port sends static with the channel color.
//! The mouse saves the color, so an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectLenovoLegionM300Controllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Lenovo Legion M300: {err}"))
}

fn static_packet(color: Color) -> [u8; 0x41] {
    let mut packet = [0u8; 0x41];
    packet[0x01] = 0x25;
    packet[0x03] = 0x01;
    packet[0x04] = 0x01;
    packet[0x05] = 0x0C;
    packet[0x06] = 0x03;
    packet[0x07] = 0x64;
    packet[0x09] = color.r;
    packet[0x0A] = color.g;
    packet[0x0B] = color.b;
    packet[0x40] = packet[..0x0C].iter().copied().fold(0u8, u8::wrapping_add);
    packet
}

pub struct LenovoM300 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<Color>,
}

impl LenovoM300 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "lenovo-legion-m300".into(),
                vendor: "Lenovo".into(),
                model: "Lenovo Legion M300".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Mouse".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            last: None,
        })
    }
}

impl RgbDevice for LenovoM300 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        if self.last == Some(colors[0]) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device.write(&static_packet(colors[0])).map_err(io)?;
        self.last = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_packet_matches_openrgb() {
        let packet = static_packet(Color::new(1, 2, 3));
        assert_eq!(
            &packet[1..12],
            &[0x25, 0x00, 0x01, 0x01, 0x0C, 0x03, 0x64, 0x00, 1, 2, 3]
        );
        let sum = packet[..0x0C].iter().copied().fold(0u8, u8::wrapping_add);
        assert_eq!(packet[0x40], sum);
    }

    #[test]
    fn the_catalog_row_is_the_m300() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (0x17EF, 0x60E4, 0xFF01, 0x0001, "Lenovo Legion M300")
        );
    }
}
