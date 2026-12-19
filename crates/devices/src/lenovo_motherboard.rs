//! Lenovo motherboard lighting controller.
//!
//! Reports follow OpenRGB `LenovoMotherboardController` (GPL-2.0-or-later).
//! Each zone is two 64-byte feature reports that start with report id
//! `CC`. The first report is zone, static mode `01`, speed, brightness,
//! and RGB. The second report is `CC 28 06`, with the same fields at
//! bytes `33` through `39`. After every zone, sync is cleared with
//! `CC 42 00 00` and the change is applied with `CC 2D FF FF`. The save
//! command is not sent. Boards `3787` and `378B` write flash only on
//! that save command. Other boards may save every change, so those stay
//! static and skip an unchanged frame. The ambient light has no color:
//! black turns it off, any other color uses static, and speed is always
//! `02`.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectLenovoMotherboardControllers";

const PACKET_LEN: usize = 64;
const REPORT_ID: u8 = 0xCC;
const STATIC_MODE: u8 = 0x01;
const OFF_MODE: u8 = 0x00;
const BRIGHTNESS_MAX: u8 = 4;
const SPEED_MIN: u8 = 1;
const AMBIENT_SPEED: u8 = 0x02;
const ZONE_AMBIENT: u8 = 0x18;
const CMD_SYNC: u8 = 0x42;
const CMD_APPLY: u8 = 0x2D;

const ZONES: [(&str, u8); 7] = [
    ("CPU Fan", 0x13),
    ("Rear Fan", 0x11),
    ("Top Lights", 0x12),
    ("Front Fans 1", 0x10),
    ("Front Fans 2", 0x14),
    ("Logo", 0x17),
    ("Ambient Light", ZONE_AMBIENT),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Lenovo motherboard: {err}"))
}

fn zone_reports(
    zone: u8,
    mode: u8,
    brightness: u8,
    speed: u8,
    color: Color,
) -> [[u8; PACKET_LEN]; 2] {
    let mut first = [0u8; PACKET_LEN];
    first[0] = REPORT_ID;
    first[1] = zone;
    first[2] = mode;
    first[3] = speed;
    first[4] = brightness;
    first[5] = color.r;
    first[6] = color.g;
    first[7] = color.b;

    let mut second = [0u8; PACKET_LEN];
    second[0] = REPORT_ID;
    second[1] = 0x28;
    second[2] = 0x06;
    second[33] = zone;
    second[34] = mode;
    second[35] = speed;
    second[36] = brightness;
    second[37] = color.r;
    second[38] = color.g;
    second[39] = color.b;
    [first, second]
}

fn command_report(command: u8, arg_1: u8, arg_2: u8) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[0] = REPORT_ID;
    packet[1] = command;
    packet[2] = arg_1;
    packet[3] = arg_2;
    packet
}

fn zone_mode(zone: u8, color: Color) -> (u8, u8, Color) {
    if zone != ZONE_AMBIENT {
        return (STATIC_MODE, SPEED_MIN, color);
    }
    let mode = if color == Color::BLACK {
        OFF_MODE
    } else {
        STATIC_MODE
    };
    (mode, AMBIENT_SPEED, Color::BLACK)
}

fn board_name() -> String {
    #[cfg(windows)]
    {
        std::process::Command::new(r"C:\Windows\System32\reg.exe")
            .args([
                "query",
                r"HKLM\HARDWARE\DESCRIPTION\System\BIOS",
                "/v",
                "BaseBoardProduct",
            ])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .find_map(|s| s.split_once("REG_SZ").map(|(_, v)| v.trim().to_string()))
            })
            .unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        std::fs::read_to_string("/sys/class/dmi/id/board_name")
            .map(|name| name.trim().to_string())
            .unwrap_or_default()
    }
}

fn manual_save(board: &str) -> bool {
    board == "3787" || board == "378B"
}

pub struct LenovoMotherboard {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    colors: [Color; 7],
    last: Option<[Color; 7]>,
    skip_identical: bool,
}

