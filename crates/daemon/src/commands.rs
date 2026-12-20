use halo_bus_hid::{enumerate_hid_devices, DiscoveredHidInterface};
use halo_bus_pawnio::{probe_status, PawnIoStatus};
use halo_conflict_guard::{scan_running_conflicts, DetectedConflict};
use halo_core_types::{
    ChannelMapping, Color, ColorCalibration, ConfigStore, EffectSpec, HaloConfig, SceneProfile,
};
use halo_devices::lighting::{Channel, Lighting};
use std::io;
use std::sync::Mutex;

pub fn rediscover(state: &Rig, c: HaloConfig) -> Result<(), String> {
    let _guard = crate::engine::RESCAN.lock().map_err(|e| e.to_string())?;
    if crate::engine::STOPPING.load(std::sync::atomic::Ordering::Acquire) {
        return Err("Shutting down".into());
    }
    let old = {
        let mut rig = state.lock().map_err(|e| e.to_string())?;
        std::mem::replace(&mut *rig, Err("Refreshing hardware".into()))
    };
    if let Ok(mut old) = old {
        old.retire();
    }
    crate::engine::stop();
    let mut next = crate::engine::discover(c);
    if let Ok(r) = next.as_mut() {
        r.enable();
    }
    let result = next.as_ref().map(|_| ()).map_err(Clone::clone);
    *state.lock().map_err(|e| e.to_string())? = next;
    result
}
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
fn arg<T: DeserializeOwned>(p: &Value, key: &str) -> Result<T, String> {
    serde_json::from_value(p.get(key).ok_or_else(|| format!("Missing {key}"))?.clone())
        .map_err(|e| e.to_string())
}
pub fn dispatch(r: &Rig, method: &str, p: &Value) -> Result<Value, String> {
    Ok(match method {
        "set_room" | "remove_ble_light" | "set_ble_hidden" => {
            let cfg = if method == "set_room" {
                let room: halo_core_types::room::Room = arg(p, "room")?;
                room.validate()?;
                change_config(|c| {
                    c.room = room;
                    Ok(())
                })?
            } else {
                let address: String = arg(p, "address")?;
                let hidden = if method == "set_ble_hidden" {
                    Some(arg::<bool>(p, "hidden")?)
                } else {
                    None
                };
                change_config(|c| {
                    let found = match hidden {
                        Some(value) => c.room.set_hidden(&address, value),
                        None => c.room.remove_light(&address),
                    };
                    if !found {
                        return Err(io::Error::other("Unknown Bluetooth light"));
                    }
                    Ok(())
                })?
            };
            with_rig(r, |s| {
                s.config.room = cfg.room.clone();
                Ok(())
            })?;
            json!(cfg)
        }
        "set_health_option" => {
            let name: String = arg(p, "name")?;
            let enabled: bool = arg(p, "enabled")?;
            let cfg = change_config(|c| {
                match name.as_str() {
                    "extended_engine" => c.extended_engine = enabled,
                    "auto_kill_conflicts" => c.auto_kill_conflicts = enabled,
                    "suppress_startup_conflict_prompt" => {
                        c.suppress_startup_conflict_prompt = enabled
                    }
                    _ => return Err(io::Error::other("Unknown setting")),
                }
                Ok(())
            })?;
            if name == "extended_engine" {
                rediscover(r, cfg.clone())?
            } else {
                with_rig(r, |s| {
                    s.config.auto_kill_conflicts = cfg.auto_kill_conflicts;
                    s.config.suppress_startup_conflict_prompt =
                        cfg.suppress_startup_conflict_prompt;
                    Ok(())
                })?
            }
            json!(cfg)
        }
        "set_gpu_mode" => {
            let key: String = arg(p, "key")?;
            let mode: Option<halo_core_types::HardwareMode> = arg(p, "mode")?;
            if !with_rig(r, |s| {
                Ok(s.channels
                    .iter()
                    .any(|x| x.channel_id == key && x.hardware_capable && !x.mapping.locked))
            })? {
                return Err("Hardware effects unavailable on this channel".into());
            }
            let cfg = change_config(|c| {
                if let Some(mode) = mode {
                    c.gpu_modes.insert(key, mode);
                } else {
                    c.gpu_modes.remove(&key);
                }
                Ok(())
            })?;
            with_rig(r, |s| {
                s.config.gpu_modes.clone_from(&cfg.gpu_modes);
                Ok(())
            })?;
            json!(cfg)
        }
        "dynamic_lighting" => json!(dynamic(&get_hid_devices().unwrap_or_default())),
        "force_close_conflicts" => {
            if std::env::var_os("HALO_IRO_FORCE_VIRTUAL_RIG").is_some() {
                return Err("Unavailable in demo mode".into());
            }
            let errors = halo_conflict_guard::force_close();
            rediscover(r, load_config()?)?;
            json!(errors)
        }
        "set_experimental_devices" => {
            let enabled: bool = arg(p, "enabled")?;
            let cfg = change_config(|cfg| {
                cfg.experimental_devices = enabled;
                Ok(())
            })?;
            rediscover(r, cfg.clone())?;
            json!(cfg)
        }
        "load_config" => json!(load_config()?),
        "factory_profiles" => json!(halo_core_types::default_profiles()),
        "ram_diagnostics" => with_rig(r, |s| Ok(json!(s.ram_diagnostics)))?,
        "gpu_diagnostics" => with_rig(r, |s| Ok(json!(s.gpu_diagnostics)))?,
        "set_auto_updates" | "set_beta_updates" => json!(with_rig(r, |s| {
            let enabled: bool = arg(p, "enabled")?;
            let cfg = change_config(|c| {
                if method == "set_auto_updates" {
                    c.auto_updates = enabled;
                } else {
                    c.beta_updates = enabled;
                }
                Ok(())
            })?;
            s.config.auto_updates = cfg.auto_updates;
            s.config.beta_updates = cfg.beta_updates;
            Ok(cfg)
        })?),
        "set_prompt_admin" | "set_keep_hardware_animating_on_quit" => json!(with_rig(r, |s| {
            let value: bool = arg(p, "enabled")?;
            let c = change_config(|c| {
                if method == "set_prompt_admin" {
                    c.prompt_admin_on_launch = value;
                } else {
                    c.keep_hardware_animating_on_quit = value;
                }
                Ok(())
            })?;
            s.apply(c.clone());
            Ok(c)
        })?),
        "lighting_error" => with_rig(r, |s| Ok(json!(s.error)))?,
        "get_channels" => json!(get_channels(r)?),
        "lights_on" => json!(with_rig(r, |s| Ok(s.lights_on()))?),
        "identify_channel" => {
            let key: String = arg(p, "channel_id")?;
            with_rig(r, |rig| {
                let ch = rig.channel(&key)?;
                rig.start(ch.mapping.device_id.clone(), ch.mapping.channel_index)
            })?;
            Value::Null
        }
        "set_device_locked" => {
            let key: String = arg(p, "channel_id")?;
            let locked: bool = arg(p, "locked")?;
            json!(with_rig(r, |rig| {
                let mut initial = rig.channel(&key)?.mapping.clone();
                initial.sync_mode = None;
                let c = change_config(|c| {
                    c.mappings.entry(key).or_insert(initial).locked = locked;
                    Ok(())
                })?;
                rig.apply(c.clone());
                Ok(c)
            })?)
        }
        "set_device_hidden" => {
            let key: String = arg(p, "channel_id")?;
            let hidden: bool = arg(p, "hidden")?;
            json!(with_rig(r, |rig| {
                let mut initial = rig.channel(&key)?.mapping.clone();
                initial.sync_mode = None;
                let c = change_config(|c| {
                    if hidden && c.mappings.get(&key).is_some_and(|m| m.locked) {
                        return Err(io::Error::other(
                            "Device is locked. Unlock it before hiding.",
                        ));
                    }
                    c.mappings.entry(key).or_insert(initial).hidden = hidden;
                    Ok(())
                })?;
                rig.stop();
                rig.apply(c.clone());
                Ok(c)
            })?)
        }
        "reset_device_defaults" => json!(with_rig(r, |rig| {
            let key: String = arg(p, "channel_id")?;
            rig.channel(&key)?;
            let c = change_config(|cfg| {
                if cfg.mappings.get(&key).is_some_and(|m| m.locked) {
                    return Err(io::Error::other(
                        "Device is locked. Unlock it before resetting defaults.",
                    ));
                }
                cfg.reset_device_defaults(&key);
                Ok(())
            })?;
            rig.stop();
            rig.apply(c.clone());
            Ok(c)
        })?),
        "reset_all_defaults" => {
            let rerun: bool = arg(p, "rerun_setup")?;
            let c = change_config(|cfg| {
                cfg.reset_all_defaults(rerun);
                Ok(())
            })?;
            // Drop any previously opted-in or yielded hardware outside the render lock.
            rediscover(r, c.clone())?;
            json!(c)
        }
        "reset_device_layout" => json!(with_rig(r, |rig| {
            let key: String = arg(p, "channel_id")?;
            let c = change_config(|c| rig.reset_channel(c, &key))?;
            rig.apply(c.clone());
            Ok(c)
        })?),
        "complete_onboarding" | "reset_layout" => json!(with_rig(r, |rig| {
            let c = change_config(|c| {
                if method == "reset_layout" {
                    rig.reset_layout(c);
                } else {
                    c.onboarding_completed = true;
                }
                Ok(())
            })?;
            rig.stop();
            rig.apply(c.clone());
            Ok(c)
        })?),
        "next_profile" => {
            let c = load_config()?;
            if c.profiles.is_empty() {
                return Ok(json!(c));
            }
            let i = c
                .profiles
                .iter()
                .position(|v| Some(&v.name) == c.active_profile.as_ref())
                .map_or(0, |i| (i + 1) % c.profiles.len());
            json!(apply_profile(r, c.profiles[i].name.clone())?)
        }
        "get_preview" => with_rig(r, |s| {
            let (t, scale, colors) = s.preview();
            Ok(
                json!({"t":t,"rate":s.config.speed,"scale":scale,"colors":colors,"bands":s.audio,"grid":s.preview_field()}),
            )
        })?,
        "get_static_colors" => with_rig(r, |s| Ok(json!(s.static_colors())))?,
        "get_conflicts" => json!(get_conflicts()),
        "get_hid_devices" => json!(get_hid_devices()?),
        "unavailable_lamps" => json!(unavailable_lamps(r)?),
        "export_report" => json!(export_report(r)?),
        "export_diagnostics" => json!(export_diagnostics(r)?),
        "discover_network_lights" => json!(halo_devices::network::discover_lan_targets()),
        "get_loaded_plugins" => with_rig(r, |s| {
            Ok(json!({
                "dir": halo_devices::plugin_loader::default_plugins_dir(),
                "plugins": s.loaded_plugins,
                "warnings": s.plugin_warnings,
            }))
        })?,
        "install_pawnio" => {
            install_pawnio()?;
            Value::Null
        }
        "open_lighting_settings" => {
            open_lighting_settings()?;
            Value::Null
        }
        "get_pawnio_status" => json!(get_pawnio_status(load_config()?.pawnio_opt_in)),
        "get_pawnio_modules" => json!(get_pawnio_modules()),
        "fetch_pawnio_modules" => {
            fetch_pawnio_modules()?;
            Value::Null
        }
        "set_pawnio_opt_in" => json!(set_pawnio_opt_in(r, arg(p, "enabled")?)?),
        "start_identify" => {
            start_identify(r, arg(p, "deviceId")?, arg(p, "channelIndex")?)?;
            Value::Null
        }
        "set_calibrate_led_count" => {
            set_calibrate_led_count(
                r,
                arg(p, "deviceId")?,
                arg(p, "channelIndex")?,
                arg(p, "count")?,
            )?;
            Value::Null
        }
        "start_calibration_test" => {
            let color: Color = arg(p, "color")?;
            with_rig(r, |rig| {
                rig.set_calibration_preview(Some(color));
                Ok(())
            })?;
            Value::Null
        }
        "stop_calibration_test" => {
            with_rig(r, |rig| {
                rig.set_calibration_preview(None);
                Ok(())
            })?;
            Value::Null
        }
        "set_device_calibration" => {
            let key: String = arg(p, "key")?;
            let cal: Option<ColorCalibration> = match p.get("calibration") {
                None | Some(Value::Null) => None,
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| e.to_string())?,
            };
            if !key.starts_with("ble::") {
                with_rig(r, |rig| {
                    rig.channel(&key)?;
                    Ok(())
                })?;
            }
            let c = change_config(|c| {
                match cal.map(ColorCalibration::clamped) {
                    Some(v) if !v.is_identity() => {
                        c.color_calibrations.insert(key, v);
                    }
                    _ => {
                        c.color_calibrations.remove(&key);
                    }
                }
                Ok(())
            })?;
            with_rig(r, |rig| {
                rig.apply(c.clone());
                Ok(())
            })?;
            json!(c)
        }
        "stop_identify" => {
            stop_identify(r)?;
            Value::Null
        }
        "update_channel_mapping" => json!(update_channel_mapping(r, arg(p, "mapping")?)?),
        "set_active_effect" => json!(set_active_effect(r, arg(p, "effect")?)?),
        "set_globals" => json!(set_globals(
            r,
            arg(p, "brightness")?,
            arg(p, "speed")?,
            arg(p, "primary")?,
            arg(p, "secondary")?,
        )?),
        "apply_quick_preset" => {
            let profile: SceneProfile = arg(p, "profile")?;
            let cfg = change_config(|c| {
                c.active_effect = profile.effect;
                c.primary_color = profile.primary_color;
                c.secondary_color = profile.secondary_color;
                c.brightness = profile.brightness;
                c.speed = profile.speed;
                c.active_profile = None;
                c.clamp_globals();
                Ok(())
            })?;
            with_rig(r, |s| {
                s.apply(cfg.clone());
                Ok(())
            })?;
            json!(cfg)
        }
        "save_profile" => json!(save_profile(r, arg(p, "profile")?)?),
        "save_and_apply_profile" => json!(save_and_apply_profile(r, arg(p, "profile")?)?),
        "apply_profile" => json!(apply_profile(r, arg(p, "name")?)?),
        "delete_profile" => json!(delete_profile(r, arg(p, "name")?)?),
        "save_config" => {
            let c = save_config(arg(p, "config")?, arg(p, "expected")?)?;
            rediscover(r, c.clone())?;
            json!(c)
        }
        "toggle" => json!(with_rig(r, |s| s.toggle())?),
        "next_effect" => {
            let c = load_config()?;
            let e = match c.active_effect {
                EffectSpec::HaloIro { .. } => EffectSpec::HaloIroV2 {
                    speed: 1.0,
                    brightness: 0.95,
                    density: 1.0,
                    angle_deg: 0.0,
                    palette: None,
                },
                EffectSpec::HaloIroV2 { .. } => EffectSpec::PastelDiffusion {
                    speed: 0.45,
                    brightness: 0.9,
                    palette: None,
                },
                EffectSpec::PastelDiffusion { .. } => EffectSpec::SpectrumWave {
                    speed: 1.0,
                    density: 1.0,
                    reverse: false,
                    angle_deg: 0.0,
                    saturation: 1.0,
                    brightness: 1.0,
                    palette: None,
                },
                EffectSpec::SpectrumWave { .. } => EffectSpec::RainbowCycle {
                    speed: 1.0,
                    palette: None,
                },
                EffectSpec::RainbowCycle { .. } => EffectSpec::Starlight {
                    speed: 0.7,
                    density: 1.0,
                    brightness: 0.95,
                    palette: None,
                },
                EffectSpec::Starlight { .. } => EffectSpec::ColorShift {
                    speed: 0.6,
                    brightness: 0.95,
                    palette: None,
                },
                EffectSpec::ColorShift { .. } => EffectSpec::SolidColor,
                _ => EffectSpec::default(),
            };
            json!(set_active_effect(r, e)?)
        }
        "conflict_policy" => {
            let id: String = arg(p, "id")?;
            let action: halo_conflict_guard::ConflictPolicy = arg(p, "policy")?;
            let pair: Option<String> = arg(p, "pair")?;
            if let Some(ref pair) = pair {
                let all = get_hid_devices()?;
                if !all
                    .iter()
                    .any(|d| format!("{:04x}:{:04x}", d.vendor_id, d.product_id) == *pair)
                {
                    return Err("Select a connected VID/PID".into());
                }
            }
            halo_conflict_guard::apply_policy_with(
                &id,
                action,
                pair.as_deref(),
                close_processes_gracefully,
            )?;
            let c = change_config(|c| {
                c.conflict_policies.insert(
                    id,
                    serde_json::to_value(action)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .to_string(),
                );
                if let Some(pair) = pair {
                    c.yielded_vid_pids.retain(|i| i != &pair);
                    if action == halo_conflict_guard::ConflictPolicy::YieldDevice {
                        c.yielded_vid_pids.push(pair);
                    }
                }
                Ok(())
            })?;
            rediscover(r, c.clone())?;
            json!(c)
        }
        "get_schedule" => {
            let c = load_config()?;
            json!({ "enabled": c.schedule_enabled, "rules": c.schedule })
        }
        "set_schedule" => {
            let enabled = p.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            let rules: Vec<halo_core_types::ScheduleRule> =
                serde_json::from_value(p.get("rules").cloned().unwrap_or(Value::Array(Vec::new())))
                    .map_err(|e| e.to_string())?;
            let c = change_config(|c| {
                c.schedule_enabled = enabled;
                c.schedule = rules;
                Ok(())
            })?;
            let _ = with_rig(r, |rig| {
                rig.apply(c.clone());
                Ok(Value::Null)
            });
            json!(c)
        }
        "set_idle_timeout" => {
            let minutes = p.get("minutes").and_then(Value::as_u64).map(|v| v as u32);
            let c = change_config(|c| {
                c.idle_timeout_minutes = minutes;
                Ok(())
            })?;
            let _ = with_rig(r, |rig| {
                rig.apply(c.clone());
                Ok(Value::Null)
            });
            json!(c)
        }
        "set_device_override" => {
            let key = p
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing key".to_string())?
                .to_string();
            let ov: Option<halo_core_types::DeviceOverride> = match p.get("override") {
                None | Some(Value::Null) => None,
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| e.to_string())?,
            };
            if let Some(EffectSpec::CustomLeds { per_led_colors, .. }) =
                ov.as_ref().and_then(|o| o.effect_override.as_ref())
            {
                let max = with_rig(r, |rig| Ok(rig.channel(&key)?.max_led_count))?;
                if per_led_colors.len() > max {
                    return Err("Too many colors for this output".into());
                }
            }
            let c = change_config(|c| {
                if c.mappings.get(&key).is_some_and(|m| m.locked) {
                    return Err(io::Error::other(
                        "Device is locked. Unlock it before making changes.",
                    ));
                }
                match ov {
                    Some(mut o) => {
                        // A sync-mode-only edit leaves any existing scene overrides intact.
                        if let Some(fields) = p["override"].as_object() {
                            if let Some(old) = c.device_overrides.get(&key) {
                                if !fields.contains_key("sync_mode") {
                                    o.sync_mode = old.sync_mode;
                                }
                                if !fields.contains_key("color_override") {
                                    o.color_override = old.color_override;
                                }
                                if !fields.contains_key("brightness_override") {
                                    o.brightness_override = old.brightness_override;
                                }
                                if !fields.contains_key("effect_override") {
                                    o.effect_override = old.effect_override.clone();
                                }
                            }
                        }
                        if matches!(o.effect_override, Some(EffectSpec::CustomLeds { .. })) {
                            c.gpu_modes.remove(&key);
                        }
                        c.device_overrides.insert(key, o);
                    }
                    None => {
                        c.device_overrides.remove(&key);
                    }
                }
                Ok(())
            })?;
            // Editing a mode must not turn lights back on during blackout.
            with_rig(r, |rig| {
                rig.apply(c.clone());
                Ok(())
            })?;
            json!(c)
        }
        "set_lights_on" => {
            let enabled: bool = arg(p, "enabled")?;
            json!(with_rig(r, |rig| {
                if enabled {
                    rig.enable();
                } else {
                    rig.stop();
                }
                Ok(rig.lights_on())
            })?)
        }
        "rediscover_devices" => {
            let cfg = load_config()?;
            rediscover(r, cfg.clone())?;
            json!(cfg)
        }
        "set_openrgb_sdk" => {
            let enabled: bool = arg(p, "enabled")?;
            let cfg = change_config(|c| {
                c.openrgb_sdk_server = enabled;
                Ok(())
            })?;
            json!(cfg)
        }
        "set_network_devices" => {
            let devices: Vec<halo_core_types::NetworkLightTarget> = arg(p, "devices")?;
            let cfg = change_config(|c| {
                c.network_devices = devices;
                Ok(())
            })?;
            rediscover(r, cfg.clone())?;
            json!(cfg)
        }
        "export_settings" => {
            let cfg = load_config()?;
            let defaults = halo_core_types::default_profiles();
            let profiles: Vec<_> = cfg
                .profiles
                .iter()
                .filter(|p| !defaults.contains(p))
                .cloned()
                .collect();
            let mut settings = serde_json::to_value(&cfg).map_err(|e| e.to_string())?;
            let obj = settings.as_object_mut().ok_or("Invalid settings")?;
            obj.remove("profiles");
            obj.remove("color_calibrations");
            json!({"profiles":profiles,"color_calibrations":cfg.color_calibrations,"settings":settings})
        }
        "import_settings" => {
            let profiles: Option<Vec<SceneProfile>> = arg(p, "profiles")?;
            let calibration: Option<std::collections::HashMap<String, ColorCalibration>> =
                arg(p, "color_calibrations")?;
            let settings: Option<Value> = arg(p, "settings")?;
            let replace: bool = arg(p, "replace")?;
            if let Some(profiles) = &profiles {
                for profile in profiles {
                    if profile.name.trim().is_empty()
                        || profile.name.len() > 640
                        || !profile.brightness.is_finite()
                        || !(0.0..=1.0).contains(&profile.brightness)
                        || !profile.speed.is_finite()
                        || !(0.1..=3.0).contains(&profile.speed)
                    {
                        return Err("Invalid imported scene profile".into());
                    }
                }
            }
            if let Some(calibration) = &calibration {
                for (key, value) in calibration {
                    if key.is_empty()
                        || [value.r, value.g, value.b]
                            .iter()
                            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
                    {
                        return Err("Invalid imported calibration".into());
                    }
                }
            }
            let needs_discovery = settings.is_some();
            let cfg = change_config(|current| {
                if let Some(settings) = settings {
                    let patch = settings
                        .as_object()
                        .ok_or_else(|| io::Error::other("Invalid settings object"))?;
                    let mut raw = serde_json::to_value(&*current).map_err(io::Error::other)?;
                    let obj = raw
                        .as_object_mut()
                        .ok_or_else(|| io::Error::other("Invalid config object"))?;
                    for (key, value) in patch {
                        if key != "profiles" && key != "color_calibrations" && obj.contains_key(key)
                        {
                            obj.insert(key.clone(), value.clone());
                        }
                    }
                    let mut next: HaloConfig =
                        serde_json::from_value(raw).map_err(io::Error::other)?;
                    next.room.validate().map_err(io::Error::other)?;
                    next.clamp_globals();
                    *current = next;
                }
                if let Some(profiles) = profiles {
                    if replace {
                        current
                            .profiles
                            .retain(|p| halo_core_types::default_profiles().contains(p));
                    }
                    for profile in profiles {
                        current
                            .profiles
                            .retain(|p| !p.name.eq_ignore_ascii_case(&profile.name));
                        current.profiles.push(profile);
                    }
                    if current
                        .active_profile
                        .as_ref()
                        .is_some_and(|name| !current.profiles.iter().any(|p| &p.name == name))
                    {
                        current.active_profile = None;
                    }
                }
                if let Some(calibration) = calibration {
                    if replace {
                        current.color_calibrations.clear();
                    }
                    current.color_calibrations.extend(calibration);
                }
                Ok(())
            })?;
            if needs_discovery {
                // Settings are already durably saved. A hardware probe failure
                // is surfaced by get_channels/lighting_error, not as a failed import.
                if let Err(err) = rediscover(r, cfg.clone()) {
                    eprintln!("Settings imported; hardware refresh failed: {err}");
                }
            } else if let Err(err) = with_rig(r, |s| {
                s.apply(cfg.clone());
                Ok(())
            }) {
                eprintln!("Settings imported; live hardware unavailable: {err}");
            }
            json!(cfg)
        }
        "export_profile" => {
            let name: String = arg(p, "name")?;
            let cfg = load_config()?;
            let profile = cfg
                .profiles
                .iter()
                .find(|v| v.name.eq_ignore_ascii_case(name.trim()))
                .ok_or_else(|| format!("Unknown profile {name}"))?;
            json!(serde_json::to_string_pretty(&json!({
                "format": "halo-iro-profile-v1",
                "profile": profile
            }))
            .map_err(|e| e.to_string())?)
        }
        "import_profile" => {
            let content: String = arg(p, "content")?;
            let fallback_name: Option<String> = p
                .get("name")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let apply_now: bool = p.get("apply").and_then(Value::as_bool).unwrap_or(true);
            let parsed = parse_imported_profile(&content, fallback_name)?;
            let profile_name = parsed.name.clone();
            let cfg = save_profile(r, parsed)?;
            if apply_now {
                json!(apply_profile(r, profile_name)?)
            } else {
                json!(cfg)
            }
        }
        "quit" | "reload_daemon" => Value::Null,
        _ => return Err(format!("Unknown IPC method {method}")),
    })
}
pub type Rig = Mutex<Result<Lighting, String>>;

