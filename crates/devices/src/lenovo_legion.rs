//! Lenovo Legion Y740 and Legion 7 generations 5 and 6.
//!
//! Protocol facts follow OpenRGB's LenovoUSBController (GPL-2.0-or-later, detector
//! `DetectLenovoLegionUSBControllers`). Feature reports are 192 bytes and start with
//! report id `0x07`. Software mode is `0xB2` and closing the laptop sends `0xB1` so the
//! hardware buttons work again. A zone packet is `0xA0` plus the zone id, then a count
//! of at most 47 lights, then each light's id and red, green, blue. The keyboard layout
//! is read from the laptop: the Y740 also reports 15 or 17 inch. Nothing is saved.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectLenovoLegionUSBControllers";

const PACKET: usize = 192;
const REPORT_ID: u8 = 0x07;
const MAX_LEDS: usize = 0x2F;
const SOFTWARE_MODE: u8 = 0xB2;
const HARDWARE_MODE: u8 = 0xB1;

const NA: u32 = u32::MAX;

const Y760_ANSI: [u8; 145] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10,
    0x11, 0x12, 0x13, 0x14, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20, 0x21,
    0x22, 0x26, 0x27, 0x28, 0x29, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35,
    0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x40, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A,
    0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x67, 0x55, 0x56, 0x57, 0x6D, 0x6E, 0x58, 0x59, 0x5A,
    0x71, 0x72, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60, 0x77, 0x78, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66,
    0x68, 0x6A, 0x6B, 0x82, 0x83, 0x6F, 0x70, 0x87, 0x88, 0x73, 0x74, 0x75, 0x76, 0x8D, 0xA2, 0x79,
    0x7A, 0x7B, 0x7C, 0x7D, 0x89, 0x8A, 0x8B, 0x8E, 0x8F, 0x90, 0x91, 0x92, 0x93, 0xA7, 0x7F, 0x80,
    0x96, 0x97, 0x98, 0x99, 0x9A, 0x9B, 0x9C, 0x9D, 0x9E, 0x9F, 0xA0, 0xA1, 0xA3, 0xA4, 0xA5, 0xA6,
    0xA8,
];

const Y760_ISO: [u8; 143] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10,
    0x11, 0x12, 0x13, 0x14, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20, 0x21,
    0x22, 0x26, 0x27, 0x28, 0x29, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35,
    0x36, 0x37, 0x3A, 0x3B, 0x40, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C,
    0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x67, 0x55, 0x56, 0x57, 0x6D, 0x6E, 0x58, 0x59, 0x5A, 0x71, 0x72,
    0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60, 0x77, 0x78, 0x61, 0x62, 0x64, 0x65, 0x66, 0x68, 0x6A, 0x6C,
    0x81, 0x82, 0x83, 0x6F, 0x70, 0x87, 0x88, 0x73, 0x74, 0x75, 0x76, 0x8D, 0xA2, 0x79, 0x7A, 0x7B,
    0x7C, 0x7D, 0x89, 0x8A, 0x8B, 0x8E, 0x8F, 0x90, 0x91, 0x92, 0x93, 0xA7, 0x7F, 0x80, 0x96, 0x97,
    0x98, 0x99, 0x9A, 0x9B, 0x9C, 0x9D, 0x9E, 0x9F, 0xA0, 0xA1, 0xA3, 0xA4, 0xA5, 0xA6, 0xA8,
];

const Y760_JP: [u8; 149] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10,
    0x11, 0x12, 0x13, 0x14, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20, 0x21,
    0x22, 0x23, 0x26, 0x27, 0x28, 0x29, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34,
    0x35, 0x36, 0x37, 0x38, 0x25, 0x3A, 0x3B, 0x40, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4A, 0x4B, 0x4C, 0x61, 0x4D, 0x62, 0x4E, 0x4F, 0x50, 0x51, 0x67, 0x55, 0x56, 0x57, 0x6D, 0x6E,
    0x58, 0x59, 0x5A, 0x71, 0x72, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60, 0x77, 0x78, 0x63, 0x64, 0x65,
    0x66, 0x68, 0x6A, 0x6B, 0x82, 0x83, 0x6F, 0x70, 0x87, 0x88, 0x73, 0x74, 0x89, 0x75, 0x8A, 0x76,
    0x8B, 0x8C, 0x8D, 0xA2, 0x79, 0x7A, 0x7B, 0x7C, 0x7D, 0x8E, 0x8F, 0x90, 0x91, 0x92, 0x93, 0xA7,
    0x7F, 0x80, 0x96, 0x97, 0x98, 0x85, 0x86, 0x99, 0x9A, 0x9B, 0x9C, 0x9D, 0x9E, 0x9F, 0xA0, 0xA1,
    0xA3, 0xA4, 0xA5, 0xA6, 0xA8,
];

