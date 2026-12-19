//! Obinslab Anne Pro 2 keyboard.
//!
//! Reports follow OpenRGB `AnnePro2Controller` (GPL-2.0-or-later). Direct
//! color is a 210-byte frame of 70 RGB slots. The 61 keys skip nine slots:
//! one after keys 40, 41, 52, 53, and 60, and two after keys 55 and 56.
//! Unused slots are sent as zero. OpenRGB leaves them uninitialized. The
//! frame is split into five 64-byte writes, 50 ms apart. Each write starts
//! `00 7B 10 41`, then the packet tag, the payload length, `00 00 7D`,
//! `20 03 FF`, and `02`. The first four packets carry 51 color bytes. The
//! last carries 6. OpenRGB reads past the frame while filling those packets.
//! The port pads the unread tail with zero. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectAnnePro2Controllers";

const LEDS: usize = 61;
const SLOTS: usize = 70;
const WIDTH: usize = 14;
const HEIGHT: usize = 5;
const NA: u16 = 0xFFFF;
const MAX_MESSAGE: usize = 51;
const PACKETS: usize = 5;

const MATRIX: [u16; WIDTH * HEIGHT] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, NA, 41, NA, 42, 43, 44, 45, 46, 47,
    48, 49, 50, 51, 52, NA, 53, NA, 54, 55, NA, NA, 56, NA, NA, 57, 58, 59, 60, NA,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Anne Pro 2: {err}"))
}

fn frame(colors: &[Color]) -> [u8; SLOTS * 3] {
    let mut out = [0u8; SLOTS * 3];
    let mut slot = 0usize;
    for (index, color) in colors.iter().enumerate() {
        let at = slot * 3;
        out[at] = color.r;
        out[at + 1] = color.g;
        out[at + 2] = color.b;
        if matches!(index, 40 | 41 | 52 | 53 | 60) {
            slot += 1;
        } else if matches!(index, 55 | 56) {
            slot += 2;
        }
        slot += 1;
    }
    out
}

fn packets(colors: &[Color]) -> [[u8; 64]; PACKETS] {
    let frame = frame(colors);
    let mut padded = [0u8; PACKETS * MAX_MESSAGE];
    padded[..frame.len()].copy_from_slice(&frame);
    let mut out = [[0u8; 64]; PACKETS];
    for (index, packet) in out.iter_mut().enumerate() {
        packet[0] = 0;
        packet[1] = 123;
        packet[2] = 16;
        packet[3] = 65;
        packet[4] = ((PACKETS as u8) << 4) + index as u8;
        packet[5] = if index + 1 == PACKETS { 10 } else { 55 };
        packet[8] = 125;
        packet[9] = 32;
        packet[10] = 3;
        packet[11] = 255;
        packet[12] = 2;
        let start = index * MAX_MESSAGE;
        packet[13..].copy_from_slice(&padded[start..start + MAX_MESSAGE]);
    }
    out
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

pub struct AnnePro2 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl AnnePro2 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("anne-pro-2-{:04x}", info.product_id()),
                vendor: "Obinslab".into(),
                model: "Anne Pro 2".into(),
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
        })
    }
}

impl RgbDevice for AnnePro2 {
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
        for packet in packets(colors) {
            device.write(&packet).map_err(io)?;
            thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_frame_skips_the_openrgb_slots() {
        let colors = [Color::new(1, 2, 3); LEDS];
        let built = frame(&colors);
        assert_eq!(&built[40 * 3..40 * 3 + 3], &[1, 2, 3]);
        assert_eq!(&built[41 * 3..41 * 3 + 3], &[0, 0, 0]);
        assert_eq!(&built[42 * 3..42 * 3 + 3], &[1, 2, 3]);
        assert_eq!(&built[69 * 3..], &[0, 0, 0]);
        let sent = packets(&colors);
        assert_eq!(
            &sent[0][..13],
            &[0, 123, 16, 65, 0x50, 55, 0, 0, 125, 32, 3, 255, 2]
        );
        assert_eq!(sent[4][4], 0x54);
        assert_eq!(sent[4][5], 10);
        assert_eq!(&sent[0][13..16], &[1, 2, 3]);
        assert_eq!(positions().len(), LEDS);
        assert_eq!(MATRIX.iter().filter(|led| **led != NA).count(), LEDS);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 5);
        assert!(found.iter().all(|row| row.2 == 1 && row.7 == "Anne Pro 2"));
    }
}
