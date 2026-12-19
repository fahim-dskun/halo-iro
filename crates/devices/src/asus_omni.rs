//! ASUS ROG Omni Receiver.
//!
//! Reports follow OpenRGB `AsusROGOmniReceiverDetect` and
//! `HIDLampArrayController` (GPL-2.0-or-later and GPL-2.0-only). Before the
//! LampArray interface is used, the control interface is opened: interface 2,
//! usage page `0xFF00` or `0`, matching serial when both serials are present.
//! A 64-byte write `02 12 16` reads the Windows Dynamic Lighting state at
//! reply byte 5. If that byte is not `1`, write `02 73` with `1` at byte 5.
//! Replies are read for up to 200 ms, eight times. `FF AA` is an error.
//! LampArray report ids come from the HID descriptor, usage page `0x59`.
//! Attributes are feature report usage `0x02`, lamp request `0x20`, lamp
//! response `0x22`, multi update `0x50`, and control `0x70`. Opening sets
//! autonomous mode to 0. Colors go out eight lamps at a time, intensity 255,
//! and the last packet sets the update-complete flag. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectAsusROGOmniReceiver";

const VID: u16 = 0x0B05;
const PID: u16 = 0x1ACE;
const CONTROL: usize = 64;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("ASUS ROG Omni Receiver: {err}"))
}

fn serial_matches(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => a == b,
        _ => true,
    }
}

fn query_packet() -> [u8; CONTROL] {
    let mut packet = [0u8; CONTROL];
    packet[0] = 0x02;
    packet[1] = 0x12;
    packet[2] = 0x16;
    packet
}

fn switch_packet() -> [u8; CONTROL] {
    let mut packet = [0u8; CONTROL];
    packet[0] = 0x02;
    packet[1] = 0x73;
    packet[5] = 0x01;
    packet
}

fn flush(device: &HidDevice) {
    let mut discard = [0u8; CONTROL];
    for _ in 0..16 {
        match device.read_timeout(&mut discard, 0) {
            Ok(n) if n > 0 => {}
            _ => break,
        }
    }
}

fn exchange(
    device: &HidDevice,
    request: &[u8; CONTROL],
    cmd: u8,
    sub: u8,
) -> Option<[u8; CONTROL]> {
    flush(device);
    device.write(request).ok()?;
    for _ in 0..8 {
        let mut reply = [0u8; CONTROL];
        let read = device.read_timeout(&mut reply, 200).ok()?;
        if read == 0 {
            return None;
        }
        if read < 6 || reply[0] != 0x02 {
            continue;
        }
        if reply[1] == 0xFF && reply[2] == 0xAA {
            return None;
        }
        if reply[1] == cmd && reply[2] == sub {
            return Some(reply);
        }
    }
    None
}

fn unlock(api: &HidApi, serial: Option<&str>) {
    for info in api.device_list() {
        if info.vendor_id() != VID || info.product_id() != PID || info.interface_number() != 2 {
            continue;
        }
        if info.usage_page() != 0xFF00 && info.usage_page() != 0 {
            continue;
        }
        if !serial_matches(info.serial_number(), serial) {
            continue;
        }
        let Ok(device) = info.open_device(api) else {
            break;
        };
        if let Some(reply) = exchange(&device, &query_packet(), 0x12, 0x16) {
            if reply[5] == 0x01 {
                break;
            }
        }
        let _ = exchange(&device, &switch_packet(), 0x73, 0x00);
        break;
    }
}

fn item_size(descriptor: &[u8], pos: usize) -> Option<(usize, usize)> {
    let key = *descriptor.get(pos)?;
    if key & 0xF0 == 0xF0 {
        let len = *descriptor.get(pos + 1)?;
        return Some((usize::from(len), 3));
    }
    let size = match key & 0x03 {
        3 => 4,
        other => usize::from(other),
    };
    Some((size, 1))
}

