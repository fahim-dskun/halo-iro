//! DRGB ARGB controllers (Airgoo, SkyDimo-style DRGB boards, YICO) over USB HID.
//!
//! Protocol facts follow OpenRGB's DRGBController (GPL-2.0-or-later). Colors are RGB. Four
//! firmware generations exist:
//! - V4: 1024-byte reports `[i + 100, packets + 99, n_hi, n_lo, data(1020)]`. The first
//!   report's data starts with 36 big-endian per-channel LED counts (72 bytes), then colors.
//! - V3 and V1: a 64-byte header `[0x60|0x46, 0xBB, counts...]`, then 63-byte color slices
//!   tagged `0x64 + i` / `0x47 + i`, with the last slice tagged `+100` / `+92` more.
//! - V2: per channel, 20 LEDs per report `[packet, packets, channel, 0xBB, colors(60)]`.
//!
//! Controllers fall back to their own effect without traffic, so a keepalive report (0x65)
//! goes out after 500 ms of silence.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DETECTOR: &str = "DetectDRGBControllers";
const V4_FIRST: usize = 316;
const V4_NEXT: usize = 340;
const V4_HEADER: usize = 72;
const FS_SLICE: usize = 21;
const KEEPALIVE: Duration = Duration::from_millis(500);

/// (pid, channels, LEDs per channel, protocol version) from OpenRGB's DRGBDevices table.
#[rustfmt::skip]
const DEVICES: &[(u16, usize, usize, u8)] = &[
    (0x3608, 8, 512, 4), (0x3616, 16, 256, 4), (0x3628, 32, 256, 4), (0x3636, 36, 256, 4),
    (0x3204, 4, 256, 4), (0x3216, 16, 256, 4), (0x3f08, 8, 256, 4), (0x3f16, 8, 256, 4),
    (0x3f28, 16, 256, 4), (0x3208, 8, 512, 4), (0x3215, 16, 256, 4), (0x3217, 16, 256, 4),
    (0x3228, 32, 256, 4), (0x3229, 32, 256, 4), (0x3232, 32, 256, 4), (0x1209, 8, 256, 3),
    (0x1221, 16, 256, 3), (0x1226, 30, 256, 3), (0x1408, 8, 132, 1), (0x1407, 8, 132, 1),
    (0x1416, 16, 132, 1), (0x1410, 10, 132, 1), (0x1412, 12, 60, 1), (0x1208, 8, 256, 2),
    (0x1220, 16, 256, 2), (0x1210, 16, 256, 2), (0x1211, 6, 256, 2), (0x1215, 6, 256, 2),
    (0x6077, 8, 256, 3), (0x6078, 8, 256, 3), (0x6079, 8, 132, 3), (0x1614, 14, 132, 1),
    (0x1616, 16, 256, 4),
];

pub fn spec(pid: u16) -> Option<(usize, usize, u8)> {
    DEVICES
        .iter()
        .find(|d| d.0 == pid)
        .map(|&(_, c, l, v)| (c, l, v))
}

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("DRGB: {e}"))
}

fn rgb(leds: &[Color]) -> impl Iterator<Item = u8> + '_ {
    leds.iter().flat_map(|c| [c.r, c.g, c.b])
}

/// 65-byte reports carrying `payload` after the report ID.
fn short(payload: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; 65];
    r[1..1 + payload.len().min(64)].copy_from_slice(&payload[..payload.len().min(64)]);
    r
}

/// Reports for a whole-device frame (V1, V3, V4), channels in order.
pub fn frame_reports(version: u8, channels: &[Vec<Color>]) -> Vec<Vec<u8>> {
    let counts: Vec<u8> = channels
        .iter()
        .flat_map(|c| (c.len() as u16).to_be_bytes())
        .collect();
    let colors: Vec<u8> = channels.iter().flat_map(|c| rgb(c)).collect();
    let total = colors.len() / 3;
    match version {
        4 => {
            let mut data = vec![0u8; V4_HEADER];
            data[..counts.len().min(V4_HEADER)]
                .copy_from_slice(&counts[..counts.len().min(V4_HEADER)]);
            data.extend(colors);
            let packets = if total > V4_FIRST {
                1 + (total - V4_FIRST).div_ceil(V4_NEXT)
            } else {
                1
            };
            let mut remaining = total;
            (0..packets)
                .map(|i| {
                    let n = remaining.min(if i == 0 { V4_FIRST } else { V4_NEXT });
                    remaining -= n;
                    let mut r = vec![0u8; 1025];
                    r[1] = (i + 100) as u8;
                    r[2] = (packets + 99) as u8;
                    r[3..5].copy_from_slice(&(n as u16).to_be_bytes());
                    let start = (i * 1020).min(data.len());
                    let end = (start + 1020).min(data.len());
                    r[5..5 + end - start].copy_from_slice(&data[start..end]);
                    r
                })
                .collect()
        }
        _ => {
            let (head, tag, last_extra) = if version == 3 {
                (0x60, 0x64u8, 100u8)
            } else {
                (0x46, 0x47u8, 92u8)
            };
            let mut header = vec![head, 0xbb];
            header.extend(&counts);
            let mut out = vec![short(&header)];
            let slices = total.div_ceil(FS_SLICE);
            for (i, slice) in colors.chunks(FS_SLICE * 3).enumerate() {
                let id = if i + 1 == slices {
                    tag + last_extra + i as u8
                } else {
                    tag + i as u8
                };
                let mut payload = vec![id];
                payload.extend(slice);
                out.push(short(&payload));
            }
            out
        }
    }
}

