//! Valkyrie VK99 and VK99 Pro.
//!
//! Reports follow OpenRGB `ValkyrieKeyboardController` (GPL-2.0-or-later).
//! Interface 3 is the Pro layout with 98 keys. Interface 2 is the VK99 layout
//! with 102 keys. A frame starts with feature report `04 20` and `08` at byte
//! 9, then a feature read. Colors go out in seven 65-byte feature reports.
//! Each key is its key code, then red, green, blue, starting at byte 1, and
//! each report holds 16 keys. The last report holds the remaining keys. The
//! frame ends with an empty feature report, then `04 02`, then a feature
//! read. Each transfer is followed by 1 ms, and the frame ends with 33 ms.
//! Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectValkyrieKeyboardControllers";

const PAUSE: Duration = Duration::from_millis(1);
const FRAME_PAUSE: Duration = Duration::from_millis(33);
const PRO_LEDS: usize = 98;
const NORMAL_LEDS: usize = 102;
const WIDTH: usize = 22;
const HEIGHT: usize = 6;

const KEYS_PRO: [u8; PRO_LEDS] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x77, 0x13, 0x14,
    0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x67, 0x74, 0x20, 0x21, 0x22,
    0x7A, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x43, 0x76,
    0x32, 0x33, 0x34, 0x7B, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42,
    0x55, 0x79, 0x44, 0x45, 0x46, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53,
    0x54, 0x65, 0x56, 0x57, 0x58, 0x6A, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60, 0x62, 0x63, 0x64, 0x66,
    0x68, 0x69,
];

const KEYS_NORMAL: [u8; NORMAL_LEDS] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x77, 0x70, 0x73,
    0x75, 0x78, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x67,
    0x74, 0x20, 0x21, 0x22, 0x7A, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F,
    0x30, 0x31, 0x43, 0x76, 0x32, 0x33, 0x34, 0x7B, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E,
    0x3F, 0x40, 0x41, 0x42, 0x55, 0x79, 0x44, 0x45, 0x46, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F,
    0x50, 0x51, 0x52, 0x53, 0x54, 0x65, 0x56, 0x57, 0x58, 0x6A, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60,
    0x62, 0x63, 0x64, 0x66, 0x68, 0x69,
];

const MATRIX_PRO: [Option<u8>; WIDTH * HEIGHT] = [
    Some(0),
    None,
    Some(1),
    Some(2),
    Some(3),
    Some(4),
    None,
    Some(5),
    Some(6),
    Some(7),
    Some(8),
    None,
    Some(9),
    Some(10),
    Some(11),
    Some(12),
    None,
    Some(13),
    None,
    None,
    None,
    None,
    Some(14),
    Some(15),
    Some(16),
    Some(17),
    Some(18),
    Some(19),
    Some(20),
    Some(21),
    Some(22),
    Some(23),
    Some(24),
    Some(25),
    Some(26),
    Some(27),
    None,
    None,
    None,
    Some(28),
    Some(29),
    Some(30),
    Some(31),
    Some(32),
    Some(33),
    None,
    Some(34),
    Some(35),
    Some(36),
    Some(37),
    Some(38),
    Some(39),
    Some(40),
    Some(41),
    Some(42),
    Some(43),
    Some(44),
    Some(45),
    Some(46),
    None,
    None,
    Some(47),
    Some(48),
    Some(49),
    Some(50),
    Some(51),
    Some(52),
    None,
    None,
    Some(53),
    Some(54),
    Some(55),
    Some(56),
    Some(57),
    Some(58),
    Some(59),
    Some(60),
    Some(61),
    Some(62),
    None,
    Some(63),
    Some(64),
    None,
    Some(65),
    Some(66),
    Some(67),
    Some(68),
    None,
    Some(69),
    None,
    None,
    Some(70),
    Some(71),
    Some(72),
    Some(73),
    Some(74),
    Some(75),
    Some(76),
    Some(77),
    Some(78),
    Some(79),
    Some(80),
    None,
    None,
    Some(81),
    None,
    Some(82),
    Some(83),
    Some(84),
    Some(85),
    Some(86),
    Some(87),
    Some(88),
    None,
    None,
    None,
    None,
    Some(89),
    None,
    None,
    None,
    None,
    Some(90),
    Some(91),
    Some(92),
    Some(93),
    Some(94),
    Some(95),
    None,
    Some(96),
    Some(97),
    None,
];

