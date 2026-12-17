//! Cherry MX Board, G80 and MV Board keyboards (VID 046A, interface 1).
//!
//! Protocol facts follow OpenRGB's CherryKeyboardController (GPL-2.0-or-later). Output report
//! 0x04, 64 bytes: `[0x04, sum_lo, sum_hi, cmd, len, off_lo, off_hi, flag, data...]`. The sum
//! covers bytes 3..64 added as signed bytes, as the reference implementation does. Per-key
//! colors are RGB for a 6 x 21 column-major matrix (126 cells), written as 54-byte slices of
//! command 0x0B between begin (0x01) and end (0x02). Custom mode is 0x08.
//!
//! The keyboard saves custom colors on board, so it starts in Static Only.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCherryKeyboards";
const REPORT_ID: u8 = 0x04;
const CMD_BEGIN: u8 = 0x01;
const CMD_END: u8 = 0x02;
const CMD_SET_PARAMETER: u8 = 0x06;
const CMD_WRITE_COLORS: u8 = 0x0b;
const MODE_CUSTOM: u8 = 0x08;
const BRIGHTNESS_HIGHEST: u8 = 0x04;
const SPEED_NORMAL: u8 = 0x02;
const ROWS: usize = 6;
const COLS: usize = 21;
const CELLS: usize = ROWS * COLS;
const MAX_SLICE: usize = 0x36;

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cherry: {e}"))
}

fn with_checksum(mut r: [u8; 64]) -> [u8; 64] {
    let sum = r[3..]
        .iter()
        .fold(0u16, |acc, &b| acc.wrapping_add_signed(i16::from(b as i8)));
    r[1..3].copy_from_slice(&sum.to_le_bytes());
    r
}

pub fn control(cmd: u8) -> [u8; 64] {
    let mut r = [0u8; 64];
    r[..4].copy_from_slice(&[REPORT_ID, cmd, 0x00, cmd]);
    r
}

pub fn parameter(param: u8, data: &[u8]) -> [u8; 64] {
    let mut r = [0u8; 64];
    r[0] = REPORT_ID;
    r[3..6].copy_from_slice(&[CMD_SET_PARAMETER, data.len() as u8, param]);
    r[7] = 0x55;
    r[8..8 + data.len()].copy_from_slice(data);
    with_checksum(r)
}

pub fn color_reports(leds: &[Color]) -> Vec<[u8; 64]> {
    let mut data = vec![0u8; CELLS * 3];
    for (i, c) in leds.iter().take(CELLS).enumerate() {
        data[i * 3..i * 3 + 3].copy_from_slice(&[c.r, c.g, c.b]);
    }
    data.chunks(MAX_SLICE)
        .enumerate()
        .map(|(i, slice)| {
            let mut r = [0u8; 64];
            let [lo, hi] = ((i * MAX_SLICE) as u16).to_le_bytes();
            r[0] = REPORT_ID;
            r[3..7].copy_from_slice(&[CMD_WRITE_COLORS, slice.len() as u8, lo, hi]);
            r[8..8 + slice.len()].copy_from_slice(slice);
            with_checksum(r)
        })
        .collect()
}

pub struct CherryKeyboard {
    descriptor: DeviceDescriptor,
    handle: Mutex<HidDevice>,
    positions: Vec<Point2D>,
    last: Option<Vec<Color>>,
}

fn exchange(h: &HidDevice, report: &[u8; 64]) -> Result<(), DeviceError> {
    h.write(report).map_err(io)?;
    let _ = h.read_timeout(&mut [0u8; 64], 100);
    Ok(())
}

impl CherryKeyboard {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let handle = info.open_device(api).map_err(io)?;
        // Custom mode, full brightness, normal speed, no random colors.
        exchange(
            &handle,
            &parameter(
                0,
                &[
                    0,
                    MODE_CUSTOM,
                    BRIGHTNESS_HIGHEST,
                    SPEED_NORMAL,
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
            ),
        )?;
        let pid = info.product_id();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("cherry-{pid:04x}"),
                vendor: "Cherry".into(),
                model: name.trim_start_matches("Cherry Keyboard ").into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Per-Key Matrix".into(),
                    default_led_count: CELLS,
                    max_led_count: CELLS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            handle: Mutex::new(handle),
            positions: (0..CELLS)
                .map(|i| Point2D {
                    x: (i / ROWS) as f32,
                    y: (i % ROWS) as f32,
                })
                .collect(),
            last: None,
        })
    }
}

impl RgbDevice for CherryKeyboard {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }
    fn reported_led_count(&self, _info: &ChannelInfo) -> Option<usize> {
        Some(CELLS)
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        if self.last.as_deref() == Some(leds) {
            return Ok(());
        }
        let h = self.handle.get_mut().map_err(io)?;
        // Begin/end framing like Cherry's utility, so every slice is accepted.
        exchange(h, &control(CMD_BEGIN))?;
        for report in color_reports(leds) {
            exchange(h, &report)?;
        }
        exchange(h, &control(CMD_END))?;
        self.last = Some(leds.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_adds_signed_bytes() {
        let mut r = [0u8; 64];
        r[3] = 0x0b;
        r[8] = 0xff; // -1
        let r = with_checksum(r);
        assert_eq!(u16::from_le_bytes([r[1], r[2]]), 0x0b - 1);
    }

    #[test]
    fn colors_cover_126_cells_in_54_byte_slices() {
        let red = Color { r: 255, g: 0, b: 0 };
        let reports = color_reports(&[red; CELLS]);
        assert_eq!(reports.len(), 7);
        assert_eq!(&reports[1][3..7], &[0x0b, 54, 54, 0]);
        assert_eq!(&reports[0][8..11], &[255, 0, 0]);
        assert_eq!(reports[6][4], (CELLS * 3 - 6 * 54) as u8);
        assert_eq!(&control(CMD_BEGIN)[..4], &[4, 1, 0, 1]);
        assert_eq!(&parameter(0, &[0, 8])[3..10], &[6, 2, 0, 0, 0x55, 0, 8]);
    }
}
