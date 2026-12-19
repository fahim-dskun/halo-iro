//! LightSalt keyboard and keypad.
//!
//! Reports follow OpenRGB `LightSaltController` (GPL-2.0-or-later).
//! Packets are 33-byte writes with a leading zero. The device is opened
//! only when the manufacturer and product strings both contain
//! `Light&Salt`. The model query is `FE F5 06` and the class query is
//! `FE FF`. Class `Light&Salt_keyboard1` is the keyboard and
//! `Light&Salt_KEY_PAD` is the keypad. Custom colors are written one row
//! at a time: set id `03` plus the set index, then row start
//! `01 + row * columns`, then RGB triples. The keyboard has 4 sets of
//! 9 by 10, and the keypad has 1 set of 5 by 10. Some keyboard keys
//! brighten selected sets with the OpenRGB deflection. Apply is
//! `FE 01` plus the set ids. The save command is not sent. The color
//! filter is `FE 04` and starts white. OpenRGB LED updates do not change
//! mode, so the port sets brightness `80` and custom mode before the
//! first color write. This device shares USB id `0483:5750` with the EK
//! Loop Connect on another interface.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectLightSaltControllers";

const WRITE_LEN: usize = 33;
const READ_LEN: usize = 32;
const NA: u32 = 0xFFFF_FFFF;
const BRIGHTNESS_DEFAULT: u8 = 0x80;

const KEYBOARD_INDICES: [usize; 83] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27,
    28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51,
    52, 53, 54, 55, 56, 57, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 73, 75, 76, 77, 78, 79,
    80, 81, 82, 83, 84, 85, 87, 88, 89,
];

const KEYBOARD_DEFLECTIONS: [u8; 83] = [
    0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0xA, 0xA, 0xA, 0xA, 0xA, 0xA,
    0xA, 0xA, 0xA, 0xA, 0xA, 0xA, 0xA, 0x0, 0x0, 0x0, 0x6, 0x6, 0x6, 0x6, 0x6, 0x6, 0x6, 0x6, 0x6,
    0x6, 0xA, 0xA, 0xA, 0x0, 0x0, 0x6, 0x6, 0x6, 0x6, 0x6, 0x6, 0x6, 0x6, 0x6, 0xA, 0xA, 0x0, 0x0,
    0x6, 0x6, 0x6, 0x6, 0x6, 0x6, 0x6, 0xA, 0xA, 0xA, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
    0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
];

const KEYBOARD_MAP: [[u32; 15]; 6] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, NA, NA],
    [13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27],
    [28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42],
    [43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, NA, NA],
    [56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, NA, 68, NA],
    [69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, NA, 80, 81, 82],
];

const KEYPAD_INDICES: [usize; 18] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 18];

const KEYPAD_MAP: [[u32; 4]; 5] = [
    [0, 1, 2, 3],
    [4, 5, 6, 7],
    [8, 9, 10, 11],
    [12, 13, 14, NA],
    [15, NA, 16, 17],
];

#[derive(Clone, Copy)]
struct Layout {
    sets: usize,
    rows: usize,
    columns: usize,
    indices: &'static [usize],
    deflections: &'static [u8],
    label: &'static str,
}

const KEYBOARD: Layout = Layout {
    sets: 4,
    rows: 9,
    columns: 10,
    indices: &KEYBOARD_INDICES,
    deflections: &KEYBOARD_DEFLECTIONS,
    label: "Keyboard",
};

const KEYPAD: Layout = Layout {
    sets: 1,
    rows: 5,
    columns: 10,
    indices: &KEYPAD_INDICES,
    deflections: &[0; 18],
    label: "Keypad",
};

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("LightSalt: {err}"))
}

fn deflect(color: Color, enabled: bool) -> Color {
    if !enabled {
        return color;
    }
    let lift = |channel: u8| channel + (((255 - channel) as u16 * 50) / 100) as u8;
    Color::new(lift(color.r), lift(color.g), lift(color.b))
}

fn command(bytes: &[u8]) -> [u8; WRITE_LEN] {
    let mut packet = [0u8; WRITE_LEN];
    packet[1..1 + bytes.len()].copy_from_slice(bytes);
    packet
}

fn row_packet(set: usize, row: usize, columns: usize, colors: &[Color]) -> [u8; WRITE_LEN] {
    let mut packet = [0u8; WRITE_LEN];
    packet[1] = 0x03 + set as u8;
    packet[2] = 0x01 + (row * columns) as u8;
    for (column, color) in colors.iter().enumerate() {
        let offset = 3 + column * 3;
        packet[offset] = color.r;
        packet[offset + 1] = color.g;
        packet[offset + 2] = color.b;
    }
    packet
}

