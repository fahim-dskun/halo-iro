import type {
  AmbientPictureMode,
  ChannelMapping,
  ColorCalibration,
  ConflictItem,
  CustomAnimationMode,
  CustomCycleMotion,
  EffectKind,
  DeviceSyncMode,
  NetworkLightTarget,
} from './types';

export type StoredMapping = Omit<ChannelMapping, 'hardware_label' | 'bus' | 'requires_pawnio' | 'needs_mapping'> & {
  scale: number;
  rotation_deg: number;
};

export type Color = { r: number; g: number; b: number };
export type Effect =
  | {kind:'music'; palette?: Color[]; sensitivity:number; mode:'spectrum'|'bass_pulse';color_style:'rainbow'|'primary_secondary'}
  | {
      kind: 'custom_leds';
      per_led_colors: Color[];
      animation?: CustomAnimationMode;
      motion?: CustomCycleMotion;
      speed?: number;
      sensitivity?: number;
    }
  | { kind: 'halo_iro'; speed: number; brightness: number; density?: number; angle_deg?: number ; palette?: Color[] }
  | { kind: 'halo_iro_v2'; speed: number; brightness: number; density?: number; angle_deg?: number ; palette?: Color[] }
  | { kind: 'rainbow_cycle'; speed:number ; palette?: Color[] }
  | { kind: 'pastel_diffusion'; speed: number; brightness: number ; palette?: Color[] }
  | { kind: 'spectrum_wave'; density:number;reverse:boolean; speed: number; angle_deg: number; saturation: number; brightness: number ; palette?: Color[] }
  | { kind: 'static_color'; color: Color; brightness: number }
  | { kind: 'breathing_halo'; dual_color:boolean; primary: Color; secondary: Color; speed: number; brightness: number }
  | { kind: 'solid_color' }
  | { kind: 'aurora_drift'; palette?: Color[]; speed: number }
  | { kind: 'warm_candle'; speed: number ; palette?: Color[] }
  | { kind: 'starlight'; palette?: Color[]; speed: number; density: number; brightness: number }
  | { kind: 'color_shift'; palette?: Color[]; speed: number; brightness: number }
  | { kind: 'ambient_screen'; palette?: Color[]; speed: number; brightness: number; picture_mode?: AmbientPictureMode }
  | { kind: 'neon_shift'; speed: number; brightness: number; palette?: Color[] }
  | { kind: 'plasma_flow'; speed: number; density: number; brightness: number ; palette?: Color[] }
  | { kind: 'fire_ember'; speed: number; brightness: number ; palette?: Color[] }
  | { kind: 'digital_rain'; speed: number; density: number; brightness: number ; palette?: Color[] };

export const effects: Record<EffectKind, Effect> = {
  music:{kind:'music',sensitivity:1,mode:'spectrum',color_style:'rainbow'},
  custom_leds: {
    kind: 'custom_leds',
    per_led_colors: [],
    animation: 'static',
    motion: 'auto',
    speed: 1,
    sensitivity: 1,
  },
  halo_iro: { kind: 'halo_iro', speed: 1.0, brightness: 0.95, density: 1.0, angle_deg: 0.0 },
  halo_iro_v2: { kind: 'halo_iro_v2', speed: 1.0, brightness: 0.95, density: 1.0, angle_deg: 0.0 },
  pastel_diffusion: { kind: 'pastel_diffusion', speed: 0.45, brightness: 0.9 },
  rainbow_cycle: {kind:'rainbow_cycle',speed:1},
  spectrum_wave: { kind: 'spectrum_wave', speed:1, density:1,reverse:false, angle_deg: 0, saturation:1, brightness:1 },
  static_color: { kind: 'static_color', color: { r: 200, g: 191, b: 224 }, brightness: 0.9 },
  breathing_halo: { kind: 'breathing_halo',dual_color:false, primary: { r: 230, g: 225, b: 242 }, secondary: { r: 220, g: 234, b: 245 }, speed: 1, brightness: 1 },
  solid_color: { kind: 'solid_color' },
  aurora_drift: { kind: 'aurora_drift', speed: 0.5 },
  warm_candle: { kind: 'warm_candle', speed: 0.35 },
  starlight: { kind: 'starlight', speed: 0.7, density: 1, brightness: 0.95 },
  color_shift: { kind: 'color_shift', speed: 0.6, brightness: 0.95 },
  ambient_screen: { kind: 'ambient_screen', speed: 0.6, brightness: 0.9, picture_mode: 'standard' },
  neon_shift: { kind: 'neon_shift', speed: 0.85, brightness: 0.95 },
  plasma_flow: { kind: 'plasma_flow', speed: 0.8, density: 1.0, brightness: 0.95 },
  fire_ember: { kind: 'fire_ember', speed: 0.9, brightness: 0.95 },
  digital_rain: { kind: 'digital_rain', speed: 0.9, density: 1.0, brightness: 0.95 },
};

export interface SceneProfile {
  name: string;
  effect: Effect;
  brightness: number;
  speed: number;
  primary_color: Color;
  secondary_color: Color;
}

export interface HaloConfig {
  auto_updates: boolean;
  beta_updates: boolean;
  experimental_devices:boolean;
  extended_engine?:boolean;
  auto_kill_conflicts?:boolean;
  suppress_startup_conflict_prompt?:boolean;
  gpu_modes?:Record<string,string>;
  room:import('./room').RoomConfig;
  onboarding_completed: boolean;
  prompt_admin_on_launch: boolean;
  keep_hardware_animating_on_quit: boolean;
  device_overrides?: Record<string, {
    sync_mode?: DeviceSyncMode;
    color_override?: Color;
    brightness_override?: number;
    effect_override?: Effect;
  }>;
  color_calibrations?: Record<string, ColorCalibration>;
  active_effect: Effect;
  mappings: Record<string, StoredMapping>;
  pawnio_opt_in: boolean;
  target_fps: number;
  yielded_vid_pids: string[];
  conflict_policies?: Record<string,string>;
  brightness?: number;
  speed?: number;
  primary_color?: Color;
  secondary_color?: Color;
  active_profile?: string;
  profiles?: SceneProfile[];
  openrgb_sdk_server?: boolean;
  network_devices?: NetworkLightTarget[];
}

export interface DetectedConflict {
  rule: Pick<ConflictItem, 'id' | 'display_name' | 'severity' | 'note'>;
  matched_process: string;
}

export function savedChannels(config: HaloConfig): ChannelMapping[] {
  return Object.values(config.mappings).map(mapping => ({
    ...mapping,
    hardware_label: mapping.device_id,
    bus: 'Saved mapping',
    requires_pawnio: mapping.template === 'ram_stick',
    needs_mapping: false,
  }));
}
