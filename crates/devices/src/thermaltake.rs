//! Thermaltake Riing, Riing Quad and Riing Trio fan controllers (USB HID, VID 264A).
//!
//! Protocol facts follow OpenRGB's ThermaltakeRiingController (GPL-2.0-or-later):
//! init `[0xFE, 0x33]`, then per port `[0x32, 0x52, port, mode, G, R, B, ...]`.
//! - Riing (1FA5..1FB5): 64-byte reports, per-LED mode 0x18, up to 20 LEDs per port.
//! - Riing Quad (2260..2271): 192-byte reports, direct mode 0x24, up to 60 LEDs per port.
//!   The controller leaves direct mode without a report every few seconds, so a keepalive
//!   thread resends the last frame.
//! - Riing Trio (2135..2145): 64-byte reports, direct mode 0x24, sent in 2 to 4 chunks of
//!   19 LEDs: `[0x32, 0x52, port, 0x24, 0x03, chunk, 0x00, G, R, B, ...]`.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const VID: u16 = 0x264a;
const PORTS: usize = 5;
const PER_LED_MODE: u8 = 0x18;
const DIRECT_MODE: u8 = 0x24;
const TRIO_CHUNK: usize = 19;
const QUAD_KEEPALIVE: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Riing,
    Quad,
    Trio,
}

impl Model {
    pub fn from_detector(name: &str) -> Option<Self> {
        match name {
            "DetectThermaltakeRiingControllers" => Some(Self::Riing),
            "DetectThermaltakeRiingQuadControllers" => Some(Self::Quad),
            "DetectThermaltakeRiingTrioControllers" => Some(Self::Trio),
            _ => None,
        }
    }
    /// Report length without the leading report-ID byte.
    fn report_len(self) -> usize {
        match self {
            Self::Quad => 192,
            _ => 64,
        }
    }
    fn max_leds(self) -> usize {
        match self {
            Self::Riing => 20,
            Self::Quad => 60,
            Self::Trio => TRIO_CHUNK * 4,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Riing => "Riing",
            Self::Quad => "Riing Quad",
            Self::Trio => "Riing Trio",
        }
    }
}

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Thermaltake: {e}"))
}

fn grb(leds: &[Color]) -> Vec<u8> {
    leds.iter().flat_map(|c| [c.g, c.r, c.b]).collect()
}

/// Reports (including the leading report-ID 0) that set one port to `leds`.
pub fn port_reports(model: Model, port: usize, leds: &[Color]) -> Vec<Vec<u8>> {
    let leds = &leds[..leds.len().min(model.max_leds())];
    let len = model.report_len() + 1;
    let header = |mode: u8| {
        let mut r = vec![0u8; len];
        r[1..5].copy_from_slice(&[0x32, 0x52, port as u8 + 1, mode]);
        r
    };
    match model {
        Model::Riing | Model::Quad => {
            let mut r = header(if model == Model::Riing {
                PER_LED_MODE
            } else {
                DIRECT_MODE
            });
            let data = grb(leds);
            r[5..5 + data.len()].copy_from_slice(&data);
            vec![r]
        }
        Model::Trio => {
            let data = grb(leds);
            let chunks = leds.len().div_ceil(TRIO_CHUNK).clamp(2, 4);
            (0..chunks)
                .map(|i| {
                    let mut r = header(DIRECT_MODE);
                    r[5] = 0x03;
                    r[6] = i as u8 + 1;
                    let start = (i * TRIO_CHUNK * 3).min(data.len());
                    let end = (start + TRIO_CHUNK * 3).min(data.len());
                    r[8..8 + (end - start)].copy_from_slice(&data[start..end]);
                    r
                })
                .collect()
        }
    }
}

struct Shared {
    handle: HidDevice,
    /// Last reports per port, resent by the Quad keepalive.
    last: Vec<Vec<Vec<u8>>>,
    sent_at: Instant,
}

