//! Nollie 1/8/16/28/32 and Prism8 ARGB hubs over USB HID.
//!
//! Protocol facts follow OpenRGB's NollieController (GPL-2.0-or-later). Report ID is 0.
//! - 16 and 32 channel hubs take one 1024-byte report per channel:
//!   `[channel, flag, count_hi, count_lo, GRB...]`. Physical channels 15 and 31 carry flag 1 and
//!   2, and are sent every frame, even when empty, in ascending channel order.
//! - The others take 64-byte reports of 21 LEDs, `[packet + channel * interval, colors...]`,
//!   then `[0xFF]` to show the frame.
//!
//! NollieOS 3 hubs (VID 3A59) use a serial port instead and are not handled here.
use crate::frame_sender::{FrameSender, FrameSink};
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceDescriptor, DeviceError, DeviceSyncMode, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

pub const DETECTOR: &str = "DetectNollieControllers";

const FLAG_1_CHANNEL: u8 = 15;
const FLAG_2_CHANNEL: u8 = 31;
const FLAG_DELAY: Duration = Duration::from_millis(8);
const LEDS_PER_PACKET: usize = 21;
/// On the Nollie 32, more than 20 LEDs on this channel switches its MOS output off.
const MOS_CHANNEL: usize = 26;
const MOS_MAX_LEDS: usize = 20;

