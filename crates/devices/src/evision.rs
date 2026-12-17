//! EVision keyboards sold under Redragon, Glorious, Ajazz, Tecware and other names.
//!
//! Protocol facts follow OpenRGB's EVisionKeyboardController (GPL-2.0-or-later).
//! Reports are 64 bytes. Byte 0 is report id `0x04`. Bytes 1 and 2 are a
//! little-endian sum of bytes 3 through 63. Custom colours are command `0x11`:
//! byte 4 is the chunk length, bytes 5 and 6 are the little-endian offset, and
//! the RGB bytes start at byte 8. Each chunk is at most 54 bytes, so 126 keys
//! take seven packets. The keyboard has no volatile direct mode. Custom mode
//! `0x14` is written once at full brightness, and every colour write is stored
//! on the board, so identical frames are not sent again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectEVisionKeyboards";

const REPORT_LEN: usize = 64;
const LEDS: usize = 126;
const CHUNK: usize = 0x36;
const COLOR_BYTES: usize = LEDS * 3;
const CMD_PARAMETER: u8 = 0x06;
const CMD_COLOR: u8 = 0x11;
const MODE_CUSTOM: u8 = 0x14;
const BRIGHTNESS_MAX: u8 = 0x04;
const NA: u16 = u16::MAX;

const MATRIX: [[u16; 23]; 6] = [
    [
        0, NA, 1, 2, 3, 4, NA, 5, 6, 7, 8, NA, 9, 10, 11, 12, 14, 15, 16, NA, NA, NA, NA,
    ],
    [
        21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, NA, 32, 33, 34, NA, 35, 36, 37, 38, 39, 40, 41,
    ],
    [
        42, NA, 43, 44, 45, 46, NA, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62,
    ],
    [
        63, NA, 64, 65, 66, 67, NA, 68, 69, 70, 71, 72, 73, 74, 76, NA, NA, NA, NA, 80, 81, 82, NA,
    ],
    [
        84, NA, 86, 87, 88, 89, NA, 90, NA, 91, 92, 93, 94, 95, 97, NA, NA, 99, NA, 101, 102, 103,
        104,
    ],
    [
        105, 106, 107, NA, NA, NA, NA, 108, NA, NA, NA, NA, 109, 110, 111, 113, 119, 120, 121, 123,
        NA, 124, NA,
    ],
];

pub struct EVisionKeyboard {
    descriptor: DeviceDescriptor,
    handle: Mutex<HidDevice>,
    positions: Vec<Point2D>,
    last: Option<Vec<Color>>,
}

impl EVisionKeyboard {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let handle = info.open_device(api).map_err(io)?;
        send(&handle, &custom_mode_packet())?;
        let pid = info.product_id();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("evision-{pid:04x}"),
                vendor: "EVision".into(),
                model: name.trim_start_matches("EVision ").into(),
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
            handle: Mutex::new(handle),
            positions: positions(),
            last: None,
        })
    }
}

impl RgbDevice for EVisionKeyboard {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }
    fn reported_led_count(&self, _info: &ChannelInfo) -> Option<usize> {
        Some(LEDS)
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        if self.last.as_deref() == Some(leds) {
            return Ok(());
        }
        let handle = self.handle.get_mut().map_err(io)?;
        for packet in color_packets(leds) {
            send(handle, &packet)?;
        }
        self.last = Some(leds.to_vec());
        Ok(())
    }
}

fn positions() -> Vec<Point2D> {
    let mut placed = vec![None; LEDS];
    for (row, line) in MATRIX.iter().enumerate() {
        for (col, &led) in line.iter().enumerate() {
            if led == NA {
                continue;
            }
            let index = usize::from(led);
            if index < LEDS {
                placed[index] = Some(Point2D {
                    x: col as f32,
                    y: row as f32,
                });
            }
        }
    }
    let mut extra = 0.0;
    placed
        .into_iter()
        .map(|point| {
            point.unwrap_or_else(|| {
                let point = Point2D { x: extra, y: 6.0 };
                extra += 1.0;
                point
            })
        })
        .collect()
}

