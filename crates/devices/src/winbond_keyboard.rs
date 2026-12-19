//! Winbond gaming keyboards, including Pulsar PCMK and KT108.
//!
//! Reports follow OpenRGB `WinbondGamingKeyboardController` (GPL-2.0-or-later).
//! Open asks for the version string with `01 0D` and reads the reply with a
//! bounded wait. The layout defaults to ISO, and UK or JP in the version
//! string selects ISO or JIS. A Pulsar name containing TKL is a TKL board
//! with a logo light. Custom color is eight 64-byte writes with report id 1
//! and command 9. Each key color is scaled from 0-255 to 0-193 and placed
//! by the layout value. The keyboard saves the frame, so an unchanged frame
//! is not written again. OpenRGB LED updates write colors without selecting
//! custom mode; the port selects custom on a channel write so the keys show.
//! Key order follows OpenRGB's layout manager, including the swap insert
//! that places the full-size media keys ahead of Pause, the JIS yen swap
//! that replaces Backspace, and the sixty-percent Escape value of zero.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectWinbondGamingKeyboard";

const FULL_ISO: [(u8, u8, u32); 109] = [
    (0, 0, 65536),
    (0, 2, 65538),
    (0, 3, 65539),
    (0, 4, 65540),
    (0, 5, 65541),
    (0, 6, 65543),
    (0, 7, 65544),
    (0, 8, 65545),
    (0, 9, 65546),
    (0, 10, 65547),
    (0, 11, 65548),
    (0, 12, 65549),
    (0, 13, 65550),
    (0, 14, 65551),
    (0, 15, 65552),
    (0, 17, 65792),
    (0, 18, 65793),
    (0, 19, 65794),
    (0, 20, 65795),
    (0, 16, 65553),
    (1, 0, 65796),
    (1, 1, 65797),
    (1, 2, 65798),
    (1, 3, 65799),
    (1, 4, 65800),
    (1, 5, 65801),
    (1, 6, 65802),
    (1, 7, 65803),
    (1, 8, 65804),
    (1, 9, 65805),
    (1, 10, 65806),
    (1, 11, 65807),
    (1, 12, 65808),
    (1, 13, 66048),
    (1, 14, 66049),
    (1, 15, 66050),
    (1, 16, 66051),
    (1, 17, 66052),
    (1, 18, 66053),
    (1, 19, 66054),
    (1, 20, 66055),
    (2, 0, 66056),
    (2, 1, 66057),
    (2, 2, 66058),
    (2, 3, 66059),
    (2, 4, 66060),
    (2, 5, 66061),
    (2, 6, 66062),
    (2, 7, 66063),
    (2, 8, 66064),
    (2, 9, 66065),
    (2, 10, 66304),
    (2, 11, 66305),
    (2, 12, 66306),
    (2, 14, 66309),
    (2, 15, 66310),
    (2, 16, 66311),
    (2, 17, 66312),
    (2, 18, 66313),
    (2, 19, 66314),
    (2, 20, 66315),
    (3, 0, 66316),
    (3, 1, 66318),
    (3, 2, 66319),
    (3, 3, 66320),
    (3, 4, 66321),
    (3, 5, 66560),
    (3, 6, 66561),
    (3, 7, 66562),
    (3, 8, 66563),
    (3, 9, 66564),
    (3, 10, 66565),
    (3, 11, 66566),
    (3, 12, 66567),
    (3, 13, 66568),
    (3, 17, 66572),
    (3, 18, 66573),
    (3, 19, 66574),
    (4, 0, 66576),
    (4, 1, 66577),
    (4, 2, 66816),
    (4, 3, 66817),
    (4, 4, 66818),
    (4, 5, 66819),
    (4, 6, 66820),
    (4, 7, 66821),
    (4, 8, 66822),
    (4, 9, 66823),
    (4, 10, 66824),
    (4, 11, 66825),
    (4, 13, 66828),
    (4, 15, 66830),
    (4, 17, 66832),
    (4, 18, 66833),
    (4, 19, 67072),
    (4, 20, 67073),
    (5, 0, 67074),
    (5, 1, 67075),
    (5, 2, 67076),
    (5, 6, 67080),
    (5, 10, 67084),
    (5, 11, 67085),
    (5, 12, 67086),
    (5, 13, 67087),
    (5, 14, 67089),
    (5, 15, 67328),
    (5, 16, 67329),
    (5, 18, 67331),
    (5, 19, 67333),
];

