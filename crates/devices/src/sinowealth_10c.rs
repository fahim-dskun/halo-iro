//! Sinowealth keyboards with USB ID 258A:010C.
//!
//! Reports follow OpenRGB `SinowealthKeyboard10cController` (GPL-2.0-or-later).
//! Open sends the 520-byte probe `06 82 01 00 01 00 06`, reads feature
//! report `06`, and takes the model id from byte 13. Unknown model ids
//! stay closed. Direct color is a 520-byte feature report `06 08`, with
//! `01` at byte 4, `7A 01` at bytes 6 and 7, then red, green, and blue
//! for each LED index. The color buffer is sized to the highest LED
//! index plus one, because these boards leave gaps in the index range.
//! The keyboard leaves direct mode without traffic, so the last frame is
//! resent when it is more than one second old. Nothing is saved.
//! Positions are a single row: the channel is the sparse LED buffer,
//! including unused indices.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DETECTOR: &str = "DetectSinowealthKeyboard10c";

const REPORT: usize = 520;
const KEEPALIVE: Duration = Duration::from_millis(500);
const STALE: Duration = Duration::from_secs(1);

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Sinowealth keyboard: {err}"))
}

fn model(id: u8) -> Option<(&'static str, usize)> {
    match id {
        0xBE => Some(("Kreo Swarm", 96)),
        0xCD => Some(("AULA F75", 90)),
        0xA4 => Some(("AULA F99", 113)),
        0x0B => Some(("AULA F87 Pro", 102)),
        0xA3 => Some(("LEOBOG Hi75C Pro", 90)),
        0x20 | 0x05 => Some(("Redragon K686 Eisa Pro", 113)),
        _ => None,
    }
}

fn probe() -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[0] = 0x06;
    report[1] = 0x82;
    report[2] = 0x01;
    report[4] = 0x01;
    report[6] = 0x06;
    report
}

fn direct_packet(colors: &[Color]) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[0] = 0x06;
    report[1] = 0x08;
    report[4] = 0x01;
    report[6] = 0x7A;
    report[7] = 0x01;
    for (index, color) in colors.iter().enumerate() {
        let offset = 0x08 + index * 3;
        if offset + 2 >= REPORT {
            break;
        }
        report[offset] = color.r;
        report[offset + 1] = color.g;
        report[offset + 2] = color.b;
    }
    report
}

fn positions(count: usize) -> Vec<Point2D> {
    (0..count)
        .map(|index| Point2D {
            x: if count <= 1 {
                0.5
            } else {
                index as f32 / (count - 1) as f32
            },
            y: 0.5,
        })
        .collect()
}

fn read_model(device: &HidDevice) -> Result<u8, DeviceError> {
    device.send_feature_report(&probe()).map_err(io)?;
    let mut response = [0u8; REPORT];
    response[0] = 0x06;
    let read = device.get_feature_report(&mut response).map_err(io)?;
    if read <= 13 {
        return Err(io("model reply is too short"));
    }
    Ok(response[13])
}

pub struct Sinowealth10c {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Arc<Mutex<HidDevice>>,
    leds: usize,
    last: Arc<Mutex<Option<Vec<Color>>>>,
    written: Arc<Mutex<Instant>>,
    stop: Arc<AtomicBool>,
    keepalive: Option<JoinHandle<()>>,
}

impl Sinowealth10c {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        let id = read_model(&device)?;
        let Some((name, leds)) = model(id) else {
            return Err(io("unknown model id"));
        };
        let device = Arc::new(Mutex::new(device));
        let last: Arc<Mutex<Option<Vec<Color>>>> = Arc::new(Mutex::new(None));
        let written = Arc::new(Mutex::new(Instant::now()));
        let stop = Arc::new(AtomicBool::new(false));
        let keepalive = thread::spawn({
            let device = Arc::clone(&device);
            let last = Arc::clone(&last);
            let written = Arc::clone(&written);
            let stop = Arc::clone(&stop);
            move || {
                while !stop.load(Ordering::Relaxed) {
                    thread::sleep(KEEPALIVE);
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let stale = written
                        .lock()
                        .map(|at| at.elapsed() > STALE)
                        .unwrap_or(false);
                    if !stale {
                        continue;
                    }
                    let frame = last.lock().ok().and_then(|frame| frame.clone());
                    let Some(frame) = frame else {
                        continue;
                    };
                    if let Ok(device) = device.lock() {
                        let _ = device.send_feature_report(&direct_packet(&frame));
                        thread::sleep(Duration::from_millis(1));
                    }
                    if let Ok(mut at) = written.lock() {
                        *at = Instant::now();
                    }
                }
            }
        });
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("sinowealth-10c-{id:02x}"),
                vendor: "Sinowealth".into(),
                model: name.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Keyboard".into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: positions(leds),
            device,
            leds,
            last,
            written,
            stop,
            keepalive: Some(keepalive),
        })
    }
}

impl RgbDevice for Sinowealth10c {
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
        if colors.len() != self.leds {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&direct_packet(colors))
            .map_err(io)?;
        thread::sleep(Duration::from_millis(1));
        drop(device);
        if let Ok(mut last) = self.last.lock() {
            *last = Some(colors.to_vec());
        }
        if let Ok(mut at) = self.written.lock() {
            *at = Instant::now();
        }
        Ok(())
    }
}

impl Drop for Sinowealth10c {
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
    fn probe_and_direct_packets_match_openrgb() {
        let request = probe();
        assert_eq!(&request[..7], &[0x06, 0x82, 0x01, 0x00, 0x01, 0x00, 0x06]);
        let packet = direct_packet(&[Color::new(1, 2, 3), Color::BLACK]);
        assert_eq!(
            &packet[..8],
            &[0x06, 0x08, 0x00, 0x00, 0x01, 0x00, 0x7A, 0x01]
        );
        assert_eq!(&packet[8..11], &[1, 2, 3]);
        assert_eq!(packet.len(), 520);
        assert_eq!(model(0xA4), Some(("AULA F99", 113)));
        assert_eq!(model(0x05), Some(("Redragon K686 Eisa Pro", 113)));
        assert_eq!(model(0x00), None);
        assert_eq!(positions(113).len(), 113);
    }

    #[test]
    fn the_catalog_row_is_the_010c_keyboard() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x258A);
        assert_eq!(found[0].1, 0x010C);
        assert_eq!(found[0].2, 1);
    }
}
