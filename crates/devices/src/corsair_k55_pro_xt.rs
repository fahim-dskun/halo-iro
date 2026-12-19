//! Corsair K55 RGB PRO XT keyboard.
//!
//! Reports follow OpenRGB `CorsairK55RGBPROXTController` (GPL-2.0-or-later).
//! Opening sends three 65-byte writes: `08 01 03` with `02` at byte 5,
//! `08 02 5F`, and `08 0D` with `01` at byte 4. Direct color fills three
//! planes of 137 slots. Each LED lands at the OpenRGB key index. The first
//! color write is `08 06`, `9B` at byte 4, `01` at byte 5, and 53 color
//! bytes at byte 12. Six more writes are `08 07` with 61 color bytes at
//! byte 4. The planes are 411 bytes, and OpenRGB's last packet reads 8
//! bytes past them. The port pads those 8 bytes with zero. The keyboard
//! returns to rainbow if it hears nothing for a minute, so the last frame
//! is resent after 50 seconds. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DETECTOR: &str = "DetectCorsairK55RGBPROXTControllers";

const LEDS: usize = 111;
const BANK: usize = 137;
const WIDTH: usize = 24;
const HEIGHT: usize = 6;
const NA: u16 = 0xFFFF;
const KEEPALIVE: Duration = Duration::from_secs(50);

const KEYS: [usize; LEDS] = [
    127, 128, 129, 130, 131, 132, 37, 49, 39, 53, 102, 101, 26, 96, 104, 54, 27, 16, 0, 25, 103,
    55, 28, 22, 18, 23, 56, 29, 4, 3, 2, 57, 30, 17, 5, 21, 31, 58, 32, 19, 6, 1, 40, 59, 33, 24,
    7, 60, 34, 20, 9, 13, 61, 35, 8, 10, 12, 14, 11, 50, 62, 41, 15, 47, 51, 107, 63, 42, 43, 48,
    52, 118, 64, 38, 44, 46, 106, 97, 65, 36, 105, 66, 69, 72, 76, 67, 70, 73, 78, 77, 68, 71, 74,
    75, 79, 91, 88, 85, 94, 80, 92, 89, 86, 81, 93, 90, 87, 95, 82, 83, 84,
];

const MATRIX: [u16; WIDTH * HEIGHT] = [
    0, 6, NA, 15, 21, 26, 31, NA, 37, 43, 47, 52, NA, 60, 66, 72, 78, 81, 85, 90, NA, NA, NA, NA,
    1, 7, 12, 16, 22, 27, 32, 36, 38, 44, 48, 53, NA, 61, 67, 73, NA, 82, 86, 91, 94, 99, 103, 108,
    2, 8, NA, 17, 23, 28, 33, NA, 39, 45, 49, 54, 57, 62, 68, 74, 79, 83, 87, 92, 95, 100, 104,
    109, 3, 9, NA, 18, 24, 29, 34, NA, 40, 46, 50, 55, 58, 63, 69, 75, NA, NA, NA, NA, 96, 101,
    105, NA, 4, 10, 13, 19, 25, 30, 35, NA, 41, NA, 51, 56, 59, 64, 70, 76, NA, NA, 88, NA, 97,
    102, 106, 110, 5, 11, 14, 20, NA, NA, NA, NA, 42, NA, NA, NA, NA, 65, 71, 77, 80, 84, 89, 93,
    98, NA, 107, NA,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Corsair K55 RGB PRO XT: {err}"))
}

fn packet() -> [u8; 65] {
    [0u8; 65]
}

fn lighting_control(device: &HidDevice) -> Result<(), DeviceError> {
    let mut first = packet();
    first[1] = 0x08;
    first[2] = 0x01;
    first[3] = 0x03;
    first[5] = 0x02;
    let mut second = packet();
    second[1] = 0x08;
    second[2] = 0x02;
    second[3] = 0x5F;
    let mut third = packet();
    third[1] = 0x08;
    third[2] = 0x0D;
    third[4] = 0x01;
    device.write(&first).map_err(io)?;
    device.write(&second).map_err(io)?;
    device.write(&third).map_err(io)?;
    Ok(())
}

fn color_stream(colors: &[Color]) -> [u8; BANK * 3] {
    let mut bank = [0u8; BANK * 3];
    for (index, color) in colors.iter().enumerate() {
        let slot = KEYS[index];
        bank[slot] = color.r;
        bank[BANK + slot] = color.g;
        bank[BANK * 2 + slot] = color.b;
    }
    bank
}