const FULL_ANSI: [(u8, u8, u32); 108] = [
    (0, 0, 65536),
    (0, 2, 65538),
    (0, 3, 65539),
    (0, 4, 65540),
    (0, 5, 65541),
    (0, 6, 65543),
    (0, 7, 65544),
    (0, 8, 65545),
    (0, 9, 65546),
    (0, 10, 65547),
    (0, 11, 65548),
    (0, 12, 65549),
    (0, 13, 65550),
    (0, 14, 65551),
    (0, 15, 65552),
    (0, 17, 65792),
    (0, 18, 65793),
    (0, 19, 65794),
    (0, 20, 65795),
    (0, 16, 65553),
    (1, 0, 65796),
    (1, 1, 65797),
    (1, 2, 65798),
    (1, 3, 65799),
    (1, 4, 65800),
    (1, 5, 65801),
    (1, 6, 65802),
    (1, 7, 65803),
    (1, 8, 65804),
    (1, 9, 65805),
    (1, 10, 65806),
    (1, 11, 65807),
    (1, 12, 65808),
    (1, 13, 66048),
    (1, 14, 66049),
    (1, 15, 66050),
    (1, 16, 66051),
    (1, 17, 66052),
    (1, 18, 66053),
    (1, 19, 66054),
    (1, 20, 66055),
    (2, 0, 66056),
    (2, 1, 66057),
    (2, 2, 66058),
    (2, 3, 66059),
    (2, 4, 66060),
    (2, 5, 66061),
    (2, 6, 66062),
    (2, 7, 66063),
    (2, 8, 66064),
    (2, 9, 66065),
    (2, 10, 66304),
    (2, 11, 66305),
    (2, 12, 66306),
    (2, 13, 66307),
    (2, 14, 66309),
    (2, 15, 66310),
    (2, 16, 66311),
    (2, 17, 66312),
    (2, 18, 66313),
    (2, 19, 66314),
    (2, 20, 66315),
    (3, 0, 66316),
    (3, 1, 66318),
    (3, 2, 66319),
    (3, 3, 66320),
    (3, 4, 66321),
    (3, 5, 66560),
    (3, 6, 66561),
    (3, 7, 66562),
    (3, 8, 66563),
    (3, 9, 66564),
    (3, 10, 66565),
    (3, 11, 66566),
    (3, 13, 66568),
    (3, 17, 66572),
    (3, 18, 66573),
    (3, 19, 66574),
    (4, 0, 66576),
    (4, 2, 66816),
    (4, 3, 66817),
    (4, 4, 66818),
    (4, 5, 66819),
    (4, 6, 66820),
    (4, 7, 66821),
    (4, 8, 66822),
    (4, 9, 66823),
    (4, 10, 66824),
    (4, 11, 66825),
    (4, 13, 66828),
    (4, 15, 66830),
    (4, 17, 66832),
    (4, 18, 66833),
    (4, 19, 67072),
    (4, 20, 67073),
    (5, 0, 67074),
    (5, 1, 67075),
    (5, 2, 67076),
    (5, 6, 67080),
    (5, 10, 67084),
    (5, 11, 67085),
    (5, 12, 67086),
    (5, 13, 67087),
    (5, 14, 67089),
    (5, 15, 67328),
    (5, 16, 67329),
    (5, 18, 67331),
    (5, 19, 67333),
];

