//! Ducky Shine 7, One 2 RGB, and One 2 RGB TKL.
//!
//! Reports follow OpenRGB `DuckyKeyboardController` (GPL-2.0-or-later). Direct
//! mode starts with `00 41 01`. Each frame is an initialize packet, eight color
//! packets, and a terminate packet, with a 2 ms pause after every write. The
//! first color packet carries 40 color bytes and each later packet carries 60.
//! The color buffer is 155 RGB triples. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectDuckyKeyboardControllers";

const FULL_PID: u16 = 0x0348;
const TKL_PID: u16 = 0x0356;
const COLOR_BYTES: usize = 155 * 3;
const PAUSE: Duration = Duration::from_millis(2);
const NA: u32 = 0xFFFF_FFFF;

const MATRIX_FULL: [[u32; 23]; 6] = [
    [
        0, NA, 12, 18, 24, 30, NA, 42, 48, 54, 60, NA, 66, 72, 78, 84, 90, 96, 102, 108, 114, 120,
        126,
    ],
    [
        1, 7, 13, 19, 25, 31, 37, 43, 49, 55, 61, NA, 67, 73, 85, NA, 91, 97, 103, 109, 115, 121,
        127,
    ],
    [
        2, NA, 8, 14, 20, 26, NA, 32, 38, 44, 50, 56, 62, 68, 74, 86, 92, 98, 104, 110, 116, 122,
        128,
    ],
    [
        3, NA, 9, 15, 21, 27, NA, 33, 39, 45, 51, 57, 63, 69, 75, 87, NA, NA, NA, 111, 117, 123, NA,
    ],
    [
        4, 10, 16, 22, 28, 34, NA, 40, NA, 46, 52, 58, 64, 70, 82, NA, NA, 100, NA, 112, 118, 124,
        131,
    ],
    [
        5, 11, 17, NA, NA, NA, NA, 41, NA, NA, NA, NA, 65, 77, 83, 89, 95, 101, 107, 113, NA, 125,
        NA,
    ],
];

const MATRIX_TKL: [[u32; 19]; 6] = [
    [
        0, NA, 12, 18, 24, 30, NA, 42, 48, 54, 60, NA, 66, 72, 78, 84, 90, 96, 102,
    ],
    [
        1, 7, 13, 19, 25, 31, 37, 43, 49, 55, 61, NA, 67, 73, 85, NA, 91, 97, 103,
    ],
    [
        2, NA, 8, 14, 20, 26, NA, 32, 38, 44, 50, 56, 62, 68, 74, 86, 92, 98, 104,
    ],
    [
        3, NA, 9, 15, 21, 27, NA, 33, 39, 45, 51, 57, 63, 69, 75, 87, NA, NA, NA,
    ],
    [
        4, 10, 16, 22, 28, 34, NA, 40, NA, 46, 52, 58, 64, 70, 82, NA, NA, 100, NA,
    ],
    [
        5, 11, 17, NA, NA, NA, NA, 41, NA, NA, NA, NA, 65, 77, 83, 89, 95, 101, 107,
    ],
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Ducky keyboard: {err}"))
}

fn led_count(pid: u16) -> Option<usize> {
    match pid {
        FULL_PID => Some(132),
        TKL_PID => Some(108),
        _ => None,
    }
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        FULL_PID => Some("Ducky Shine 7/Ducky One 2 RGB"),
        TKL_PID => Some("Ducky One 2 RGB TKL"),
        _ => None,
    }
}

fn positions(pid: u16) -> Vec<Point2D> {
    let count = led_count(pid).unwrap_or(0);
    let mut points = vec![Point2D { x: 0.0, y: 0.0 }; count];
    let width = if pid == TKL_PID { 19 } else { 23 };
    let place = |points: &mut [Point2D], row: usize, col: usize, led: u32| {
        if led != NA && (led as usize) < points.len() {
            points[led as usize] = Point2D {
                x: col as f32 / (width - 1) as f32,
                y: row as f32 / 5.0,
            };
        }
    };
    if pid == TKL_PID {
        for (row, cells) in MATRIX_TKL.iter().enumerate() {
            for (col, led) in cells.iter().enumerate() {
                place(&mut points, row, col, *led);
            }
        }
    } else {
        for (row, cells) in MATRIX_FULL.iter().enumerate() {
            for (col, led) in cells.iter().enumerate() {
                place(&mut points, row, col, *led);
            }
        }
    }
    points
}

fn blank() -> [u8; 65] {
    [0u8; 65]
}

fn initialize_packet() -> [u8; 65] {
    let mut packet = blank();
    packet[1] = 0x41;
    packet[2] = 0x01;
    packet
}

fn initialize_color_packet() -> [u8; 65] {
    let mut packet = blank();
    packet[1] = 0x56;
    packet[2] = 0x81;
    packet[5] = 0x01;
    packet[9] = 0x08;
    packet[13..17].fill(0xAA);
    packet
}

