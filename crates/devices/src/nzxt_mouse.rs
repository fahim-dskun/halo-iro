//! NZXT Lift mouse.
//!
//! Reports follow OpenRGB `NZXTMouseController` (GPL-2.0-or-later). Open
//! writes a 64-byte firmware request `43 81` with byte `03` set to `01`.
//! Direct color is a 64-byte write `43 AE`, with bytes `03` through `05`
//! set to `10 02 3F` and byte `24` set to `06`. The six LED colors are
//! red, green, blue, starting at bytes `25`, `29`, `33`, `37`, `41`, and
//! `45`. The packet order is left LED 2, left LED 1, left LED 0, then the
//! three right LEDs. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectNZXTMouseControllers";

const LEDS: usize = 3;
const SLOTS: [usize; 6] = [2, 1, 0, 3, 4, 5];
const OFFSETS: [usize; 6] = [25, 29, 33, 37, 41, 45];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("NZXT Lift: {err}"))
}

fn firmware_packet() -> [u8; 64] {
    let mut report = [0u8; 64];
    report[0] = 0x43;
    report[1] = 0x81;
    report[3] = 0x01;
    report
}

fn direct_packet(colors: &[Color; 6]) -> [u8; 64] {
    let mut report = [0u8; 64];
    report[0] = 0x43;
    report[1] = 0xAE;
    report[3] = 0x10;
    report[4] = 0x02;
    report[5] = 0x3F;
    report[24] = 0x06;
    for (slot, offset) in SLOTS.iter().zip(OFFSETS) {
        let color = colors[*slot];
        report[offset] = color.r;
        report[offset + 1] = color.g;
        report[offset + 2] = color.b;
    }
    report
}

fn channel(index: usize, label: &str) -> ChannelInfo {
    ChannelInfo {
        index,
        default_sync_mode: DeviceSyncMode::FullDynamic,
        hardware_label: label.into(),
        default_led_count: LEDS,
        max_led_count: LEDS,
        resizable: false,
        requires_user_mapping: false,
    }
}

pub struct NzxtMouse {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    left: [Color; LEDS],
    right: [Color; LEDS],
}

impl NzxtMouse {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        device.write(&firmware_packet()).map_err(io)?;
        let mut reply = [0u8; 64];
        for _ in 0..20 {
            let read = device.read_timeout(&mut reply, 50).unwrap_or(0);
            if read > 0 && reply[0] == 0x43 && reply[1] == 0x86 {
                break;
            }
        }
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "nzxt-lift".into(),
                vendor: "NZXT".into(),
                model: "NZXT Lift".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![channel(0, "Left"), channel(1, "Right")],
            },
            device: Mutex::new(device),
            left: [Color::BLACK; LEDS],
            right: [Color::BLACK; LEDS],
        })
    }
}

impl RgbDevice for NzxtMouse {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        match index {
            0 => self.left.copy_from_slice(colors),
            1 => self.right.copy_from_slice(colors),
            _ => return Err(DeviceError::InvalidChannel(index)),
        }
        let mut frame = [Color::BLACK; 6];
        frame[..LEDS].copy_from_slice(&self.left);
        frame[LEDS..].copy_from_slice(&self.right);
        let device = self.device.lock().map_err(io)?;
        device.write(&direct_packet(&frame)).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packet_matches_openrgb() {
        let firmware = firmware_packet();
        assert_eq!(&firmware[..4], &[0x43, 0x81, 0x00, 0x01]);
        let colors = [
            Color::new(1, 2, 3),
            Color::new(4, 5, 6),
            Color::new(7, 8, 9),
            Color::new(10, 11, 12),
            Color::new(13, 14, 15),
            Color::new(16, 17, 18),
        ];
        let packet = direct_packet(&colors);
        assert_eq!(&packet[..6], &[0x43, 0xAE, 0x00, 0x10, 0x02, 0x3F]);
        assert_eq!(packet[24], 0x06);
        assert_eq!(&packet[25..28], &[7, 8, 9]);
        assert_eq!(&packet[29..32], &[4, 5, 6]);
        assert_eq!(&packet[33..36], &[1, 2, 3]);
        assert_eq!(&packet[37..40], &[10, 11, 12]);
        assert_eq!(&packet[41..44], &[13, 14, 15]);
        assert_eq!(&packet[45..48], &[16, 17, 18]);
    }

    #[test]
    fn the_catalog_row_is_the_lift() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1E71);
        assert_eq!(found[0].1, 0x2100);
        assert_eq!(found[0].2, 0);
    }
}
