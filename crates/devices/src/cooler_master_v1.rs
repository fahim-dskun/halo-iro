//! Cooler Master MasterKeys Pro L, Pro S, and Pro L White.
//!
//! Protocol facts follow OpenRGB's CMKeyboardV1Controller (GPL-2.0-or-later, detector
//! `DetectCoolerMasterV1Keyboards`). Reports are 65 bytes and the unused tail is `0`.
//! Manual control is `41 02`. Each frame is eight reports, `C0 02` plus the pair index
//! (`0`, `2`, ... `14`) and 16 red-green-blue colors. Key indexes come from the same
//! layout edits OpenRGB applies, including the four Pro L keys inserted on the top
//! row. The firmware string at byte 4 of the `01 02` reply starts with `1` (ANSI),
//! `2` (ISO), or `3` (JIS). A product name containing `EU` or `JP` wins over that
//! digit. The keyboard saves the colors on its own, so an unchanged frame is not
//! written again. The Pro L White uses the Pro S map, which is what OpenRGB ships.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCoolerMasterV1Keyboards";

const PACKET: usize = 65;
const SLOTS: usize = 128;

type Key = (u8, u8, u8);

const MK_PRO_L_ANSI: &[Key] = &[
    (11, 0, 0),
    (22, 0, 2),
    (30, 0, 3),
    (25, 0, 4),
    (27, 0, 5),
    (7, 0, 6),
    (51, 0, 7),
    (57, 0, 8),
    (62, 0, 9),
    (86, 0, 10),
    (87, 0, 11),
    (83, 0, 12),
    (85, 0, 13),
    (79, 0, 14),
    (72, 0, 15),
    (0, 0, 16),
    (101, 0, 17),
    (109, 0, 18),
    (117, 0, 19),
    (119, 0, 20),
    (14, 1, 0),
    (15, 1, 1),
    (23, 1, 2),
    (31, 1, 3),
    (39, 1, 4),
    (38, 1, 5),
    (46, 1, 6),
    (47, 1, 7),
    (55, 1, 8),
    (63, 1, 9),
    (71, 1, 10),
    (70, 1, 11),
    (54, 1, 12),
    (81, 1, 13),
    (3, 1, 14),
    (1, 1, 15),
    (2, 1, 16),
    (100, 1, 17),
    (108, 1, 18),
    (116, 1, 19),
    (118, 1, 20),
    (9, 2, 0),
    (8, 2, 1),
    (16, 2, 2),
    (24, 2, 3),
    (32, 2, 4),
    (33, 2, 5),
    (41, 2, 6),
    (40, 2, 7),
    (48, 2, 8),
    (56, 2, 9),
    (64, 2, 10),
    (65, 2, 11),
    (49, 2, 12),
    (82, 2, 13),
    (94, 2, 14),
    (92, 2, 15),
    (88, 2, 16),
    (96, 2, 17),
    (104, 2, 18),
    (112, 2, 19),
    (110, 2, 20),
    (17, 3, 0),
    (10, 3, 1),
    (18, 3, 2),
    (26, 3, 3),
    (34, 3, 4),
    (35, 3, 5),
    (43, 3, 6),
    (42, 3, 7),
    (50, 3, 8),
    (58, 3, 9),
    (66, 3, 10),
    (67, 3, 11),
    (84, 3, 13),
    (97, 3, 17),
    (105, 3, 18),
    (113, 3, 19),
    (73, 4, 0),
    (12, 4, 2),
    (20, 4, 3),
    (28, 4, 4),
    (36, 4, 5),
    (37, 4, 6),
    (45, 4, 7),
    (44, 4, 8),
    (52, 4, 9),
    (60, 4, 10),
    (69, 4, 11),
    (74, 4, 13),
    (80, 4, 15),
    (98, 4, 17),
    (106, 4, 18),
    (114, 4, 19),
    (111, 4, 20),
    (6, 5, 0),
    (90, 5, 1),
    (75, 5, 2),
    (91, 5, 6),
    (77, 5, 10),
    (78, 5, 11),
    (61, 5, 12),
    (4, 5, 13),
    (95, 5, 14),
    (93, 5, 15),
    (5, 5, 16),
    (107, 5, 18),
    (115, 5, 19),
];

