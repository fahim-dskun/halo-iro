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
        if (vid, pid) == (0x1b1c, 0x1bf0)
            && !info
                .product_string()
                .is_some_and(|name| name.to_ascii_lowercase().contains("m75"))
        {
            continue;
        }
        if let Some(headset) = crate::bragi::Headset::open(api, info) {
            claimed.push(pair);
            devices.push(Box::new(headset));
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
            crate::cooler_master_mouse::DETECTOR => Some(
                crate::cooler_master_mouse::CoolerMasterMouse::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_mm711::DETECTOR => Some(
                crate::cooler_master_mm711::CoolerMasterMm711::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_mm712::DETECTOR => Some(
                crate::cooler_master_mm712::CoolerMasterMm712::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_mp750::DETECTOR => Some(
                crate::cooler_master_mp750::CoolerMasterMp750::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_rgb::DETECTOR => Some(
                crate::cooler_master_rgb::CoolerMasterRgb::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_gpu::DETECTOR => Some(
                crate::cooler_master_gpu::CoolerMasterGpu::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_monitor::DETECTOR => Some(
                crate::cooler_master_monitor::CoolerMasterMonitor::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_gd160::DETECTOR => Some(
                crate::cooler_master_gd160::CoolerMasterGd160::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_small_argb::DETECTOR => Some(
                crate::cooler_master_small_argb::CoolerMasterSmallArgb::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_v1::DETECTOR => Some(
                crate::cooler_master_v1::CoolerMasterV1Keyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_v3::DETECTOR => Some(
                crate::cooler_master_v3::CoolerMasterV3Keyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::razer_kraken::DETECTOR => Some(
                crate::razer_kraken::RazerKraken::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::razer_kraken_v3::DETECTOR => Some(
                crate::razer_kraken_v3::RazerKrakenV3::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::razer_kraken_v4::DETECTOR => Some(
                crate::razer_kraken_v4::RazerKrakenV4::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::razer_hanbo::DETECTOR => Some(
                crate::razer_hanbo::RazerHanbo::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::razer_argb::DETECTOR => Some(
                crate::razer_argb::RazerArgb::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cooler_master_argb_gen2::DETECTOR => Some(
                crate::cooler_master_argb_gen2::CoolerMasterArgbGen2::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::evision::DETECTOR => Some(
                crate::evision::EVisionKeyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::gai_zhong_gai::DETECTOR => Some(
                crate::gai_zhong_gai::GaiZhongGai::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            detector if crate::hyperx::handles(detector) => {
                match crate::hyperx::Hyperx::open(api, info, detector, binding.7) {
                    Ok(Some(device)) => Some(Ok(Box::new(device) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(err) => Some(Err(err)),
                }
            }
            crate::instant_mouse::DETECTOR => Some(
                crate::instant_mouse::InstantMouse::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::lenovo_legion::DETECTOR => Some(
                crate::lenovo_legion::LenovoLegion::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::lenovo_legion_gen7::DETECTOR => Some(
                crate::lenovo_legion_gen7::LenovoLegionGen7::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::lenovo_4zone::DETECTOR => Some(
                crate::lenovo_4zone::Lenovo4Zone::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            detector if crate::logitech::handles(detector) => {
                match crate::logitech::Logitech::open(api, info, detector, binding.7) {
                    Ok(Some(device)) => Some(Ok(Box::new(device) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(err) => Some(Err(err)),
                }
            }
            crate::logitech_lightspeed::DETECTOR => Some(
                crate::logitech_lightspeed::LogitechLightspeed::open(api, info, binding.7)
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
            crate::bloody_mouse::DETECTOR => Some(
                crate::bloody_mouse::BloodyMouse::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::asus_monitor::DETECTOR => Some(
                crate::asus_monitor::AsusMonitor::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::asus_aura_monitor::DETECTOR => Some(
                crate::asus_aura_monitor::AsusAuraMonitor::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::areson::DETECTOR => Some(
                crate::areson::AresonMouse::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::asus_mouse::DETECTOR => {
                match crate::asus_mouse::AsusAuraMouse::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            crate::nollie::DETECTOR => match crate::nollie::Nollie::open(api, info, binding.7) {
                Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                Ok(None) => None,
                Err(e) => Some(Err(e)),
            },
            crate::corsair_icue_link::DETECTOR => Some(
                crate::corsair_icue_link::CorsairIcueLink::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::drgb::DETECTOR => match crate::drgb::Drgb::open(api, info, binding.7) {
                Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                Ok(None) => None,
                Err(e) => Some(Err(e)),
            },
            detector if crate::asus_gap::handles(detector) => {
                match crate::asus_gap::AsusGap::open(api, info, detector, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            crate::msi_laptop::DETECTOR => Some(
                crate::msi_laptop::MsiLaptop::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::das_keyboard::DETECTOR => Some(
                crate::das_keyboard::DasKeyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            detector if crate::evision_v2::handles(detector) => {
                match crate::evision_v2::EVisionV2::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            crate::fnatic_streak::DETECTOR => Some(
                crate::fnatic_streak::FnaticStreak::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            detector if crate::gigabyte_aorus_laptop::handles(detector) => Some(
                crate::gigabyte_aorus_laptop::AorusLaptop::open(api, info, detector, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::realtek_bridge::DETECTOR => {
                match crate::realtek_bridge::RealtekBridge::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            crate::royuan_legacy::DETECTOR | crate::royuan_legacy::K86 => {
                match crate::royuan_legacy::RoyuanLegacy::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            crate::sinowealth_mouse::DETECTOR => {
                match crate::sinowealth_mouse::SinowealthMouse::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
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
