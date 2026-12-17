//! Corsair Hydro Platinum, Pro XT and Elite RGB coolers (USB HID, VID 1B1C).
//!
//! Protocol facts follow OpenRGB's CorsairHydroPlatinumController (GPL-2.0-or-later). Reports
//! are 64 bytes `[0x3F, seq << 3 | cmd, data(61)..., pec]`, where `seq` cycles 1..=31 and `pec`
//! is the SMBus CRC-8 (polynomial 0x07) of the 62 bytes after the 0x3F marker. Opening sends
//! three setup tables; colors go out as BGR in up to three packets of 20 LEDs (pump first,
//! then fans). Dropping the driver sends the hardware-mode tables so the cooler resumes its
//! own lighting.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

pub const DETECTOR: &str = "DetectCorsairHydroPlatinumControllers";
const PUMP_LEDS: usize = 16;
const FAN_LEDS: usize = 32;
const CMD_MAGIC_1: u8 = 0b001;
const CMD_MAGIC_2: u8 = 0b010;
const CMD_MAGIC_3: u8 = 0b011;
const CMD_LIGHTING: [u8; 3] = [0b100, 0b101, 0b110];
const PACKET_DELAY: Duration = Duration::from_millis(5);

const MAGIC_1: [u8; 61] = [
    0x01, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F,
    0x7F, 0x7F, 0x7F, 0xFF, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0xFF,
    0xFF, 0xFF, 0xFF, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
const MAGIC_2: [u8; 61] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F,
    0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F,
    0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
const MAGIC_3: [u8; 61] = [
    0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37,
    0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47,
    0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
const HARDWARE_MAGIC_1: [u8; 61] = [
    0x00, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F,
    0x7F, 0x7F, 0x7F, 0x7F, 0x09, 0x20, 0x07, 0x00, 0x0B, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0xFF,
    0xFF, 0xFF, 0xFF, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
const HARDWARE_MAGIC_2: [u8; 61] = [
    0x0A, 0x01, 0x04, 0x07, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x00, 0x01, 0x02, 0x03, 0x04,
    0x01, 0x0A, 0x07, 0x04, 0x0B, 0x0A, 0x09, 0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x00,
    0x01, 0x0A, 0x07, 0x04, 0x01, 0x0A, 0x09, 0x08, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
const HARDWARE_MAGIC_3: [u8; 61] = [
    0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x00, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C,
    0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C,
    0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];
const HARDWARE_MAGIC_4: [u8; 61] = [
    0x00, 0x00, 0xFF, 0x00, 0x4A, 0xFF, 0x00, 0x94, 0xFF, 0x00, 0xDF, 0xFF, 0x00, 0xFF, 0xAA, 0x00,
    0xFF, 0x15, 0x7F, 0x7F, 0x00, 0xFA, 0x00, 0x06, 0xDB, 0x00, 0x32, 0xD7, 0x00, 0x58, 0xF6, 0x00,
    0x76, 0x94, 0x00, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// Elite RGB models drive only the pump lights.
fn has_rgb_fans(pid: u16) -> bool {
    !matches!(pid, 0x0c35 | 0x0c36 | 0x0c37 | 0x0c40 | 0x0c41)
}

/// SMBus packet error code: CRC-8 with polynomial 0x07.
pub fn pec(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |mut crc, &b| {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
        crc
    })
}

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Corsair Hydro: {e}"))
}

/// One 65-byte report (leading report ID 0) for `cmd` with up to 61 data bytes.
pub fn report(seq: u8, cmd: u8, data: &[u8]) -> [u8; 65] {
    let mut r = [0u8; 65];
    r[1] = 0x3f;
    r[2] = (seq << 3) | cmd;
    r[3..3 + data.len().min(61)].copy_from_slice(&data[..data.len().min(61)]);
    r[64] = pec(&r[2..64]);
    r
}

/// BGR data for the lighting packets covering `leds` (at most 48).
pub fn color_packets(leds: &[Color]) -> Vec<(u8, Vec<u8>)> {
    let leds = &leds[..leds.len().min(48)];
    leds.chunks(20)
        .zip(CMD_LIGHTING)
        .map(|(chunk, cmd)| (cmd, chunk.iter().flat_map(|c| [c.b, c.g, c.r]).collect()))
        .collect()
}

pub struct CorsairHydroPlatinum {
    descriptor: DeviceDescriptor,
    handle: std::sync::Mutex<HidDevice>,
    seq: u8,
    pump: Vec<Color>,
    fans: Vec<Color>,
}

impl CorsairHydroPlatinum {
    fn next_seq(&mut self) -> u8 {
        self.seq = if self.seq < 31 { self.seq + 1 } else { 1 };
        self.seq
    }

    fn send(&mut self, cmd: u8, data: &[u8], read: bool) -> Result<(), DeviceError> {
        let seq = self.next_seq();
        let handle = self.handle.get_mut().map_err(io)?;
        handle.write(&report(seq, cmd, data)).map_err(io)?;
        if read {
            let _ = handle.read_timeout(&mut [0u8; 65], 100);
        }
        std::thread::sleep(PACKET_DELAY);
        Ok(())
    }

    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo) -> Result<Self, DeviceError> {
        let handle = info.open_device(api).map_err(io)?;
        let pid = info.product_id();
        let mut channels = vec![ChannelInfo {
            index: 0,
            default_sync_mode: DeviceSyncMode::FullDynamic,
            hardware_label: "Pump".into(),
            default_led_count: PUMP_LEDS,
            max_led_count: PUMP_LEDS,
            resizable: false,
            requires_user_mapping: false,
        }];
        if has_rgb_fans(pid) {
            channels.push(ChannelInfo {
                index: 1,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: "Fans".into(),
                default_led_count: 8,
                max_led_count: FAN_LEDS,
                resizable: true,
                requires_user_mapping: true,
            });
        }
        let mut dev = Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("corsair-hydro-{pid:04x}"),
                vendor: "Corsair".into(),
                model: info
                    .product_string()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Hydro Platinum")
                    .into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            handle: std::sync::Mutex::new(handle),
            seq: 0,
            pump: vec![Color { r: 0, g: 0, b: 0 }; PUMP_LEDS],
            fans: Vec::new(),
        };
        dev.send(CMD_MAGIC_1, &MAGIC_1, true)?;
        dev.send(CMD_MAGIC_2, &MAGIC_2, true)?;
        dev.send(CMD_MAGIC_3, &MAGIC_3, true)?;
        Ok(dev)
    }
}

impl RgbDevice for CorsairHydroPlatinum {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::AioCooler)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        match channel_index {
            0 => {
                let n = leds.len().min(PUMP_LEDS);
                self.pump[..n].copy_from_slice(&leds[..n]);
            }
            1 if self.descriptor.channels.len() > 1 => {
                self.fans = leds[..leds.len().min(FAN_LEDS)].to_vec();
            }
            _ => return Err(DeviceError::InvalidChannel(channel_index)),
        }
        let all: Vec<Color> = self.pump.iter().chain(&self.fans).copied().collect();
        for (cmd, data) in color_packets(&all) {
            self.send(cmd, &data, false)?;
        }
        Ok(())
    }
}

