export type DeviceTemplate =
  | 'case_fan'
  | 'mirrored_fan_hub'
  | 'led_strip'
  | 'aio_pump'
  | 'ram_stick'
  | 'gpu'
  | 'keyboard'
  | 'mouse'
  | 'motherboard_zone'
  | 'custom_zone';

export type EffectKind =
  | 'custom_leds'
  | 'halo_iro'
  | 'halo_iro_v2'
  | 'music'
  | 'rainbow_cycle'
  | 'pastel_diffusion'
  | 'spectrum_wave'
  | 'breathing_halo'
  | 'static_color'
  | 'solid_color'
  | 'aurora_drift'
  | 'warm_candle'
  | 'starlight'
  | 'color_shift'
  | 'ambient_screen'
  | 'neon_shift'
  | 'plasma_flow'
  | 'fire_ember'
  | 'digital_rain';

export type AmbientPictureMode = 'standard' | 'vivid' | 'cinema';

export type CustomAnimationMode = 'static' | 'breathing' | 'cycle' | 'music_reactive';
export type CustomCycleMotion = 'auto' | 'circular' | 'top_to_bottom';

export type DeviceSyncMode = 'static_only' | 'full_dynamic';
export type DeviceCategory = 'keyboard'|'mouse'|'case_fans'|'aio_cooler'|'gpu'|'ram'|'motherboard'|'led_strip'|'headset'|'desk_mat'|'other';

export interface ColorCalibration {
  r: number;
  g: number;
  b: number;
}

export interface ChannelMapping {
  sync_mode?: DeviceSyncMode | null;
  default_sync_mode?: DeviceSyncMode;
  device_id: string;
  channel_index: number;
  nickname?: string | null;
  auto_nickname?: string;
  category?: DeviceCategory;
  auto_classified?: boolean;
  hidden?: boolean;
  locked?: boolean;
  is_webhid_peripheral?: boolean;
  hardware_label: string;
  hardware_capable?: boolean;
  max_led_count?: number;
  resizable?: boolean;
  scale?: number;
  rotation_deg?: number;
  bus: string;
  template: DeviceTemplate;
  led_count: number;
  led_count_calibrated?: boolean;
  reported_led_count?: number | null;
  mirrored_copies: number;
  physical_positions?: {x:number;y:number}[];
  position: { x: number; y: number };
  requires_pawnio: boolean;
  needs_mapping: boolean;
  enabled: boolean;
}

export interface ConflictItem {
  id: string;
  display_name: string;
  matched_process: string;
  severity: string;
  note: string;
  policy?: 'pause' | 'yield' | 'ignore';
}

export type NetworkLightProtocol =
  | 'wled_drgb'
  | 'wled_warls'
  | 'ddp'
  | 'e131_sacn'
  | 'lifx'
  | 'philips_wiz'
  | 'govee'
  | 'yeelight'
  | 'elgato_light'
  | 'nanoleaf'
  | 'philips_hue'
  | 'kasa_smart';

export interface NetworkLightTarget {
  id: string;
  name: string;
  protocol: NetworkLightProtocol;
  host: string;
  port?: number | null;
  led_count: number;
  universe: number;
  token?: string | null;
  enabled: boolean;
}

export interface PawnIoStatus {
  user_opted_in: boolean;
  driver_installed: boolean;
  state: 'running' | 'registered' | 'not_installed' | 'service_stopped' | 'access_denied' | 'unavailable';
  detail: string;
  winget_command: string;
  official_url: string;
}
