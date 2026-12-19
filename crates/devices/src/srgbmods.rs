//! SRGBmods Pico LED Controller and LED Controller v1.
//!
//! Reports follow OpenRGB `SRGBmodsPicoController` and
//! `SRGBmodsLEDControllerV1` (GPL-2.0-or-later). The detector opens the USB
//! ID and keeps the device only when the product string matches. Both use
//! 65-byte writes with a leading report id of 0, and 20 RGB triples per
//! packet starting at byte 5.
//!
//! The Pico packet is this packet id, reset 0, last packet id, then channel
//! plus one. Two channels hold up to 512 LEDs. The controller returns to
//! hardware mode unless it hears from the host, so a keepalive packet is
//! sent on channel 2 when the last packet is more than a second old. The
//! keepalive thread checks every 5 seconds.
//!
//! Controller v1 has one channel of up to 800 LEDs. Direct mode first sends
//! configuration `BB` with hardware lighting and color compression off, then
//! waits 200 ms. Color packets are this packet id, last packet id, reset 0,
//! and `0xAA`. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DETECTOR: &str = "DetectSRGBmodsControllers";

const REPORT: usize = 65;
const LEDS_PER_PACKET: usize = 20;
const PICO_PID: u16 = 0x1123;
const V1_PID: u16 = 0x1205;
const PICO_MAX: usize = 512;
const V1_MAX: usize = 800;
const DEFAULT_LEDS: usize = 16;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("SRGBmods: {err}"))
}

fn product_kind(product: &str) -> Option<Kind> {
    match product {
        "SRGBmods Pico LED Controller" | "Pico LED Controller" => Some(Kind::Pico),
        "LED Controller v1" => Some(Kind::V1),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Pico,
    V1,
}

fn pico_packet(channel: u8, packet_id: u8, last_id: u8, colors: &[Color]) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = packet_id;
    report[3] = last_id;
    report[4] = channel + 1;
    for (index, color) in colors.iter().take(LEDS_PER_PACKET).enumerate() {
        let offset = 5 + index * 3;
        report[offset] = color.r;
        report[offset + 1] = color.g;
        report[offset + 2] = color.b;
    }
    report
}

fn v1_packet(packet_id: u8, last_id: u8, colors: &[Color]) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = packet_id;
    report[2] = last_id;
    report[4] = 0xAA;
    for (index, color) in colors.iter().take(LEDS_PER_PACKET).enumerate() {
        let offset = 5 + index * 3;
        report[offset] = color.r;
        report[offset + 1] = color.g;
        report[offset + 2] = color.b;
    }
    report
}

fn v1_direct_config() -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[4] = 0xBB;
    report
}

fn packets_for(colors: &[Color]) -> usize {
    colors.len().div_ceil(LEDS_PER_PACKET)
}

struct Shared {
    device: HidDevice,
    last_commit: Instant,
}