impl LenovoMotherboard {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        let board = board_name();
        let realtime = manual_save(&board);
        let sync = if realtime {
            DeviceSyncMode::FullDynamic
        } else {
            DeviceSyncMode::StaticOnly
        };
        let model = if board.is_empty() {
            "Lenovo".into()
        } else {
            format!("Lenovo {board}")
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: sync,
                id: "lenovo-motherboard".into(),
                vendor: "Lenovo".into(),
                model,
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: ZONES
                    .iter()
                    .enumerate()
                    .map(|(index, (label, _))| ChannelInfo {
                        index,
                        default_sync_mode: sync,
                        hardware_label: (*label).into(),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    })
                    .collect(),
            },
            device: Mutex::new(device),
            colors: [Color::BLACK; 7],
            last: None,
            skip_identical: !realtime,
        })
    }

    fn apply(&self, colors: [Color; 7]) -> Result<(), DeviceError> {
        let device = self.device.lock().map_err(io)?;
        for (index, (_, zone)) in ZONES.iter().enumerate() {
            let (mode, speed, color) = zone_mode(*zone, colors[index]);
            for packet in zone_reports(*zone, mode, BRIGHTNESS_MAX, speed, color) {
                device.send_feature_report(&packet).map_err(io)?;
            }
        }
        device
            .send_feature_report(&command_report(CMD_SYNC, 0x00, 0x00))
            .map_err(io)?;
        device
            .send_feature_report(&command_report(CMD_APPLY, 0xFF, 0xFF))
            .map_err(io)?;
        Ok(())
    }
}

impl RgbDevice for LenovoMotherboard {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Motherboard)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index >= ZONES.len() {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        self.colors[index] = colors[0];
        if self.skip_identical && self.last == Some(self.colors) {
            return Ok(());
        }
        self.apply(self.colors)?;
        self.last = Some(self.colors);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_packets_match_openrgb() {
        let [first, second] = zone_reports(
            0x13,
            STATIC_MODE,
            BRIGHTNESS_MAX,
            SPEED_MIN,
            Color::new(1, 2, 3),
        );
        assert_eq!(&first[..8], &[0xCC, 0x13, 0x01, 0x01, 0x04, 1, 2, 3]);
        assert!(first[8..].iter().all(|byte| *byte == 0));
        assert_eq!(&second[..3], &[0xCC, 0x28, 0x06]);
        assert_eq!(&second[33..40], &[0x13, 0x01, 0x01, 0x04, 1, 2, 3]);
        assert!(second[3..33].iter().all(|byte| *byte == 0));
        assert!(second[40..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn apply_and_sync_packets_match_openrgb() {
        let sync = command_report(CMD_SYNC, 0x00, 0x00);
        assert_eq!(&sync[..4], &[0xCC, 0x42, 0x00, 0x00]);
        let apply = command_report(CMD_APPLY, 0xFF, 0xFF);
        assert_eq!(&apply[..4], &[0xCC, 0x2D, 0xFF, 0xFF]);
        assert!(sync[4..].iter().all(|byte| *byte == 0));
        assert!(apply[4..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn ambient_black_turns_off_and_other_colors_use_static() {
        assert_eq!(
            zone_mode(ZONE_AMBIENT, Color::BLACK),
            (OFF_MODE, AMBIENT_SPEED, Color::BLACK)
        );
        assert_eq!(
            zone_mode(ZONE_AMBIENT, Color::new(9, 8, 7)),
            (STATIC_MODE, AMBIENT_SPEED, Color::BLACK)
        );
        assert_eq!(
            zone_mode(0x13, Color::new(9, 8, 7)),
            (STATIC_MODE, SPEED_MIN, Color::new(9, 8, 7))
        );
    }

    #[test]
    fn only_tested_boards_are_realtime() {
        assert!(manual_save("3787"));
        assert!(manual_save("378B"));
        assert!(!manual_save("378b"));
        assert!(!manual_save(""));
    }

    #[test]
    fn the_catalog_row_is_the_lenovo_motherboard() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (0x17EF, 0xC955, 0xFF89, 0x00CC, "Lenovo")
        );
    }
}
