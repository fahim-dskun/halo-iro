//! Data-driven device plugin descriptor loader (`%APPDATA%\halo-iro\plugins\*.json`).
//!
//! Allows adding SignalRGB-style LED layout/coordinate maps and OpenRGB/SignalRGB
//! protocol bindings for new HID peripherals or PCI GPUs without recompiling halo-iro.

use halo_core_types::{DeviceCategory, DeviceSyncMode, Point2D};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginProtocol {
    HyperxPlanar,
    QmkVia,
    RazerMatrix,
    MsiBlackwell,
    PnyBlackwell,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevicePluginManifest {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default = "default_vendor")]
    pub vendor: String,
    pub protocol: PluginProtocol,
    #[serde(default = "default_category")]
    pub category: DeviceCategory,
    /// USB HID identifiers (hex `"0x0951"` or decimal).
    #[serde(default)]
    pub vid: Option<String>,
    #[serde(default)]
    pub pid: Option<String>,
    #[serde(default)]
    pub interface: Option<i32>,
    #[serde(default)]
    pub usage_page: Option<String>,
    #[serde(default)]
    pub usage: Option<String>,
    /// PCI GPU identifiers (hex `"0x2f04"` or decimal).
    #[serde(default)]
    pub pci_device: Option<String>,
    #[serde(default)]
    pub pci_subvendor: Option<String>,
    #[serde(default)]
    pub pci_subdevice: Option<String>,
    #[serde(default)]
    pub i2c_addr: Option<String>,
    /// SignalRGB-style coordinate grid `[width, height]`.
    #[serde(default)]
    pub grid_size: Option<[u16; 2]>,
    #[serde(default)]
    pub led_names: Vec<String>,
    #[serde(default)]
    pub led_positions: Vec<[f32; 2]>,
    #[serde(default)]
    pub wire_indices: Vec<u16>,
    #[serde(default)]
    pub sync_mode: Option<DeviceSyncMode>,
}

fn default_vendor() -> String {
    "Custom".into()
}

fn default_category() -> DeviceCategory {
    DeviceCategory::Other
}

/// Summary of one validated loaded plugin manifest for diagnostics and UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadedPluginInfo {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub protocol: PluginProtocol,
    pub led_count: usize,
    pub source_file: String,
}

pub fn parse_u16_id(raw: &str) -> Option<u16> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u16>().ok()
    }
}

pub fn parse_u8_id(raw: &str) -> Option<u8> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u8>().ok()
    }
}

impl DevicePluginManifest {
    pub fn vid_u16(&self) -> Option<u16> {
        self.vid.as_deref().and_then(parse_u16_id)
    }
    pub fn pid_u16(&self) -> Option<u16> {
        self.pid.as_deref().and_then(parse_u16_id)
    }
    pub fn matches_interface(&self, interface: i32, page: u16, usage: u16) -> bool {
        interface == self.interface.unwrap_or(3)
            && (self.usage_page.is_none() || self.usage_page_u16() == Some(page))
            && (self.usage.is_none() || self.usage_u16() == Some(usage))
    }
    pub fn usage_page_u16(&self) -> Option<u16> {
        self.usage_page.as_deref().and_then(parse_u16_id)
    }
    pub fn usage_u16(&self) -> Option<u16> {
        self.usage.as_deref().and_then(parse_u16_id)
    }
    pub fn pci_device_u16(&self) -> Option<u16> {
        self.pci_device.as_deref().and_then(parse_u16_id)
    }
    pub fn pci_subvendor_u16(&self) -> Option<u16> {
        self.pci_subvendor.as_deref().and_then(parse_u16_id)
    }
    pub fn pci_subdevice_u16(&self) -> Option<u16> {
        self.pci_subdevice.as_deref().and_then(parse_u16_id)
    }
    pub fn i2c_addr_u8(&self) -> Option<u8> {
        self.i2c_addr.as_deref().and_then(parse_u8_id)
    }

    pub fn effective_id(&self) -> String {
        if !self.id.trim().is_empty() {
            return self.id.trim().to_string();
        }
        let slug: String = self
            .name
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        format!("plugin-{}", slug.trim_matches('-'))
    }

    pub fn led_count(&self) -> usize {
        self.led_positions
            .len()
            .max(self.wire_indices.len())
            .max(self.led_names.len())
            .clamp(1, 512)
    }