pub(crate) fn with_rig<T>(
    state: &Rig,
    f: impl FnOnce(&mut Lighting) -> Result<T, String>,
) -> Result<T, String> {
    let mut locked = state.lock().map_err(|e| e.to_string())?;
    let rig = locked.as_mut().map_err(|e| e.clone())?;
    f(rig)
}

fn get_channels(state: &Rig) -> Result<Vec<Channel>, String> {
    with_rig(state, |r| Ok(r.channels.clone()))
}

fn start_identify(state: &Rig, device_id: String, channel_index: usize) -> Result<(), String> {
    with_rig(state, |r| r.start(device_id, channel_index))
}

fn set_calibrate_led_count(
    state: &Rig,
    device_id: String,
    channel_index: usize,
    count: usize,
) -> Result<(), String> {
    with_rig(state, |r| r.calibrate(&device_id, channel_index, count))
}

fn stop_identify(state: &Rig) -> Result<(), String> {
    with_rig(state, |r| {
        r.stop();
        Ok(())
    })
}

fn set_active_effect(state: &Rig, effect: EffectSpec) -> Result<HaloConfig, String> {
    with_rig(state, |r| {
        let c = change_config(|c| {
            if std::mem::discriminant(&c.active_effect) != std::mem::discriminant(&effect) {
                c.active_profile = None;
            }
            c.active_effect = effect;
            Ok(())
        })?;
        r.apply(c.clone());
        Ok(c)
    })
}

