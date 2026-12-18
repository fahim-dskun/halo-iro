//! Cooler Master CK351, CK721, CK721 LINE, and MK721, including the dongles.
//!
//! Protocol facts follow OpenRGB's CMKeyboardV3Controller (GPL-2.0-or-later, detector
//! `DetectCoolerMasterV3Keyboards`). Custom color is command `0A`. The payload starts
//! with address `00 00` and the little-endian byte length, then red, green, blue, and
//! `FF` for each transmitted LED. The CK351 sends 104 LEDs. The other boards send 71.
//! A wired report is 65 bytes with a 62-byte payload. A dongle report is 33 bytes with
//! a 20-byte payload. Byte 2 is `80` plus the packet count on the first report and the
//! packet index after that. Wired writes wait 3 ms. Dongle writes wait 20 ms. Key
//! indexes follow OpenRGB's layout edits. The keyboard saves the colors on its own, so
//! an unchanged frame is not written again.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectCoolerMasterV3Keyboards";

type Key = (u8, u8, u8);

const CK351_ANSI: &[Key] = &[
    (0, 0, 0),
    (1, 0, 2),
    (2, 0, 3),
    (3, 0, 4),
    (4, 0, 5),
    (5, 0, 6),
    (6, 0, 7),
    (7, 0, 8),
    (8, 0, 9),
    (9, 0, 10),
    (10, 0, 11),
    (11, 0, 12),
    (12, 0, 13),
    (13, 0, 14),
    (14, 0, 15),
    (15, 0, 16),
    (16, 1, 0),
    (17, 1, 1),
    (18, 1, 2),
    (19, 1, 3),
    (20, 1, 4),
    (21, 1, 5),
    (22, 1, 6),
    (23, 1, 7),
    (24, 1, 8),
    (25, 1, 9),
    (26, 1, 10),
    (27, 1, 11),
    (28, 1, 12),
    (29, 1, 13),
    (30, 1, 14),
    (31, 1, 15),
    (32, 1, 16),
    (33, 1, 17),
    (34, 1, 18),
    (35, 1, 19),
    (36, 1, 20),
    (37, 2, 0),
    (38, 2, 1),
    (39, 2, 2),
    (40, 2, 3),
    (41, 2, 4),
    (42, 2, 5),
    (43, 2, 6),
    (44, 2, 7),
    (45, 2, 8),
    (46, 2, 9),
    (47, 2, 10),
    (48, 2, 11),
    (49, 2, 12),
    (50, 2, 13),
    (51, 2, 14),
    (52, 2, 15),
    (53, 2, 16),
    (54, 2, 17),
    (55, 2, 18),
    (56, 2, 19),
    (57, 2, 20),
    (58, 3, 0),
    (59, 3, 1),
    (60, 3, 2),
    (61, 3, 3),
    (62, 3, 4),
    (63, 3, 5),
    (64, 3, 6),
    (65, 3, 7),
    (66, 3, 8),
    (67, 3, 9),
    (68, 3, 10),
    (69, 3, 11),
    (70, 3, 13),
    (71, 3, 17),
    (72, 3, 18),
    (73, 3, 19),
    (74, 4, 0),
    (75, 4, 1),
    (76, 4, 3),
    (77, 4, 4),
    (78, 4, 5),
    (79, 4, 6),
    (80, 4, 7),
    (81, 4, 8),
    (82, 4, 9),
    (83, 4, 10),
    (84, 4, 11),
    (85, 4, 12),
    (86, 4, 14),
    (87, 4, 16),
    (88, 4, 18),
    (89, 4, 19),
    (90, 4, 20),
    (91, 4, 21),
    (92, 5, 0),
    (93, 5, 1),
    (94, 5, 2),
    (95, 5, 6),
    (96, 5, 10),
    (97, 5, 11),
    (98, 5, 12),
    (99, 5, 13),
    (100, 5, 14),
    (101, 5, 15),
    (102, 5, 16),
    (103, 5, 18),
];