impl Drop for CorsairHydroPlatinum {
    fn drop(&mut self) {
        // Return lighting to the cooler's own hardware mode.
        let _ = self.send(CMD_MAGIC_2, &HARDWARE_MAGIC_2, true);
        let _ = self.send(CMD_MAGIC_3, &HARDWARE_MAGIC_3, true);
        let _ = self.send(CMD_LIGHTING[0], &HARDWARE_MAGIC_4, true);
        let _ = self.send(CMD_MAGIC_1, &HARDWARE_MAGIC_1, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pec_matches_smbus_crc8() {
        assert_eq!(pec(&[]), 0);
        assert_eq!(pec(&[0x01]), 0x07);
        assert_eq!(pec(&[0xff]), 0xf3);
        assert_eq!(pec(b"123456789"), 0xf4);
    }

    #[test]
    fn report_layout_and_sequence_bits() {
        let r = report(3, CMD_MAGIC_2, &MAGIC_2);
        assert_eq!(&r[..4], &[0, 0x3f, (3 << 3) | 0b010, 0x00]);
        assert_eq!(r[64], pec(&r[2..64]));
    }

    #[test]
    fn colors_split_into_bgr_packets_of_20() {
        let red = Color { r: 255, g: 0, b: 0 };
        let p = color_packets(&[red; 48]);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].0, 0b100);
        assert_eq!(&p[0].1[..3], &[0, 0, 255]);
        assert_eq!(p[2].1.len(), 8 * 3);
        assert!(!has_rgb_fans(0x0c35));
        assert!(has_rgb_fans(0x0c18));
    }
}