/// Update the global brightness / speed / tint scalars live and persist.
fn set_globals(
    state: &Rig,
    brightness: f32,
    speed: f32,
    primary: Color,
    secondary: Color,
) -> Result<HaloConfig, String> {
    with_rig(state, |r| {
        let c = change_config(|c| {
            c.brightness = brightness;
            c.speed = speed;
            c.primary_color = primary;
            c.secondary_color = secondary;
            if let EffectSpec::BreathingHalo {
                primary: a,
                secondary: b,
                ..
            } = &mut c.active_effect
            {
                *a = primary;
                *b = secondary;
            }
            c.clamp_globals();
            Ok(())
        })?;
        r.apply(c.clone());
        Ok(c)
    })
}

/// Persist (or replace) a scene profile, apply it to the live renderer and
/// return the fresh config so the UI stays in sync.
fn save_profile(state: &Rig, profile: SceneProfile) -> Result<HaloConfig, String> {
    if profile.name.trim().is_empty() {
        return Err("Profile name is required".into());
    }
    let c = change_config(|c| {
        c.clamp_globals();
        match c
            .profiles
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(profile.name.trim()))
        {
            Some(existing) => *existing = profile,
            None => c.profiles.push(profile),
        }
        Ok(())
    })?;
    with_rig(state, |r| {
        r.apply(c.clone());
        Ok(c)
    })
}

