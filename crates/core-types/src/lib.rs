#![forbid(unsafe_code)]

mod config_store;
pub use config_store::ConfigStore;
pub mod ipc;
pub mod room;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

/// Antler's matrix order for the A75 ANSI, shared by rendering and packet encoding.
pub const A75_ANSI_KEYS: [u8; 82] = [
    0x80, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x8B, 0x8C, 0x8D, 0x8E, 0x95, 0x96,
    0x97, 0x98, 0x99, 0x9A, 0x9B, 0x9C, 0x9D, 0x9E, 0x9F, 0xA0, 0xA1, 0xA2, 0xA4, 0xAA, 0xAB, 0xAC,
    0xAD, 0xAE, 0xAF, 0xB0, 0xB1, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB9, 0xBF, 0xC0, 0xC1, 0xC2,
    0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xCC, 0xCE, 0xD4, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA,
    0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE1, 0xE2, 0xE3, 0xE9, 0xEA, 0xEB, 0xEF, 0xF3, 0xF4, 0xF5, 0xF7,
    0xF8, 0xF9,
];

/// The Antler IDs address a sparse 6 × 21 matrix starting at 0x80.
/// Preserve wire order and place each active slot at its ANSI keycap center.
/// Positions are in key widths from Esc, with a quarter-unit gap above
/// the number row and a quarter-unit drop for the inverted-T arrow cluster.
fn a75_key_position(id: u8) -> Point2D {
    let slot = id - 0x80;
    let row = slot / 21;
    let col = slot % 21;
    let x = f32::from(col);
    let center = match (row, col) {
        (0, 0) => 0.0,
        (0, 2..=5) => x - 0.75,
        (0, 6..=9) => x - 0.5,
        (0, 10..=13) => x - 0.25,
        (0, 14) => 14.0,
        (1..=4, 15) => 15.25, // Home through End
        (1, 0..=12) => x,
        (1, 13) => 13.5, // Backspace
        (2, 0) => 0.25,  // Tab
        (2, 1..=12) => x + 0.5,
        (2, 13) => 13.75, // Backslash
        (3, 0) => 0.375,  // Caps Lock
        (3, 1..=11) => x + 0.75,
        (3, 13) => 13.375, // Enter
        (4, 0) => 0.625,   // Left Shift
        (4, 2..=11) => x + 0.25,
        (4, 13) => 12.625, // Right Shift
        (4, 14) => 14.25,  // Up
        (5, 0..=2) => 0.125 + x * 1.25,
        (5, 6) => 6.375, // Space
        (5, 10..=12) => x,
        (5, 14..=16) => x - 0.75,
        _ => unreachable!("inactive slot in A75_ANSI_KEYS"),
    };
    let y = match (row, col) {
        (0, _) => 0.0,
        (4, 14) | (5, 14..=16) => f32::from(row) + 0.5,
        _ => f32::from(row) + 0.25,
    };
    Point2D {
        x: center / 15.25 - 0.5,
        y: y / 5.5 - 0.5,
    }
}

/// Per-device RGB channel calibration multipliers (`0.0..=1.0`, default `1.0`).
/// Applied once when translating intended scene colors into device hardware output.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorCalibration {
    #[serde(default = "unit_density")]
    pub r: f32,
    #[serde(default = "unit_density")]
    pub g: f32,
    #[serde(default = "unit_density")]
    pub b: f32,
}

impl Default for ColorCalibration {
    fn default() -> Self {
        Self {
            r: 1.0,
            g: 1.0,
            b: 1.0,
        }
    }
}

impl ColorCalibration {
    pub fn clamped(self) -> Self {
        let clamp = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                1.0
            }
        };
        Self {
            r: clamp(self.r),
            g: clamp(self.g),
            b: clamp(self.b),
        }
    }

    pub fn is_identity(self) -> bool {
        let c = self.clamped();
        (c.r - 1.0).abs() < 1e-4 && (c.g - 1.0).abs() < 1e-4 && (c.b - 1.0).abs() < 1e-4
    }

    pub fn apply(self, color: Color) -> Color {
        let c = self.clamped();
        Color {
            r: ((color.r as f32) * c.r).round().clamp(0.0, 255.0) as u8,
            g: ((color.g as f32) * c.g).round().clamp(0.0, 255.0) as u8,
            b: ((color.b as f32) * c.b).round().clamp(0.0, 255.0) as u8,
        }
    }

    pub fn apply_slice(self, colors: &mut [Color]) {
        if self.is_identity() {
            return;
        }
        for c in colors {
            *c = self.apply(*c);
        }
    }
}

