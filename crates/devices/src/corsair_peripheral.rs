//! Corsair keyboards, mice, the MM800 mousemat and the ST100 headset stand.
//!
//! Protocol facts follow OpenRGB's CorsairPeripheralController (GPL-2.0-or-later).
//! Reports are 65 bytes with report id 0. Command 0x07 writes a property, 0x0E reads
//! one and 0x7F streams a color slice. Direct mode is property 0x05 value 0x02 and is
//! volatile: nothing is saved on the device. A keyboard frame is three channel streams
//! (red, then green, then blue) indexed by the key-id table, submitted with property
//! 0x28. The K55 is three zones on property 0x25. Mice prefix each zone with its index
//! on property 0x22; mousemats send raw RGB on that same property. The ST100 uses the
//! mousemat packet after moving the logo LED to index 4.
//!
//! K55, K68, K70 MK.2 and K95 Platinum also send a special-function handshake and four
//! key-id map packets. The product id that picks the key map is read big-endian from
//! firmware bytes 0x0E, even when the reply arrived as a feature report and the type
//! byte is shifted. The mousemat product id is little-endian at the same offset.
//! OpenRGB does not restore hardware mode when the device closes.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCorsairPeripheralControllers";
const PACKET_LEN: usize = 65;
const CMD_WRITE: u8 = 0x07;
const CMD_READ: u8 = 0x0e;
const CMD_STREAM: u8 = 0x7f;
const PROP_FIRMWARE: u8 = 0x01;
const PROP_SPECIAL: u8 = 0x04;
const PROP_LIGHTING: u8 = 0x05;
const PROP_MOUSE_COLOR: u8 = 0x22;
const PROP_ZONES: u8 = 0x25;
const PROP_KEYBOARD_24: u8 = 0x28;
const SOFTWARE: u8 = 0x02;
const TYPE_KEYBOARD: u8 = 0xc0;
const TYPE_MOUSE: u8 = 0xc1;
const TYPE_PAD: u8 = 0xc2;
const LAYOUT_ISO: u8 = 0x01;
const ST100_PID: u16 = 0x0a34;
const FW_ATTEMPTS: usize = 10;
const COLOR_PLANE: usize = 168;

const KEYS: [u8; 113] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0c, 0x0d, 0x0e, 0x0f, 0x11, 0x12,
    0x14, 0x15, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x21, 0x24, 0x25, 0x26, 0x27,
    0x28, 0x2a, 0x2b, 0x2c, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3c, 0x3d,
    0x3e, 0x3f, 0x40, 0x42, 0x43, 0x44, 0x45, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4e, 0x4f, 0x50, 0x51,
    0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x5b, 0x5c, 0x5d, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65,
    0x66, 0x67, 0x68, 0x69, 0x6c, 0x6d, 0x6e, 0x6f, 0x70, 0x71, 0x73, 0x74, 0x75, 0x78, 0x79, 0x7a,
    0x7b, 0x7c, 0x7e, 0x7f, 0x80, 0x81, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8b, 0x8c, 0x8d, 0x10,
    0x72,
];

const KEYS_K70_MK2: [u8; 116] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0c, 0x0d, 0x0e, 0x0f, 0x11, 0x12,
    0x14, 0x15, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x21, 0x24, 0x25, 0x26, 0x27,
    0x28, 0x2a, 0x2b, 0x2c, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3c, 0x3d,
    0x3e, 0x3f, 0x40, 0x42, 0x43, 0x44, 0x45, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4e, 0x4f, 0x50, 0x51,
    0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x5b, 0x5c, 0x5d, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65,
    0x66, 0x67, 0x68, 0x69, 0x6c, 0x6d, 0x6e, 0x6f, 0x70, 0x71, 0x73, 0x74, 0x75, 0x78, 0x79, 0x7a,
    0x7b, 0x7c, 0x7e, 0x7f, 0x80, 0x81, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8b, 0x8c, 0x8d, 0x10,
    0x72, 0x2f, 0x3b, 0x7d,
];

const KEYS_K95_PLAT: [u8; 139] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0c, 0x0d, 0x0e, 0x0f, 0x11, 0x12,
    0x14, 0x15, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x21, 0x24, 0x25, 0x26, 0x27,
    0x28, 0x2a, 0x2b, 0x2c, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3c, 0x3d,
    0x3e, 0x3f, 0x40, 0x42, 0x43, 0x44, 0x45, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4e, 0x4f, 0x50, 0x51,
    0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x5b, 0x5c, 0x5d, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65,
    0x66, 0x67, 0x68, 0x69, 0x6c, 0x6d, 0x6e, 0x6f, 0x70, 0x71, 0x73, 0x74, 0x75, 0x78, 0x79, 0x7a,
    0x7b, 0x7c, 0x7e, 0x7f, 0x80, 0x81, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8b, 0x8c, 0x8d, 0x10,
    0x72, 0x0a, 0x16, 0x22, 0x2e, 0x3a, 0x46, 0x7d, 0x90, 0x91, 0x92, 0x9e, 0xa0, 0x93, 0x94, 0x95,
    0x96, 0x97, 0x98, 0x99, 0x9a, 0x9b, 0x9f, 0xa2, 0xa1, 0x9c, 0x9d,
];