/// Physical channel for each channel shown to the user.
const MAP_32: [u8; 32] = [
    5, 4, 3, 2, 1, 0, 15, 14, 26, 27, 28, 29, 30, 31, 8, 9, 19, 18, 17, 16, 7, 6, 25, 24, 23, 22,
    21, 20, 13, 12, 11, 10,
];
const MAP_16: [u8; 16] = [
    19, 18, 17, 16, 24, 25, 26, 27, 20, 21, 22, 23, 31, 30, 29, 28,
];
const MAP_16_OS2: [u8; 16] = [3, 2, 1, 0, 8, 9, 10, 11, 4, 5, 6, 7, 15, 14, 13, 12];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Wire {
    /// 1024-byte reports with the physical channel map.
    HighSpeed(&'static [u8]),
    /// 64-byte reports; `interval` packet numbers are reserved per channel.
    FullSpeed { interval: u8, grb: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Model {
    channels: usize,
    leds: usize,
    wire: Wire,
}

fn model(vid: u16, pid: u16) -> Option<Model> {
    let high = |map: &'static [u8]| Model {
        channels: map.len(),
        leds: 256,
        wire: Wire::HighSpeed(map),
    };
    let full = |channels, leds, interval, grb| Model {
        channels,
        leds,
        wire: Wire::FullSpeed { interval, grb },
    };
    Some(match (vid, pid) {
        (0x3061 | 0x16d5, 0x4714) | (0x16d5, 0x2a32) => high(&MAP_32),
        (0x3061, 0x4716) => high(&MAP_16),
        (0x16d5, 0x4716 | 0x2a16) => high(&MAP_16_OS2),
        (0x16d2 | 0x16d5, 0x1f01) | (0x16d5, 0x2a08 | 0x2c08) => full(8, 126, 6, true),
        (0x16d2 | 0x16d5, 0x1f11) | (0x16d5, 0x2a01) => full(1, 630, 30, true),
        (0x16d2, 0x1616) => full(1, 42, 2, false),
        (0x16d2, 0x1617 | 0x1618) => full(8, 525, 25, false),
        _ => return None,
    })
}

fn channel_name(index: usize) -> String {
    match index {
        28.. => format!("Channel EXT {}", index - 27),
        22.. => format!("Channel GPU {}", index - 21),
        16.. => format!("Channel ATX {}", index - 15),
        _ => format!("Channel {}", index + 1),
    }
}

/// Every report of one frame, in send order.
fn frame_reports(wire: Wire, channels: &[Vec<Color>]) -> Vec<Vec<u8>> {
    match wire {
        Wire::HighSpeed(map) => {
            let mut order: Vec<(u8, &Vec<Color>)> = map
                .iter()
                .copied()
                .zip(channels)
                .filter(|(ch, leds)| {
                    !leds.is_empty() || matches!(*ch, FLAG_1_CHANNEL | FLAG_2_CHANNEL)
                })
                .collect();
            order.sort_by_key(|(ch, _)| *ch);
            order
                .into_iter()
                .map(|(ch, leds)| {
                    let mut r = vec![0u8; 1025];
                    r[1] = ch;
                    r[2] = match ch {
                        FLAG_1_CHANNEL => 1,
                        FLAG_2_CHANNEL => 2,
                        _ => 0,
                    };
                    r[3..5].copy_from_slice(&(leds.len() as u16).to_be_bytes());
                    for (j, c) in leds.iter().enumerate() {
                        r[5 + j * 3..8 + j * 3].copy_from_slice(&[c.g, c.r, c.b]);
                    }
                    r
                })
                .collect()
        }
        Wire::FullSpeed { interval, grb } => {
            let mut out = Vec::new();
            for (ch, leds) in channels.iter().enumerate() {
                for (i, chunk) in leds.chunks(LEDS_PER_PACKET).enumerate() {
                    let mut r = vec![0u8; 65];
                    r[1] = i as u8 + ch as u8 * interval;
                    for (j, c) in chunk.iter().enumerate() {
                        r[2 + j * 3..5 + j * 3].copy_from_slice(&if grb {
                            [c.g, c.r, c.b]
                        } else {
                            [c.r, c.g, c.b]
                        });
                    }
                    out.push(r);
                }
            }
            let mut show = vec![0u8; 65];
            show[1] = 0xff;
            out.push(show);
            out
        }
    }
}

/// Setup report some models need when the LED count of a channel changes.
fn count_report(vid: u16, pid: u16, channel: usize, count: usize) -> Option<[u8; 65]> {
    let mut r = [0u8; 65];
    match (vid, pid, channel) {
        (0x16d2, 0x1f11, 0) => {
            r[1..3].copy_from_slice(&[0xfe, 0x03]);
            r[3..5].copy_from_slice(&(count as u16).to_le_bytes());
        }
        (0x3061, 0x4714, MOS_CHANNEL) => {
            r[1..3].copy_from_slice(&[0x80, u8::from(count <= MOS_MAX_LEDS)]);
        }
        _ => return None,
    }
    Some(r)
}

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Nollie: {e}"))
}

struct Sink {
    handle: HidDevice,
    vid: u16,
    pid: u16,
    wire: Wire,
    counts: Vec<usize>,
}

impl FrameSink for Sink {
    fn send(&mut self, channels: &[Vec<Color>]) -> Result<(), DeviceError> {
        for (ch, leds) in channels.iter().enumerate() {
            if self.counts[ch] != leds.len() {
                if let Some(r) = count_report(self.vid, self.pid, ch, leds.len()) {
                    self.handle.write(&r).map_err(io)?;
                }
                self.counts[ch] = leds.len();
            }
        }
        let high_speed = matches!(self.wire, Wire::HighSpeed(_));
        for r in frame_reports(self.wire, channels) {
            self.handle.write(&r).map_err(io)?;
            if high_speed && r[2] != 0 {
                std::thread::sleep(FLAG_DELAY);
            }
        }
        Ok(())
    }
}

pub struct Nollie {
    descriptor: DeviceDescriptor,
    sender: FrameSender,
}

impl Nollie {
    pub fn open(
        api: &HidApi,
        info: &hidapi::DeviceInfo,
        name: &str,
    ) -> Result<Option<Self>, DeviceError> {
        let (vid, pid) = (info.vendor_id(), info.product_id());
        let Some(m) = model(vid, pid) else {
            return Ok(None);
        };
        let sink = Sink {
            handle: info.open_device(api).map_err(io)?,
            vid,
            pid,
            wire: m.wire,
            counts: vec![0; m.channels],
        };
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("hub-{vid:04x}-{pid:04x}"),
                vendor: "Nollie".into(),
                model: name.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: (0..m.channels)
                    .map(|index| ChannelInfo {
                        index,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: channel_name(index),
                        default_led_count: 16,
                        max_led_count: m.leds,
                        resizable: true,
                        requires_user_mapping: true,
                    })
                    .collect(),
            },
            sender: FrameSender::new(m.channels, None, sink),
        }))
    }
}

