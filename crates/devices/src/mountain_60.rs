//! Mountain Everest 60 keyboard.
//!
//! Reports follow OpenRGB `Mountain60KeyboardController` (GPL-2.0-or-later).
//! Every packet is a 65-byte feature report with report id `00` and the
//! constant header `46 23 EA`. Open sends reset `03`. Direct lighting starts
//! with `34`, brightness `4 * 25` at byte `05`, and `C0` at byte `06`. Color
//! records are firmware id, red, green, blue. Map packets use command `35`,
//! stream flag `0E` while at least 56 payload bytes remain, and `0A` on the
//! last short packet. Unused payload bytes are `FF`. Finish is `36`. Each
//! send is followed by a feature read. The LED order and firmware ids follow
//! OpenRGB's ANSI sixty layout plus the Everest 60 overlay, including the
//! layout manager's row and swap quirks. Custom mode `07` is selected before
//! the first color write, matching OpenRGB applying Direct before LED
//! updates. A keepalive feature `08` is sent every 500 ms. The save command
//! `1A` is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const DETECTOR: &str = "DetectMountain60KeyboardControllers";

const LEDS: usize = 147;
const REPORT: usize = 65;
const HEADER: usize = 9;
const PAYLOAD: usize = REPORT - HEADER;
const BRIGHTNESS: u8 = 4;
const CUSTOM: u8 = 0x07;
const KEEPALIVE: Duration = Duration::from_millis(500);

const LED_IDS: [u8; LEDS] = [
    169, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 191, 170,
    171, 172, 173, 174, 168, 0, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 142, 38, 39,
    40, 41, 190, 175, 167, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 143, 59, 60, 61,
    62, 189, 176, 166, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 76, 144, 80, 81, 82, 188,
    177, 165, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 97, 94, 56, 99, 145, 101, 102, 103, 187, 178,
    164, 105, 106, 107, 110, 113, 115, 119, 120, 121, 146, 122, 124, 125, 186, 179, 163, 162, 161,
    160, 159, 158, 157, 156, 155, 154, 153, 152, 151, 150, 149, 148, 147, 185, 184, 183, 182, 181,
    180,
];

const KEY_POS: [(u8, u8); LEDS] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (0, 4),
    (0, 5),
    (0, 6),
    (0, 7),
    (0, 8),
    (0, 9),
    (0, 10),
    (0, 11),
    (0, 12),
    (0, 13),
    (0, 14),
    (0, 15),
    (0, 16),
    (0, 17),
    (0, 18),
    (0, 19),
    (0, 20),
    (0, 21),
    (0, 22),
    (1, 0),
    (1, 1),
    (1, 2),
    (1, 3),
    (1, 4),
    (1, 5),
    (1, 6),
    (1, 7),
    (1, 8),
    (1, 9),
    (1, 10),
    (1, 11),
    (1, 12),
    (1, 13),
    (1, 14),
    (1, 16),
    (1, 18),
    (1, 19),
    (1, 20),
    (1, 21),
    (1, 17),
    (1, 22),
    (2, 0),
    (2, 1),
    (2, 2),
    (2, 3),
    (2, 4),
    (2, 5),
    (2, 6),
    (2, 7),
    (2, 8),
    (2, 9),
    (2, 10),
    (2, 11),
    (2, 12),
    (2, 13),
    (2, 14),
    (2, 16),
    (2, 18),
    (2, 19),
    (2, 20),
    (2, 21),
    (2, 17),
    (2, 22),
    (3, 0),
    (3, 1),
    (3, 2),
    (3, 3),
    (3, 4),
    (3, 5),
    (3, 6),
    (3, 7),
    (3, 8),
    (3, 9),
    (3, 10),
    (3, 11),
    (3, 12),
    (3, 14),
    (3, 16),
    (3, 18),
    (3, 19),
    (3, 20),
    (3, 17),
    (3, 22),
    (4, 0),
    (4, 1),
    (4, 3),
    (4, 4),
    (4, 5),
    (4, 6),
    (4, 7),
    (4, 8),
    (4, 9),
    (4, 10),
    (4, 11),
    (4, 13),
    (4, 12),
    (4, 15),
    (4, 14),
    (4, 16),
    (4, 18),
    (4, 19),
    (4, 20),
    (4, 17),
    (4, 22),
    (5, 0),
    (5, 1),
    (5, 2),
    (5, 3),
    (5, 7),
    (5, 11),
    (5, 12),
    (5, 13),
    (5, 14),
    (5, 15),
    (5, 16),
    (5, 18),
    (5, 20),
    (5, 21),
    (5, 17),
    (5, 22),
    (6, 0),
    (6, 1),
    (6, 2),
    (6, 3),
    (6, 4),
    (6, 5),
    (6, 6),
    (6, 7),
    (6, 8),
    (6, 9),
    (6, 10),
    (6, 11),
    (6, 12),
    (6, 13),
    (6, 14),
    (6, 15),
    (6, 16),
    (6, 17),
    (6, 18),
    (6, 19),
    (6, 20),
    (6, 21),
    (6, 22),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Mountain Everest 60: {err}"))
}

fn positions() -> Vec<Point2D> {
    KEY_POS
        .iter()
        .map(|(row, col)| Point2D {
            x: f32::from(*col) / 22.0,
            y: f32::from(*row) / 6.0,
        })
        .collect()
}

fn command(code: u8) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = code;
    report[2] = 0x46;
    report[3] = 0x23;
    report[4] = 0xEA;
    report
}

fn reset_packet() -> [u8; REPORT] {
    command(0x03)
}

