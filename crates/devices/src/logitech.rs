//! Logitech G product families that are not the Lightspeed virtual-device driver.
//!
//! Packet layouts follow OpenRGB (GPL-2.0-or-later). Reports are HID++ long messages
//! (`0x11`, 20 bytes) except the G600 and the X56, which use feature reports.
//! The G213, Lightsync mice, G203 Lightsync, G815, and G915 store the color themselves
//! (`@save :robot:`), so an unchanged frame is not written again. The X56 can store its
//! color (`@save :white_check_mark:`); the save report is not sent. The G600 and G933
//! do not store the color.
//!
//! `DetectLogitechHIDPP20` and `DetectLogitechLightspeedReceiver` stay uncovered. The
//! first is a generic probe of every unmatched Logitech HID device, and the second
//! enumerates whatever is paired to the receiver.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::collections::BTreeMap;
use std::sync::Mutex;

pub const G213: &str = "DetectLogitechKeyboardG213";
pub const G815: &str = "DetectLogitechKeyboardG815";
pub const G915: &str = "DetectLogitechKeyboardG915";
pub const G915_WIRED: &str = "DetectLogitechKeyboardG915Wired";
pub const G915_RECEIVER2: &str = "DetectLogitechKeyboardG915Receiver2";
pub const G203: &str = "DetectLogitechMouseG203";
pub const G203L: &str = "DetectLogitechMouseG203L";
pub const G303: &str = "DetectLogitechMouseG303";
pub const G403: &str = "DetectLogitechMouseG403";
pub const GPRO: &str = "DetectLogitechMouseGPRO";
pub const G600: &str = "DetectLogitechMouseG600";
pub const G933: &str = "DetectLogitechG933";
pub const X56: &str = "DetectLogitechX56";

pub fn handles(detector: &str) -> bool {
    kind_of(detector).is_some()
}

#[derive(Clone, Copy)]
enum Kind {
    G213,
    /// Lightsync mice. `function` is `0x3A` except the G Pro, which is `0x3C`.
    Lightsync {
        zones: usize,
        function: u8,
    },
    G203L,
    G600,
    G933,
    X56,
    G815,
    G915 {
        tkl: bool,
        wired: bool,
    },
}

fn kind_of(detector: &str) -> Option<Kind> {
    Some(match detector {
        G213 => Kind::G213,
        G815 => Kind::G815,
        G915 | G915_WIRED | G915_RECEIVER2 => Kind::G915 {
            tkl: false,
            wired: false,
        },
        G203 => Kind::Lightsync {
            zones: 1,
            function: 0x3A,
        },
        G303 | G403 => Kind::Lightsync {
            zones: 2,
            function: 0x3A,
        },
        GPRO => Kind::Lightsync {
            zones: 1,
            function: 0x3C,
        },
        G203L => Kind::G203L,
        G600 => Kind::G600,
        G933 => Kind::G933,
        X56 => Kind::X56,
        _ => return None,
    })
}

fn pids(detector: &str) -> &'static [u16] {
    match detector {
        G213 => &[0xC336],
        G815 => &[0xC232, 0xC33F],
        G915 => &[0xC541, 0xC545],
        G915_WIRED => &[0xC33E, 0xC343],
        G915_RECEIVER2 => &[0xC547],
        G203 => &[0xC084],
        G203L => &[0xC092, 0xC09D],
        G303 => &[0xC080],
        G403 => &[0xC08F],
        GPRO => &[0xC085, 0xC08C],
        G600 => &[0xC24A],
        G933 => &[0x0A5B],
        X56 => &[0x2221, 0xA221],
        _ => &[],
    }
}

fn led_count(kind: Kind) -> usize {
    match kind {
        Kind::G213 => 5,
        Kind::Lightsync { zones, .. } => zones,
        Kind::G203L => 3,
        Kind::G600 | Kind::X56 => 1,
        Kind::G933 => 2,
        Kind::G815 => G815_WIRE.len(),
        Kind::G915 { tkl: true, .. } => 95,
        Kind::G915 { tkl: false, .. } => G915_WIRE.len(),
    }
}

fn category(kind: Kind) -> DeviceCategory {
    match kind {
        Kind::G213 | Kind::G815 | Kind::G915 { .. } => DeviceCategory::Keyboard,
        Kind::G933 => DeviceCategory::Headset,
        Kind::X56 => DeviceCategory::Other,
        _ => DeviceCategory::Mouse,
    }
}

