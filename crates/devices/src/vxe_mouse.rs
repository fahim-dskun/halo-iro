//! VXE R1 Pro / R1 Pro Max on the Compx `3554:F58A` 1K dongle.
//!
//! The configuration collection is interface 1, usage page `0xFF02`, usage `2`.
//! Reports are 17 bytes and start with report id `0x08`. The checksum is
//! `0x55` minus the sum of the first 16 bytes. Lighting is stored in the active
//! profile: the DPI stage color at `0x2C + stage * 4`, and the lamp color at
//! `0x54`. Both are `[R, G, B, 0x55 - (R + G + B)]`. Writes go to EEPROM, so the
//! mouse starts in Static Only. Discovery runs only while experimental devices are on.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const VID: u16 = 0x3554;
const PID: u16 = 0xF58A;
const REPORT: usize = 17;
const REPLY_WAIT: Duration = Duration::from_millis(400);

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("VXE: {err}"))
}

fn transient(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::TransientIo(format!("VXE: {err}"))
}

pub(crate) fn checksum(report: &[u8; REPORT]) -> u8 {
    let sum = report[..16]
        .iter()
        .fold(0u16, |sum, byte| sum + u16::from(*byte));
    0x55u8.wrapping_sub((sum & 0xFF) as u8)
}

pub(crate) fn report(cmd: u8, addr: u16, data: &[u8]) -> [u8; REPORT] {
    let mut packet = [0u8; REPORT];
    packet[0] = 0x08;
    packet[1] = cmd;
    packet[3] = (addr >> 8) as u8;
    packet[4] = addr as u8;
    packet[5] = data.len() as u8;
    packet[6..6 + data.len()].copy_from_slice(data);
    packet[16] = checksum(&packet);
    packet
}

fn color_bytes(color: Color) -> [u8; 4] {
    let crc = 0x55u8
        .wrapping_sub(color.r)
        .wrapping_sub(color.g)
        .wrapping_sub(color.b);
    [color.r, color.g, color.b, crc]
}

fn payload(reply: &[u8]) -> Option<&[u8]> {
    if reply.first() == Some(&0x08) && reply.len() >= 7 {
        Some(&reply[1..])
    } else if reply.len() >= 6 {
        Some(reply)
    } else {
        None
    }
}

fn exchange(device: &HidDevice, packet: &[u8; REPORT]) -> Result<Vec<u8>, DeviceError> {
    device.write(packet).map_err(io)?;
    let deadline = Instant::now() + REPLY_WAIT;
    let mut buf = [0u8; 32];
    while Instant::now() < deadline {
        let read = device.read_timeout(&mut buf, 50).map_err(transient)?;
        if read == 0 {
            continue;
        }
        let Some(body) = payload(&buf[..read]) else {
            continue;
        };
        if body.first() == Some(&packet[1])
            && body.get(2) == Some(&packet[3])
            && body.get(3) == Some(&packet[4])
        {
            if body.get(1).copied().unwrap_or(1) != 0 {
                return Err(io(format!("command {:02X} failed", packet[1])));
            }
            return Ok(body.to_vec());
        }
        if packet[1] == 0x03 && body.first() == Some(&0x03) {
            return Ok(body.to_vec());
        }
    }
    Err(transient("no reply"))
}

fn read_report(addr: u16, len: u8) -> [u8; REPORT] {
    let mut packet = report(0x08, addr, &[]);
    packet[5] = len;
    packet[16] = checksum(&packet);
    packet
}

fn read_eeprom(device: &HidDevice, addr: u16, len: u8) -> Result<Vec<u8>, DeviceError> {
    let body = exchange(device, &read_report(addr, len))?;
    if body.len() < 5 + usize::from(len) {
        return Err(io("short EEPROM reply"));
    }
    Ok(body[5..5 + usize::from(len)].to_vec())
}

fn write_eeprom(device: &HidDevice, addr: u16, data: &[u8]) -> Result<(), DeviceError> {
    exchange(device, &report(0x07, addr, data))?;
    Ok(())
}

pub struct VxeMouse {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<Color>,
}

impl VxeMouse {
    pub fn open(api: &HidApi) -> Result<Option<Self>, DeviceError> {
        let Some(info) = api.device_list().find(|info| {
            info.vendor_id() == VID
                && info.product_id() == PID
                && info.interface_number() == 1
                && info.usage_page() == 0xFF02
                && info.usage() == 2
        }) else {
            return Ok(None);
        };
        let device = api.open_path(info.path()).map_err(io)?;
        let online = exchange(&device, &report(0x03, 0, &[]))?;
        if online.get(5).copied() != Some(1) {
            return Err(transient("mouse is not linked"));
        }
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: true,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "vxe-f58a".into(),
                vendor: "VXE".into(),
                model: "R1 Pro".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    index: 0,
                    hardware_label: "DPI light".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            last: None,
        }))
    }
}

impl RgbDevice for VxeMouse {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        let color = colors.first().copied().unwrap_or(Color::BLACK);
        if self.last == Some(color) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        let stage = read_eeprom(&device, 0x04, 1)?
            .first()
            .copied()
            .unwrap_or(0)
            .min(7);
        let bytes = color_bytes(color);
        write_eeprom(&device, 0x2C + u16::from(stage) * 4, &bytes)?;
        write_eeprom(&device, 0x54, &bytes)?;
        write_eeprom(&device, 0x52, &[1, 0x54])?;
        drop(device);
        self.last = Some(color);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_request_checksum_matches_the_dongle() {
        let packet = report(0x04, 0, &[]);
        assert_eq!(packet[0], 0x08);
        assert_eq!(packet[1], 0x04);
        assert_eq!(packet[16], 0x49);
    }

    #[test]
    fn stage_color_uses_the_documented_crc() {
        let bytes = color_bytes(Color::new(0xFF, 0x00, 0x00));
        assert_eq!(bytes, [0xFF, 0x00, 0x00, 0x56]);
        let packet = report(0x07, 0x2C, &bytes);
        assert_eq!(
            &packet[..10],
            &[0x08, 0x07, 0x00, 0x00, 0x2C, 0x04, 0xFF, 0x00, 0x00, 0x56]
        );
        let read = read_report(0x04, 1);
        assert_eq!(&read[..6], &[0x08, 0x08, 0x00, 0x00, 0x04, 0x01]);
        assert_eq!(read[16], checksum(&read));
        assert_eq!(packet[16], checksum(&packet));
    }
}
