//! Match hardware identifiers independently of transport validation.
//! PCI facts cross-checked against OpenRGB detector tables, see docs/HARDWARE_PLAYBOOK.md.
pub use halo_core_types::is_webhid_peripheral;

pub fn gpu_protocol(device: u16, vendor: u16, board: u16, addr: u8) -> Option<&'static str> {
    if let Some(proto) = gpu_protocol_for(0x10de, device, vendor, board, addr) {
        return Some(proto);
    }
    let key = format!("{device:04x},{vendor:04x},{board:04x},{addr:02x},");
    include_str!("../../../manifests/nvidia-pci.csv")
        .lines()
        .find_map(|row| row.strip_prefix(&key))
}

pub fn gpu_protocol_for(
    pci_vendor: u16,
    device: u16,
    vendor: u16,
    board: u16,
    addr: u8,
) -> Option<&'static str> {
    crate::generated_ids::PCI
        .iter()
        .find(|r| (r.0, r.1, r.2, r.3, r.4) == (pci_vendor, device, vendor, board, addr))
        .map(|row| match row.5 {
            "DetectMSIGPUControllers" => "msi",
            "DetectMSIGPUv2Controllers" => "ite9",
            "DetectAsusAuraGPUControllers" => "aura",
            "DetectEVGAAmpereGPUControllers" => "evga",
            "DetectPalitGPUv1Controllers" => "palit1",
            "DetectPalitGPUv2Controllers" => "palit2",
            "DetectZotacV2GPUControllers" => "zotac",
            "DetectColorfulGPUControllers" => "igame",
            "DetectGigabyteRGBFusion2GPUControllers" => "fusion",
            name if name.starts_with("DetectGigabyteRGBFusion2Blackwell") => "fusion50",
            "DetectGalaxGPUControllers" => "galax",
            "DetectManliGPUControllers" => "manli",
            "DetectSapphireV1Controllers" => "sapphire1",
            "DetectSapphireV3Controllers" => "sapphire3",
            "DetectPowerColorRedDevilGPUControllersV1" => "powercolor1",
            "DetectPowerColorRedDevilGPUControllersV2" => "powercolor2",
            name => name,
        })
}

pub fn gpu_model_name(
    pci_vendor: u16,
    device: u16,
    vendor: u16,
    board: u16,
    addr: u8,
) -> Option<&'static str> {
    crate::generated_ids::PCI
        .iter()
        .find(|r| (r.0, r.1, r.2, r.3, r.4) == (pci_vendor, device, vendor, board, addr))
        .map(|row| row.6)
}

pub fn hid(vid: u16, pid: u16, interface: i32, page: u16, usage: u16) -> Option<&'static str> {
    hid_binding(vid, pid, interface, page, usage).map(|r| r.7)
}
pub fn hid_binding(
    vid: u16,
    pid: u16,
    interface: i32,
    page: u16,
    usage: u16,
) -> Option<&'static crate::generated_ids::HidId> {
    if (vid, pid) == (0x1b1c, 0x1bf0) && (interface != 1 || page != 0xff42) {
        return None;
    }
    if crate::filtered_reason(vid, pid).is_some() {
        return None;
    }
    let matches = |k: i32, v: i32| k == -1 || k == v;
    crate::generated_ids::HID
        .iter()
        .filter(|r| {
            matches(r.0, vid.into())
                && matches(r.1, pid.into())
                && matches(r.2, interface)
                && matches(r.3, 1)
                && matches(r.4, page.into())
                && matches(r.5, usage.into())
        })
        .max_by_key(|r| {
            [r.0, r.1, r.2, r.3, r.4, r.5]
                .into_iter()
                .filter(|&x| x != -1)
                .count()
        })
}
pub fn motherboard(vid: u16, pid: u16) -> Option<&'static str> {
    match (vid, pid) {
        (0x048d, 0x5711 | 0x5702 | 0x8297 | 0x8950) | (0x0414, 0xa100) => Some("Gigabyte ITE"),
        (
            0x0b05,
            0x1867 | 0x1872 | 0x1889 | 0x18a3 | 0x18a5 | 0x18f3 | 0x1939 | 0x19af | 0x1a52 | 0x1aa6
            | 0x1b29 | 0x1bed,
        ) => Some("ASUS Aura"),
        (0x1462, p)
            if crate::generated_ids::HID.iter().any(|r| {
                r.0 == 0x1462 && r.1 == i32::from(p) && r.6 == "DetectMSIMotherboardControllers"
            }) =>
        {
            Some("MSI Mystic Light")
        }
        (0x0db0, 0x0076) => Some("MSI Mystic Light"),
        (0x26ce, 0x01a2 | 0x01a6) => Some("ASRock Polychrome"),
        _ => None,
    }
}
pub fn peripheral(vid: u16, pid: u16) -> Option<&'static str> {
    match (vid, pid) {
        (0x352d, 0x2383) => Some("DrunkDeer A75"),
        (0x1532, 0x0203 | 0x0209 | 0x0046) => Some("Razer Chroma"),
        (0x1038, 0x184c) => Some("SteelSeries Rival"),
        (0x046d, 0xc336 | 0xc332 | 0xc08b) => Some("Logitech HID++"),
        (0x054c, 0x0ce6 | 0x0df2) => Some("Sony DualSense"),
        (0x054c, 0x05c4 | 0x09cc | 0x0ba0) => Some("Sony DualShock 4"),
        _ => None,
    }
}