const MATRIX_NORMAL: [Option<u8>; WIDTH * HEIGHT] = [
    Some(0),
    None,
    Some(1),
    Some(2),
    Some(3),
    Some(4),
    None,
    Some(5),
    Some(6),
    Some(7),
    Some(8),
    None,
    Some(9),
    Some(10),
    Some(11),
    Some(12),
    None,
    Some(13),
    Some(14),
    Some(15),
    Some(16),
    Some(17),
    Some(18),
    Some(19),
    Some(20),
    Some(21),
    Some(22),
    Some(23),
    Some(24),
    Some(25),
    Some(26),
    Some(27),
    Some(28),
    Some(29),
    Some(30),
    Some(31),
    None,
    None,
    None,
    Some(32),
    Some(33),
    Some(34),
    Some(35),
    Some(36),
    Some(37),
    None,
    Some(38),
    Some(39),
    Some(40),
    Some(41),
    Some(42),
    Some(43),
    Some(44),
    Some(45),
    Some(46),
    Some(47),
    Some(48),
    Some(49),
    Some(50),
    None,
    None,
    Some(51),
    Some(52),
    Some(53),
    Some(54),
    Some(55),
    Some(56),
    None,
    None,
    Some(57),
    Some(58),
    Some(59),
    Some(60),
    Some(61),
    Some(62),
    Some(63),
    Some(64),
    Some(65),
    Some(66),
    None,
    Some(67),
    Some(68),
    None,
    Some(69),
    Some(70),
    Some(71),
    Some(72),
    None,
    Some(73),
    None,
    None,
    Some(74),
    Some(75),
    Some(76),
    Some(77),
    Some(78),
    Some(79),
    Some(80),
    Some(81),
    Some(82),
    Some(83),
    Some(84),
    None,
    None,
    Some(85),
    None,
    Some(86),
    Some(87),
    Some(88),
    Some(89),
    Some(90),
    Some(91),
    Some(92),
    None,
    None,
    None,
    None,
    Some(93),
    None,
    None,
    None,
    None,
    Some(94),
    Some(95),
    Some(96),
    Some(97),
    Some(98),
    Some(99),
    None,
    Some(100),
    Some(101),
    None,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Valkyrie keyboard: {err}"))
}

type Layout = (usize, &'static [u8], &'static [Option<u8>]);

fn layout(interface: i32) -> Option<Layout> {
    match interface {
        3 => Some((PRO_LEDS, &KEYS_PRO, &MATRIX_PRO)),
        2 => Some((NORMAL_LEDS, &KEYS_NORMAL, &MATRIX_NORMAL)),
        _ => None,
    }
}

fn model_name(interface: i32) -> Option<&'static str> {
    match interface {
        2 => Some("Valkyrie VK99"),
        3 => Some("Valkyrie VK99 Pro"),
        _ => None,
    }
}

fn init_report() -> [u8; 65] {
    let mut report = [0u8; 65];
    report[1] = 0x04;
    report[2] = 0x20;
    report[9] = 0x08;
    report
}

fn terminate_report() -> [u8; 65] {
    let mut report = [0u8; 65];
    report[1] = 0x04;
    report[2] = 0x02;
    report
}

fn color_reports(keys: &[u8], colors: &[Color]) -> Vec<[u8; 65]> {
    let mut packed = Vec::with_capacity(keys.len() * 4);
    for (key, color) in keys.iter().zip(colors) {
        packed.extend_from_slice(&[*key, color.r, color.g, color.b]);
    }
    let mut reports = Vec::new();
    for packet in 0..=6 {
        let count = if packet == 6 { keys.len() - 16 * 6 } else { 16 };
        let mut report = [0u8; 65];
        let start = packet * 64;
        report[1..1 + count * 4].copy_from_slice(&packed[start..start + count * 4]);
        reports.push(report);
    }
    reports
}