fn color_packet(packet_id: u8, color_data: &[u8]) -> ([u8; 65], usize) {
    let mut packet = blank();
    packet[1] = 0x56;
    packet[2] = 0x83;
    packet[3] = packet_id;
    let start = if packet_id == 0 {
        packet[5] = 0x01;
        packet[9] = 0x80;
        packet[10] = 0x01;
        packet[12] = 0xC1;
        packet[17..21].fill(0xFF);
        0x19
    } else {
        0x05
    };
    let room = 65 - start;
    let sent = color_data.len().min(room);
    packet[start..start + sent].copy_from_slice(&color_data[..sent]);
    (packet, sent)
}

fn terminate_packet() -> [u8; 65] {
    let mut packet = blank();
    packet[1] = 0x51;
    packet[2] = 0x28;
    packet[5] = 0xFF;
    packet
}

fn color_bytes(colors: &[Color]) -> [u8; COLOR_BYTES] {
    let mut data = [0u8; COLOR_BYTES];
    for (index, color) in colors.iter().enumerate() {
        let at = index * 3;
        if at + 2 < data.len() {
            data[at] = color.r;
            data[at + 1] = color.g;
            data[at + 2] = color.b;
        }
    }
    data
}

fn write_packet(device: &HidDevice, packet: &[u8; 65]) -> Result<(), DeviceError> {
    device.write(packet).map_err(io)?;
    thread::sleep(PAUSE);
    Ok(())
}

pub struct DuckyKeyboard {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl DuckyKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let count = led_count(pid).ok_or_else(|| io("unknown product"))?;
        let model = model_name(pid).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        write_packet(&device, &initialize_packet())?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("ducky-{pid:04x}"),
                vendor: "Ducky".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: model.into(),
                    default_led_count: count,
                    max_led_count: count,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            positions: positions(pid),
        })
    }
}

impl RgbDevice for DuckyKeyboard {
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
        let expected = self.descriptor.channels[0].max_led_count;
        if colors.len() != expected {
            return Err(io("unexpected LED count"));
        }
        let data = color_bytes(colors);
        let device = self.device.lock().map_err(io)?;
        write_packet(&device, &initialize_color_packet())?;
        let mut offset = 0usize;
        for packet_id in 0..8u8 {
            let (packet, sent) = color_packet(packet_id, &data[offset..]);
            write_packet(&device, &packet)?;
            offset += sent;
        }
        write_packet(&device, &terminate_packet())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let init = initialize_packet();
        assert_eq!(&init[..3], &[0x00, 0x41, 0x01]);
        let start = initialize_color_packet();
        assert_eq!(&start[1..3], &[0x56, 0x81]);
        assert_eq!(start[5], 0x01);
        assert_eq!(start[9], 0x08);
        assert_eq!(&start[13..17], &[0xAA; 4]);
        let colors = color_bytes(&[Color::new(1, 2, 3)]);
        let (first, sent) = color_packet(0, &colors);
        assert_eq!(sent, 40);
        assert_eq!(&first[1..4], &[0x56, 0x83, 0x00]);
        assert_eq!(
            [first[5], first[9], first[10], first[12]],
            [0x01, 0x80, 0x01, 0xC1]
        );
        assert_eq!(&first[17..21], &[0xFF; 4]);
        assert_eq!(&first[0x19..0x1C], &[1, 2, 3]);
        let (second, sent) = color_packet(1, &colors[40..]);
        assert_eq!(sent, 60);
        assert_eq!(&second[1..5], &[0x56, 0x83, 0x01, 0x00]);
        let end = terminate_packet();
        assert_eq!(&end[1..3], &[0x51, 0x28]);
        assert_eq!(end[5], 0xFF);
        let mut carried = 0usize;
        let mut rest = COLOR_BYTES;
        for packet_id in 0..8u8 {
            let take = if packet_id == 0 { 40 } else { 60 }.min(rest);
            carried += take;
            rest -= take;
        }
        assert_eq!(carried, 460);
        assert_eq!(COLOR_BYTES - carried, 5);
    }

    #[test]
    fn every_catalog_row_maps_and_positions_cover_each_led() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in found {
            let pid = row.1 as u16;
            assert_eq!(row.0, 0x04D9);
            assert_eq!(row.2, 1);
            assert_eq!(model_name(pid), Some(row.7));
            let count = led_count(pid).unwrap();
            assert_eq!(positions(pid).len(), count);
        }
        assert_eq!(led_count(FULL_PID), Some(132));
        assert_eq!(led_count(TKL_PID), Some(108));
        assert_eq!(positions(FULL_PID)[0], Point2D { x: 0.0, y: 0.0 });
        assert_eq!(positions(TKL_PID)[107].y, 1.0);
    }
}
