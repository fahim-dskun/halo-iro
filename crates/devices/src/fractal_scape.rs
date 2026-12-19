//! Fractal Design Scape headset, wireless dongle and wired.
//!
//! Reports follow OpenRGB `FractalDesignScapeController` (GPL-2.0-or-later).
//! Direct mode selects effect slot 1, then starts a stream with `02 A5 F0`.
//! Each frame is `02 A5 01` plus brightness and 12 RGB triples, left cup then
//! right cup. The last frame is resent every 2 seconds. Closing the device
//! stops the stream with `02 A5 F1`. Effect uploads are not sent, so nothing
//! is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const DETECTOR: &str = "DetectFractalDesignScapeControllers";

const REPORT_ID: u8 = 0x02;
const REPORT_SIZE: usize = 64;
const LEDS_PER_CUP: usize = 6;
const LED_COUNT: usize = 12;
const FRAME_SIZE: usize = LED_COUNT * 3;
const EFFECT_SLOT: u8 = 1;
const CMD_STREAM: u8 = 0xA5;
const CMD_STREAM_FRAME: u8 = 0x01;
const CMD_STREAM_START: u8 = 0xF0;
const CMD_STREAM_STOP: u8 = 0xF1;
const STREAM_BRIGHTNESS: u8 = 0xFF;
const CMD_EFFECT: u8 = 0xA4;
const CMD_SELECT_SLOT: u8 = 0x04;
const READ_ATTEMPTS: usize = 10;
const READ_TIMEOUT_MS: i32 = 2000;
const KEEPALIVE: Duration = Duration::from_secs(2);

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Fractal Design Scape: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x0001 => Some("Fractal Design Scape"),
        0x2001 => Some("Fractal Design Scape (Wired)"),
        _ => None,
    }
}

fn stream_report(command: u8, frame: Option<&[u8; FRAME_SIZE]>) -> [u8; REPORT_SIZE] {
    let mut report = [0u8; REPORT_SIZE];
    report[0] = REPORT_ID;
    report[1] = CMD_STREAM;
    report[2] = command;
    report[4] = STREAM_BRIGHTNESS;
    if let Some(frame) = frame {
        report[5..5 + FRAME_SIZE].copy_from_slice(frame);
    }
    report
}

fn select_slot_report(slot: u8) -> [u8; REPORT_SIZE] {
    let mut report = [0u8; REPORT_SIZE];
    report[0] = REPORT_ID;
    report[1] = CMD_EFFECT;
    report[2] = CMD_SELECT_SLOT;
    report[3] = slot;
    report
}

fn frame_bytes(colors: &[[Color; LEDS_PER_CUP]; 2]) -> [u8; FRAME_SIZE] {
    let mut frame = [0u8; FRAME_SIZE];
    for (cup, cup_colors) in colors.iter().enumerate() {
        for (led, color) in cup_colors.iter().enumerate() {
            let offset = (cup * LEDS_PER_CUP + led) * 3;
            frame[offset] = color.r;
            frame[offset + 1] = color.g;
            frame[offset + 2] = color.b;
        }
    }
    frame
}

fn select_slot(device: &HidDevice, slot: u8) -> Result<(), DeviceError> {
    let mut response = [0u8; REPORT_SIZE];
    while device.read_timeout(&mut response, 0).unwrap_or(0) > 0 {}
    device.write(&select_slot_report(slot)).map_err(io)?;
    for _ in 0..READ_ATTEMPTS {
        let read = device
            .read_timeout(&mut response, READ_TIMEOUT_MS)
            .map_err(io)?;
        if read == 0 {
            return Err(io("slot select timed out"));
        }
        if response[1] == CMD_EFFECT && response[2] == CMD_SELECT_SLOT {
            if response[3] != 0 {
                return Err(io("slot select rejected"));
            }
            return Ok(());
        }
    }
    Err(io("slot select reply missing"))
}

struct Shared {
    device: HidDevice,
    frame: [u8; FRAME_SIZE],
}

