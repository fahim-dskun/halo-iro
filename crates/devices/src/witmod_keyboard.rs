//! Witmod GK8110 and GK8120 keyboards.
//!
//! Reports follow OpenRGB `WitmodKeyboardController` (GPL-2.0-or-later).
//! Open asks for the model string with `01 0D` and reads the reply with a
//! bounded wait. GK8120 is the 104-key board and GK8110 is the 87-key
//! board. An unanswered or unknown reply keeps the 87-key layout. Custom
//! color is eight 64-byte writes with report id 1 and command `0x0F`.
//! Each key color is red, green, blue at the layout offset. The keyboard
//! saves the frame, so an unchanged frame is not written again. OpenRGB
//! LED updates write colors without selecting custom mode; the port
//! selects custom mode `0x0A` on a channel write so the keys show. Key
//! order follows OpenRGB's ANSI layout manager.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectWitmodKeyboard";

const TKL: [(u8, u8, u16); 87] = [
    (0, 0, 7),
    (0, 2, 13),
    (0, 3, 16),
    (0, 4, 19),
    (0, 5, 22),
    (0, 6, 28),
    (0, 7, 31),
    (0, 8, 34),
    (0, 9, 37),
    (0, 10, 40),
    (0, 11, 43),
    (0, 12, 46),
    (0, 13, 49),
    (0, 14, 52),
    (0, 15, 55),
    (0, 16, 58),
    (1, 0, 83),
    (1, 1, 86),
    (1, 2, 89),
    (1, 3, 92),
    (1, 4, 95),
    (1, 5, 98),
    (1, 6, 101),
    (1, 7, 104),
    (1, 8, 107),
    (1, 9, 110),
    (1, 10, 113),
    (1, 11, 116),
    (1, 12, 119),
    (1, 13, 135),
    (1, 14, 138),
    (1, 15, 141),
    (1, 16, 144),
    (2, 0, 159),
    (2, 1, 162),
    (2, 2, 165),
    (2, 3, 168),
    (2, 4, 171),
    (2, 5, 174),
    (2, 6, 177),
    (2, 7, 180),
    (2, 8, 183),
    (2, 9, 186),
    (2, 10, 199),
    (2, 11, 202),
    (2, 12, 205),
    (2, 13, 211),
    (2, 14, 214),
    (2, 15, 217),
    (2, 16, 220),
    (3, 0, 235),
    (3, 1, 241),
    (3, 2, 244),
    (3, 3, 247),
    (3, 4, 250),
    (3, 5, 263),
    (3, 6, 266),
    (3, 7, 269),
    (3, 8, 272),
    (3, 9, 275),
    (3, 10, 278),
    (3, 11, 281),
    (3, 13, 287),
    (4, 0, 311),
    (4, 2, 327),
    (4, 3, 330),
    (4, 4, 333),
    (4, 5, 336),
    (4, 6, 339),
    (4, 7, 342),
    (4, 8, 345),
    (4, 9, 348),
    (4, 10, 351),
    (4, 11, 354),
    (4, 13, 363),
    (4, 15, 369),
    (5, 0, 397),
    (5, 1, 400),
    (5, 2, 403),
    (5, 6, 415),
    (5, 10, 427),
    (5, 11, 430),
    (5, 12, 433),
    (5, 13, 436),
    (5, 14, 442),
    (5, 15, 455),
    (5, 16, 458),
];

const FULL: [(u8, u8, u16); 104] = [
    (0, 0, 7),
    (0, 2, 13),
    (0, 3, 16),
    (0, 4, 19),
    (0, 5, 22),
    (0, 6, 28),
    (0, 7, 31),
    (0, 8, 34),
    (0, 9, 37),
    (0, 10, 40),
    (0, 11, 43),
    (0, 12, 46),
    (0, 13, 49),
    (0, 14, 52),
    (0, 15, 55),
    (0, 16, 58),
    (1, 0, 83),
    (1, 1, 86),
    (1, 2, 89),
    (1, 3, 92),
    (1, 4, 95),
    (1, 5, 98),
    (1, 6, 101),
    (1, 7, 104),
    (1, 8, 107),
    (1, 9, 110),
    (1, 10, 113),
    (1, 11, 116),
    (1, 12, 119),
    (1, 13, 135),
    (1, 14, 138),
    (1, 15, 141),
    (1, 16, 144),
    (1, 17, 147),
    (1, 18, 150),
    (1, 19, 153),
    (1, 20, 156),
    (2, 0, 159),
    (2, 1, 162),
    (2, 2, 165),
    (2, 3, 168),
    (2, 4, 171),
    (2, 5, 174),
    (2, 6, 177),
    (2, 7, 180),
    (2, 8, 183),
    (2, 9, 186),
    (2, 10, 199),
    (2, 11, 202),
    (2, 12, 205),
    (2, 13, 211),
    (2, 14, 214),
    (2, 15, 217),
    (2, 16, 220),
    (2, 17, 223),
    (2, 18, 226),
    (2, 19, 229),
    (2, 20, 232),
    (3, 0, 235),
    (3, 1, 241),
    (3, 2, 244),
    (3, 3, 247),
    (3, 4, 250),
    (3, 5, 263),
    (3, 6, 266),
    (3, 7, 269),
    (3, 8, 272),
    (3, 9, 275),
    (3, 10, 278),
    (3, 11, 281),
    (3, 13, 287),
    (3, 17, 299),
    (3, 18, 302),
    (3, 19, 305),
    (4, 0, 311),
    (4, 2, 327),
    (4, 3, 330),
    (4, 4, 333),
    (4, 5, 336),
    (4, 6, 339),
    (4, 7, 342),
    (4, 8, 345),
    (4, 9, 348),
    (4, 10, 351),
    (4, 11, 354),
    (4, 13, 363),
    (4, 15, 369),
    (4, 17, 375),
    (4, 18, 378),
    (4, 19, 391),
    (4, 20, 394),
    (5, 0, 397),
    (5, 1, 400),
    (5, 2, 403),
    (5, 6, 415),
    (5, 10, 427),
    (5, 11, 430),
    (5, 12, 433),
    (5, 13, 436),
    (5, 14, 442),
    (5, 15, 455),
    (5, 16, 458),
    (5, 18, 461),
    (5, 19, 467),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Witmod keyboard: {err}"))
}

