//! EVision V2 keyboards and the Endorfy Omnis.
//!
//! Reports follow OpenRGB `EVisionV2KeyboardController` (GPL-2.0-or-later).
//! A 64-byte report carries command `0x12`, a little-endian checksum of the
//! bytes after the report id, and up to 56 payload bytes. Key colors land at
//! `index * 3` inside the firmware map. Direct mode is held by a one-byte
//! refresh and ended on close. The custom-color save is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const EVISION: &str = "DetectEVisionV2Keyboards";
pub const ENDORFY: &str = "DetectEndorfyKeyboards";

const REPORT_ID: u8 = 4;
const DYNAMIC: u8 = 0x12;
const END_DYNAMIC: u8 = 0x13;
const READ_CAPABILITIES: u8 = 0x03;
const CHUNK: usize = 56;

const MAP_FULL: &[u8] = &[
    0, 12, 18, 24, 30, 36, 42, 48, 54, 60, 66, 72, 78, 84, 90, 96, 1, 7, 13, 19, 25, 31, 37, 43,
    49, 55, 61, 67, 73, 79, 85, 91, 97, 103, 109, 115, 121, 2, 8, 14, 20, 26, 32, 38, 44, 50, 56,
    62, 68, 74, 80, 86, 92, 98, 104, 110, 116, 122, 3, 9, 15, 21, 27, 33, 39, 45, 51, 57, 63, 69,
    75, 81, 105, 111, 117, 4, 10, 16, 22, 28, 34, 40, 46, 52, 58, 64, 70, 82, 94, 106, 112, 118,
    124, 5, 11, 17, 41, 65, 71, 77, 83, 89, 95, 101, 113, 119,
];
const MAP_ENDORFY: &[u8] = &[
    0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30,
    31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54,
    55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 76, 80, 81, 82,
    84, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 97, 99, 101, 102, 103, 104, 105, 106, 107, 111,
    115, 116, 117, 118, 119, 120, 121, 123, 124,
];
const MAP_75: &[u8] = &[
    0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 1, 9, 17, 25, 33, 41, 49, 57, 65, 73,
    81, 89, 97, 105, 2, 10, 18, 26, 34, 42, 50, 58, 66, 74, 82, 90, 98, 106, 3, 11, 19, 27, 35, 43,
    51, 59, 67, 75, 83, 91, 107, 114, 4, 20, 28, 36, 44, 52, 60, 68, 76, 84, 92, 108, 116, 115, 5,
    13, 21, 45, 77, 101, 109, 117, 125,
];
const MAP_WK870: &[u8] = &[
    0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 1, 9, 17, 25, 33, 41, 49, 57, 65, 73, 81, 89,
    97, 105, 113, 121, 115, 2, 10, 18, 26, 34, 42, 50, 58, 66, 74, 82, 90, 98, 106, 114, 122, 123,
    3, 11, 19, 27, 35, 43, 51, 59, 67, 75, 83, 91, 107, 4, 20, 28, 36, 44, 52, 60, 68, 76, 84, 92,
    108, 116, 5, 13, 21, 45, 77, 101, 109, 117, 125,
];

pub fn handles(detector: &str) -> bool {
    matches!(detector, EVISION | ENDORFY)
}

fn layout(pid: u16) -> &'static [u8] {
    match pid {
        0x5055 => MAP_75,
        0x50F6 => MAP_WK870,
        0x0012 => MAP_ENDORFY,
        _ => MAP_FULL,
    }
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("EVision V2: {err}"))
}

fn frame(cmd: u8, offset: u16, data: &[u8]) -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = REPORT_ID;
    packet[3] = cmd;
    packet[4] = data.len() as u8;
    packet[5] = offset as u8;
    packet[6] = (offset >> 8) as u8;
    packet[8..8 + data.len()].copy_from_slice(data);
    let sum: u16 = packet[3..].iter().map(|byte| *byte as u16).sum();
    packet[1] = sum as u8;
    packet[2] = (sum >> 8) as u8;
    packet
}

fn chunked(cmd: u8, data: &[u8]) -> Vec<[u8; 64]> {
    let mut packets = Vec::new();
    let mut offset = 0usize;
    while offset < data.len() {
        let end = (offset + CHUNK).min(data.len());
        packets.push(frame(cmd, offset as u16, &data[offset..end]));
        offset = end;
    }
    packets
}

fn direct_buffer(map: &[u8], map_size: usize, colors: &[Color]) -> Vec<u8> {
    let mut buffer = vec![0u8; map_size.saturating_mul(3)];
    for (index, key) in map.iter().enumerate() {
        let color = colors.get(index).copied().unwrap_or(Color::BLACK);
        let at = *key as usize * 3;
        if at + 2 >= buffer.len() {
            continue;
        }
        buffer[at] = color.r;
        buffer[at + 1] = color.g;
        buffer[at + 2] = color.b;
    }
    buffer
}

fn query(dev: &HidDevice, cmd: u8, offset: u16, data: &[u8]) -> Result<Vec<u8>, DeviceError> {
    let packet = frame(cmd, offset, data);
    dev.write(&packet).map_err(io)?;
    let mut buf = [0u8; 64];
    for _ in 0..8 {
        let n = dev.read_timeout(&mut buf, 200).map_err(io)?;
        if n == 0 {
            return Err(io("no reply"));
        }
        if buf[0] == REPORT_ID {
            break;
        }
    }
    if buf[0] != REPORT_ID
        || buf[1] != packet[1]
        || buf[2] != packet[2]
        || buf[3] != cmd
        || buf[5] != packet[5]
        || buf[6] != packet[6]
        || buf[7] != 0
    {
        return Err(io("rejected report"));
    }
    let size = buf[4] as usize;
    if size > CHUNK {
        return Err(io("oversized reply"));
    }
    Ok(buf[8..8 + size].to_vec())
}