const Y760_LOGO: [u8; 13] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D,
];

const Y760_VENTS: [u8; 106] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10,
    0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20,
    0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30,
    0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40,
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50,
    0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60,
    0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A,
];

const Y760_NEON: [u8; 99] = [
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10,
    0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20,
    0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30,
    0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40,
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50,
    0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60,
    0x61, 0x62, 0x63,
];

const Y740_17_ANSI: [u8; 104] = [
    0x6E, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x7B, 0x7D, 0x5B, 0x60,
    0x65, 0x5F, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0F,
    0x8C, 0x5C, 0x61, 0x66, 0x64, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A,
    0x1B, 0x1C, 0x1D, 0x5D, 0x62, 0x67, 0x69, 0x1E, 0x8D, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25,
    0x26, 0x27, 0x28, 0x29, 0x2B, 0x8F, 0x5A, 0x63, 0x68, 0x6A, 0x2C, 0x8E, 0x2E, 0x2F, 0x30, 0x31,
    0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x39, 0x90, 0x53, 0x93, 0x3A, 0x3B, 0x7F, 0x3C, 0x3D, 0x91,
    0x3E, 0x40, 0x92, 0x86, 0x81, 0x4F, 0x54, 0x59,
];

const Y740_17_ISO: [u8; 103] = [
    0x6E, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x7B, 0x7D, 0x5B, 0x60,
    0x65, 0x5F, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0F,
    0x8C, 0x5C, 0x61, 0x66, 0x64, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A,
    0x1B, 0x1C, 0x94, 0x5D, 0x62, 0x67, 0x69, 0x1E, 0x8D, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25,
    0x26, 0x27, 0x28, 0x29, 0x2B, 0x5A, 0x63, 0x68, 0x6A, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32,
    0x33, 0x34, 0x35, 0x36, 0x37, 0x39, 0x90, 0x53, 0x93, 0x3A, 0x3B, 0x7F, 0x3C, 0x3D, 0x91, 0x3E,
    0x40, 0x92, 0x86, 0x81, 0x4F, 0x54, 0x59,
];

const Y740_15_ANSI: [u8; 90] = [
    0x6E, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x7B, 0x4C, 0x01, 0x02,
    0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0F, 0x8C, 0x10, 0x11, 0x12,
    0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x8D, 0x1F, 0x20, 0x21,
    0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2B, 0x8F, 0x2C, 0x8E, 0x2E, 0x2F, 0x30, 0x31,
    0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x39, 0x90, 0x3A, 0x3B, 0x7F, 0x3C, 0x3D, 0x91, 0x3E, 0x40,
    0x53, 0x4F, 0x54, 0x59, 0xC1, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6,
];

const Y740_15_ISO: [u8; 89] = [
    0x6E, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x7B, 0x7D, 0x01, 0x02,
    0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0F, 0x8C, 0x10, 0x11, 0x12,
    0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x94, 0x1E, 0x8D, 0x1F, 0x20, 0x21,
    0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32,
    0x33, 0x34, 0x35, 0x36, 0x37, 0x39, 0x90, 0x3A, 0x3B, 0x7F, 0x3C, 0x3D, 0x91, 0x3E, 0x40, 0x53,
    0x4F, 0x54, 0x59, 0xC1, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6,
];

const Y740_EXTRA: [u8; 4] = [0x97, 0x99, 0x98, 0x96];

const Y750_EXTRA: [u8; 3] = [0xAA, 0xAD, 0xAC];