const KEYS_K95: [u8; 135] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0c, 0x0d, 0x0e, 0x0f, 0x11, 0x12,
    0x14, 0x15, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x21, 0x24, 0x25, 0x26, 0x27,
    0x28, 0x2a, 0x2b, 0x2c, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3c, 0x3d,
    0x3e, 0x3f, 0x40, 0x42, 0x43, 0x44, 0x45, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4e, 0x4f, 0x50, 0x51,
    0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x5b, 0x5c, 0x5d, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65,
    0x66, 0x67, 0x68, 0x69, 0x6c, 0x6d, 0x6e, 0x6f, 0x70, 0x71, 0x73, 0x74, 0x75, 0x78, 0x79, 0x7a,
    0x7b, 0x7c, 0x7e, 0x7f, 0x80, 0x81, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8b, 0x8c, 0x8d, 0x10,
    0x72, 0x0a, 0x16, 0x22, 0x2e, 0x3a, 0x46, 0x52, 0x5e, 0x6a, 0x76, 0x3b, 0x47, 0x53, 0x5f, 0x6b,
    0x77, 0x83, 0x8f, 0x0b, 0x17, 0x23, 0x2f,
];

const ST100: [u8; 9] = [0x00, 0x01, 0x02, 0x03, 0x05, 0x06, 0x07, 0x08, 0x04];

const KEY_MAPPING_K95_PLAT_ANSI: [u8; 12] = [
    0x31, 0x3f, 0x41, 0x42, 0x51, 0x53, 0x55, 0x6f, 0x7e, 0x7f, 0x80, 0x81,
];

const KEY_MAPPING_K95_PLAT_ISO: [u8; 12] = [
    0x3f, 0x41, 0x42, 0x50, 0x53, 0x55, 0x6f, 0x78, 0x7e, 0x7f, 0x80, 0x81,
];

const KEY_MAPPING_K70_MK2_PLAT_ISO: [u8; 17] = [
    0x3f, 0x41, 0x42, 0x50, 0x53, 0x55, 0x6f, 0x78, 0x79, 0x7a, 0x7b, 0x7c, 0x7d, 0x7e, 0x7f, 0x80,
    0x81,
];

const MATRIX_MAP: [u16; 138] = [
    0,
    u16::MAX,
    10,
    18,
    28,
    36,
    u16::MAX,
    46,
    55,
    64,
    74,
    u16::MAX,
    84,
    93,
    102,
    6,
    15,
    24,
    33,
    26,
    35,
    44,
    53,
    1,
    11,
    19,
    29,
    37,
    47,
    56,
    65,
    75,
    85,
    94,
    u16::MAX,
    103,
    7,
    25,
    u16::MAX,
    42,
    51,
    60,
    62,
    72,
    82,
    91,
    2,
    u16::MAX,
    12,
    20,
    30,
    38,
    u16::MAX,
    48,
    57,
    66,
    76,
    86,
    95,
    104,
    70,
    80,
    34,
    43,
    52,
    9,
    17,
    27,
    100,
    3,
    u16::MAX,
    13,
    21,
    31,
    39,
    u16::MAX,
    49,
    58,
    67,
    77,
    87,
    96,
    105,
    98,
    112,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    45,
    54,
    63,
    u16::MAX,
    4,
    111,
    22,
    32,
    40,
    50,
    u16::MAX,
    59,
    u16::MAX,
    68,
    78,
    88,
    97,
    106,
    61,
    u16::MAX,
    u16::MAX,
    81,
    u16::MAX,
    73,
    83,
    92,
    109,
    5,
    14,
    23,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    41,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    69,
    79,
    89,
    71,
    90,
    99,
    108,
    101,
    u16::MAX,
    110,
    u16::MAX,
];

const MATRIX_MAP_K70_LUX_RGB: [u16; 161] = [
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    107,
    8,
    u16::MAX,
    u16::MAX,
    16,
    u16::MAX,
    u16::MAX,
    0,
    u16::MAX,
    10,
    18,
    28,
    36,
    u16::MAX,
    46,
    55,
    64,
    74,
    u16::MAX,
    84,
    93,
    102,
    6,
    15,
    24,
    33,
    26,
    35,
    44,
    53,
    1,
    11,
    19,
    29,
    37,
    47,
    u16::MAX,
    56,
    65,
    75,
    85,
    94,
    103,
    7,
    25,
    u16::MAX,
    42,
    51,
    60,
    62,
    72,
    82,
    91,
    2,
    u16::MAX,
    12,
    20,
    30,
    38,
    48,
    57,
    66,
    76,
    86,
    u16::MAX,
    95,
    104,
    70,
    80,
    34,
    43,
    52,
    9,
    17,
    27,
    100,
    3,
    u16::MAX,
    13,
    21,
    31,
    39,
    49,
    58,
    67,
    77,
    87,
    u16::MAX,
    96,
    105,
    98,
    112,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    45,
    54,
    63,
    u16::MAX,
    4,
    111,
    u16::MAX,
    22,
    32,
    40,
    50,
    59,
    68,
    78,
    88,
    97,
    u16::MAX,
    106,
    61,
    u16::MAX,
    u16::MAX,
    81,
    u16::MAX,
    73,
    83,
    92,
    109,
    5,
    u16::MAX,
    14,
    23,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    41,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    69,
    u16::MAX,
    79,
    89,
    71,
    90,
    99,
    108,
    101,
    u16::MAX,
    110,
    u16::MAX,
];

