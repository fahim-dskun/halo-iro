//! Dedicated USB RGB hubs & LED controllers:
//! Corsair Lighting Node Pro / Core / Commander Pro and NZXT Hue 2.
//!
//! Lian Li Uni Hub and Strimer, Corsair Commander Core and Cooler Master ARGB are left to the
//! extended engine, which has a working protocol for each of them.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceDescriptor, DeviceError, DeviceSyncMode, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

const CORSAIR_VID: u16 = 0x1b1c;
const NZXT_VID: u16 = 0x1e71;
/// The controllers return to their own lighting after a quiet spell; OpenRGB repeats the commit
/// at the same rate.
const LNP_REFRESH: Duration = Duration::from_secs(5);

enum HubProtocol {
    CorsairLnp,
    /// Report ID 0x22 is the command byte; `long` marks the 512-byte Kraken 2024 Plus.
    NzxtHue2 {
        long: bool,
    },
}

struct HubDevice {
    handle: Mutex<HidDevice>,
    protocol: HubProtocol,
    descriptor: DeviceDescriptor,
}

fn err(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(e.to_string())
}

fn send_corsair_plane(
    h: &HidDevice,
    channel: u8,
    offset: u8,
    plane: u8,
    vals: &[u8],
) -> Result<(), DeviceError> {
    let mut pkt = [0u8; 65];
    pkt[1] = 0x32;
    pkt[2] = channel;
    pkt[3] = offset;
    pkt[4] = vals.len() as u8;
    pkt[5] = plane;
    pkt[6..6 + vals.len()].copy_from_slice(vals);
    h.write(&pkt).map_err(err)?;
    let _ = h.read_timeout(&mut [0u8; 17], 15);
    Ok(())
}

fn lnp_commit(h: &HidDevice) -> Result<(), DeviceError> {
    let mut commit = [0u8; 65];
    commit[1..3].copy_from_slice(&[0x33, 0xff]);
    h.write(&commit).map_err(err)?;
    let _ = h.read_timeout(&mut [0u8; 17], 15);
    Ok(())
}

impl RgbDevice for HubDevice {
    fn refresh_interval(&self) -> Option<Duration> {
        matches!(self.protocol, HubProtocol::CorsairLnp).then_some(LNP_REFRESH)
    }

    fn refresh(&mut self) -> Result<(), DeviceError> {
        match self.protocol {
            HubProtocol::CorsairLnp => lnp_commit(&*self.handle.lock().map_err(err)?),
            HubProtocol::NzxtHue2 { .. } => Ok(()),
        }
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
        if leds.is_empty() || leds.len() > info.max_led_count {
            return Err(err("Invalid hub LED count"));
        }
        let h = self.handle.lock().map_err(err)?;
        match &mut self.protocol {
            HubProtocol::CorsairLnp => {
                let mut state = [0u8; 65];
                state[1..4].copy_from_slice(&[0x38, channel_index as u8, 0x02]);
                h.write(&state).map_err(err)?;
                let _ = h.read_timeout(&mut [0u8; 17], 15);

                for (chunk_idx, chunk) in leds.chunks(50).enumerate() {
                    let offset = (chunk_idx * 50) as u8;
                    let r: Vec<u8> = chunk.iter().map(|c| c.r).collect();
                    let g: Vec<u8> = chunk.iter().map(|c| c.g).collect();
                    let b: Vec<u8> = chunk.iter().map(|c| c.b).collect();
                    send_corsair_plane(&h, channel_index as u8, offset, 0, &r)?;
                    send_corsair_plane(&h, channel_index as u8, offset, 1, &g)?;
                    send_corsair_plane(&h, channel_index as u8, offset, 2, &b)?;
                }
                lnp_commit(&h)?;
            }
            HubProtocol::NzxtHue2 { long } => {
                for pkt in nzxt_hue2_reports(channel_index, leds, *long) {
                    h.write(&pkt).map_err(err)?;
                    if *long {
                        // The 512-byte firmware acknowledges each command.
                        let _ = h.read_timeout(&mut [0u8; 512], 100);
                    }
                }
            }
        }
        Ok(())
    }
}