fn sync_mode(kind: Kind) -> DeviceSyncMode {
    match kind {
        Kind::G600 | Kind::G933 => DeviceSyncMode::FullDynamic,
        _ => DeviceSyncMode::StaticOnly,
    }
}

fn color_key(color: Color) -> u32 {
    u32::from(color.r) | (u32::from(color.g) << 8) | (u32::from(color.b) << 16)
}

fn color_from_key(key: u32) -> Color {
    Color::new(key as u8, (key >> 8) as u8, (key >> 16) as u8)
}

/// Wire index of each G813/G815 key after OpenRGB's zone adjustment. 117 keys.
const G815_WIRE: &[u8] = &[
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10,
    0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20,
    0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30,
    0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40,
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50,
    0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60,
    0x61, 0x62, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x6F, 0x9E, 0x9B, 0x9D, 0x9C, 0xD2, 0x99,
    0xB4, 0xB5, 0xB6, 0xB7, 0xB8,
];

/// Wire index of each G915 key. The TKL uses the first 95.
const G915_WIRE: &[u8] = &[
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10,
    0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20,
    0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30,
    0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40,
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x61,
    0x62, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x6F, 0x9E, 0x9B, 0x9D, 0x9C, 0xD2, 0x99, 0x50,
    0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60,
    0xB4, 0xB5, 0xB6, 0xB7, 0xB8,
];

fn groups(colors: &[Color], wires: &[u8]) -> BTreeMap<u32, Vec<u8>> {
    let mut grouped: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    for (index, &wire) in wires.iter().enumerate() {
        let color = colors.get(index).copied().unwrap_or(Color::BLACK);
        grouped.entry(color_key(color)).or_default().push(wire);
    }
    grouped
}

const NA: u32 = u32::MAX;

/// OpenRGB's G815 matrix. Cell value is the LED index.
const G815_MATRIX: &[&[u32]] = &[
    &[
        110, NA, NA, NA, NA, NA, NA, NA, NA, NA, 111, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA,
        NA, NA, NA, NA, NA,
    ],
    &[
        NA, NA, 37, NA, 54, 55, 56, 57, NA, 58, 59, 60, 61, NA, 62, 63, 64, 65, NA, 66, 67, 68, NA,
        106, 107, 108, 109,
    ],
    &[
        112, NA, 49, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, NA, 41, 42, 38, NA, NA, 69, 70, 71,
        NA, 79, 80, 81, 82,
    ],
    &[
        113, NA, 39, NA, 16, 22, 4, 17, NA, 19, 24, 20, 8, 14, 15, 43, 44, 45, NA, 72, 73, 74, NA,
        91, 92, 93, 83,
    ],
    &[
        114, NA, 53, NA, 0, 18, 3, 5, NA, 6, 7, 9, 10, 11, 47, 48, 46, 36, NA, NA, NA, NA, NA, 88,
        89, 90, NA,
    ],
    &[
        115, NA, 99, 96, 25, 23, 2, 21, NA, 1, NA, 13, 12, 50, 51, 52, 103, NA, NA, NA, 78, NA, NA,
        85, 86, 87, 84,
    ],
    &[
        116, NA, 98, 101, 100, NA, NA, NA, NA, 40, NA, NA, NA, NA, 104, 105, 97, 102, NA, 76, 77,
        75, NA, 94, NA, 95, NA,
    ],
];

const G915_MATRIX: &[&[u32]] = &[
    &[
        93, NA, NA, NA, NA, NA, NA, NA, NA, NA, 94, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA,
        NA, NA, NA, NA,
    ],
    &[
        NA, NA, 37, NA, 54, 55, 56, 57, NA, 58, 59, 60, 61, NA, 62, 63, 64, 65, NA, 66, 67, 68, NA,
        89, 90, 91, 92,
    ],
    &[
        112, NA, 49, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, NA, 41, 42, 38, NA, NA, 69, 70, 71,
        NA, 95, 96, 97, 98,
    ],
    &[
        113, NA, 39, NA, 16, 22, 4, 17, NA, 19, 24, 20, 8, 14, 15, 43, 44, 45, NA, 72, 73, 74, NA,
        107, 108, 109, 99,
    ],
    &[
        114, NA, 53, NA, 0, 18, 3, 5, NA, 6, 7, 9, 10, 11, 47, 48, 46, 36, NA, NA, NA, NA, NA, 104,
        105, 106, NA,
    ],
    &[
        115, NA, 82, 79, 25, 23, 2, 21, NA, 1, NA, 13, 12, 50, 51, 52, 86, NA, NA, NA, 78, NA, NA,
        101, 102, 103, 100,
    ],
    &[
        116, NA, 81, 84, 83, NA, NA, NA, NA, 40, NA, NA, NA, NA, 87, 88, 80, 85, NA, 76, 77, 75,
        NA, 110, NA, 111, NA,
    ],
];