const CK351_ISO: &[Key] = &[
    (0, 0, 0),
    (1, 0, 2),
    (2, 0, 3),
    (3, 0, 4),
    (4, 0, 5),
    (5, 0, 6),
    (6, 0, 7),
    (7, 0, 8),
    (8, 0, 9),
    (9, 0, 10),
    (10, 0, 11),
    (11, 0, 12),
    (12, 0, 13),
    (13, 0, 14),
    (14, 0, 15),
    (15, 0, 16),
    (16, 1, 0),
    (17, 1, 1),
    (18, 1, 2),
    (19, 1, 3),
    (20, 1, 4),
    (21, 1, 5),
    (22, 1, 6),
    (23, 1, 7),
    (24, 1, 8),
    (25, 1, 9),
    (26, 1, 10),
    (27, 1, 11),
    (28, 1, 12),
    (29, 1, 13),
    (30, 1, 14),
    (31, 1, 15),
    (32, 1, 16),
    (33, 1, 17),
    (34, 1, 18),
    (35, 1, 19),
    (36, 1, 20),
    (37, 2, 0),
    (38, 2, 1),
    (39, 2, 2),
    (40, 2, 3),
    (41, 2, 4),
    (42, 2, 5),
    (43, 2, 6),
    (44, 2, 7),
    (45, 2, 8),
    (46, 2, 9),
    (47, 2, 10),
    (48, 2, 11),
    (49, 2, 12),
    (51, 2, 14),
    (52, 2, 15),
    (53, 2, 16),
    (54, 2, 17),
    (55, 2, 18),
    (56, 2, 19),
    (57, 2, 20),
    (58, 3, 0),
    (59, 3, 1),
    (60, 3, 2),
    (61, 3, 3),
    (62, 3, 4),
    (63, 3, 5),
    (64, 3, 6),
    (65, 3, 7),
    (66, 3, 8),
    (67, 3, 9),
    (68, 3, 10),
    (69, 3, 11),
    (0, 3, 12),
    (70, 3, 13),
    (71, 3, 17),
    (72, 3, 18),
    (73, 3, 19),
    (74, 4, 0),
    (75, 4, 1),
    (0, 4, 2),
    (76, 4, 3),
    (77, 4, 4),
    (78, 4, 5),
    (79, 4, 6),
    (80, 4, 7),
    (81, 4, 8),
    (82, 4, 9),
    (83, 4, 10),
    (84, 4, 11),
    (85, 4, 12),
    (86, 4, 14),
    (87, 4, 16),
    (88, 4, 18),
    (89, 4, 19),
    (90, 4, 20),
    (91, 4, 21),
    (92, 5, 0),
    (93, 5, 1),
    (94, 5, 2),
    (95, 5, 6),
    (96, 5, 10),
    (97, 5, 11),
    (98, 5, 12),
    (99, 5, 13),
    (100, 5, 14),
    (101, 5, 15),
    (102, 5, 16),
    (103, 5, 18),
];

const CK351_JIS: &[Key] = &[
    (0, 0, 0),
    (1, 0, 2),
    (2, 0, 3),
    (3, 0, 4),
    (4, 0, 5),
    (5, 0, 6),
    (6, 0, 7),
    (7, 0, 8),
    (8, 0, 9),
    (9, 0, 10),
    (10, 0, 11),
    (11, 0, 12),
    (12, 0, 13),
    (13, 0, 14),
    (14, 0, 15),
    (15, 0, 16),
    (16, 1, 0),
    (17, 1, 1),
    (18, 1, 2),
    (19, 1, 3),
    (20, 1, 4),
    (21, 1, 5),
    (22, 1, 6),
    (23, 1, 7),
    (24, 1, 8),
    (25, 1, 9),
    (26, 1, 10),
    (27, 1, 11),
    (28, 1, 12),
    (29, 1, 13),
    (30, 1, 14),
    (31, 1, 15),
    (32, 1, 16),
    (33, 1, 17),
    (34, 1, 18),
    (35, 1, 19),
    (36, 1, 20),
    (37, 2, 0),
    (38, 2, 1),
    (39, 2, 2),
    (40, 2, 3),
    (41, 2, 4),
    (42, 2, 5),
    (43, 2, 6),
    (44, 2, 7),
    (45, 2, 8),
    (46, 2, 9),
    (47, 2, 10),
    (48, 2, 11),
    (49, 2, 12),
    (50, 2, 13),
    (51, 2, 14),
    (52, 2, 15),
    (53, 2, 16),
    (54, 2, 17),
    (55, 2, 18),
    (56, 2, 19),
    (57, 2, 20),
    (58, 3, 0),
    (59, 3, 1),
    (60, 3, 2),
    (61, 3, 3),
    (62, 3, 4),
    (63, 3, 5),
    (64, 3, 6),
    (65, 3, 7),
    (66, 3, 8),
    (67, 3, 9),
    (68, 3, 10),
    (69, 3, 11),
    (0, 3, 12),
    (70, 3, 13),
    (71, 3, 17),
    (72, 3, 18),
    (73, 3, 19),
    (74, 4, 0),
    (75, 4, 1),
    (0, 4, 2),
    (76, 4, 3),
    (77, 4, 4),
    (78, 4, 5),
    (79, 4, 6),
    (80, 4, 7),
    (81, 4, 8),
    (82, 4, 9),
    (83, 4, 10),
    (84, 4, 11),
    (85, 4, 12),
    (86, 4, 14),
    (87, 4, 16),
    (88, 4, 18),
    (89, 4, 19),
    (90, 4, 20),
    (91, 4, 21),
    (92, 5, 0),
    (93, 5, 1),
    (94, 5, 2),
    (95, 5, 6),
    (96, 5, 10),
    (97, 5, 11),
    (98, 5, 12),
    (99, 5, 13),
    (100, 5, 14),
    (101, 5, 15),
    (102, 5, 16),
    (103, 5, 18),
];