const Y760_ANSI_MAP: [u32; 273] = [
    0, NA, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, NA, 21, 22, 23,
    24, 25, 26, 27, 28, 29, NA, 30, 31, 32, NA, 52, 33, 34, 35, 36, 37, NA, 38, 39, 40, 41, 42, 43,
    44, 45, 46, NA, 47, 48, 49, 50, 51, 53, NA, NA, NA, 54, NA, 55, 56, 57, NA, 58, 59, 60, 61, 62,
    63, 64, 65, 66, NA, 67, 68, 69, 70, NA, 72, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 90,
    91, NA, 92, 93, 94, 95, 71, 73, 74, 75, NA, 76, 77, 78, 79, 80, 81, 82, 83, 84, NA, 86, 88, 89,
    111, 113, 114, 96, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 85, NA, 87, NA, NA, 112, NA,
    115, NA, 97, 98, NA, 99, 100, 101, NA, 102, 103, 104, 105, 106, 107, 108, NA, 109, 110, 119,
    121, 123, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 116, 117, 118, NA, NA, NA, 120, 122,
    124, 125, 126, NA, 127, 128, 129, 130, NA, NA, NA, NA, 131, 132, 133, NA, 135, NA, NA, 140, NA,
    142, 144, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 136, NA, NA, NA, 141, 143,
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 134, 137, NA, 139, NA, NA, NA, NA, NA,
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 138, NA, NA, NA, NA, NA, NA,
];

const Y760_ISO_MAP: [u32; 273] = [
    0, NA, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, NA, 21, 22, 23,
    24, 25, 26, 27, 28, 29, NA, 30, 31, 32, NA, NA, 33, 34, 35, 36, 37, NA, 38, 39, 40, 41, 42, 43,
    44, 45, 46, NA, 47, 48, 49, NA, 50, 51, NA, NA, NA, 52, NA, 53, 54, 55, NA, 56, 57, 58, 59, 60,
    61, 62, 63, 64, NA, 65, 66, 67, 68, NA, 70, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 88,
    89, NA, NA, 90, 91, 92, 69, 71, 72, 73, NA, 74, 75, 76, 77, 78, 79, 80, 81, 82, NA, 84, 86, NA,
    109, 111, 112, 93, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 83, NA, 85, 87, NA, 110, NA,
    113, NA, 94, NA, 95, 97, 98, 99, NA, 100, 101, 102, 103, 104, 105, 106, NA, 107, 108, 117, 119,
    121, NA, NA, NA, 96, NA, NA, NA, NA, NA, NA, NA, NA, 114, 115, 116, NA, NA, NA, 118, 120, 122,
    123, 124, NA, 125, 126, 127, 128, NA, NA, NA, NA, 129, 130, 131, NA, 133, NA, NA, 138, NA, 140,
    142, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 134, NA, NA, NA, 139, 141, NA, NA,
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 132, 135, NA, 137, NA, NA, NA, NA, NA, NA, NA,
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 136, NA, NA, NA, NA, NA, NA,
];

const Y760_JP_MAP: [u32; 273] = [
    0, NA, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, NA, 21, 22, 23,
    24, 25, 26, 27, 28, 29, NA, 30, 31, 32, 33, 53, 34, 35, 36, 37, 38, NA, 39, 40, 41, 42, 43, 44,
    45, 46, 47, NA, 48, 49, 50, 51, 52, 54, NA, NA, NA, 55, NA, 56, 57, 58, NA, 59, 60, 61, 62, 63,
    64, 65, 66, 68, NA, 70, 71, 72, 73, NA, 75, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 67,
    69, NA, 93, 94, 95, 96, 74, 76, 77, 78, NA, 79, 80, 81, 82, 83, 84, 85, 86, 87, NA, 89, 91, NA,
    116, 118, 119, 97, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 88, NA, 90, 92, NA, 117, NA,
    120, NA, 98, 99, NA, 100, 101, 102, NA, 103, 104, 105, 106, 107, 109, 111, 113, 114, 115, 121,
    123, 125, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 108, 110, 112, NA, NA, NA, 122, 124,
    126, 127, 128, NA, 129, 130, 131, 132, 133, NA, NA, 134, 135, 136, 137, NA, 139, NA, NA, 144,
    NA, 146, 148, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 140, NA, NA, NA, 145,
    147, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 138, 141, NA, 143, NA, NA, NA, NA,
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 142, NA, NA, NA, NA, NA, NA,
];

const Y740_17_ANSI_MAP: [u32; 114] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, NA, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
    25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48,
    49, 50, NA, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71,
    72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, NA, 89, NA, 88, NA, 90, 91, 92,
    93, 94, NA, NA, 95, NA, 96, 97, 98, 99, 100, NA, NA, 101, 102, 103,
];

