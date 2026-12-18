//! Discovery for controller families ported from OpenRGB's protocol notes. Every driver here
//! is unverified on real hardware, so discovery only runs with experimental devices enabled.
use halo_core_types::RgbDevice;
use hidapi::HidApi;
use std::collections::HashSet;

pub fn discover(
    api: &HidApi,
    yielded: &impl Fn(u16, u16) -> bool,
    claimed: &mut Vec<String>,
    devices: &mut Vec<Box<dyn RgbDevice>>,
) {
    let mut opened = HashSet::new();
    for info in api.device_list() {
        let (vid, pid) = (info.vendor_id(), info.product_id());
        let pair = format!("{vid:04x}:{pid:04x}");
        if yielded(vid, pid) || claimed.contains(&pair) || opened.contains(&pair) {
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
        let result: Option<Result<Box<dyn RgbDevice>, _>> = match binding.6 {
            name if crate::thermaltake::Model::from_detector(name).is_some() => {
                let model = crate::thermaltake::Model::from_detector(name).unwrap();
                Some(
                    crate::thermaltake::ThermaltakeRiing::open(api, info, model)
                        .map(|d| Box::new(d) as Box<dyn RgbDevice>),
                )
            }
            crate::corsair_hydro::DETECTOR => Some(
                crate::corsair_hydro::CorsairHydroPlatinum::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::corsair_peripheral::DETECTOR => Some(
                crate::corsair_peripheral::CorsairPeripheral::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::corsair_v2::DETECTOR => Some(
                crate::corsair_v2::CorsairV2Hardware::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::corsair_v2::SOFTWARE_DETECTOR => Some(
                crate::corsair_v2::CorsairV2Hardware::open_software(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_v2::DETECTOR => Some(
                crate::cooler_master_v2::CoolerMasterV2Keyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::evision::DETECTOR => Some(
                crate::evision::EVisionKeyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_vulcan::DETECTOR => Some(
                crate::roccat_vulcan::RoccatVulcanKeyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::redragon::DETECTOR => Some(
                crate::redragon::RedragonMouse::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cherry::DETECTOR => Some(
                crate::cherry::CherryKeyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::asus_mouse::DETECTOR => {
                match crate::asus_mouse::AsusAuraMouse::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            crate::drgb::DETECTOR => match crate::drgb::Drgb::open(api, info, binding.7) {
                Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                Ok(None) => None,
                Err(e) => Some(Err(e)),
            },
            crate::asus_keyboard::DETECTOR => {
                match crate::asus_keyboard::AsusAuraKeyboard::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            _ => None,
        };
        match result {
            Some(Ok(device)) => {
                opened.insert(pair.clone());
                claimed.push(pair);
                devices.push(device);
            }
            Some(Err(e)) => eprintln!("{} ({pair}): {e}", binding.7),
            None => {}
        }
    }
}