const CK721_ANSI: &[Key] = &[
    (0, 0, 0),
    (1, 0, 1),
    (2, 0, 2),
    (3, 0, 3),
    (4, 0, 4),
    (5, 0, 5),
    (6, 0, 6),
    (7, 0, 7),
    (8, 0, 8),
    (9, 0, 9),
    (10, 0, 10),
    (11, 0, 11),
    (12, 0, 12),
    (13, 0, 13),
    (0, 1, 0),
    (16, 1, 1),
    (17, 1, 2),
    (18, 1, 3),
    (19, 1, 4),
    (20, 1, 5),
    (21, 1, 6),
    (22, 1, 7),
    (23, 1, 8),
    (24, 1, 9),
    (25, 1, 10),
    (26, 1, 11),
    (27, 1, 12),
    (14, 1, 15),
    (28, 1, 13),
    (30, 2, 0),
    (31, 2, 1),
    (32, 2, 2),
    (33, 2, 3),
    (34, 2, 4),
    (35, 2, 5),
    (36, 2, 6),
    (37, 2, 7),
    (38, 2, 8),
    (39, 2, 9),
    (40, 2, 10),
    (41, 2, 11),
    (29, 2, 15),
    (42, 2, 13),
    (44, 3, 0),
    (46, 3, 2),
    (47, 3, 3),
    (48, 3, 4),
    (49, 3, 5),
    (50, 3, 6),
    (51, 3, 7),
    (52, 3, 8),
    (53, 3, 9),
    (54, 3, 10),
    (55, 3, 11),
    (43, 3, 15),
    (57, 3, 13),
    (59, 4, 0),
    (60, 4, 1),
    (61, 4, 2),
    (63, 4, 6),
    (66, 4, 10),
    (68, 4, 11),
    (0, 4, 12),
    (69, 4, 13),
];

const CK721_ISO: &[Key] = &[
    (0, 0, 0),
    (1, 0, 1),
    (2, 0, 2),
    (3, 0, 3),
    (4, 0, 4),
    (5, 0, 5),
    (6, 0, 6),
    (7, 0, 7),
    (8, 0, 8),
    (9, 0, 9),
    (10, 0, 10),
    (11, 0, 11),
    (12, 0, 12),
    (13, 0, 13),
    (0, 1, 0),
    (16, 1, 1),
    (17, 1, 2),
    (18, 1, 3),
    (19, 1, 4),
    (20, 1, 5),
    (21, 1, 6),
    (22, 1, 7),
    (23, 1, 8),
    (24, 1, 9),
    (25, 1, 10),
    (26, 1, 11),
    (14, 1, 15),
    (27, 1, 12),
    (30, 2, 0),
    (31, 2, 1),
    (32, 2, 2),
    (33, 2, 3),
    (34, 2, 4),
    (35, 2, 5),
    (36, 2, 6),
    (37, 2, 7),
    (38, 2, 8),
    (39, 2, 9),
    (40, 2, 10),
    (41, 2, 11),
    (28, 2, 12),
    (29, 2, 15),
    (42, 2, 13),
    (44, 3, 0),
    (45, 3, 1),
    (46, 3, 2),
    (47, 3, 3),
    (48, 3, 4),
    (49, 3, 5),
    (50, 3, 6),
    (51, 3, 7),
    (52, 3, 8),
    (53, 3, 9),
    (54, 3, 10),
    (55, 3, 11),
    (43, 3, 15),
    (57, 3, 13),
    (59, 4, 0),
    (60, 4, 1),
    (61, 4, 2),
    (63, 4, 6),
    (66, 4, 10),
    (68, 4, 11),
    (0, 4, 12),
    (69, 4, 13),
];