const Y740_17_ISO_MAP: [u32; 114] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, NA, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
    25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48,
    49, 50, NA, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, NA, NA, 69, 70,
    71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, NA, 88, NA, 87, NA, 89, 90, 91,
    92, 93, NA, NA, 94, NA, 95, 96, 97, 98, 99, NA, NA, 100, 101, 102,
];

const Y740_15_ANSI_MAP: [u32; 112] = [
    84, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, NA, 85, 14, 15, 16, 17, 18, 19, 20, 21, 22,
    23, 24, 25, 26, 27, 28, 86, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, NA, 87, 43,
    44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 88, 58, 59, 60, 61, 62, 63, 64, 65, 66,
    67, 68, 69, 70, 71, NA, 89, 72, 73, 74, 75, 76, NA, NA, NA, 77, 78, 79, NA, 80, NA, NA, NA, NA,
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 81, 82, 83, NA,
];

const Y740_15_ISO_MAP: [u32; 112] = [
    83, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, NA, 84, 14, 15, 16, 17, 18, 19, 20, 21, 22,
    23, 24, 25, 26, 27, 28, 85, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, NA, 86, 43,
    44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, NA, 87, 57, 58, 59, 60, 61, 62, 63, 64, 65,
    66, 67, 68, 69, 70, NA, 88, 71, 72, 73, 74, 75, NA, NA, NA, 76, 77, 78, NA, 79, NA, NA, NA, NA,
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 80, 81, 82, NA,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Ansi,
    Iso,
    Japan,
}

struct Span {
    label: &'static str,
    id: u8,
    leds: &'static [u8],
    columns: usize,
    map: &'static [u32],
}

pub struct LenovoLegion {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    spans: Vec<Span>,
    positions: Vec<Point2D>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Lenovo Legion: {err}"))
}

pub(crate) fn basic(instruction: u8) -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[0] = REPORT_ID;
    packet[1] = instruction;
    packet
}

pub(crate) fn zone_packets(zone_id: u8, leds: &[u8], colors: &[Color]) -> Vec<[u8; PACKET]> {
    let pairs: Vec<(u8, Color)> = leds.iter().copied().zip(colors.iter().copied()).collect();
    pairs
        .chunks(MAX_LEDS)
        .map(|chunk| {
            let mut packet = [0u8; PACKET];
            packet[0] = REPORT_ID;
            packet[1] = 0xA0 + zone_id;
            packet[2] = chunk.len() as u8;
            for (index, (led, color)) in chunk.iter().enumerate() {
                let offset = index * 4 + 4;
                packet[offset] = *led;
                packet[offset + 1] = color.r;
                packet[offset + 2] = color.g;
                packet[offset + 3] = color.b;
            }
            packet
        })
        .collect()
}

fn info_byte(dev: &HidDevice, id: u8) -> Option<u8> {
    if dev.send_feature_report(&basic(id)).is_err() {
        return None;
    }
    let mut reply = [0u8; PACKET];
    reply[0] = REPORT_ID;
    match dev.get_feature_report(&mut reply) {
        Ok(n) if n > 4 => Some(reply[4]),
        _ => None,
    }
}

fn y740_fifteen(byte: Option<u8>) -> bool {
    matches!(byte, Some(value) if value <= 100)
}

fn y740_kind(byte: Option<u8>) -> Kind {
    match byte {
        Some(value) if (16..=48).contains(&value) => Kind::Iso,
        _ => Kind::Ansi,
    }
}

fn y750_kind(byte: Option<u8>) -> Kind {
    match byte {
        Some(41) => Kind::Japan,
        Some(value) if (16..=40).contains(&value) => Kind::Iso,
        _ => Kind::Ansi,
    }
}

fn small_kind(pid: u16, byte: Option<u8>) -> Kind {
    match (pid, byte) {
        (_, Some(0x97)) => Kind::Japan,
        (0xC957, Some(0x91)) | (0xC967, Some(0x8F)) => Kind::Iso,
        _ => Kind::Ansi,
    }
}