fn apply_packet(sets: usize) -> [u8; WRITE_LEN] {
    let mut bytes = vec![0xFE, 0x01];
    for set in 0..sets {
        bytes.push(0x03 + set as u8);
    }
    command(&bytes)
}

fn filter_packet(color: Color) -> [u8; WRITE_LEN] {
    command(&[0xFE, 0x04, color.r, color.g, color.b])
}

fn brightness_packet(brightness: u8) -> [u8; WRITE_LEN] {
    command(&[0xFE, 0x05, brightness])
}

fn custom_mode_packet() -> [u8; WRITE_LEN] {
    command(&[0xFE, 0x03, 0x00, 0x00, 0x00])
}

fn grid(layout: Layout, colors: &[Color]) -> Vec<Color> {
    let mut cells = vec![Color::BLACK; layout.sets * layout.rows * layout.columns];
    for (led, color) in colors.iter().enumerate() {
        let index = layout.indices[led];
        let row = index / layout.columns;
        let column = index % layout.columns;
        for set in 0..layout.sets {
            let slot = ((set * layout.rows) + row) * layout.columns + column;
            cells[slot] = deflect(*color, layout.deflections[led] & (1 << set) != 0);
        }
    }
    cells
}

fn positions(map: &[&[u32]], leds: usize) -> Vec<Point2D> {
    let height = map.len().saturating_sub(1).max(1) as f32;
    let width = map[0].len().saturating_sub(1).max(1) as f32;
    let mut points = vec![Point2D { x: 0.0, y: 0.0 }; leds];
    for (y, row) in map.iter().enumerate() {
        for (x, led) in row.iter().enumerate() {
            if *led != NA {
                points[*led as usize] = Point2D {
                    x: x as f32 / width,
                    y: y as f32 / height,
                };
            }
        }
    }
    points
}