const CK721_JIS: &[Key] = &[
    (0, 0, 0),
    (1, 0, 1),
    (2, 0, 2),
    (3, 0, 3),
    (4, 0, 4),
    (5, 0, 5),
    (6, 0, 6),
    (7, 0, 7),
    (8, 0, 8),
    (9, 0, 9),
    (10, 0, 10),
    (11, 0, 11),
    (12, 0, 12),
    (13, 0, 13),
    (0, 1, 0),
    (16, 1, 1),
    (17, 1, 2),
    (18, 1, 3),
    (19, 1, 4),
    (20, 1, 5),
    (21, 1, 6),
    (22, 1, 7),
    (23, 1, 8),
    (24, 1, 9),
    (25, 1, 10),
    (26, 1, 11),
    (27, 1, 12),
    (14, 1, 15),
    (28, 1, 13),
    (30, 2, 0),
    (31, 2, 1),
    (32, 2, 2),
    (33, 2, 3),
    (34, 2, 4),
    (35, 2, 5),
    (36, 2, 6),
    (37, 2, 7),
    (38, 2, 8),
    (39, 2, 9),
    (40, 2, 10),
    (41, 2, 11),
    (28, 2, 12),
    (29, 2, 15),
    (42, 2, 13),
    (44, 3, 0),
    (45, 3, 1),
    (46, 3, 2),
    (47, 3, 3),
    (48, 3, 4),
    (49, 3, 5),
    (50, 3, 6),
    (51, 3, 7),
    (52, 3, 8),
    (53, 3, 9),
    (54, 3, 10),
    (55, 3, 11),
    (43, 3, 15),
    (57, 3, 13),
    (59, 4, 0),
    (60, 4, 1),
    (61, 4, 2),
    (63, 4, 6),
    (66, 4, 10),
    (68, 4, 11),
    (0, 4, 12),
    (69, 4, 13),
];

struct Board {
    leds: usize,
    payload: usize,
    write_len: usize,
    delay_ms: u64,
    keys_ansi: &'static [Key],
    keys_iso: &'static [Key],
    keys_jis: &'static [Key],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Region {
    Ansi,
    Iso,
    Jis,
}

fn board(pid: u16) -> Option<Board> {
    let ck351 = pid == 0x014F;
    let dongle = matches!(pid, 0x0183 | 0x01C3 | 0x01F2);
    let known = ck351 || dongle || matches!(pid, 0x016D | 0x016F | 0x01EE);
    if !known {
        return None;
    }
    let (keys_ansi, keys_iso, keys_jis) = if ck351 {
        (CK351_ANSI, CK351_ISO, CK351_JIS)
    } else {
        (CK721_ANSI, CK721_ISO, CK721_JIS)
    };
    Some(Board {
        leds: if ck351 { 104 } else { 71 },
        payload: if dongle { 20 } else { 62 },
        write_len: if dongle { 33 } else { 65 },
        delay_ms: if dongle { 20 } else { 3 },
        keys_ansi,
        keys_iso,
        keys_jis,
    })
}

pub struct CoolerMasterV3Keyboard {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    keys: &'static [Key],
    positions: Vec<Point2D>,
    leds: usize,
    payload: usize,
    write_len: usize,
    delay_ms: u64,
    last: Option<Vec<Color>>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master V3 keyboard: {err}"))
}