const G915_TKL_MATRIX: &[&[u32]] = &[
    &[
        93, NA, NA, NA, NA, 94, NA, NA, NA, NA, NA, NA, 89, 90, 91, 92, NA, NA, NA, NA,
    ],
    &[
        37, NA, 54, 55, 56, 57, NA, 58, 59, 60, 61, NA, 62, 63, 64, 65, NA, 66, 67, 68,
    ],
    &[
        49, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, NA, 41, 42, 38, NA, NA, 69, 70, 71,
    ],
    &[
        39, NA, 16, 22, 4, 17, NA, 19, 24, 20, 8, 14, 15, 43, 44, 45, NA, 72, 73, 74,
    ],
    &[
        53, NA, 0, 18, 3, 5, NA, 6, 7, 9, 10, 11, 47, 48, 46, 36, NA, NA, NA, NA,
    ],
    &[
        82, 79, 25, 23, 2, 21, NA, 1, NA, 13, 12, 50, 51, 52, 86, NA, NA, NA, 78, NA,
    ],
    &[
        81, 84, 83, NA, NA, NA, NA, 40, NA, NA, NA, NA, 87, 88, 80, 85, NA, 76, 77, 75,
    ],
];

fn from_matrix(matrix: &[&[u32]], count: usize) -> Vec<Point2D> {
    let rows = matrix.len() as f32;
    let cols = matrix.first().map(|row| row.len()).unwrap_or(1) as f32;
    let mut points = vec![Point2D { x: 0.5, y: 0.5 }; count];
    for (row, cells) in matrix.iter().enumerate() {
        for (col, &led) in cells.iter().enumerate() {
            if led != NA && (led as usize) < count {
                points[led as usize] = Point2D {
                    x: (col as f32 + 0.5) / cols,
                    y: (row as f32 + 0.5) / rows,
                };
            }
        }
    }
    points
}

fn layout(kind: Kind) -> Vec<Point2D> {
    match kind {
        Kind::G213 => (0..5)
            .map(|index| Point2D {
                x: (index as f32 + 0.5) / 5.0,
                y: 0.5,
            })
            .collect(),
        Kind::G815 => from_matrix(G815_MATRIX, 117),
        Kind::G915 { tkl: false, .. } => from_matrix(G915_MATRIX, 117),
        Kind::G915 { tkl: true, .. } => from_matrix(G915_TKL_MATRIX, 95),
        _ => Vec::new(),
    }
}

/// G815 frames. A color used by more than four keys is a `0x6F` frame (red, green,
/// blue, then up to 13 key ids). Smaller groups share `0x1F` frames of key, red,
/// green, blue. A short `0x1F` frame ends with `0xFF`, and OpenRGB clears the byte
/// just before that marker.
pub fn g815_frames(colors: &[Color]) -> Vec<(u8, [u8; 16])> {
    let mut frames = Vec::new();
    let mut little = [0u8; 16];
    let mut filled = 0usize;
    for (key, ids) in groups(colors, G815_WIRE) {
        let color = color_from_key(key);
        if ids.len() > 4 {
            let mut offset = 0;
            while offset < ids.len() {
                let mut frame = [0u8; 16];
                frame[0] = color.r;
                frame[1] = color.g;
                frame[2] = color.b;
                let mut pos = 3;
                for id in ids.iter().skip(offset).take(13) {
                    frame[pos] = *id;
                    pos += 1;
                }
                if pos < 16 {
                    frame[pos] = 0xFF;
                }
                frames.push((0x6F, frame));
                offset += 13;
            }
        } else {
            for id in &ids {
                let at = filled * 4;
                little[at] = *id;
                little[at + 1] = color.r;
                little[at + 2] = color.g;
                little[at + 3] = color.b;
                filled += 1;
                if filled == 4 {
                    frames.push((0x1F, little));
                    little = [0u8; 16];
                    filled = 0;
                }
            }
        }
    }
    if filled > 0 {
        let marker = filled * 4;
        little[marker - 1..].fill(0);
        little[marker] = 0xFF;
        frames.push((0x1F, little));
    }
    frames
}