pub fn ene_layout(name: &str) -> Option<(u16, usize)> {
    match name {
        "DIMM_LED-0100" | "DIMM_LED-0101" | "DIMM_LED-0102" | "DIMM_LED-0103" => Some((0x8000, 5)),
        "AUDA0-E6K5-0101" => Some((0x8100, 10)),
        "AUMA0-E8K4-0101" => Some((0x8000, 8)),
        "AUMA0-E6K5-0104" | "AUMA0-E6K5-0105" | "AUMA0-E6K5-0106" | "AUMA0-E6K5-0107" => {
            Some((0x8100, 32))
        }
        _ => None,
    }
}
pub const ENE_FAMILIES: &str = "ENE • G.Skill, Kingston / HyperX, TeamGroup, Patriot, Zadak";
pub const CORSAIR_RANGES: [std::ops::RangeInclusive<u8>; 2] = [0x58..=0x5f, 0x18..=0x1f];
pub const BALLISTIX_RANGES: [std::ops::RangeInclusive<u8>; 2] = [0x39..=0x3c, 0x20..=0x23];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_guards() {
        assert_eq!(gpu_protocol(0x2f04, 0x1462, 0x5322, 0x68), Some("ite9"));
        assert_eq!(
            hid(0x0b05, 0x19af, 1, 0xff72, 0xa1),
            Some("ASUS Aura Motherboard")
        );
        assert_eq!(hid(0x0b05, 0x19af, 1, 0xff72, 0xa2), None);
        assert!(crate::generated_ids::I2C
            .iter()
            .any(|r| r.0 == "DetectCrucialControllers"));
        assert_eq!(gpu_protocol(0x2216, 0x1462, 0x3897, 0x68), Some("msi"));
        for brand in [
            "NuPhy",
            "MelGeek",
            "Akko",
            "MonsGeek",
            "Attack Shark",
            "Aula",
            "VXE",
            "ATK",
            "VGN",
            "Mad Lions",
            "FGG",
            "MCHOSE",
            "Lemokey",
            "Epomaker",
            "Chilkey",
            "WLMouse",
            "Lamzu",
            "Pulsar",
            "Finalmouse",
            "Scyrox",
            "Ninjutso",
            "Arbiter Studio",
            "Kreo",
        ] {
            assert!(is_webhid_peripheral(0, 1, brand, ""), "{brand}");
        }
        assert!(is_webhid_peripheral(0, 0xff60, "", ""));
        assert!(!is_webhid_peripheral(0, 0x59, "", "Generic Mouse"));
        assert!(!is_webhid_peripheral(0, 1, "", "FlatKey"));
        assert_eq!(gpu_protocol(0x2216, 0x1462, 0x3897, 0x49), None);
        assert!(motherboard(0x0db0, 0x0076).is_some());
        assert!(motherboard(0x0db0, 0x9999).is_none());
        assert!(peripheral(0x352d, 0x2384).is_none());
        assert!(ene_layout("unknown").is_none());
        for range in CORSAIR_RANGES.into_iter().chain(BALLISTIX_RANGES) {
            assert!(!range.into_iter().any(|a| (0x48..=0x57).contains(&a)));
        }
    }
}