/// Core RGB color value (8-bit per channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };
    pub const WHITE: Self = Self {
        r: 255,
        g: 255,
        b: 255,
    };
    pub const IDENTIFY_CYAN: Self = Self {
        r: 120,
        g: 235,
        b: 255,
    };
    pub const CALIBRATE_GREEN: Self = Self {
        r: 92,
        g: 230,
        b: 165,
    };
    pub const CALIBRATE_TIP_RED: Self = Self {
        r: 255,
        g: 64,
        b: 84,
    };

    // halo-iro brand diffusion palette
    pub const MISTY_LAVENDER: Self = Self {
        r: 230,
        g: 225,
        b: 242,
    };
    pub const POWDER_BLUE: Self = Self {
        r: 220,
        g: 234,
        b: 245,
    };
    pub const MUTED_BLUSH: Self = Self {
        r: 243,
        g: 226,
        b: 232,
    };
    pub const PALE_MINT: Self = Self {
        r: 225,
        g: 240,
        b: 234,
    };

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Linearly interpolate between two colors (`t` clamped to 0.0..=1.0).
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| -> u8 {
            ((a as f32) + ((b as f32) - (a as f32)) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self {
            r: mix(self.r, other.r),
            g: mix(self.g, other.g),
            b: mix(self.b, other.b),
        }
    }

    /// Scale brightness cleanly (`factor` in 0.0..=1.0).
    pub fn scale(self, factor: f32) -> Self {
        let f = factor.clamp(0.0, 1.0);
        Self {
            r: ((self.r as f32) * f).round() as u8,
            g: ((self.g as f32) * f).round() as u8,
            b: ((self.b as f32) * f).round() as u8,
        }
    }

    /// Convert HSV (h: 0..360, s: 0..1, v: 0..1) into RGB.
    pub fn from_hsv(h: f32, s: f32, v: f32) -> Self {
        let h = h.rem_euclid(360.0);
        let s = s.clamp(0.0, 1.0);
        let v = v.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = v - c;
        let (r1, g1, b1) = match h {
            h if h < 60.0 => (c, x, 0.0),
            h if h < 120.0 => (x, c, 0.0),
            h if h < 180.0 => (0.0, c, x),
            h if h < 240.0 => (0.0, x, c),
            h if h < 300.0 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        Self {
            r: ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
            g: ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
            b: ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        }
    }
}

/// Normalized 2D coordinate on the halo-iro spatial canvas (0.0..=1.0).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point2D {
    pub x: f32,
    pub y: f32,
}