const MATRIX_MAP_K70_MK2: [u16; 161] = [
    u16::MAX,
    u16::MAX,
    u16::MAX,
    115,
    107,
    8,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    113,
    114,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    16,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    0,
    u16::MAX,
    10,
    18,
    28,
    36,
    u16::MAX,
    46,
    55,
    64,
    74,
    u16::MAX,
    84,
    93,
    102,
    6,
    15,
    24,
    33,
    26,
    35,
    44,
    53,
    1,
    11,
    19,
    29,
    37,
    47,
    56,
    65,
    75,
    85,
    94,
    u16::MAX,
    103,
    7,
    25,
    u16::MAX,
    42,
    51,
    60,
    62,
    72,
    82,
    91,
    2,
    u16::MAX,
    12,
    20,
    30,
    38,
    u16::MAX,
    48,
    57,
    66,
    76,
    86,
    95,
    104,
    70,
    80,
    34,
    43,
    52,
    9,
    17,
    27,
    100,
    3,
    u16::MAX,
    13,
    21,
    31,
    39,
    u16::MAX,
    49,
    58,
    67,
    77,
    87,
    96,
    105,
    98,
    112,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    45,
    54,
    63,
    u16::MAX,
    4,
    111,
    22,
    32,
    40,
    50,
    u16::MAX,
    59,
    u16::MAX,
    68,
    78,
    88,
    97,
    106,
    61,
    u16::MAX,
    u16::MAX,
    81,
    u16::MAX,
    73,
    83,
    92,
    109,
    5,
    14,
    23,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    41,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    69,
    79,
    89,
    71,
    90,
    99,
    108,
    101,
    u16::MAX,
    110,
    u16::MAX,
];

const MATRIX_MAP_K95_PLATINUM: [u16; 168] = [
    u16::MAX,
    u16::MAX,
    u16::MAX,
    119,
    107,
    8,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    16,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    113,
    0,
    u16::MAX,
    10,
    18,
    28,
    36,
    u16::MAX,
    46,
    55,
    64,
    74,
    u16::MAX,
    84,
    93,
    102,
    6,
    15,
    24,
    33,
    26,
    35,
    44,
    53,
    114,
    1,
    11,
    19,
    29,
    37,
    47,
    56,
    65,
    75,
    85,
    94,
    u16::MAX,
    103,
    7,
    25,
    u16::MAX,
    42,
    51,
    60,
    62,
    72,
    82,
    91,
    115,
    2,
    u16::MAX,
    12,
    20,
    30,
    38,
    u16::MAX,
    48,
    57,
    66,
    76,
    86,
    95,
    104,
    70,
    80,
    34,
    43,
    52,
    9,
    17,
    27,
    100,
    116,
    3,
    u16::MAX,
    13,
    21,
    31,
    39,
    u16::MAX,
    49,
    58,
    67,
    77,
    87,
    96,
    105,
    98,
    112,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    45,
    54,
    63,
    u16::MAX,
    117,
    4,
    111,
    22,
    32,
    40,
    50,
    u16::MAX,
    59,
    u16::MAX,
    68,
    78,
    88,
    97,
    106,
    61,
    u16::MAX,
    u16::MAX,
    81,
    u16::MAX,
    73,
    83,
    92,
    109,
    118,
    5,
    14,
    23,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    41,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    69,
    79,
    89,
    71,
    90,
    99,
    108,
    101,
    u16::MAX,
    110,
    u16::MAX,
];