const FULL_JIS: [(u8, u8, u32); 110] = [
    (0, 0, 65536),
    (0, 2, 65538),
    (0, 3, 65539),
    (0, 4, 65540),
    (0, 5, 65541),
    (0, 6, 65543),
    (0, 7, 65544),
    (0, 8, 65545),
    (0, 9, 65546),
    (0, 10, 65547),
    (0, 11, 65548),
    (0, 12, 65549),
    (0, 13, 65550),
    (0, 14, 65551),
    (0, 15, 65552),
    (0, 17, 65792),
    (0, 18, 65793),
    (0, 19, 65794),
    (0, 20, 65795),
    (0, 16, 65553),
    (1, 0, 65796),
    (1, 1, 65797),
    (1, 2, 65798),
    (1, 3, 65799),
    (1, 4, 65800),
    (1, 5, 65801),
    (1, 6, 65802),
    (1, 7, 65803),
    (1, 8, 65804),
    (1, 9, 65805),
    (1, 10, 65806),
    (1, 11, 65807),
    (1, 12, 65808),
    (1, 13, 65809),
    (1, 14, 66049),
    (1, 15, 66050),
    (1, 16, 66051),
    (1, 17, 66052),
    (1, 18, 66053),
    (1, 19, 66054),
    (1, 20, 66055),
    (2, 0, 66056),
    (2, 1, 66057),
    (2, 2, 66058),
    (2, 3, 66059),
    (2, 4, 66060),
    (2, 5, 66061),
    (2, 6, 66062),
    (2, 7, 66063),
    (2, 8, 66064),
    (2, 9, 66065),
    (2, 10, 66304),
    (2, 11, 66305),
    (2, 12, 66306),
    (2, 13, 66307),
    (2, 14, 66309),
    (2, 15, 66310),
    (2, 16, 66311),
    (2, 17, 66312),
    (2, 18, 66313),
    (2, 19, 66314),
    (2, 20, 66315),
    (3, 0, 66316),
    (3, 1, 66318),
    (3, 2, 66319),
    (3, 3, 66320),
    (3, 4, 66321),
    (3, 5, 66560),
    (3, 6, 66561),
    (3, 7, 66562),
    (3, 8, 66563),
    (3, 9, 66564),
    (3, 10, 66565),
    (3, 11, 66566),
    (3, 12, 66567),
    (3, 13, 66568),
    (3, 17, 66572),
    (3, 18, 66573),
    (3, 19, 66574),
    (4, 0, 66576),
    (4, 1, 66577),
    (4, 2, 66816),
    (4, 3, 66817),
    (4, 4, 66818),
    (4, 5, 66819),
    (4, 6, 66820),
    (4, 7, 66821),
    (4, 8, 66822),
    (4, 9, 66823),
    (4, 10, 66824),
    (4, 11, 66825),
    (4, 13, 66828),
    (4, 15, 66830),
    (4, 17, 66832),
    (4, 18, 66833),
    (4, 19, 67072),
    (4, 20, 67073),
    (5, 0, 67074),
    (5, 1, 67075),
    (5, 2, 67076),
    (5, 6, 67080),
    (5, 10, 67084),
    (5, 11, 67085),
    (5, 12, 67086),
    (5, 13, 67087),
    (5, 14, 67089),
    (5, 15, 67328),
    (5, 16, 67329),
    (5, 18, 67331),
    (5, 19, 67333),
];

const TKL_ISO: [(u8, u8, u32); 88] = [
    (0, 0, 65536),
    (0, 2, 65538),
    (0, 3, 65539),
    (0, 4, 65540),
    (0, 5, 65541),
    (0, 6, 65543),
    (0, 7, 65544),
    (0, 8, 65545),
    (0, 9, 65546),
    (0, 10, 65547),
    (0, 11, 65548),
    (0, 12, 65549),
    (0, 13, 65550),
    (0, 14, 65551),
    (0, 15, 65552),
    (0, 16, 65553),
    (1, 0, 65796),
    (1, 1, 65797),
    (1, 2, 65798),
    (1, 3, 65799),
    (1, 4, 65800),
    (1, 5, 65801),
    (1, 6, 65802),
    (1, 7, 65803),
    (1, 8, 65804),
    (1, 9, 65805),
    (1, 10, 65806),
    (1, 11, 65807),
    (1, 12, 65808),
    (1, 13, 66048),
    (1, 14, 66049),
    (1, 15, 66050),
    (1, 16, 66051),
    (2, 0, 66056),
    (2, 1, 66057),
    (2, 2, 66058),
    (2, 3, 66059),
    (2, 4, 66060),
    (2, 5, 66061),
    (2, 6, 66062),
    (2, 7, 66063),
    (2, 8, 66064),
    (2, 9, 66065),
    (2, 10, 66304),
    (2, 11, 66305),
    (2, 12, 66306),
    (2, 14, 66309),
    (2, 15, 66310),
    (2, 16, 66311),
    (3, 0, 66316),
    (3, 1, 66318),
    (3, 2, 66319),
    (3, 3, 66320),
    (3, 4, 66321),
    (3, 5, 66560),
    (3, 6, 66561),
    (3, 7, 66562),
    (3, 8, 66563),
    (3, 9, 66564),
    (3, 10, 66565),
    (3, 11, 66566),
    (3, 12, 66567),
    (3, 13, 66568),
    (4, 0, 66576),
    (4, 1, 66577),
    (4, 2, 66816),
    (4, 3, 66817),
    (4, 4, 66818),
    (4, 5, 66819),
    (4, 6, 66820),
    (4, 7, 66821),
    (4, 8, 66822),
    (4, 9, 66823),
    (4, 10, 66824),
    (4, 11, 66825),
    (4, 13, 66828),
    (4, 15, 66830),
    (5, 0, 67074),
    (5, 1, 67075),
    (5, 2, 67076),
    (5, 6, 67080),
    (5, 10, 67084),
    (5, 11, 67085),
    (5, 12, 67086),
    (5, 13, 67087),
    (5, 14, 67089),
    (5, 15, 67328),
    (5, 16, 67329),
];

