//! Razer Hanbo Chroma.
//!
//! Protocol facts follow OpenRGB's RazerHanboController (GPL-2.0-or-later, detector
//! `DetectRazerHanboControllers`). Reports are 65 bytes and start with a Windows dummy
//! `0x00`. Entering direct mode is four handshakes (`0x82` / `0x80` / `0x80` / `0x82`).
//! A zone write uses header `0x32` for the pump and `0x40` for a fan. The argument
//! prefix is `01 07 00 00 00 00` plus the zone index, then green, red, blue per LED.
//! The pump is 16 LEDs and each fan is 18. The cooler saves the colors, so an unchanged
//! zone is not written again.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectRazerHanboControllers";

const REPORT: usize = 65;
const ZONES: &[(&str, usize)] = &[("Pump", 16), ("Fan 1", 18), ("Fan 2", 18), ("Fan 3", 18)];

pub struct RazerHanbo {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    last: Vec<Option<Vec<Color>>>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Razer Hanbo: {err}"))
}

pub(crate) fn direct_mode() -> [[u8; REPORT]; 4] {
    let mut packets = [[0u8; REPORT]; 4];
    packets[0][1] = 0x82;
    packets[0][2] = 0x01;
    packets[1][1] = 0x80;
    packets[1][2] = 0x01;
    packets[1][3] = 0x00;
    packets[1][4] = 0x01;
    packets[2][1] = 0x80;
    packets[2][2] = 0x01;
    packets[2][3] = 0x01;
    packets[2][4] = 0x01;
    packets[3][1] = 0x82;
    packets[3][2] = 0x01;
    packets
}

pub(crate) fn zone_packet(zone: u8, colors: &[Color]) -> [u8; REPORT] {
    let mut packet = [0u8; REPORT];
    packet[1] = if zone == 0 { 0x32 } else { 0x40 };
    packet[2..9].copy_from_slice(&[0x01, 0x07, 0x00, 0x00, 0x00, 0x00, zone]);
    for (index, color) in colors.iter().enumerate() {
        let offset = 9 + index * 3;
        packet[offset] = color.g;
        packet[offset + 1] = color.r;
        packet[offset + 2] = color.b;
    }
    packet
}

fn write_report(dev: &HidDevice, packet: &[u8; REPORT]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Razer Hanbo: {err}")))?;
    Ok(())
}

fn enter_direct(dev: &HidDevice) -> Result<(), DeviceError> {
    let mut reply = [0u8; REPORT];
    for packet in direct_mode() {
        write_report(dev, &packet)?;
        let _ = dev.read_timeout(&mut reply, 2);
    }
    Ok(())
}

impl RazerHanbo {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        if info.product_id() != 0x0F35 {
            return Err(io(format!("unexpected pid {:#06x}", info.product_id())));
        }
        let dev = info.open_device(api).map_err(io)?;
        enter_direct(&dev)?;
        let channels = ZONES
            .iter()
            .enumerate()
            .map(|(index, (label, count))| ChannelInfo {
                index,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                hardware_label: (*label).into(),
                default_led_count: *count,
                max_led_count: *count,
                resizable: false,
                requires_user_mapping: false,
            })
            .collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "razer-hanbo-0f35".into(),
                vendor: "Razer".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            dev: Mutex::new(dev),
            last: vec![None; ZONES.len()],
        })
    }
}

impl RgbDevice for RazerHanbo {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::AioCooler)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let Some((_, expected)) = ZONES.get(index) else {
            return Err(DeviceError::InvalidChannel(index));
        };
        if colors.len() != *expected {
            return Err(DeviceError::InvalidChannel(index));
        }
        if self.last[index].as_deref() == Some(colors) {
            return Ok(());
        }
        let dev = self.dev.lock().map_err(|_| io("device lock poisoned"))?;
        write_report(&dev, &zone_packet(index as u8, colors))?;
        thread::sleep(Duration::from_millis(2));
        self.last[index] = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_mode_is_the_four_step_handshake() {
        let packets = direct_mode();
        assert_eq!(&packets[0][1..3], &[0x82, 0x01]);
        assert_eq!(&packets[1][1..5], &[0x80, 0x01, 0x00, 0x01]);
        assert_eq!(&packets[2][1..5], &[0x80, 0x01, 0x01, 0x01]);
        assert_eq!(&packets[3][1..3], &[0x82, 0x01]);
        assert_eq!(packets[3][3], 0);
    }

    #[test]
    fn pump_is_header_32_and_fans_are_grb() {
        let color = Color { r: 1, g: 2, b: 3 };
        let pump = zone_packet(0, &[color]);
        assert_eq!(pump[0], 0);
        assert_eq!(pump[1], 0x32);
        assert_eq!(
            &pump[2..12],
            &[0x01, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 2, 1, 3]
        );
        let fan = zone_packet(2, &[color]);
        assert_eq!(fan[1], 0x40);
        assert_eq!(fan[8], 0x02);
        assert_eq!(&fan[9..12], &[2, 1, 3]);
    }

    #[test]
    fn the_catalog_row_is_the_hanbo() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, 0x0F35);
    }
}
