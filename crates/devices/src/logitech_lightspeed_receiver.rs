//! Logitech Lightspeed receiver and Powerplay receiver.
//!
//! Pairing follows OpenRGB `DetectLogitechLightspeedReceiver` and
//! `getWirelessDevice` (GPL-2.0-or-later). The short collection is usage 1 and
//! the long collection is usage 2. Register `0x02` reports the paired count.
//! Writing `0x02` to that register asks the receiver to announce each paired
//! device. The announcement carries the device index and the wireless product
//! id. OpenRGB then drives that index with the Lightspeed RGB reports. The
//! notification-enable read leaves its register address unset, so that packet
//! is not sent. A receiver with nothing paired is left closed.

use crate::logitech_lightspeed::{self, LogitechLightspeed};
use halo_core_types::{DeviceCategory, DeviceError, RgbDevice};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::collections::BTreeMap;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectLogitechLightspeedReceiver";

const RECEIVER_INDEX: u8 = 0xFF;
const SHORT_ID: u8 = 0x10;
const GET_REGISTER: u8 = 0x81;
const SET_REGISTER: u8 = 0x80;
const CONNECTION_REGISTER: u8 = 0x02;
const FAKE_RECONNECT: u8 = 0x02;
const TIMEOUT_MS: i32 = 300;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Logitech Lightspeed receiver: {err}"))
}

fn path_key(path: &str) -> String {
    let mut key = path.to_string();
    let lower = key.to_ascii_lowercase();
    let Some(pos) = lower.find("&col") else {
        return key;
    };
    let mut end = pos + 4;
    while end < key.len() && key.as_bytes()[end].is_ascii_hexdigit() {
        end += 1;
    }
    key.replace_range(pos..end, "");
    if let Some(guid) = key.rfind('#') {
        if let Some(last) = key[..guid].rfind('&') {
            key.replace_range(last..guid, "");
        }
    }
    key
}

fn short_report(feature: u8, command: u8, data0: u8) -> [u8; 7] {
    [SHORT_ID, RECEIVER_INDEX, feature, command, data0, 0, 0]
}

fn paired_device(short: &HidDevice) -> Result<Option<(u16, u8)>, DeviceError> {
    short
        .write(&short_report(GET_REGISTER, CONNECTION_REGISTER, 0))
        .map_err(io)?;
    let mut response = [0u8; 64];
    let _ = short.read_timeout(&mut response, TIMEOUT_MS);
    let count = response.get(5).copied().unwrap_or(0);
    if count == 0 {
        return Ok(None);
    }
    short
        .write(&short_report(
            SET_REGISTER,
            CONNECTION_REGISTER,
            FAKE_RECONNECT,
        ))
        .map_err(io)?;
    let mut found = BTreeMap::new();
    for _ in 0..=count {
        let mut devices = [0u8; 64];
        let read = short.read_timeout(&mut devices, TIMEOUT_MS).unwrap_or(0);
        if read == 0 {
            continue;
        }
        let index = devices[1];
        if index == RECEIVER_INDEX {
            continue;
        }
        let pid = u16::from(devices[5]) | (u16::from(devices[6]) << 8);
        found.insert(pid, index);
    }
    Ok(found.into_iter().next_back())
}

fn category(kind: u8) -> DeviceCategory {
    match kind {
        0 => DeviceCategory::Keyboard,
        3 => DeviceCategory::Mouse,
        4 => DeviceCategory::DeskMat,
        8 => DeviceCategory::Headset,
        _ => DeviceCategory::Other,
    }
}

fn open_usage(api: &HidApi, info: &DeviceInfo, usage: u16) -> Result<HidDevice, DeviceError> {
    let key = path_key(&info.path().to_string_lossy());
    for candidate in api.device_list() {
        if candidate.vendor_id() == info.vendor_id()
            && candidate.product_id() == info.product_id()
            && candidate.interface_number() == 2
            && candidate.usage_page() == 0xFF00
            && candidate.usage() == usage
            && path_key(&candidate.path().to_string_lossy()) == key
        {
            return candidate.open_device(api).map_err(io);
        }
    }
    Err(io(format!("usage {usage} is missing")))
}

pub fn open(
    api: &HidApi,
    info: &DeviceInfo,
    name: &str,
) -> Result<Option<LogitechLightspeed>, DeviceError> {
    let short = open_usage(api, info, 1)?;
    let Some((wireless_pid, index)) = paired_device(&short)? else {
        return Ok(None);
    };
    if !logitech_lightspeed::connected_at(&short, index) {
        return Ok(None);
    }
    let long = open_usage(api, info, 2)?;
    let mut last_err = io("device did not answer");
    let mut ready = None;
    for attempt in 0..logitech_lightspeed::ATTEMPTS {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(50));
        }
        match logitech_lightspeed::probe_at(&long, index, false) {
            Ok(found) => {
                ready = Some(found);
                break;
            }
            Err(err) => last_err = err,
        }
    }
    let Some(ready) = ready else {
        let _ = last_err;
        return Ok(None);
    };
    let model = if ready.name.is_empty() {
        name.to_string()
    } else {
        ready.name.clone()
    };
    let kind = ready.kind;
    Ok(Some(LogitechLightspeed::from_probe(
        long,
        ready,
        index,
        wireless_pid,
        model,
        category(kind),
    )))
}

pub fn open_device(
    api: &HidApi,
    info: &DeviceInfo,
    name: &str,
) -> Result<Option<Box<dyn RgbDevice>>, DeviceError> {
    Ok(open(api, info, name)?.map(|device| Box::new(device) as Box<dyn RgbDevice>))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_reports_match_openrgb() {
        assert_eq!(
            short_report(GET_REGISTER, CONNECTION_REGISTER, 0),
            [0x10, 0xFF, 0x81, 0x02, 0, 0, 0]
        );
        assert_eq!(
            short_report(SET_REGISTER, CONNECTION_REGISTER, FAKE_RECONNECT),
            [0x10, 0xFF, 0x80, 0x02, 0x02, 0, 0]
        );
        let announcement = [0x10u8, 0x01, 0x41, 0x04, 0x00, 0x79, 0x40];
        let pid = u16::from(announcement[5]) | (u16::from(announcement[6]) << 8);
        assert_eq!(pid, 0x4079);
        assert_eq!(announcement[1], 0x01);
        assert_eq!(
            crate::logitech_lightspeed::long_report_at(0x01, 0x0B, 0x80, &[1, 1])[1],
            0x01
        );
    }

    #[test]
    fn path_key_keeps_two_receivers_apart() {
        let usage1 = r"\\?\hid#vid_046d&pid_c539&mi_02&col01#8&b41415e&0&0000#{guid}";
        let usage2 = r"\\?\hid#vid_046d&pid_c539&mi_02&col02#8&b41415e&0&0001#{guid}";
        let other = r"\\?\hid#vid_046d&pid_c539&mi_02&col01#8&aaaaaaa&0&0000#{guid}";
        assert_eq!(path_key(usage1), path_key(usage2));
        assert_ne!(path_key(usage1), path_key(other));
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in found {
            assert_eq!(row.0, 0x046D);
            assert_eq!(row.2, 2);
            assert_eq!(row.4, 0xFF00);
            assert_eq!(row.5, 0x0001);
            assert!(matches!(row.1, 0xC539 | 0xC53A));
        }
    }
}