const TKL_ANSI: [(u8, u8, u32); 87] = [
    (0, 0, 65536),
    (0, 2, 65538),
    (0, 3, 65539),
    (0, 4, 65540),
    (0, 5, 65541),
    (0, 6, 65543),
    (0, 7, 65544),
    (0, 8, 65545),
    (0, 9, 65546),
    (0, 10, 65547),
    (0, 11, 65548),
    (0, 12, 65549),
    (0, 13, 65550),
    (0, 14, 65551),
    (0, 15, 65552),
    (0, 16, 65553),
    (1, 0, 65796),
    (1, 1, 65797),
    (1, 2, 65798),
    (1, 3, 65799),
    (1, 4, 65800),
    (1, 5, 65801),
    (1, 6, 65802),
    (1, 7, 65803),
    (1, 8, 65804),
    (1, 9, 65805),
    (1, 10, 65806),
    (1, 11, 65807),
    (1, 12, 65808),
    (1, 13, 66048),
    (1, 14, 66049),
    (1, 15, 66050),
    (1, 16, 66051),
    (2, 0, 66056),
    (2, 1, 66057),
    (2, 2, 66058),
    (2, 3, 66059),
    (2, 4, 66060),
    (2, 5, 66061),
    (2, 6, 66062),
    (2, 7, 66063),
    (2, 8, 66064),
    (2, 9, 66065),
    (2, 10, 66304),
    (2, 11, 66305),
    (2, 12, 66306),
    (2, 13, 66307),
    (2, 14, 66309),
    (2, 15, 66310),
    (2, 16, 66311),
    (3, 0, 66316),
    (3, 1, 66318),
    (3, 2, 66319),
    (3, 3, 66320),
    (3, 4, 66321),
    (3, 5, 66560),
    (3, 6, 66561),
    (3, 7, 66562),
    (3, 8, 66563),
    (3, 9, 66564),
    (3, 10, 66565),
    (3, 11, 66566),
    (3, 13, 66568),
    (4, 0, 66576),
    (4, 2, 66816),
    (4, 3, 66817),
    (4, 4, 66818),
    (4, 5, 66819),
    (4, 6, 66820),
    (4, 7, 66821),
    (4, 8, 66822),
    (4, 9, 66823),
    (4, 10, 66824),
    (4, 11, 66825),
    (4, 13, 66828),
    (4, 15, 66830),
    (5, 0, 67074),
    (5, 1, 67075),
    (5, 2, 67076),
    (5, 6, 67080),
    (5, 10, 67084),
    (5, 11, 67085),
    (5, 12, 67086),
    (5, 13, 67087),
    (5, 14, 67089),
    (5, 15, 67328),
    (5, 16, 67329),
];

