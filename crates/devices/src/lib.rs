pub mod areson;
pub mod asus_aura_monitor;
pub mod asus_gap;
pub mod asus_keyboard;
pub mod asus_monitor;
pub mod asus_mouse;
pub mod bloody_mouse;
mod boards;
pub mod bragi;
pub mod cherry;
pub mod cooler_master_argb_gen2;
pub mod cooler_master_gd160;
pub mod cooler_master_gpu;
pub mod cooler_master_mm711;
pub mod cooler_master_mm712;
pub mod cooler_master_monitor;
pub mod cooler_master_mouse;
pub mod cooler_master_mp750;
pub mod cooler_master_rgb;
pub mod cooler_master_small_argb;
pub mod cooler_master_v1;
pub mod cooler_master_v2;
pub mod cooler_master_v3;
pub mod corsair_hydro;
pub mod corsair_icue_link;
pub mod corsair_peripheral;
pub mod corsair_v2;
pub mod das_keyboard;
#[cfg(windows)]
mod dimms;
pub mod drgb;
pub mod drunkdeer_a75;
pub mod ene_ram;
pub mod evision;
pub mod evision_v2;
pub mod fnatic_streak;
mod frame_sender;
pub mod gai_zhong_gai;
pub mod generated_ids;
pub mod gigabyte_aorus_laptop;
pub mod gigabyte_ite;
pub mod gpu;
pub mod hubs;
pub mod hyperx;
pub mod hyperx_planar;
pub mod instant_mouse;
pub mod lenovo_4zone;
pub mod lenovo_legion;
pub mod lenovo_legion_gen7;
pub mod lighting;
pub mod logitech;
pub mod logitech_lightspeed;
pub mod mchose;
pub mod msi_gpu;
pub mod msi_laptop;
pub mod network;
pub mod nollie;
pub mod peripherals;
pub mod plugin_loader;
pub mod ported;
pub mod qmk_via;
pub mod razer_argb;
pub mod razer_hanbo;
pub mod razer_kraken;
pub mod razer_kraken_v3;
pub mod razer_kraken_v4;
pub mod realtek_bridge;
pub mod redragon;
pub mod registry;
pub mod roccat_vulcan;
pub mod royuan_legacy;
pub mod sinowealth_mouse;
pub mod thermaltake;
pub mod virtual_rig;
pub const FILTERED: &[(u16, u16, &str)] = &[
    (0x1532, 0x00b7, "DeathAdder V3 Pro without RGB"),
    (0x1532, 0x00bf, "DeathAdder V4 Pro without RGB"),
    (0x0416, 0x5302, "Thermalright LCD"),
];
pub fn filtered_reason(v: u16, p: u16) -> Option<&'static str> {
    FILTERED
        .iter()
        .find(|&&(a, b, _)| (a, b) == (v, p))
        .map(|x| x.2)
}
#[test]
fn excludes_non_lighting_interfaces() {
    for (v, p) in [(0x1532, 0xb7), (0x1532, 0xbf), (0x416, 0x5302)] {
        assert!(filtered_reason(v, p).is_some())
    }
    assert_eq!(filtered_reason(0x416, 0x8001), None);
}