const MK_PRO_L_ISO: &[Key] = &[
    (11, 0, 0),
    (22, 0, 2),
    (30, 0, 3),
    (25, 0, 4),
    (27, 0, 5),
    (7, 0, 6),
    (51, 0, 7),
    (57, 0, 8),
    (62, 0, 9),
    (86, 0, 10),
    (87, 0, 11),
    (83, 0, 12),
    (85, 0, 13),
    (79, 0, 14),
    (72, 0, 15),
    (0, 0, 16),
    (101, 0, 17),
    (109, 0, 18),
    (117, 0, 19),
    (119, 0, 20),
    (14, 1, 0),
    (15, 1, 1),
    (23, 1, 2),
    (31, 1, 3),
    (39, 1, 4),
    (38, 1, 5),
    (46, 1, 6),
    (47, 1, 7),
    (55, 1, 8),
    (63, 1, 9),
    (71, 1, 10),
    (70, 1, 11),
    (54, 1, 12),
    (81, 1, 13),
    (3, 1, 14),
    (1, 1, 15),
    (2, 1, 16),
    (100, 1, 17),
    (108, 1, 18),
    (116, 1, 19),
    (118, 1, 20),
    (9, 2, 0),
    (8, 2, 1),
    (16, 2, 2),
    (24, 2, 3),
    (32, 2, 4),
    (33, 2, 5),
    (41, 2, 6),
    (40, 2, 7),
    (48, 2, 8),
    (56, 2, 9),
    (64, 2, 10),
    (65, 2, 11),
    (49, 2, 12),
    (94, 2, 14),
    (92, 2, 15),
    (88, 2, 16),
    (96, 2, 17),
    (104, 2, 18),
    (112, 2, 19),
    (110, 2, 20),
    (17, 3, 0),
    (10, 3, 1),
    (18, 3, 2),
    (26, 3, 3),
    (34, 3, 4),
    (35, 3, 5),
    (43, 3, 6),
    (42, 3, 7),
    (50, 3, 8),
    (58, 3, 9),
    (66, 3, 10),
    (67, 3, 11),
    (68, 3, 12),
    (84, 3, 13),
    (97, 3, 17),
    (105, 3, 18),
    (113, 3, 19),
    (73, 4, 0),
    (19, 4, 1),
    (12, 4, 2),
    (20, 4, 3),
    (28, 4, 4),
    (36, 4, 5),
    (37, 4, 6),
    (45, 4, 7),
    (44, 4, 8),
    (52, 4, 9),
    (60, 4, 10),
    (69, 4, 11),
    (74, 4, 13),
    (80, 4, 15),
    (98, 4, 17),
    (106, 4, 18),
    (114, 4, 19),
    (111, 4, 20),
    (6, 5, 0),
    (90, 5, 1),
    (75, 5, 2),
    (91, 5, 6),
    (77, 5, 10),
    (78, 5, 11),
    (61, 5, 12),
    (4, 5, 13),
    (95, 5, 14),
    (93, 5, 15),
    (5, 5, 16),
    (107, 5, 18),
    (115, 5, 19),
];