const TKL_JIS: [(u8, u8, u32); 89] = [
    (0, 0, 65536),
    (0, 2, 65538),
    (0, 3, 65539),
    (0, 4, 65540),
    (0, 5, 65541),
    (0, 6, 65543),
    (0, 7, 65544),
    (0, 8, 65545),
    (0, 9, 65546),
    (0, 10, 65547),
    (0, 11, 65548),
    (0, 12, 65549),
    (0, 13, 65550),
    (0, 14, 65551),
    (0, 15, 65552),
    (0, 16, 65553),
    (1, 0, 65796),
    (1, 1, 65797),
    (1, 2, 65798),
    (1, 3, 65799),
    (1, 4, 65800),
    (1, 5, 65801),
    (1, 6, 65802),
    (1, 7, 65803),
    (1, 8, 65804),
    (1, 9, 65805),
    (1, 10, 65806),
    (1, 11, 65807),
    (1, 12, 65808),
    (1, 13, 65809),
    (1, 14, 66049),
    (1, 15, 66050),
    (1, 16, 66051),
    (2, 0, 66056),
    (2, 1, 66057),
    (2, 2, 66058),
    (2, 3, 66059),
    (2, 4, 66060),
    (2, 5, 66061),
    (2, 6, 66062),
    (2, 7, 66063),
    (2, 8, 66064),
    (2, 9, 66065),
    (2, 10, 66304),
    (2, 11, 66305),
    (2, 12, 66306),
    (2, 13, 66307),
    (2, 14, 66309),
    (2, 15, 66310),
    (2, 16, 66311),
    (3, 0, 66316),
    (3, 1, 66318),
    (3, 2, 66319),
    (3, 3, 66320),
    (3, 4, 66321),
    (3, 5, 66560),
    (3, 6, 66561),
    (3, 7, 66562),
    (3, 8, 66563),
    (3, 9, 66564),
    (3, 10, 66565),
    (3, 11, 66566),
    (3, 12, 66567),
    (3, 13, 66568),
    (4, 0, 66576),
    (4, 1, 66577),
    (4, 2, 66816),
    (4, 3, 66817),
    (4, 4, 66818),
    (4, 5, 66819),
    (4, 6, 66820),
    (4, 7, 66821),
    (4, 8, 66822),
    (4, 9, 66823),
    (4, 10, 66824),
    (4, 11, 66825),
    (4, 13, 66828),
    (4, 15, 66830),
    (5, 0, 67074),
    (5, 1, 67075),
    (5, 2, 67076),
    (5, 6, 67080),
    (5, 10, 67084),
    (5, 11, 67085),
    (5, 12, 67086),
    (5, 13, 67087),
    (5, 14, 67089),
    (5, 15, 67328),
    (5, 16, 67329),
];

const SIXTY_ISO: [(u8, u8, u32); 62] = [
    (0, 0, 0),
    (0, 1, 65797),
    (0, 2, 65798),
    (0, 3, 65799),
    (0, 4, 65800),
    (0, 5, 65801),
    (0, 6, 65802),
    (0, 7, 65803),
    (0, 8, 65804),
    (0, 9, 65805),
    (0, 10, 65806),
    (0, 11, 65807),
    (0, 12, 65808),
    (0, 13, 66048),
    (1, 0, 66056),
    (1, 1, 66057),
    (1, 2, 66058),
    (1, 3, 66059),
    (1, 4, 66060),
    (1, 5, 66061),
    (1, 6, 66062),
    (1, 7, 66063),
    (1, 8, 66064),
    (1, 9, 66065),
    (1, 10, 66304),
    (1, 11, 66305),
    (1, 12, 66306),
    (2, 0, 66316),
    (2, 1, 66318),
    (2, 2, 66319),
    (2, 3, 66320),
    (2, 4, 66321),
    (2, 5, 66560),
    (2, 6, 66561),
    (2, 7, 66562),
    (2, 8, 66563),
    (2, 9, 66564),
    (2, 10, 66565),
    (2, 11, 66566),
    (2, 12, 66567),
    (2, 13, 66568),
    (3, 0, 66576),
    (3, 1, 66577),
    (3, 2, 66816),
    (3, 3, 66817),
    (3, 4, 66818),
    (3, 5, 66819),
    (3, 6, 66820),
    (3, 7, 66821),
    (3, 8, 66822),
    (3, 9, 66823),
    (3, 10, 66824),
    (3, 11, 66825),
    (3, 13, 66828),
    (4, 0, 67074),
    (4, 1, 67075),
    (4, 2, 67076),
    (4, 6, 67080),
    (4, 10, 67084),
    (4, 11, 67085),
    (4, 12, 67086),
    (4, 13, 67087),
];