const MATRIX_MAP_K95: [u16; 182] = [
    u16::MAX,
    u16::MAX,
    u16::MAX,
    131,
    132,
    133,
    134,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    107,
    8,
    u16::MAX,
    u16::MAX,
    16,
    u16::MAX,
    u16::MAX,
    113,
    114,
    115,
    0,
    u16::MAX,
    10,
    18,
    28,
    36,
    u16::MAX,
    46,
    55,
    64,
    74,
    u16::MAX,
    84,
    93,
    102,
    6,
    15,
    24,
    33,
    26,
    35,
    44,
    53,
    116,
    117,
    118,
    1,
    11,
    19,
    29,
    37,
    47,
    56,
    65,
    75,
    85,
    94,
    u16::MAX,
    103,
    7,
    25,
    u16::MAX,
    42,
    51,
    60,
    62,
    72,
    82,
    91,
    119,
    120,
    121,
    2,
    u16::MAX,
    12,
    20,
    30,
    38,
    u16::MAX,
    48,
    57,
    66,
    76,
    86,
    95,
    104,
    70,
    80,
    34,
    43,
    52,
    9,
    17,
    27,
    100,
    122,
    123,
    124,
    3,
    u16::MAX,
    13,
    21,
    31,
    39,
    u16::MAX,
    49,
    58,
    67,
    77,
    87,
    96,
    105,
    98,
    112,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    45,
    54,
    63,
    u16::MAX,
    125,
    126,
    127,
    4,
    111,
    22,
    32,
    40,
    50,
    u16::MAX,
    59,
    u16::MAX,
    68,
    78,
    88,
    97,
    106,
    61,
    u16::MAX,
    u16::MAX,
    81,
    u16::MAX,
    73,
    83,
    92,
    109,
    128,
    129,
    130,
    5,
    14,
    23,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    41,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    u16::MAX,
    69,
    79,
    89,
    71,
    90,
    99,
    108,
    101,
    u16::MAX,
    110,
    u16::MAX,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    Normal,
    K95Plat,
    K95,
    K55,
    K70Lux,
    K70Mk2,
    K68,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Keyboard(Layout),
    Mouse,
    Mousemat,
    HeadsetStand,
}

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Corsair peripheral: {e}"))
}

fn keyboard_layout(pid: u16) -> Layout {
    match pid {
        0x1b2d => Layout::K95Plat,
        0x1b11 => Layout::K95,
        0x1b3d => Layout::K55,
        0x1b33 => Layout::K70Lux,
        0x1b38 | 0x1b49 | 0x1b6b | 0x1b55 | 0x1b48 => Layout::K70Mk2,
        0x1b4f => Layout::K68,
        _ => Layout::Normal,
    }
}

fn led_count(kind: Kind) -> usize {
    match kind {
        Kind::Keyboard(layout) => match layout {
            Layout::Normal | Layout::K68 => KEYS.len(),
            Layout::K70Lux | Layout::K70Mk2 => KEYS_K70_MK2.len(),
            Layout::K95Plat => KEYS_K95_PLAT.len(),
            Layout::K95 => KEYS_K95.len(),
            Layout::K55 => 3,
        },
        Kind::Mouse | Kind::Mousemat => 15,
        Kind::HeadsetStand => ST100.len(),
    }
}

fn key_ids(layout: Layout) -> &'static [u8] {
    match layout {
        Layout::Normal | Layout::K68 => &KEYS,
        Layout::K70Lux | Layout::K70Mk2 => &KEYS_K70_MK2,
        Layout::K95Plat => &KEYS_K95_PLAT,
        Layout::K95 => &KEYS_K95,
        Layout::K55 => &[],
    }
}

fn color_tail(layout: Layout) -> usize {
    match layout {
        Layout::K95 | Layout::K95Plat => 48,
        _ => 24,
    }
}

fn needs_key_setup(layout: Layout) -> bool {
    matches!(
        layout,
        Layout::K55 | Layout::K95Plat | Layout::K70Mk2 | Layout::K68
    )
}

fn lighting_value(kind: Kind) -> u8 {
    match kind {
        Kind::Mouse => 0x01,
        Kind::Mousemat => 0x04,
        Kind::Keyboard(_) | Kind::HeadsetStand => 0x03,
    }
}

fn category_of(kind: Kind) -> DeviceCategory {
    match kind {
        Kind::Keyboard(_) => DeviceCategory::Keyboard,
        Kind::Mouse => DeviceCategory::Mouse,
        Kind::Mousemat => DeviceCategory::DeskMat,
        Kind::HeadsetStand => DeviceCategory::Headset,
    }
}

fn label_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Keyboard(Layout::K55) => "Zones",
        Kind::Keyboard(_) => "Keyboard",
        Kind::Mouse => "Mouse",
        Kind::Mousemat => "Mousemat",
        Kind::HeadsetStand => "Headset Stand",
    }
}

fn skips(layout: Layout, iso: bool) -> &'static [u8] {
    if iso && matches!(layout, Layout::K70Mk2 | Layout::K70Lux) {
        &KEY_MAPPING_K70_MK2_PLAT_ISO
    } else if iso {
        &KEY_MAPPING_K95_PLAT_ISO
    } else {
        &KEY_MAPPING_K95_PLAT_ANSI
    }
}

/// One pass over the skip list. A match advances the id before the next entry is
/// checked, so a run of consecutive ids is dropped together.
fn take_identifier(identifier: &mut u16, skipped: &[u8]) -> u8 {
    for &skip in skipped {
        if *identifier == u16::from(skip) {
            *identifier += 1;
        }
    }
    let id = *identifier as u8;
    *identifier += 1;
    id
}