/// G915 frames. The payload length is what OpenRGB copies into the report: 16 when a
/// frame is full, otherwise the used bytes plus the `0xFF` terminator.
pub fn g915_frames(colors: &[Color], tkl: bool) -> Vec<(u8, Vec<u8>)> {
    let wires = if tkl { &G915_WIRE[..95] } else { G915_WIRE };
    let mut big = Vec::new();
    let mut little_keys: Vec<(Color, u8)> = Vec::new();
    let mut little = Vec::new();
    let flush_little = |keys: &mut Vec<(Color, u8)>, out: &mut Vec<(u8, Vec<u8>)>| {
        if keys.is_empty() {
            return;
        }
        let mut payload = vec![0u8; 16];
        for (index, (color, id)) in keys.iter().enumerate() {
            payload[index * 4] = *id;
            payload[index * 4 + 1] = color.r;
            payload[index * 4 + 2] = color.g;
            payload[index * 4 + 3] = color.b;
        }
        let length = if keys.len() < 4 {
            payload[keys.len() * 4] = 0xFF;
            keys.len() * 4 + 1
        } else {
            16
        };
        payload.truncate(length);
        out.push((0x1F, payload));
        keys.clear();
    };
    for (key, ids) in groups(colors, wires) {
        let color = color_from_key(key);
        let mut offset = 0;
        while offset < ids.len() {
            let left = ids.len() - offset;
            if left > 4 {
                let take = left.min(13);
                let mut payload = vec![color.r, color.g, color.b];
                payload.extend(ids.iter().skip(offset).take(take).copied());
                if take < 13 {
                    payload.push(0xFF);
                }
                big.push((0x6F, payload));
                offset += 13;
            } else {
                for id in ids.iter().skip(offset) {
                    little_keys.push((color, *id));
                    if little_keys.len() == 4 {
                        flush_little(&mut little_keys, &mut little);
                    }
                }
                offset = ids.len();
            }
        }
    }
    flush_little(&mut little_keys, &mut little);
    big.extend(little);
    big
}

pub fn g213_packet(zone: u8, color: Color) -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = 0x11;
    packet[1] = 0xFF;
    packet[2] = 0x0C;
    packet[3] = 0x3A;
    packet[4] = zone;
    packet[5] = 0x01;
    packet[6] = color.r;
    packet[7] = color.g;
    packet[8] = color.b;
    packet[9] = 0x02;
    packet
}

pub fn lightsync_packet(function: u8, zone: u8, color: Color) -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = 0x11;
    packet[1] = 0xFF;
    packet[2] = 0x0E;
    packet[3] = function;
    packet[4] = zone;
    packet[5] = 0x01;
    packet[6] = color.r;
    packet[7] = color.g;
    packet[8] = color.b;
    packet[9] = 0x02;
    packet
}

pub fn lightsync_direct() -> [u8; 7] {
    [0x10, 0xFF, 0x0E, 0x8A, 0x01, 0x01, 0x00]
}

pub fn g203l_startup() -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = 0x11;
    packet[1] = 0xFF;
    packet[2] = 0x0E;
    packet[3] = 0x50;
    packet[4] = 0x01;
    packet[5] = 0x03;
    packet[6] = 0x07;
    packet
}

pub fn g203l_color(colors: &[Color]) -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = 0x11;
    packet[1] = 0xFF;
    packet[2] = 0x12;
    packet[3] = 0x10;
    for index in 0..3 {
        let color = colors.get(index).copied().unwrap_or(Color::BLACK);
        packet[4 + index * 4] = (index as u8) + 1;
        packet[5 + index * 4] = color.r;
        packet[6 + index * 4] = color.g;
        packet[7 + index * 4] = color.b;
    }
    packet[0x10] = 0xFF;
    packet
}

pub fn g203l_apply() -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = 0x11;
    packet[1] = 0xFF;
    packet[2] = 0x12;
    packet[3] = 0x70;
    packet
}

pub fn g600_report(color: Color) -> [u8; 8] {
    [0xF1, color.r, color.g, color.b, 0x00, 0x00, 0x00, 0x00]
}

