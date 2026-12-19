//! Skyloong GK104 Pro keyboard.
//!
//! Packets follow OpenRGB `SkyloongGK104ProController` (GPL-2.0-or-later).
//! Every packet is 65 bytes. Byte 1 is the command and byte 2 is the
//! subcommand. The CRC-16/CCITT-FALSE of the packet, with the checksum
//! bytes left at zero, is stored little endian at bytes 7 and 8. Open
//! sends ping `0x0C`, online mode `0x0B 0x05`, and ping again. Closing
//! the keyboard sends offline mode `0x0B 0x04`. Each key is four bytes,
//! red, green, blue, and brightness 127, at firmware index times four.
//! The 528-byte frame is written in 56-byte chunks with command `0x1A`
//! subcommand `0x01`. The save subcommand `0x02` is not sent. Key order
//! and firmware indices follow OpenRGB's full ANSI layout plus the GK104
//! overlay, including the layout manager's swap insert quirk that places
//! the split space keys ahead of the keys beside them.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectSkyloongGK104Pro";

const LEDS: usize = 106;
const FRAME: usize = 528;
const CHUNK: usize = 56;
const BRIGHTNESS: u8 = 127;

const KEYS: [(u8, u8, u8); LEDS] = [
    (0, 0, 0),
    (0, 2, 2),
    (0, 3, 3),
    (0, 4, 4),
    (0, 5, 5),
    (0, 6, 7),
    (0, 7, 8),
    (0, 8, 9),
    (0, 9, 10),
    (0, 10, 11),
    (0, 11, 12),
    (0, 12, 13),
    (0, 13, 14),
    (0, 14, 15),
    (0, 15, 16),
    (0, 16, 17),
    (1, 0, 22),
    (1, 1, 23),
    (1, 2, 24),
    (1, 3, 25),
    (1, 4, 26),
    (1, 5, 27),
    (1, 6, 28),
    (1, 7, 29),
    (1, 8, 30),
    (1, 9, 31),
    (1, 10, 32),
    (1, 11, 33),
    (1, 12, 34),
    (1, 13, 36),
    (1, 14, 37),
    (1, 15, 38),
    (1, 16, 39),
    (1, 17, 40),
    (1, 18, 41),
    (1, 19, 42),
    (1, 20, 43),
    (2, 0, 44),
    (2, 1, 45),
    (2, 2, 46),
    (2, 3, 47),
    (2, 4, 48),
    (2, 5, 49),
    (2, 6, 50),
    (2, 7, 51),
    (2, 8, 52),
    (2, 9, 53),
    (2, 10, 54),
    (2, 11, 55),
    (2, 12, 56),
    (2, 13, 58),
    (2, 14, 59),
    (2, 15, 60),
    (2, 16, 61),
    (2, 17, 62),
    (2, 18, 63),
    (2, 19, 64),
    (2, 20, 65),
    (3, 0, 66),
    (3, 1, 67),
    (3, 2, 68),
    (3, 3, 69),
    (3, 4, 70),
    (3, 5, 71),
    (3, 6, 72),
    (3, 7, 73),
    (3, 8, 74),
    (3, 9, 75),
    (3, 10, 76),
    (3, 11, 77),
    (3, 13, 79),
    (3, 17, 84),
    (3, 18, 85),
    (3, 19, 86),
    (4, 0, 88),
    (4, 2, 90),
    (4, 3, 91),
    (4, 4, 92),
    (4, 5, 93),
    (4, 6, 94),
    (4, 7, 95),
    (4, 8, 96),
    (4, 9, 97),
    (4, 10, 98),
    (4, 11, 99),
    (4, 12, 102),
    (4, 15, 104),
    (4, 17, 106),
    (4, 18, 107),
    (4, 19, 108),
    (4, 20, 109),
    (5, 0, 110),
    (5, 1, 111),
    (5, 4, 114),
    (5, 2, 112),
    (5, 8, 118),
    (5, 6, 116),
    (5, 10, 120),
    (5, 11, 121),
    (5, 12, 122),
    (5, 13, 124),
    (5, 14, 125),
    (5, 15, 126),
    (5, 16, 127),
    (5, 18, 128),
    (5, 19, 130),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Skyloong GK104 Pro: {err}"))
}

