//! Mountain Everest keyboard.
//!
//! Reports follow OpenRGB `MountainKeyboardController` (GPL-2.0-or-later).
//! Lighting writes are 65-byte output reports with report id `00` and
//! command `14`. Custom mode is selected with `14 00`, byte `05` `01`,
//! and mode `06`. Key colors use command `2C` and edge colors use `2D`.
//! A non-quick update starts with `2C 0A` and brightness, then numbered
//! packets of 57 color bytes, then confirm `A0` with bytes `00`, `01`,
//! and `02`. OpenRGB Direct sends brightness `0` and skips the start and
//! confirm packets after the first frame. The port uses Custom brightness
//! `100` and the start and confirm packets so a channel write shows.
//! Key and numpad colors share one 126-slot buffer. Edge colors share one
//! 46-slot buffer. The wheel color is written from the wheel config
//! reply. The save command `13` is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectMountainKeyboardControllers";

const REPORT: usize = 65;
const HEADER: usize = 8;
const PAYLOAD: usize = REPORT - HEADER;
const KEY_SLOTS: usize = 126;
const EDGE_SLOTS: usize = 46;
const BRIGHTNESS: u8 = 100;
const KEYS: usize = 87;
const NUMPAD: usize = 17;
const EDGE: usize = 32;
const NUMPAD_EDGE: usize = 14;

const KEY_LUT: [u8; KEYS] = [
    0, 1, 2, 3, 4, 5, 10, 14, 9, 19, 11, 12, 22, 23, 18, 28, 20, 21, 31, 27, 37, 29, 30, 40, 36,
    46, 38, 39, 49, 55, 45, 64, 47, 48, 58, 41, 54, 73, 56, 57, 63, 82, 65, 66, 67, 72, 91, 74, 75,
    76, 83, 84, 85, 81, 100, 92, 93, 94, 68, 90, 109, 101, 102, 103, 77, 99, 87, 110, 121, 86, 108,
    119, 120, 95, 117, 96, 88, 104, 114, 105, 97, 124, 113, 123, 115, 106, 122,
];

const NUMPAD_LUT: [u8; NUMPAD] = [
    6, 61, 51, 34, 78, 24, 69, 52, 42, 15, 70, 60, 43, 79, 16, 7, 33,
];

const EDGE_LUT: [u8; EDGE] = [
    16, 17, 18, 19, 13, 20, 14, 21, 15, 22, 7, 23, 6, 24, 5, 25, 4, 26, 3, 27, 2, 28, 1, 29, 0, 30,
    45, 12, 9, 8, 10, 11,
];

const NUMPAD_EDGE_LUT: [u8; NUMPAD_EDGE] = [31, 32, 33, 34, 44, 35, 43, 36, 42, 37, 41, 40, 39, 38];

const POSITIONS: [Point2D; KEYS] = [
    Point2D { x: 0.0, y: 0.0 },
    Point2D { x: 0.0, y: 0.2 },
    Point2D { x: 0.0, y: 0.4 },
    Point2D { x: 0.0, y: 0.6 },
    Point2D { x: 0.0, y: 0.8 },
    Point2D { x: 0.0, y: 1.0 },
    Point2D {
        x: 1.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 1.0 / 18.0,
        y: 1.0,
    },
    Point2D {
        x: 2.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 2.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 2.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 2.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 2.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 2.0 / 18.0,
        y: 1.0,
    },
    Point2D {
        x: 3.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 3.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 3.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 3.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 3.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 4.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 4.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 4.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 4.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 4.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 5.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 5.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 5.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 5.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 5.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 6.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 7.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 7.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 7.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 7.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 7.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 7.0 / 18.0,
        y: 1.0,
    },
    Point2D {
        x: 8.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 8.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 8.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 8.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 9.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 9.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 9.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 9.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 9.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 10.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 10.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 10.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 10.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 10.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 11.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 11.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 11.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 12.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 12.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 12.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 12.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 12.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 12.0 / 18.0,
        y: 1.0,
    },
    Point2D {
        x: 13.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 13.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 13.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 13.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 13.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 13.0 / 18.0,
        y: 1.0,
    },
    Point2D {
        x: 14.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 14.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 14.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 14.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 14.0 / 18.0,
        y: 1.0,
    },
    Point2D {
        x: 15.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 15.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 15.0 / 18.0,
        y: 0.6,
    },
    Point2D {
        x: 15.0 / 18.0,
        y: 1.0,
    },
    Point2D {
        x: 16.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 16.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 16.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 16.0 / 18.0,
        y: 1.0,
    },
    Point2D {
        x: 17.0 / 18.0,
        y: 0.0,
    },
    Point2D {
        x: 17.0 / 18.0,
        y: 0.2,
    },
    Point2D {
        x: 17.0 / 18.0,
        y: 0.4,
    },
    Point2D {
        x: 17.0 / 18.0,
        y: 0.8,
    },
    Point2D {
        x: 17.0 / 18.0,
        y: 1.0,
    },
    Point2D { x: 1.0, y: 0.0 },
    Point2D { x: 1.0, y: 0.2 },
    Point2D { x: 1.0, y: 0.4 },
    Point2D { x: 1.0, y: 1.0 },
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Mountain Everest: {err}"))
}