pub fn g933_direct(zone: u8) -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = 0x11;
    packet[1] = 0xFF;
    packet[2] = 0x04;
    packet[3] = 0xCA;
    packet[4] = zone;
    packet
}

pub fn g933_color(zone: u8, color: Color) -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = 0x11;
    packet[1] = 0xFF;
    packet[2] = 0x04;
    packet[3] = 0x3A;
    packet[4] = zone;
    packet[5] = 0x01;
    packet[6] = color.r;
    packet[7] = color.g;
    packet[8] = color.b;
    packet[9] = 0x02;
    packet
}

pub fn x56_reports(color: Color) -> [[u8; 64]; 2] {
    let mut brightness = [0u8; 64];
    brightness[0] = 0x09;
    brightness[2] = 0x02;
    brightness[3] = 0x64;
    let mut color_pkt = [0u8; 64];
    color_pkt[0] = 0x09;
    color_pkt[2] = 0x03;
    color_pkt[3] = color.r;
    color_pkt[4] = color.g;
    color_pkt[5] = color.b;
    [brightness, color_pkt]
}

fn blank(device: u8, feature: u8, command: u8) -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = 0x11;
    packet[1] = device;
    packet[2] = feature;
    packet[3] = command;
    packet
}

/// GHUB direct-mode entry, then one black key so the mode engages, then the commit.
fn g815_startup() -> [[u8; 20]; 6] {
    let mut packets = [
        blank(0xFF, 0x08, 0x3E),
        blank(0xFF, 0x08, 0x1E),
        blank(0xFF, 0x0F, 0x1E),
        blank(0xFF, 0x0F, 0x1E),
        blank(0xFF, 0x10, 0x1F),
        blank(0xFF, 0x10, 0x7F),
    ];
    packets[2][0x10] = 0x01;
    packets[3][0x04] = 0x01;
    packets[3][0x10] = 0x01;
    packets[4][0x04] = 0x29;
    packets
}

fn g815_commit() -> [u8; 20] {
    blank(0xFF, 0x10, 0x7F)
}

fn g915_startup(wired: bool) -> [[u8; 20]; 6] {
    let device = if wired { 0xFF } else { 0x01 };
    let onboard = if wired { 0x0E } else { 0x0F };
    let saved = if wired { 0x09 } else { 0x0A };
    let direct = if wired { 0x0A } else { 0x0B };
    let mut packets = [
        blank(device, onboard, 0x3E),
        blank(device, onboard, 0x1E),
        blank(device, saved, 0x1E),
        blank(device, saved, 0x1E),
        blank(device, direct, 0x1F),
        blank(device, direct, 0x7F),
    ];
    packets[2][0x10] = 0x01;
    packets[3][0x04] = 0x01;
    packets[3][0x10] = 0x01;
    packets[4][0x04] = 0x29;
    packets
}

fn g915_report(wired: bool, frame: u8, payload: &[u8]) -> [u8; 20] {
    let (device, feature) = if wired { (0xFF, 0x0A) } else { (0x01, 0x0B) };
    let mut packet = [0u8; 20];
    packet[0] = 0x11;
    packet[1] = device;
    packet[2] = feature;
    packet[3] = frame;
    let n = payload.len().min(16);
    packet[4..4 + n].copy_from_slice(&payload[..n]);
    packet
}

fn g915_commit(wired: bool) -> [u8; 20] {
    let (device, feature) = if wired { (0xFF, 0x0A) } else { (0x01, 0x0B) };
    blank(device, feature, 0x7F)
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Logitech: {err}"))
}

fn write_read(dev: &mut HidDevice, packet: &[u8], timeout: i32) -> Result<(), DeviceError> {
    dev.write(packet).map_err(io)?;
    let mut echo = [0u8; 64];
    let _ = dev.read_timeout(&mut echo, timeout);
    Ok(())
}

fn g933_write(dev: &mut HidDevice, packet: &[u8; 20]) -> Result<(), DeviceError> {
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(1));
        if dev.write(packet).ok() == Some(20) {
            std::thread::sleep(std::time::Duration::from_millis(1));
            let mut echo = [0u8; 20];
            let _ = dev.read_timeout(&mut echo, 20);
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Err(io("G933 write was not accepted"))
}