const MK_PRO_L_JIS: &[Key] = &[
    (11, 0, 0),
    (22, 0, 2),
    (30, 0, 3),
    (25, 0, 4),
    (27, 0, 5),
    (7, 0, 6),
    (51, 0, 7),
    (57, 0, 8),
    (62, 0, 9),
    (86, 0, 10),
    (87, 0, 11),
    (83, 0, 12),
    (85, 0, 13),
    (79, 0, 14),
    (72, 0, 15),
    (0, 0, 16),
    (101, 0, 17),
    (109, 0, 18),
    (117, 0, 19),
    (119, 0, 20),
    (14, 1, 0),
    (15, 1, 1),
    (23, 1, 2),
    (31, 1, 3),
    (39, 1, 4),
    (38, 1, 5),
    (46, 1, 6),
    (47, 1, 7),
    (55, 1, 8),
    (63, 1, 9),
    (71, 1, 10),
    (70, 1, 11),
    (54, 1, 12),
    (81, 1, 13),
    (3, 1, 14),
    (1, 1, 15),
    (2, 1, 16),
    (100, 1, 17),
    (108, 1, 18),
    (116, 1, 19),
    (118, 1, 20),
    (9, 2, 0),
    (8, 2, 1),
    (16, 2, 2),
    (24, 2, 3),
    (32, 2, 4),
    (33, 2, 5),
    (41, 2, 6),
    (40, 2, 7),
    (48, 2, 8),
    (56, 2, 9),
    (64, 2, 10),
    (65, 2, 11),
    (49, 2, 12),
    (82, 2, 13),
    (94, 2, 14),
    (92, 2, 15),
    (88, 2, 16),
    (96, 2, 17),
    (104, 2, 18),
    (112, 2, 19),
    (110, 2, 20),
    (17, 3, 0),
    (10, 3, 1),
    (18, 3, 2),
    (26, 3, 3),
    (34, 3, 4),
    (35, 3, 5),
    (43, 3, 6),
    (42, 3, 7),
    (50, 3, 8),
    (58, 3, 9),
    (66, 3, 10),
    (67, 3, 11),
    (68, 3, 12),
    (84, 3, 13),
    (97, 3, 17),
    (105, 3, 18),
    (113, 3, 19),
    (73, 4, 0),
    (19, 4, 1),
    (12, 4, 2),
    (20, 4, 3),
    (28, 4, 4),
    (36, 4, 5),
    (37, 4, 6),
    (45, 4, 7),
    (44, 4, 8),
    (52, 4, 9),
    (60, 4, 10),
    (69, 4, 11),
    (74, 4, 13),
    (80, 4, 15),
    (98, 4, 17),
    (106, 4, 18),
    (114, 4, 19),
    (111, 4, 20),
    (6, 5, 0),
    (90, 5, 1),
    (75, 5, 2),
    (91, 5, 6),
    (77, 5, 10),
    (78, 5, 11),
    (61, 5, 12),
    (4, 5, 13),
    (95, 5, 14),
    (93, 5, 15),
    (5, 5, 16),
    (107, 5, 18),
    (115, 5, 19),
];