const SIXTY_ANSI: [(u8, u8, u32); 61] = [
    (0, 0, 0),
    (0, 1, 65797),
    (0, 2, 65798),
    (0, 3, 65799),
    (0, 4, 65800),
    (0, 5, 65801),
    (0, 6, 65802),
    (0, 7, 65803),
    (0, 8, 65804),
    (0, 9, 65805),
    (0, 10, 65806),
    (0, 11, 65807),
    (0, 12, 65808),
    (0, 13, 66048),
    (1, 0, 66056),
    (1, 1, 66057),
    (1, 2, 66058),
    (1, 3, 66059),
    (1, 4, 66060),
    (1, 5, 66061),
    (1, 6, 66062),
    (1, 7, 66063),
    (1, 8, 66064),
    (1, 9, 66065),
    (1, 10, 66304),
    (1, 11, 66305),
    (1, 12, 66306),
    (1, 13, 66307),
    (2, 0, 66316),
    (2, 1, 66318),
    (2, 2, 66319),
    (2, 3, 66320),
    (2, 4, 66321),
    (2, 5, 66560),
    (2, 6, 66561),
    (2, 7, 66562),
    (2, 8, 66563),
    (2, 9, 66564),
    (2, 10, 66565),
    (2, 11, 66566),
    (2, 13, 66568),
    (3, 0, 66576),
    (3, 2, 66816),
    (3, 3, 66817),
    (3, 4, 66818),
    (3, 5, 66819),
    (3, 6, 66820),
    (3, 7, 66821),
    (3, 8, 66822),
    (3, 9, 66823),
    (3, 10, 66824),
    (3, 11, 66825),
    (3, 13, 66828),
    (4, 0, 67074),
    (4, 1, 67075),
    (4, 2, 67076),
    (4, 6, 67080),
    (4, 10, 67084),
    (4, 11, 67085),
    (4, 12, 67086),
    (4, 13, 67087),
];

const SIXTY_JIS: [(u8, u8, u32); 63] = [
    (0, 0, 0),
    (0, 1, 65797),
    (0, 2, 65798),
    (0, 3, 65799),
    (0, 4, 65800),
    (0, 5, 65801),
    (0, 6, 65802),
    (0, 7, 65803),
    (0, 8, 65804),
    (0, 9, 65805),
    (0, 10, 65806),
    (0, 11, 65807),
    (0, 12, 65808),
    (0, 13, 65809),
    (1, 0, 66056),
    (1, 1, 66057),
    (1, 2, 66058),
    (1, 3, 66059),
    (1, 4, 66060),
    (1, 5, 66061),
    (1, 6, 66062),
    (1, 7, 66063),
    (1, 8, 66064),
    (1, 9, 66065),
    (1, 10, 66304),
    (1, 11, 66305),
    (1, 12, 66306),
    (1, 13, 66307),
    (2, 0, 66316),
    (2, 1, 66318),
    (2, 2, 66319),
    (2, 3, 66320),
    (2, 4, 66321),
    (2, 5, 66560),
    (2, 6, 66561),
    (2, 7, 66562),
    (2, 8, 66563),
    (2, 9, 66564),
    (2, 10, 66565),
    (2, 11, 66566),
    (2, 12, 66567),
    (2, 13, 66568),
    (3, 0, 66576),
    (3, 1, 66577),
    (3, 2, 66816),
    (3, 3, 66817),
    (3, 4, 66818),
    (3, 5, 66819),
    (3, 6, 66820),
    (3, 7, 66821),
    (3, 8, 66822),
    (3, 9, 66823),
    (3, 10, 66824),
    (3, 11, 66825),
    (3, 13, 66828),
    (4, 0, 67074),
    (4, 1, 67075),
    (4, 2, 67076),
    (4, 6, 67080),
    (4, 10, 67084),
    (4, 11, 67085),
    (4, 12, 67086),
    (4, 13, 67087),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Winbond keyboard: {err}"))
}

fn scale(value: u8) -> u8 {
    ((u16::from(value) * 0xC1) / 0xFF) as u8
}

