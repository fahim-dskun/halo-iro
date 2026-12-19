//! Robobloq monitor light strip.
//!
//! Reports follow OpenRGB `RobobloqLightStripController` (GPL-2.0-or-later).
//! A short command is `52 42`, length, packet index, payload, and a checksum
//! that is the low byte of the sum of the preceding bytes. The packet is
//! padded to 64 bytes and written with a leading report id of 0. Open reads
//! device info with command `82`, sends `93 00` so the strip stops typing a
//! driver URL, sets brightness `F9`, and sets dynamic speed. Direct color
//! merges the LEDs into 34 ranges of start, red, green, blue, and end, then
//! sends them with multi-packet command `80` framed by `53 43`. The strip
//! stores the frame, so an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectRobobloqLightStripController";

const TUPLES: usize = 34;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Robobloq: {err}"))
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte))
}

fn short_packet(index: u8, command: &[u8]) -> [u8; 65] {
    let mut body = vec![0x52, 0x42, (command.len() + 5) as u8, index];
    body.extend_from_slice(command);
    body.push(checksum(&body));
    let mut report = [0u8; 65];
    report[1..1 + body.len()].copy_from_slice(&body);
    report
}

struct Range {
    start: u8,
    end: u8,
    count: u32,
    sum: [f64; 3],
    term: f64,
}

fn term(sum: [f64; 3], count: u32) -> f64 {
    (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]) / f64::from(count)
}

fn merge_ranges(colors: &[Color]) -> Vec<u8> {
    let mut ranges: Vec<Range> = colors
        .iter()
        .enumerate()
        .map(|(index, color)| {
            let sum = [f64::from(color.r), f64::from(color.g), f64::from(color.b)];
            Range {
                start: (index + 1) as u8,
                end: (index + 1) as u8,
                count: 1,
                sum,
                term: term(sum, 1),
            }
        })
        .collect();
    while ranges.len() > TUPLES {
        let mut best = f64::MAX;
        let mut best_index = None;
        let mut best_term = 0.0;
        for index in 0..ranges.len() - 1 {
            let sum = [
                ranges[index].sum[0] + ranges[index + 1].sum[0],
                ranges[index].sum[1] + ranges[index + 1].sum[1],
                ranges[index].sum[2] + ranges[index + 1].sum[2],
            ];
            let count = ranges[index].count + ranges[index + 1].count;
            let merged = term(sum, count);
            let delta = ranges[index].term + ranges[index + 1].term - merged;
            if delta < best {
                best = delta;
                best_index = Some(index);
                best_term = merged;
            }
        }
        let Some(index) = best_index else {
            break;
        };
        let right = ranges.remove(index + 1);
        let left = &mut ranges[index];
        left.end = right.end;
        left.count += right.count;
        left.sum[0] += right.sum[0];
        left.sum[1] += right.sum[1];
        left.sum[2] += right.sum[2];
        left.term = best_term;
    }
    let mut bytes = Vec::with_capacity(ranges.len() * 5);
    for range in ranges {
        bytes.push(range.start);
        bytes.push((range.sum[0] / f64::from(range.count)).round() as u8);
        bytes.push((range.sum[1] / f64::from(range.count)).round() as u8);
        bytes.push((range.sum[2] / f64::from(range.count)).round() as u8);
        bytes.push(range.end);
    }
    bytes
}

fn sync_packets(index: u8, payload: &[u8]) -> Vec<[u8; 65]> {
    let len = (payload.len() + 7) as u16;
    let mut data = vec![
        0x53,
        0x43,
        (len >> 8) as u8,
        (len & 0xFF) as u8,
        index,
        0x80,
    ];
    data.extend_from_slice(payload);
    data.push(checksum(&data));
    while !data.len().is_multiple_of(64) {
        data.push(0);
    }
    data.chunks(64)
        .map(|chunk| {
            let mut report = [0u8; 65];
            report[1..].copy_from_slice(chunk);
            report
        })
        .collect()
}

fn write_report(device: &HidDevice, report: &[u8; 65]) -> Result<(), DeviceError> {
    device.write(report).map_err(io)?;
    Ok(())
}

fn flush(device: &HidDevice) {
    let mut buf = [0u8; 64];
    for _ in 0..8 {
        match device.read_timeout(&mut buf, 0) {
            Ok(read) if read > 0 => {}
            _ => break,
        }
    }
}

