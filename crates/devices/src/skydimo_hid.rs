//! Skydimo SK0902 HID matrix.
//!
//! Packets follow OpenRGB `SkydimoHIDController` (GPL-2.0-or-later). Each
//! 64-byte output report starts with report id `01`, the start LED, and a
//! reserved zero, then up to 60 bytes of green, red, blue. The last byte
//! is CRC-8 with polynomial `0x07` over the first 63 bytes. The frame ends
//! with `01 FF FF`, LED count 49, and `0x1E` at byte 60. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectSkydimoHIDControllers";

const LEDS: usize = 49;
const FRAME: usize = LEDS * 3;
const CHUNK: usize = 60;

const POSITIONS: [(u8, u8); LEDS] = [
    (0, 6),
    (0, 5),
    (0, 4),
    (0, 3),
    (0, 2),
    (0, 1),
    (0, 0),
    (1, 0),
    (1, 1),
    (1, 2),
    (1, 3),
    (1, 4),
    (1, 5),
    (1, 6),
    (2, 6),
    (2, 5),
    (2, 4),
    (2, 3),
    (2, 2),
    (2, 1),
    (2, 0),
    (3, 0),
    (3, 1),
    (3, 2),
    (3, 3),
    (3, 4),
    (3, 5),
    (3, 6),
    (4, 6),
    (4, 5),
    (4, 4),
    (4, 3),
    (4, 2),
    (4, 1),
    (4, 0),
    (5, 0),
    (5, 1),
    (5, 2),
    (5, 3),
    (5, 4),
    (5, 5),
    (5, 6),
    (6, 6),
    (6, 5),
    (6, 4),
    (6, 3),
    (6, 2),
    (6, 1),
    (6, 0),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Skydimo SK0902: {err}"))
}

fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for byte in data {
        crc ^= *byte;
        for _ in 0..8 {
            if crc & 0x80 != 0 {
                crc = (crc << 1) ^ 0x07;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

fn frame_bytes(colors: &[Color]) -> [u8; FRAME] {
    let mut frame = [0u8; FRAME];
    for (index, color) in colors.iter().enumerate().take(LEDS) {
        frame[index * 3] = color.g;
        frame[index * 3 + 1] = color.r;
        frame[index * 3 + 2] = color.b;
    }
    frame
}

fn data_packet(start_led: u8, chunk: &[u8]) -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 0x01;
    packet[1] = start_led;
    packet[2] = 0x00;
    let length = chunk.len().min(CHUNK);
    packet[3..3 + length].copy_from_slice(&chunk[..length]);
    packet[63] = crc8(&packet[..63]);
    packet
}

fn end_packet() -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 0x01;
    packet[1] = 0xFF;
    packet[2] = 0xFF;
    packet[3] = LEDS as u8;
    packet[60] = 0x1E;
    packet
}

fn positions() -> Vec<Point2D> {
    POSITIONS
        .iter()
        .map(|(column, row)| Point2D {
            x: f32::from(*column) / 6.0,
            y: f32::from(*row) / 6.0,
        })
        .collect()
}

pub struct SkydimoHid {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
}

impl SkydimoHid {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "skydimo-sk0902".into(),
                vendor: "Skydimo".into(),
                model: "Skydimo SK0902".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Matrix".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: positions(),
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for SkydimoHid {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let frame = frame_bytes(colors);
        let device = self.device.lock().map_err(io)?;
        let mut offset = 0;
        while offset < FRAME {
            let length = (FRAME - offset).min(CHUNK);
            let start = (offset / 3) as u8;
            device
                .write(&data_packet(start, &frame[offset..offset + length]))
                .map_err(io)?;
            offset += length;
        }
        device.write(&end_packet()).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        let frame = frame_bytes(&[Color::new(1, 2, 3)]);
        assert_eq!(&frame[..3], &[2, 1, 3]);
        let packet = data_packet(0, &frame[..60]);
        assert_eq!(&packet[..6], &[0x01, 0x00, 0x00, 2, 1, 3]);
        assert_eq!(packet[63], crc8(&packet[..63]));
        let end = end_packet();
        assert_eq!(&end[..4], &[0x01, 0xFF, 0xFF, 49]);
        assert_eq!(end[60], 0x1E);
        assert_eq!(positions().len(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_sk0902() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1A86);
        assert_eq!(found[0].1, 0xE316);
        assert_eq!(found[0].2, 0);
    }
}