impl Default for Point2D {
    fn default() -> Self {
        Self { x: 0.5, y: 0.5 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceBus {
    UsbHid,
    WindowsLampArray,
    NvapiI2c,
    AmdAdlxI2c,
    IntelIgclI2c,
    SmbusPawnIo,
    NetworkWled,
    Extended,
    VirtualMock,
}

/// Visual & physical templates selectable in the Signal Identify Wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceTemplate {
    CaseFan,
    MirroredFanHub,
    LedStrip,
    AioPump,
    RamStick,
    Gpu,
    Keyboard,
    Mouse,
    MotherboardZone,
    CustomZone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceSyncMode {
    FullDynamic,
    StaticOnly,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceCategory {
    Keyboard,
    Mouse,
    CaseFans,
    AioCooler,
    Gpu,
    Ram,
    Motherboard,
    LedStrip,
    Headset,
    DeskMat,
    #[default]
    Other,
}

/// Use a controller's count when available. Passive splitters mirror one strip.
pub fn recommended_led_count(category: DeviceCategory, hw_default: Option<usize>) -> usize {
    hw_default.filter(|n| *n > 0).unwrap_or(match category {
        DeviceCategory::CaseFans => 12,
        DeviceCategory::AioCooler => 16,
        DeviceCategory::LedStrip => 30,
        DeviceCategory::Ram | DeviceCategory::Motherboard => 8,
        _ => 12,
    })
}

/// Lighting preference only. Brand strings never enable a transport.
pub fn is_webhid_peripheral(vid: u16, usage_page: u16, manufacturer: &str, product: &str) -> bool {
    if matches!(vid, 0x352d | 0x3434) || usage_page == 0xff60 {
        return true;
    }
    const BRANDS: &[&str] = &[
        "drunkdeer",
        "keychron",
        "lemokey",
        "nuphy",
        "melgeek",
        "monsgeek",
        "akko",
        "madlions",
        "fgg",
        "attackshark",
        "aula",
        "mchose",
        "epomaker",
        "chilkey",
        "vxe",
        "vgn",
        "atk",
        "lamzu",
        "pulsar",
        "wlmouse",
        "finalmouse",
        "scyrox",
        "ninjutso",
        "arbiterstudio",
        "kreo",
    ];
    [manufacturer, product].iter().any(|s| {
        let name = s.to_ascii_lowercase();
        let compact: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
        BRANDS.iter().any(|b| {
            if b.len() <= 3 {
                name.split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|t| t == *b)
            } else {
                compact.contains(*b)
            }
        })
    })
}

/// A single addressable channel or zone exposed by a hardware controller.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelInfo {
    pub default_sync_mode: DeviceSyncMode,
    pub index: usize,
    pub hardware_label: String,
    pub default_led_count: usize,
    pub max_led_count: usize,
    pub resizable: bool,
    pub requires_user_mapping: bool,
}

/// Persistent user customization for a channel (created via Wizard or Settings).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelMapping {
    #[serde(default)]
    pub sync_mode: Option<DeviceSyncMode>,
    pub device_id: String,
    pub channel_index: usize,
    #[serde(default)]
    pub nickname: Option<String>,
    #[serde(default)]
    pub auto_nickname: String,
    #[serde(default)]
    pub category: DeviceCategory,
    #[serde(default)]
    pub auto_classified: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub locked: bool,
    /// Populated only from a live descriptor, never from a saved file.
    #[serde(skip)]
    pub physical_positions: Vec<Point2D>,
    pub template: DeviceTemplate,
    pub led_count: usize,
    // Older saved mappings may contain a manual calibration. Preserve it until Auto.
    #[serde(default = "default_true")]
    pub led_count_calibrated: bool,
    /// For passive mirrored splitters (e.g., Thermalright 8-port ARGB hub).
    pub mirrored_copies: u8,
    pub position: Point2D,
    pub scale: f32,
    pub rotation_deg: f32,
    pub enabled: bool,
}

impl ChannelMapping {
    /// Generate default relative LED coordinates on the 2D canvas based on the chosen template.
    pub fn generate_led_positions(&self) -> Vec<Point2D> {
        let count = self.led_count.max(1);
        let radius = 0.08 * self.scale.clamp(0.3, 3.0);
        let angle_offset = self.rotation_deg.to_radians();
        if self.physical_positions.len() == count {
            let (sin, cos) = angle_offset.sin_cos();
            return self
                .physical_positions
                .iter()
                .map(|p| {
                    let (x, y) = (p.x * radius * 3.2, p.y * radius * 3.2);
                    Point2D {
                        x: (self.position.x + x * cos - y * sin).clamp(0.0, 1.0),
                        y: (self.position.y + x * sin + y * cos).clamp(0.0, 1.0),
                    }
                })
                .collect();
        }

        match self.template {
            DeviceTemplate::CaseFan | DeviceTemplate::MirroredFanHub | DeviceTemplate::AioPump => {
                (0..count)
                    .map(|i| {
                        let theta =
                            angle_offset + (i as f32 / count as f32) * std::f32::consts::TAU;
                        Point2D {
                            x: (self.position.x + radius * theta.cos()).clamp(0.0, 1.0),
                            y: (self.position.y + radius * theta.sin()).clamp(0.0, 1.0),
                        }
                    })
                    .collect()
            }
            DeviceTemplate::RamStick => (0..count)
                .map(|i| {
                    let frac = if count == 1 {
                        0.5
                    } else {
                        i as f32 / (count - 1) as f32
                    };
                    let dy = (frac - 0.5) * radius * 2.4;
                    Point2D {
                        x: (self.position.x - dy * angle_offset.sin()).clamp(0.0, 1.0),
                        y: (self.position.y + dy * angle_offset.cos()).clamp(0.0, 1.0),
                    }
                })
                .collect(),
            DeviceTemplate::Keyboard
                if count == A75_ANSI_KEYS.len()
                    && matches!(
                        self.device_id.as_str(),
                        "drunkdeer-a75" | "virtual::drunkdeer-a75"
                    ) =>
            {
                let (sin, cos) = angle_offset.sin_cos();
                A75_ANSI_KEYS
                    .iter()
                    .map(|&id| {
                        let key = a75_key_position(id);
                        let (dx, dy) = (key.x * radius * 3.2, key.y * radius * 1.4);
                        Point2D {
                            x: (self.position.x + dx * cos - dy * sin).clamp(0.0, 1.0),
                            y: (self.position.y + dx * sin + dy * cos).clamp(0.0, 1.0),
                        }
                    })
                    .collect()
            }
            DeviceTemplate::Keyboard => {
                let cols = ((count as f32).sqrt() * 2.2).ceil().max(1.0) as usize;
                let rows = count.div_ceil(cols).max(1);
                (0..count)
                    .map(|i| {
                        let col = i % cols;
                        let row = i / cols;
                        let fx = if cols == 1 {
                            0.5
                        } else {
                            col as f32 / (cols - 1) as f32
                        };
                        let fy = if rows == 1 {
                            0.5
                        } else {
                            row as f32 / (rows - 1) as f32
                        };
                        let (sn, cs) = angle_offset.sin_cos();
                        let (dx, dy) = ((fx - 0.5) * radius * 3.2, (fy - 0.5) * radius * 1.4);
                        Point2D {
                            x: (self.position.x + dx * cs - dy * sn).clamp(0.0, 1.0),
                            y: (self.position.y + dx * sn + dy * cs).clamp(0.0, 1.0),
                        }
                    })
                    .collect()
            }
            _ => {
                // Horizontal bar (GPU, LED Strip, MotherboardZone, Mouse, CustomZone)
                (0..count)
                    .map(|i| {
                        let frac = if count == 1 {
                            0.5
                        } else {
                            i as f32 / (count - 1) as f32
                        };
                        let dx = (frac - 0.5) * radius * 2.6;
                        Point2D {
                            x: (self.position.x + dx * angle_offset.cos()).clamp(0.0, 1.0),
                            y: (self.position.y + dx * angle_offset.sin()).clamp(0.0, 1.0),
                        }
                    })
                    .collect()
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceDescriptor {
    #[serde(default)]
    pub is_webhid_peripheral: bool,
    pub default_sync_mode: DeviceSyncMode,
    pub id: String,
    pub vendor: String,
    pub model: String,
    pub bus: DeviceBus,
    pub requires_pawnio: bool,
    pub fully_supported: bool,
    pub channels: Vec<ChannelInfo>,
}

#[derive(Debug, Error)]
pub enum DeviceError {
    #[error("transient hardware I/O failure: {0}")]
    TransientIo(String),
    #[error("hardware I/O failure: {0}")]
    Io(String),
    #[error("device channel {0} out of range")]
    InvalidChannel(usize),
    #[error("PawnIO kernel driver is not enabled by the user")]
    PawnIoDisabled,
    #[error("global hardware bus mutex busy: {0}")]
    BusBusy(String),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HardwareMode {
    Rainbow,
    Gradient,
    Whirling,
    Breathing,
    Stacking,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HardwareScene {
    pub mode: HardwareMode,
    pub primary: Color,
    pub secondary: Color,
    pub brightness: f32,
    pub speed: f32,
}

/// Core hardware abstraction implemented by every real or virtual RGB controller.
pub trait RgbDevice: Send + Sync {
    fn usb_pair(&self) -> Option<(u16, u16)> {
        None
    }
    fn hardware_capable(&self) -> bool {
        false
    }
    fn play_hardware(&mut self, _scene: HardwareScene) -> Result<bool, DeviceError> {
        Ok(false)
    }
    /// Optional volatile controller animation. Unsupported hardware keeps its last frame.
    fn handoff_on_quit(
        &mut self,
        _effect: &EffectSpec,
        _primary: Color,
        _secondary: Color,
        _brightness: f32,
        _speed: f32,
    ) -> Result<(), DeviceError> {
        Ok(())
    }
    /// Multi-output boards can switch each header independently.
    fn handoff_channel(&mut self, channel: usize, scene: &Handoff) -> Result<(), DeviceError> {
        if channel == 0 {
            self.handoff_on_quit(
                &scene.effect,
                scene.primary,
                scene.secondary,
                scene.brightness,
                scene.speed,
            )?;
        }
        Ok(())
    }
    /// Set when the controller drops back to its own lighting after a quiet spell.
    /// The device worker then calls [`RgbDevice::refresh`] after this much silence.
    fn refresh_interval(&self) -> Option<std::time::Duration> {
        None
    }
    /// Repeats enough of the last frame to keep a still color showing.
    fn refresh(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
    fn category(&self) -> Option<DeviceCategory> {
        None
    }
    /// Fixed channels have a known count. A resizable passive header only has a limit.
    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        (!info.resizable).then_some(info.default_led_count)
    }
    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }
    fn unavailable(&self) -> bool {
        false
    }
    fn descriptor(&self) -> &DeviceDescriptor;
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError>;
    /// A static target supersedes any queued animation, even on a return to the previous color.
    fn try_write_static(
        &mut self,
        channel_index: usize,
        leds: &[Color],
    ) -> Result<bool, DeviceError> {
        self.try_write_channel(channel_index, leds)
    }
    /// The render loop retries the latest frame when a device defers an update.
    fn try_write_channel(
        &mut self,
        channel_index: usize,
        leds: &[Color],
    ) -> Result<bool, DeviceError> {
        self.write_channel(channel_index, leds)?;
        Ok(true)
    }
}

/// Fully resolved channel settings for a volatile onboard animation.
#[derive(Debug, Clone)]
pub struct Handoff {
    pub effect: EffectSpec,
    pub primary: Color,
    pub secondary: Color,
    pub brightness: f32,
    pub speed: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MusicMode {
    Spectrum,
    BassPulse,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MusicColorStyle {
    Rainbow,
    PrimarySecondary,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomAnimationMode {
    #[default]
    Static,
    Breathing,
    Cycle,
    MusicReactive,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomCycleMotion {
    #[default]
    Auto,
    Circular,
    TopToBottom,
}

fn is_default_value<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

fn is_unit_f32(v: &f32) -> bool {
    (*v - 1.0).abs() <= 1e-5
}

/// Active lighting effect configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EffectSpec {
    Music {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        sensitivity: f32,
        mode: MusicMode,
        color_style: MusicColorStyle,
    },
    /// Physical LED order, independent of the channel's canvas transform, with optional animation overlay.
    CustomLeds {
        per_led_colors: Vec<Color>,
        #[serde(default, skip_serializing_if = "is_default_value")]
        animation: CustomAnimationMode,
        #[serde(default, skip_serializing_if = "is_default_value")]
        motion: CustomCycleMotion,
        #[serde(default = "unit_density", skip_serializing_if = "is_unit_f32")]
        speed: f32,
        #[serde(default = "unit_density", skip_serializing_if = "is_unit_f32")]
        sensitivity: f32,
    },
    /// Smooth holographic pastel pink, lavender, and blue cycle with brief soft yellow shimmer.
    HaloIro {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
        brightness: f32,
        #[serde(default = "unit_density")]
        density: f32,
        #[serde(default)]
        angle_deg: f32,
    },
    /// Smooth Lavender -> Pink -> Warm Orange-Yellow loop.
    HaloIroV2 {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
        brightness: f32,
        #[serde(default = "unit_density")]
        density: f32,
        #[serde(default)]
        angle_deg: f32,
    },
    PastelDiffusion {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
        brightness: f32,
    },
    #[serde(alias = "static")]
    StaticColor { color: Color, brightness: f32 },
    RainbowCycle {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
    },
    SpectrumWave {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        #[serde(default = "unit_density")]
        density: f32,
        #[serde(default)]
        reverse: bool,
        speed: f32,
        angle_deg: f32,
        saturation: f32,
        brightness: f32,
    },
    BreathingHalo {
        #[serde(default)]
        dual_color: bool,
        primary: Color,
        secondary: Color,
        speed: f32,
        brightness: f32,
    },
    /// Full-surface constant tint driven by the global primary color.
    SolidColor,
    /// Slow organic ribbons blending the global primary and secondary colors.
    AuroraDrift {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
    },
    /// Gentle amber-to-peach candle glow with a soft flicker.
    WarmCandle {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
    },
    /// Sparkling multi-zone starlight shimmer in the active pastel palette.
    Starlight {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
        #[serde(default = "unit_density")]
        density: f32,
        #[serde(default = "unit_density")]
        brightness: f32,
    },
    /// Smooth temporal crossfade cycling between primary and secondary tints.
    ColorShift {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
        #[serde(default = "unit_density")]
        brightness: f32,
    },
    /// Mirrors the captured monitor content onto the mapped LEDs. When no
    /// screen frame is available the renderer falls back to a smooth blend of
    /// the global primary/secondary colors (UAC prompts, lock screen, ...).
    AmbientScreen {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
        brightness: f32,
        #[serde(default)]
        picture_mode: AmbientPictureMode,
    },
    /// High-contrast cyan-to-magenta cyber neon wave with diagonal motion.
    NeonShift {
        speed: f32,
        #[serde(default = "unit_density")]
        brightness: f32,
        /// Optional editable palette; absent preserves the original neon colors.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
    },
    /// Multi-harmonic swirling plasma field across the 2D canvas.
    PlasmaFlow {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
        #[serde(default = "unit_density")]
        density: f32,
        #[serde(default = "unit_density")]
        brightness: f32,
    },
    /// Warm rising flame gradient with organic ember glow.
    FireEmber {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
        #[serde(default = "unit_density")]
        brightness: f32,
    },
    /// Cascading emerald/cyan digital rain columns across the layout.
    DigitalRain {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<Vec<Color>>,
        speed: f32,
        #[serde(default = "unit_density")]
        density: f32,
        #[serde(default = "unit_density")]
        brightness: f32,
    },
}

impl EffectSpec {
    /// Optional explicit palette; empty arrays are treated as the legacy palette.
    pub fn palette_colors(&self) -> Option<&[Color]> {
        match self {
            Self::Music { palette, .. }
            | Self::HaloIro { palette, .. }
            | Self::HaloIroV2 { palette, .. }
            | Self::PastelDiffusion { palette, .. }
            | Self::RainbowCycle { palette, .. }
            | Self::SpectrumWave { palette, .. }
            | Self::AuroraDrift { palette, .. }
            | Self::WarmCandle { palette, .. }
            | Self::Starlight { palette, .. }
            | Self::ColorShift { palette, .. }
            | Self::AmbientScreen { palette, .. }
            | Self::NeonShift { palette, .. }
            | Self::PlasmaFlow { palette, .. }
            | Self::FireEmber { palette, .. }
            | Self::DigitalRain { palette, .. } => palette.as_deref().filter(|p| !p.is_empty()),
            _ => None,
        }
    }
}

/// Color grading applied to `EffectSpec::AmbientScreen` captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbientPictureMode {
    /// Natural sRGB screen mirror without extra saturation or warmth.
    #[default]
    Standard,
    /// Punchier chroma boost for colorful desktop apps and games.
    Vivid,
    /// Slightly warmer, softer highlight roll-off suited for movies.
    Cinema,
}

fn unit_density() -> f32 {
    1.0
}

impl Default for EffectSpec {
    fn default() -> Self {
        Self::HaloIro {
            speed: 1.0,
            brightness: 0.95,
            density: 1.0,
            angle_deg: 0.0,
            palette: None,
        }
    }
}

/// Wizard override state for live "Ping & Identify" and LED-Count calibration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdentifySession {
    pub device_id: String,
    pub channel_index: usize,
    /// When `Some(n)`, lights LEDs `0..n-1` green and LED `n-1` bright red.
    pub calibrate_led_count: Option<usize>,
}

/// A saved lighting scene: effect plus the global palette, brightness and speed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneProfile {
    pub name: String,
    pub effect: EffectSpec,
    pub brightness: f32,
    pub speed: f32,
    pub primary_color: Color,
    pub secondary_color: Color,
}

/// Seed profiles created on first run whenever the saved config has none.
pub fn default_profiles() -> Vec<SceneProfile> {
    let pink = Color {
        r: 248,
        g: 178,
        b: 218,
    }; // #F8B2DA
    let lavender = Color {
        r: 200,
        g: 161,
        b: 234,
    }; // #C8A1EA
    let blue = Color {
        r: 162,
        g: 214,
        b: 250,
    }; // #A2D6FA
    let cyan = Color {
        r: 158,
        g: 231,
        b: 229,
    }; // #9EE7E5
    vec![
        SceneProfile {
            name: "halo-iro".into(),
            effect: EffectSpec::HaloIro {
                speed: 1.0,
                brightness: 0.95,
                density: 1.0,
                angle_deg: 0.0,
                palette: None,
            },
            brightness: 1.0,
            speed: 1.0,
            primary_color: pink,
            secondary_color: blue,
        },
        SceneProfile {
            name: "halo-iro v2".into(),
            effect: EffectSpec::HaloIroV2 {
                speed: 1.0,
                brightness: 0.95,
                density: 1.0,
                angle_deg: 0.0,
                palette: None,
            },
            brightness: 1.0,
            speed: 1.0,
            primary_color: Color {
                r: 182,
                g: 122,
                b: 255,
            },
            secondary_color: Color {
                r: 255,
                g: 194,
                b: 72,
            },
        },
        SceneProfile {
            name: "Pastel Daylight".into(),
            effect: EffectSpec::PastelDiffusion {
                speed: 0.45,
                brightness: 0.9,
                palette: None,
            },
            brightness: 1.0,
            speed: 1.0,
            primary_color: lavender,
            secondary_color: cyan,
        },
        SceneProfile {
            name: "Night Dim 25%".into(),
            effect: EffectSpec::BreathingHalo {
                dual_color: true,
                primary: lavender,
                secondary: cyan,
                speed: 0.3,
                brightness: 0.9,
            },
            brightness: 0.25,
            speed: 0.5,
            primary_color: lavender,
            secondary_color: cyan,
        },
        SceneProfile {
            name: "Warm Desk".into(),
            effect: EffectSpec::WarmCandle {
                speed: 0.35,
                palette: None,
            },
            brightness: 0.6,
            speed: 0.8,
            primary_color: Color {
                r: 246,
                g: 194,
                b: 139,
            }, // #F6C28B
            secondary_color: Color {
                r: 232,
                g: 155,
                b: 114,
            }, // #E89B72
        },
    ]
}

fn default_true() -> bool {
    true
}

/// User configuration saved to `config.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HaloConfig {
    #[serde(default = "default_true")]
    pub auto_updates: bool,
    #[serde(default)]
    pub beta_updates: bool,
    #[serde(default = "default_true")]
    pub extended_engine: bool,
    pub auto_kill_conflicts: bool,
    pub suppress_startup_conflict_prompt: bool,
    pub gpu_modes: std::collections::HashMap<String, HardwareMode>,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default = "default_true")]
    pub prompt_admin_on_launch: bool,
    #[serde(default = "default_true")]
    pub keep_hardware_animating_on_quit: bool,
    #[serde(default = "default_true")]
    pub experimental_devices: bool,
    pub room: room::Room,
    pub pawnio_opt_in: bool,
    pub target_fps: u32,
    pub active_effect: EffectSpec,
    pub mappings: HashMap<String, ChannelMapping>,
    #[serde(default)]
    pub conflict_policies: HashMap<String, String>,
    pub yielded_vid_pids: Vec<String>,
    /// Global output brightness (0..=1), applied after effect evaluation.
    pub brightness: f32,
    /// Global animation speed multiplier (0.1..=3).
    pub speed: f32,
    /// Primary tint used by SolidColor / AuroraDrift.
    pub primary_color: Color,
    /// Secondary tint used by AuroraDrift.
    pub secondary_color: Color,
    /// Saved scene profiles, seeded on first run when empty.
    pub profiles: Vec<SceneProfile>,
    /// Name of the profile that is currently applied, if any.
    pub active_profile: Option<String>,
    /// Per-device brightness/effect/color overrides keyed by `mapping_key`.
    #[serde(default)]
    pub device_overrides: HashMap<String, DeviceOverride>,
    /// Per-device RGB channel calibration profiles keyed by `mapping_key` (or `ble::<address>`).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub color_calibrations: HashMap<String, ColorCalibration>,
    /// Master switch for the time-of-day profile scheduler.
    #[serde(default)]
    pub schedule_enabled: bool,
    /// Time-of-day rules that apply named profiles automatically.
    #[serde(default)]
    pub schedule: Vec<ScheduleRule>,
    /// Idle auto-blackout: minutes of user-input inactivity, `None` = disabled.
    #[serde(default)]
    pub idle_timeout_minutes: Option<u32>,
    /// Optional networked WLED / DDP / E1.31 sACN controllers.
    #[serde(default)]
    pub network_devices: Vec<NetworkLightTarget>,
    /// Enable local OpenRGB SDK TCP server (`127.0.0.1:6742`, ORGB v0-v6).
    #[serde(default)]
    pub openrgb_sdk_server: bool,
    /// Schema revision for automatic one-time defaults upgrades.
    #[serde(default)]
    pub config_version: u32,
}

const CURRENT_CONFIG_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NetworkLightProtocol {
    #[default]
    WledDrgb,
    WledWarls,
    Ddp,
    E131Sacn,
    Lifx,
    PhilipsWiz,
    Govee,
    Yeelight,
    ElgatoLight,
    Nanoleaf,
    PhilipsHue,
    KasaSmart,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkLightTarget {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub protocol: NetworkLightProtocol,
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    pub led_count: usize,
    #[serde(default = "default_universe")]
    pub universe: u16,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_universe() -> u16 {
    1
}

/// Per-device overrides applied on top of the global scene. Every field is
/// optional so an absent override simply follows the global config.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DeviceOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_mode: Option<DeviceSyncMode>,
    /// Multiplied with the global brightness when present (clamped 0..=1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness_override: Option<f32>,
    /// Effect rendered instead of the global active effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect_override: Option<EffectSpec>,
    /// Solid color that replaces the effect output entirely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_override: Option<Color>,
}

/// A time-of-day rule: apply `profile_name` when local time reaches `time_hhmm`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScheduleRule {
    pub id: String,
    /// Local 24-hour time as "HH:MM".
    pub time_hhmm: String,
    pub profile_name: String,
    pub enabled: bool,
}

impl Default for HaloConfig {
    fn default() -> Self {
        Self {
            onboarding_completed: false,
            auto_updates: true,
            beta_updates: false,
            extended_engine: true,
            auto_kill_conflicts: false,
            suppress_startup_conflict_prompt: false,
            gpu_modes: Default::default(),
            prompt_admin_on_launch: true,
            keep_hardware_animating_on_quit: true,
            experimental_devices: true,
            room: room::Room::default(),
            pawnio_opt_in: false,
            target_fps: 60,
            active_effect: EffectSpec::default(),
            mappings: HashMap::new(),
            conflict_policies: HashMap::new(),
            yielded_vid_pids: Vec::new(),
            brightness: 1.0,
            speed: 1.0,
            primary_color: Color {
                r: 200,
                g: 161,
                b: 234,
            },
            secondary_color: Color {
                r: 158,
                g: 231,
                b: 229,
            },
            profiles: default_profiles(),
            active_profile: Some("halo-iro".into()),
            device_overrides: HashMap::new(),
            color_calibrations: HashMap::new(),
            schedule_enabled: false,
            schedule: Vec::new(),
            idle_timeout_minutes: None,
            network_devices: Vec::new(),
            openrgb_sdk_server: false,
            config_version: CURRENT_CONFIG_VERSION,
        }
    }
}

impl HaloConfig {
    /// Removing the per-channel entries restores the current hardware defaults.
    pub fn reset_device_defaults(&mut self, key: &str) {
        self.gpu_modes.remove(key);
        self.mappings.remove(key);
        self.device_overrides.remove(key);
        self.color_calibrations.remove(key);
    }

    pub fn reset_all_defaults(&mut self, rerun_setup: bool) {
        *self = Self {
            onboarding_completed: !rerun_setup,
            ..Self::default()
        };
    }
    pub fn mapping_key(device_id: &str, channel_index: usize) -> String {
        format!("{device_id}::{channel_index}")
    }

    /// Clamp global brightness/speed into the UI-supported ranges.
    pub fn clamp_globals(&mut self) {
        self.brightness = self.brightness.clamp(0.0, 1.0);
        self.speed = self.speed.clamp(0.1, 3.0);
    }

    pub fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    pub fn from_toml_str(raw: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a75_slots_follow_six_staggered_ansi_rows_in_wire_order() {
        let keys = A75_ANSI_KEYS.map(a75_key_position);
        let mut start = 0;
        for (row, count) in [14, 15, 15, 14, 14, 10].into_iter().enumerate() {
            let end = start + count;
            assert!(A75_ANSI_KEYS[start..end]
                .iter()
                .all(|&id| usize::from(id - 0x80) / 21 == row));
            assert!(keys[start..end]
                .windows(2)
                .all(|pair| pair[0].x < pair[1].x));
            assert!(keys[start..end].iter().all(|p| {
                (-0.5..=0.5).contains(&p.x)
                    && (-0.5..=0.5).contains(&p.y)
                    && (start == 0 || keys[start - 1].y < p.y)
            }));
            start = end;
        }
        assert_eq!(start, keys.len());
        let key = |id| keys[A75_ANSI_KEYS.iter().position(|&k| k == id).unwrap()];
        assert_eq!(key(0x80).x, -0.5); // Esc
        assert_eq!(key(0xa4).x, 0.5); // right navigation column
        assert!(key(0xab).x < key(0xc0).x && key(0xc0).x < key(0xd6).x); // Q, A, Z
        assert_eq!(key(0xe2).x, key(0xf8).x); // Up and Down
        assert_eq!(key(0xf9).y, 0.5);
    }

    #[test]
    fn color_lerp_and_hsv_behave_cleanly() {
        let mid = Color::new(0, 0, 0).lerp(Color::new(100, 200, 50), 0.5);
        assert_eq!(mid, Color::new(50, 100, 25));

        let red = Color::from_hsv(0.0, 1.0, 1.0);
        assert_eq!(red, Color::new(255, 0, 0));
    }

    #[test]
    fn factory_reset_clears_customizations_and_honors_wizard_choice() {
        let mut cfg = HaloConfig {
            pawnio_opt_in: true,
            brightness: 0.3,
            ..Default::default()
        };
        cfg.profiles.clear();
        cfg.device_overrides
            .insert("keyboard".into(), Default::default());
        cfg.reset_all_defaults(false);
        assert_eq!(
            cfg,
            HaloConfig {
                onboarding_completed: true,
                ..Default::default()
            }
        );
        cfg.reset_all_defaults(true);
        assert_eq!(cfg, HaloConfig::default());
    }

    #[test]
    fn recommendations_prefer_reported_counts() {
        use DeviceCategory::*;
        for (cat, count) in [
            (CaseFans, 12),
            (AioCooler, 16),
            (LedStrip, 30),
            (Ram, 8),
            (Motherboard, 8),
            (Other, 12),
        ] {
            assert_eq!(recommended_led_count(cat, None), count);
            assert_eq!(recommended_led_count(cat, Some(0)), count);
            assert_eq!(recommended_led_count(cat, Some(37)), 37);
        }
    }
    #[test]
    fn mirrored_fan_hub_generates_circular_positions() {
        let map = ChannelMapping {
            sync_mode: None,
            device_id: "gbt-x870".into(),
            channel_index: 0,
            nickname: Some("Thermalright 8x Case Fans".into()),
            auto_nickname: String::new(),
            category: Default::default(),
            auto_classified: false,
            hidden: false,
            locked: false,
            physical_positions: vec![],
            template: DeviceTemplate::MirroredFanHub,
            led_count: 8,
            led_count_calibrated: true,
            mirrored_copies: 8,
            position: Point2D { x: 0.5, y: 0.5 },
            scale: 1.0,
            rotation_deg: 0.0,
            enabled: true,
        };
        let pts = map.generate_led_positions();
        assert_eq!(pts.len(), 8);
        assert!(pts
            .iter()
            .all(|p| (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y)));
    }

    #[test]
    fn legacy_config_without_new_fields_loads_with_defaults() {
        // A config.toml written before device_overrides / schedule / idle
        // existed must still parse, with the new fields taking defaults.
        let raw = "pawnio_opt_in = false\ntarget_fps = 60\nbrightness = 0.8\nspeed = 1.2\n";
        let cfg = HaloConfig::from_toml_str(raw).expect("legacy config must load");
        assert!(!cfg.onboarding_completed);
        assert!(cfg.prompt_admin_on_launch);
        assert!(cfg.device_overrides.is_empty());
        assert!(!cfg.schedule_enabled);
        assert!(cfg.schedule.is_empty());
        assert_eq!(cfg.idle_timeout_minutes, None);
        assert_eq!(cfg.brightness, 0.8);
    }

    #[test]
    fn old_static_and_personalized_channels_round_trip() {
        let mut c = HaloConfig::from_toml_str(
            r#"
[active_effect]
kind="static"
brightness=0.8
color={r=10,g=20,b=40}
[mappings.test]
device_id="test"
channel_index=0
nickname="Old name"
template="led_strip"
led_count=8
mirrored_copies=1
position={x=0.5,y=0.4}
scale=1.0
rotation_deg=0.0
enabled=true
"#,
        )
        .unwrap();
        let m = c.mappings.get_mut("test").unwrap();
        assert!(!m.hidden && !m.auto_classified);
        assert_eq!(m.nickname.as_deref(), Some("Old name"));
        m.category = DeviceCategory::AioCooler;
        m.hidden = true;
        c.onboarding_completed = true;
        assert_eq!(
            HaloConfig::from_toml_str(&c.to_toml_string().unwrap()).unwrap(),
            c
        );
    }

    #[test]
    fn overrides_schedule_and_idle_round_trip_through_toml() {
        let mut cfg = HaloConfig::default();
        cfg.device_overrides.insert(
            HaloConfig::mapping_key("gbt-x870", 0),
            DeviceOverride {
                sync_mode: None,
                brightness_override: Some(0.4),
                effect_override: Some(EffectSpec::SolidColor),
                color_override: Some(Color {
                    r: 10,
                    g: 20,
                    b: 30,
                }),
            },
        );
        cfg.schedule_enabled = true;
        cfg.schedule.push(ScheduleRule {
            id: "r1".into(),
            time_hhmm: "22:30".into(),
            profile_name: "Night Dim 25%".into(),
            enabled: true,
        });
        cfg.idle_timeout_minutes = Some(15);
        let raw = cfg.to_toml_string().expect("serialize");
        let back = HaloConfig::from_toml_str(&raw).expect("deserialize");
        assert_eq!(back, cfg);
        assert_eq!(back.device_overrides.len(), 1);
        assert_eq!(back.idle_timeout_minutes, Some(15));
        // A config whose override only sets brightness must omit the
        // unset effect/color fields from TOML entirely.
        let mut minimal = HaloConfig::default();
        minimal.device_overrides.insert(
            HaloConfig::mapping_key("gbt-x870", 1),
            DeviceOverride {
                sync_mode: None,
                brightness_override: Some(0.9),
                effect_override: None,
                color_override: None,
            },
        );
        let raw_min = minimal.to_toml_string().expect("serialize2");
        assert!(raw_min.contains("brightness_override"));
        assert!(!raw_min.contains("effect_override"));
        assert!(!raw_min.contains("color_override"));
    }

    #[test]
    fn color_calibration_scales_channels_and_round_trips() {
        let cal = ColorCalibration {
            r: 1.0,
            g: 0.9,
            b: 0.5,
        };
        assert!(!cal.is_identity());
        assert!(ColorCalibration::default().is_identity());
        let purple = Color::new(180, 40, 240);
        assert_eq!(cal.apply(purple), Color::new(180, 36, 120));

        let mut cfg = HaloConfig::default();
        cfg.color_calibrations.insert("fan::0".into(), cal);
        let raw = cfg.to_toml_string().expect("serialize");
        let back = HaloConfig::from_toml_str(&raw).expect("deserialize");
        assert_eq!(back.color_calibrations.get("fan::0"), Some(&cal));
    }
}
#[test]
fn startup_choices_round_trip() {
    let mut c = HaloConfig::default();
    assert!(c.extended_engine && !c.suppress_startup_conflict_prompt && !c.auto_kill_conflicts);
    c.auto_kill_conflicts = true;
    c.suppress_startup_conflict_prompt = true;
    c.extended_engine = false;
    let saved: HaloConfig = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
    assert!(
        saved.auto_kill_conflicts
            && saved.suppress_startup_conflict_prompt
            && !saved.extended_engine
    );
}