/// RGB channels per NZXT Hue 2 family PID, from OpenRGB's NZXTHue2Devices table.
fn nzxt_hue2_channels(pid: u16) -> usize {
    match pid {
        0x2001 => 4,
        0x2007 | 0x2014 | 0x2012 | 0x2021 => 3,
        0x3014 => 1,
        0x2011 | 0x2019 | 0x2020 | 0x201f | 0x2022 | 0x201b => 6,
        _ => 2,
    }
}

/// Direct-color reports for one NZXT Hue 2 channel: up to two groups of 20 GRB LEDs, then
/// apply. The first byte is report ID 0x22, which is also the command.
fn nzxt_hue2_reports(channel: usize, leds: &[Color], long: bool) -> Vec<Vec<u8>> {
    let len = if long { 512 } else { 64 };
    let mask = 1u8 << channel;
    let mut out: Vec<Vec<u8>> = leds
        .chunks(20)
        .take(2)
        .enumerate()
        .map(|(group, chunk)| {
            let mut pkt = vec![0u8; len];
            pkt[..4].copy_from_slice(&[0x22, 0x10 | group as u8, mask, 0x00]);
            for (j, c) in chunk.iter().enumerate() {
                pkt[4 + j * 3..7 + j * 3].copy_from_slice(&[c.g, c.r, c.b]);
            }
            pkt
        })
        .collect();
    let mut apply = vec![0u8; len];
    apply[..5].copy_from_slice(&[0x22, 0xa0, mask, 0x00, 0x01]);
    out.push(apply);
    out
}

pub fn discover(
    api: &HidApi,
    yielded: &impl Fn(u16, u16) -> bool,
    claimed: &mut Vec<String>,
    devices: &mut Vec<Box<dyn RgbDevice>>,
) {
    let mut seen_paths = HashSet::new();
    for info in api.device_list() {
        let (vid, pid) = (info.vendor_id(), info.product_id());
        let pair = format!("{vid:04x}:{pid:04x}");
        if yielded(vid, pid) || claimed.contains(&pair) {
            continue;
        }
        let path_key = info.path().to_string_lossy().to_string();
        if !seen_paths.insert(path_key) {
            continue;
        }
        let Some(binding) = crate::registry::hid_binding(
            vid,
            pid,
            info.interface_number(),
            info.usage_page(),
            info.usage(),
        ) else {
            continue;
        };

        let (proto, vendor, num_channels, leds_per_ch): (HubProtocol, &str, usize, usize) =
            match (vid, binding.6) {
                (CORSAIR_VID, "DetectCorsairLightingNodeControllers") => {
                    (HubProtocol::CorsairLnp, "Corsair", 2, 60)
                }
                (NZXT_VID, "DetectNZXTHue2Controllers") => (
                    HubProtocol::NzxtHue2 {
                        long: pid == 0x3014,
                    },
                    "NZXT",
                    nzxt_hue2_channels(pid),
                    40,
                ),
                _ => continue,
            };

        let Ok(h) = info.open_device(api) else {
            continue;
        };
        let channels = (0..num_channels)
            .map(|index| ChannelInfo {
                index,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: format!("Channel {}", index + 1),
                default_led_count: 16.min(leds_per_ch),
                max_led_count: leds_per_ch,
                resizable: true,
                requires_user_mapping: true,
            })
            .collect();
        claimed.push(pair);
        devices.push(Box::new(HubDevice {
            handle: Mutex::new(h),
            protocol: proto,
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("hub-{vid:04x}-{pid:04x}"),
                vendor: vendor.into(),
                model: info.product_string().unwrap_or(binding.7).into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: true,
                channels,
            },
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nzxt_hue2_uses_report_id_0x22_and_applies() {
        let red = Color { r: 255, g: 0, b: 0 };
        let r = super::nzxt_hue2_reports(1, &[red; 25], false);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].len(), 64);
        assert_eq!(&r[0][..7], &[0x22, 0x10, 0x02, 0x00, 0, 255, 0]);
        assert_eq!(&r[1][..4], &[0x22, 0x11, 0x02, 0x00]);
        assert_eq!(&r[2][..5], &[0x22, 0xa0, 0x02, 0x00, 0x01]);
        assert_eq!(super::nzxt_hue2_reports(0, &[red], true)[0].len(), 512);
        assert_eq!(super::nzxt_hue2_channels(0x2011), 6);
    }
}