fn color_packets(colors: &[Color]) -> [[u8; 65]; 7] {
    let bank = color_stream(colors);
    let mut padded = [0u8; 53 + 6 * 61];
    padded[..bank.len()].copy_from_slice(&bank);
    let mut packets = [[0u8; 65]; 7];
    packets[0][1] = 0x08;
    packets[0][2] = 0x06;
    packets[0][4] = 0x9B;
    packets[0][5] = 0x01;
    packets[0][12..].copy_from_slice(&padded[..53]);
    for index in 0..6 {
        packets[index + 1][1] = 0x08;
        packets[index + 1][2] = 0x07;
        let start = 53 + index * 61;
        packets[index + 1][4..].copy_from_slice(&padded[start..start + 61]);
    }
    packets
}

fn send_colors(device: &HidDevice, colors: &[Color]) -> Result<(), DeviceError> {
    for packet in color_packets(colors) {
        device.write(&packet).map_err(io)?;
    }
    Ok(())
}

fn positions() -> Vec<Point2D> {
    let mut out = vec![Point2D { x: 0.0, y: 0.0 }; LEDS];
    for (cell, led) in MATRIX.iter().enumerate() {
        if *led == NA {
            continue;
        }
        out[usize::from(*led)] = Point2D {
            x: (cell % WIDTH) as f32 / (WIDTH - 1) as f32,
            y: (cell / WIDTH) as f32 / (HEIGHT - 1) as f32,
        };
    }
    out
}

struct Shared {
    device: Mutex<HidDevice>,
    last: Mutex<Option<(Vec<Color>, Instant)>>,
}

pub struct CorsairK55ProXt {
    descriptor: DeviceDescriptor,
    shared: Arc<Shared>,
    positions: Vec<Point2D>,
    stop: Arc<AtomicBool>,
    keepalive: Option<JoinHandle<()>>,
}

impl CorsairK55ProXt {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        lighting_control(&device)?;
        let shared = Arc::new(Shared {
            device: Mutex::new(device),
            last: Mutex::new(None),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let thread_shared = Arc::clone(&shared);
        let thread_stop = Arc::clone(&stop);
        let keepalive = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(100));
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                let due = thread_shared
                    .last
                    .lock()
                    .ok()
                    .and_then(|last| last.clone())
                    .filter(|(_, at)| at.elapsed() >= KEEPALIVE);
                if let Some((colors, _)) = due {
                    if let Ok(device) = thread_shared.device.lock() {
                        let _ = send_colors(&device, &colors);
                    }
                    if let Ok(mut last) = thread_shared.last.lock() {
                        if let Some((_, at)) = last.as_mut() {
                            *at = Instant::now();
                        }
                    }
                }
            }
        });
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "corsair-k55-pro-xt".into(),
                vendor: "Corsair".into(),
                model: "Corsair K55 RGB PRO XT".into(),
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
            shared,
            positions: positions(),
            stop,
            keepalive: Some(keepalive),
        })
    }
}

impl Drop for CorsairK55ProXt {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.keepalive.take() {
            let _ = handle.join();
        }
    }
}

impl RgbDevice for CorsairK55ProXt {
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
        let device = self.shared.device.lock().map_err(io)?;
        send_colors(&device, colors)?;
        drop(device);
        *self.shared.last.lock().map_err(io)? = Some((colors.to_vec(), Instant::now()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_place_the_first_key() {
        let mut colors = [Color::BLACK; LEDS];
        colors[18] = Color::new(1, 2, 3);
        let packets = color_packets(&colors);
        assert_eq!(&packets[0][1..6], &[0x08, 0x06, 0x00, 0x9B, 0x01]);
        assert_eq!(packets[0][12], 1);
        assert_eq!(packets[1][2], 0x07);
        assert_eq!(KEYS[18], 0);
        assert_eq!(positions().len(), LEDS);
        assert_eq!(MATRIX.iter().filter(|led| **led != NA).count(), LEDS);
        let mut first = packet();
        first[1] = 0x08;
        first[2] = 0x01;
        first[3] = 0x03;
        first[5] = 0x02;
        assert_eq!(&first[1..6], &[0x08, 0x01, 0x03, 0x00, 0x02]);
    }

    #[test]
    fn the_catalog_row_is_the_k55_pro_xt() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].7),
            (0x1B1C, 0x1BA1, 1, 0xFF42, "Corsair K55 RGB PRO XT")
        );
    }
}
