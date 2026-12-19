//! Zalman Z Sync lighting controller.
//!
//! Reports follow OpenRGB `ZalmanZSyncController` (GPL-2.0-or-later). The
//! protocol matches the Corsair Lighting Node with eight channels. Every
//! packet is a 65-byte write with report id 0, and OpenRGB reads 17 bytes
//! after each write. Direct color sets port state `02`, then sends red,
//! green, and blue planes of up to 50 LEDs with command `32`, then commits
//! with `33 FF`. The controller returns to rainbow mode without a commit,
//! so a commit is sent when the last one is more than a second old.
//! OpenRGB starts each header at 0 LEDs until the zone is configured. The
//! port exposes 16 LEDs per header, up to 40, and the channel length sets
//! the count. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DETECTOR: &str = "DetectZalmanZSyncControllers";

const CHANNELS: usize = 8;
const DEFAULT_LEDS: usize = 16;
const MAX_LEDS: usize = 40;
const REPORT: usize = 65;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Zalman Z Sync: {err}"))
}

fn packet(command: u8) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = command;
    report
}

fn port_state(channel: u8) -> [u8; REPORT] {
    let mut report = packet(0x38);
    report[2] = channel;
    report[3] = 0x02;
    report
}

fn direct(channel: u8, start: u8, colors: &[u8], plane: u8) -> [u8; REPORT] {
    let mut report = packet(0x32);
    report[2] = channel;
    report[3] = start;
    report[4] = colors.len() as u8;
    report[5] = plane;
    report[6..6 + colors.len()].copy_from_slice(colors);
    report
}

fn commit() -> [u8; REPORT] {
    let mut report = packet(0x33);
    report[2] = 0xFF;
    report
}

fn exchange(device: &HidDevice, report: &[u8; REPORT]) -> Result<(), DeviceError> {
    device.write(report).map_err(io)?;
    let mut reply = [0u8; 17];
    let _ = device.read_timeout(&mut reply, 50);
    Ok(())
}

fn send_channel(device: &HidDevice, channel: u8, colors: &[Color]) -> Result<(), DeviceError> {
    exchange(device, &port_state(channel))?;
    let mut offset = 0;
    while offset < colors.len() {
        let end = (offset + 50).min(colors.len());
        let slice = &colors[offset..end];
        let red: Vec<u8> = slice.iter().map(|color| color.r).collect();
        let green: Vec<u8> = slice.iter().map(|color| color.g).collect();
        let blue: Vec<u8> = slice.iter().map(|color| color.b).collect();
        exchange(device, &direct(channel, offset as u8, &red, 0))?;
        exchange(device, &direct(channel, offset as u8, &green, 1))?;
        exchange(device, &direct(channel, offset as u8, &blue, 2))?;
        offset = end;
    }
    exchange(device, &commit())
}

pub struct ZalmanZSync {
    descriptor: DeviceDescriptor,
    device: Arc<Mutex<HidDevice>>,
    last_commit: Arc<Mutex<Instant>>,
    stop: Arc<AtomicBool>,
    keepalive: Option<JoinHandle<()>>,
}

impl ZalmanZSync {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        let mut firmware = packet(0x02);
        device.write(&firmware).map_err(io)?;
        firmware = [0u8; REPORT];
        let _ = device.read_timeout(&mut firmware, 150);
        let device = Arc::new(Mutex::new(device));
        let last_commit = Arc::new(Mutex::new(Instant::now()));
        let stop = Arc::new(AtomicBool::new(false));
        let keepalive = thread::spawn({
            let device = Arc::clone(&device);
            let last_commit = Arc::clone(&last_commit);
            let stop = Arc::clone(&stop);
            move || {
                while !stop.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_secs(1));
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let due = last_commit
                        .lock()
                        .map(|stamp| stamp.elapsed() > Duration::from_secs(1))
                        .unwrap_or(false);
                    if !due {
                        continue;
                    }
                    if let Ok(device) = device.lock() {
                        let _ = exchange(&device, &commit());
                    }
                    if let Ok(mut stamp) = last_commit.lock() {
                        *stamp = Instant::now();
                    }
                }
            }
        });
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "zalman-z-sync".into(),
                vendor: "Zalman".into(),
                model: "Zalman Z Sync".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: (0..CHANNELS)
                    .map(|index| ChannelInfo {
                        index,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: format!("Addressable RGB Header {}", index + 1),
                        default_led_count: DEFAULT_LEDS,
                        max_led_count: MAX_LEDS,
                        resizable: true,
                        requires_user_mapping: true,
                    })
                    .collect(),
            },
            device,
            last_commit,
            stop,
            keepalive: Some(keepalive),
        })
    }
}

impl RgbDevice for ZalmanZSync {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index >= CHANNELS {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.is_empty() || colors.len() > MAX_LEDS {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        send_channel(&device, index as u8, colors)?;
        drop(device);
        if let Ok(mut stamp) = self.last_commit.lock() {
            *stamp = Instant::now();
        }
        Ok(())
    }
}

impl Drop for ZalmanZSync {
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
    fn direct_packets_match_openrgb() {
        let state = port_state(3);
        assert_eq!(&state[..4], &[0, 0x38, 3, 0x02]);
        let red = direct(3, 0, &[1, 2], 0);
        assert_eq!(&red[..8], &[0, 0x32, 3, 0, 2, 0, 1, 2]);
        let commit = commit();
        assert_eq!(&commit[..3], &[0, 0x33, 0xFF]);
        let firmware = packet(0x02);
        assert_eq!(&firmware[..2], &[0, 0x02]);
    }

    #[test]
    fn the_catalog_row_is_the_z_sync() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1C57);
        assert_eq!(found[0].1, 0x7ED0);
    }
}