/// Atomically save palette edits and apply the same named scene.
fn save_and_apply_profile(state: &Rig, profile: SceneProfile) -> Result<HaloConfig, String> {
    if profile.name.trim().is_empty() {
        return Err("Profile name is required".into());
    }
    let c = change_config(|c| {
        c.active_effect = profile.effect.clone();
        c.brightness = profile.brightness;
        c.speed = profile.speed;
        c.primary_color = profile.primary_color;
        c.secondary_color = profile.secondary_color;
        c.active_profile = Some(profile.name.clone());
        c.clamp_globals();
        match c
            .profiles
            .iter_mut()
            .find(|v| v.name.eq_ignore_ascii_case(&profile.name))
        {
            Some(existing) => *existing = profile,
            None => c.profiles.push(profile),
        }
        Ok(())
    })?;
    with_rig(state, |r| {
        r.apply(c.clone());
        Ok(c)
    })
}

/// Apply a saved profile's effect, palette, brightness and speed live.
pub fn apply_profile(state: &Rig, name: String) -> Result<HaloConfig, String> {
    let c = change_config(|c| {
        let profile = c
            .profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name.trim()))
            .ok_or_else(|| io::Error::other(format!("Unknown profile {name}")))?;
        c.active_effect = profile.effect.clone();
        c.brightness = profile.brightness;
        c.speed = profile.speed;
        c.primary_color = profile.primary_color;
        c.secondary_color = profile.secondary_color;
        c.active_profile = Some(profile.name.clone());
        c.clamp_globals();
        Ok(())
    })?;
    with_rig(state, |r| {
        r.apply(c.clone());
        Ok(c)
    })
}

