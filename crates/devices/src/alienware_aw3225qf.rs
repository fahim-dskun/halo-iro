//! Alienware AW3225QF monitor.
//!
//! Reports follow OpenRGB `AlienwareMonitorController` (GPL-2.0-or-later).
//! Opening sends three 65-byte writes, each followed by 50 ms. The first
//! starts `00 95` and the rest of the packet is `FF`. The second starts
//! `00 92 37 08 00 51 85 01 FE 03 00 06 40` and the rest is `FF`. The third
//! starts `00 93 37 12` and the rest is zero. A color write starts
//! `00 92 37 0A 00 51 87 D0 04`, then LED id, red, green, blue, and
//! brightness `0x64`. The checksum starts at 110 and is XORed with bytes 5
//! through 13. The rest of the packet is `FF`. Logo is `0x01`, number is
//! `0x02`, and the power button is `0x08`. Matching colors use `0x0B`.
//! Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectAlienwareMonitorControllers";

const LEDS: usize = 3;
const IDS: [u8; LEDS] = [0x01, 0x02, 0x08];
const PAUSE: Duration = Duration::from_millis(50);

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Alienware AW3225QF: {err}"))
}

fn filled(value: u8) -> [u8; 65] {
    [value; 65]
}

fn init_packets() -> [[u8; 65]; 3] {
    let mut first = filled(0xFF);
    first[0] = 0x00;
    first[1] = 0x95;
    first[2] = 0x00;
    first[3] = 0x00;
    first[4] = 0x00;

    let mut second = filled(0xFF);
    second[0] = 0x00;
    second[1] = 0x92;
    second[2] = 0x37;
    second[3] = 0x08;
    second[4] = 0x00;
    second[5] = 0x51;
    second[6] = 0x85;
    second[7] = 0x01;
    second[8] = 0xFE;
    second[9] = 0x03;
    second[10] = 0x00;
    second[11] = 0x06;
    second[12] = 0x40;

    let mut third = filled(0x00);
    third[1] = 0x93;
    third[2] = 0x37;
    third[3] = 0x12;
    [first, second, third]
}

fn color_report(led: u8, color: Color) -> [u8; 65] {
    let mut packet = filled(0xFF);
    packet[0] = 0x00;
    packet[1] = 0x92;
    packet[2] = 0x37;
    packet[3] = 0x0A;
    packet[4] = 0x00;
    packet[5] = 0x51;
    packet[6] = 0x87;
    packet[7] = 0xD0;
    packet[8] = 0x04;
    packet[9] = led;
    packet[10] = color.r;
    packet[11] = color.g;
    packet[12] = color.b;
    packet[13] = 0x64;
    let mut checksum = 110u8;
    for byte in &packet[5..=13] {
        checksum ^= *byte;
    }
    packet[14] = checksum;
    packet
}

fn write_pause(device: &HidDevice, packet: &[u8; 65]) -> Result<(), DeviceError> {
    device.write(packet).map_err(io)?;
    thread::sleep(PAUSE);
    Ok(())
}

pub struct AlienwareAw3225qf {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl AlienwareAw3225qf {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        for packet in init_packets() {
            write_pause(&device, &packet)?;
        }
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "alienware-aw3225qf".into(),
                vendor: "Alienware".into(),
                model: "Alienware AW3225QF".into(),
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

impl RgbDevice for AlienwareAw3225qf {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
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
            write_pause(&device, &color_report(0x0B, colors[0]))?;
        } else {
            for (led, color) in IDS.iter().zip(colors) {
                write_pause(&device, &color_report(*led, *color))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_and_color_packets_match_openrgb() {
        let init = init_packets();
        assert_eq!(&init[0][..5], &[0x00, 0x95, 0x00, 0x00, 0x00]);
        assert_eq!(init[0][5], 0xFF);
        assert_eq!(
            &init[1][..13],
            &[0x00, 0x92, 0x37, 0x08, 0x00, 0x51, 0x85, 0x01, 0xFE, 0x03, 0x00, 0x06, 0x40]
        );
        assert_eq!(&init[2][..4], &[0x00, 0x93, 0x37, 0x12]);
        assert_eq!(init[2][4], 0x00);
        let packet = color_report(0x01, Color::new(1, 2, 3));
        assert_eq!(
            &packet[..14],
            &[0x00, 0x92, 0x37, 0x0A, 0x00, 0x51, 0x87, 0xD0, 0x04, 0x01, 1, 2, 3, 0x64]
        );
        let mut checksum = 110u8;
        for byte in &packet[5..=13] {
            checksum ^= *byte;
        }
        assert_eq!(packet[14], checksum);
        assert_eq!(packet[15], 0xFF);
    }

    #[test]
    fn the_catalog_row_is_the_aw3225qf() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x187C, 0x1013, "Alienware AW3225QF")
        );
    }
}
