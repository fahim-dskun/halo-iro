//! Das Keyboard 4Q, 5Q, and 5QS.
//!
//! Reports follow OpenRGB `DasKeyboardController` (GPL-2.0-or-later). Each key is
//! its own feature report, then one apply report. The Q button omits the mode byte.
//! A firmware bug needs a short pause after every report. Nothing is stored.
//! The US matrix is used when the version string says layout 16 or 63. Otherwise
//! the EU matrix is used, which is also OpenRGB's fallback.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::time::Duration;

pub const DETECTOR: &str = "DetectDasKeyboardControllers";

const LEDS: usize = 131;
const MODE_DIRECT: u8 = 0x01;
const INIT: [u8; 3] = [0xEA, 0x02, 0xB0];
const APPLY: [u8; 4] = [0xEA, 0x03, 0x78, 0x0A];
const NA: u16 = 0xFFFF;

const MATRIX_US: &[u16] = &[
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 5, NA, 17,
    23, 29, 35, 41, 47, 53, 59, 65, 71, 77, 83, 89, 95, 101, 127, 128, 129, 130, 4, 10, 16, 22, 28,
    34, 40, 46, 52, 58, 64, 70, 76, 82, 88, 94, 100, 106, 112, 118, 124, 3, 9, 15, 21, 27, 33, 39,
    45, 51, 57, 63, 69, 75, 7, 87, 93, 99, 105, 111, 117, 123, 2, 8, 14, 20, 26, 32, 38, 44, 50,
    56, 62, 68, NA, 80, NA, NA, NA, 104, 110, 116, NA, 1, NA, 13, 19, 25, 31, 37, 43, 49, 55, 61,
    67, 79, NA, NA, 91, NA, 103, 109, 115, 122, 0, 6, 12, NA, NA, NA, 36, NA, NA, NA, 60, 66, 72,
    78, 84, 90, 96, 102, NA, 114, NA,
];

const MATRIX_EU: &[u16] = &[
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 126, NA, NA, NA, 5, NA, 17,
    23, 29, 35, 41, 47, 53, 59, 65, 71, 77, 83, 89, 95, 101, 127, 128, 129, 130, 4, 10, 16, 22, 28,
    34, 40, 46, 52, 58, 64, 70, 76, 82, 88, 94, 100, 106, 112, 118, 124, 3, 9, 15, 21, 27, 33, 39,
    45, 51, 57, 63, 69, 75, NA, 87, 93, 99, 105, 111, 117, 123, 2, 8, 14, 20, 26, 32, 38, 44, 50,
    56, 62, 68, 81, 80, NA, NA, NA, 104, 110, 116, NA, 1, 7, 13, 19, 25, 31, 37, 43, 49, 55, 61,
    67, 79, NA, NA, 91, NA, 103, 109, 115, 122, 0, 6, 12, NA, NA, NA, 36, NA, NA, NA, 60, 66, 72,
    78, 84, 90, 96, 102, NA, 114, NA,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Das Keyboard: {err}"))
}

fn color_at(colors: &[Color], index: usize) -> Color {
    colors.get(index).copied().unwrap_or(Color::BLACK)
}

fn checksum(data: &[u8]) -> u8 {
    data.iter().fold(0, |acc, byte| acc ^ byte)
}

fn modern(data: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(data.len() + 2);
    packet.push(1);
    packet.extend_from_slice(data);
    packet.push(checksum(data));
    packet
}

fn traditional(data: &[u8]) -> Vec<[u8; 8]> {
    let mut stream = data.to_vec();
    stream.push(checksum(data));
    let mut packets = Vec::new();
    let mut index = 0;
    while index < stream.len() {
        let mut packet = [0u8; 8];
        packet[0] = 1;
        let end = (index + 7).min(stream.len());
        packet[1..1 + (end - index)].copy_from_slice(&stream[index..end]);
        packets.push(packet);
        index += 7;
    }
    packets
}

fn color_payload(key: u8, color: Color) -> Vec<u8> {
    if key < 130 {
        vec![
            0xEA,
            0x08,
            0x78,
            0x08,
            key,
            MODE_DIRECT,
            color.r,
            color.g,
            color.b,
        ]
    } else {
        vec![0xEA, 0x06, 0x78, 0x06, color.r, color.g, color.b]
    }
}

fn layout_is_us(version: &str) -> bool {
    version.len() >= 17 && (&version[3..5] == "16" || &version[3..5] == "63")
}

fn matrix_points(matrix: &[u16]) -> Vec<Point2D> {
    let width = 21;
    let height = (matrix.len() / width).max(1);
    let mut points = vec![Point2D { x: 0.5, y: 0.5 }; LEDS];
    for (index, &cell) in matrix.iter().enumerate() {
        if cell == NA || cell as usize >= LEDS {
            continue;
        }
        let row = index / width;
        let col = index % width;
        points[cell as usize] = Point2D {
            x: (col as f32 + 0.5) / width as f32,
            y: (row as f32 + 0.5) / height as f32,
        };
    }
    points
}