fn keys(kind: Kind, fifteen: bool, y740: bool) -> Span {
    if y740 {
        return match (fifteen, kind) {
            (true, Kind::Iso) => span("Keyboard", 1, &Y740_15_ISO, 16, &Y740_15_ISO_MAP),
            (true, _) => span("Keyboard", 1, &Y740_15_ANSI, 16, &Y740_15_ANSI_MAP),
            (false, Kind::Iso) => span("Keyboard", 1, &Y740_17_ISO, 19, &Y740_17_ISO_MAP),
            (false, _) => span("Keyboard", 1, &Y740_17_ANSI, 19, &Y740_17_ANSI_MAP),
        };
    }
    match kind {
        Kind::Iso => span("Keyboard", 1, &Y760_ISO, 21, &Y760_ISO_MAP),
        Kind::Japan => span("Keyboard", 1, &Y760_JP, 21, &Y760_JP_MAP),
        Kind::Ansi => span("Keyboard", 1, &Y760_ANSI, 21, &Y760_ANSI_MAP),
    }
}

fn span(
    label: &'static str,
    id: u8,
    leds: &'static [u8],
    columns: usize,
    map: &'static [u32],
) -> Span {
    Span {
        label,
        id,
        leds,
        columns,
        map,
    }
}

fn plain(label: &'static str, id: u8, leds: &'static [u8]) -> Span {
    span(label, id, leds, 0, &[])
}

fn board(pid: u16, kind: Kind, fifteen: bool) -> Vec<Span> {
    let keyboard = keys(kind, fifteen, pid == 0xC935);
    match pid {
        0xC935 => vec![
            keyboard,
            plain("Logo", 1, &Y740_EXTRA[3..4]),
            plain("Power Button", 1, &Y740_EXTRA[0..1]),
            plain("Vents", 1, &Y740_EXTRA[1..2]),
            plain("USB Ports", 1, &Y740_EXTRA[2..3]),
        ],
        0xC956 => vec![
            keyboard,
            plain("Logo", 1, &Y750_EXTRA[0..1]),
            plain("Vents", 1, &Y750_EXTRA[1..2]),
            plain("Neon", 1, &Y750_EXTRA[2..3]),
        ],
        0xC968 => vec![
            keyboard,
            plain("Logo", 2, &Y760_LOGO),
            plain("Left vent", 3, &Y760_VENTS[0..27]),
            plain("Right vent", 3, &Y760_VENTS[27..54]),
            plain("Back Right vent", 3, &Y760_VENTS[54..80]),
            plain("Back Left vent", 3, &Y760_VENTS[80..106]),
            plain("Neon", 4, &Y760_NEON),
        ],
        0xC957 | 0xC967 => vec![keyboard],
        _ => Vec::new(),
    }
}

fn positions(columns: usize, map: &[u32], count: usize) -> Vec<Point2D> {
    if columns == 0 || map.is_empty() {
        return Vec::new();
    }
    let mut placed = vec![Point2D { x: 0.0, y: 0.0 }; count];
    let cols = columns as f32;
    let rows = map.len() as f32 / cols;
    for (index, &cell) in map.iter().enumerate() {
        if cell == NA || cell as usize >= count {
            continue;
        }
        let col = (index % columns) as f32;
        let row = (index / columns) as f32;
        placed[cell as usize] = Point2D {
            x: (col + 0.5) / cols - 0.5,
            y: (row + 0.5) / cols - rows / (2.0 * cols),
        };
    }
    placed
}

fn send(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.send_feature_report(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Lenovo Legion: {err}")))
}

impl LenovoLegion {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        if !matches!(pid, 0xC935 | 0xC956 | 0xC957 | 0xC967 | 0xC968) {
            return Err(io(format!("unexpected pid {pid:#06x}")));
        }
        let dev = info.open_device(api).map_err(io)?;
        send(&dev, &basic(SOFTWARE_MODE))?;
        let (kind, fifteen) = match pid {
            0xC935 => (
                y740_kind(info_byte(&dev, 0x04)),
                y740_fifteen(info_byte(&dev, 0x01)),
            ),
            0xC956 => (y750_kind(info_byte(&dev, 0x04)), false),
            0xC968 => (y750_kind(info_byte(&dev, 0x07)), false),
            0xC957 | 0xC967 => (small_kind(pid, info_byte(&dev, 0x01)), false),
            _ => (Kind::Ansi, false),
        };
        let spans = board(pid, kind, fifteen);
        let positions = spans
            .first()
            .map(|span| positions(span.columns, span.map, span.leds.len()))
            .unwrap_or_default();
        let channels = spans
            .iter()
            .enumerate()
            .map(|(index, span)| ChannelInfo {
                index,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: span.label.into(),
                default_led_count: span.leds.len(),
                max_led_count: span.leds.len(),
                resizable: false,
                requires_user_mapping: false,
            })
            .collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("lenovo-legion-{pid:04x}"),
                vendor: "Lenovo".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            dev: Mutex::new(dev),
            spans,
            positions,
        })
    }
}