fn stream_packet(id: u8, data: &[u8]) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    let n = data.len().min(60);
    packet[1] = CMD_STREAM;
    packet[2] = id;
    packet[3] = n as u8;
    packet[5..5 + n].copy_from_slice(&data[..n]);
    packet
}

fn submit_keyboard(channel: u8, packet_count: u8, finish: u8) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[1] = CMD_WRITE;
    packet[2] = PROP_KEYBOARD_24;
    packet[3] = channel;
    packet[4] = packet_count;
    packet[5] = finish;
    packet
}

fn special_function() -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[1] = CMD_WRITE;
    packet[2] = PROP_SPECIAL;
    packet[3] = SOFTWARE;
    packet
}

fn lighting_control(value: u8) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[1] = CMD_WRITE;
    packet[2] = PROP_LIGHTING;
    packet[3] = SOFTWARE;
    packet[5] = value;
    packet
}

fn mapping_packets(layout: Layout, iso: bool) -> Vec<[u8; PACKET_LEN]> {
    let mut packets = Vec::with_capacity(5);
    let mut prelude = [0u8; PACKET_LEN];
    prelude[1] = CMD_WRITE;
    prelude[2] = PROP_LIGHTING;
    prelude[3] = 0x08;
    prelude[5] = 0x01;
    packets.push(prelude);

    let skipped = skips(layout, iso);
    let mut identifier = 0u16;
    for _ in 0..4 {
        let mut packet = [0u8; PACKET_LEN];
        packet[1] = CMD_WRITE;
        packet[2] = 0x40;
        packet[3] = 0x1e;
        for slot in 0..30 {
            let id = take_identifier(&mut identifier, skipped);
            packet[5 + slot * 2] = id;
            packet[6 + slot * 2] = 0xc0;
        }
        packets.push(packet);
    }
    packets
}

fn direct_init(kind: Kind, iso: bool) -> Vec<[u8; PACKET_LEN]> {
    let mut packets = Vec::new();
    let setup = match kind {
        Kind::Mouse | Kind::Mousemat | Kind::HeadsetStand => true,
        Kind::Keyboard(layout) => needs_key_setup(layout),
    };
    if setup {
        packets.push(special_function());
    }
    packets.push(lighting_control(lighting_value(kind)));
    if let Kind::Keyboard(layout) = kind {
        if needs_key_setup(layout) {
            packets.extend(mapping_packets(layout, iso));
        }
    }
    packets
}

fn zone_packet(leds: &[Color]) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[1] = CMD_WRITE;
    packet[2] = PROP_ZONES;
    for (index, color) in leds.iter().take(3).enumerate() {
        let at = 5 + index * 3;
        packet[at] = color.r;
        packet[at + 1] = color.g;
        packet[at + 2] = color.b;
    }
    packet
}

fn mouse_packet(leds: &[Color]) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[1] = CMD_WRITE;
    packet[2] = PROP_MOUSE_COLOR;
    let count = leds.len().min(15);
    packet[3] = count as u8;
    for (index, color) in leds.iter().take(count).enumerate() {
        let at = 5 + index * 4;
        packet[at] = index as u8;
        packet[at + 1] = color.r;
        packet[at + 2] = color.g;
        packet[at + 3] = color.b;
    }
    packet
}

fn mousemat_packet(leds: &[Color]) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[1] = CMD_WRITE;
    packet[2] = PROP_MOUSE_COLOR;
    let count = leds.len().min(15);
    packet[3] = count as u8;
    for (index, color) in leds.iter().take(count).enumerate() {
        let at = 5 + index * 3;
        packet[at] = color.r;
        packet[at + 1] = color.g;
        packet[at + 2] = color.b;
    }
    packet
}

fn headset_packet(leds: &[Color]) -> [u8; PACKET_LEN] {
    let mut remapped = [Color { r: 0, g: 0, b: 0 }; 9];
    for (index, &slot) in ST100.iter().enumerate() {
        if let Some(color) = leds.get(index) {
            remapped[usize::from(slot)] = *color;
        }
    }
    mousemat_packet(&remapped)
}

fn color_packets(kind: Kind, leds: &[Color]) -> Vec<[u8; PACKET_LEN]> {
    match kind {
        Kind::Keyboard(Layout::K55) => vec![zone_packet(leds)],
        Kind::Keyboard(layout) => keyboard_packets(layout, leds),
        Kind::Mouse => vec![mouse_packet(leds)],
        Kind::Mousemat => vec![mousemat_packet(leds)],
        Kind::HeadsetStand => vec![headset_packet(leds)],
    }
}