fn custom_mode_packet() -> [u8; REPORT_LEN] {
    let mut packet = [0u8; REPORT_LEN];
    packet[0] = 0x04;
    packet[3] = CMD_PARAMETER;
    packet[4] = 8;
    packet[8] = MODE_CUSTOM;
    packet[9] = BRIGHTNESS_MAX;
    checksum(&mut packet);
    packet
}

fn color_packets(leds: &[Color]) -> Vec<[u8; REPORT_LEN]> {
    let mut data = [0u8; COLOR_BYTES];
    for (index, color) in leds.iter().take(LEDS).enumerate() {
        let at = index * 3;
        data[at] = color.r;
        data[at + 1] = color.g;
        data[at + 2] = color.b;
    }
    let mut packets = Vec::new();
    let mut offset = 0;
    while offset < COLOR_BYTES {
        let size = (COLOR_BYTES - offset).min(CHUNK);
        let mut packet = [0u8; REPORT_LEN];
        packet[0] = 0x04;
        packet[3] = CMD_COLOR;
        packet[4] = size as u8;
        packet[5] = (offset & 0xff) as u8;
        packet[6] = (offset >> 8) as u8;
        packet[8..8 + size].copy_from_slice(&data[offset..offset + size]);
        checksum(&mut packet);
        packets.push(packet);
        offset += size;
    }
    packets
}

fn checksum(packet: &mut [u8; REPORT_LEN]) {
    let sum = packet[3..].iter().map(|byte| u16::from(*byte)).sum::<u16>();
    packet[1] = sum as u8;
    packet[2] = (sum >> 8) as u8;
}

fn send(handle: &HidDevice, packet: &[u8; REPORT_LEN]) -> Result<(), DeviceError> {
    if handle.write(packet).map_err(io)? != packet.len() {
        return Err(io("short write"));
    }
    let mut reply = [0u8; REPORT_LEN];
    let _ = handle.read_timeout(&mut reply, 50);
    Ok(())
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("EVision keyboard: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color { r: 255, g: 0, b: 0 };

    #[test]
    fn every_catalog_row_maps_to_this_detector() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 14);
    }

    #[test]
    fn custom_mode_and_color_packets_match_openrgb() {
        let mode = custom_mode_packet();
        assert_eq!(mode[0], 0x04);
        assert_eq!(&mode[3..6], &[CMD_PARAMETER, 8, 0]);
        assert_eq!(
            &mode[8..16],
            &[MODE_CUSTOM, BRIGHTNESS_MAX, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!((mode[1], mode[2]), (0x26, 0));

        let mut leds = vec![Color::default(); LEDS];
        leds[0] = RED;
        leds[125] = Color { r: 1, g: 2, b: 3 };
        let packets = color_packets(&leds);
        assert_eq!(packets.len(), 7);
        assert_eq!(packets[0][3], CMD_COLOR);
        assert_eq!(packets[0][4], 0x36);
        assert_eq!((packets[0][5], packets[0][6]), (0, 0));
        assert_eq!(&packets[0][8..11], &[255, 0, 0]);
        assert_eq!((packets[1][5], packets[1][6]), (0x36, 0));
        assert_eq!(&packets[6][8 + 51..8 + 54], &[1, 2, 3]);
        let sum = packets[0][3..]
            .iter()
            .map(|byte| u16::from(*byte))
            .sum::<u16>();
        assert_eq!(packets[0][1], sum as u8);
        assert_eq!(packets[0][2], (sum >> 8) as u8);
    }

    #[test]
    fn matrix_places_keys_inside_the_board() {
        let points = positions();
        assert_eq!(points.len(), LEDS);
        assert_eq!(points[0], Point2D { x: 0.0, y: 0.0 });
        assert_eq!(points[124], Point2D { x: 21.0, y: 5.0 });
        assert!(points.iter().all(|point| point.y <= 6.0));
    }
}