fn item_bytes(descriptor: &[u8], pos: usize, len: usize) -> u32 {
    if len == 0 || pos + len >= descriptor.len() {
        return 0;
    }
    let mut value = 0u32;
    for index in 0..len {
        value |= u32::from(descriptor[pos + 1 + index]) << (8 * index);
    }
    value
}

fn report_ids(descriptor: &[u8]) -> Option<[u8; 6]> {
    let mut ids = [0u8; 6];
    let mut pos = 0usize;
    let mut usage_page = 0u8;
    let mut usage = 0u32;
    let mut collection = 0u32;
    let mut report_id = 0u8;
    let mut found = std::collections::HashMap::new();
    while pos < descriptor.len() {
        let (data_len, key_size) = item_size(descriptor, pos)?;
        let key = descriptor[pos];
        match key {
            0xA1 => {
                collection = usage;
                if usage_page == 0x59 && report_id != 0 {
                    found.insert(collection, report_id);
                }
            }
            0xC0 => {
                collection = 0;
                report_id = 0;
            }
            _ => {}
        }
        match key & 0xFC {
            0x04 => usage_page = item_bytes(descriptor, pos, data_len) as u8,
            0x08 => {
                usage = item_bytes(descriptor, pos, data_len);
                if data_len == 4 {
                    let local_page = usage >> 16;
                    usage &= 0xFFFF;
                    if local_page == 0x59 && report_id != 0 {
                        found.insert(usage, report_id);
                    }
                }
            }
            0x84 => {
                report_id = item_bytes(descriptor, pos, data_len) as u8;
                if usage_page == 0x59 && collection != 0 {
                    found.insert(collection, report_id);
                }
            }
            _ => {}
        }
        pos += data_len + key_size;
    }
    for (usage, id) in found {
        match usage {
            0x02 => ids[0] = id,
            0x20 => ids[1] = id,
            0x22 => ids[2] = id,
            0x50 => ids[3] = id,
            0x60 => ids[4] = id,
            0x70 => ids[5] = id,
            _ => {}
        }
    }
    if ids.contains(&0) {
        None
    } else {
        Some(ids)
    }
}

fn feature_get(device: &HidDevice, id: u8, len: usize) -> Result<Vec<u8>, DeviceError> {
    let mut buf = vec![0u8; len];
    buf[0] = id;
    device.get_feature_report(&mut buf).map_err(io)?;
    Ok(buf)
}

fn control_report(id: u8, autonomous: u8) -> [u8; 2] {
    [id, autonomous]
}

fn multi_report(id: u8, lamps: &[(u16, Color)], complete: bool) -> [u8; 51] {
    let mut report = [0u8; 51];
    report[0] = id;
    report[1] = lamps.len() as u8;
    report[2] = u8::from(complete);
    for (index, (lamp, color)) in lamps.iter().enumerate() {
        let id_at = 3 + index * 2;
        report[id_at] = *lamp as u8;
        report[id_at + 1] = (*lamp >> 8) as u8;
        let color_at = 3 + 16 + index * 4;
        report[color_at] = color.r;
        report[color_at + 1] = color.g;
        report[color_at + 2] = color.b;
        report[color_at + 3] = 255;
    }
    report
}

fn positions(points: &[(u32, u32)]) -> Vec<Point2D> {
    if points.is_empty() {
        return Vec::new();
    }
    let min_x = points.iter().map(|point| point.0).min().unwrap_or(0);
    let max_x = points.iter().map(|point| point.0).max().unwrap_or(0);
    let min_y = points.iter().map(|point| point.1).min().unwrap_or(0);
    let max_y = points.iter().map(|point| point.1).max().unwrap_or(0);
    let span_x = max_x.saturating_sub(min_x).max(1) as f32;
    let span_y = max_y.saturating_sub(min_y).max(1) as f32;
    points
        .iter()
        .map(|(x, y)| Point2D {
            x: (*x - min_x) as f32 / span_x,
            y: (*y - min_y) as f32 / span_y,
        })
        .collect()
}