fn keyboard_packets(layout: Layout, leds: &[Color]) -> Vec<[u8; PACKET_LEN]> {
    let mut plane = [[0u8; COLOR_PLANE]; 3];
    for (color, id) in leds.iter().zip(key_ids(layout)) {
        let slot = usize::from(*id);
        if slot >= COLOR_PLANE {
            continue;
        }
        plane[0][slot] = color.r;
        plane[1][slot] = color.g;
        plane[2][slot] = color.b;
    }
    let tail = color_tail(layout);
    let mut packets = Vec::with_capacity(12);
    for (channel, bytes) in plane.iter().enumerate() {
        packets.push(stream_packet(1, &bytes[..60]));
        packets.push(stream_packet(2, &bytes[60..120]));
        packets.push(stream_packet(3, &bytes[120..120 + tail]));
        let finish = if channel == 2 { 2 } else { 1 };
        packets.push(submit_keyboard(channel as u8 + 1, 3, finish));
    }
    packets
}

/// Device type at `0x14 + offset`. The product id stays at 0x0E even when `offset` is 1.
fn kind_from_firmware(buf: &[u8], offset: usize) -> Option<(Kind, bool)> {
    let type_byte = *buf.get(0x14 + offset)?;
    let at_0e = *buf.get(0x0e)?;
    let at_0f = *buf.get(0x0f)?;
    match type_byte {
        TYPE_KEYBOARD => {
            let pid = u16::from_be_bytes([at_0e, at_0f]);
            let iso = buf.get(0x17 + offset).copied() == Some(LAYOUT_ISO);
            Some((Kind::Keyboard(keyboard_layout(pid)), iso))
        }
        TYPE_MOUSE => Some((Kind::Mouse, false)),
        TYPE_PAD => {
            let pid = u16::from_le_bytes([at_0e, at_0f]);
            let kind = if pid == ST100_PID {
                Kind::HeadsetStand
            } else {
                Kind::Mousemat
            };
            Some((kind, false))
        }
        _ => None,
    }
}

fn read_firmware(handle: &HidDevice) -> Result<([u8; PACKET_LEN], usize), DeviceError> {
    for _ in 0..FW_ATTEMPTS {
        let mut request = [0u8; PACKET_LEN];
        request[1] = CMD_READ;
        request[2] = PROP_FIRMWARE;
        handle.write(&request).map_err(io)?;
        let mut response = [0u8; PACKET_LEN];
        let got = handle.read_timeout(&mut response, 1000).map_err(io)?;
        let (buf, offset) = if got == 0 {
            let mut feature = [0u8; PACKET_LEN];
            feature[1] = CMD_READ;
            feature[2] = PROP_FIRMWARE;
            handle.send_feature_report(&feature).map_err(io)?;
            let mut report = [0u8; PACKET_LEN];
            handle.get_feature_report(&mut report).map_err(io)?;
            (report, 1)
        } else {
            (response, 0)
        };
        if kind_from_firmware(&buf, offset).is_some() {
            return Ok((buf, offset));
        }
    }
    Err(io("firmware info did not report a device type"))
}

fn send(handle: &HidDevice, packet: &[u8; PACKET_LEN]) -> Result<(), DeviceError> {
    if handle.write(packet).map_err(io)? != packet.len() {
        return Err(io("short write"));
    }
    Ok(())
}

fn matrix_for(layout: Layout) -> Option<(&'static [u16], usize)> {
    match layout {
        Layout::Normal | Layout::K68 => Some((&MATRIX_MAP, 23)),
        Layout::K70Lux => Some((&MATRIX_MAP_K70_LUX_RGB, 23)),
        Layout::K70Mk2 => Some((&MATRIX_MAP_K70_MK2, 23)),
        Layout::K95Plat => Some((&MATRIX_MAP_K95_PLATINUM, 24)),
        Layout::K95 => Some((&MATRIX_MAP_K95, 26)),
        Layout::K55 => None,
    }
}

fn positions_for(kind: Kind) -> Vec<Point2D> {
    let Kind::Keyboard(layout) = kind else {
        return Vec::new();
    };
    let count = led_count(kind);
    if layout == Layout::K55 {
        return (0..count)
            .map(|index| Point2D {
                x: index as f32,
                y: 0.0,
            })
            .collect();
    }
    let Some((matrix, cols)) = matrix_for(layout) else {
        return Vec::new();
    };
    let mut positions = vec![Point2D { x: 0.0, y: 0.0 }; count];
    let mut seen = vec![false; count];
    for (index, &led) in matrix.iter().enumerate() {
        if led == u16::MAX {
            continue;
        }
        let led = usize::from(led);
        if led >= count {
            continue;
        }
        positions[led] = Point2D {
            x: (index % cols) as f32,
            y: (index / cols) as f32,
        };
        seen[led] = true;
    }
    let rows = matrix.len() / cols;
    let mut extra = 0usize;
    for (index, placed) in seen.iter().enumerate() {
        if *placed {
            continue;
        }
        positions[index] = Point2D {
            x: extra as f32,
            y: rows as f32,
        };
        extra += 1;
    }
    positions
}