pub struct EVisionV2 {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    map: &'static [u8],
    map_size: usize,
    stop: Arc<AtomicBool>,
    colored: Arc<AtomicBool>,
    device: Arc<Mutex<HidDevice>>,
    last: Arc<Mutex<Instant>>,
    keepalive: Option<JoinHandle<()>>,
}

impl EVisionV2 {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Option<Self>, DeviceError> {
        let dev = info.open_device(api).map_err(io)?;
        let caps = match query(&dev, READ_CAPABILITIES, 0, &[0u8; 7]) {
            Ok(payload) => payload,
            Err(_) => return Ok(None),
        };
        // OpenRGB rejects the reply only when both magic bytes are wrong.
        if caps.len() < 7 || (caps[0] != 0xAA && caps[1] != 0x55) || caps[5] == 0 {
            return Ok(None);
        }
        let pid = info.product_id();
        let endorfy = pid == 0x0012;
        let map = layout(pid);
        let map_size = caps[5] as usize;
        let device = Arc::new(Mutex::new(dev));
        let stop = Arc::new(AtomicBool::new(false));
        let colored = Arc::new(AtomicBool::new(false));
        let last = Arc::new(Mutex::new(Instant::now()));
        let thread_stop = Arc::clone(&stop);
        let thread_colored = Arc::clone(&colored);
        let thread_device = Arc::clone(&device);
        let thread_last = Arc::clone(&last);
        let keepalive = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                let due = thread_colored.load(Ordering::Relaxed)
                    && thread_last
                        .lock()
                        .map(|stamp| stamp.elapsed() > Duration::from_millis(200))
                        .unwrap_or(false);
                if due {
                    if let Ok(dev) = thread_device.lock() {
                        let _ = query(&dev, DYNAMIC, 6 * 3, &[0]);
                    }
                    if let Ok(mut stamp) = thread_last.lock() {
                        *stamp = Instant::now();
                    }
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if let Ok(dev) = thread_device.lock() {
                let _ = query(&dev, END_DYNAMIC, 0, &[]);
            }
        });
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!(
                    "{}-{:04x}",
                    if endorfy { "endorfy" } else { "evision-v2" },
                    pid
                ),
                vendor: (if endorfy { "Endorfy" } else { "EVision" }).into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: name.into(),
                    default_led_count: map.len(),
                    max_led_count: map.len(),
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: Vec::new(),
            map,
            map_size,
            stop,
            colored,
            device,
            last,
            keepalive: Some(keepalive),
        }))
    }
}

impl Drop for EVisionV2 {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.keepalive.take() {
            let _ = thread.join();
        }
    }
}

impl RgbDevice for EVisionV2 {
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
        let buffer = direct_buffer(self.map, self.map_size, colors);
        let dev = self.device.lock().map_err(io)?;
        for packet in chunked(DYNAMIC, &buffer) {
            let size = packet[4] as usize;
            query(
                &dev,
                DYNAMIC,
                u16::from_le_bytes([packet[5], packet[6]]),
                &packet[8..8 + size],
            )?;
        }
        self.colored.store(true, Ordering::Relaxed);
        if let Ok(mut stamp) = self.last.lock() {
            *stamp = Instant::now();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        let packet = frame(DYNAMIC, 0, &[255, 0, 0]);
        assert_eq!(packet[0], 4);
        assert_eq!(&packet[1..5], &[0x14, 0x01, 0x12, 3]);
        assert_eq!(&packet[8..11], &[255, 0, 0]);
        let refresh = frame(DYNAMIC, 18, &[0]);
        assert_eq!(&refresh[1..6], &[0x25, 0x00, 0x12, 1, 18]);
        let end = frame(END_DYNAMIC, 0, &[]);
        assert_eq!(&end[1..4], &[0x13, 0x00, 0x13]);
        let colors = [Color::new(255, 0, 0)];
        let buffer = direct_buffer(&[12], 20, &colors);
        assert_eq!(&buffer[36..39], &[255, 0, 0]);
        let wide = direct_buffer(&[0], 20, &colors);
        let packets = chunked(DYNAMIC, &wide);
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0][4], 56);
        assert_eq!(packets[1][4], 4);
        assert_eq!(packets[1][5], 56);
    }

    #[test]
    fn every_catalog_row_maps() {
        for (detector, rows, pids) in [
            (EVISION, 3, [0x5041u16, 0x5055, 0x50F6].as_slice()),
            (ENDORFY, 1, [0x0012u16].as_slice()),
        ] {
            let found: Vec<_> = crate::generated_ids::HID
                .iter()
                .filter(|row| row.6 == detector)
                .collect();
            assert_eq!(found.len(), rows, "{detector}");
            for row in found {
                let pid = row.1 as u16;
                assert!(pids.contains(&pid), "{detector} {pid:#06x}");
                assert_eq!(layout(pid).len(), expected_leds(pid));
            }
        }
        assert_eq!(MAP_FULL.len(), 106);
        assert_eq!(MAP_75.len(), 79);
        assert_eq!(MAP_WK870.len(), 82);
        assert_eq!(MAP_ENDORFY.len(), 104);
    }

    fn expected_leds(pid: u16) -> usize {
        match pid {
            0x5055 => 79,
            0x50F6 => 82,
            0x0012 => 104,
            _ => 106,
        }
    }
}