impl Drop for LenovoLegion {
    fn drop(&mut self) {
        if let Ok(dev) = self.dev.get_mut() {
            let _ = send(dev, &basic(HARDWARE_MODE));
        }
    }
}

impl RgbDevice for LenovoLegion {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let Some(span) = self.spans.get(index) else {
            return Err(DeviceError::InvalidChannel(index));
        };
        if colors.len() != span.leds.len() {
            return Err(DeviceError::InvalidChannel(index));
        }
        let packets = zone_packets(span.id, span.leds, colors);
        let dev = self.dev.get_mut().map_err(io)?;
        for packet in &packets {
            send(dev, packet)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_bytes_and_a_split_color_packet() {
        assert_eq!(&basic(SOFTWARE_MODE)[..2], &[0x07, 0xB2]);
        assert_eq!(&basic(HARDWARE_MODE)[..2], &[0x07, 0xB1]);
        let leds: Vec<u8> = (0..48).collect();
        let colors = vec![Color { r: 1, g: 2, b: 3 }; 48];
        let packets = zone_packets(1, &leds, &colors);
        assert_eq!(packets.len(), 2);
        assert_eq!(&packets[0][..8], &[0x07, 0xA1, 47, 0x00, 0x00, 1, 2, 3]);
        assert_eq!(packets[0][4 + 46 * 4], 46);
        assert_eq!(&packets[1][..8], &[0x07, 0xA1, 1, 0x00, 47, 1, 2, 3]);
    }

    #[test]
    fn layout_bytes_follow_openrgb() {
        assert!(y740_fifteen(Some(100)));
        assert!(!y740_fifteen(Some(101)));
        assert!(!y740_fifteen(None));
        assert_eq!(y740_kind(Some(16)), Kind::Iso);
        assert_eq!(y740_kind(Some(49)), Kind::Ansi);
        assert_eq!(y750_kind(Some(41)), Kind::Japan);
        assert_eq!(y750_kind(Some(16)), Kind::Iso);
        assert_eq!(small_kind(0xC957, Some(0x91)), Kind::Iso);
        assert_eq!(small_kind(0xC967, Some(0x8F)), Kind::Iso);
        assert_eq!(small_kind(0xC967, Some(0x97)), Kind::Japan);
        assert_eq!(small_kind(0xC957, None), Kind::Ansi);
    }

    #[test]
    fn each_laptop_keeps_openrgb_zone_sizes() {
        let y740 = board(0xC935, Kind::Ansi, true);
        assert_eq!(y740.len(), 5);
        assert_eq!(y740[0].leds.len(), 90);
        assert_eq!(y740[0].leds[0], 0x6E);
        assert_eq!(y740[1].leds, &[0x96]);
        assert_eq!(y740[2].leds, &[0x97]);
        let y760 = board(0xC968, Kind::Japan, false);
        assert_eq!(y760[0].leds.len(), 149);
        assert_eq!(y760[1].id, 2);
        assert_eq!(y760[2].leds.len(), 27);
        assert_eq!(y760[6].leds.len(), 99);
        assert_eq!(y760[6].id, 4);
        assert_eq!(board(0xC956, Kind::Ansi, false).len(), 4);
        assert_eq!(board(0xC957, Kind::Iso, false).len(), 1);
        assert_eq!(board(0xC967, Kind::Ansi, false)[0].leds.len(), 145);
        let placed = positions(16, &Y740_15_ANSI_MAP, 90);
        assert_eq!(placed.len(), 90);
        assert!(placed[84].x < placed[0].x);
    }

    #[test]
    fn every_catalog_row_maps() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 5);
        for row in rows {
            assert!(
                !board(row.1 as u16, Kind::Ansi, false).is_empty(),
                "{:#06x}",
                row.1
            );
        }
    }
}