fn crc16(buffer: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for byte in buffer {
        crc ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

fn finish(packet: &mut [u8; 65]) {
    packet[7] = 0;
    packet[8] = 0;
    let crc = crc16(packet);
    packet[7] = crc as u8;
    packet[8] = (crc >> 8) as u8;
}

fn command(command: u8, sub: u8) -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[1] = command;
    packet[2] = sub;
    finish(&mut packet);
    packet
}

fn chunk_packet(address: usize, data: &[u8]) -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[1] = 0x1A;
    packet[2] = 0x01;
    let header = address | ((data.len() << 24) & 0xFF00_0000);
    packet[3] = header as u8;
    packet[4] = (header >> 8) as u8;
    packet[5] = (header >> 16) as u8;
    packet[6] = (header >> 24) as u8;
    packet[9..9 + data.len()].copy_from_slice(data);
    finish(&mut packet);
    packet
}

fn frame_bytes(colors: &[Color]) -> [u8; FRAME] {
    let mut frame = [0u8; FRAME];
    for (index, color) in colors.iter().enumerate().take(LEDS) {
        let slot = usize::from(KEYS[index].2) * 4;
        frame[slot] = color.r;
        frame[slot + 1] = color.g;
        frame[slot + 2] = color.b;
        frame[slot + 3] = BRIGHTNESS;
    }
    frame
}

fn positions() -> Vec<Point2D> {
    KEYS.iter()
        .map(|(row, column, _)| Point2D {
            x: f32::from(*column) / 20.0,
            y: f32::from(*row) / 5.0,
        })
        .collect()
}

fn send(device: &HidDevice, packet: &[u8; 65]) -> Result<(), DeviceError> {
    device.write(packet).map_err(io)?;
    Ok(())
}

pub struct SkyloongGk104 {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
    last: Option<Vec<Color>>,
}

impl SkyloongGk104 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        send(&device, &command(0x0C, 0x00))?;
        send(&device, &command(0x0B, 0x05))?;
        send(&device, &command(0x0C, 0x00))?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "skyloong-gk104-pro".into(),
                vendor: "Skyloong".into(),
                model: "Skyloong GK104 Pro".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: positions(),
            device: Mutex::new(device),
            last: None,
        })
    }
}

impl RgbDevice for SkyloongGk104 {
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
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        let frame = frame_bytes(colors);
        let device = self.device.lock().map_err(io)?;
        let mut address = 0;
        while address < FRAME {
            let length = (FRAME - address).min(CHUNK);
            send(
                &device,
                &chunk_packet(address, &frame[address..address + length]),
            )?;
            address += length;
        }
        drop(device);
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

impl Drop for SkyloongGk104 {
    fn drop(&mut self) {
        if let Ok(device) = self.device.lock() {
            let _ = send(&device, &command(0x0B, 0x04));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        let ping = command(0x0C, 0x00);
        assert_eq!(&ping[1..3], &[0x0C, 0x00]);
        assert_eq!(&ping[7..9], &[0xC6, 0xAA]);
        let online = command(0x0B, 0x05);
        assert_eq!(&online[7..9], &[0x36, 0xCD]);
        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let frame = frame_bytes(&colors);
        assert_eq!(&frame[..4], &[1, 2, 3, 127]);
        let chunk = chunk_packet(0, &frame[..56]);
        assert_eq!(&chunk[1..7], &[0x1A, 0x01, 0x00, 0x00, 0x00, 56]);
        assert_eq!(&chunk[9..13], &[1, 2, 3, 127]);
        let mut zero_chunk = [0u8; 65];
        zero_chunk[1] = 0x1A;
        zero_chunk[2] = 0x01;
        zero_chunk[6] = 56;
        assert_eq!(crc16(&zero_chunk), 0x1F93);
        assert_eq!(KEYS.len(), LEDS);
        assert_eq!(positions().len(), LEDS);
        assert_eq!(KEYS[93].2, 114);
        assert_eq!(KEYS[95].2, 118);
    }

    #[test]
    fn the_catalog_row_is_the_gk104_pro() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1EA7);
        assert_eq!(found[0].1, 0x0907);
        assert_eq!(found[0].2, 1);
    }
}
