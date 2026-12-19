//! Clevo ITE 829x laptop keyboard.
//!
//! Reports follow OpenRGB `ClevoKeyboardController` (GPL-2.0-or-later).
//! Each command is a 6-byte feature report starting with `CC`. Direct
//! color first sends brightness `09` with brightness `0x0A` and speed `0`.
//! Then each matrix cell is command `01`, LED id, red, green, and blue.
//! The LED id is `((row & 7) << 5) | (col & 0x1F)`. The matrix is 6 rows
//! by 20 columns. The BIOS save command is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectClevoKeyboard829x";

const ROWS: usize = 6;
const COLS: usize = 20;
const LEDS: usize = ROWS * COLS;
const BRIGHTNESS: u8 = 0x0A;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Clevo ITE 829x: {err}"))
}

fn command(cmd: u8, d0: u8, d1: u8, d2: u8, d3: u8) -> [u8; 6] {
    [0xCC, cmd, d0, d1, d2, d3]
}

fn led_id(row: usize, col: usize) -> u8 {
    (((row as u8) & 0x07) << 5) | ((col as u8) & 0x1F)
}

fn positions() -> Vec<Point2D> {
    (0..LEDS)
        .map(|index| Point2D {
            x: (index % COLS) as f32 / (COLS - 1) as f32,
            y: (index / COLS) as f32 / (ROWS - 1) as f32,
        })
        .collect()
}

pub struct Clevo829x {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl Clevo829x {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "clevo-829x".into(),
                vendor: "CLEVO Computers".into(),
                model: "Clevo Keyboard (ITE 829x)".into(),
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

impl RgbDevice for Clevo829x {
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
        device
            .send_feature_report(&command(0x09, BRIGHTNESS, 0, 0, 0))
            .map_err(io)?;
        for row in 0..ROWS {
            for col in 0..COLS {
                let color = colors[row * COLS + col];
                device
                    .send_feature_report(&command(
                        0x01,
                        led_id(row, col),
                        color.r,
                        color.g,
                        color.b,
                    ))
                    .map_err(io)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_commands_match_openrgb() {
        assert_eq!(command(0x09, 0x0A, 0, 0, 0), [0xCC, 0x09, 0x0A, 0, 0, 0]);
        assert_eq!(led_id(0, 0), 0x00);
        assert_eq!(led_id(5, 19), 0xB3);
        assert_eq!(
            command(0x01, led_id(1, 2), 1, 2, 3),
            [0xCC, 0x01, 0x22, 1, 2, 3]
        );
        assert_eq!(positions().len(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_829x() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (0x048D, 0x8910, 0xFF89, 0x00CC, "Clevo Keyboard (ITE 829x)")
        );
    }
}
