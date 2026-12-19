//! AMD Wraith Prism cooler.
//!
//! Reports follow OpenRGB `AMDWraithPrismController` (GPL-2.0-or-later).
//! Direct mode is the 65-byte write `41 80 03`, then the apply write
//! `51 28` with `E0`. Each color packet is `C0 01` and a count, then one
//! LED id and red, green, blue for each LED. The logo and fan go in the
//! first packet. The 15 ring LEDs go in the second, in OpenRGB's ring order.
//! Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectAMDWraithPrismControllers";

const LEDS: usize = 17;
const RING: [u8; 15] = [
    0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x10, 0x0F, 0x0E, 0x0D, 0x0C, 0x0B, 0x0A, 0x09,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("AMD Wraith Prism: {err}"))
}

fn blank() -> [u8; 65] {
    [0u8; 65]
}

fn enable_direct() -> [u8; 65] {
    let mut report = blank();
    report[1] = 0x41;
    report[2] = 0x03;
    report
}

fn apply() -> [u8; 65] {
    let mut report = blank();
    report[1] = 0x51;
    report[2] = 0x28;
    report[5] = 0xE0;
    report
}

fn direct_packet(ids: &[u8], colors: &[Color]) -> [u8; 65] {
    let mut report = blank();
    report[1] = 0xC0;
    report[2] = 0x01;
    report[3] = ids.len() as u8;
    for (index, (id, color)) in ids.iter().zip(colors.iter()).enumerate() {
        let at = 5 + index * 4;
        report[at] = *id;
        report[at + 1] = color.r;
        report[at + 2] = color.g;
        report[at + 3] = color.b;
    }
    report
}

fn exchange(device: &HidDevice, report: &[u8; 65]) -> Result<(), DeviceError> {
    device.write(report).map_err(io)?;
    let mut reply = [0u8; 64];
    let _ = device.read_timeout(&mut reply, 300);
    Ok(())
}

pub struct AmdWraithPrism {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    direct: bool,
}

impl AmdWraithPrism {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "amd-wraith-prism".into(),
                vendor: "Cooler Master".into(),
                model: "AMD Wraith Prism".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Cooler".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            direct: false,
        })
    }
}

impl RgbDevice for AmdWraithPrism {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::AioCooler)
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
        if !self.direct {
            exchange(&device, &enable_direct())?;
            exchange(&device, &apply())?;
            self.direct = true;
        }
        exchange(&device, &direct_packet(&[0x00, 0x01], &colors[..2]))?;
        exchange(&device, &direct_packet(&RING, &colors[2..]))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let enable = enable_direct();
        assert_eq!(&enable[..4], &[0x00, 0x41, 0x03, 0x00]);
        let applied = apply();
        assert_eq!(&applied[..6], &[0x00, 0x51, 0x28, 0x00, 0x00, 0xE0]);
        let logo = direct_packet(&[0x00, 0x01], &[Color::new(1, 2, 3), Color::new(4, 5, 6)]);
        assert_eq!(
            &logo[..13],
            &[0x00, 0xC0, 0x01, 0x02, 0x00, 0x00, 1, 2, 3, 0x01, 4, 5, 6]
        );
        let ring = direct_packet(&RING, &[Color::new(9, 8, 7); 15]);
        assert_eq!(ring[3], 15);
        assert_eq!(&ring[5..9], &[0x08, 9, 8, 7]);
        assert_eq!(&ring[5 + 14 * 4..5 + 14 * 4 + 4], &[0x09, 9, 8, 7]);
    }

    #[test]
    fn the_catalog_row_is_the_prism() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].7),
            (0x2516, 0x0051, 1, 0xFF00, "AMD Wraith Prism")
        );
    }
}
