//! Edifier Halo Pixelbar.
//!
//! Reports follow OpenRGB `EdifierHaloController` (GPL-2.0-or-later).
//! Each command is a 64-byte write starting `2E AA EC`, then the command,
//! a big-endian payload length, the payload, and a checksum that sums
//! every byte from the second byte through the payload. Ambient color
//! turns the light on, then sends static effect `03` with brightness
//! `3C` and speed `01`. The screen color is command `EF` with payload
//! `03` and RGB. OpenRGB ignores the first color update, and the port
//! does the same. The speaker saves the color, so an unchanged frame is
//! not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectEdifierHaloControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Edifier Halo Pixelbar: {err}"))
}

fn packet(command: u8, payload: &[u8]) -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 0x2E;
    packet[1] = 0xAA;
    packet[2] = 0xEC;
    packet[3] = command;
    packet[4] = (payload.len() >> 8) as u8;
    packet[5] = payload.len() as u8;
    packet[6..6 + payload.len()].copy_from_slice(payload);
    let sum: u32 = packet[1..6 + payload.len()]
        .iter()
        .map(|byte| u32::from(*byte))
        .sum();
    packet[6 + payload.len()] = sum as u8;
    packet
}

fn ambient_power() -> [u8; 64] {
    packet(0x6B, &[0x00, 0x00, 0x00, 0x00, 0x01, 0xFF, 0xFF])
}

fn ambient_color(color: Color) -> [u8; 64] {
    packet(0x6B, &[0x13, 0x03, color.r, color.g, color.b, 0x3C, 0x01])
}

fn screen_color(color: Color) -> [u8; 64] {
    packet(0xEF, &[0x03, color.r, color.g, color.b])
}

pub struct EdifierHalo {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    seen: [bool; 2],
    last: [Option<Color>; 2],
}

impl EdifierHalo {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "edifier-halo-pixelbar".into(),
                vendor: "Edifier".into(),
                model: "Edifier Halo Pixelbar".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![
                    ChannelInfo {
                        index: 0,
                        default_sync_mode: DeviceSyncMode::StaticOnly,
                        hardware_label: "Light Effects".into(),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                    ChannelInfo {
                        index: 1,
                        default_sync_mode: DeviceSyncMode::StaticOnly,
                        hardware_label: "Screen Color".into(),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                ],
            },
            device: Mutex::new(device),
            seen: [false; 2],
            last: [None; 2],
        })
    }
}

impl RgbDevice for EdifierHalo {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index > 1 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        if !self.seen[index] {
            self.seen[index] = true;
            return Ok(());
        }
        if self.last[index] == Some(colors[0]) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        if index == 0 {
            device.write(&ambient_power()).map_err(io)?;
            device.write(&ambient_color(colors[0])).map_err(io)?;
        } else {
            device.write(&screen_color(colors[0])).map_err(io)?;
        }
        self.last[index] = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        let screen = screen_color(Color::new(1, 2, 3));
        assert_eq!(
            &screen[..10],
            &[0x2E, 0xAA, 0xEC, 0xEF, 0x00, 0x04, 0x03, 1, 2, 3]
        );
        let sum: u32 = screen[1..10].iter().map(|byte| u32::from(*byte)).sum();
        assert_eq!(screen[10], sum as u8);
        let ambient = ambient_color(Color::new(4, 5, 6));
        assert_eq!(
            &ambient[..13],
            &[0x2E, 0xAA, 0xEC, 0x6B, 0x00, 0x07, 0x13, 0x03, 4, 5, 6, 0x3C, 0x01]
        );
        assert_eq!(ambient_power()[10], 0x01);
    }

    #[test]
    fn the_catalog_row_is_the_pixelbar() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x2D99, 0xA106, 4, 0xFF14, 1, "Edifier Halo Pixelbar")
        );
    }
}