pub(crate) fn color_packets(
    keys: &[Key],
    colors: &[Color],
    led_count: usize,
    payload: usize,
    write_len: usize,
) -> Vec<Vec<u8>> {
    let mut slots = vec![Color::BLACK; led_count];
    for (key, color) in keys.iter().zip(colors) {
        let index = usize::from(key.0);
        if index < led_count {
            slots[index] = *color;
        }
    }
    let length = led_count * 4;
    let mut data = vec![0, 0, (length & 0xFF) as u8, (length >> 8) as u8];
    for color in slots {
        data.extend_from_slice(&[color.r, color.g, color.b, 0xFF]);
    }
    let packets = data.len().div_ceil(payload).max(1);
    let mut out = Vec::with_capacity(packets);
    for index in 0..packets {
        let mut packet = vec![0u8; write_len];
        packet[1] = 0x0A;
        packet[2] = if index == 0 {
            0x80 | (packets as u8)
        } else {
            index as u8
        };
        let start = index * payload;
        let end = (start + payload).min(data.len());
        packet[3..3 + (end - start)].copy_from_slice(&data[start..end]);
        out.push(packet);
    }
    out
}

fn region_from(product: &str) -> Region {
    if product.contains("JP") {
        Region::Jis
    } else if product.contains("EU") || product.contains("ISO") {
        Region::Iso
    } else {
        Region::Ansi
    }
}

fn positions(keys: &[Key]) -> Vec<Point2D> {
    keys.iter()
        .map(|key| Point2D {
            x: f32::from(key.2),
            y: f32::from(key.1),
        })
        .collect()
}

impl CoolerMasterV3Keyboard {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let spec = board(pid).ok_or_else(|| io(format!("no V3 spec for {pid:#06x}")))?;
        let dev = info.open_device(api).map_err(io)?;
        let product = info.product_string().unwrap_or("");
        let keys = match region_from(product) {
            Region::Ansi => spec.keys_ansi,
            Region::Iso => spec.keys_iso,
            Region::Jis => spec.keys_jis,
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("cm-v3-{pid:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: keys.len(),
                    max_led_count: keys.len(),
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            keys,
            positions: positions(keys),
            leds: spec.leds,
            payload: spec.payload,
            write_len: spec.write_len,
            delay_ms: spec.delay_ms,
            last: None,
        })
    }
}

impl RgbDevice for CoolerMasterV3Keyboard {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn reported_led_count(&self, _info: &ChannelInfo) -> Option<usize> {
        Some(self.keys.len())
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        if self.last.as_deref() == Some(leds) {
            return Ok(());
        }
        let packets = color_packets(self.keys, leds, self.leds, self.payload, self.write_len);
        let dev = self.dev.get_mut().map_err(io)?;
        for packet in &packets {
            dev.write(packet).map_err(|err| {
                DeviceError::TransientIo(format!("Cooler Master V3 keyboard: {err}"))
            })?;
            thread::sleep(Duration::from_millis(self.delay_ms));
        }
        self.last = Some(leds.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_a_keyboard() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 7);
        for row in rows {
            assert!(board(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
    }

    #[test]
    fn custom_rgb_header_and_dongle_size() {
        assert_eq!(CK351_ANSI.len(), 104);
        assert_eq!(CK721_ANSI.len(), 64);
        assert!(CK351_ANSI.iter().all(|key| usize::from(key.0) < 104));
        assert!(CK721_ANSI.iter().all(|key| usize::from(key.0) < 71));
        let wired = color_packets(&[(0, 0, 0)], &[Color { r: 9, g: 8, b: 7 }], 104, 62, 65);
        assert_eq!(wired[0].len(), 65);
        assert_eq!(
            &wired[0][1..11],
            &[0x0A, 0x80 | 7, 0x00, 0x00, 0xA0, 0x01, 9, 8, 7, 0xFF]
        );
        let dongle = color_packets(&[(0, 0, 0)], &[Color { r: 1, g: 2, b: 3 }], 71, 20, 33);
        assert_eq!(dongle[0].len(), 33);
        assert_eq!(dongle[0][2], 0x80 | 15);
        assert_eq!(&dongle[0][3..11], &[0x00, 0x00, 0x1C, 0x01, 1, 2, 3, 0xFF]);
        assert_eq!(board(0x0183).unwrap().delay_ms, 20);
        assert_eq!(board(0x014F).unwrap().leds, 104);
    }
}