/// V2 reports for one channel.
pub fn channel_reports(channel: usize, leds: &[Color]) -> Vec<Vec<u8>> {
    let colors: Vec<u8> = rgb(leds).collect();
    let packets = leds.len().div_ceil(20).max(1);
    (0..packets)
        .map(|i| {
            let mut payload = vec![i as u8 + 1, packets as u8, channel as u8, 0xbb];
            let start = (i * 60).min(colors.len());
            payload.extend(&colors[start..(start + 60).min(colors.len())]);
            short(&payload)
        })
        .collect()
}

struct Shared {
    handle: HidDevice,
    sent_at: Instant,
}

pub struct Drgb {
    descriptor: DeviceDescriptor,
    version: u8,
    frame: Vec<Vec<Color>>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

impl Drgb {
    pub fn open(
        api: &HidApi,
        info: &hidapi::DeviceInfo,
        name: &str,
    ) -> Result<Option<Self>, DeviceError> {
        let pid = info.product_id();
        let Some((count, per_channel, version)) = spec(pid) else {
            return Ok(None);
        };
        let handle = info.open_device(api).map_err(io)?;
        let shared = Arc::new(Mutex::new(Shared {
            handle,
            sent_at: Instant::now(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        {
            let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
            std::thread::spawn(move || keepalive(&shared, &stop));
        }
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("drgb-{:04x}-{pid:04x}", info.vendor_id()),
                vendor: "DRGB".into(),
                model: name.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: (0..count)
                    .map(|index| ChannelInfo {
                        index,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: format!("Channel {}", index + 1),
                        default_led_count: 16.min(per_channel),
                        max_led_count: per_channel,
                        resizable: true,
                        requires_user_mapping: true,
                    })
                    .collect(),
            },
            version,
            frame: vec![Vec::new(); count],
            shared,
            stop,
        }))
    }
}

fn keepalive(shared: &Mutex<Shared>, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(300));
        let Ok(mut s) = shared.lock() else { return };
        if s.sent_at.elapsed() > KEEPALIVE {
            let _ = s.handle.write(&short(&[0x65]));
            s.sent_at = Instant::now();
        }
    }
}

impl RgbDevice for Drgb {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        let info = self
            .descriptor
            .channels
            .get(channel_index)
            .ok_or(DeviceError::InvalidChannel(channel_index))?;
        let leds = &leds[..leds.len().min(info.max_led_count)];
        self.frame[channel_index] = leds.to_vec();
        let reports = if self.version == 2 {
            channel_reports(channel_index, leds)
        } else {
            frame_reports(self.version, &self.frame)
        };
        let mut s = self.shared.lock().map_err(io)?;
        for r in &reports {
            s.handle.write(r).map_err(io)?;
        }
        s.sent_at = Instant::now();
        Ok(())
    }
}

impl Drop for Drgb {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RED: Color = Color { r: 255, g: 0, b: 0 };

    #[test]
    fn every_catalog_model_has_a_spec() {
        for r in crate::generated_ids::HID.iter().filter(|r| r.6 == DETECTOR) {
            assert!(spec(r.1 as u16).is_some(), "{}", r.7);
        }
    }

    #[test]
    fn v4_packets_split_316_then_340() {
        let frame = vec![vec![RED; 400], vec![RED; 100]];
        let r = frame_reports(4, &frame);
        assert_eq!(r.len(), 2);
        assert_eq!(&r[0][..9], &[0, 100, 101, 1, 60, 1, 144, 0, 100]);
        assert_eq!(&r[0][5 + V4_HEADER..5 + V4_HEADER + 3], &[255, 0, 0]);
        assert_eq!(&r[1][1..5], &[101, 101, 0, 184]);
    }

    #[test]
    fn v3_and_v1_tag_the_last_slice() {
        let r = frame_reports(3, &[vec![RED; 30]]);
        assert_eq!(&r[0][1..5], &[0x60, 0xbb, 0, 30]);
        assert_eq!(r[1][1], 0x64);
        assert_eq!(r[2][1], 0x64 + 100 + 1);
        let r = frame_reports(1, &[vec![RED; 5]]);
        assert_eq!(r[1][1], 0x47 + 92);
    }

    #[test]
    fn v2_sends_numbered_channel_packets() {
        let r = channel_reports(3, &[RED; 25]);
        assert_eq!(r.len(), 2);
        assert_eq!(&r[1][1..8], &[2, 2, 3, 0xbb, 255, 0, 0]);
    }
}
