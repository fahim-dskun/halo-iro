//! Skyloong GK68HE Pro keyboard.
//!
//! Reports follow OpenRGB `RoyuanKeyboardController` with the GK68HE Pro
//! profile and `RGBController_SkyloongGK68HEPro` (GPL-2.0-or-later). Open
//! reads the LED parameters with command `0x87` and refuses the keyboard
//! if that read fails. Per-key color is a custom layer: seven feature
//! reports of command `0x0C`, layer 0, then a mode report that selects
//! custom effect `0x0D`, speed `0x02` on the wire, brightness `0x04`, and
//! option `0x00`. Each key color is stored at `led_slots[led]`. The
//! checksum is the ones complement of the low byte of the sum. User-pic
//! checksums cover only the first seven payload bytes. The keyboard saves
//! the layer, so an unchanged frame is not written again. OpenRGB LED
//! updates write the layer only while a custom profile is already active.
//! The port selects that profile on a channel write so the keys show.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectRoyuanGK68HEProKeyboardControllers";

const LEDS: usize = 67;
const SLOTS: usize = 128;
const REPORT: usize = 65;
const READ_PAUSE: Duration = Duration::from_millis(80);
const FRAME_SIZES: [usize; 7] = [56, 56, 56, 56, 56, 56, 48];
const FRAME_LEN_LO: [u8; 7] = [56, 56, 56, 56, 56, 56, 42];
const FRAME_LEN_HI: [u8; 7] = [0, 0, 0, 0, 0, 0, 1];

const LED_SLOTS: [u8; LEDS] = [
    0, 6, 12, 18, 24, 30, 36, 42, 48, 54, 60, 66, 72, 78, 1, 7, 13, 19, 25, 31, 37, 43, 49, 55, 61,
    67, 73, 79, 85, 2, 8, 14, 20, 26, 32, 38, 44, 50, 56, 62, 68, 80, 86, 3, 15, 21, 27, 33, 39,
    45, 51, 57, 63, 69, 75, 81, 87, 4, 10, 16, 40, 58, 64, 70, 76, 82, 88,
];

const MATRIX: [[i16; 16]; 5] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, -1, -1],
    [
        14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, -1, 28,
    ],
    [
        29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, -1, -1, 42,
    ],
    [
        43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, -1, -1, 55, 56,
    ],
    [
        57, 58, 59, 60, -1, -1, -1, -1, -1, -1, 61, 62, 63, 64, 65, 66,
    ],
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Skyloong GK68HE Pro: {err}"))
}

fn checksum(bytes: &[u8]) -> u8 {
    let sum: u32 = bytes.iter().map(|byte| u32::from(*byte)).sum();
    0xFF - (sum as u8)
}

fn read_request() -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = 0x87;
    report[8] = checksum(&report[1..8]);
    report
}

fn slot_colors(colors: &[Color]) -> [u8; SLOTS * 3] {
    let mut slots = [0u8; SLOTS * 3];
    for (index, color) in colors.iter().enumerate().take(LEDS) {
        let slot = usize::from(LED_SLOTS[index]);
        slots[slot * 3] = color.r;
        slots[slot * 3 + 1] = color.g;
        slots[slot * 3 + 2] = color.b;
    }
    slots
}

fn userpic_frame(layer: u8, frame: usize, slots: &[u8; SLOTS * 3]) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = 0x0C;
    report[2] = layer;
    report[3] = 0xFF;
    report[4] = frame as u8;
    report[5] = FRAME_LEN_LO[frame];
    report[6] = FRAME_LEN_HI[frame];
    report[7] = 0x00;
    report[8] = checksum(&report[1..8]);
    let offset: usize = FRAME_SIZES.iter().take(frame).sum();
    report[9..9 + FRAME_SIZES[frame]].copy_from_slice(&slots[offset..offset + FRAME_SIZES[frame]]);
    report
}

fn custom_mode(color: Color) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = 0x07;
    report[2] = 0x0D;
    report[3] = 0x02;
    report[4] = 0x04;
    report[5] = 0x00;
    report[6] = color.r;
    report[7] = color.g;
    report[8] = color.b;
    report[9] = checksum(&report[1..9]);
    report
}

fn positions() -> Vec<Point2D> {
    let mut points = vec![Point2D { x: 0.0, y: 0.0 }; LEDS];
    for (row, cells) in MATRIX.iter().enumerate() {
        for (column, cell) in cells.iter().enumerate() {
            if *cell >= 0 {
                points[*cell as usize] = Point2D {
                    x: column as f32 / 15.0,
                    y: row as f32 / 4.0,
                };
            }
        }
    }
    points
}

fn read_state(device: &HidDevice) -> Result<(), DeviceError> {
    device.send_feature_report(&read_request()).map_err(io)?;
    for _ in 0..5 {
        thread::sleep(READ_PAUSE);
        let mut response = [0u8; REPORT];
        let read = device.get_feature_report(&mut response).map_err(io)?;
        if read > 8 && response[1] == 0x87 {
            return Ok(());
        }
    }
    Err(io("keyboard did not answer the LED parameter read"))
}

pub struct RoyuanGk68He {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
    last: Option<Vec<Color>>,
}

impl RoyuanGk68He {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 2 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        read_state(&device)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "skyloong-gk68he-pro".into(),
                vendor: "Skyloong".into(),
                model: "Skyloong GK68HE Pro".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: positions(),
            device: Mutex::new(device),
            last: None,
        })
    }
}

impl RgbDevice for RoyuanGk68He {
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
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        let slots = slot_colors(colors);
        let device = self.device.lock().map_err(io)?;
        for frame in 0..FRAME_SIZES.len() {
            device
                .send_feature_report(&userpic_frame(0, frame, &slots))
                .map_err(io)?;
        }
        device
            .send_feature_report(&custom_mode(colors[0]))
            .map_err(io)?;
        drop(device);
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_layer_packets_match_openrgb() {
        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let slots = slot_colors(&colors);
        assert_eq!(&slots[0..3], &[1, 2, 3]);
        let first = userpic_frame(0, 0, &slots);
        assert_eq!(&first[1..8], &[0x0C, 0x00, 0xFF, 0x00, 56, 0x00, 0x00]);
        assert_eq!(first[8], checksum(&first[1..8]));
        assert_eq!(&first[9..12], &[1, 2, 3]);
        let last = userpic_frame(0, 6, &slots);
        assert_eq!(&last[1..8], &[0x0C, 0x00, 0xFF, 0x06, 42, 0x01, 0x00]);
        assert_eq!(last[8], checksum(&last[1..8]));
        let mode = custom_mode(Color::new(1, 2, 3));
        assert_eq!(&mode[1..9], &[0x07, 0x0D, 0x02, 0x04, 0x00, 1, 2, 3]);
        assert_eq!(mode[9], checksum(&mode[1..9]));
        assert_eq!(positions().len(), LEDS);
        assert_eq!(LED_SLOTS.len(), LEDS);
        assert!(LED_SLOTS.iter().all(|slot| usize::from(*slot) < SLOTS));
    }

    #[test]
    fn the_catalog_row_is_the_gk68he_pro() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x3151);
        assert_eq!(found[0].1, 0x5029);
        assert_eq!(found[0].2, 2);
    }
}