fn channel(index: usize, label: &str, leds: usize) -> ChannelInfo {
    ChannelInfo {
        index,
        default_sync_mode: DeviceSyncMode::FullDynamic,
        hardware_label: label.into(),
        default_led_count: leds,
        max_led_count: leds,
        resizable: false,
        requires_user_mapping: false,
    }
}

fn select_packet() -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = 0x14;
    report[2] = 0x00;
    report[5] = 0x01;
    report[6] = 0x06;
    report
}

fn start_packet() -> [u8; REPORT] {
    let mut report = [0xFFu8; REPORT];
    report[0] = 0x00;
    report[1] = 0x14;
    report[2] = 0x2C;
    report[3] = 0x0A;
    report[4] = 0x00;
    report[6] = BRIGHTNESS;
    report
}

fn color_packet(edge: bool, packet: u8, brightness: u8, data: &[u8]) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = 0x14;
    report[2] = if edge { 0x2D } else { 0x2C };
    if edge {
        report[3] = 0x0A;
        report[6] = 0xFF;
    } else {
        report[4] = 0x01;
        report[6] = brightness;
    }
    report[5] = packet;
    report[HEADER..HEADER + data.len()].copy_from_slice(data);
    report
}

fn finish_packet(step: u8) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = 0x14;
    report[2] = 0xA0;
    report[3] = step;
    report
}

fn place(buffer: &mut [u8], lut: &[u8], colors: &[Color]) {
    for (slot, color) in lut.iter().zip(colors) {
        let offset = usize::from(*slot) * 3;
        buffer[offset] = color.r;
        buffer[offset + 1] = color.g;
        buffer[offset + 2] = color.b;
    }
}

fn packets(edge: bool, buffer: &[u8]) -> Vec<[u8; REPORT]> {
    let mut out = Vec::new();
    let mut packet = 0u8;
    let mut offset = 0;
    while offset < buffer.len() {
        let end = (offset + PAYLOAD).min(buffer.len());
        out.push(color_packet(edge, packet, BRIGHTNESS, &buffer[offset..end]));
        packet += 1;
        offset = end;
    }
    out
}

fn write(device: &HidDevice, report: &[u8; REPORT], delay_ms: u64) -> Result<(), DeviceError> {
    device.write(report).map_err(io)?;
    thread::sleep(Duration::from_millis(delay_ms));
    Ok(())
}

fn send_stream(device: &HidDevice, edge: bool, buffer: &[u8]) -> Result<(), DeviceError> {
    write(device, &start_packet(), 10)?;
    for packet in packets(edge, buffer) {
        write(device, &packet, 5)?;
    }
    for step in 0..3 {
        write(device, &finish_packet(step), 10)?;
    }
    Ok(())
}

fn wheel_config(device: &HidDevice) -> Result<[u8; REPORT], DeviceError> {
    for _ in 0..1000 {
        let mut request = [0u8; REPORT];
        request[1] = 0x11;
        request[2] = 0x14;
        device.write(&request).map_err(io)?;
        let mut reply = [0u8; REPORT];
        let read = device.read_timeout(&mut reply, 1).unwrap_or(0);
        if read > 0 && reply[0] == 0x11 && reply[1] == 0x14 {
            let mut config = [0u8; REPORT];
            config[1..].copy_from_slice(&reply[..REPORT - 1]);
            return Ok(config);
        }
    }
    Err(io("wheel config was not returned"))
}

fn wheel_packet(config: &[u8; REPORT], color: Color) -> [u8; REPORT] {
    let mut report = *config;
    report[3] = 0x00;
    report[4] = 0x01;
    report[5] = 0x02;
    report[8] = color.r;
    report[9] = color.g;
    report[10] = color.b;
    report
}

pub struct MountainEverest {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    keys: Vec<Color>,
    numpad: Vec<Color>,
    edge: Vec<Color>,
    numpad_edge: Vec<Color>,
    selected: bool,
}

