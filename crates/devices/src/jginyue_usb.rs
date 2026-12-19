//! JGINYUE internal USB motherboard controller.
//!
//! Reports follow OpenRGB `JGINYUEInternalUSBController` (GPL-2.0-or-later).
//! Two addressable headers are numbered `01` and `02`. A 16-byte write
//! starting with `05` sets the header LED count, red/green swap `01`,
//! direction, and whether direct mode is on. Direct colors are a 302-byte
//! feature report starting with `04`, then the header number, then RGB
//! triples. OpenRGB leaves each header at 0 LEDs until the zone is
//! configured, and the direct write copies only that configured count.
//! The port sets the count from the channel length before the first
//! direct frame. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectJGINYUEInternalUSBController";

const MAX_LEDS: usize = 100;
const DEFAULT_LEDS: usize = 16;
const ZONES: u8 = 2;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("JGINYUE: {err}"))
}

fn stripe(zone: u8, leds: u8, direct: bool) -> [u8; 16] {
    let mut packet = [0u8; 16];
    packet[0] = 0x05;
    packet[1] = zone;
    packet[2] = leds;
    packet[3] = 0x01;
    packet[5] = u8::from(direct);
    packet
}

fn direct_report(zone: u8, colors: &[Color]) -> [u8; 302] {
    let mut packet = [0u8; 302];
    packet[0] = 0x04;
    packet[1] = zone;
    for (index, color) in colors.iter().take(MAX_LEDS).enumerate() {
        let slot = index * 3 + 2;
        packet[slot] = color.r;
        packet[slot + 1] = color.g;
        packet[slot + 2] = color.b;
    }
    packet
}

struct ZoneState {
    leds: u8,
    direct: bool,
}

pub struct JginyueUsb {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    zones: [ZoneState; 2],
}

impl JginyueUsb {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "jginyue-internal-usb".into(),
                vendor: "JGINYUE".into(),
                model: "JGINYUE Internal USB Controller".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: (0..ZONES)
                    .map(|index| ChannelInfo {
                        index: index as usize,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: format!("Addressable RGB Header {}", index + 1),
                        default_led_count: DEFAULT_LEDS,
                        max_led_count: MAX_LEDS,
                        resizable: true,
                        requires_user_mapping: true,
                    })
                    .collect(),
            },
            device: Mutex::new(device),
            zones: [
                ZoneState {
                    leds: 0,
                    direct: false,
                },
                ZoneState {
                    leds: 0,
                    direct: false,
                },
            ],
        })
    }
}

impl RgbDevice for JginyueUsb {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Motherboard)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index >= self.zones.len() {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.is_empty() || colors.len() > MAX_LEDS {
            return Err(io("unexpected LED count"));
        }
        let zone = (index as u8) + 1;
        let count = colors.len() as u8;
        let device = self.device.lock().map_err(io)?;
        if self.zones[index].leds != count {
            device
                .write(&stripe(zone, count, self.zones[index].direct))
                .map_err(io)?;
            self.zones[index].leds = count;
        }
        if !self.zones[index].direct {
            device.write(&stripe(zone, count, true)).map_err(io)?;
            self.zones[index].direct = true;
        }
        device
            .send_feature_report(&direct_report(zone, colors))
            .map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stripe_and_direct_reports_match_openrgb() {
        let setup = stripe(1, 16, false);
        assert_eq!(&setup[..6], &[0x05, 0x01, 16, 0x01, 0x00, 0x00]);
        let direct = stripe(2, 16, true);
        assert_eq!(&direct[..6], &[0x05, 0x02, 16, 0x01, 0x00, 0x01]);
        let report = direct_report(1, &[Color::new(1, 2, 3), Color::new(4, 5, 6)]);
        assert_eq!(&report[..8], &[0x04, 0x01, 1, 2, 3, 4, 5, 6]);
        assert_eq!(report[8], 0);
        assert_eq!(report.len(), 302);
    }

    #[test]
    fn the_catalog_row_is_the_internal_controller() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x0416, 0xA125, "JGINYUE Internal USB Controller")
        );
    }
}
