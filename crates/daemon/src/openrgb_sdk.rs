//! Localhost OpenRGB SDK TCP Server (`ORGB` binary protocol v0-v6 on port 6742).
//!
//! Disabled by default; enabled via `config.openrgb_sdk_server = true`, Settings, or
//! `halo-iro-cli --server on`. Only binds `127.0.0.1` so remote hosts cannot access hardware.

use crate::commands::{self, Rig};
use halo_core_types::{Color, EffectSpec};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub const OPENRGB_SDK_PORT: u16 = 6742;
pub const OPENRGB_PROTOCOL_MAX: u32 = 6;

const PKT_CONTROLLER_COUNT: u32 = 0;
const PKT_CONTROLLER_DATA: u32 = 1;
const PKT_PROTOCOL_VERSION: u32 = 40;
const PKT_SERVER_FLAGS: u32 = 41;
const PKT_SET_CLIENT_NAME: u32 = 50;
const PKT_RESCAN_DEVICES: u32 = 100;
const PKT_PROFILE_LIST: u32 = 150;
const PKT_PROFILE_LOAD: u32 = 152;
const PKT_UPDATE_LEDS: u32 = 1050;
const PKT_UPDATE_ZONE_LEDS: u32 = 1051;
const PKT_UPDATE_SINGLE_LED: u32 = 1052;
const PKT_SET_CUSTOM_MODE: u32 = 1100;
const PKT_UPDATE_MODE: u32 = 1101;
const PKT_SAVE_MODE: u32 = 1102;

#[derive(Clone)]
struct ControllerView {
    device_id: String,
    name: String,
    vendor: String,
    device_type: u32,
    bus_label: String,
    zones: Vec<ZoneView>,
}

#[derive(Clone)]
struct ZoneView {
    channel_index: usize,
    name: String,
    led_count: usize,
    leds_max: usize,
    colors: Vec<Color>,
}

fn device_type_from_category(cat: halo_core_types::DeviceCategory) -> u32 {
    use halo_core_types::DeviceCategory::*;
    match cat {
        Motherboard => 0,
        Ram => 1,
        Gpu => 2,
        AioCooler | CaseFans => 3,
        LedStrip => 4,
        Keyboard => 5,
        Mouse => 6,
        DeskMat => 7,
        Headset => 8,
        Other => 13,
    }
}

fn snapshot_controllers(rig: &Rig) -> Vec<ControllerView> {
    let Ok(slot) = rig.lock() else {
        return Vec::new();
    };
    let Ok(l) = slot.as_ref() else {
        return Vec::new();
    };
    let (_, _, preview) = l.preview();
    let mut grouped: BTreeMap<String, ControllerView> = BTreeMap::new();
    for ch in &l.channels {
        if ch.mapping.hidden || !ch.mapping.enabled {
            continue;
        }
        let key = &ch.channel_id;
        let colors = preview
            .get(key)
            .cloned()
            .unwrap_or_else(|| vec![l.config.primary_color; ch.mapping.led_count.max(1)]);
        let zone = ZoneView {
            channel_index: ch.mapping.channel_index,
            name: ch.hardware_label.clone(),
            led_count: ch.mapping.led_count,
            leds_max: ch.max_led_count,
            colors,
        };
        let dev_id = ch.mapping.device_id.clone();
        grouped
            .entry(dev_id.clone())
            .and_modify(|ctrl| ctrl.zones.push(zone.clone()))
            .or_insert_with(|| ControllerView {
                device_id: dev_id,
                name: ch
                    .mapping
                    .nickname
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        (!ch.mapping.auto_nickname.is_empty())
                            .then(|| ch.mapping.auto_nickname.clone())
                    })
                    .unwrap_or_else(|| ch.hardware_label.clone()),
                vendor: ch.bus.clone(),
                device_type: device_type_from_category(ch.mapping.category),
                bus_label: format!("halo-iro: {}", ch.mapping.device_id),
                zones: vec![zone],
            });
    }
    grouped.into_values().collect()
}

fn push_str(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = (bytes.len() + 1) as u16;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
    out.push(0);
}

