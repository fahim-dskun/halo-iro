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
        // Keychron K3 and Valkyrie VK99 share this USB id on different interfaces.
        // EK Loop Connect and LightSalt share 0483:5750 the same way.
        // MSI monitor and Optix share 1462:3fa4 on different usage pages.
        // Genesis Xenon 200 and ZET Fury Pro share 258a:1007.
        let shared_interfaces = matches!(
            (vid, pid),
            (0x05ac, 0x024f) | (0x0483, 0x5750) | (0x1462, 0x3fa4) | (0x258a, 0x1007)
        );
        let open_key = if (vid, pid) == (0x1462, 0x3fa4) {
            format!(
                "{pair}:{}:{:04x}",
                info.interface_number(),
                info.usage_page()
            )
        } else if shared_interfaces {
            format!("{pair}:{}", info.interface_number())
        } else {
            pair.clone()
        };
        if yielded(vid, pid)
            || (!shared_interfaces && claimed.contains(&pair))
            || opened.contains(&open_key)
        {
            continue;
        }
        if (vid, pid) == (0x1b1c, 0x1bf0)
            && !info
                .product_string()
                .is_some_and(|name| name.to_ascii_lowercase().contains("m75"))
        {
            continue;
        }
        if (vid, pid) == (0x258a, 0x1007) {
            if yielded(vid, pid) {
                continue;
            }
            let fury_key = format!("{pair}:fury");
            let xenon_key = format!("{pair}:xenon");
            let fury_collection =
                info.interface_number() == 1 && info.usage_page() == 0xff00 && info.usage() == 1;
            let fury_present = api.device_list().any(|candidate| {
                candidate.vendor_id() == vid
                    && candidate.product_id() == pid
                    && candidate.interface_number() == 1
                    && candidate.usage_page() == 0xff00
                    && candidate.usage() == 1
            });
            let mut fury_declined = false;
            if !opened.contains(&fury_key) && fury_collection {
                match crate::zet_fury_pro::ZetFuryPro::open(api, info) {
                    Ok(Some(device)) => {
                        opened.insert(fury_key.clone());
                        if !claimed.contains(&pair) {
                            claimed.push(pair.clone());
                        }
                        devices.push(Box::new(device));
                    }
                    Ok(None) => fury_declined = true,
                    Err(err) => eprintln!("ZET Fury Pro ({pair}): {err}"),
                }
            }
            let xenon_tried = format!("{pair}:xenon-tried");
            if !opened.contains(&xenon_tried)
                && !opened.contains(&fury_key)
                && (!fury_present || fury_declined)
            {
                opened.insert(xenon_tried);
                match crate::genesis_xenon_200::GenesisXenon200::open(api, info) {
                    Ok(device) => {
                        opened.insert(xenon_key);
                        if !claimed.contains(&pair) {
                            claimed.push(pair.clone());
                        }
                        devices.push(Box::new(device));
                    }
                    Err(err) => eprintln!("Genesis Xenon 200 ({pair}): {err}"),
                }
            }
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
        if binding.6 == crate::logitech_hidpp20::DETECTOR {
            match crate::logitech_hidpp20::open_all(api, info, binding.7) {
                Ok(found) if !found.is_empty() => {
                    opened.insert(open_key);
                    if !claimed.contains(&pair) {
                        claimed.push(pair);
                    }
                    for device in found {
                        devices.push(Box::new(device));
                    }
                }
                Ok(_) => {}
                Err(err) => eprintln!("{} ({pair}): {err}", binding.7),
            }
            continue;
        }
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
            crate::hp_omen_30l::DETECTOR => Some(
                crate::hp_omen_30l::HpOmen30L::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::holtek_a070::DETECTOR => Some(
                crate::holtek_a070::HoltekA070::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::hyte_keyboard::DETECTOR => Some(
                crate::hyte_keyboard::HyteKeyboard::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::jginyue_usb::DETECTOR => Some(
                crate::jginyue_usb::JginyueUsb::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::klipsch_lumina::DETECTOR => Some(
                crate::klipsch_lumina::KlipschLumina::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::keychron_keyboard::DETECTOR => Some(
                crate::keychron_keyboard::KeychronKeyboard::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::jginyue_usb_v2::DETECTOR => {
                match crate::jginyue_usb_v2::JginyueUsbV2::open(api, info) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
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
            crate::lego_dimensions::DETECTOR => Some(
                crate::lego_dimensions::LegoDimensions::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::lexip_mouse::DETECTOR => Some(
                crate::lexip_mouse::LexipMouse::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::lg_monitor::DETECTOR => Some(
                crate::lg_monitor::LgMonitor::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::light_salt::DETECTOR => Some(
                crate::light_salt::LightSalt::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::lenovo_m300::DETECTOR => Some(
                crate::lenovo_m300::LenovoM300::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::lenovo_motherboard::DETECTOR => Some(
                crate::lenovo_motherboard::LenovoMotherboard::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::lenovo_k510::DETECTOR => Some(
                crate::lenovo_k510::LenovoK510::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::lenovo_k500::DETECTOR => Some(
                crate::lenovo_k500::LenovoK500::open(api, info)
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
            crate::roccat_sense_aimo::DETECTOR => Some(
                crate::roccat_sense_aimo::RoccatSenseAimo::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_burst::DETECTOR | crate::roccat_burst::PRO_DETECTOR => Some(
                crate::roccat_burst::RoccatBurst::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_burst_pro_air::DETECTOR => Some(
                crate::roccat_burst_pro_air::RoccatBurstProAir::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_elo::DETECTOR => Some(
                crate::roccat_elo::RoccatElo::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_horde::DETECTOR => Some(
                crate::roccat_horde::RoccatHorde::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_kone_pro::DETECTOR => Some(
                crate::roccat_kone_pro::RoccatKonePro::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_kone_xp::DETECTOR => Some(
                crate::roccat_kone_xp::RoccatKoneXp::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_kone_xtd::DETECTOR => Some(
                crate::roccat_kone_xtd::RoccatKoneXtd::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_kone_aimo::DETECTOR => Some(
                crate::roccat_kone_aimo::RoccatKoneAimo::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_kova::DETECTOR => Some(
                crate::roccat_kova::RoccatKova::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::roccat_kone_pro_air::DETECTOR => Some(
                crate::roccat_kone_pro_air::RoccatKoneProAir::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::redsquare_keyrox::DETECTOR => Some(
                crate::redsquare_keyrox::RedSquareKeyrox::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::nzxt_kraken::DETECTOR => Some(
                crate::nzxt_kraken::NzxtKraken::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::mintaka_keyboard::DETECTOR => Some(
                crate::mintaka_keyboard::MintakaKeyboard::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::mnt_keyboard::DETECTOR => Some(
                crate::mnt_keyboard::MntKeyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::mountain_60::DETECTOR => Some(
                crate::mountain_60::Mountain60::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::mountain_everest::DETECTOR => Some(
                crate::mountain_everest::MountainEverest::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::n5312a::DETECTOR => Some(
                crate::n5312a::N5312A::open(api, info).map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::nzxt_hue1::DETECTOR => Some(
                crate::nzxt_hue1::NzxtHue1::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::nzxt_mouse::DETECTOR => Some(
                crate::nzxt_mouse::NzxtMouse::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::nvidia_esa::DETECTOR => Some(
                crate::nvidia_esa::NvidiaEsa::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::oks_keyboard::DETECTOR => Some(
                crate::oks_keyboard::OksKeyboard::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::patriot_viper::DETECTOR => Some(
                crate::patriot_viper::PatriotViper::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::poseidon_z::DETECTOR => Some(
                crate::poseidon_z::PoseidonZ::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::logitech_lightspeed_receiver::DETECTOR => {
                match crate::logitech_lightspeed_receiver::open_device(api, info, binding.7) {
                    Ok(Some(device)) => Some(Ok(device)),
                    Ok(None) => None,
                    Err(err) => Some(Err(err)),
                }
            }
            crate::luxafor::DETECTOR => Some(
                crate::luxafor::Luxafor::open(api, info).map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::madcatz_cyborg::DETECTOR => Some(
                crate::madcatz_cyborg::MadCatzCyborg::open(api, info)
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
            crate::edifier_halo::DETECTOR => Some(
                crate::edifier_halo::EdifierHalo::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::evga_x12::DETECTOR => Some(
                crate::evga_x12::EvgaX12::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::evga_x20::WIRED_DETECTOR | crate::evga_x20::WIRELESS_DETECTOR => Some(
                crate::evga_x20::EvgaX20::open(api, info, binding.6)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::ek_loop::DETECTOR => Some(
                crate::ek_loop::EkLoop::open(api, info).map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::elgato_stream_deck::DETECTOR => Some(
                crate::elgato_stream_deck::ElgatoStreamDeck::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::ducky_one_series::DETECTOR => Some(
                crate::ducky_one_series::DuckyOneSeries::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::dream_cheeky::DETECTOR => Some(
                crate::dream_cheeky::DreamCheeky::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::dark_project::DETECTOR => Some(
                crate::dark_project::DarkProject::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cryorig_h7::DETECTOR => Some(
                crate::cryorig_h7::CryorigH7::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::creative_xg6::DETECTOR => Some(
                crate::creative_xg6::CreativeXg6::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cougar_revenger::DETECTOR => Some(
                crate::cougar_revenger::CougarRevenger::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::cougar_700k::DETECTOR => Some(
                crate::cougar_700k::Cougar700k::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::corsair_k55_pro_xt::DETECTOR => Some(
                crate::corsair_k55_pro_xt::CorsairK55ProXt::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::clevo_lightbar::DETECTOR => Some(
                crate::clevo_lightbar::ClevoLightbar::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::clevo_829x::DETECTOR => Some(
                crate::clevo_829x::Clevo829x::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::clevo_8291::DETECTOR => Some(
                crate::clevo_8291::Clevo8291::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::bloody_b820r::DETECTOR => Some(
                crate::bloody_b820r::BloodyB820R::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::asus_omni::DETECTOR => Some(
                crate::asus_omni::AsusOmni::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::anne_pro_2::DETECTOR => Some(
                crate::anne_pro_2::AnnePro2::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::aorus_atc800::DETECTOR => Some(
                crate::aorus_atc800::AorusAtc800::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::aorus_c300::DETECTOR => Some(
                crate::aorus_c300::AorusC300::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::aorus_mouse::DETECTOR => Some(
                crate::aorus_mouse::AorusMouse::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::alienware_aw3225qf::DETECTOR => Some(
                crate::alienware_aw3225qf::AlienwareAw3225qf::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::alienware_g_series::DETECTOR => Some(
                crate::alienware_g_series::AlienwareGSeries::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::alienware_aw510k::DETECTOR => Some(
                crate::alienware_aw510k::AlienwareAw510k::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::alienware_aw410k::DETECTOR => Some(
                crate::alienware_aw410k::AlienwareAw410k::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::alienware_aw3423dwf::DETECTOR => Some(
                crate::alienware_aw3423dwf::AlienwareAw3423dwf::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::alienware_aw3226q::DETECTOR => Some(
                crate::alienware_aw3226q::AlienwareAw3226q::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::acer_hid::DETECTOR => Some(
                crate::acer_hid::AcerHid::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::aoc_mousemat::DETECTOR => Some(
                crate::aoc_mousemat::AocMousemat::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::aoc_mouse::DETECTOR => Some(
                crate::aoc_mouse::AocMouse::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::aoc_keyboard::DETECTOR => Some(
                crate::aoc_keyboard::AocKeyboard::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::amd_wraith_prism::DETECTOR => Some(
                crate::amd_wraith_prism::AmdWraithPrism::open(api, info)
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
            crate::motospeed_v70::DETECTOR => Some(
                crate::motospeed_v70::MotospeedV70::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::msi_3zone::DETECTOR => Some(
                crate::msi_3zone::Msi3Zone::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::msi_clutch_gm11::DETECTOR => Some(
                crate::msi_clutch_gm11::MsiClutchGm11::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::msi_keyboard_1565::DETECTOR => Some(
                crate::msi_keyboard_1565::MsiKeyboard1565::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::msi_laptop::DETECTOR => Some(
                crate::msi_laptop::MsiLaptop::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::msi_monitor::DETECTOR => Some(
                crate::msi_monitor::MsiMonitor::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::msi_optix::DETECTOR => Some(
                crate::msi_optix::MsiOptix::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::msi_vigor_gk30::DETECTOR => Some(
                crate::msi_vigor_gk30::MsiVigorGk30::open(api, info)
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
            crate::realtek_argb::DETECTOR => Some(
                crate::realtek_argb::RealtekArgb::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::robobloq::DETECTOR => Some(
                crate::robobloq::Robobloq::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::realtek_bridge::DETECTOR => {
                match crate::realtek_bridge::RealtekBridge::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            crate::viewsonic_qg::DETECTOR => Some(
                crate::viewsonic_qg::ViewSonicQg::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::viewsonic_qc::DETECTOR => Some(
                crate::viewsonic_qc::ViewSonicQc::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::winbond_keyboard::DETECTOR => Some(
                crate::winbond_keyboard::WinbondKeyboard::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::witmod_keyboard::DETECTOR => Some(
                crate::witmod_keyboard::WitmodKeyboard::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::xpg_summoner::DETECTOR => Some(
                crate::xpg_summoner::XpgSummoner::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::zet_blade_optical::DETECTOR => Some(
                crate::zet_blade_optical::ZetBladeOptical::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::valkyrie_keyboard::DETECTOR => Some(
                crate::valkyrie_keyboard::ValkyrieKeyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::zalman_zsync::DETECTOR => Some(
                crate::zalman_zsync::ZalmanZSync::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::skydimo_hid::DETECTOR => Some(
                crate::skydimo_hid::SkydimoHid::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::skyloong_gk104::DETECTOR => Some(
                crate::skyloong_gk104::SkyloongGk104::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::tecknet::DETECTOR => Some(
                crate::tecknet::Tecknet::open(api, info).map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::thingm_blink::DETECTOR => Some(
                crate::thingm_blink::ThingMBlink::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::trust_gxt114::DETECTOR => Some(
                crate::trust_gxt114::TrustGxt114::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::trust_gxt180::DETECTOR => Some(
                crate::trust_gxt180::TrustGxt180::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::turtle_beach_kp7::DETECTOR => Some(
                crate::turtle_beach_kp7::TurtleBeachKp7::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::srgbmods::DETECTOR => {
                match crate::srgbmods::Srgbmods::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            crate::royuan_akko::DETECTOR => {
                match crate::royuan_akko::RoyuanAkko::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            crate::royuan_legacy::DETECTOR | crate::royuan_legacy::K86 => {
                // 3151:4015 is shared. The K86 catalog row wins the binding,
                // so an Akko product name is opened as the 5075B Plus.
                if info.product_id() == 0x4015
                    && info
                        .product_string()
                        .is_some_and(|product| product.contains("Akko"))
                {
                    match crate::royuan_5075b::Royuan5075B::open(
                        api,
                        info,
                        "Akko 5075B Plus (USB Cable)",
                    ) {
                        Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                        Ok(None) => None,
                        Err(e) => Some(Err(e)),
                    }
                } else {
                    match crate::royuan_legacy::RoyuanLegacy::open(api, info, binding.7) {
                        Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                        Ok(None) => None,
                        Err(e) => Some(Err(e)),
                    }
                }
            }
            crate::royuan_gk68he::DETECTOR => Some(
                crate::royuan_gk68he::RoyuanGk68He::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::royuan_5075b::DETECTOR => {
                match crate::royuan_5075b::Royuan5075B::open(api, info, binding.7) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => None,
                    Err(e) => Some(Err(e)),
                }
            }
            crate::ionico::DETECTOR => Some(
                crate::ionico::Ionico::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::gamesir::DETECTOR => Some(
                crate::gamesir::GameSir::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::gigabyte_castor3::DETECTOR => Some(
                crate::gigabyte_castor3::GigabyteCastor3::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::gmow_cable::DETECTOR | crate::gmow_cable::DETECTOR_DONGLE => Some(
                crate::gmow_cable::GmowCable::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::fractal_scape::DETECTOR => Some(
                crate::fractal_scape::FractalScape::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::genesis_xenon_200::DETECTOR => Some(
                crate::genesis_xenon_200::GenesisXenon200::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::zet_fury_pro::DETECTOR => {
                // Interface 1 binds to the Fury. A Xenon on that interface
                // returns the longer profile, so the Fury open stays closed
                // and the Xenon driver takes the mouse.
                match crate::zet_fury_pro::ZetFuryPro::open(api, info) {
                    Ok(Some(d)) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                    Ok(None) => match crate::genesis_xenon_200::GenesisXenon200::open(api, info) {
                        Ok(d) => Some(Ok(Box::new(d) as Box<dyn RgbDevice>)),
                        Err(e) => Some(Err(e)),
                    },
                    Err(e) => Some(Err(e)),
                }
            }
            crate::evga_keyboard::DETECTOR => Some(
                crate::evga_keyboard::EvgaKeyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::ducky_keyboard::DETECTOR => Some(
                crate::ducky_keyboard::DuckyKeyboard::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::corsair_void::DETECTOR => Some(
                crate::corsair_void::CorsairVoid::open(api, info, binding.7)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::sayo_device::DETECTOR => Some(
                crate::sayo_device::SayoDevice::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::sinowealth_10c::DETECTOR => Some(
                crate::sinowealth_10c::Sinowealth10c::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
            crate::sinowealth_genesis::DETECTOR => Some(
                crate::sinowealth_genesis::SinowealthGenesis::open(api, info)
                    .map(|d| Box::new(d) as Box<dyn RgbDevice>),
            ),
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
                opened.insert(open_key);
                if !claimed.contains(&pair) {
                    claimed.push(pair);
                }
                devices.push(device);
            }
            Some(Err(e)) => eprintln!("{} ({pair}): {e}", binding.7),
            None => {}
        }
    }
}