/// Remove a profile by name; clears `active_profile` when it was the active one.
fn delete_profile(state: &Rig, name: String) -> Result<HaloConfig, String> {
    let c = change_config(|c| {
        let before = c.profiles.len();
        c.profiles
            .retain(|p| !p.name.eq_ignore_ascii_case(name.trim()));
        if c.profiles.len() == before {
            return Err(io::Error::other(format!("Unknown profile {name}")));
        }
        if c.active_profile
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(name.trim()))
        {
            c.active_profile = None;
        }
        Ok(())
    })?;
    with_rig(state, |r| {
        r.apply(c.clone());
        Ok(c)
    })
}

fn unavailable_lamps(state: &Rig) -> Result<Vec<String>, String> {
    with_rig(state, |r| Ok(r.unavailable_lamps()))
}

fn open_lighting_settings() -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg("ms-settings:personalization-lighting")
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn export_report(r: &Rig) -> Result<String, String> {
    let all = get_hid_devices()?;
    let path = std::path::PathBuf::from(std::env::var_os("APPDATA").ok_or("APPDATA unavailable")?)
        .join("halo-iro");
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    let path = path.join("hardware-report.json");
    let report = serde_json::json!({"hardware":hardware(r,&all),"os":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "nvapi_driver_present":halo_bus_nvapi::NvApiBridge::is_driver_present(),"pawnio":probe_status(load_config()?.pawnio_opt_in),
        "detected_conflicts":scan_running_conflicts(),"all_hid_interface_count":all.len(),
        "known_lighting_hid_interfaces":all.iter().filter(|d|d.known_lighting_family.is_some()).collect::<Vec<_>>(),"all_hid_interfaces":all});
    std::fs::write(
        &path,
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

/// One-stop sanitized diagnostics snapshot for the UI: app version, current
/// config (including per-device overrides), detected channels, PawnIO
/// readiness, and the latest hardware write outcomes.
fn export_diagnostics(r: &Rig) -> Result<Value, String> {
    let config = load_config()?;
    let (channels, recent_writes, lighting_error, loaded_plugins, plugin_warnings) = match r.lock()
    {
        Ok(guard) => match guard.as_ref() {
            Ok(light) => (
                light.channels.clone(),
                light.recent_writes(),
                light.error.clone(),
                light.loaded_plugins.clone(),
                light.plugin_warnings.clone(),
            ),
            Err(e) => (
                Vec::new(),
                Vec::new(),
                Some(e.clone()),
                Vec::new(),
                Vec::new(),
            ),
        },
        Err(e) => (
            Vec::new(),
            Vec::new(),
            Some(e.to_string()),
            Vec::new(),
            Vec::new(),
        ),
    };
    Ok(json!({
        "hardware":hardware(r,&get_hid_devices().unwrap_or_default()),"version": env!("CARGO_PKG_VERSION"),
        "config": config,
        "channels": channels,
        "pawnio": probe_status(config.pawnio_opt_in),
        "ram_diagnostics":with_rig(r,|s|Ok(s.ram_diagnostics.clone())).unwrap_or_default(),
        "gpu_diagnostics": with_rig(r,|s|Ok(s.gpu_diagnostics.clone())).unwrap_or_default(),
        "recent_writes": recent_writes,
        "lighting_error": lighting_error,
        "loaded_plugins": loaded_plugins,
        "plugin_warnings": plugin_warnings,
    }))
}

fn get_hid_devices() -> Result<Vec<DiscoveredHidInterface>, String> {
    let mut list = enumerate_hid_devices().map_err(|e| e.to_string())?;
    for h in &mut list {
        if halo_devices::filtered_reason(h.vendor_id, h.product_id).is_some() {
            h.known_lighting_family = None;
            continue;
        }
        if h.vendor_id == 0x1b1c
            && matches!(h.product_id, 0x0a69 | 0x0a6b)
            && h.usage == 1
            && halo_devices::bragi::candidate(h.interface_number, h.usage_page)
        {
            h.known_lighting_family = Some(if h.product_id == 0x0a69 {
                "Corsair HS80 RGB Wireless".into()
            } else {
                "Corsair HS80 wireless receiver".into()
            });
            continue;
        }
        if let Some(name) = halo_devices::registry::hid(
            h.vendor_id,
            h.product_id,
            h.interface_number,
            h.usage_page,
            h.usage,
        ) {
            h.known_lighting_family = Some(name.into());
        }
    }
    Ok(list)
}

fn get_conflicts() -> Vec<DetectedConflict> {
    scan_running_conflicts()
}

fn install_pawnio() -> Result<(), String> {
    if !load_config()?.pawnio_opt_in {
        return Err("Enable PawnIO first".into());
    }
    std::process::Command::new("winget.exe")
        .args(["install", "--id", "namazso.PawnIO", "--exact"])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn get_pawnio_status(opted_in: bool) -> PawnIoStatus {
    probe_status(opted_in)
}

/// True when the user has enabled PawnIO opt-in in the saved config.
pub fn pawnio_opt_in_enabled() -> bool {
    load_config().map(|c| c.pawnio_opt_in).unwrap_or(false)
}

fn get_pawnio_modules() -> Value {
    let status = halo_bus_pawnio::module_status();
    json!({
        "ready": status.ready,
        "dir": status.dir.display().to_string(),
        "missing": status.missing,
    })
}

fn fetch_pawnio_modules() -> Result<(), String> {
    if !load_config()?.pawnio_opt_in {
        return Err("Enable PawnIO before downloading modules".into());
    }
    halo_bus_pawnio::ensure_modules(true).map_err(|e| e.to_string())
}

pub fn load_config() -> Result<HaloConfig, String> {
    ConfigStore::from_appdata()
        .and_then(|store| store.load())
        .map_err(|e| e.to_string())
}

pub(crate) fn change_config(
    change: impl FnOnce(&mut HaloConfig) -> io::Result<()>,
) -> Result<HaloConfig, String> {
    ConfigStore::from_appdata()
        .and_then(|store| store.update(change))
        .map_err(|e| e.to_string())
}

fn save_config(config: HaloConfig, expected: HaloConfig) -> Result<HaloConfig, String> {
    change_config(|current| {
        if *current != expected {
            return Err(io::Error::other(
                "Settings changed in another window. Reload and try again.",
            ));
        }
        *current = config;
        Ok(())
    })
}

fn update_channel_mapping(state: &Rig, mut mapping: ChannelMapping) -> Result<HaloConfig, String> {
    with_rig(state, |r| {
        let ch = r
            .channels
            .iter()
            .find(|c| {
                c.mapping.device_id == mapping.device_id
                    && c.mapping.channel_index == mapping.channel_index
            })
            .ok_or("Unknown channel")?;
        if !(0.0..=1.0).contains(&mapping.position.x)
            || !(0.0..=1.0).contains(&mapping.position.y)
            || !(0.1..=5.0).contains(&mapping.scale)
            || !(-360.0..=360.0).contains(&mapping.rotation_deg)
        {
            return Err("Invalid canvas transform".into());
        }
        if ch.resizable && !mapping.led_count_calibrated {
            mapping.led_count = ch.auto_count(mapping.category);
        }
        if !(1..=ch.max_led_count).contains(&mapping.led_count)
            || (!ch.resizable && mapping.led_count != ch.mapping.led_count)
        {
            return Err("Invalid LED count".into());
        }
        let c = change_config(|config| {
            let key = HaloConfig::mapping_key(&mapping.device_id, mapping.channel_index);
            if config.mappings.get(&key).is_some_and(|m| m.locked) && mapping.locked {
                return Err(io::Error::other(
                    "Device is locked. Unlock it before making changes.",
                ));
            }
            config.mappings.insert(key, mapping);
            Ok(())
        })?;
        r.apply(c.clone());
        Ok(c)
    })
}

fn set_pawnio_opt_in(state: &Rig, enabled: bool) -> Result<HaloConfig, String> {
    let c = change_config(|config| {
        config.pawnio_opt_in = enabled;
        Ok(())
    })?;
    rediscover(state, c.clone())?;
    Ok(c)
}

#[cfg(windows)]
fn close_processes_gracefully(pids: &[u32]) -> Result<(), String> {
    use windows::core::BOOL;
    use windows::Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, WPARAM},
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
        UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE},
    };

    struct Target<'a> {
        pids: &'a [u32],
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let target = unsafe { &*(lparam.0 as *const Target<'_>) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if target.pids.contains(&pid) {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        BOOL(1)
    }

    let target = Target { pids };
    let _ = unsafe {
        EnumWindows(
            Some(enum_proc),
            LPARAM(&target as *const Target<'_> as isize),
        )
    };
    for &pid in pids {
        if let Ok(handle) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
            unsafe {
                WaitForSingleObject(handle, 1500);
                let _ = CloseHandle(handle);
            }
        }
    }
    Ok(())
}

fn parse_imported_profile(
    raw: &str,
    fallback_name: Option<String>,
) -> Result<SceneProfile, String> {
    let trimmed = raw.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if let Some(obj) = v.get("profile") {
            return serde_json::from_value::<SceneProfile>(obj.clone()).map_err(|e| e.to_string());
        }
        if let Ok(p) = serde_json::from_value::<SceneProfile>(v.clone()) {
            return Ok(p);
        }
        if let Some(first) = v
            .get("profiles")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
        {
            return serde_json::from_value::<SceneProfile>(first.clone())
                .map_err(|e| e.to_string());
        }
        // OpenRGB JSON controller profile export compatibility.
        if let Some(ctrls) = v.get("controllers").and_then(Value::as_array) {
            let color = ctrls
                .iter()
                .filter_map(|c| c.get("colors").and_then(Value::as_array))
                .flatten()
                .find_map(|c| {
                    let n = c.as_u64()? as u32;
                    Some(Color::new(
                        (n & 0xff) as u8,
                        ((n >> 8) & 0xff) as u8,
                        ((n >> 16) & 0xff) as u8,
                    ))
                })
                .unwrap_or(Color::new(248, 178, 218));
            return Ok(SceneProfile {
                name: fallback_name.unwrap_or_else(|| "Imported OpenRGB Profile".into()),
                effect: EffectSpec::StaticColor {
                    color,
                    brightness: 0.95,
                },
                brightness: 1.0,
                speed: 1.0,
                primary_color: color,
                secondary_color: Color::new(162, 214, 250),
            });
        }
    }
    if trimmed.starts_with("OPENRGB_PROFILE") {
        return Ok(SceneProfile {
            name: fallback_name.unwrap_or_else(|| "OpenRGB Profile".into()),
            effect: EffectSpec::default(),
            brightness: 1.0,
            speed: 1.0,
            primary_color: Color::new(248, 178, 218),
            secondary_color: Color::new(162, 214, 250),
        });
    }
    Err("Unrecognized profile format (expected halo-iro JSON or OpenRGB profile)".into())
}