fn push_mode(out: &mut Vec<u8>, name: &str, value: i32, flags: u32, proto: u32) {
    push_str(out, name);
    if proto < 6 {
        out.extend_from_slice(&value.to_le_bytes());
    }
    let clean_flags = if proto < 6 { flags & !(1 << 9) } else { flags };
    out.extend_from_slice(&clean_flags.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // speed_min
    out.extend_from_slice(&30u32.to_le_bytes()); // speed_max
    if proto >= 3 {
        out.extend_from_slice(&0u32.to_le_bytes()); // brightness_min
        out.extend_from_slice(&100u32.to_le_bytes()); // brightness_max
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // colors_min
    out.extend_from_slice(&1u32.to_le_bytes()); // colors_max
    out.extend_from_slice(&10u32.to_le_bytes()); // speed
    if proto >= 3 {
        out.extend_from_slice(&100u32.to_le_bytes()); // brightness
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // direction
    out.extend_from_slice(&1u32.to_le_bytes()); // color_mode = PER_LED
    out.extend_from_slice(&0u16.to_le_bytes()); // num_colors
}

fn encode_controller_data(ctrl: &ControllerView, proto: u32) -> Vec<u8> {
    let mut body = Vec::with_capacity(512);
    body.extend_from_slice(&ctrl.device_type.to_le_bytes());
    push_str(&mut body, &ctrl.name);
    if proto >= 1 {
        push_str(&mut body, &ctrl.vendor);
    }
    push_str(&mut body, "halo-iro RGB Controller");
    push_str(&mut body, env!("CARGO_PKG_VERSION"));
    push_str(&mut body, &ctrl.device_id);
    push_str(&mut body, &ctrl.bus_label);

    let mode_names = [
        ("Direct", 0),
        ("halo-iro", 1),
        ("Static", 2),
        ("Breathing", 3),
        ("Rainbow Wave", 4),
        ("Spectrum Wave", 5),
        ("Starlight", 6),
        ("Color Shift", 7),
    ];
    body.extend_from_slice(&(mode_names.len() as u16).to_le_bytes());
    body.extend_from_slice(&0i32.to_le_bytes()); // active_mode = Direct
    for (name, val) in mode_names {
        push_mode(&mut body, name, val, 0x0f, proto);
    }

    body.extend_from_slice(&(ctrl.zones.len() as u16).to_le_bytes());
    for z in &ctrl.zones {
        push_str(&mut body, &z.name);
        let zone_type: u32 = if z.led_count <= 1 { 0 } else { 1 };
        body.extend_from_slice(&zone_type.to_le_bytes());
        body.extend_from_slice(&1u32.to_le_bytes()); // leds_min
        body.extend_from_slice(&(z.leds_max as u32).to_le_bytes());
        body.extend_from_slice(&(z.led_count as u32).to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes()); // matrix_map_size = 0
        if proto >= 4 {
            body.extend_from_slice(&0u16.to_le_bytes()); // num_segments
        }
        if proto >= 5 {
            body.extend_from_slice(&0u32.to_le_bytes()); // zone flags
        }
        if proto >= 6 {
            body.extend_from_slice(&(-1i32).to_le_bytes()); // active_mode
            body.extend_from_slice(&0u16.to_le_bytes()); // num_modes
            push_str(&mut body, &z.name); // display_name
        }
    }

    let total_leds: usize = ctrl.zones.iter().map(|z| z.led_count).sum();
    body.extend_from_slice(&(total_leds as u16).to_le_bytes());
    for (z_idx, z) in ctrl.zones.iter().enumerate() {
        for l_idx in 0..z.led_count {
            push_str(&mut body, &format!("{} LED {}", z.name, l_idx + 1));
            if proto < 6 {
                let val = ((z_idx as u32) << 16) | (l_idx as u32);
                body.extend_from_slice(&val.to_le_bytes());
            }
        }
    }

    body.extend_from_slice(&(total_leds as u16).to_le_bytes());
    for z in &ctrl.zones {
        for i in 0..z.led_count {
            let c = z.colors.get(i).copied().unwrap_or(Color::BLACK);
            body.extend_from_slice(&[c.r, c.g, c.b, 0]);
        }
    }

    if proto >= 5 {
        body.extend_from_slice(&0u16.to_le_bytes()); // num_led_display_names
        body.extend_from_slice(&0u32.to_le_bytes()); // controller flags
    }
    if proto >= 6 {
        push_str(&mut body, &ctrl.name); // display_name
        let cfg_str = "{}";
        body.extend_from_slice(&((cfg_str.len() + 1) as u32).to_le_bytes());
        body.extend_from_slice(cfg_str.as_bytes());
        body.push(0);
    }

    let mut framed = Vec::with_capacity(4 + body.len());
    let total_size = (4 + body.len()) as u32;
    framed.extend_from_slice(&total_size.to_le_bytes());
    framed.extend_from_slice(&body);
    framed
}

fn apply_zone_colors(rig: &Rig, ctrl: &ControllerView, zone_idx: usize, colors: Vec<Color>) {
    let Some(z) = ctrl.zones.get(zone_idx) else {
        return;
    };
    let key = halo_core_types::HaloConfig::mapping_key(&ctrl.device_id, z.channel_index);
    let mut fixed = colors;
    fixed.resize(z.led_count, Color::BLACK);
    let Ok(cfg) = commands::change_config(|c| {
        if c.mappings.get(&key).is_some_and(|m| m.locked) {
            return Ok(());
        }
        let entry = c.device_overrides.entry(key).or_default();
        entry.effect_override = Some(EffectSpec::CustomLeds {
            per_led_colors: fixed,
            animation: Default::default(),
            motion: Default::default(),
            speed: 1.0,
            sensitivity: 1.0,
        });
        Ok(())
    }) else {
        return;
    };
    let _ = commands::with_rig(rig, |r| {
        r.apply(cfg);
        Ok(())
    });
}

fn parse_colors(buf: &[u8]) -> Option<Vec<Color>> {
    if buf.len() < 2 {
        return None;
    }
    let count = u16::from_le_bytes([buf[0], buf[1]]) as usize;
    let data = buf.get(2..)?;
    if data.len() < count * 4 {
        return None;
    }
    Some(
        data.as_chunks::<4>()
            .0
            .iter()
            .take(count)
            .map(|c| Color::new(c[0], c[1], c[2]))
            .collect(),
    )
}

async fn send_packet(
    stream: &mut TcpStream,
    dev_idx: u32,
    pkt_id: u32,
    payload: &[u8],
) -> Result<(), std::io::Error> {
    let mut hdr = [0u8; 16];
    hdr[0..4].copy_from_slice(b"ORGB");
    hdr[4..8].copy_from_slice(&dev_idx.to_le_bytes());
    hdr[8..12].copy_from_slice(&pkt_id.to_le_bytes());
    hdr[12..16].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    stream.write_all(&hdr).await?;
    if !payload.is_empty() {
        stream.write_all(payload).await?;
    }
    Ok(())
}

async fn handle_client(mut stream: TcpStream, rig: Arc<Rig>) {
    let mut client_proto: u32 = 0;
    loop {
        let mut hdr = [0u8; 16];
        if stream.read_exact(&mut hdr).await.is_err() {
            break;
        }
        if &hdr[0..4] != b"ORGB" {
            break;
        }
        let dev_idx = u32::from_le_bytes(hdr[4..8].try_into().unwrap());
        let pkt_id = u32::from_le_bytes(hdr[8..12].try_into().unwrap());
        let pkt_size = u32::from_le_bytes(hdr[12..16].try_into().unwrap());
        if pkt_size > 1024 * 1024 {
            break;
        }
        let mut payload = vec![0u8; pkt_size as usize];
        if !payload.is_empty() && stream.read_exact(&mut payload).await.is_err() {
            break;
        }

        match pkt_id {
            PKT_PROTOCOL_VERSION => {
                if payload.len() >= 4 {
                    let req = u32::from_le_bytes(payload[..4].try_into().unwrap());
                    client_proto = req.min(OPENRGB_PROTOCOL_MAX);
                }
                let _ = send_packet(
                    &mut stream,
                    0,
                    PKT_PROTOCOL_VERSION,
                    &OPENRGB_PROTOCOL_MAX.to_le_bytes(),
                )
                .await;
            }
            PKT_SERVER_FLAGS => {
                if client_proto >= 6 {
                    let flags = 1u32; // OPENRGB_SERVER_FLAG_LOCAL_CLIENT
                    let _ =
                        send_packet(&mut stream, 0, PKT_SERVER_FLAGS, &flags.to_le_bytes()).await;
                }
            }
            PKT_SET_CLIENT_NAME => {}
            PKT_CONTROLLER_COUNT => {
                let count = snapshot_controllers(&rig).len() as u32;
                let _ =
                    send_packet(&mut stream, 0, PKT_CONTROLLER_COUNT, &count.to_le_bytes()).await;
            }
            PKT_CONTROLLER_DATA => {
                let req_proto = if client_proto < 6 && payload.len() >= 4 {
                    u32::from_le_bytes(payload[..4].try_into().unwrap()).min(OPENRGB_PROTOCOL_MAX)
                } else {
                    client_proto
                };
                let ctrls = snapshot_controllers(&rig);
                if let Some(ctrl) = ctrls.get(dev_idx as usize) {
                    let data = encode_controller_data(ctrl, req_proto);
                    let _ = send_packet(&mut stream, dev_idx, PKT_CONTROLLER_DATA, &data).await;
                }
            }
            PKT_RESCAN_DEVICES => {
                if let Ok(cfg) = commands::load_config() {
                    let _ = commands::rediscover(&rig, cfg);
                }
            }
            PKT_PROFILE_LIST => {
                if let Ok(cfg) = commands::load_config() {
                    let mut buf = Vec::new();
                    let count = cfg.profiles.len() as u16;
                    buf.extend_from_slice(&0u32.to_le_bytes()); // size placeholder
                    buf.extend_from_slice(&count.to_le_bytes());
                    for p in &cfg.profiles {
                        push_str(&mut buf, &p.name);
                    }
                    let size = buf.len() as u32;
                    buf[0..4].copy_from_slice(&size.to_le_bytes());
                    let _ = send_packet(&mut stream, 0, PKT_PROFILE_LIST, &buf).await;
                }
            }
            PKT_PROFILE_LOAD => {
                let name = String::from_utf8_lossy(&payload)
                    .trim_end_matches('\0')
                    .to_string();
                let _ = commands::apply_profile(&rig, name);
            }
            PKT_UPDATE_LEDS => {
                if payload.len() >= 6 {
                    if let Some(colors) = parse_colors(&payload[4..]) {
                        let ctrls = snapshot_controllers(&rig);
                        if let Some(ctrl) = ctrls.get(dev_idx as usize) {
                            let mut offset = 0usize;
                            for (z_idx, z) in ctrl.zones.iter().enumerate() {
                                let end = (offset + z.led_count).min(colors.len());
                                if end > offset {
                                    apply_zone_colors(
                                        &rig,
                                        ctrl,
                                        z_idx,
                                        colors[offset..end].to_vec(),
                                    );
                                }
                                offset += z.led_count;
                            }
                        }
                    }
                }
            }
            PKT_UPDATE_ZONE_LEDS => {
                if payload.len() >= 10 {
                    let zone_idx = u32::from_le_bytes(payload[4..8].try_into().unwrap()) as usize;
                    if let Some(colors) = parse_colors(&payload[8..]) {
                        let ctrls = snapshot_controllers(&rig);
                        if let Some(ctrl) = ctrls.get(dev_idx as usize) {
                            apply_zone_colors(&rig, ctrl, zone_idx, colors);
                        }
                    }
                }
            }
            PKT_UPDATE_SINGLE_LED => {
                if payload.len() >= 8 {
                    let led_idx = i32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
                    let color = Color::new(payload[4], payload[5], payload[6]);
                    let ctrls = snapshot_controllers(&rig);
                    if let Some(ctrl) = ctrls.get(dev_idx as usize) {
                        let mut rem = led_idx;
                        for (z_idx, z) in ctrl.zones.iter().enumerate() {
                            if rem < z.led_count {
                                let mut next = z.colors.clone();
                                if next.len() < z.led_count {
                                    next.resize(z.led_count, Color::BLACK);
                                }
                                next[rem] = color;
                                apply_zone_colors(&rig, ctrl, z_idx, next);
                                break;
                            }
                            rem -= z.led_count;
                        }
                    }
                }
            }
            PKT_SET_CUSTOM_MODE | PKT_UPDATE_MODE | PKT_SAVE_MODE => {
                let ctrls = snapshot_controllers(&rig);
                if let Some(ctrl) = ctrls.get(dev_idx as usize) {
                    if pkt_id == PKT_SET_CUSTOM_MODE {
                        for z in &ctrl.zones {
                            let key = halo_core_types::HaloConfig::mapping_key(
                                &ctrl.device_id,
                                z.channel_index,
                            );
                            let _ = commands::change_config(|c| {
                                if c.mappings.get(&key).is_some_and(|m| m.locked) {
                                    return Ok(());
                                }
                                if let Some(ov) = c.device_overrides.get_mut(&key) {
                                    ov.effect_override = None;
                                }
                                Ok(())
                            });
                        }
                    } else if payload.len() >= 8 {
                        let mode_idx = u32::from_le_bytes(payload[4..8].try_into().unwrap());
                        let eff = match mode_idx {
                            1 => EffectSpec::default(),
                            2 => EffectSpec::SolidColor,
                            3 => EffectSpec::BreathingHalo {
                                dual_color: true,
                                primary: Color::new(248, 178, 218),
                                secondary: Color::new(162, 214, 250),
                                speed: 0.6,
                                brightness: 0.95,
                            },
                            4 => EffectSpec::RainbowCycle {
                                speed: 1.0,
                                palette: None,
                            },
                            5 => EffectSpec::SpectrumWave {
                                density: 1.0,
                                reverse: false,
                                speed: 1.0,
                                angle_deg: 0.0,
                                saturation: 1.0,
                                brightness: 0.95,
                                palette: None,
                            },
                            6 => EffectSpec::Starlight {
                                speed: 0.7,
                                density: 1.0,
                                brightness: 0.95,
                                palette: None,
                            },
                            7 => EffectSpec::ColorShift {
                                speed: 0.6,
                                brightness: 0.95,
                                palette: None,
                            },
                            _ => EffectSpec::CustomLeds {
                                per_led_colors: vec![Color::WHITE],
                                animation: Default::default(),
                                motion: Default::default(),
                                speed: 1.0,
                                sensitivity: 1.0,
                            },
                        };
                        let _ = commands::change_config(|c| {
                            c.active_effect = eff.clone();
                            Ok(())
                        })
                        .and_then(|cfg| {
                            commands::with_rig(&rig, |r| {
                                r.apply(cfg);
                                Ok(())
                            })
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn spawn(rig: Arc<Rig>, enabled: Arc<AtomicBool>, stopping: Arc<AtomicBool>) {
    tokio::spawn(async move {
        let mut listener: Option<TcpListener> = None;
        loop {
            if stopping.load(Ordering::Relaxed) {
                break;
            }
            if enabled.load(Ordering::Relaxed) {
                if listener.is_none() {
                    match TcpListener::bind(("127.0.0.1", OPENRGB_SDK_PORT)).await {
                        Ok(l) => listener = Some(l),
                        Err(e) => {
                            eprintln!("openrgb-sdk bind failed: {e}");
                            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                            continue;
                        }
                    }
                }
                if let Some(ref l) = listener {
                    tokio::select! {
                        res = l.accept() => {
                            if let Ok((stream, _)) = res {
                                let rig_clone = rig.clone();
                                tokio::spawn(handle_client(stream, rig_clone));
                            }
                        }
                        _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
                    }
                }
            } else {
                listener = None;
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
        }
    });
}

#[cfg(test)]
pub(crate) fn sdk_fixture() -> Vec<u8> {
    encode_controller_data(
        &ControllerView {
            device_id: "sample".into(),
            name: "Sample keyboard".into(),
            vendor: "Example".into(),
            device_type: 5,
            bus_label: "USB".into(),
            zones: vec![ZoneView {
                channel_index: 0,
                name: "Keys".into(),
                led_count: 12,
                leds_max: 12,
                colors: vec![Color::BLACK; 12],
            }],
        },
        1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_openrgb_controller_packet_for_v0_and_v6() {
        let ctrl = ControllerView {
            device_id: "msi-gpu-0".into(),
            name: "MSI GeForce RTX 5070 Gaming Trio".into(),
            vendor: "MSI".into(),
            device_type: 2,
            bus_label: "NVAPI I2C".into(),
            zones: vec![ZoneView {
                channel_index: 0,
                name: "Shroud & Side Bar".into(),
                led_count: 1,
                leds_max: 1,
                colors: vec![Color::new(248, 178, 218)],
            }],
        };
        let v0 = encode_controller_data(&ctrl, 0);
        let v6 = encode_controller_data(&ctrl, 6);
        assert!(v6.len() > v0.len());
        assert_eq!(
            u32::from_le_bytes(v6[0..4].try_into().unwrap()) as usize,
            v6.len()
        );
    }
}