fn open_usage(api: &HidApi, info: &DeviceInfo, usage: u16) -> Option<HidDevice> {
    api.device_list()
        .find(|device| {
            device.vendor_id() == info.vendor_id()
                && device.product_id() == info.product_id()
                && device.interface_number() == info.interface_number()
                && device.usage_page() == info.usage_page()
                && device.usage() == usage
        })
        .and_then(|device| device.open_device(api).ok())
}

/// `Some(true)` is the TKL. `None` means this receiver is not a G915 we drive.
fn probe_g915_tkl(dev: &mut HidDevice) -> Option<bool> {
    let length = [0x10, 0x01, 0x03, 0x0E, 0, 0, 0];
    let name_req = [0x10, 0x01, 0x03, 0x1E, 0, 0, 0];
    let mut response = [0u8; 64];
    dev.write(&length).ok()?;
    let _ = dev.read_timeout(&mut response, 100);
    dev.write(&name_req).ok()?;
    for _ in 0..3 {
        let n = dev.read_timeout(&mut response, 200).unwrap_or(0);
        if n < 8 || response[0..4] != [0x11, 0x01, 0x03, 0x1E] {
            continue;
        }
        let name = String::from_utf8_lossy(&response[4..n]);
        let name = name.trim_end_matches('\0');
        if name.contains("G915 X") {
            return None;
        }
        if name.contains("G915 TKL") {
            return Some(true);
        }
        if name.contains("G915") {
            return Some(false);
        }
        return None;
    }
    None
}

struct Handles {
    color: HidDevice,
    extra: Option<HidDevice>,
}

pub struct Logitech {
    descriptor: DeviceDescriptor,
    kind: Kind,
    positions: Vec<Point2D>,
    handles: Mutex<Handles>,
    armed: bool,
    last: Option<Vec<Color>>,
}

