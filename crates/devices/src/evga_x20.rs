//! EVGA X20 gaming mouse, wired and through the USB receiver.
//!
//! Reports follow OpenRGB `EVGAMouseController` (GPL-2.0-or-later). Each
//! packet is a 65-byte feature report with report id 0. The wired mouse
//! uses connection type 0 and the receiver uses connection type 2. Mode
//! is set with `00 00 00 1D 02 81 01`. A color write is
//! `00 00 <connection> 1D 02 00 02`, then the LED index, mode, brightness,
//! and speed, with the color count at byte 14 and RGB at byte 15. The
//! receiver waits 10 ms between packets. A not-ready reply is retried up
//! to 100 times. The mouse saves the color, so an unchanged frame is not
//! written again. OpenRGB LED updates keep the mode read at open; the
//! port sets static mode on a channel write so the colors show.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const WIRED_DETECTOR: &str = "DetectWiredEVGAMouse";
pub const WIRELESS_DETECTOR: &str = "DetectWirelessEVGAMouse";

const LEDS: usize = 3;
const PACKET: usize = 65;
const WIRED: u8 = 0;
const WIRELESS: u8 = 2;
const STATIC: u8 = 1;
const BRIGHTNESS: u8 = 100;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("EVGA X20: {err}"))
}

fn mode_packet(index: u8) -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[4] = 0x1D;
    packet[5] = 0x02;
    packet[6] = 0x81;
    packet[7] = 0x01;
    packet[8] = index;
    packet[9] = STATIC;
    packet
}

fn color_packet(connection: u8, index: u8, color: Color) -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[3] = connection;
    packet[4] = 0x1D;
    packet[5] = 0x02;
    packet[7] = 0x02;
    packet[8] = index;
    packet[9] = STATIC;
    packet[10] = BRIGHTNESS;
    packet[14] = 1;
    packet[15] = color.r;
    packet[16] = color.g;
    packet[17] = color.b;
    packet
}

fn not_ready(reply: &[u8]) -> bool {
    reply.starts_with(&[0x00, 0xA0, 0x00, 0x02, 0x1D, 0x02, 0x80, 0x02])
}

fn asleep(reply: &[u8]) -> bool {
    reply.starts_with(&[0x00, 0xA4, 0x00, 0x02, 0x1D, 0x02, 0x80, 0x02])
}

fn wait(connection: u8) {
    if connection == WIRELESS {
        thread::sleep(Duration::from_millis(10));
    }
}

fn read_ready(device: &HidDevice, connection: u8) -> Result<(), DeviceError> {
    let mut reply = [0u8; PACKET];
    for _ in 0..100 {
        wait(connection);
        reply[0] = 0;
        let read = device.get_feature_report(&mut reply).map_err(io)?;
        if read == PACKET && !not_ready(&reply) {
            if asleep(&reply) {
                return Err(io("mouse is asleep"));
            }
            return Ok(());
        }
    }
    Err(io("mouse did not answer"))
}

pub struct EvgaX20 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    connection: u8,
    static_mode: bool,
    last: Option<Vec<Color>>,
}

impl EvgaX20 {
    pub fn open(api: &HidApi, info: &DeviceInfo, detector: &str) -> Result<Self, DeviceError> {
        if info.interface_number() != 2 || info.usage_page() != 0xFFFF || info.usage() != 0 {
            return Err(io("unexpected interface"));
        }
        let (connection, model) = if detector == WIRELESS_DETECTOR {
            (WIRELESS, "EVGA X20 USB Receiver")
        } else if detector == WIRED_DETECTOR {
            (WIRED, "EVGA X20 Gaming Mouse")
        } else {
            return Err(io("unexpected detector"));
        };
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("evga-x20-{connection}"),
                vendor: "EVGA".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Mouse".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            connection,
            static_mode: false,
            last: None,
        })
    }
}

impl RgbDevice for EvgaX20 {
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
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        if !self.static_mode {
            for led in 0..LEDS as u8 {
                device.send_feature_report(&mode_packet(led)).map_err(io)?;
                let mut reply = [0u8; PACKET];
                device.get_feature_report(&mut reply).map_err(io)?;
            }
        }
        for (led, color) in colors.iter().enumerate() {
            device
                .send_feature_report(&color_packet(self.connection, led as u8, *color))
                .map_err(io)?;
            read_ready(&device, self.connection)?;
        }
        drop(device);
        self.static_mode = true;
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        let mode = mode_packet(2);
        assert_eq!(&mode[..10], &[0, 0, 0, 0, 0x1D, 0x02, 0x81, 0x01, 2, 1]);
        let color = color_packet(WIRELESS, 1, Color::new(1, 2, 3));
        assert_eq!(
            &color[..18],
            &[0, 0, 0, 2, 0x1D, 0x02, 0x00, 0x02, 1, 1, 100, 0, 0, 0, 1, 1, 2, 3]
        );
        assert!(not_ready(&[0x00, 0xA0, 0x00, 0x02, 0x1D, 0x02, 0x80, 0x02]));
        assert!(asleep(&[0x00, 0xA4, 0x00, 0x02, 0x1D, 0x02, 0x80, 0x02]));
    }

    #[test]
    fn both_catalog_rows_map_to_the_x20() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == WIRED_DETECTOR || row.6 == WIRELESS_DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in &found {
            assert_eq!(row.0, 0x3842);
            assert_eq!(row.2, 2);
            assert_eq!(row.4, 0xFFFF);
            assert_eq!(row.5, 0);
        }
        assert!(found
            .iter()
            .any(|row| row.1 == 0x2420 && row.6 == WIRED_DETECTOR));
        assert!(found
            .iter()
            .any(|row| row.1 == 0x2402 && row.6 == WIRELESS_DETECTOR));
    }
}