    /// Normalize `[x, y]` grid coordinates (SignalRGB style) into centered `halo-iro` canvas points.
    pub fn normalized_positions(&self) -> Vec<Point2D> {
        if self.led_positions.is_empty() {
            return Vec::new();
        }
        let [w, h] = self.grid_size.unwrap_or_else(|| {
            let max_x = self
                .led_positions
                .iter()
                .map(|p| p[0])
                .fold(1.0f32, f32::max)
                .ceil() as u16;
            let max_y = self
                .led_positions
                .iter()
                .map(|p| p[1])
                .fold(1.0f32, f32::max)
                .ceil() as u16;
            [max_x + 1, max_y + 1]
        });
        let span = f32::from(w.saturating_sub(1).max(1));
        let y_mid = f32::from(h.saturating_sub(1)) / (2.0 * span);
        self.led_positions
            .iter()
            .map(|&[gx, gy]| Point2D {
                x: (gx / span) - 0.5,
                y: (gy / span) - y_mid,
            })
            .collect()
    }
}

pub fn default_plugins_dir() -> Option<PathBuf> {
    dirs_config_dir().map(|d| d.join("plugins"))
}

fn dirs_config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("halo-iro"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|p| p.join("halo-iro"))
    }
}

pub fn load_plugins_from_dir(dir: &Path) -> (Vec<(DevicePluginManifest, String)>, Vec<String>) {
    let mut loaded = Vec::new();
    let mut warnings = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (loaded, warnings);
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();
    paths.sort();

    for path in paths {
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("plugin.json")
            .to_string();
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|raw| {
                serde_json::from_str::<DevicePluginManifest>(&raw).map_err(|e| e.to_string())
            }) {
            Ok(manifest) => {
                if manifest.name.trim().is_empty() {
                    warnings.push(format!("Plugin {filename}: empty device name, skipped"));
                    continue;
                }
                loaded.push((manifest, filename));
            }
            Err(e) => warnings.push(format!("Plugin {filename}: invalid JSON ({e})")),
        }
    }
    (loaded, warnings)
}

pub fn load_user_plugins() -> (
    Vec<DevicePluginManifest>,
    Vec<LoadedPluginInfo>,
    Vec<String>,
) {
    let Some(dir) = default_plugins_dir() else {
        return (vec![], vec![], vec![]);
    };
    let (items, warnings) = load_plugins_from_dir(&dir);
    let mut manifests = Vec::with_capacity(items.len());
    let mut infos = Vec::with_capacity(items.len());
    for (m, source_file) in items {
        infos.push(LoadedPluginInfo {
            id: m.effective_id(),
            name: m.name.clone(),
            vendor: m.vendor.clone(),
            protocol: m.protocol.clone(),
            led_count: m.led_count(),
            source_file,
        });
        manifests.push(m);
    }
    (manifests, infos, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_signalrgb_style_json_manifest_and_normalizes_positions() {
        let json = r#"{
            "name": "Custom RTX 5070 Layout",
            "vendor": "MSI",
            "protocol": "msi_blackwell",
            "category": "gpu",
            "pci_device": "0x2f04",
            "pci_subvendor": "0x1462",
            "pci_subdevice": "0x5322",
            "i2c_addr": "0x68",
            "grid_size": [10, 2],
            "led_names": ["Logo 1", "Logo 2", "Logo 3", "Fan 1", "Fan 2", "Fan 3"],
            "led_positions": [[0, 0], [1, 0], [2, 0], [8, 0], [9, 0], [7, 1]],
            "wire_indices": [0, 1, 2, 3, 4, 5]
        }"#;
        let m: DevicePluginManifest = serde_json::from_str(json).unwrap();
        assert_eq!(m.pci_device_u16(), Some(0x2f04));
        assert_eq!(m.pci_subvendor_u16(), Some(0x1462));
        assert_eq!(m.pci_subdevice_u16(), Some(0x5322));
        assert_eq!(m.i2c_addr_u8(), Some(0x68));
        assert_eq!(m.led_count(), 6);
        let pts = m.normalized_positions();
        assert_eq!(pts.len(), 6);
        assert!((pts[0].x - (-0.5)).abs() < 1e-4);
        assert!((pts[4].x - 0.5).abs() < 1e-4);
        assert!(pts[5].y > pts[0].y);
    }

    #[test]
    fn loads_manifests_from_directory_and_skips_malformed() {
        let dir = std::env::temp_dir().join(format!("halo_plugin_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("hyperx.json"),
            r#"{"name":"HyperX Test","vendor":"HyperX","protocol":"hyperx_planar","vid":"0x0951","pid":"0x16e5","interface":3,"led_positions":[[0,0],[1,0]],"wire_indices":[0,12]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("broken.json"), "{not-json").unwrap();
        let (loaded, warnings) = load_plugins_from_dir(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].0.vid_u16(), Some(0x0951));
        assert_eq!(warnings.len(), 1);
    }
}
