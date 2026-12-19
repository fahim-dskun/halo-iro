//! HP Omen 30L.
//!
//! Reports follow OpenRGB `HPOmen30LController` (GPL-2.0-or-later).
//! Each zone is a 58-byte write. Byte `02` is `12`, byte `03` is direct
//! mode `04`, bytes `04` and `05` are `01`, byte `30` is brightness
//! `64`, byte `31` is `04`, byte `36` is the zone number `01` through
//! `07`, and byte `37` is power-on `01`. The zone color is four bytes
//! at `08 + (zone - 1) * 4`: brightness `64`, then red, green, and blue.
//! Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectHPOmen30LController";

const ZONES: [&str; 7] = [
    "Omen Logo",
    "Light Bar",
    "Front Fan",
    "CPU Cooler",
    "Front Bottom Fan",
    "Front Middle Fan",
    "Front Top Fan",
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("HP Omen 30L: {err}"))
}

fn direct_packet(zone: usize, color: Color) -> [u8; 58] {
    let mut packet = [0u8; 58];
    packet[0x02] = 0x12;
    packet[0x03] = 0x04;
    packet[0x04] = 0x01;
    packet[0x05] = 0x01;
    let slot = 0x08 + zone * 4;
    packet[slot] = 0x64;
    packet[slot + 1] = color.r;
    packet[slot + 2] = color.g;
    packet[slot + 3] = color.b;
    packet[0x30] = 0x64;
    packet[0x31] = 0x04;
    packet[0x36] = (zone + 1) as u8;
    packet[0x37] = 0x01;
    packet
}

pub struct HpOmen30L {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl HpOmen30L {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "hp-omen-30l".into(),
                vendor: "HP".into(),
                model: "HP Omen 30L".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: ZONES
                    .iter()
                    .enumerate()
                    .map(|(index, label)| ChannelInfo {
                        index,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: (*label).into(),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    })
                    .collect(),
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for HpOmen30L {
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
        let device = self.device.lock().map_err(io)?;
        device.write(&direct_packet(index, colors[0])).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let logo = direct_packet(0, Color::new(1, 2, 3));
        assert_eq!(logo[0x02], 0x12);
        assert_eq!(logo[0x03], 0x04);
        assert_eq!(&logo[0x08..0x0C], &[0x64, 1, 2, 3]);
        assert_eq!(logo[0x30], 0x64);
        assert_eq!(logo[0x31], 0x04);
        assert_eq!(logo[0x36], 0x01);
        assert_eq!(logo[0x37], 0x01);
        let top = direct_packet(6, Color::new(4, 5, 6));
        assert_eq!(&top[0x08 + 6 * 4..0x0C + 6 * 4], &[0x64, 4, 5, 6]);
        assert_eq!(top[0x36], 0x07);
        assert_eq!(top.len(), 58);
    }

    #[test]
    fn the_catalog_row_is_the_omen_30l() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x103C, 0x84FD, "HP Omen 30L")
        );
    }
}
