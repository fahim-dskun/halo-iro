//! Alienware AW3423DWF monitor.
//!
//! Reports follow OpenRGB `AlienwareAW3423DWFController` (GPL-2.0-or-later).
//! Each color write logs in first. The init write is `40 E1 01`, then a
//! 193-byte input report supplies the challenge. The login write is `40 E1 02`
//! with the 8-byte key at payload offset 64. The color write is `40 C6`, with
//! `0A` at payload byte 6, `6E` at byte 8, and `82` at byte 10. The command
//! at payload byte 64 is `51 87 D0 04`, LED id, red, green, blue, brightness
//! `0x64`, and a second LED byte. Logo is `01`/`F6`, the number is `02`/`F5`,
//! the power button is `08`/`FF`, and all three together are `0B`/`FC`.
//! Each color write waits 200 ms. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectAlienwareAW3423DWFControllers";

const LEDS: usize = 3;
const IDS: [u8; LEDS] = [0x01, 0x02, 0x08];
const PAUSE: Duration = Duration::from_millis(200);
const OEM: [u8; 12] = [
    0xF5, 0x3F, 0xC1, 0x39, 0x44, 0x3A, 0x31, 0x79, 0x0D, 0xB1, 0x82, 0x76,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Alienware AW3423DWF: {err}"))
}

fn led_pair(led_id: u8) -> u8 {
    match led_id {
        0x01 => 0xF6,
        0x02 => 0xF5,
        0x08 => 0xFF,
        _ => 0xFC,
    }
}

fn generate_key(response: &[u8]) -> [u8; 8] {
    let mut key = [0u8; 8];
    let mut ok = 0usize;
    let mut sk = 0usize;
    while ok < OEM.len() && sk < 8 {
        let count = (OEM[ok] & 1) + ((OEM[ok] & 0x10) >> 4);
        for _ in 0..count {
            if sk >= 8 {
                break;
            }
            key[sk] = OEM[ok + 1] ^ OEM[ok];
            ok += 1;
            sk += 1;
        }
        ok += 1;
    }

    let v15 = u16::from(response[15]) | (u16::from(response[0]) << 8);
    let mut out = [0u8; 8];
    if v15.count_ones() % 2 != 0 {
        out.copy_from_slice(&response[..8]);
        let idx = usize::from(response[14] & 0x07);
        if idx + 8 < response.len() {
            out[idx] ^= response[idx + 8];
        }
    } else {
        let end = (16).min(response.len());
        out[..end - 8].copy_from_slice(&response[8..end]);
        let idx = usize::from(response[6] & 0x07);
        if idx < response.len() {
            out[idx] ^= response[idx];
        }
    }
    for (slot, byte) in key.iter_mut().zip(out) {
        *slot ^= byte;
    }
    key
}

fn payload(bytes: &[u8]) -> [u8; 193] {
    let mut report = [0u8; 193];
    report[1..1 + bytes.len()].copy_from_slice(bytes);
    report
}

fn init_report() -> [u8; 193] {
    let mut body = [0u8; 192];
    body[0] = 0x40;
    body[1] = 0xE1;
    body[2] = 0x01;
    payload(&body)
}

fn login_report(key: &[u8; 8]) -> [u8; 193] {
    let mut body = [0u8; 192];
    body[0] = 0x40;
    body[1] = 0xE1;
    body[2] = 0x02;
    body[64..72].copy_from_slice(key);
    payload(&body)
}

fn color_report(led_id: u8, color: Color) -> [u8; 193] {
    let mut body = [0u8; 192];
    body[0] = 0x40;
    body[1] = 0xC6;
    body[6] = 0x0A;
    body[8] = 0x6E;
    body[10] = 0x82;
    body[64] = 0x51;
    body[65] = 0x87;
    body[66] = 0xD0;
    body[67] = 0x04;
    body[68] = led_id;
    body[69] = color.r;
    body[70] = color.g;
    body[71] = color.b;
    body[72] = 0x64;
    body[73] = led_pair(led_id);
    payload(&body)
}

fn login(device: &HidDevice) -> Result<(), DeviceError> {
    device.write(&init_report()).map_err(io)?;
    let mut input = [0u8; 193];
    let _ = device.get_input_report(&mut input);
    let key = generate_key(&input[1..18]);
    device.write(&login_report(&key)).map_err(io)?;
    Ok(())
}

fn send_color(device: &HidDevice, led_id: u8, color: Color) -> Result<(), DeviceError> {
    login(device)?;
    device.write(&color_report(led_id, color)).map_err(io)?;
    thread::sleep(PAUSE);
    Ok(())
}

pub struct AlienwareAw3423dwf {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl AlienwareAw3423dwf {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "alienware-aw3423dwf".into(),
                vendor: "Alienware".into(),
                model: "Alienware AW3423DWF".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Monitor".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for AlienwareAw3423dwf {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        if colors[0] == colors[1] && colors[1] == colors[2] {
            send_color(&device, 0x0B, colors[0])
        } else {
            for (led, color) in IDS.iter().zip(colors) {
                send_color(&device, *led, *color)?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_key_and_color_report_match_openrgb() {
        let response: Vec<u8> = (0..17).collect();
        assert_eq!(
            generate_key(&response),
            [194, 247, 119, 117, 68, 121, 59, 251]
        );
        let init = init_report();
        assert_eq!(&init[..4], &[0x00, 0x40, 0xE1, 0x01]);
        let login = login_report(&[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(&login[1..4], &[0x40, 0xE1, 0x02]);
        assert_eq!(&login[65..73], &[1, 2, 3, 4, 5, 6, 7, 8]);
        let color = color_report(0x01, Color::new(9, 8, 7));
        assert_eq!(&color[1..3], &[0x40, 0xC6]);
        assert_eq!(color[7], 0x0A);
        assert_eq!(color[9], 0x6E);
        assert_eq!(color[11], 0x82);
        assert_eq!(
            &color[65..75],
            &[0x51, 0x87, 0xD0, 0x04, 0x01, 9, 8, 7, 0x64, 0xF6]
        );
        assert_eq!(led_pair(0x0B), 0xFC);
        assert_eq!(led_pair(0x02), 0xF5);
        assert_eq!(led_pair(0x08), 0xFF);
    }

    #[test]
    fn the_catalog_row_is_the_aw3423dwf() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x187C, 0x100E, "Alienware AW3423DWF")
        );
    }
}