fn custom_mode() -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 1;
    packet[1] = 7;
    packet[6] = 0x0A;
    packet[7] = 4;
    packet
}

fn color_packets(keys: &[(u8, u8, u16)], colors: &[Color]) -> [[u8; 64]; 8] {
    let mut bank = [0u8; 512];
    for (index, color) in colors.iter().enumerate().take(keys.len()) {
        let offset = keys[index].2 as usize;
        bank[offset - 1] = color.r;
        bank[offset] = color.g;
        bank[offset + 1] = color.b;
    }
    let mut packets = [[0u8; 64]; 8];
    for (index, packet) in packets.iter_mut().enumerate() {
        packet[0] = 1;
        packet[1] = 0x0F;
        packet[4] = index as u8;
        packet[5] = if index == 7 { 0x12 } else { 0x36 };
        packet[6..].copy_from_slice(&bank[index * 64 + 6..index * 64 + 64]);
    }
    packets
}

fn positions(keys: &[(u8, u8, u16)]) -> Vec<Point2D> {
    let max_col = keys.iter().map(|key| key.1).max().unwrap_or(1).max(1);
    let max_row = keys.iter().map(|key| key.0).max().unwrap_or(1).max(1);
    keys.iter()
        .map(|(row, column, _)| Point2D {
            x: f32::from(*column) / f32::from(max_col),
            y: f32::from(*row) / f32::from(max_row),
        })
        .collect()
}

fn read_full(device: &HidDevice) -> bool {
    let mut request = [0u8; 64];
    request[0] = 1;
    request[1] = 0x0D;
    if device.write(&request).is_err() {
        return false;
    }
    for _ in 0..10 {
        let mut reply = [0u8; 64];
        let Ok(read) = device.read_timeout(&mut reply, 150) else {
            continue;
        };
        if read == 0 || reply[0] != 1 || reply[1] != 0x0D {
            continue;
        }
        let start = reply[2..]
            .iter()
            .position(|byte| *byte > b' ')
            .map(|offset| offset + 2)
            .unwrap_or(reply.len());
        if start >= reply.len() || reply[start] == 0 {
            continue;
        }
        let text = String::from_utf8_lossy(&reply[start..]);
        return text.contains("GK8120");
    }
    false
}

pub struct WitmodKeyboard {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
    keys: &'static [(u8, u8, u16)],
    custom: bool,
    last: Option<Vec<Color>>,
}

impl WitmodKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 2 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        let full = read_full(&device);
        let keys = if full { &FULL[..] } else { &TKL[..] };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "witmod-keyboard".into(),
                vendor: "Witmod".into(),
                model: if full {
                    "Witmod GK8120".into()
                } else {
                    "Witmod GK8110".into()
                },
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: keys.len(),
                    max_led_count: keys.len(),
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: positions(keys),
            device: Mutex::new(device),
            keys,
            custom: false,
            last: None,
        })
    }
}

impl RgbDevice for WitmodKeyboard {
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
        if colors.len() != self.keys.len() {
            return Err(io("unexpected LED count"));
        }
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        let packets = color_packets(self.keys, colors);
        let device = self.device.lock().map_err(io)?;
        if !self.custom {
            device.write(&custom_mode()).map_err(io)?;
            thread::sleep(Duration::from_millis(10));
        }
        for packet in packets {
            device.write(&packet).map_err(io)?;
        }
        thread::sleep(Duration::from_millis(10));
        drop(device);
        self.custom = true;
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_packets_match_openrgb() {
        let mode = custom_mode();
        assert_eq!(&mode[..8], &[1, 7, 0, 0, 0, 0, 0x0A, 4]);
        let mut colors = vec![Color::BLACK; TKL.len()];
        colors[0] = Color::new(1, 2, 3);
        let packets = color_packets(&TKL, &colors);
        assert_eq!(&packets[0][..6], &[1, 0x0F, 0, 0, 0, 0x36]);
        assert_eq!(&packets[0][6..9], &[1, 2, 3]);
        assert_eq!(&packets[7][..6], &[1, 0x0F, 0, 0, 7, 0x12]);
        assert_eq!(TKL.len(), 87);
        assert_eq!(FULL.len(), 104);
        assert_eq!(positions(&TKL).len(), TKL.len());
    }

    #[test]
    fn the_catalog_row_is_the_witmod_keyboard() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x0416);
        assert_eq!(found[0].1, 0xC345);
        assert_eq!(found[0].2, 2);
    }
}