fn keepalive(shared: &Mutex<Shared>, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        if let Ok(mut state) = shared.lock() {
            if state.last_commit.elapsed() > Duration::from_secs(1) {
                let packet = pico_packet(1, 0, 0, &[]);
                let _ = state.device.write(&packet);
                state.last_commit = Instant::now();
            }
        }
        for _ in 0..50 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

pub struct Srgbmods {
    descriptor: DeviceDescriptor,
    kind: Kind,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    keepalive: Option<JoinHandle<()>>,
    direct: bool,
}

impl Srgbmods {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Option<Self>, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        let product = device
            .get_product_string()
            .ok()
            .flatten()
            .or_else(|| info.product_string().map(str::to_string))
            .unwrap_or_default();
        let Some(kind) = product_kind(&product) else {
            return Ok(None);
        };
        if (kind == Kind::Pico && info.product_id() != PICO_PID)
            || (kind == Kind::V1 && info.product_id() != V1_PID)
        {
            return Ok(None);
        }
        let (channels, max) = match kind {
            Kind::Pico => (2, PICO_MAX),
            Kind::V1 => (1, V1_MAX),
        };
        let shared = Arc::new(Mutex::new(Shared {
            device,
            last_commit: Instant::now() - Duration::from_secs(2),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let keepalive = if kind == Kind::Pico {
            let thread_shared = Arc::clone(&shared);
            let thread_stop = Arc::clone(&stop);
            Some(thread::spawn(move || {
                keepalive(&thread_shared, &thread_stop)
            }))
        } else {
            None
        };
        let model = match kind {
            Kind::Pico => "SRGBmods Pico LED Controller",
            Kind::V1 => "SRGBMods LED Controller v1",
        };
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("srgbmods-{:04x}", info.product_id()),
                vendor: "SRGBmods.net".into(),
                model: if name.is_empty() { model } else { name }.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: (0..channels)
                    .map(|index| ChannelInfo {
                        index,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: format!("Addressable RGB Header {}", index + 1),
                        default_led_count: DEFAULT_LEDS,
                        max_led_count: max,
                        resizable: true,
                        requires_user_mapping: true,
                    })
                    .collect(),
            },
            kind,
            shared,
            stop,
            keepalive,
            direct: false,
        }))
    }

    fn send_colors(&mut self, channel: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let packets = packets_for(colors);
        let mut state = self.shared.lock().map_err(io)?;
        if self.kind == Kind::V1 && !self.direct {
            state.device.write(&v1_direct_config()).map_err(io)?;
            thread::sleep(Duration::from_millis(200));
            self.direct = true;
        }
        for packet_idx in 0..packets {
            let start = packet_idx * LEDS_PER_PACKET;
            let end = (start + LEDS_PER_PACKET).min(colors.len());
            let slice = &colors[start..end];
            let packet = match self.kind {
                Kind::Pico => {
                    pico_packet(channel as u8, (packet_idx + 1) as u8, packets as u8, slice)
                }
                Kind::V1 => v1_packet((packet_idx + 1) as u8, packets as u8, slice),
            };
            state.device.write(&packet).map_err(io)?;
            state.last_commit = Instant::now();
        }
        Ok(())
    }
}

impl RgbDevice for Srgbmods {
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
        let max = self
            .descriptor
            .channels
            .get(index)
            .ok_or(DeviceError::InvalidChannel(index))?
            .max_led_count;
        if colors.is_empty() || colors.len() > max {
            return Err(io("unexpected LED count"));
        }
        self.send_colors(index, colors)
    }
}

impl Drop for Srgbmods {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.keepalive.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pico_and_v1_packets_match_openrgb() {
        let colors = [Color::new(1, 2, 3), Color::new(4, 5, 6)];
        let pico = pico_packet(0, 1, 1, &colors);
        assert_eq!(&pico[..11], &[0, 1, 0, 1, 1, 1, 2, 3, 4, 5, 6]);
        let keepalive = pico_packet(1, 0, 0, &[]);
        assert_eq!(&keepalive[..5], &[0, 0, 0, 0, 2]);
        let v1 = v1_packet(1, 1, &colors);
        assert_eq!(&v1[..11], &[0, 1, 1, 0, 0xAA, 1, 2, 3, 4, 5, 6]);
        let config = v1_direct_config();
        assert_eq!(config[4], 0xBB);
        assert!(config[5..].iter().all(|byte| *byte == 0));
        assert_eq!(packets_for(&[Color::BLACK; 21]), 2);
        assert_eq!(product_kind("Pico LED Controller"), Some(Kind::Pico));
        assert_eq!(product_kind("LED Controller v1"), Some(Kind::V1));
        assert_eq!(product_kind("Something else"), None);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|row| row.0 == 0x16D0 && row.1 == 0x1123));
        assert!(found.iter().any(|row| row.0 == 0x16D0 && row.1 == 0x1205));
    }
}