impl RgbDevice for Nollie {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        let info = self
            .descriptor
            .channels
            .get(channel_index)
            .ok_or(DeviceError::InvalidChannel(channel_index))?;
        if leds.is_empty() || leds.len() > info.max_led_count {
            return Err(io("invalid LED count"));
        }
        self.sender.set(channel_index, leds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const C: Color = Color { r: 1, g: 2, b: 3 };

    #[test]
    fn every_catalog_hub_has_a_model() {
        let mut n = 0;
        for r in crate::generated_ids::HID.iter().filter(|r| r.6 == DETECTOR) {
            let m = model(r.0 as u16, r.1 as u16).unwrap_or_else(|| panic!("{}", r.7));
            // The names carry the channel count: "Nollie 32CH", "Nollie 16_OS2", ...
            for (tag, channels) in [(" 32", 32), (" 16", 16), (" 8", 8), (" 1C", 1), (" 1_", 1)] {
                if r.7.contains(tag) {
                    assert_eq!(m.channels, channels, "{}", r.7);
                }
            }
            n += 1;
        }
        assert!(n >= 16);
    }

    #[test]
    fn channel_maps_are_permutations() {
        for map in [&MAP_32[..], &MAP_16, &MAP_16_OS2] {
            let mut m = map.to_vec();
            m.sort_unstable();
            m.dedup();
            assert_eq!(m.len(), map.len());
        }
    }

    #[test]
    fn high_speed_frames_sort_channels_and_always_send_flags() {
        let mut channels = vec![Vec::new(); 32];
        channels[0] = vec![C; 256];
        channels[8] = vec![C];
        let r = frame_reports(Wire::HighSpeed(&MAP_32), &channels);
        let heads: Vec<_> = r.iter().map(|p| p[1..5].to_vec()).collect();
        assert_eq!(
            heads,
            [[5, 0, 1, 0], [15, 1, 0, 0], [26, 0, 0, 1], [31, 2, 0, 0]]
        );
        assert!(r.iter().all(|p| p.len() == 1025));
        assert_eq!(&r[0][5..8], &[2, 1, 3]);
    }

    #[test]
    fn full_speed_frames_number_packets_per_channel_and_commit() {
        let wire = Wire::FullSpeed {
            interval: 6,
            grb: true,
        };
        let r = frame_reports(wire, &[vec![C; 22], vec![], vec![C]]);
        let first: Vec<_> = r.iter().map(|p| p[1]).collect();
        assert_eq!(first, [0, 1, 12, 0xff]);
        assert_eq!(&r[1][2..8], &[2, 1, 3, 0, 0, 0]);
        let rgb = Wire::FullSpeed {
            interval: 25,
            grb: false,
        };
        assert_eq!(&frame_reports(rgb, &[vec![C]])[0][2..5], &[1, 2, 3]);
    }

    #[test]
    fn count_reports_only_go_to_models_that_need_them() {
        assert_eq!(
            &count_report(0x16d2, 0x1f11, 0, 300).unwrap()[1..5],
            &[0xfe, 3, 44, 1]
        );
        assert_eq!(count_report(0x3061, 0x4714, 26, 20).unwrap()[2], 1);
        assert_eq!(count_report(0x3061, 0x4714, 26, 21).unwrap()[2], 0);
        assert!(count_report(0x16d2, 0x1f01, 0, 5).is_none());
    }
}