fn category(kind: u32) -> DeviceCategory {
    match kind {
        0x01 => DeviceCategory::Keyboard,
        0x02 => DeviceCategory::Mouse,
        0x0B => DeviceCategory::Headset,
        _ => DeviceCategory::Other,
    }
}

pub struct AsusOmni {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    multi_id: u8,
    positions: Vec<Point2D>,
    category: DeviceCategory,
}

impl AsusOmni {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        unlock(api, info.serial_number());
        let device = info.open_device(api).map_err(io)?;
        let mut raw = [0u8; 4096];
        let size = device.get_report_descriptor(&mut raw).map_err(io)?;
        let ids = report_ids(&raw[..size]).ok_or_else(|| io("LampArray reports are missing"))?;
        let attributes = feature_get(&device, ids[0], 23)?;
        let count = usize::from(u16::from_le_bytes([attributes[1], attributes[2]]));
        if count == 0 {
            return Err(io("LampArray reported no lamps"));
        }
        let kind = u32::from_le_bytes(attributes[15..19].try_into().map_err(io)?);
        device.send_feature_report(&[ids[1], 0, 0]).map_err(io)?;
        let mut points = Vec::with_capacity(count);
        for _ in 0..count {
            let lamp = feature_get(&device, ids[2], 29)?;
            let x = u32::from_le_bytes(lamp[3..7].try_into().map_err(io)?);
            let y = u32::from_le_bytes(lamp[7..11].try_into().map_err(io)?);
            points.push((x, y));
        }
        device
            .send_feature_report(&control_report(ids[5], 0))
            .map_err(io)?;
        let category = category(kind);
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "asus-omni-receiver".into(),
                vendor: "ASUS".into(),
                model: "ASUS ROG Omni Receiver".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "LampArray".into(),
                    default_led_count: count,
                    max_led_count: count,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            multi_id: ids[3],
            positions: positions(&points),
            category,
        })
    }
}

impl RgbDevice for AsusOmni {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(self.category)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != self.positions.len() {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        let lamps: Vec<(u16, Color)> = colors
            .iter()
            .enumerate()
            .map(|(index, color)| (index as u16, *color))
            .collect();
        let chunks: Vec<_> = lamps.chunks(8).collect();
        for (index, chunk) in chunks.iter().enumerate() {
            let report = multi_report(self.multi_id, chunk, index + 1 == chunks.len());
            device.send_feature_report(&report).map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlock_and_lamp_packets_match_openrgb() {
        assert_eq!(&query_packet()[..3], &[0x02, 0x12, 0x16]);
        assert_eq!(switch_packet()[1], 0x73);
        assert_eq!(switch_packet()[5], 0x01);
        let report = multi_report(5, &[(1, Color::new(1, 2, 3))], true);
        assert_eq!(&report[..5], &[5, 1, 1, 1, 0]);
        assert_eq!(&report[19..23], &[1, 2, 3, 255]);
        assert!(serial_matches(None, Some("abc")));
        assert!(!serial_matches(Some("a"), Some("b")));
        let descriptor = [
            0x06, 0x59, 0x00, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x01, 0xC0, 0x09, 0x20, 0xA1, 0x01,
            0x85, 0x02, 0xC0, 0x09, 0x22, 0xA1, 0x01, 0x85, 0x03, 0xC0, 0x09, 0x50, 0xA1, 0x01,
            0x85, 0x04, 0xC0, 0x09, 0x60, 0xA1, 0x01, 0x85, 0x05, 0xC0, 0x09, 0x70, 0xA1, 0x01,
            0x85, 0x06, 0xC0,
        ];
        assert_eq!(report_ids(&descriptor), Some([1, 2, 3, 4, 5, 6]));
    }

    #[test]
    fn the_catalog_row_is_the_omni_receiver() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (0x0B05, 0x1ACE, 0x0059, 0x0001, "ASUS ROG Omni Receiver")
        );
    }
}
