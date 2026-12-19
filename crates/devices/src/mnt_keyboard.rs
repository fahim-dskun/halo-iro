//! MNT Reform and Pocket Reform keyboards.
//!
//! Reports follow OpenRGB `MNTKeyboardController` (GPL-2.0-or-later). Each row
//! is one write: report ID 0, the prefix `xXRGB`, the row number, then blue,
//! green, red for every cell in that row. Reform has 6 rows of 14. Pocket
//! Reform has 6 rows of 12. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectMNTKeyboardControllers";

const ROWS: usize = 6;
const REFORM_PID: u16 = 0x6D02;
const POCKET_PID: u16 = 0x6D06;
const REFORM_COLS: usize = 14;
const POCKET_COLS: usize = 12;
const PREFIX: &[u8] = b"xXRGB";
const NA: u32 = 0xFFFF_FFFF;

const REFORM_MATRIX: [[u32; REFORM_COLS]; ROWS] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13],
    [14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27],
    [28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41],
    [42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, NA],
    [56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69],
    [70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, NA, NA, NA],
];

const POCKET_MATRIX: [[u32; POCKET_COLS]; ROWS] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    [12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23],
    [24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35],
    [36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47],
    [48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59],
    [NA, NA, NA, 63, 64, NA, NA, 69, 70, NA, NA, NA],
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("MNT keyboard: {err}"))
}

fn columns(pid: u16) -> Option<usize> {
    match pid {
        REFORM_PID => Some(REFORM_COLS),
        POCKET_PID => Some(POCKET_COLS),
        _ => None,
    }
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        REFORM_PID => Some("MNT Reform Keyboard"),
        POCKET_PID => Some("MNT Pocket Reform Keyboard"),
        _ => None,
    }
}

fn row_report(row: u8, colors: &[Color]) -> Vec<u8> {
    let mut report = Vec::with_capacity(1 + PREFIX.len() + 1 + colors.len() * 3);
    report.push(0);
    report.extend_from_slice(PREFIX);
    report.push(row);
    for color in colors {
        report.push(color.b);
        report.push(color.g);
        report.push(color.r);
    }
    report
}

fn row_reports(colors: &[Color], cols: usize) -> Vec<Vec<u8>> {
    (0..ROWS)
        .map(|row| {
            let start = row * cols;
            row_report(row as u8, &colors[start..start + cols])
        })
        .collect()
}

fn positions(pid: u16) -> Vec<Point2D> {
    let cols = columns(pid).unwrap_or(0);
    let count = ROWS * cols;
    let mut points = vec![Point2D { x: 0.0, y: 0.0 }; count];
    let place = |matrix: &[[u32; REFORM_COLS]], width: usize, points: &mut [Point2D]| {
        for (row, cells) in matrix.iter().enumerate() {
            for (col, led) in cells.iter().take(width).enumerate() {
                if *led != NA && (*led as usize) < points.len() {
                    points[*led as usize] = Point2D {
                        x: col as f32 / (width.saturating_sub(1).max(1) as f32),
                        y: row as f32 / (ROWS - 1) as f32,
                    };
                }
            }
        }
    };
    if pid == REFORM_PID {
        place(&REFORM_MATRIX, REFORM_COLS, &mut points);
    } else {
        let pocket: Vec<[u32; REFORM_COLS]> = POCKET_MATRIX
            .iter()
            .map(|row| {
                let mut wide = [NA; REFORM_COLS];
                wide[..POCKET_COLS].copy_from_slice(row);
                wide
            })
            .collect();
        place(&pocket, POCKET_COLS, &mut points);
    }
    points
}

pub struct MntKeyboard {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    cols: usize,
    positions: Vec<Point2D>,
}

impl MntKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let cols = columns(pid).ok_or_else(|| io("unknown product"))?;
        let model = model_name(pid).unwrap_or(name);
        let count = ROWS * cols;
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("mnt-keyboard-{pid:04x}"),
                vendor: "MNT Research".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: model.into(),
                    default_led_count: count,
                    max_led_count: count,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            cols,
            positions: positions(pid),
        })
    }
}

impl RgbDevice for MntKeyboard {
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
        if colors.len() != ROWS * self.cols {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        for report in row_reports(colors, self.cols) {
            device.write(&report).map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_reports_are_blue_green_red() {
        let mut colors = vec![Color::BLACK; ROWS * REFORM_COLS];
        colors[0] = Color::new(1, 2, 3);
        let reports = row_reports(&colors, REFORM_COLS);
        assert_eq!(reports.len(), 6);
        assert_eq!(&reports[0][..7], &[0x00, b'x', b'X', b'R', b'G', b'B', 0]);
        assert_eq!(&reports[0][7..10], &[3, 2, 1]);
        assert_eq!(reports[0].len(), 1 + 5 + 1 + REFORM_COLS * 3);
        assert_eq!(reports[5][6], 5);
        let pocket = row_reports(&vec![Color::BLACK; ROWS * POCKET_COLS], POCKET_COLS);
        assert_eq!(pocket[0].len(), 1 + 5 + 1 + POCKET_COLS * 3);
        assert_eq!(positions(REFORM_PID).len(), ROWS * REFORM_COLS);
        assert_eq!(positions(POCKET_PID).len(), ROWS * POCKET_COLS);
    }

    #[test]
    fn every_catalog_row_maps_and_positions_cover_each_led() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in found {
            let pid = row.1 as u16;
            assert_eq!(row.0, 0x1209);
            assert_eq!(row.2, 0);
            assert_eq!(row.4, 0x0001);
            assert_eq!(row.5, 0x0006);
            assert_eq!(model_name(pid), Some(row.7));
            assert_eq!(positions(pid).len(), ROWS * columns(pid).unwrap());
        }
    }
}