const MK_PRO_S_ANSI: &[Key] = &[
    (96, 0, 0),
    (97, 0, 2),
    (98, 0, 3),
    (99, 0, 4),
    (104, 0, 5),
    (105, 0, 6),
    (106, 0, 7),
    (112, 0, 8),
    (113, 0, 9),
    (114, 0, 10),
    (67, 0, 11),
    (68, 0, 12),
    (69, 0, 13),
    (102, 0, 14),
    (103, 0, 15),
    (107, 0, 16),
    (0, 1, 0),
    (1, 1, 1),
    (8, 1, 2),
    (9, 1, 3),
    (16, 1, 4),
    (17, 1, 5),
    (24, 1, 6),
    (25, 1, 7),
    (32, 1, 8),
    (33, 1, 9),
    (40, 1, 10),
    (41, 1, 11),
    (48, 1, 12),
    (49, 1, 13),
    (56, 1, 14),
    (57, 1, 15),
    (64, 1, 16),
    (2, 2, 0),
    (3, 2, 1),
    (10, 2, 2),
    (11, 2, 3),
    (18, 2, 4),
    (19, 2, 5),
    (26, 2, 6),
    (27, 2, 7),
    (34, 2, 8),
    (35, 2, 9),
    (42, 2, 10),
    (43, 2, 11),
    (50, 2, 12),
    (51, 2, 13),
    (58, 2, 14),
    (59, 2, 15),
    (66, 2, 16),
    (4, 3, 0),
    (5, 3, 1),
    (12, 3, 2),
    (13, 3, 3),
    (20, 3, 4),
    (21, 3, 5),
    (28, 3, 6),
    (29, 3, 7),
    (36, 3, 8),
    (37, 3, 9),
    (44, 3, 10),
    (45, 3, 11),
    (52, 3, 13),
    (6, 4, 0),
    (7, 4, 2),
    (14, 4, 3),
    (15, 4, 4),
    (22, 4, 5),
    (23, 4, 6),
    (30, 4, 7),
    (31, 4, 8),
    (38, 4, 9),
    (39, 4, 10),
    (46, 4, 11),
    (47, 4, 13),
    (61, 4, 15),
    (91, 5, 0),
    (90, 5, 1),
    (92, 5, 2),
    (93, 5, 6),
    (94, 5, 10),
    (60, 5, 11),
    (95, 5, 12),
    (54, 5, 13),
    (63, 5, 14),
    (62, 5, 15),
    (70, 5, 16),
];

const MK_PRO_S_ISO: &[Key] = &[
    (96, 0, 0),
    (97, 0, 2),
    (98, 0, 3),
    (99, 0, 4),
    (104, 0, 5),
    (105, 0, 6),
    (106, 0, 7),
    (112, 0, 8),
    (113, 0, 9),
    (114, 0, 10),
    (67, 0, 11),
    (68, 0, 12),
    (69, 0, 13),
    (102, 0, 14),
    (103, 0, 15),
    (107, 0, 16),
    (0, 1, 0),
    (1, 1, 1),
    (8, 1, 2),
    (9, 1, 3),
    (16, 1, 4),
    (17, 1, 5),
    (24, 1, 6),
    (25, 1, 7),
    (32, 1, 8),
    (33, 1, 9),
    (40, 1, 10),
    (41, 1, 11),
    (48, 1, 12),
    (49, 1, 13),
    (56, 1, 14),
    (57, 1, 15),
    (64, 1, 16),
    (2, 2, 0),
    (3, 2, 1),
    (10, 2, 2),
    (11, 2, 3),
    (18, 2, 4),
    (19, 2, 5),
    (26, 2, 6),
    (27, 2, 7),
    (34, 2, 8),
    (35, 2, 9),
    (42, 2, 10),
    (43, 2, 11),
    (50, 2, 12),
    (58, 2, 14),
    (59, 2, 15),
    (66, 2, 16),
    (4, 3, 0),
    (5, 3, 1),
    (12, 3, 2),
    (13, 3, 3),
    (20, 3, 4),
    (21, 3, 5),
    (28, 3, 6),
    (29, 3, 7),
    (36, 3, 8),
    (37, 3, 9),
    (44, 3, 10),
    (45, 3, 11),
    (89, 3, 12),
    (52, 3, 13),
    (6, 4, 0),
    (100, 4, 1),
    (7, 4, 2),
    (14, 4, 3),
    (15, 4, 4),
    (22, 4, 5),
    (23, 4, 6),
    (30, 4, 7),
    (31, 4, 8),
    (38, 4, 9),
    (39, 4, 10),
    (46, 4, 11),
    (47, 4, 13),
    (61, 4, 15),
    (91, 5, 0),
    (90, 5, 1),
    (92, 5, 2),
    (93, 5, 6),
    (94, 5, 10),
    (60, 5, 11),
    (95, 5, 12),
    (54, 5, 13),
    (63, 5, 14),
    (62, 5, 15),
    (70, 5, 16),
];