fn layout_for(size: Size, layout: Layout) -> &'static [(u8, u8, u32)] {
    match (size, layout) {
        (Size::Full, Layout::Iso) => &FULL_ISO,
        (Size::Full, Layout::Ansi) => &FULL_ANSI,
        (Size::Full, Layout::Jis) => &FULL_JIS,
        (Size::Tkl, Layout::Iso) => &TKL_ISO,
        (Size::Tkl, Layout::Ansi) => &TKL_ANSI,
        (Size::Tkl, Layout::Jis) => &TKL_JIS,
        (Size::Sixty, Layout::Iso) => &SIXTY_ISO,
        (Size::Sixty, Layout::Ansi) => &SIXTY_ANSI,
        (Size::Sixty, Layout::Jis) => &SIXTY_JIS,
    }
}

#[derive(Clone, Copy)]
enum Size {
    Full,
    Tkl,
    Sixty,
}

#[derive(Clone, Copy)]
enum Layout {
    Iso,
    Ansi,
    Jis,
}

fn custom_mode() -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 1;
    packet[1] = 7;
    packet[5] = 0x0E;
    packet[6] = 10;
    packet[7] = 1;
    packet[8] = 2;
    packet[11] = 255;
    packet[16] = 1;
    packet
}

fn logo_packet(color: Color, speed: u8, full_color: bool) -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 1;
    packet[1] = 8;
    packet[5] = 0x0D;
    packet[7] = 1;
    packet[8] = speed;
    packet[9] = color.r;
    packet[10] = color.g;
    packet[11] = color.b;
    packet[16] = u8::from(full_color);
    packet
}

fn color_packets(keys: &[(u8, u8, u32)], colors: &[Color], hator: bool) -> [[u8; 64]; 8] {
    let mut packets = [[0u8; 64]; 8];
    for (index, packet) in packets.iter_mut().enumerate() {
        packet[0] = 1;
        packet[1] = 9;
        packet[4] = index as u8;
        packet[5] = if index == 7 { 0x12 } else { 0x36 };
    }
    for (index, color) in colors.iter().enumerate().take(keys.len()) {
        let mut value = keys[index].2;
        if value == 0 {
            continue;
        }
        if hator && value == 66307 {
            value = 66308;
        }
        let message = ((value >> 8) & 0xFF) as usize & 7;
        let slot = (value & 0xFF) as usize * 3 + 6;
        packets[message][slot] = scale(color.r);
        packets[message][slot + 1] = scale(color.g);
        packets[message][slot + 2] = scale(color.b);
    }
    packets
}

fn positions(keys: &[(u8, u8, u32)], logo: bool) -> Vec<Point2D> {
    let max_col = keys.iter().map(|key| key.1).max().unwrap_or(1).max(1);
    let max_row = keys.iter().map(|key| key.0).max().unwrap_or(1).max(1);
    let mut points: Vec<Point2D> = keys
        .iter()
        .map(|(row, column, _)| Point2D {
            x: f32::from(*column) / f32::from(max_col),
            y: f32::from(*row) / f32::from(max_row + u8::from(logo)),
        })
        .collect();
    if logo {
        points.push(Point2D { x: 1.0, y: 1.0 });
    }
    points
}

fn parse_layout(reply: &[u8], fallback: Layout) -> Layout {
    let start = reply[2..]
        .iter()
        .position(|byte| *byte > b' ')
        .map(|offset| offset + 2)
        .unwrap_or(reply.len());
    let text = String::from_utf8_lossy(&reply[start..]);
    let Some(at) = text.find("CVRGB") else {
        return fallback;
    };
    if at < 2 {
        return fallback;
    }
    match &text[at - 2..at] {
        "UK" => Layout::Iso,
        "JP" => Layout::Jis,
        _ => Layout::Ansi,
    }
}

fn read_layout(device: &HidDevice, fallback: Layout) -> Layout {
    let mut request = [0u8; 64];
    request[0] = 1;
    request[1] = 0x0D;
    if device.write(&request).is_err() {
        return fallback;
    }
    for _ in 0..10 {
        let mut reply = [0u8; 64];
        let Ok(read) = device.read_timeout(&mut reply, 150) else {
            continue;
        };
        if read == 0 || reply[0] != 1 || reply[1] != 0x0D || reply[4] != 0 {
            continue;
        }
        return parse_layout(&reply, fallback);
    }
    fallback
}

