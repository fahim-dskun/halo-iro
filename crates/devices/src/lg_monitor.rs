//! LG 27GN950-B monitor.
//!
//! Reports follow OpenRGB `LGMonitorController` (GPL-2.0-or-later).
//! Packets are 65 bytes with a leading report id of `00`. Commands start
//! with `53 43` and end with `45 44`. The checksum is the XOR of the
//! bytes between the report id and the checksum. Direct mode first turns
//! the lights on with `CF 02 02 01`, then selects mode `08` with
//! `CA 02 02 03 08`. The color frame is `C1 02 91 00` followed by 48 RGB
//! triples, sent as three 64-byte pages. The monitor saves the frame, so
//! an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::time::Duration;

pub const DETECTOR: &str = "DetectLGMonitorControllers";

const LEDS: usize = 48;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("LG monitor: {err}"))
}

fn crc(bytes: &[u8]) -> u8 {
    bytes.iter().copied().fold(0u8, |acc, byte| acc ^ byte)
}

fn short_command(command: u8, tail: &[u8]) -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[1] = 0x53;
    packet[2] = 0x43;
    packet[3] = command;
    packet[4] = 0x02;
    packet[5] = 0x02;
    packet[6..6 + tail.len()].copy_from_slice(tail);
    let end = 6 + tail.len();
    packet[end] = crc(&packet[1..end]);
    packet[end + 1] = 0x45;
    packet[end + 2] = 0x44;
    packet
}

fn direct_pages(colors: &[Color]) -> [[u8; 65]; 3] {
    let mut data = [0u8; 192];
    data[0] = 0x53;
    data[1] = 0x43;
    data[2] = 0xC1;
    data[3] = 0x02;
    data[4] = 0x91;
    data[5] = 0x00;
    let mut offset = 6;
    for color in colors.iter().take(LEDS) {
        data[offset] = color.r;
        data[offset + 1] = color.g;
        data[offset + 2] = color.b;
        offset += 3;
    }
    data[offset] = crc(&data[..offset]);
    data[offset + 1] = 0x45;
    data[offset + 2] = 0x44;
    let mut pages = [[0u8; 65]; 3];
    for (index, page) in pages.iter_mut().enumerate() {
        page[1..].copy_from_slice(&data[index * 64..(index + 1) * 64]);
    }
    pages
}

pub struct LgMonitor {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    on: bool,
    direct: bool,
    last: Option<Vec<Color>>,
}

impl LgMonitor {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "lg-27gn950-b".into(),
                vendor: "LG".into(),
                model: "LG 27GN950-B Monitor".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Screen".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            on: false,
            direct: false,
            last: None,
        })
    }
}

impl RgbDevice for LgMonitor {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    /// Direct mode times out; OpenRGB repeats the frame at the same rate.
    fn refresh_interval(&self) -> Option<Duration> {
        Some(Duration::from_millis(500))
    }

    fn refresh(&mut self) -> Result<(), DeviceError> {
        let Some(colors) = &self.last else {
            return Ok(());
        };
        let device = self.device.lock().map_err(io)?;
        for page in direct_pages(colors) {
            device.write(&page).map_err(io)?;
        }
        Ok(())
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
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        if !self.on {
            device
                .write(&short_command(0xCF, &[0x01, 0x00]))
                .map_err(io)?;
            self.on = true;
        }
        if !self.direct {
            device
                .write(&short_command(0xCA, &[0x03, 0x08]))
                .map_err(io)?;
            self.direct = true;
        }
        for page in direct_pages(colors) {
            device.write(&page).map_err(io)?;
        }
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let on = short_command(0xCF, &[0x01, 0x00]);
        assert_eq!(
            &on[1..11],
            &[0x53, 0x43, 0xCF, 0x02, 0x02, 0x01, 0x00, on[8], 0x45, 0x44]
        );
        assert_eq!(on[8], crc(&on[1..8]));
        let mode = short_command(0xCA, &[0x03, 0x08]);
        assert_eq!(&mode[1..8], &[0x53, 0x43, 0xCA, 0x02, 0x02, 0x03, 0x08]);
        assert_eq!(mode[8], crc(&mode[1..8]));
        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let pages = direct_pages(&colors);
        assert_eq!(
            &pages[0][1..10],
            &[0x53, 0x43, 0xC1, 0x02, 0x91, 0x00, 1, 2, 3]
        );
        let mut data = [0u8; 192];
        for (index, page) in pages.iter().enumerate() {
            data[index * 64..(index + 1) * 64].copy_from_slice(&page[1..]);
        }
        assert_eq!(data[150], crc(&data[..150]));
        assert_eq!(&data[151..153], &[0x45, 0x44]);
    }

    #[test]
    fn the_catalog_row_is_the_27gn950() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x043E, 0x9A8A, 1, 0xFF01, 0x0001, "LG 27GN950-B Monitor")
        );
    }
}
