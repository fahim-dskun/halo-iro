#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HidBusError {
    #[error("hidapi initialization failed: {0}")]
    Init(String),
    #[error("failed to open HID device {vid:#06x}:{pid:#06x}: {reason}")]
    Open { vid: u16, pid: u16, reason: String },
    #[error("HID write failed: {0}")]
    Write(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredHidInterface {
    pub vendor_id: u16,
    pub product_id: u16,
    pub vendor_hex: String,
    pub product_hex: String,
    pub manufacturer: Option<String>,
    pub product_name: Option<String>,
    pub serial_number: Option<String>,
    pub interface_number: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub path: String,
    #[serde(default)]
    pub is_webhid_peripheral: bool,
    pub known_lighting_family: Option<String>,
}

/// Classify well-known RGB vendor IDs (zero writes; read-only identification).
pub fn classify_vendor(vid: u16, pid: u16) -> Option<String> {
    if matches!(
        (vid, pid),
        (0x1532, 0x00b7 | 0x00bf) | (0x0416, 0x5302) | (0x1b1c, 0x1bf0)
    ) {
        return None;
    }
    if (vid, pid) == (0x0416, 0x8001) {
        return Some("Thermalright LED controller".into());
    }
    match vid {
        0x048D => match pid {
            0x5711 | 0x5702 | 0x8297 => Some("Gigabyte ITE RGB Fusion / ARGB_V2 Controller".into()),
            _ => Some("ITE Tech Motherboard Lighting Controller".into()),
        },
        0x352D => Some("DrunkDeer Hall-Effect Keyboard (WebHID)".into()),
        0x0B05 => Some("ASUS Aura USB Controller".into()),
        0x03F0 | 0x0951 => Some("HyperX / Kingston HID".into()),
        0x1462 | 0x0DB0 => Some("MSI Mystic Light USB Controller".into()),
        0x1B1C => Some("Corsair USB HID Controller".into()),
        0x1532 => Some("Razer Chroma USB HID Device".into()),
        0x1E71 => Some("NZXT RGB / Fan Controller".into()),
        0x0CF2 => Some("Lian Li UNI FAN / Strimer Controller".into()),
        0x046D => Some("Logitech G LIGHTSYNC Device".into()),
        0x1038 => Some("SteelSeries Prism Device".into()),
        0x26CE => Some("ASRock Polychrome USB Controller".into()),
        0x3434 => Some("Keychron Keyboard".into()),
        0x31E3 => Some("Wooting Keyboard".into()),
        _ => None,
    }
}

/// Safely enumerate all connected HID interfaces without sending any packets.
pub fn enumerate_hid_devices() -> Result<Vec<DiscoveredHidInterface>, HidBusError> {
    let api = hidapi::HidApi::new().map_err(|e| HidBusError::Init(e.to_string()))?;
    let mut results = Vec::new();

    for dev in api.device_list() {
        let vid = dev.vendor_id();
        let pid = dev.product_id();
        results.push(DiscoveredHidInterface {
            vendor_id: vid,
            product_id: pid,
            vendor_hex: format!("{vid:#06x}"),
            product_hex: format!("{pid:#06x}"),
            manufacturer: dev.manufacturer_string().map(str::to_string),
            product_name: dev.product_string().map(str::to_string),
            serial_number: dev.serial_number().map(str::to_string),
            interface_number: dev.interface_number(),
            usage_page: dev.usage_page(),
            usage: dev.usage(),
            path: dev.path().to_string_lossy().into_owned(),
            is_webhid_peripheral: halo_core_types::is_webhid_peripheral(
                vid,
                dev.usage_page(),
                dev.manufacturer_string().unwrap_or(""),
                dev.product_string().unwrap_or(""),
            ),
            known_lighting_family: classify_vendor(vid, pid),
        });
    }

    Ok(results)
}
