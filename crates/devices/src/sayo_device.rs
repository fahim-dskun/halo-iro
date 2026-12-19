//! SayoDevice E1 knob.
//!
//! Packets follow OpenRGB `SayoDeviceController` (GPL-2.0-or-later). A
//! lighting write is a 64-byte output report starting `21 12`, then a
//! little-endian checksum of the header and the 27-byte payload as
//! 16-bit words, then the payload. Direct color is sent as static mode
//! `0x00` with speed bits `3`. The save command is not sent. After the
//! write, pending input reports are drained with a zero timeout.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectSayoDeviceController";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("SayoDevice E1: {err}"))
}

fn lighting_payload(color: Color) -> [u8; 27] {
    [
        0x1C, 0x00, 0x11, 0x00, 0x01, 0x00, 0x00, 0x00, 0x15, 0x00, 0x28, 0x00, 0x26, 0x00, 0x4C,
        0x00, 0x26, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x80, 0x80, color.r, color.g, color.b,
    ]
}

fn lighting_packet(color: Color) -> [u8; 64] {
    let payload = lighting_payload(color);
    let mut checksum = u16::from(0x21u8) | (u16::from(0x12u8) << 8);
    let mut index = 0;
    while index < payload.len() {
        let mut word = u16::from(payload[index]);
        if index + 1 < payload.len() {
            word |= u16::from(payload[index + 1]) << 8;
        }
        checksum = checksum.wrapping_add(word);
        index += 2;
    }
    let mut packet = [0u8; 64];
    packet[0] = 0x21;
    packet[1] = 0x12;
    packet[2] = checksum as u8;
    packet[3] = (checksum >> 8) as u8;
    packet[4..4 + payload.len()].copy_from_slice(&payload);
    packet
}

fn write_packet(device: &HidDevice, packet: &[u8; 64]) -> Result<(), DeviceError> {
    let mut report = [0u8; 65];
    report[1..].copy_from_slice(packet);
    device.write(&report).map_err(io)?;
    let mut buf = [0u8; 64];
    for _ in 0..16 {
        match device.read_timeout(&mut buf, 0) {
            Ok(read) if read > 0 => {}
            _ => break,
        }
    }
    Ok(())
}

pub struct SayoDevice {
    descriptor: DeviceDescriptor,
    positions: [Point2D; 1],
    device: Mutex<HidDevice>,
}

impl SayoDevice {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.usage_page() != 0xFF11 || info.usage() != 0x0002 {
            return Err(io("unexpected collection"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "sayodevice-e1".into(),
                vendor: "SayoDevice".into(),
                model: "SayoDevice E1".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Underglow".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: [Point2D { x: 0.5, y: 0.5 }],
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for SayoDevice {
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
        let color = colors.first().copied().unwrap_or(Color::BLACK);
        let device = self.device.lock().map_err(io)?;
        write_packet(&device, &lighting_packet(color))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighting_packet_matches_openrgb() {
        let packet = lighting_packet(Color::new(1, 2, 3));
        assert_eq!(&packet[..4], &[0x21, 0x12, packet[2], packet[3]]);
        assert_eq!(&packet[4..31], &lighting_payload(Color::new(1, 2, 3)));
        assert_eq!(packet[24], 0xC0);
        let mut checksum = 0x1221u16;
        let payload = lighting_payload(Color::new(1, 2, 3));
        let mut index = 0;
        while index < payload.len() {
            let mut word = u16::from(payload[index]);
            if index + 1 < payload.len() {
                word |= u16::from(payload[index + 1]) << 8;
            }
            checksum = checksum.wrapping_add(word);
            index += 2;
        }
        assert_eq!(packet[2], checksum as u8);
        assert_eq!(packet[3], (checksum >> 8) as u8);
        assert!(packet[31..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_catalog_row_is_the_e1() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x8089);
        assert_eq!(found[0].1, 0x0007);
        assert_eq!(found[0].4, 0xFF11);
        assert_eq!(found[0].5, 0x0002);
    }
}