#[cfg(not(windows))]
fn close_processes_gracefully(_pids: &[u32]) -> Result<(), String> {
    Ok(())
}

fn lighting_state(build: u32, setting: Option<u32>, lamps: bool) -> bool {
    build >= 22000 && setting.map_or(lamps, |n| n == 1)
}
fn dynamic(all: &[DiscoveredHidInterface]) -> bool {
    #[cfg(windows)]
    let (build, setting) = {
        use winreg::{
            enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
            RegKey,
        };
        let build = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .ok()
            .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber").ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or_default();
        let setting = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Lighting")
            .ok()
            .and_then(|k| k.get_value::<u32, _>("AmbientLightingEnabled").ok());
        (build, setting)
    };
    #[cfg(not(windows))]
    let (build, setting) = (0, None);
    lighting_state(build, setting, all.iter().any(|h| h.usage_page == 0x59))
}
fn hardware(r: &Rig, all: &[DiscoveredHidInterface]) -> Value {
    let mut data = json!({"engine":crate::engine::status(),"AmbientLightingEnabled":dynamic(all)});
    if let Ok(guard) = r.lock() {
        if let Ok(s) = guard.as_ref() {
            data["gpu_probes"] = json!(s.gpu_diagnostics);
            data["ram_probes"] = json!(s.ram_diagnostics);
            data["devices"]=json!(s.channels.iter().map(|ch|json!({"id":ch.channel_id,"name":ch.hardware_label,"bus":ch.bus,"tier":if ch.bus=="Extended"{2}else{1},"status":if ch.requires_pawnio&&!s.config.pawnio_opt_in{"needs_admin_or_pawnio"}else{"active"}})).collect::<Vec<_>>());
            data["interfaces"]=json!(all.iter().map(|h|{
 let pair=format!("{:04x}:{:04x}",h.vendor_id,h.product_id);
 let (status,reason)=if (h.vendor_id,h.product_id)==(0x1b1c,0x1bf0)&& (h.interface_number!=1||h.usage_page!=0xff42||!h.product_name.as_ref().is_some_and(|n|n.to_lowercase().contains("m75"))){("non_rgb_filtered","Virtual iCUE interface")}else if let Some(reason)=halo_devices::filtered_reason(h.vendor_id,h.product_id){("non_rgb_filtered",reason)}
 else if s.native_claims.contains(&pair){("active","Native USB or LampArray driver")}
 else if s.config.yielded_vid_pids.iter().any(|p|p.eq_ignore_ascii_case(&pair)){("blocked_by_conflict","USB control yielded to another app")}
 else if h.known_lighting_family.is_some(){("probe_failed","Known family, no matching native controller opened")}
 else{("no_driver","No matching native driver")};
 json!({"id":pair,"interface":h.interface_number,"status":status,"reason":reason})
 }).collect::<Vec<_>>());
        }
    }
    data
}
#[test]
fn lighting_defaults_and_diagnostic_fields() {
    assert!(!lighting_state(19045, Some(1), true));
    assert!(lighting_state(22621, None, true));
    assert!(!lighting_state(22621, Some(0), true));
    assert!(lighting_state(22621, Some(1), false));
    assert!(!lighting_state(22621, None, false));
    let report = hardware(&Mutex::new(Err("offline".into())), &[]);
    assert!(report["AmbientLightingEnabled"].is_boolean());
    assert!(report["engine"].is_object());
}
