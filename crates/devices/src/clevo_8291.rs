//! Clevo ITE 8291 laptop keyboard.
//!
//! Reports follow OpenRGB `ClevoKeyboardController` (GPL-2.0-or-later).
//! Direct mode is an 8-byte feature report `08 02 33 00 32`. Brightness
//! `0x32` is OpenRGB's direct default. Each of the six rows starts with
//! feature report `16 00` and the row number at byte 2, then a 65-byte
//! write. Bytes 0 and 1 stay zero. Blue, green, and red planes of 21
//! columns follow. The channel is that 6 by 21 matrix. OpenRGB maps keys
//! onto the same cells and leaves the unused cells black. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectClevoKeyboard8291";

const ROWS: usize = 6;
const COLS: usize = 21;
const LEDS: usize = ROWS * COLS;
const BRIGHTNESS: u8 = 0x32;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Clevo ITE 8291: {err}"))
}

fn direct_mode() -> [u8; 8] {
    [0x08, 0x02, 0x33, 0x00, BRIGHTNESS, 0, 0, 0]
}

fn row_select(row: u8) -> [u8; 8] {
    [0x16, 0x00, row, 0, 0, 0, 0, 0]
}

fn row_colors(colors: &[Color], row: usize) -> [u8; 65] {
    let mut report = [0u8; 65];
    for col in 0..COLS {
        let color = colors[row * COLS + col];
        report[2 + col] = color.b;
        report[2 + COLS + col] = color.g;
        report[2 + COLS * 2 + col] = color.r;
    }
    report
}

fn positions() -> Vec<Point2D> {
    (0..LEDS)
        .map(|index| Point2D {
            x: (index % COLS) as f32 / (COLS - 1) as f32,
            y: (index / COLS) as f32 / (ROWS - 1) as f32,
        })
        .collect()
}

pub struct Clevo8291 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl Clevo8291 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "clevo-8291".into(),
                vendor: "CLEVO Computers".into(),
                model: "Clevo Keyboard (ITE 8291)".into(),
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

impl RgbDevice for Clevo8291 {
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
        device.send_feature_report(&direct_mode()).map_err(io)?;
        for row in 0..ROWS {
            device
                .send_feature_report(&row_select(row as u8))
                .map_err(io)?;
            device.write(&row_colors(colors, row)).map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_rows_are_blue_green_red() {
        assert_eq!(direct_mode(), [0x08, 0x02, 0x33, 0x00, 0x32, 0, 0, 0]);
        assert_eq!(row_select(3), [0x16, 0x00, 0x03, 0, 0, 0, 0, 0]);
        let mut colors = [Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let row = row_colors(&colors, 0);
        assert_eq!(row[2], 3);
        assert_eq!(row[2 + COLS], 2);
        assert_eq!(row[2 + COLS * 2], 1);
        assert_eq!(positions().len(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_8291() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (0x048D, 0x600B, 0xFF03, 0x0001, "Clevo Keyboard (ITE 8291)")
        );
    }
}
