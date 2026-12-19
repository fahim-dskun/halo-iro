//! OKS Optical Axis RGB keyboard.
//!
//! Reports follow OpenRGB `OKSKeyboardController` (GPL-2.0-or-later).
//! Every write is a 65-byte report with report id `04`. A packet starts
//! with `5C`, then length, command, and checksum. The checksum is `0x35`
//! plus the header, length, command, and the last data byte. Open sends
//! mode command `15` with brightness `0`, mode `0`, speed `2`, and
//! direction `1`. Direct color uses command `17` and 14 LEDs per packet.
//! Each LED is four bytes: matrix index, red, green, blue. The color
//! buffer is a 6 by 21 matrix. A serial number that starts with `B` is
//! the 87-key layout, and those colors are placed by row and column into
//! the same 21-column matrix. OpenRGB LED updates do not change the mode.
//! The port sends direct mode with brightness `2` before the first color
//! write so the keys light. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectOKSKeyboardControllers";

const MATRIX: usize = 6 * 21;
const OPTICAL: usize = 126;
const KB87: usize = 102;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("OKS keyboard: {err}"))
}

fn checksum(length: u8, cmd: u8, data: &[u8]) -> u8 {
    let mut sum = 0x35u8
        .wrapping_add(0x5C)
        .wrapping_add(length)
        .wrapping_add(cmd);
    if length > 0 {
        sum = sum.wrapping_add(data[usize::from(length) - 1]);
    }
    sum
}

fn packet(cmd: u8, data: &[u8]) -> [u8; 65] {
    let mut report = [0u8; 65];
    report[0] = 0x04;
    report[1] = 0x5C;
    report[2] = data.len() as u8;
    report[3] = cmd;
    report[5..5 + data.len()].copy_from_slice(data);
    report[4] = checksum(data.len() as u8, cmd, data);
    report
}

fn mode_packet(brightness: u8, mode: u8, speed: u8, direction: u8) -> [u8; 65] {
    let mut data = [0u8; 9];
    data[0] = brightness;
    data[4] = mode;
    data[5] = speed;
    data[6] = direction;
    data[7] = 0xFF;
    data[8] = 0xFF;
    packet(0x15, &data)
}

fn led_packet(start: usize, colors: &[Color; MATRIX]) -> [u8; 65] {
    let mut data = [0u8; 58];
    for slot in 0..14 {
        let index = start + slot;
        let color = colors[index];
        let offset = slot * 4;
        data[offset] = index as u8;
        data[offset + 1] = color.r;
        data[offset + 2] = color.g;
        data[offset + 3] = color.b;
    }
    data[56] = 0xFF;
    data[57] = 0xFF;
    packet(0x17, &data)
}

fn positions(width: usize, leds: usize) -> Vec<Point2D> {
    (0..leds)
        .map(|index| Point2D {
            x: (index % width) as f32 / (width - 1) as f32,
            y: (index / width) as f32 / 5.0,
        })
        .collect()
}

pub struct OksKeyboard {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
    width: usize,
    leds: usize,
    direct: bool,
}

impl OksKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        let serial = device
            .get_serial_number_string()
            .ok()
            .flatten()
            .or_else(|| info.serial_number().map(str::to_string))
            .unwrap_or_default();
        let kb87 = serial.starts_with('B');
        let (leds, width) = if kb87 { (KB87, 17) } else { (OPTICAL, 21) };
        device.write(&mode_packet(0, 0, 2, 1)).map_err(io)?;
        thread::sleep(Duration::from_millis(2));
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "oks-optical-axis-rgb".into(),
                vendor: "OKS".into(),
                model: "OKS Optical Axis RGB".into(),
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
            device: Mutex::new(device),
            positions: positions(width, leds),
            width,
            leds,
            direct: false,
        })
    }
}

impl RgbDevice for OksKeyboard {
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
        let mut matrix = [Color::BLACK; MATRIX];
        for (color_idx, color) in colors.iter().enumerate() {
            let row = color_idx / self.width;
            let col = color_idx % self.width;
            matrix[row * 21 + col] = *color;
        }
        let select = !self.direct;
        let device = self.device.lock().map_err(io)?;
        if select {
            device.write(&mode_packet(2, 0, 2, 1)).map_err(io)?;
            thread::sleep(Duration::from_millis(2));
        }
        for start in (0..MATRIX).step_by(14) {
            device.write(&led_packet(start, &matrix)).map_err(io)?;
        }
        thread::sleep(Duration::from_millis(5));
        drop(device);
        self.direct = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        assert_eq!(positions(21, OPTICAL).len(), OPTICAL);
        assert_eq!(positions(17, KB87).len(), KB87);
        let init = mode_packet(0, 0, 2, 1);
        assert_eq!(
            &init[..5],
            &[
                0x04,
                0x5C,
                9,
                0x15,
                checksum(9, 0x15, &[0, 0, 0, 0, 0, 2, 1, 0xFF, 0xFF])
            ]
        );
        assert_eq!(&init[5..14], &[0, 0, 0, 0, 0, 2, 1, 0xFF, 0xFF]);
        let mut colors = [Color::BLACK; MATRIX];
        colors[0] = Color::new(1, 2, 3);
        colors[14] = Color::new(4, 5, 6);
        let first = led_packet(0, &colors);
        assert_eq!(&first[..4], &[0x04, 0x5C, 58, 0x17]);
        assert_eq!(&first[5..9], &[0, 1, 2, 3]);
        assert_eq!(&first[61..63], &[0xFF, 0xFF]);
        let second = led_packet(14, &colors);
        assert_eq!(&second[5..9], &[14, 4, 5, 6]);
    }

    #[test]
    fn the_catalog_row_is_the_optical_axis() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1C4F);
        assert_eq!(found[0].1, 0xEE88);
        assert_eq!(found[0].2, 1);
    }
}