pub struct CorsairPeripheral {
    descriptor: DeviceDescriptor,
    handle: Mutex<HidDevice>,
    kind: Kind,
    positions: Vec<Point2D>,
    last: Option<Vec<Color>>,
}

impl CorsairPeripheral {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let handle = info.open_device(api).map_err(io)?;
        let (buf, offset) = read_firmware(&handle)?;
        let (kind, iso) =
            kind_from_firmware(&buf, offset).ok_or_else(|| io("unknown device type"))?;
        for packet in direct_init(kind, iso) {
            send(&handle, &packet)?;
        }
        let count = led_count(kind);
        let pid = info.product_id();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("corsair-periph-{pid:04x}"),
                vendor: "Corsair".into(),
                model: name.trim_start_matches("Corsair ").into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: label_of(kind).into(),
                    default_led_count: count,
                    max_led_count: count,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            handle: Mutex::new(handle),
            kind,
            positions: positions_for(kind),
            last: None,
        })
    }
}

impl RgbDevice for CorsairPeripheral {
    fn category(&self) -> Option<DeviceCategory> {
        Some(category_of(self.kind))
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }
    fn reported_led_count(&self, _info: &ChannelInfo) -> Option<usize> {
        Some(led_count(self.kind))
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        if self.last.as_deref() == Some(leds) {
            return Ok(());
        }
        let handle = self.handle.get_mut().map_err(io)?;
        for packet in color_packets(self.kind, leds) {
            send(handle, &packet)?;
        }
        self.last = Some(leds.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b }
    }

    fn spec_for_pid(pid: u16) -> Option<Kind> {
        Some(match pid {
            ST100_PID => Kind::HeadsetStand,
            0x1b3b => Kind::Mousemat,
            0x1b12 | 0x1b1e | 0x1b2e | 0x1b2f | 0x1b32 | 0x1b34 | 0x1b3c | 0x1b3e | 0x1b5a
            | 0x1b5c | 0x1b5d | 0x1b74 | 0x1b75 | 0x1b8b => Kind::Mouse,
            0x1b11 | 0x1b13 | 0x1b17 | 0x1b20 | 0x1b2d | 0x1b33 | 0x1b36 | 0x1b37 | 0x1b38
            | 0x1b39 | 0x1b3d | 0x1b3f | 0x1b44 | 0x1b48 | 0x1b49 | 0x1b4f | 0x1b55 | 0x1b6b
            | 0x1b82 | 0x1ba5 | 0x1bc6 => Kind::Keyboard(keyboard_layout(pid)),
            _ => return None,
        })
    }