fn keepalive(shared: &Mutex<Shared>, stop: &AtomicBool) {
    let slice = Duration::from_millis(100);
    let mut waited = Duration::ZERO;
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(slice);
        waited += slice;
        if waited < KEEPALIVE {
            continue;
        }
        waited = Duration::ZERO;
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(state) = shared.lock() else {
            return;
        };
        let report = stream_report(CMD_STREAM_FRAME, Some(&state.frame));
        let _ = state.device.write(&report);
    }
}

pub struct FractalScape {
    descriptor: DeviceDescriptor,
    shared: Arc<Mutex<Shared>>,
    colors: [[Color; LEDS_PER_CUP]; 2],
    stop: Arc<AtomicBool>,
    keepalive: Option<JoinHandle<()>>,
}

impl FractalScape {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        select_slot(&device, EFFECT_SLOT)?;
        device
            .write(&stream_report(CMD_STREAM_START, None))
            .map_err(io)?;
        let shared = Arc::new(Mutex::new(Shared {
            device,
            frame: [0u8; FRAME_SIZE],
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_shared = Arc::clone(&shared);
        let thread_stop = Arc::clone(&stop);
        let keepalive = thread::spawn(move || keepalive(&thread_shared, &thread_stop));
        let channel = |index: usize, label: &str| ChannelInfo {
            index,
            default_sync_mode: DeviceSyncMode::FullDynamic,
            hardware_label: label.into(),
            default_led_count: LEDS_PER_CUP,
            max_led_count: LEDS_PER_CUP,
            resizable: false,
            requires_user_mapping: false,
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("fractal-scape-{:04x}", info.product_id()),
                vendor: "Fractal Design".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![channel(0, "Left Cup"), channel(1, "Right Cup")],
            },
            shared,
            colors: [[Color::BLACK; LEDS_PER_CUP]; 2],
            stop,
            keepalive: Some(keepalive),
        })
    }

    fn send_frame(&self) -> Result<(), DeviceError> {
        let frame = frame_bytes(&self.colors);
        let mut state = self.shared.lock().map_err(io)?;
        state.frame = frame;
        state
            .device
            .write(&stream_report(CMD_STREAM_FRAME, Some(&frame)))
            .map_err(io)?;
        Ok(())
    }
}

impl RgbDevice for FractalScape {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Headset)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index > 1 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS_PER_CUP {
            return Err(io("unexpected LED count"));
        }
        self.colors[index].copy_from_slice(colors);
        self.send_frame()
    }
}

impl Drop for FractalScape {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.keepalive.take() {
            let _ = thread.join();
        }
        if let Ok(state) = self.shared.lock() {
            let _ = state.device.write(&stream_report(CMD_STREAM_STOP, None));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_reports_match_openrgb() {
        let start = stream_report(CMD_STREAM_START, None);
        assert_eq!(&start[..5], &[0x02, 0xA5, 0xF0, 0x00, 0xFF]);
        assert!(start[5..].iter().all(|byte| *byte == 0));
        let stop = stream_report(CMD_STREAM_STOP, None);
        assert_eq!(&stop[..5], &[0x02, 0xA5, 0xF1, 0x00, 0xFF]);
        let mut colors = [[Color::BLACK; LEDS_PER_CUP]; 2];
        colors[0][0] = Color::new(1, 2, 3);
        colors[1][5] = Color::new(4, 5, 6);
        let frame = frame_bytes(&colors);
        assert_eq!(&frame[..3], &[1, 2, 3]);
        assert_eq!(&frame[33..], &[4, 5, 6]);
        let packet = stream_report(CMD_STREAM_FRAME, Some(&frame));
        assert_eq!(&packet[..5], &[0x02, 0xA5, 0x01, 0x00, 0xFF]);
        assert_eq!(&packet[5..8], &[1, 2, 3]);
        assert_eq!(&packet[38..41], &[4, 5, 6]);
        assert_eq!(packet.len(), 64);
        assert_eq!(
            &select_slot_report(EFFECT_SLOT)[..4],
            &[0x02, 0xA4, 0x04, 0x01]
        );
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in found {
            assert_eq!(row.0, 0x36BC);
            assert_eq!(row.4, 0xFF00);
            assert_eq!(row.5, 0x0001);
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
    }
}
