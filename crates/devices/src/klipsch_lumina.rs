//! Klipsch ProMedia Lumina speakers.
//!
//! Reports follow OpenRGB `KlipschLuminaController` (GPL-2.0-or-later).
//! The catalog detector is the empty LampArray skip detector. Lighting
//! uses vendor interface 4. A state request is a 257-byte write whose
//! second through fourth bytes are `A5 5A 70`. The reply is an input
//! report with the same header. Light mode is byte `13`. Commands use
//! the same header, then the command, the frame length, and `00`. The
//! checksum makes the frame bytes sum to zero. Direct mode is `07`.
//! Per-LED color is command `11` with 12 RGB triples, left satellite
//! then right. Frames closer than 50 ms are delayed. On Windows the OS
//! holds the LampArray interface and unlocks direct mode itself.
//! OpenRGB LED updates do not change mode. The port enters direct mode
//! so a channel write shows. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

pub const DETECTOR: &str = "DetectKlipschLuminaHIDControllers";

const LEDS: usize = 12;
const REPORT: usize = 257;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Klipsch Lumina: {err}"))
}

fn command(cmd: u8, data: &[u8]) -> [u8; REPORT] {
    let mut packet = [0u8; REPORT];
    let frame_len = data.len() + 7;
    packet[1] = 0xA5;
    packet[2] = 0x5A;
    packet[3] = 0x70;
    packet[4] = cmd;
    packet[5] = frame_len as u8;
    packet[7..7 + data.len()].copy_from_slice(data);
    let sum = packet[1..frame_len]
        .iter()
        .copied()
        .fold(0u8, u8::wrapping_add);
    packet[frame_len] = 0u8.wrapping_sub(sum);
    packet
}

fn state_request() -> [u8; REPORT] {
    let mut packet = [0u8; REPORT];
    packet[1] = 0xA5;
    packet[2] = 0x5A;
    packet[3] = 0x70;
    packet
}

struct Link {
    device: HidDevice,
    mode: u8,
    last_frame: Instant,
}

impl Link {
    fn read_state(&mut self) -> Result<(), DeviceError> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(15) {
            self.device.write(&state_request()).map_err(io)?;
            thread::sleep(Duration::from_millis(100));
            let mut reply = [0u8; REPORT];
            self.device.get_input_report(&mut reply).map_err(io)?;
            if reply[1] == 0xA5 && reply[2] == 0x5A && reply[3] == 0x70 {
                self.mode = reply[13];
                return Ok(());
            }
        }
        Err(io("no state report"))
    }

    fn enter_direct(&mut self) -> Result<(), DeviceError> {
        self.read_state()?;
        if self.mode == 0x07 {
            return Ok(());
        }
        self.device.write(&command(0x0B, &[0x07])).map_err(io)?;
        self.mode = 0x07;
        thread::sleep(Duration::from_millis(300));
        Ok(())
    }

    fn send_colors(&mut self, colors: &[Color; LEDS]) -> Result<(), DeviceError> {
        let elapsed = self.last_frame.elapsed();
        if elapsed < Duration::from_millis(50) {
            thread::sleep(Duration::from_millis(50) - elapsed);
        }
        let mut data = [0u8; LEDS * 3];
        for (index, color) in colors.iter().enumerate() {
            data[index * 3] = color.r;
            data[index * 3 + 1] = color.g;
            data[index * 3 + 2] = color.b;
        }
        self.device.write(&command(0x11, &data)).map_err(io)?;
        self.last_frame = Instant::now();
        Ok(())
    }
}

pub struct KlipschLumina {
    descriptor: DeviceDescriptor,
    device: Mutex<Link>,
    colors: [Color; LEDS],
    direct: bool,
}

impl KlipschLumina {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 4 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        let mut link = Link {
            device,
            mode: 0xFF,
            last_frame: Instant::now() - Duration::from_millis(50),
        };
        link.read_state()?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "klipsch-promedia-lumina".into(),
                vendor: "Klipsch".into(),
                model: "Klipsch ProMedia Lumina".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: ["Left Satellite", "Right Satellite"]
                    .into_iter()
                    .enumerate()
                    .map(|(index, label)| ChannelInfo {
                        index,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: label.into(),
                        default_led_count: 6,
                        max_led_count: 6,
                        resizable: false,
                        requires_user_mapping: false,
                    })
                    .collect(),
            },
            device: Mutex::new(link),
            colors: [Color::BLACK; LEDS],
            direct: false,
        })
    }
}

impl RgbDevice for KlipschLumina {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index >= 2 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 6 {
            return Err(io("unexpected LED count"));
        }
        let start = index * 6;
        self.colors[start..start + 6].copy_from_slice(colors);
        let frame = self.colors;
        let mut device = self.device.lock().map_err(io)?;
        if !self.direct {
            device.enter_direct()?;
            self.direct = true;
        }
        device.send_colors(&frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_match_openrgb() {
        let mode = command(0x0B, &[0x07]);
        assert_eq!(&mode[1..8], &[0xA5, 0x5A, 0x70, 0x0B, 8, 0x00, 0x07]);
        let sum = mode[1..=8].iter().copied().fold(0u8, u8::wrapping_add);
        assert_eq!(sum, 0);
        let colors = command(0x11, &[1, 2, 3]);
        assert_eq!(colors[5], 10);
        assert_eq!(&colors[7..10], &[1, 2, 3]);
        let sum = colors[1..=10].iter().copied().fold(0u8, u8::wrapping_add);
        assert_eq!(sum, 0);
        assert_eq!(&state_request()[1..4], &[0xA5, 0x5A, 0x70]);
    }

    #[test]
    fn the_catalog_row_is_the_lumina() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x18B5, 0x0070, "Klipsch ProMedia Lumina")
        );
    }
}
