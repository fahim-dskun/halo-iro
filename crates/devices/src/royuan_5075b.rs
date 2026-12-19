//! Akko 5075B Plus keyboard, USB cable.
//!
//! Reports follow OpenRGB `RoyuanKeyboardController` with the Akko 5075B
//! Plus profile (GPL-2.0-or-later). There is no direct mode. Open reads
//! the LED parameters with command `0x87` and refuses the keyboard if
//! that read fails. A color write is command `0x07`, static mode `0x01`,
//! speed `0x04` on the wire, brightness `0x03`, and single-color option
//! `0x08`, then red, green, and blue. The 5075B Plus swaps that option:
//! `0x07` is the rainbow option on this board. The checksum is the ones
//! complement of the low byte of the sum. The keyboard locks up if
//! writes are too close, so a write waits 500 ms and the next transfer
//! waits 1500 ms. The keyboard saves the color, so an unchanged frame is
//! not written again. USB ID `3151:4015` is shared with the Attack Shark
//! K86; this driver opens the board only when the product name contains
//! `Akko`.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DETECTOR: &str = "DetectRoyuan5075BPlusKeyboardControllers";

const REPORT: usize = 65;
const PRE_SET: Duration = Duration::from_millis(500);
const POST_SET: Duration = Duration::from_millis(1500);
const READ_PAUSE: Duration = Duration::from_millis(80);
const BRIGHTNESS: u8 = 0x03;
const SPEED_WIRE: u8 = 0x04;
const STATIC: u8 = 0x01;
const SINGLE: u8 = 0x08;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Akko 5075B Plus: {err}"))
}

fn checksum(bytes: &[u8]) -> u8 {
    let sum: u32 = bytes.iter().map(|byte| u32::from(*byte)).sum();
    0xFF - (sum as u8)
}

fn read_request() -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = 0x87;
    report[8] = checksum(&report[1..8]);
    report
}

fn color_packet(color: Color) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = 0x07;
    report[2] = STATIC;
    report[3] = SPEED_WIRE;
    report[4] = BRIGHTNESS;
    report[5] = SINGLE;
    report[6] = color.r;
    report[7] = color.g;
    report[8] = color.b;
    report[9] = checksum(&report[1..9]);
    report
}

fn read_state(device: &HidDevice) -> Result<(), DeviceError> {
    device.send_feature_report(&read_request()).map_err(io)?;
    for _ in 0..5 {
        thread::sleep(READ_PAUSE);
        let mut response = [0u8; REPORT];
        let read = device.get_feature_report(&mut response).map_err(io)?;
        if read > 8 && response[1] == 0x87 {
            return Ok(());
        }
    }
    Err(io("keyboard did not answer the LED parameter read"))
}

struct Pace {
    pending: Option<[u8; REPORT]>,
    running: bool,
    next: Instant,
}

fn write_loop(device: Arc<Mutex<HidDevice>>, pace: Arc<(Mutex<Pace>, Condvar)>) {
    let (lock, ready) = &*pace;
    loop {
        let mut state = lock.lock().expect("5075b pace");
        while state.pending.is_none() && state.running {
            state = ready.wait(state).expect("5075b pace");
        }
        if state.pending.is_none() {
            break;
        }
        let due = state.next.max(Instant::now() + PRE_SET);
        drop(state);
        thread::sleep(due.saturating_duration_since(Instant::now()));
        let mut state = lock.lock().expect("5075b pace");
        let Some(packet) = state.pending.take() else {
            continue;
        };
        drop(state);
        if let Ok(device) = device.lock() {
            let _ = device.send_feature_report(&packet);
        }
        let mut state = lock.lock().expect("5075b pace");
        state.next = Instant::now() + POST_SET;
    }
}

pub struct Royuan5075B {
    descriptor: DeviceDescriptor,
    positions: [Point2D; 1],
    device: Arc<Mutex<HidDevice>>,
    pace: Arc<(Mutex<Pace>, Condvar)>,
    writer: Option<JoinHandle<()>>,
    last: Option<Color>,
}

impl Royuan5075B {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Option<Self>, DeviceError> {
        if info.interface_number() != 2 {
            return Err(io("unexpected interface"));
        }
        if !info
            .product_string()
            .is_some_and(|product| product.contains("Akko"))
        {
            return Ok(None);
        }
        let device = info.open_device(api).map_err(io)?;
        read_state(&device)?;
        let device = Arc::new(Mutex::new(device));
        let pace = Arc::new((
            Mutex::new(Pace {
                pending: None,
                running: true,
                next: Instant::now() + PRE_SET,
            }),
            Condvar::new(),
        ));
        let writer = thread::spawn({
            let device = Arc::clone(&device);
            let pace = Arc::clone(&pace);
            move || write_loop(device, pace)
        });
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "royuan-akko-5075b-plus".into(),
                vendor: "Akko".into(),
                model: name.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: [Point2D { x: 0.5, y: 0.5 }],
            device,
            pace,
            writer: Some(writer),
            last: None,
        }))
    }
}

impl RgbDevice for Royuan5075B {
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
        let color = colors.first().copied().unwrap_or(Color::BLACK);
        if self.last == Some(color) {
            return Ok(());
        }
        let (lock, ready) = &*self.pace;
        let mut state = lock.lock().map_err(io)?;
        state.pending = Some(color_packet(color));
        ready.notify_all();
        self.last = Some(color);
        Ok(())
    }
}

impl Drop for Royuan5075B {
    fn drop(&mut self) {
        let (lock, ready) = &*self.pace;
        if let Ok(mut state) = lock.lock() {
            state.running = false;
            ready.notify_all();
        }
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        let wait = lock
            .lock()
            .ok()
            .map(|state| state.next.saturating_duration_since(Instant::now()))
            .unwrap_or(Duration::ZERO);
        if !wait.is_zero() {
            thread::sleep(wait);
        }
        let _ = &self.device;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_packet_uses_the_swapped_color_option() {
        let packet = color_packet(Color::new(1, 2, 3));
        assert_eq!(&packet[1..9], &[0x07, 0x01, 0x04, 0x03, 0x08, 1, 2, 3]);
        assert_eq!(
            packet[9],
            checksum(&[0x07, 0x01, 0x04, 0x03, 0x08, 1, 2, 3])
        );
        assert_eq!(packet.len(), 65);
        let request = read_request();
        assert_eq!(request[1], 0x87);
        assert_eq!(request[8], checksum(&request[1..8]));
    }

    #[test]
    fn the_catalog_row_is_the_5075b_plus() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x3151);
        assert_eq!(found[0].1, 0x4015);
        assert_eq!(found[0].2, 2);
    }
}