impl MountainEverest {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 3 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "mountain-everest".into(),
                vendor: "Mountain".into(),
                model: "Mountain Everest".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![
                    channel(0, "Keyboard", KEYS),
                    channel(1, "Numpad", NUMPAD),
                    channel(2, "Keyboard Edge", EDGE),
                    channel(3, "Numpad Edge", NUMPAD_EDGE),
                    channel(4, "Wheel Selector", 1),
                ],
            },
            device: Mutex::new(device),
            keys: vec![Color::BLACK; KEYS],
            numpad: vec![Color::BLACK; NUMPAD],
            edge: vec![Color::BLACK; EDGE],
            numpad_edge: vec![Color::BLACK; NUMPAD_EDGE],
            selected: false,
        })
    }
}

impl RgbDevice for MountainEverest {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &POSITIONS
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let expected = self
            .descriptor
            .channels
            .get(index)
            .ok_or(DeviceError::InvalidChannel(index))?
            .default_led_count;
        if colors.len() != expected {
            return Err(io("unexpected LED count"));
        }
        if index == 4 {
            let device = self.device.lock().map_err(io)?;
            let config = wheel_config(&device)?;
            return write(&device, &wheel_packet(&config, colors[0]), 0);
        }
        match index {
            0 => self.keys.copy_from_slice(colors),
            1 => self.numpad.copy_from_slice(colors),
            2 => self.edge.copy_from_slice(colors),
            3 => self.numpad_edge.copy_from_slice(colors),
            _ => return Err(DeviceError::InvalidChannel(index)),
        }
        let mut keys = [0u8; KEY_SLOTS * 3];
        place(&mut keys, &KEY_LUT, &self.keys);
        place(&mut keys, &NUMPAD_LUT, &self.numpad);
        let mut edges = [0u8; EDGE_SLOTS * 3];
        place(&mut edges, &EDGE_LUT, &self.edge);
        place(&mut edges, &NUMPAD_EDGE_LUT, &self.numpad_edge);
        let select = !self.selected;
        let device = self.device.lock().map_err(io)?;
        if select {
            write(&device, &select_packet(), 200)?;
        }
        send_stream(&device, false, &keys)?;
        send_stream(&device, true, &edges)?;
        drop(device);
        self.selected = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        assert_eq!(POSITIONS.len(), KEYS);
        assert_eq!(KEY_LUT.len(), KEYS);
        let mut seen = [false; KEY_SLOTS];
        for slot in KEY_LUT.iter().chain(NUMPAD_LUT.iter()) {
            assert!(!seen[usize::from(*slot)]);
            seen[usize::from(*slot)] = true;
        }
        let select = select_packet();
        assert_eq!(&select[1..7], &[0x14, 0x00, 0x00, 0x00, 0x01, 0x06]);
        let start = start_packet();
        assert_eq!(&start[1..7], &[0x14, 0x2C, 0x0A, 0x00, 0xFF, 100]);
        assert_eq!(start[7], 0xFF);
        let finish = finish_packet(2);
        assert_eq!(&finish[1..4], &[0x14, 0xA0, 0x02]);

        let mut keys = vec![Color::BLACK; KEYS];
        keys[0] = Color::new(1, 2, 3);
        let mut buffer = [0u8; KEY_SLOTS * 3];
        place(&mut buffer, &KEY_LUT, &keys);
        assert_eq!(&buffer[0..3], &[1, 2, 3]);
        let key_packets = packets(false, &buffer);
        assert_eq!(key_packets.len(), 7);
        assert_eq!(
            &key_packets[0][1..11],
            &[0x14, 0x2C, 0x00, 0x01, 0x00, 100, 0x00, 1, 2, 3]
        );
        assert_eq!(key_packets[6][5], 6);

        let edge = packets(true, &[0u8; EDGE_SLOTS * 3]);
        assert_eq!(edge.len(), 3);
        assert_eq!(&edge[0][1..7], &[0x14, 0x2D, 0x0A, 0x00, 0x00, 0xFF]);

        let mut config = [0u8; REPORT];
        config[1] = 0x11;
        config[2] = 0x14;
        let wheel = wheel_packet(&config, Color::new(9, 8, 7));
        assert_eq!(&wheel[3..6], &[0x00, 0x01, 0x02]);
        assert_eq!(&wheel[8..11], &[9, 8, 7]);
    }

    #[test]
    fn the_catalog_row_is_the_everest() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x3282);
        assert_eq!(found[0].1, 0x0001);
        assert_eq!(found[0].2, 3);
    }
}