impl Logitech {
    pub fn open(
        api: &HidApi,
        info: &DeviceInfo,
        detector: &str,
        name: &str,
    ) -> Result<Option<Self>, DeviceError> {
        let Some(mut kind) = kind_of(detector) else {
            return Ok(None);
        };
        let pid = info.product_id();
        if !pids(detector).contains(&pid) {
            return Err(io(format!("unexpected pid {pid:#06x}")));
        }
        if matches!(kind, Kind::G815) && info.usage() != 0x0602 {
            return Ok(None);
        }
        if matches!(kind, Kind::Lightsync { .. }) && info.usage() != 1 && info.usage() != 2 {
            return Ok(None);
        }
        if matches!(kind, Kind::X56) && info.usage() != 1 {
            return Ok(None);
        }
        let mut color = info.open_device(api).map_err(io)?;
        if detector == G915_RECEIVER2 {
            match probe_g915_tkl(&mut color) {
                Some(tkl) => kind = Kind::G915 { tkl, wired: false },
                None => return Ok(None),
            }
        } else if detector == G915 || detector == G915_WIRED {
            kind = Kind::G915 {
                tkl: matches!(pid, 0xC545 | 0xC343),
                wired: detector == G915_WIRED,
            };
        }
        let extra = match kind {
            Kind::G815 => match open_usage(api, info, 0x0604) {
                Some(held) => Some(held),
                None => return Ok(None),
            },
            Kind::Lightsync { .. } => {
                if info.usage() == 1 {
                    let command = color;
                    color = match open_usage(api, info, 2) {
                        Some(endpoint) => endpoint,
                        None => return Ok(None),
                    };
                    Some(command)
                } else {
                    match open_usage(api, info, 1) {
                        Some(command) => Some(command),
                        None => return Ok(None),
                    }
                }
            }
            _ => None,
        };
        if matches!(kind, Kind::G203L) {
            write_read(&mut color, &g203l_startup(), 10)?;
        }
        let leds = led_count(kind);
        let sync = sync_mode(kind);
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: sync,
                id: format!("logitech-{pid:04x}"),
                vendor: "Logitech".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: sync,
                    hardware_label: name.into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            kind,
            positions: layout(kind),
            handles: Mutex::new(Handles { color, extra }),
            armed: false,
            last: None,
        }))
    }

    fn transmit(&mut self, colors: &[Color]) -> Result<(), DeviceError> {
        let mut handles = self.handles.lock().map_err(io)?;
        match self.kind {
            Kind::G213 => {
                for zone in 0..5 {
                    let color = colors.get(zone).copied().unwrap_or(Color::BLACK);
                    write_read(
                        &mut handles.color,
                        &g213_packet((zone as u8) + 1, color),
                        300,
                    )?;
                }
            }
            Kind::Lightsync { zones, function } => {
                if !self.armed {
                    if let Some(command) = handles.extra.as_mut() {
                        command.write(&lightsync_direct()).map_err(io)?;
                    }
                    let mut echo = [0u8; 20];
                    let _ = handles.color.read_timeout(&mut echo, 300);
                    self.armed = true;
                }
                for zone in 0..zones {
                    let color = colors.get(zone).copied().unwrap_or(Color::BLACK);
                    write_read(
                        &mut handles.color,
                        &lightsync_packet(function, zone as u8, color),
                        300,
                    )?;
                }
            }
            Kind::G203L => {
                for _ in 0..2 {
                    write_read(&mut handles.color, &g203l_color(colors), 10)?;
                    write_read(&mut handles.color, &g203l_apply(), 10)?;
                }
            }
            Kind::G600 => {
                let color = colors.first().copied().unwrap_or(Color::BLACK);
                handles
                    .color
                    .send_feature_report(&g600_report(color))
                    .map_err(io)?;
            }
            Kind::G933 => {
                for zone in 0..2u8 {
                    if !self.armed {
                        g933_write(&mut handles.color, &g933_direct(zone))?;
                    }
                    let color = colors.get(zone as usize).copied().unwrap_or(Color::BLACK);
                    g933_write(&mut handles.color, &g933_color(zone, color))?;
                }
                self.armed = true;
            }
            Kind::X56 => {
                let color = colors.first().copied().unwrap_or(Color::BLACK);
                for report in x56_reports(color) {
                    handles.color.send_feature_report(&report).map_err(io)?;
                }
            }
            Kind::G815 => {
                if !self.armed {
                    for packet in g815_startup() {
                        write_read(&mut handles.color, &packet, 300)?;
                    }
                    self.armed = true;
                }
                for (frame, payload) in g815_frames(colors) {
                    let mut packet = [0u8; 20];
                    packet[0] = 0x11;
                    packet[1] = 0xFF;
                    packet[2] = 0x10;
                    packet[3] = frame;
                    packet[4..].copy_from_slice(&payload);
                    write_read(&mut handles.color, &packet, 300)?;
                }
                write_read(&mut handles.color, &g815_commit(), 300)?;
            }
            Kind::G915 { tkl, wired } => {
                if !self.armed {
                    for packet in g915_startup(wired) {
                        write_read(&mut handles.color, &packet, 300)?;
                    }
                    self.armed = true;
                }
                for (frame, payload) in g915_frames(colors, tkl) {
                    write_read(
                        &mut handles.color,
                        &g915_report(wired, frame, &payload),
                        300,
                    )?;
                }
                write_read(&mut handles.color, &g915_commit(wired), 300)?;
            }
        }
        Ok(())
    }
}

impl RgbDevice for Logitech {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(category(self.kind))
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if sync_mode(self.kind) == DeviceSyncMode::StaticOnly
            && self.last.as_deref() == Some(colors)
        {
            return Ok(());
        }
        self.transmit(colors)?;
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> Color {
        Color::new(255, 0, 0)
    }

