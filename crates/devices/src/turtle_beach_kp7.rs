//! Turtle Beach Command Series KP7 keypad.
//!
//! Reports follow OpenRGB `TurtleBeachKP7Controller` (GPL-2.0-or-later).
//! Open sends the 5-byte feature report `0E 00 01 00 00` so the keypad
//! leaves its onboard effects. Direct color is two 64-byte writes with
//! report id `EF`. Page 0 carries the first 62 color bytes and page 1
//! carries the rest. The 33 LEDs are presented as indicators, keypad,
//! and wrist rest, then remapped into the device color buffer. The
//! keypad leaves direct mode without traffic, so the last frame is
//! resent every 50 ms. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const DETECTOR: &str = "DetectTurtleBeachKP7Controllers";

const LEDS: usize = 33;
const FRAME: usize = LEDS * 3;
const PAGE0: usize = 62;
const KEEPALIVE: Duration = Duration::from_millis(50);

const LED_ORDER: [usize; LEDS] = [
    28, 29, 30, 21, 0, 7, 14, 8, 22, 15, 1, 11, 23, 2, 9, 4, 18, 10, 24, 16, 25, 5, 17, 3, 13, 12,
    19, 27, 6, 20, 26, 31, 32,
];

const KEYPAD_POS: [(u8, u8); 28] = [
    (0, 0),
    (1, 0),
    (2, 0),
    (3, 0),
    (0, 1),
    (1, 1),
    (2, 1),
    (3, 1),
    (4, 1),
    (0, 2),
    (1, 2),
    (2, 2),
    (3, 2),
    (4, 2),
    (0, 3),
    (1, 3),
    (2, 3),
    (3, 3),
    (4, 3),
    (0, 4),
    (1, 4),
    (2, 4),
    (3, 4),
    (4, 4),
    (0, 5),
    (2, 5),
    (3, 5),
    (3, 6),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Turtle Beach KP7: {err}"))
}

fn enter_direct() -> [u8; 5] {
    [0x0E, 0x00, 0x01, 0x00, 0x00]
}

fn frame_bytes(colors: &[Color]) -> [u8; FRAME] {
    let mut frame = [0u8; FRAME];
    for (index, color) in colors.iter().enumerate().take(LEDS) {
        let slot = LED_ORDER[index] * 3;
        frame[slot] = color.r;
        frame[slot + 1] = color.g;
        frame[slot + 2] = color.b;
    }
    frame
}

fn page(index: u8, frame: &[u8; FRAME]) -> [u8; 64] {
    let mut report = [0u8; 64];
    report[0] = 0xEF;
    report[1] = index;
    if index == 0 {
        report[2..2 + PAGE0].copy_from_slice(&frame[..PAGE0]);
    } else {
        let rest = FRAME - PAGE0;
        report[2..2 + rest].copy_from_slice(&frame[PAGE0..]);
    }
    report
}

fn send_frame(device: &HidDevice, frame: &[u8; FRAME]) -> Result<(), DeviceError> {
    device.write(&page(0, frame)).map_err(io)?;
    device.write(&page(1, frame)).map_err(io)?;
    Ok(())
}

fn positions() -> Vec<Point2D> {
    let mut points = Vec::with_capacity(LEDS);
    for index in 0..3 {
        points.push(Point2D {
            x: index as f32 / 4.0,
            y: 0.0,
        });
    }
    for (column, row) in KEYPAD_POS {
        points.push(Point2D {
            x: f32::from(column) / 4.0,
            y: (f32::from(row) + 1.0) / 8.0,
        });
    }
    points.push(Point2D { x: 0.0, y: 1.0 });
    points.push(Point2D { x: 1.0, y: 1.0 });
    points
}

pub struct TurtleBeachKp7 {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Arc<Mutex<HidDevice>>,
    last: Arc<Mutex<Option<[u8; FRAME]>>>,
    stop: Arc<AtomicBool>,
    keepalive: Option<JoinHandle<()>>,
}

impl TurtleBeachKp7 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 4 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        device.send_feature_report(&enter_direct()).map_err(io)?;
        let device = Arc::new(Mutex::new(device));
        let last = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let keepalive = thread::spawn({
            let device = Arc::clone(&device);
            let last = Arc::clone(&last);
            let stop = Arc::clone(&stop);
            move || {
                while !stop.load(Ordering::Relaxed) {
                    thread::sleep(KEEPALIVE);
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let frame = last.lock().ok().and_then(|frame| *frame);
                    let Some(frame) = frame else {
                        continue;
                    };
                    if let Ok(device) = device.lock() {
                        let _ = send_frame(&device, &frame);
                    }
                }
            }
        });
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "turtle-beach-kp7".into(),
                vendor: "Turtle Beach".into(),
                model: "Turtle Beach Command Series KP7".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Keypad".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: positions(),
            device,
            last,
            stop,
            keepalive: Some(keepalive),
        })
    }
}

impl RgbDevice for TurtleBeachKp7 {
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
        let frame = frame_bytes(colors);
        let device = self.device.lock().map_err(io)?;
        send_frame(&device, &frame)?;
        drop(device);
        if let Ok(mut last) = self.last.lock() {
            *last = Some(frame);
        }
        Ok(())
    }
}

impl Drop for TurtleBeachKp7 {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.keepalive.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_pages_match_openrgb() {
        assert_eq!(enter_direct(), [0x0E, 0x00, 0x01, 0x00, 0x00]);
        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let frame = frame_bytes(&colors);
        assert_eq!(&frame[28 * 3..28 * 3 + 3], &[1, 2, 3]);
        let page0 = page(0, &frame);
        let page1 = page(1, &frame);
        assert_eq!(&page0[..2], &[0xEF, 0x00]);
        assert_eq!(&page1[..2], &[0xEF, 0x01]);
        assert_eq!(
            &page1[2 + (28 * 3 - PAGE0)..2 + (28 * 3 - PAGE0) + 3],
            &[1, 2, 3]
        );
        assert_eq!(positions().len(), LEDS);
        assert_eq!(LED_ORDER.len(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_kp7() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x10F5);
        assert_eq!(found[0].1, 0x503A);
        assert_eq!(found[0].2, 4);
    }
}