    #[test]
    fn every_catalog_row_maps_to_a_spec() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 37);
        for row in rows {
            let kind = spec_for_pid(row.1 as u16).unwrap_or_else(|| panic!("{}", row.7));
            assert!(led_count(kind) > 0, "{}", row.7);
        }
    }

    #[test]
    fn firmware_pid_quirks() {
        let mut buf = [0u8; PACKET_LEN];
        buf[0x14] = TYPE_KEYBOARD;
        buf[0x0e] = 0x1b;
        buf[0x0f] = 0x2d;
        buf[0x17] = LAYOUT_ISO;
        let (kind, iso) = kind_from_firmware(&buf, 0).unwrap();
        assert!(iso);
        assert_eq!(kind, Kind::Keyboard(Layout::K95Plat));

        // A feature-report reply shifts the type and layout bytes, not the product id.
        buf[0x14] = 0;
        buf[0x15] = TYPE_KEYBOARD;
        buf[0x18] = 0;
        let (kind, iso) = kind_from_firmware(&buf, 1).unwrap();
        assert!(!iso);
        assert_eq!(kind, Kind::Keyboard(Layout::K95Plat));

        buf = [0u8; PACKET_LEN];
        buf[0x14] = TYPE_PAD;
        buf[0x0e] = 0x34;
        buf[0x0f] = 0x0a;
        assert_eq!(kind_from_firmware(&buf, 0).unwrap().0, Kind::HeadsetStand);
        buf[0x0e] = 0x3b;
        buf[0x0f] = 0x1b;
        assert_eq!(kind_from_firmware(&buf, 0).unwrap().0, Kind::Mousemat);
        buf[0x14] = TYPE_MOUSE;
        assert_eq!(kind_from_firmware(&buf, 0).unwrap().0, Kind::Mouse);
        assert!(kind_from_firmware(&[0u8; 8], 0).is_none());
    }

    #[test]
    fn direct_init_and_key_map_follow_openrgb() {
        let normal = direct_init(Kind::Keyboard(Layout::Normal), false);
        assert_eq!(normal.len(), 1);
        assert_eq!(
            &normal[0][1..6],
            &[CMD_WRITE, PROP_LIGHTING, SOFTWARE, 0, 0x03]
        );

        let mouse = direct_init(Kind::Mouse, false);
        assert_eq!(mouse.len(), 2);
        assert_eq!(&mouse[0][1..4], &[CMD_WRITE, PROP_SPECIAL, SOFTWARE]);
        assert_eq!(mouse[1][5], 0x01);
        assert_eq!(direct_init(Kind::Mousemat, false)[1][5], 0x04);
        assert_eq!(direct_init(Kind::HeadsetStand, false)[1][5], 0x03);

        let k55 = direct_init(Kind::Keyboard(Layout::K55), false);
        assert_eq!(k55.len(), 7);
        assert_eq!(&k55[2][1..6], &[CMD_WRITE, PROP_LIGHTING, 0x08, 0, 0x01]);
        assert_eq!(&k55[3][1..4], &[CMD_WRITE, 0x40, 0x1e]);
        assert_eq!(&k55[3][5..9], &[0x00, 0xc0, 0x01, 0xc0]);

        let mut identifier = 0u16;
        let mut written = Vec::new();
        for _ in 0..120 {
            written.push(take_identifier(
                &mut identifier,
                &KEY_MAPPING_K70_MK2_PLAT_ISO,
            ));
        }
        assert!(!written.contains(&0x78));
        assert!(!written.contains(&0x81));
        assert!(written.contains(&0x77));
        assert!(written.contains(&0x82));
    }

    #[test]
    fn color_packets_match_openrgb_layout() {
        let mut leds = vec![color(0, 0, 0); 113];
        leds[10] = color(1, 2, 3);
        let packets = color_packets(Kind::Keyboard(Layout::Normal), &leds);
        assert_eq!(packets.len(), 12);
        assert_eq!(&packets[0][1..4], &[CMD_STREAM, 1, 60]);
        assert_eq!(packets[0][5 + 0x0c], 1);
        assert_eq!(packets[4][5 + 0x0c], 2);
        assert_eq!(packets[8][5 + 0x0c], 3);
        assert_eq!(packets[2][3], 24);
        assert_eq!(&packets[3][1..6], &[CMD_WRITE, PROP_KEYBOARD_24, 1, 3, 1]);
        assert_eq!(&packets[11][1..6], &[CMD_WRITE, PROP_KEYBOARD_24, 3, 3, 2]);

        let plat = color_packets(Kind::Keyboard(Layout::K95Plat), &leds);
        assert_eq!(plat[2][3], 48);

        let zones = color_packets(
            Kind::Keyboard(Layout::K55),
            &[color(1, 2, 3), color(4, 5, 6), color(7, 8, 9)],
        );
        assert_eq!(
            &zones[0][1..14],
            &[CMD_WRITE, PROP_ZONES, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
        );

        let mice = vec![color(9, 8, 7); 15];
        let mouse = color_packets(Kind::Mouse, &mice)[0];
        assert_eq!(mouse[3], 15);
        assert_eq!(&mouse[5..9], &[0, 9, 8, 7]);
        assert_eq!(&mouse[61..65], &[14, 9, 8, 7]);

        let mat = color_packets(Kind::Mousemat, &mice)[0];
        assert_eq!(&mat[5..8], &[9, 8, 7]);
        assert_eq!(mat[5 + 14 * 3], 9);

        let mut stand = vec![color(0, 0, 0); 9];
        stand[8] = color(4, 5, 6);
        let headset = color_packets(Kind::HeadsetStand, &stand)[0];
        assert_eq!(headset[3], 9);
        assert_eq!(&headset[17..20], &[4, 5, 6]);
    }

    #[test]
    fn key_tables_match_led_counts_and_matrices() {
        for layout in [
            Layout::Normal,
            Layout::K68,
            Layout::K70Lux,
            Layout::K70Mk2,
            Layout::K95Plat,
            Layout::K95,
        ] {
            let ids = key_ids(layout);
            assert_eq!(ids.len(), led_count(Kind::Keyboard(layout)));
            assert!(ids.iter().all(|id| usize::from(*id) < COLOR_PLANE));
            let positions = positions_for(Kind::Keyboard(layout));
            assert_eq!(positions.len(), ids.len());
        }
        assert_eq!(led_count(Kind::Keyboard(Layout::K55)), 3);
        assert_eq!(positions_for(Kind::Keyboard(Layout::K55)).len(), 3);

        let covered = |layout: Layout| {
            let (matrix, _) = matrix_for(layout).unwrap();
            let count = led_count(Kind::Keyboard(layout));
            let mut seen = vec![false; count];
            for &led in matrix {
                if led != u16::MAX && usize::from(led) < count {
                    seen[usize::from(led)] = true;
                }
            }
            seen.into_iter().filter(|placed| *placed).count()
        };
        assert_eq!(covered(Layout::K70Mk2), 116);
        assert_eq!(covered(Layout::K95), 135);
        assert_eq!(covered(Layout::K95Plat), 120);
        let bar = positions_for(Kind::Keyboard(Layout::K95Plat));
        assert!(bar[120..].iter().all(|point| point.y == 7.0));
    }
}