    #[test]
    fn small_devices_match_openrgb() {
        assert_eq!(
            &g213_packet(1, red())[..10],
            &[0x11, 0xFF, 0x0C, 0x3A, 1, 1, 255, 0, 0, 2]
        );
        assert_eq!(
            lightsync_direct(),
            [0x10, 0xFF, 0x0E, 0x8A, 0x01, 0x01, 0x00]
        );
        assert_eq!(
            &lightsync_packet(0x3C, 0, red())[..10],
            &[0x11, 0xFF, 0x0E, 0x3C, 0, 1, 255, 0, 0, 2]
        );
        let g203 = g203l_color(&[red(), Color::new(0, 255, 0), Color::new(0, 0, 4)]);
        assert_eq!(&g203[4..8], &[1, 255, 0, 0]);
        assert_eq!(&g203[8..12], &[2, 0, 255, 0]);
        assert_eq!(&g203[12..16], &[3, 0, 0, 4]);
        assert_eq!(g203[16], 0xFF);
        assert_eq!(g203l_apply()[2], 0x12);
        assert_eq!(g600_report(red()), [0xF1, 255, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&g933_direct(0)[..5], &[0x11, 0xFF, 0x04, 0xCA, 0]);
        assert_eq!(
            &g933_color(1, red())[..10],
            &[0x11, 0xFF, 0x04, 0x3A, 1, 1, 255, 0, 0, 2]
        );
        let x56 = x56_reports(red());
        assert_eq!(&x56[0][..4], &[0x09, 0, 0x02, 0x64]);
        assert_eq!(&x56[1][..6], &[0x09, 0, 0x03, 255, 0, 0]);
        assert_eq!(x56[0][1], 0);
    }

    #[test]
    fn keyboards_pack_big_frames_and_commit() {
        assert_eq!(G815_WIRE.len(), 117);
        assert_eq!(G915_WIRE.len(), 117);
        assert_eq!(G815_WIRE[0], 0x01);
        let frames = g815_frames(&[red(); 117]);
        assert_eq!(frames.len(), 9);
        assert_eq!(frames[0].0, 0x6F);
        assert_eq!(&frames[0].1[..4], &[255, 0, 0, 0x01]);
        assert_eq!(frames[0].1[15], G815_WIRE[12]);
        let mut colors = [Color::BLACK; 117];
        colors[0] = Color::new(1, 2, 3);
        let mixed = g815_frames(&colors);
        let little = mixed
            .iter()
            .find(|frame| frame.0 == 0x1F)
            .expect("little frame");
        assert_eq!(&little.1[..5], &[0x01, 1, 2, 0, 0xFF]);
        let tkl = g915_frames(&[red(); 95], true);
        assert_eq!(tkl.iter().filter(|(kind, _)| *kind == 0x6F).count(), 7);
        assert_eq!(tkl.last().map(|frame| frame.0), Some(0x1F));
        let wired = g915_report(true, 0x6F, &[1, 2, 3, 4]);
        assert_eq!(&wired[..8], &[0x11, 0xFF, 0x0A, 0x6F, 1, 2, 3, 4]);
        assert_eq!(&g915_commit(false)[..4], &[0x11, 0x01, 0x0B, 0x7F]);
        assert_eq!(&g915_commit(true)[..4], &[0x11, 0xFF, 0x0A, 0x7F]);
        assert_eq!(&g815_commit()[..4], &[0x11, 0xFF, 0x10, 0x7F]);
        assert_eq!(g815_startup()[4][4], 0x29);
        assert_eq!(g915_startup(false)[0][2], 0x0F);
        assert_eq!(g915_startup(true)[2][2], 0x09);
    }

    #[test]
    fn keyboard_layouts_place_every_led() {
        fn covered(matrix: &[&[u32]], count: usize) {
            let mut seen = vec![false; count];
            for row in matrix {
                for &cell in *row {
                    if cell == NA {
                        continue;
                    }
                    assert!((cell as usize) < count, "{cell}");
                    assert!(!seen[cell as usize], "duplicate {cell}");
                    seen[cell as usize] = true;
                }
            }
            assert!(seen.iter().all(|placed| *placed));
        }
        covered(G815_MATRIX, 117);
        covered(G915_MATRIX, 117);
        covered(G915_TKL_MATRIX, 95);
        assert_eq!(layout(Kind::G213).len(), 5);
        assert_eq!(layout(Kind::G815).len(), 117);
        assert_eq!(
            layout(Kind::G915 {
                tkl: false,
                wired: true
            })
            .len(),
            117
        );
        assert_eq!(
            layout(Kind::G915 {
                tkl: true,
                wired: false
            })
            .len(),
            95
        );
    }

    #[test]
    fn every_catalog_row_maps() {
        let expected = [
            (G213, 1),
            (G815, 2),
            (G915, 2),
            (G915_WIRED, 2),
            (G915_RECEIVER2, 1),
            (G203, 1),
            (G203L, 2),
            (G303, 1),
            (G403, 1),
            (GPRO, 2),
            (G600, 1),
            (G933, 1),
            (X56, 4),
        ];
        for (detector, rows) in expected {
            let found: Vec<_> = crate::generated_ids::HID
                .iter()
                .filter(|row| row.6 == detector)
                .collect();
            assert_eq!(found.len(), rows, "{detector}");
            for row in found {
                assert!(pids(detector).contains(&(row.1 as u16)), "{:#06x}", row.1);
            }
        }
    }
}