fn send_short(device: &HidDevice, index: &mut u8, command: &[u8]) -> Result<(), DeviceError> {
    write_report(device, &short_packet(*index, command))?;
    *index = index.wrapping_add(1);
    flush(device);
    Ok(())
}

fn request_info(device: &HidDevice, index: &mut u8) -> Result<Vec<u8>, DeviceError> {
    let expected = *index;
    write_report(device, &short_packet(expected, &[0x82]))?;
    *index = index.wrapping_add(1);
    for _ in 0..3 {
        for _ in 0..4 {
            thread::sleep(Duration::from_millis(10));
            let mut buf = [0u8; 64];
            let read = device.read_timeout(&mut buf, 1000).map_err(io)?;
            if read > 3 && buf[3] == expected {
                return Ok(buf[..read].to_vec());
            }
            if read == 0 {
                break;
            }
        }
        send_short(device, index, &[0x93, 0x00])?;
    }
    Err(io("device info reply did not arrive"))
}

fn sides(led_count: usize, size: u8) -> Vec<(&'static str, usize)> {
    if size == 34 && led_count >= 30 {
        vec![("Right", 15), ("Top", led_count - 30), ("Left", 15)]
    } else {
        vec![("Light Strip", led_count)]
    }
}

pub struct Robobloq {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    index: u8,
    frame: Vec<Color>,
    spans: Vec<(usize, usize)>,
    last: Option<Vec<Color>>,
}

impl Robobloq {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.usage_page() != 0xFF00 || info.usage() != 0x0001 {
            return Err(io("unexpected usage"));
        }
        let device = info.open_device(api).map_err(io)?;
        let mut index = 0x02;
        let _ = request_info(&device, &mut index);
        let info_reply = request_info(&device, &mut index)?;
        if info_reply.len() < 24 {
            return Err(io("device info was too short"));
        }
        let size = info_reply[8];
        let led_count = usize::from(info_reply[11]);
        if led_count == 0 {
            return Err(io("LED count was zero"));
        }
        send_short(&device, &mut index, &[0x93, 0x00])?;
        send_short(&device, &mut index, &[0x87, 0xF9])?;
        send_short(&device, &mut index, &[0x8A, 0x64 - 0x32])?;
        let layout = sides(led_count, size);
        let mut start = 0usize;
        let mut spans = Vec::new();
        let channels = layout
            .iter()
            .enumerate()
            .map(|(channel, (label, count))| {
                spans.push((start, *count));
                start += *count;
                ChannelInfo {
                    index: channel,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: (*label).into(),
                    default_led_count: *count,
                    max_led_count: *count,
                    resizable: false,
                    requires_user_mapping: false,
                }
            })
            .collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "robobloq-light-strip".into(),
                vendor: "Robobloq".into(),
                model: "Robobloq Monitor Light Strip".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            device: Mutex::new(device),
            index,
            frame: vec![Color::BLACK; led_count],
            spans,
            last: None,
        })
    }
}

impl RgbDevice for Robobloq {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let (start, count) = *self
            .spans
            .get(index)
            .ok_or(DeviceError::InvalidChannel(index))?;
        if colors.len() != count {
            return Err(io("unexpected LED count"));
        }
        self.frame[start..start + count].copy_from_slice(colors);
        if self.last.as_ref() == Some(&self.frame) {
            return Ok(());
        }
        let payload = merge_ranges(&self.frame);
        let device = self.device.lock().map_err(io)?;
        send_short(&device, &mut self.index, &[0x87, 0xFF])?;
        for packet in sync_packets(self.index, &payload) {
            write_report(&device, &packet)?;
            thread::sleep(Duration::from_millis(1));
        }
        self.index = self.index.wrapping_add(1);
        drop(device);
        self.last = Some(self.frame.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        let packet = short_packet(0x02, &[0x82]);
        assert_eq!(&packet[1..6], &[0x52, 0x42, 0x06, 0x02, 0x82]);
        assert_eq!(packet[6], checksum(&packet[1..6]));
        let merged = merge_ranges(&[Color::new(10, 20, 30), Color::new(10, 20, 30)]);
        assert_eq!(merged, vec![1, 10, 20, 30, 1, 2, 10, 20, 30, 2]);
        let packets = sync_packets(0x03, &merged);
        assert_eq!(&packets[0][1..7], &[0x53, 0x43, 0x00, 0x11, 0x03, 0x80]);
    }

    #[test]
    fn the_catalog_row_is_the_light_strip() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1A86);
        assert_eq!(found[0].1, 0xFE07);
    }
}