const MK_PRO_S_JIS: &[Key] = &[
    (96, 0, 0),
    (97, 0, 2),
    (98, 0, 3),
    (99, 0, 4),
    (104, 0, 5),
    (105, 0, 6),
    (106, 0, 7),
    (112, 0, 8),
    (113, 0, 9),
    (114, 0, 10),
    (67, 0, 11),
    (68, 0, 12),
    (69, 0, 13),
    (102, 0, 14),
    (103, 0, 15),
    (107, 0, 16),
    (0, 1, 0),
    (1, 1, 1),
    (8, 1, 2),
    (9, 1, 3),
    (16, 1, 4),
    (17, 1, 5),
    (24, 1, 6),
    (25, 1, 7),
    (32, 1, 8),
    (33, 1, 9),
    (40, 1, 10),
    (41, 1, 11),
    (48, 1, 12),
    (49, 1, 13),
    (56, 1, 14),
    (57, 1, 15),
    (64, 1, 16),
    (2, 2, 0),
    (3, 2, 1),
    (10, 2, 2),
    (11, 2, 3),
    (18, 2, 4),
    (19, 2, 5),
    (26, 2, 6),
    (27, 2, 7),
    (34, 2, 8),
    (35, 2, 9),
    (42, 2, 10),
    (43, 2, 11),
    (50, 2, 12),
    (51, 2, 13),
    (58, 2, 14),
    (59, 2, 15),
    (66, 2, 16),
    (4, 3, 0),
    (5, 3, 1),
    (12, 3, 2),
    (13, 3, 3),
    (20, 3, 4),
    (21, 3, 5),
    (28, 3, 6),
    (29, 3, 7),
    (36, 3, 8),
    (37, 3, 9),
    (44, 3, 10),
    (45, 3, 11),
    (89, 3, 12),
    (52, 3, 13),
    (6, 4, 0),
    (100, 4, 1),
    (7, 4, 2),
    (14, 4, 3),
    (15, 4, 4),
    (22, 4, 5),
    (23, 4, 6),
    (30, 4, 7),
    (31, 4, 8),
    (38, 4, 9),
    (39, 4, 10),
    (46, 4, 11),
    (47, 4, 13),
    (61, 4, 15),
    (91, 5, 0),
    (90, 5, 1),
    (92, 5, 2),
    (93, 5, 6),
    (94, 5, 10),
    (60, 5, 11),
    (95, 5, 12),
    (54, 5, 13),
    (63, 5, 14),
    (62, 5, 15),
    (70, 5, 16),
];

struct Spec {
    ansi: &'static [Key],
    iso: &'static [Key],
    jis: &'static [Key],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    Ansi,
    Iso,
    Jis,
}

fn spec(pid: u16) -> Option<Spec> {
    match pid {
        0x003B => Some(Spec {
            ansi: MK_PRO_L_ANSI,
            iso: MK_PRO_L_ISO,
            jis: MK_PRO_L_JIS,
        }),
        0x003C | 0x0047 => Some(Spec {
            ansi: MK_PRO_S_ANSI,
            iso: MK_PRO_S_ISO,
            jis: MK_PRO_S_JIS,
        }),
        _ => None,
    }
}

pub struct CoolerMasterV1Keyboard {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    keys: &'static [Key],
    positions: Vec<Point2D>,
    last: Option<Vec<Color>>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master V1 keyboard: {err}"))
}

pub(crate) fn manual_packet() -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[1] = 0x41;
    packet[2] = 0x02;
    packet
}

pub(crate) fn color_packets(keys: &[Key], leds: &[Color]) -> [[u8; PACKET]; 8] {
    let mut slots = [Color::BLACK; SLOTS];
    for (key, color) in keys.iter().zip(leds) {
        let index = usize::from(key.0);
        if index < SLOTS {
            slots[index] = *color;
        }
    }
    let mut packets = [[0u8; PACKET]; 8];
    for (packet_index, packet) in packets.iter_mut().enumerate() {
        packet[1] = 0xC0;
        packet[2] = 0x02;
        packet[3] = (packet_index * 2) as u8;
        for led in 0..16 {
            let color = slots[packet_index * 16 + led];
            let at = 5 + led * 3;
            packet[at] = color.r;
            packet[at + 1] = color.g;
            packet[at + 2] = color.b;
        }
    }
    packets
}

