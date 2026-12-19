//! Ducky One Series RGB keyboard.
//!
//! Reports follow OpenRGB `DuckyOneSeriesController` (GPL-2.0-or-later).
//! Each command is a 64-byte report with a leading zero for hidapi, and
//! the keyboard answers with a 64-byte read. Opening runs the OpenRGB
//! init sequence and skips profile select. Direct color enters paint
//! mode: stop the animation, select paint, then commit with auto-refresh.
//! One shared color is a fill report. Mixed colors are sent 15 keys at a
//! time. LED index is the firmware index. Unwired US slots are skipped.
//! The save command is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectDuckyOneSeriesControllers";

const LEDS: usize = 120;
const WIDTH: usize = 22;
const HEIGHT: usize = 6;
const NA: i16 = -1;
const CHUNK: usize = 15;

const MATRIX: [i16; WIDTH * HEIGHT] = [
    96, NA, 97, 98, 99, 104, 105, 106, 112, 113, NA, 114, 67, 68, 69, 102, 103, 107, 110, 111, 109,
    108, 0, 1, 8, 9, 16, 17, 24, 25, 32, 33, 40, 41, 48, NA, 49, 56, 57, 64, 72, 73, 80, 81, 2, 3,
    10, 11, 18, 19, 26, 27, 34, 35, 42, 43, 50, NA, 51, 58, 59, 66, 74, 75, 82, 83, 4, 5, 12, 13,
    20, 21, 28, 29, 36, 37, 44, 45, NA, NA, 52, NA, NA, NA, 76, 77, 84, NA, 6, NA, 7, 14, 15, 22,
    23, 30, 31, 38, 39, 46, NA, NA, 47, NA, 61, NA, 78, 79, 86, 85, 91, 90, 92, NA, NA, NA, 93, NA,
    NA, NA, 94, 95, 60, NA, 54, 63, 62, 70, 71, NA, 87, NA,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Ducky One Series RGB: {err}"))
}

fn wired(index: usize) -> bool {
    MATRIX.contains(&(index as i16))
}

fn report(command: u8) -> [u8; 64] {
    let mut buf = [0u8; 64];
    buf[0] = command;
    buf
}

fn write_report(device: &HidDevice, payload: &[u8; 64]) -> Result<(), DeviceError> {
    let mut packet = [0u8; 65];
    packet[1..].copy_from_slice(payload);
    device.write(&packet).map_err(io)?;
    let mut reply = [0u8; 64];
    let _ = device.read_timeout(&mut reply, 100);
    Ok(())
}

fn init(device: &HidDevice) -> Result<(), DeviceError> {
    let mut event = report(0x42);
    event[4] = 0x01;
    event[7] = 0x01;
    event[8] = 0x01;
    write_report(device, &event)?;
    thread::sleep(Duration::from_millis(10));
    let mut query = report(0x40);
    query[1] = 0x63;
    write_report(device, &query)?;
    thread::sleep(Duration::from_millis(10));
    let mut session = report(0x41);
    session[1] = 0x01;
    write_report(device, &session)?;
    thread::sleep(Duration::from_millis(10));
    write_report(device, &report(0x52))?;
    thread::sleep(Duration::from_millis(10));
    let mut write2 = report(0x52);
    write2[1] = 0x01;
    write2[2] = 0x01;
    write_report(device, &write2)?;
    thread::sleep(Duration::from_millis(10));
    let mut header = report(0x52);
    header[1] = 0x29;
    header[2] = 0x01;
    write_report(device, &header)?;
    thread::sleep(Duration::from_millis(10));
    let mut colors = report(0x52);
    colors[1] = 0x28;
    write_report(device, &colors)?;
    thread::sleep(Duration::from_millis(10));
    Ok(())
}

fn stop_animation(device: &HidDevice) -> Result<(), DeviceError> {
    let mut session = report(0x41);
    session[1] = 0x01;
    write_report(device, &session)?;
    thread::sleep(Duration::from_millis(10));
    let mut stop = report(0x51);
    stop[1] = 0x28;
    stop[4] = 0xFE;
    write_report(device, &stop)
}

fn enter_paint(device: &HidDevice) -> Result<(), DeviceError> {
    stop_animation(device)?;
    thread::sleep(Duration::from_millis(20));
    let mut paint = report(0x41);
    paint[1] = 0x02;
    write_report(device, &paint)?;
    thread::sleep(Duration::from_millis(20));
    let mut commit = report(0xC0);
    commit[1] = 0xF0;
    commit[4] = 0x01;
    write_report(device, &commit)
}

fn fill_report(color: Color) -> [u8; 64] {
    let mut buf = report(0xC0);
    buf[4] = color.r;
    buf[5] = color.g;
    buf[6] = color.b;
    buf
}

fn key_report(keys: &[(u8, Color)]) -> [u8; 64] {
    let mut buf = report(0xC0);
    buf[1] = 0x01;
    buf[2] = keys.len() as u8;
    for (index, (id, color)) in keys.iter().enumerate() {
        let offset = 4 + index * 4;
        buf[offset] = *id;
        buf[offset + 1] = color.r;
        buf[offset + 2] = color.g;
        buf[offset + 3] = color.b;
    }
    buf
}

fn positions() -> Vec<Point2D> {
    let mut out = vec![Point2D { x: 0.0, y: 0.0 }; LEDS];
    for (cell, led) in MATRIX.iter().enumerate() {
        if *led < 0 {
            continue;
        }
        out[*led as usize] = Point2D {
            x: (cell % WIDTH) as f32 / (WIDTH - 1) as f32,
            y: (cell / WIDTH) as f32 / (HEIGHT - 1) as f32,
        };
    }
    out
}

pub struct DuckyOneSeries {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
    paint: bool,
}

impl DuckyOneSeries {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        init(&device)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "ducky-one-series".into(),
                vendor: "Ducky".into(),
                model: "Ducky One Series RGB".into(),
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
            device: Mutex::new(device),
            positions: positions(),
            paint: false,
        })
    }
}

impl RgbDevice for DuckyOneSeries {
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
        let device = self.device.lock().map_err(io)?;
        if !self.paint {
            enter_paint(&device)?;
            self.paint = true;
        }
        if colors.iter().all(|color| *color == colors[0]) {
            write_report(&device, &fill_report(colors[0]))?;
            return Ok(());
        }
        let keys: Vec<(u8, Color)> = colors
            .iter()
            .enumerate()
            .filter(|(index, _)| wired(*index))
            .map(|(index, color)| (index as u8, *color))
            .collect();
        for chunk in keys.chunks(CHUNK) {
            write_report(&device, &key_report(chunk))?;
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_reports_match_openrgb() {
        let fill = fill_report(Color::new(1, 2, 3));
        assert_eq!(&fill[..7], &[0xC0, 0x00, 0x00, 0x00, 1, 2, 3]);
        let keys = key_report(&[(0, Color::new(4, 5, 6))]);
        assert_eq!(&keys[..8], &[0xC0, 0x01, 0x01, 0x00, 0, 4, 5, 6]);
        assert!(wired(0));
        assert!(!wired(53));
        assert_eq!(positions().len(), LEDS);
        assert_eq!(MATRIX.iter().filter(|led| **led >= 0).count(), 108);
    }

    #[test]
    fn the_catalog_row_is_the_one_series() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].7),
            (0x04D9, 0x0245, 1, 0xFF00, "Ducky One Series RGB")
        );
    }
}