fn c_string(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn query(device: &HidDevice, request: &[u8]) -> Result<[u8; READ_LEN], DeviceError> {
    device.write(&command(request)).map_err(io)?;
    let mut reply = [0u8; READ_LEN];
    let read = device.read_timeout(&mut reply, 100).map_err(io)?;
    if read != READ_LEN {
        return Err(io("short identity reply"));
    }
    Ok(reply)
}

fn layout_for(class: &str) -> Option<Layout> {
    match class {
        "Light&Salt_keyboard1" => Some(KEYBOARD),
        "Light&Salt_KEY_PAD" => Some(KEYPAD),
        _ => None,
    }
}

pub struct LightSalt {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    layout: Layout,
    keys: Vec<Color>,
    filter: Color,
    positions: Vec<Point2D>,
    custom: bool,
}

impl LightSalt {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        let manufacturer = device
            .get_manufacturer_string()
            .map_err(io)?
            .unwrap_or_default();
        let product = device.get_product_string().map_err(io)?.unwrap_or_default();
        if !manufacturer.contains("Light&Salt") || !product.contains("Light&Salt") {
            return Err(io("not a LightSalt device"));
        }
        let class_reply = query(&device, &[0xFE, 0xFF])?;
        let class = c_string(&class_reply);
        let layout = layout_for(&class).ok_or_else(|| io("unknown LightSalt class"))?;
        let _ = query(&device, &[0xFE, 0xF5, 0x06]);
        let leds = layout.indices.len();
        let map: Vec<&[u32]> = if layout.sets == 4 {
            KEYBOARD_MAP.iter().map(|row| row.as_slice()).collect()
        } else {
            KEYPAD_MAP.iter().map(|row| row.as_slice()).collect()
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "lightsalt".into(),
                vendor: "LightSalt".into(),
                model: format!("LightSalt {}", layout.label),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![
                    ChannelInfo {
                        index: 0,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: layout.label.into(),
                        default_led_count: leds,
                        max_led_count: leds,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                    ChannelInfo {
                        index: 1,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: "Color Filter".into(),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                ],
            },
            device: Mutex::new(device),
            layout,
            keys: vec![Color::BLACK; leds],
            filter: Color::new(0xFF, 0xFF, 0xFF),
            positions: positions(&map, leds),
            custom: false,
        })
    }

    fn enter_custom(&mut self) -> Result<(), DeviceError> {
        if self.custom {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device
            .write(&brightness_packet(BRIGHTNESS_DEFAULT))
            .map_err(io)?;
        thread::sleep(Duration::from_millis(25));
        device.write(&custom_mode_packet()).map_err(io)?;
        self.custom = true;
        Ok(())
    }

    fn send_colors(&self) -> Result<(), DeviceError> {
        let cells = grid(self.layout, &self.keys);
        let device = self.device.lock().map_err(io)?;
        device.write(&filter_packet(self.filter)).map_err(io)?;
        for set in 0..self.layout.sets {
            for row in 0..self.layout.rows {
                let start = ((set * self.layout.rows) + row) * self.layout.columns;
                let colors = &cells[start..start + self.layout.columns];
                device
                    .write(&row_packet(set, row, self.layout.columns, colors))
                    .map_err(io)?;
            }
        }
        device.write(&apply_packet(self.layout.sets)).map_err(io)?;
        Ok(())
    }
}

impl RgbDevice for LightSalt {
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
        match index {
            0 => {
                if colors.len() != self.keys.len() {
                    return Err(io("unexpected LED count"));
                }
                self.keys.copy_from_slice(colors);
            }
            1 => {
                if colors.len() != 1 {
                    return Err(io("unexpected LED count"));
                }
                self.filter = colors[0];
            }
            _ => return Err(DeviceError::InvalidChannel(index)),
        }
        self.enter_custom()?;
        self.send_colors()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        let row = row_packet(
            0,
            0,
            10,
            &[
                Color::new(1, 2, 3),
                Color::BLACK,
                Color::BLACK,
                Color::BLACK,
                Color::BLACK,
                Color::BLACK,
                Color::BLACK,
                Color::BLACK,
                Color::BLACK,
                Color::BLACK,
            ],
        );
        assert_eq!(&row[..6], &[0x00, 0x03, 0x01, 1, 2, 3]);
        let apply = apply_packet(4);
        assert_eq!(&apply[..7], &[0x00, 0xFE, 0x01, 0x03, 0x04, 0x05, 0x06]);
        let keypad_apply = apply_packet(1);
        assert_eq!(&keypad_apply[..4], &[0x00, 0xFE, 0x01, 0x03]);
        let filter = filter_packet(Color::new(0xFF, 0xFF, 0xFF));
        assert_eq!(&filter[..6], &[0x00, 0xFE, 0x04, 0xFF, 0xFF, 0xFF]);
        assert_eq!(&brightness_packet(0x80)[..4], &[0x00, 0xFE, 0x05, 0x80]);
        assert_eq!(
            &custom_mode_packet()[..6],
            &[0x00, 0xFE, 0x03, 0x00, 0x00, 0x00]
        );
        assert_eq!(
            &command(&[0xFE, 0xF5, 0x06])[..4],
            &[0x00, 0xFE, 0xF5, 0x06]
        );
        assert_eq!(&command(&[0xFE, 0xFF])[..3], &[0x00, 0xFE, 0xFF]);
    }

    #[test]
    fn keyboard_deflection_and_layout_match_openrgb() {
        let mut keys = vec![Color::BLACK; 83];
        keys[13] = Color::new(100, 50, 0);
        let cells = grid(KEYBOARD, &keys);
        // Back tick is LED 13, firmware index 15, row 1 column 5, deflection 0xA.
        let row = 1;
        let column = 5;
        let plain = row * 10 + column;
        let lifted = (9 + row) * 10 + column;
        assert_eq!(cells[plain], Color::new(100, 50, 0));
        assert_eq!(cells[lifted], deflect(Color::new(100, 50, 0), true));
        assert_eq!(
            deflect(Color::new(100, 50, 0), true),
            Color::new(177, 152, 127)
        );
        assert_eq!(
            positions(
                &KEYBOARD_MAP
                    .iter()
                    .map(|row| row.as_slice())
                    .collect::<Vec<_>>(),
                83
            )
            .len(),
            83
        );
        assert_eq!(
            positions(
                &KEYPAD_MAP
                    .iter()
                    .map(|row| row.as_slice())
                    .collect::<Vec<_>>(),
                18
            )
            .len(),
            18
        );
        assert_eq!(KEYBOARD_INDICES.len(), KEYBOARD_DEFLECTIONS.len());
    }

    #[test]
    fn the_catalog_row_is_the_lightsalt() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (
                0x0483,
                0x5750,
                0x0001,
                0x0001,
                0x0000,
                "LightSalt Peripherals"
            )
        );
    }
}