pub struct ThermaltakeRiing {
    descriptor: DeviceDescriptor,
    model: Model,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

impl ThermaltakeRiing {
    pub fn open(
        api: &HidApi,
        info: &hidapi::DeviceInfo,
        model: Model,
    ) -> Result<Self, DeviceError> {
        let handle = info.open_device(api).map_err(io)?;
        let mut init = vec![0u8; model.report_len() + 1];
        init[1..3].copy_from_slice(&[0xfe, 0x33]);
        handle.write(&init).map_err(io)?;
        let _ = handle.read_timeout(&mut [0u8; 193], 250);
        let pid = info.product_id();
        let shared = Arc::new(Mutex::new(Shared {
            handle,
            last: vec![Vec::new(); PORTS],
            sent_at: Instant::now(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        if model == Model::Quad {
            let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
            std::thread::spawn(move || keepalive(&shared, &stop));
        }
        let channels = (0..PORTS)
            .map(|index| ChannelInfo {
                index,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: format!("Port {}", index + 1),
                default_led_count: 12.min(model.max_leds()),
                max_led_count: model.max_leds(),
                resizable: true,
                requires_user_mapping: true,
            })
            .collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("thermaltake-{pid:04x}"),
                vendor: "Thermaltake".into(),
                model: info
                    .product_string()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(model.label())
                    .into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            model,
            shared,
            stop,
        })
    }
}

fn keepalive(shared: &Mutex<Shared>, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(500));
        let Ok(mut s) = shared.lock() else { return };
        if s.sent_at.elapsed() < QUAD_KEEPALIVE {
            continue;
        }
        for report in s.last.iter().flatten() {
            let _ = s.handle.write(report);
        }
        s.sent_at = Instant::now();
    }
}

impl RgbDevice for ThermaltakeRiing {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::CaseFans)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index >= PORTS {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let reports = port_reports(self.model, channel_index, leds);
        let mut s = self.shared.lock().map_err(io)?;
        for report in &reports {
            s.handle.write(report).map_err(io)?;
            if self.model == Model::Riing {
                // The original Riing acknowledges each port update.
                let _ = s.handle.read_timeout(&mut [0u8; 65], 20);
            }
        }
        s.last[channel_index] = reports;
        s.sent_at = Instant::now();
        Ok(())
    }
}

impl Drop for ThermaltakeRiing {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RED: Color = Color { r: 255, g: 0, b: 0 };

    #[test]
    fn riing_report_is_grb_per_led() {
        let r = port_reports(Model::Riing, 1, &[RED; 3]);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].len(), 65);
        assert_eq!(&r[0][..11], &[0, 0x32, 0x52, 2, 0x18, 0, 255, 0, 0, 255, 0]);
    }

    #[test]
    fn quad_report_is_193_bytes_direct() {
        let r = port_reports(Model::Quad, 0, &[RED; 60]);
        assert_eq!(r[0].len(), 193);
        assert_eq!(&r[0][..5], &[0, 0x32, 0x52, 1, 0x24]);
        assert_eq!(r[0][5 + 59 * 3 + 1], 255);
    }

    #[test]
    fn trio_sends_two_to_four_numbered_chunks() {
        let r = port_reports(Model::Trio, 4, &[RED; 5]);
        assert_eq!(r.len(), 2);
        assert_eq!(&r[0][..9], &[0, 0x32, 0x52, 5, 0x24, 0x03, 1, 0, 0]);
        assert_eq!(r[1][6], 2);
        assert!(r[1][8..].iter().all(|&b| b == 0));
        assert_eq!(port_reports(Model::Trio, 0, &[RED; 76]).len(), 4);
        assert_eq!(port_reports(Model::Trio, 0, &[RED; 200]).len(), 4);
    }

    #[test]
    fn catalog_rows_map_to_models() {
        let rows = crate::generated_ids::HID
            .iter()
            .filter(|r| r.0 == i32::from(VID))
            .filter(|r| Model::from_detector(r.6).is_some())
            .count();
        assert_eq!(rows, 51);
    }
}