pub struct WinbondKeyboard {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
    keys: &'static [(u8, u8, u32)],
    logo: bool,
    hator: bool,
    custom: bool,
    last: Option<Vec<Color>>,
}

impl WinbondKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.usage_page() != 0xFF1B || info.usage() != 0x91 {
            return Err(io("unexpected usage"));
        }
        let product = info.product_string().unwrap_or("");
        let pulsar = product.contains("PCMK");
        let hator = !pulsar && (product.contains("Rockfall") || product.contains("Skyfall"));
        let size = if (pulsar || hator) && product.contains("TKL") {
            Size::Tkl
        } else if pulsar && product.contains("60") {
            Size::Sixty
        } else {
            Size::Full
        };
        let logo = pulsar && matches!(size, Size::Tkl);
        let device = info.open_device(api).map_err(io)?;
        let fallback = if hator { Layout::Ansi } else { Layout::Iso };
        let layout = read_layout(&device, fallback);
        let keys = layout_for(size, layout);
        let leds = keys.len() + usize::from(logo);
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "winbond-gaming-keyboard".into(),
                vendor: if pulsar {
                    "Pulsar".into()
                } else if hator {
                    "Hator".into()
                } else {
                    "Winbond".into()
                },
                model: "Winbond Gaming Keyboard".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: positions(keys, logo),
            device: Mutex::new(device),
            keys,
            logo,
            hator,
            custom: false,
            last: None,
        })
    }
}

impl RgbDevice for WinbondKeyboard {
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
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        let leds = self.keys.len() + usize::from(self.logo);
        if colors.len() != leds {
            return Err(io("unexpected LED count"));
        }
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        let packets = color_packets(self.keys, colors, self.hator);
        let device = self.device.lock().map_err(io)?;
        if !self.custom {
            device.write(&custom_mode()).map_err(io)?;
            if self.logo {
                device
                    .write(&logo_packet(Color::new(0, 0, 255), 0, true))
                    .map_err(io)?;
            }
        }
        for packet in packets {
            device.write(&packet).map_err(io)?;
        }
        if self.logo {
            device
                .write(&logo_packet(colors[self.keys.len()], 3, false))
                .map_err(io)?;
        }
        drop(device);
        self.custom = true;
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_packets_match_openrgb() {
        let mode = custom_mode();
        assert_eq!(&mode[..9], &[1, 7, 0, 0, 0, 0x0E, 10, 1, 2]);
        assert_eq!(mode[11], 255);
        assert_eq!(mode[16], 1);
        let mut colors = vec![Color::BLACK; FULL_ISO.len()];
        colors[0] = Color::new(255, 0, 0);
        let packets = color_packets(&FULL_ISO, &colors, false);
        assert_eq!(&packets[0][..6], &[1, 9, 0, 0, 0, 0x36]);
        assert_eq!(&packets[0][6..9], &[0xC1, 0, 0]);
        assert_eq!(&packets[7][..6], &[1, 9, 0, 0, 7, 0x12]);
        assert_eq!(FULL_ISO.len(), 109);
        assert_eq!(FULL_ISO[15], (0, 17, 65792));
        assert_eq!(FULL_ISO[19], (0, 16, 65553));
        assert_eq!(SIXTY_ISO[0].2, 0);
        assert_eq!(positions(&FULL_ISO, false).len(), FULL_ISO.len());
        assert_eq!(scale(255), 0xC1);
        let logo = logo_packet(Color::new(1, 2, 3), 3, false);
        assert_eq!(&logo[..12], &[1, 8, 0, 0, 0, 0x0D, 0, 1, 3, 1, 2, 3]);
        let mut reply = [0u8; 64];
        let text = b"2NUC,01,KB,FL,K221UKCVRGB";
        reply[2..2 + text.len()].copy_from_slice(text);
        assert!(matches!(parse_layout(&reply, Layout::Ansi), Layout::Iso));
    }

    #[test]
    fn the_catalog_row_is_the_winbond_keyboard() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x0416);
        assert_eq!(found[0].1, 0xB23C);
        assert_eq!(found[0].4, 0xFF1B);
        assert_eq!(found[0].5, 0x91);
    }
}
