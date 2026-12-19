//! MSI Clutch GM11 mouse.
//!
//! Reports follow OpenRGB `MSIClutchGM11Controller` (GPL-2.0-or-later).
//! Control packets are 8-byte feature reports. The last byte is `FF`
//! minus the sum of the first seven bytes, and the report is sent with
//! a leading `00`. Static color starts with handshake `03 03 0F F2 40`,
//! mode trigger `85` with static `02`, and brightness `05 02 00` at
//! `FF`. The custom palette is a 33-byte write. Byte `00` is `00`,
//! slots `01` through `15` are the seven preset colors, the custom
//! color is at bytes `16` through `18` of the payload, and byte `20`
//! is `D0`. Mode parameters then select custom slot `07`. Each packet
//! waits 5 ms. The mouse saves the color, so an unchanged frame is not
//! written again. OpenRGB LED updates send the active mode color. The
//! port sends static with the channel color.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectMSIClutchGM11Controllers";

const PACKET_DELAY: Duration = Duration::from_millis(5);
const MODE_STATIC: u8 = 0x02;
const BRIGHTNESS_MAX: u8 = 0xFF;
const SLOT_CUSTOM: u8 = 0x07;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("MSI Clutch GM11: {err}"))
}

fn feature_report(payload: [u8; 7]) -> [u8; 9] {
    let mut report = [0u8; 9];
    report[1..8].copy_from_slice(&payload);
    let sum = payload.iter().copied().fold(0u8, u8::wrapping_add);
    report[8] = 0xFF_u8.wrapping_sub(sum);
    report
}

fn handshake() -> [u8; 9] {
    feature_report([0x03, 0x03, 0x0F, 0xF2, 0x40, 0x00, 0x00])
}

fn mode_trigger() -> [u8; 9] {
    feature_report([0x85, MODE_STATIC, 0x00, 0x00, 0x00, 0x00, 0x00])
}

fn brightness() -> [u8; 9] {
    feature_report([0x05, MODE_STATIC, 0x00, BRIGHTNESS_MAX, 0x00, 0x00, 0x00])
}

fn palette_prep() -> [u8; 9] {
    feature_report([0x10, 0x00, 0x18, 0x00, 0x00, 0x00, 0x00])
}

fn mode_parameters() -> [u8; 9] {
    feature_report([0x05, MODE_STATIC, 0x08, SLOT_CUSTOM, 0x00, 0x00, 0x00])
}

fn palette(color: Color) -> [u8; 33] {
    let mut packet = [0u8; 33];
    packet[1..22].copy_from_slice(&[
        0xFF, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00, 0xFF, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00, 0xFF,
        0xFF, 0x00, 0xFF, 0xFF, 0xFF, 0xFF,
    ]);
    packet[22] = color.r;
    packet[23] = color.g;
    packet[24] = color.b;
    packet[32] = 0xD0;
    packet
}

pub struct MsiClutchGm11 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<Color>,
}

impl MsiClutchGm11 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 2 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "msi-clutch-gm11".into(),
                vendor: "MSI".into(),
                model: "MSI Clutch GM11".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Mouse".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            last: None,
        })
    }

    fn send_feature(device: &HidDevice, report: &[u8; 9]) -> Result<(), DeviceError> {
        device.send_feature_report(report).map_err(io)?;
        thread::sleep(PACKET_DELAY);
        Ok(())
    }

    fn apply(&self, color: Color) -> Result<(), DeviceError> {
        let device = self.device.lock().map_err(io)?;
        Self::send_feature(&device, &handshake())?;
        Self::send_feature(&device, &mode_trigger())?;
        Self::send_feature(&device, &brightness())?;
        Self::send_feature(&device, &palette_prep())?;
        device.write(&palette(color)).map_err(io)?;
        thread::sleep(PACKET_DELAY);
        Self::send_feature(&device, &mode_parameters())?;
        Ok(())
    }
}

impl RgbDevice for MsiClutchGm11 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        if self.last == Some(colors[0]) {
            return Ok(());
        }
        self.apply(colors[0])?;
        self.last = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_packets_match_openrgb() {
        assert_eq!(
            handshake(),
            [0x00, 0x03, 0x03, 0x0F, 0xF2, 0x40, 0x00, 0x00, 0xB8]
        );
        assert_eq!(
            mode_trigger(),
            [0x00, 0x85, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x78]
        );
        assert_eq!(
            brightness(),
            [0x00, 0x05, 0x02, 0x00, 0xFF, 0x00, 0x00, 0x00, 0xF9]
        );
        assert_eq!(
            palette_prep(),
            [0x00, 0x10, 0x00, 0x18, 0x00, 0x00, 0x00, 0x00, 0xD7]
        );
        assert_eq!(
            mode_parameters(),
            [0x00, 0x05, 0x02, 0x08, 0x07, 0x00, 0x00, 0x00, 0xE9]
        );
        let packet = palette(Color::new(1, 2, 3));
        assert_eq!(packet[0], 0x00);
        assert_eq!(&packet[1..4], &[0xFF, 0x00, 0x00]);
        assert_eq!(&packet[19..22], &[0xFF, 0xFF, 0xFF]);
        assert_eq!(&packet[22..25], &[1, 2, 3]);
        assert!(packet[25..32].iter().all(|byte| *byte == 0));
        assert_eq!(packet[32], 0xD0);
    }

    #[test]
    fn the_catalog_row_is_the_clutch_gm11() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (
                0x0DB0,
                0x0D11,
                0x0002,
                0xFF00,
                0xFF00,
                "MSI Clutch GM11 controller"
            )
        );
    }
}