fn positions(matrix: &[Option<u8>], leds: usize) -> Vec<Point2D> {
    let mut out = vec![Point2D { x: 0.0, y: 0.0 }; leds];
    for (cell, slot) in matrix.iter().enumerate() {
        let Some(led) = slot else {
            continue;
        };
        out[usize::from(*led)] = Point2D {
            x: (cell % WIDTH) as f32 / (WIDTH - 1) as f32,
            y: (cell / WIDTH) as f32 / (HEIGHT - 1) as f32,
        };
    }
    out
}

fn send(device: &HidDevice, report: &[u8; 65]) -> Result<(), DeviceError> {
    device.send_feature_report(report).map_err(io)?;
    thread::sleep(PAUSE);
    Ok(())
}

fn read_back(device: &HidDevice) -> Result<(), DeviceError> {
    let mut reply = [0u8; 65];
    device.get_feature_report(&mut reply).map_err(io)?;
    thread::sleep(PAUSE);
    Ok(())
}

pub struct ValkyrieKeyboard {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    keys: &'static [u8],
    positions: Vec<Point2D>,
}

impl ValkyrieKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let interface = info.interface_number();
        let (leds, keys, matrix) = layout(interface).ok_or_else(|| io("unexpected interface"))?;
        let model = model_name(interface).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("valkyrie-{interface}"),
                vendor: "Valkyrie".into(),
                model: model.into(),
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
            keys,
            positions: positions(matrix, leds),
        })
    }
}

impl RgbDevice for ValkyrieKeyboard {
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
        if colors.len() != self.keys.len() {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        send(&device, &init_report())?;
        read_back(&device)?;
        for report in color_reports(self.keys, colors) {
            send(&device, &report)?;
        }
        send(&device, &[0u8; 65])?;
        send(&device, &terminate_report())?;
        read_back(&device)?;
        thread::sleep(FRAME_PAUSE);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_packets_follow_the_key_codes() {
        let mut colors = vec![Color::BLACK; PRO_LEDS];
        colors[0] = Color::new(1, 2, 3);
        colors[97] = Color::new(4, 5, 6);
        let reports = color_reports(&KEYS_PRO, &colors);
        assert_eq!(reports.len(), 7);
        assert_eq!(&reports[0][..5], &[0, 0x01, 1, 2, 3]);
        assert_eq!(&reports[6][1..9], &[0x68, 0, 0, 0, 0x69, 4, 5, 6]);
        assert!(reports[6][9..].iter().all(|byte| *byte == 0));

        let normal = color_reports(&KEYS_NORMAL, &vec![Color::BLACK; NORMAL_LEDS]);
        assert_eq!(normal[0][1], 0x01);
        assert_eq!(normal[6][1], KEYS_NORMAL[96]);
        assert_eq!(normal[6][21], KEYS_NORMAL[101]);
        assert_eq!(init_report()[1], 0x04);
        assert_eq!(init_report()[2], 0x20);
        assert_eq!(init_report()[9], 0x08);
        assert_eq!(&terminate_report()[1..3], &[0x04, 0x02]);
    }

    #[test]
    fn every_catalog_row_maps_and_positions_cover_each_led() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in &found {
            assert_eq!(row.0, 0x05AC);
            assert_eq!(row.1, 0x024F);
            assert_eq!((row.4, row.5), (0xFF13, 1));
            assert_eq!(model_name(row.2), Some(row.7));
            let (leds, keys, matrix) = layout(row.2).unwrap();
            assert_eq!(keys.len(), leds);
            assert_eq!(matrix.iter().filter(|cell| cell.is_some()).count(), leds);
            assert_eq!(positions(matrix, leds).len(), leds);
        }
    }
}