fn pause() {
    std::thread::sleep(Duration::from_micros(300));
}

fn send(dev: &HidDevice, traditional_path: bool, data: &[u8]) -> Result<(), DeviceError> {
    for _ in 0..3 {
        let mut failed = false;
        if traditional_path {
            for packet in traditional(data) {
                if dev.send_feature_report(&packet).is_err() {
                    failed = true;
                    break;
                }
                pause();
            }
        } else if dev.send_feature_report(&modern(data)).is_err() {
            failed = true;
        } else {
            pause();
        }
        if !failed {
            return Ok(());
        }
    }
    Err(io("write failed"))
}

fn receive(dev: &HidDevice) -> Vec<u8> {
    let mut raw = Vec::new();
    let mut sum = 0u8;
    for _ in 0..8 {
        let mut buf = [0u8; 8];
        buf[0] = 0x01;
        if dev.get_feature_report(&mut buf).is_err() || buf[0] == 0 {
            break;
        }
        for byte in buf {
            raw.push(byte);
            sum ^= byte;
        }
    }
    if sum != 0 || raw.len() < 2 {
        return Vec::new();
    }
    let size = raw[1] as usize;
    if size < 1 || size + 2 > raw.len() {
        return Vec::new();
    }
    raw[2..2 + size - 1].to_vec()
}

fn version_string(data: &[u8]) -> String {
    let bytes = data.get(2..).unwrap_or(&[]);
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

pub struct DasKeyboard {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    traditional: bool,
    device: Mutex<HidDevice>,
}

impl DasKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let dev = info.open_device(api).map_err(io)?;
        let mut traditional = false;
        let mut version = String::new();
        for _ in 0..2 {
            send(&dev, traditional, &INIT)?;
            let data = receive(&dev);
            if !data.is_empty() {
                version = version_string(&data);
                break;
            }
            if traditional {
                break;
            }
            traditional = true;
        }
        let positions = matrix_points(if layout_is_us(&version) {
            MATRIX_US
        } else {
            MATRIX_EU
        });
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("das-{:04x}", info.product_id()),
                vendor: "Das Keyboard".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: name.into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions,
            traditional,
            device: Mutex::new(dev),
        })
    }

    fn transmit(&self, colors: &[Color]) -> Result<(), DeviceError> {
        let dev = self.device.lock().map_err(io)?;
        for key in 0..LEDS as u8 {
            send(
                &dev,
                self.traditional,
                &color_payload(key, color_at(colors, key as usize)),
            )?;
        }
        send(&dev, self.traditional, &APPLY)?;
        let _ = receive(&dev);
        Ok(())
    }
}

impl RgbDevice for DasKeyboard {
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
        self.transmit(colors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> Color {
        Color::new(255, 0, 0)
    }

    #[test]
    fn packets_match_openrgb() {
        let key = color_payload(0, red());
        assert_eq!(key, [0xEA, 0x08, 0x78, 0x08, 0, 0x01, 255, 0, 0]);
        let wrapped = modern(&key);
        assert_eq!(wrapped[0], 1);
        assert_eq!(&wrapped[1..10], &key[..]);
        assert_eq!(wrapped[10], 0x6C);
        let button = color_payload(130, red());
        assert_eq!(button, [0xEA, 0x06, 0x78, 0x06, 255, 0, 0]);
        let chunks = traditional(&key);
        assert_eq!(chunks.len(), 2);
        assert_eq!(&chunks[0][..8], &[1, 0xEA, 0x08, 0x78, 0x08, 0, 0x01, 255]);
        assert_eq!(&chunks[1][..4], &[1, 0, 0, 0x6C]);
        assert_eq!(APPLY, [0xEA, 0x03, 0x78, 0x0A]);
        assert!(layout_is_us("xxx16xxxxxxxxxxxx"));
        assert!(layout_is_us("xxx63xxxxxxxxxxxx"));
        assert!(!layout_is_us("xxx28xxxxxxxxxxxx"));
        assert!(!layout_is_us("short"));
    }

    #[test]
    fn matrices_stay_inside_the_led_list() {
        assert_eq!(MATRIX_US.len(), 7 * 21);
        assert_eq!(MATRIX_EU.len(), 7 * 21);
        for &cell in MATRIX_US.iter().chain(MATRIX_EU) {
            if cell != NA {
                assert!((cell as usize) < LEDS, "{cell}");
            }
        }
        assert_eq!(matrix_points(MATRIX_US).len(), LEDS);
        assert!(MATRIX_US.contains(&7));
        assert!(MATRIX_EU.contains(&81));
        assert!(MATRIX_EU.contains(&126));
    }

    #[test]
    fn every_catalog_row_maps() {
        let found = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .count();
        assert_eq!(found, 3);
    }
}