fn region_from(product: &str, firmware: &str) -> Region {
    if product.contains("JP") {
        Region::Jis
    } else if product.contains("EU") {
        Region::Iso
    } else {
        match firmware.as_bytes().first().copied() {
            Some(b'3') => Region::Jis,
            Some(b'2') => Region::Iso,
            _ => Region::Ansi,
        }
    }
}

fn exchange(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<Vec<u8>, DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Cooler Master V1 keyboard: {err}")))?;
    let mut reply = [0u8; PACKET];
    let read = dev.read_timeout(&mut reply, 250).unwrap_or(0);
    Ok(reply[..read].to_vec())
}

fn firmware_version(dev: &HidDevice) -> String {
    let mut mode = [0u8; PACKET];
    mode[1] = 0x41;
    let mut query = [0u8; PACKET];
    query[1] = 0x01;
    query[2] = 0x02;
    if exchange(dev, &mode).is_err() {
        return String::new();
    }
    let Ok(reply) = exchange(dev, &query) else {
        return String::new();
    };
    if reply.len() <= 4 {
        return String::new();
    }
    let end = reply[4..]
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(reply.len() - 4);
    String::from_utf8_lossy(&reply[4..4 + end]).into_owned()
}

fn positions(keys: &[Key]) -> Vec<Point2D> {
    keys.iter()
        .map(|key| Point2D {
            x: f32::from(key.2),
            y: f32::from(key.1),
        })
        .collect()
}

impl CoolerMasterV1Keyboard {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let spec = spec(pid).ok_or_else(|| io(format!("no V1 spec for {pid:#06x}")))?;
        let dev = info.open_device(api).map_err(io)?;
        let firmware = firmware_version(&dev);
        let product = info.product_string().unwrap_or("");
        let keys = match region_from(product, &firmware) {
            Region::Ansi => spec.ansi,
            Region::Iso => spec.iso,
            Region::Jis => spec.jis,
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("cm-v1-{pid:04x}"),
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
            last: None,
        })
    }
}

impl RgbDevice for CoolerMasterV1Keyboard {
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
        let dev = self.dev.get_mut().map_err(io)?;
        exchange(dev, &manual_packet())?;
        for packet in color_packets(self.keys, leds) {
            exchange(dev, &packet)?;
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
        assert_eq!(rows.len(), 3);
        for row in rows {
            assert!(spec(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
    }

    #[test]
    fn layouts_and_the_first_color_slot() {
        assert_eq!(MK_PRO_L_ANSI.len(), 108);
        assert_eq!(MK_PRO_L_ISO.len(), 109);
        assert_eq!(MK_PRO_S_ANSI.len(), 87);
        assert!(MK_PRO_L_ANSI.contains(&(101, 0, 17)));
        assert!(MK_PRO_L_ANSI.iter().all(|key| key.0 < SLOTS as u8));
        let packets = color_packets(&[(0, 0, 0)], &[Color { r: 9, g: 8, b: 7 }]);
        assert_eq!(&packets[0][1..8], &[0xC0, 0x02, 0x00, 0x00, 9, 8, 7]);
        assert_eq!(packets[1][3], 2);
        assert_eq!(packets[7][3], 14);
        assert_eq!(&manual_packet()[..3], &[0x00, 0x41, 0x02]);
        assert_eq!(region_from("MasterKeys Pro L EU", "1.2.1"), Region::Iso);
        assert_eq!(region_from("MasterKeys Pro S", "3.2.1"), Region::Jis);
        assert_eq!(region_from("MasterKeys Pro S", "1.2.1"), Region::Ansi);
    }
}