fn keepalive_packet() -> [u8; REPORT] {
    command(0x08)
}

fn select_packet() -> [u8; REPORT] {
    let mut report = command(0x16);
    report[5] = 0x01;
    report[9] = CUSTOM;
    report
}

fn start_packet() -> [u8; REPORT] {
    let mut report = command(0x34);
    report[5] = BRIGHTNESS * 25;
    report[6] = 0xC0;
    report
}

fn finish_packet() -> [u8; REPORT] {
    command(0x36)
}

fn color_data(colors: &[Color]) -> Vec<u8> {
    let mut data = Vec::with_capacity(LEDS * 4);
    for (id, color) in LED_IDS.iter().zip(colors) {
        data.extend_from_slice(&[*id, color.r, color.g, color.b]);
    }
    data
}

fn map_packets(colors: &[Color]) -> Vec<[u8; REPORT]> {
    let data = color_data(colors);
    let mut packets = Vec::new();
    let mut offset = 0;
    while offset < data.len() {
        let remaining = data.len() - offset;
        let mut report = command(0x35);
        if remaining >= PAYLOAD {
            report[5] = 0x0E;
            report[HEADER..].copy_from_slice(&data[offset..offset + PAYLOAD]);
            offset += PAYLOAD;
        } else {
            report[5] = 0x0A;
            report[HEADER..HEADER + remaining].copy_from_slice(&data[offset..]);
            report[HEADER + remaining..].fill(0xFF);
            offset = data.len();
        }
        packets.push(report);
    }
    packets
}

fn exchange(device: &HidDevice, report: &[u8; REPORT]) -> Result<(), DeviceError> {
    device.send_feature_report(report).map_err(io)?;
    let mut reply = [0u8; REPORT];
    device.get_feature_report(&mut reply).map_err(io)?;
    Ok(())
}

fn send_direct(device: &HidDevice, colors: &[Color]) -> Result<(), DeviceError> {
    exchange(device, &start_packet())?;
    for packet in map_packets(colors) {
        exchange(device, &packet)?;
    }
    exchange(device, &finish_packet())
}

pub struct Mountain60 {
    descriptor: DeviceDescriptor,
    device: Arc<Mutex<HidDevice>>,
    positions: Vec<Point2D>,
    last: Option<Vec<Color>>,
    custom: bool,
    stop: Arc<AtomicBool>,
    keepalive: Option<JoinHandle<()>>,
}

impl Mountain60 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 2 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        exchange(&device, &reset_packet())?;
        let device = Arc::new(Mutex::new(device));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_device = Arc::clone(&device);
        let thread_stop = Arc::clone(&stop);
        let keepalive = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                thread::sleep(KEEPALIVE);
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                if let Ok(device) = thread_device.lock() {
                    let _ = exchange(&device, &keepalive_packet());
                }
            }
        });
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "mountain-everest-60".into(),
                vendor: "Mountain".into(),
                model: "Mountain Everest 60".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Keyboard".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device,
            positions: positions(),
            last: None,
            custom: false,
            stop,
            keepalive: Some(keepalive),
        })
    }
}

impl Drop for Mountain60 {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.keepalive.take() {
            let _ = handle.join();
        }
    }
}

impl RgbDevice for Mountain60 {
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
        let device = self.device.lock().map_err(io)?;
        if !self.custom {
            exchange(&device, &select_packet())?;
            self.custom = true;
        }
        send_direct(&device, colors)?;
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        assert_eq!(positions().len(), LEDS);
        assert_eq!(LED_IDS[0], 169);
        assert_eq!(LED_IDS[24], 0);
        assert_eq!(LED_IDS[LEDS - 1], 180);
        let reset = reset_packet();
        assert_eq!(&reset[1..5], &[0x03, 0x46, 0x23, 0xEA]);
        let keepalive = keepalive_packet();
        assert_eq!(&keepalive[1..5], &[0x08, 0x46, 0x23, 0xEA]);
        let select = select_packet();
        assert_eq!(&select[1..6], &[0x16, 0x46, 0x23, 0xEA, 0x01]);
        assert_eq!(select[9], 0x07);
        let start = start_packet();
        assert_eq!(&start[1..7], &[0x34, 0x46, 0x23, 0xEA, 100, 0xC0]);
        let finish = finish_packet();
        assert_eq!(&finish[1..5], &[0x36, 0x46, 0x23, 0xEA]);

        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        colors[24] = Color::new(4, 5, 6);
        let packets = map_packets(&colors);
        assert_eq!(packets.len(), 11);
        assert_eq!(&packets[0][1..6], &[0x35, 0x46, 0x23, 0xEA, 0x0E]);
        assert_eq!(&packets[0][9..13], &[169, 1, 2, 3]);
        assert_eq!(packets[9][5], 0x0E);
        assert_eq!(packets[10][5], 0x0A);
        let tail = LEDS * 4 - 10 * PAYLOAD;
        assert_eq!(tail, 28);
        assert_eq!(packets[10][HEADER + tail], 0xFF);
        assert_eq!(packets[10][REPORT - 1], 0xFF);
        let escape = 24 * 4;
        let packet = escape / PAYLOAD;
        let offset = HEADER + escape % PAYLOAD;
        assert_eq!(&packets[packet][offset..offset + 4], &[0, 4, 5, 6]);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|row| row.0 == 0x3282 && row.1 == 0x0005));
        assert!(found.iter().any(|row| row.0 == 0x3282 && row.1 == 0x0006));
        assert!(found.iter().all(|row| row.2 == 2));
    }
}
