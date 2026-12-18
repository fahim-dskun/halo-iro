import {matchBuiltin,type PaletteProfile} from './effectPalette';
import {PresetActionsProvider} from './components/PresetActions';
import {TransferPanel} from './components/TransferPanel';
import {readAltered,saveAltered,downloadJson,PREF_KEYS,TRANSFER_FORMAT,type Section,validateProfile,validateAltered} from './transfer';
import {PRESET_CATALOG} from './presets';
import {Home,type Page} from './components/Home';
import {ColorCalibration} from './components/ColorCalibration';
import {useBluetooth} from './components/useBluetooth';
import {SpatialCanvas} from './components/SpatialCanvas';
import {BluetoothStudio} from './components/Room';
import {forgetLight,updateLights,type RoomConfig} from './room';
import {Bluetooth,Contrast,Home as HomeIcon,Settings2,EyeOff,Activity} from 'lucide-react';
import {UpdateSettings} from './components/UpdateSettings';
import {About} from './components/About';
import {CardMenu,DeviceStudio,type Overlay} from './components/DeviceStudio';
import {LedPreview, type Preview} from './components/LedPreview';
import type {Effect} from './settings';
import {listen} from '@tauri-apps/api/event';
import {DeviceIcon, SetupWizard, label} from './components/DevicePanel';
import React, { useEffect, useState } from 'react';
import { invoke as tauriInvoke, isTauri } from '@tauri-apps/api/core';
import { DetectedConflict, effects, HaloConfig, SceneProfile } from './settings';
import {
  Sparkles,
  ShieldAlert,
  Cpu,
  Info,
  Check,
  CheckCircle2,
  ChevronDown,
  Palette,
  Volume2,
  VolumeX,
} from 'lucide-react';
import { HaloEmblem } from './components/HaloEmblem';
import { IdentifyWizardModal } from './components/IdentifyWizardModal';
import { AppearanceProvider } from './appearance';
import { playUiSound } from './sound';
import {
  isDarkTheme,
  loadSavedTheme,
  loadUiSoundsEnabled,
  saveTheme,
  saveUiSoundsEnabled,
  THEMES,
  type ThemeId,
} from './themes';
import {
  isPresetPinned,
  loadDeletedBuiltins,
  loadSavedPins,
  pinPresetName,
  removeDeletedPreset,
  saveDeletedBuiltins,
  savePins,
  unpinPresetName,
} from './presets';
import { isIdentityCalibration, normalizeCalibration } from './calibration';
import { ChannelMapping, ColorCalibration as ColorCalibrationSpec, ConflictItem, DeviceSyncMode, EffectKind, NetworkLightProtocol, NetworkLightTarget, PawnIoStatus } from './types';

const channelKey = (dev: ChannelMapping) => `${dev.device_id}::${dev.channel_index}`;
const syncMode = (dev: ChannelMapping) => dev.sync_mode ?? dev.default_sync_mode ?? 'full_dynamic';

const INITIAL_DEVICES: ChannelMapping[] = [
  {
    device_id: 'virtual::argb',
    channel_index: 0,
    nickname: 'Case fans',
    hardware_label: 'ARGB header 1',
    bus: 'USB HID',
    template: 'mirrored_fan_hub',
    category:'case_fans', auto_classified:false, resizable:true, max_led_count:120,
    led_count: 12,
    mirrored_copies: 8,
    position: { x: 0.22, y: 0.36 },
    requires_pawnio: false,
    needs_mapping: true,
    enabled: true,
  },
  {
    device_id: 'virtual::graphics',
    channel_index: 0,
    nickname: 'Graphics card',
    hardware_label: 'Shroud & Side Bar',
    bus: 'NVAPI I2C (User-Mode)',
    template: 'gpu',
    category:'gpu', auto_classified:true,
    led_count: 16,
    mirrored_copies: 1,
    position: { x: 0.54, y: 0.44 },
    requires_pawnio: false,
    needs_mapping: false,
    enabled: true,
  },
  {
    device_id: 'virtual::keyboard',
    default_sync_mode: 'static_only', is_webhid_peripheral:true,
    channel_index: 0,
    nickname: 'Keyboard',
    hardware_label: 'Per-Key Matrix',
    bus: 'USB HID',
    template: 'keyboard',
    category:'keyboard', auto_classified:true,
    led_count: 82,
    mirrored_copies: 1,
    position: { x: 0.48, y: 0.78 },
    requires_pawnio: false,
    needs_mapping: false,
    enabled: true,
  },
  {
    device_id: 'virtual::memory',
    channel_index: 0,
    nickname: 'RGB memory 1',
    hardware_label: 'ENE DDR5 SMBus',
    bus: 'SMBus (Opt-In PawnIO)',
    template: 'ram_stick',
    category:'ram', auto_classified:true,
    led_count: 8,
    mirrored_copies: 1,
    position: { x: 0.78, y: 0.30 },
    requires_pawnio: true,
    needs_mapping: false,
    enabled: true,
  },
  {
    device_id: 'virtual::memory',
    channel_index: 1,
    nickname: 'RGB memory 2',
    hardware_label: 'ENE DDR5 SMBus',
    bus: 'SMBus (Opt-In PawnIO)',
    template: 'ram_stick',
    category:'ram', auto_classified:true,
    led_count: 8,
    mirrored_copies: 1,
    position: { x: 0.85, y: 0.30 },
    requires_pawnio: true,
    needs_mapping: false,
    enabled: true,
  },
];

type PreviewColor = { r: number; g: number; b: number };
type PreviewGlobals = {
  brightness: number;
  speed: number;
  primary: PreviewColor;
  secondary: PreviewColor;
};

function invoke<T=unknown>(method:string,params:Record<string,unknown>={}):Promise<T>{return tauriInvoke<T>('rpc',{method,params})}
async function readChannels(){
  const channels=await invoke<ChannelMapping[]>('get_channels');
  return channels.map(d=>{
    if(!d.device_id.startsWith('virtual::'))return d;
    const name=d.category==='keyboard'?'Keyboard':d.category==='gpu'?'Graphics card':
      d.category==='ram'?'RGB memory '+(d.channel_index+1):'ARGB header '+(d.channel_index+1);
    return {...d,auto_nickname:name};
  });
}
function refreshTray(){ if (isTauri()) void tauriInvoke('refresh_tray').catch(() => {}); }

export function App() {
  const desktop = isTauri();
  const [factoryProfiles,setFactoryProfiles]=useState<SceneProfile[]>([]);
  const [config, setConfig] = useState<HaloConfig | null>(null);
  const configRef = React.useRef<HaloConfig | null>(null);
  configRef.current = config;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [updateOffer, setUpdateOffer] = useState<{ status: string } | null>(null);
  const [updating, setUpdating] = useState(false);
  const [pairs,setPairs]=useState<Record<string,string>>({});

  function preview(d:ChannelMapping){setDevices(list=>list.map(item=>item.device_id===d.device_id && item.channel_index===d.channel_index?d:item));}
  function saveTransform(d:ChannelMapping){
    if(d.locked)return;
    preview(d);
    if(desktop) void persist('update_channel_mapping',{mapping:{...d,sync_mode:config?.mappings[channelKey(d)]?.sync_mode,scale:d.scale??1,rotation_deg:d.rotation_deg??0}}).then(ok=>{if(!ok)setReload(n=>n+1)});
  }
  const [lamps, setLamps] = useState<string[]>([]);
  const [hid, setHid] = useState<{is_webhid_peripheral:boolean;known_lighting_family?:string;vendor_hex:string;product_hex:string;product_name:string;path:string;usage_page:number;usage:number;interface_number:number}[]>([]);
  const [ramDiag,setRamDiag]=useState<string[]>([]);
  const [gpuDiag, setGpuDiag] = useState<string[]>([]);
  const [diagError, setDiagError] = useState<string | null>(null);
  const [exportPath,setExportPath] = useState('');
  useEffect(() => {
    if (!desktop) return;
    let live=true;
    const check=()=>void Promise.all([invoke<string[]>('unavailable_lamps'),invoke<string|null>('lighting_error')]).then(([v,err])=>{if(live){setLamps(v);setDiagError(err);if(err)setError(err)}}).catch(()=>{});
    check(); const timer=window.setInterval(check,4000);
    void invoke<typeof hid>('get_hid_devices').then(v=>{if(live)setHid(v)}).catch(e=>{if(live)setError(String(e))});
    void invoke<string[]>('gpu_diagnostics').then(v=>{if(live)setGpuDiag(v)}).catch(()=>{});
    return ()=>{live=false;clearInterval(timer)};
  },[desktop]);
  const [reload, setReload] = useState(0);
  const [theme, setTheme] = useState<ThemeId>(() => loadSavedTheme());
  const [uiSounds, setUiSounds] = useState<boolean>(() => loadUiSoundsEnabled());
  const [appearanceOpen, setAppearanceOpen] = useState(false);
  const appearanceRef = React.useRef<HTMLDivElement>(null);
  const [pins, setPins] = useState<string[]>(() => loadSavedPins());
  const [deletedBuiltins, setDeletedBuiltins] = useState<string[]>(() => loadDeletedBuiltins());
  const [altered,setAltered]=useState(readAltered);
  const [transferOpen,setTransferOpen]=useState(false);
  const [calibrationOnly,setCalibrationOnly]=useState(false);
  const [selectedBuiltin, setSelectedBuiltin] = useState<string | null>(null);
  const [showSplash, setShowSplash] = useState(true);
  const [splashWordmark, setSplashWordmark] = useState(() =>
    typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches,
  );
  const [splashBeatDone, setSplashBeatDone] = useState(false);
  const [tab, setTab] = useState<Page>('home');
  const [effect, setEffect] = useState<EffectKind>('halo_iro');
  const [globals, setGlobals] = useState<PreviewGlobals>({
    brightness: 0.95,
    speed: 1.0,
    primary: { r: 248, g: 178, b: 218 },
    secondary: { r: 162, g: 214, b: 250 },
  });
  const [admin,setAdmin]=useState<boolean|null>(null);
  async function restartAdmin(){
    try { await tauriInvoke<boolean>('restart_admin'); }
    catch(err) { setError(String(err)); }
  }
  const [autostart, setAutostart] = useState(false);
  const [devices, setDevices] = useState<ChannelMapping[]>(desktop ? [] : INITIAL_DEVICES);
  const [overlay,setOverlay]=useState<Overlay|null>(null);
  const resetDialog=React.useRef<HTMLDialogElement>(null);
  const [rerunSetup,setRerunSetup]=useState(false);
  const [netDraft, setNetDraft] = useState<{
    name: string;
    protocol: NetworkLightProtocol;
    host: string;
    led_count: number;
    universe: number;
    token: string;
  }>({ name: '', protocol: 'wled_drgb', host: '', led_count: 30, universe: 1, token: '' });
  const [profileStatus, setProfileStatus] = useState<string | null>(null);
  const [scanningLan, setScanningLan] = useState(false);
  const [lanScanNote, setLanScanNote] = useState<string | null>(null);
  const [selectedKey, setSelectedKey] = useState('');
  const [calibrationKey, setCalibrationKey] = useState('');
  const [demoCalibrations, setDemoCalibrations] = useState<Record<string, ColorCalibrationSpec>>(() => {
    try {
      const raw = JSON.parse(localStorage.getItem('halo.demoCalibrations') ?? 'null');
      return raw && typeof raw === 'object' ? raw as Record<string, ColorCalibrationSpec> : {};
    } catch { return {}; }
  });
  const visible = devices.filter(d=>!d.hidden);
  const editing=visible.find(d=>channelKey(d)===overlay?.key);
  function openStudio(d:ChannelMapping,rename=false){
    setSelectedKey(channelKey(d));setOverlay({key:channelKey(d),kind:rename?'rename':'studio'});
  }
  function resetDevice(d:ChannelMapping){
    if(d.locked)return;
    if(desktop) void persist('reset_device_layout',{channel_id:channelKey(d)});
    else preview({...d,position:INITIAL_DEVICES.find(i=>channelKey(i)===channelKey(d))?.position??{x:.5,y:.5},scale:1,rotation_deg:0});
  }
  const selected = visible.find(d => channelKey(d) === selectedKey)
    ?? visible.find(d => d.default_sync_mode === 'static_only') ?? visible[0];
  const [demoOverrides,setDemoOverrides]=useState<HaloConfig["device_overrides"]>({});
  const [demoProfiles,setDemoProfiles]=useState<SceneProfile[]>(()=>{
    try{
      const raw=JSON.parse(localStorage.getItem('halo.demoProfiles')??'null');
      return Array.isArray(raw)?raw:[];
    }catch{return []}
  });
  const [demoActiveProfile,setDemoActiveProfile]=useState<string|null>(()=>localStorage.getItem('halo.demoActiveProfile'));
  const previewFrames=React.useRef<Preview>({offset:0,rate:1,scale:1,colors:{}});
  const [custom,setCustom]=useState<Effect|null>(null);
  const scene=custom??config?.active_effect??effects[effect];
  function changeScene(spec:Effect){
    if(spec.kind!==scene.kind)setSelectedBuiltin(null);
    setEffect(spec.kind);
    setCustom(spec);
    if(!desktop&&spec.kind!==scene.kind)setDemoActiveProfile(null);
    playUiSound('scene_apply', uiSounds);
    if(desktop)void persist('set_active_effect',{effect:spec}).then(()=>setCustom(prev=>prev===spec?null:prev));
  }
  const music=scene.kind==='music'||(scene.kind==='custom_leds'&&scene.animation==='music_reactive')||Object.values(config?.device_overrides??{}).some(o=>o.effect_override?.kind==='music'||(o.effect_override?.kind==='custom_leds'&&o.effect_override.animation==='music_reactive'));
  const ambient=scene.kind==='ambient_screen'||Object.values(config?.device_overrides??{}).some(o=>o.effect_override?.kind==='ambient_screen');
  useEffect(()=>{
    if(desktop)return;
    const frame=previewFrames.current;
    frame.offset+=performance.now()/1000*(frame.rate-globals.speed);
    frame.rate=globals.speed;
  },[desktop,globals.speed]);
  useEffect(()=>{
    if(!desktop||(tab!=='home'&&tab!=='canvas'))return;
    let active=true,timer:number;
    async function sync(){
      try {
        if(!document.hidden){
          const sent=performance.now();
          const data=await invoke<Omit<Preview,'offset'>&{t:number}>('get_preview');
          if(active){
            const rate=data.rate??1;
            previewFrames.current={...data,rate,offset:data.t-rate*(performance.now()+sent)/2000};
          }
        }
      }catch(err){if(active)setError(String(err))}
      finally { if(active)timer=window.setTimeout(sync,music?33:ambient?66:250); }
    }
    void sync();
    return ()=>{active=false;clearTimeout(timer)};
  },[desktop,tab,ambient,music]);
  function overrideDevice(dev:ChannelMapping,patch:Record<string,unknown>){
    if(dev.locked)return;
    const key=channelKey(dev);
    const spec=patch.effect_override as Effect|undefined;
    if(spec?.kind==='custom_leds'&&!spec.per_led_colors.length){
      patch={...patch,effect_override:{kind:'custom_leds',per_led_colors:Array(dev.led_count).fill(globals.primary)}};
    }
    if(spec?.kind==='breathing_halo')patch={...patch,effect_override:{...spec,primary:globals.primary,secondary:globals.secondary}};
    const merge=(old:HaloConfig['device_overrides'])=>({...old,[key]:{...old?.[key],...patch}});
    if(!desktop){setDemoOverrides(merge);return}
    setConfig(prev=>prev?{...prev,device_overrides:merge(prev.device_overrides)}:prev);
    void persist('set_device_override',{key,override:patch});
  }
  function diagram(dev:ChannelMapping,large=false,onCanvasPalette=false){
    const devOv=(desktop?config?.device_overrides:demoOverrides)?.[channelKey(dev)];
    return <LedPreview dev={dev} frames={previewFrames} globals={globals} scene={scene} override={devOv} large={large} onCanvasPalette={onCanvasPalette}
        paint={large&&!dev.locked?colors=>{
          const cur=devOv?.effect_override?.kind==='custom_leds'?devOv.effect_override:scene.kind==='custom_leds'?scene:effects.custom_leds;
          overrideDevice(dev,{effect_override:{...cur,kind:'custom_leds',per_led_colors:colors},color_override:null});
        }:undefined} enabled={lightsOn&&dev.enabled&&(!desktop||!dev.requires_pawnio||pawnIo.user_opted_in||pawnIo.driver_installed)}/>;
  }

  function setSyncMode(dev: ChannelMapping, mode: DeviceSyncMode) {
    if (dev.locked || syncMode(dev) === mode) return;
    if (!desktop) { preview({...dev, sync_mode: mode}); return; }
    void persist('set_device_override', {key: channelKey(dev), override: {sync_mode: mode}});
  }
  const [wizardTarget, setWizardTarget] = useState<ChannelMapping | null>(null);
  const [calibratingLeds, setCalibratingLeds] = useState<number | null>(null);

  const [pawnIo, setPawnIo] = useState<PawnIoStatus>({
    user_opted_in: false,
    driver_installed: false,
    state: 'unavailable',
    detail: 'Checking PawnIO service…',
    winget_command: 'winget install --id namazso.PawnIO --exact',
    official_url: 'https://github.com/namazso/PawnIO.Setup/releases/latest',
  });
  const [pawnModules, setPawnModules] = useState<{
    ready: boolean;
    dir: string;
    missing: string[];
  } | null>(null);
  const [pawnModulesBusy, setPawnModulesBusy] = useState(false);
  const [conflicts, setConflicts] = useState<ConflictItem[]>(desktop ? [] : [
    {
      id: 'gigabyte_gcc',
      display_name: 'Gigabyte Control Center (GCC)',
      matched_process: 'gcc.exe',
      severity: 'medium_hid_override',
      note: 'May also control your motherboard lighting.',
    },
    {
      id: 'msi_center',
      display_name: 'MSI Center / Mystic Light',
      matched_process: 'ledkeeper2.exe',
      severity: 'high_smbus_risk',
      note: 'May also control your graphics card lighting.',
    },
  ]);

  useEffect(() => {
    if (!desktop || tab !== 'hardware' || !config) return;
    let active = true;
    let timer: number;
    async function refresh() {
      try {
        const [status, modules] = await Promise.all([
          invoke<PawnIoStatus>('get_pawnio_status'),
          invoke<{ ready: boolean; dir: string; missing: string[] }>('get_pawnio_modules'),
        ]);
        if (active) {
          setPawnIo(status);
          setPawnModules(modules);
          void invoke<string[]>('ram_diagnostics').then(v=>{if(active)setRamDiag(v)}).catch(()=>{});
          void invoke<string[]>('gpu_diagnostics').then(v=>{if(active)setGpuDiag(v)}).catch(()=>{});
          void invoke<string|null>('lighting_error').then(v=>{if(active)setDiagError(v)}).catch(()=>{});
        }
      } catch (e) {
        if (active) setError(String(e));
      } finally {
        if (active) timer = window.setTimeout(refresh, 5000);
      }
    }
    void refresh();
    return () => { active = false; window.clearTimeout(timer); };
  }, [desktop, tab, config]);

  const editingGlobals = React.useRef(false);
  const globalsTimer = React.useRef<number | undefined>(undefined);

  const [room,setRoom]=useState<RoomConfig>({strips:[],groups:[]});
  const roomTimer=React.useRef<number>();
  const pendingRoom=React.useRef<RoomConfig>();
  function saveRoom(next:RoomConfig,drag=false){
    pendingRoom.current=next;
    setRoom(next);
    function flush(){
      roomTimer.current=undefined;
      const latest=pendingRoom.current;
      if(!latest)return;
      void persist('set_room',{room:latest}).then(ok=>{
        if(pendingRoom.current!==latest)return;
        pendingRoom.current=undefined;
        if(!ok)setReload(n=>n+1);
      });
    }
    if(!drag){clearTimeout(roomTimer.current);flush()}
    else roomTimer.current??=window.setTimeout(flush,145);
  }
  const bluetooth=useBluetooth(desktop&&!!config,tab==='home'||tab==='bluetooth',room,saveRoom,invoke);
  function manageLight(address:string,hidden?:boolean){
    // Serialize any trailing slider edit before the single-light mutation.
    const base=pendingRoom.current??room;
    if(roomTimer.current!==undefined){
      clearTimeout(roomTimer.current);
      roomTimer.current=undefined;
      void persist('set_room',{room:base});
    }
    const remove=hidden===undefined;
    const next=remove?forgetLight(base,address):updateLights(base,[address],{hidden,connect:false});
    pendingRoom.current=next;
    setRoom(next);
    void persist(remove?'remove_ble_light':'set_ble_hidden',{address,hidden}).then(ok=>{
      if(pendingRoom.current!==next)return;
      pendingRoom.current=undefined;
      if(!ok)setReload(n=>n+1);
    });
  }
  function applyConfig(next: HaloConfig) {
    if(!pendingRoom.current)setRoom(next.room??{strips:[],groups:[]});
    configRef.current = next;
    setConfig(next);
    if(next.active_profile)setSelectedBuiltin(null);
    setCustom(null);
    setEffect(next.active_effect.kind==='static_color'?'solid_color':next.active_effect.kind);

    if(editingGlobals.current)return;
    setGlobals(g => {
      const brightness = next.brightness ?? g.brightness;
      const speed = next.speed ?? g.speed;
      const primary = next.primary_color ?? g.primary;
      const secondary = next.secondary_color ?? g.secondary;
      const same =
        brightness === g.brightness &&
        speed === g.speed &&
        primary.r === g.primary.r &&
        primary.g === g.primary.g &&
        primary.b === g.primary.b &&
        secondary.r === g.secondary.r &&
        secondary.g === g.secondary.g &&
        secondary.b === g.secondary.b;
      return same ? g : { brightness, speed, primary, secondary };
    });
    setPawnIo(prev => ({ ...prev, user_opted_in: next.pawnio_opt_in }));
  }

  useEffect(() => {
    if (!desktop) return;
    let active = true;
    setConfig(null);
    setError('');
    async function load() {
      try {
        // Load settings independently: a failed hardware probe or conflict scan
        // must not hide every device, nor prevent accessing recovery settings.
        const next=await invoke<HaloConfig>('load_config');
        if(!active)return;
        applyConfig(next);
        if(!next.active_profile&&next.primary_color&&next.secondary_color){
          setSelectedBuiltin(matchBuiltin({effect:next.active_effect,primary_color:next.primary_color,secondary_color:next.secondary_color},
            PRESET_CATALOG.map(p=>altered[p.name]??p),deletedBuiltins,localStorage.getItem('halo.activeBuiltin')));
        }
        if(!next.onboarding_completed)setSetup(true);
        const [found, channels, status, lights, factory] = await Promise.all([
          invoke<DetectedConflict[]>('get_conflicts').catch(()=>[]),
          readChannels().catch(err=>{if(active)setError('Hardware discovery: '+String(err));return []}),
          invoke<PawnIoStatus>('get_pawnio_status',{optedIn:next.pawnio_opt_in}).catch(()=>null),
          invoke<boolean>('lights_on').catch(()=>true),
          invoke<SceneProfile[]>('factory_profiles').catch(()=>[]),
        ]);
        if(!active)return;
        if(!checkedStartup.current){
          const on=await invoke<boolean>('dynamic_lighting').catch(()=>false);
          if(!active)return;
          checkedStartup.current=true;
          setLighting(on);
          setPrompt(!next.suppress_startup_conflict_prompt&&(on||found.some(c=>next.conflict_policies?.[c.rule.id]!=='ignore')));
        }
        setFactoryProfiles(factory);
        setDevices(channels);
        setLightsOn(lights);
        if(status)setPawnIo(status);
        refreshTray();
        setConflicts(found.map(item => ({ ...item.rule, matched_process: item.matched_process, policy: ({pause_and_take_over:'pause',yield_device:'yield',ignore:'ignore'} as const)[next.conflict_policies?.[item.rule.id] as 'pause_and_take_over'|'yield_device'|'ignore'] })));
      } catch (err) {
        if (active) setError(String(err));
      }
    }
    void load();
    void tauriInvoke<boolean>('is_admin').then(setAdmin).catch(()=>setAdmin(false));
    void tauriInvoke<boolean>('get_autostart')
      .then(setAutostart)
      .catch(() => {});
    return () => { active = false; };
  }, [desktop, reload]);

  const mutations=React.useRef(Promise.resolve(true));
  const generation=React.useRef(0);
  const pendingPaint=React.useRef(new Map<string,number>());
  const pendingCal=React.useRef(new Map<string,number>());
  const pendingScene=React.useRef(0);
  const channelsDirty=React.useRef(false);
  function persist(command:string,args:Record<string,unknown>){
    const id=++generation.current;
    const override=args.override as {effect_override?:Effect;sync_mode?:DeviceSyncMode}|undefined;
    const paint=override?.effect_override?.kind==='custom_leds';
    const isCalCmd=command==='set_device_calibration';
    const isSceneCmd=['apply_quick_preset','apply_profile','set_active_effect','set_globals'].includes(command);
    const updatesChannels=[
      'update_channel_mapping','set_device_locked','set_device_hidden','reset_device_defaults',
      'reset_device_layout','reset_layout','reset_all_defaults','set_experimental_devices',
      'set_pawnio_opt_in','rediscover_devices','save_config','conflict_policy','import_profile',
      'set_network_devices','complete_onboarding','set_health_option',
    ].includes(command)||(command==='set_device_override'&&Boolean(override?.sync_mode));
    const key=String(args.key);
    if(paint)pendingPaint.current.set(key,id);
    else pendingPaint.current.clear();
    if(isCalCmd)pendingCal.current.set(key,id);
    else pendingCal.current.clear();
    if(isSceneCmd)pendingScene.current=id;
    if(updatesChannels||(command==='import_settings'&&args.settings))channelsDirty.current=true;
    const next=mutations.current.catch(()=>false).then(async()=>{
      // Collapse rapid scene/preset/brush/calibration bursts so only the latest state hits the daemon.
      const newer=pendingPaint.current.get(key);
      if(paint&&newer&&newer>id)return true;
      const newerCal=pendingCal.current.get(key);
      if(isCalCmd&&newerCal&&newerCal>id)return true;
      if(isSceneCmd&&pendingScene.current>id)return true;
      if(!configRef.current)return false;
      if(!paint&&!isSceneCmd&&!isCalCmd)setBusy(true);
      setError('');
      try{
        const updated=await invoke<HaloConfig>(command,args);
        if(id!==generation.current)return true;
        const channels=channelsDirty.current?await readChannels().catch(err=>{setError('Settings saved, but hardware refresh failed: '+String(err));return null}):null;
        if(id!==generation.current)return true;
        applyConfig(updated);
        if(channels){
          channelsDirty.current=false;
          setDevices(channels);
        }
        return true;
      }catch(err){
        if(id===generation.current)setError(String(err));
        if(paint&&id===generation.current) {
          const stored=await invoke<HaloConfig>('load_config').catch(()=>null);
          if(stored&&id===generation.current)applyConfig(stored);
        }
        return false;
      }finally{
        if(!paint&&!isSceneCmd&&!isCalCmd)setBusy(false);
      }
    });
    mutations.current=next;
    return next;
  }

  function changeCalibration(key: string, next: ColorCalibrationSpec | null) {
    const clean = next && !isIdentityCalibration(next) ? normalizeCalibration(next) : null;
    if (!desktop) {
      setDemoCalibrations((prev) => {
        const copy = { ...prev };
        if (clean) copy[key] = clean;
        else delete copy[key];
        try { localStorage.setItem('halo.demoCalibrations', JSON.stringify(copy)); } catch {}
        return copy;
      });
      return;
    }
    setConfig((prev) => {
      if (!prev) return prev;
      const copy = { ...(prev.color_calibrations ?? {}) };
      if (clean) copy[key] = clean;
      else delete copy[key];
      return { ...prev, color_calibrations: copy };
    });
    void persist('set_device_calibration', { key, calibration: clean });
  }

  function previewCalibrationColor(color: { r: number; g: number; b: number } | null) {
    if (!desktop) return;
    void invoke(color ? 'start_calibration_test' : 'stop_calibration_test', color ? { color } : {}).catch(() => {});
  }

  useEffect(() => {
    if (!desktop || !editingGlobals.current) return;
    window.clearTimeout(globalsTimer.current);
    globalsTimer.current = window.setTimeout(() => {
      editingGlobals.current=false;
      void persist('set_globals', {
        brightness: globals.brightness,
        speed: globals.speed,
        primary: globals.primary,
        secondary: globals.secondary,
      });
    }, 130);
    return () => window.clearTimeout(globalsTimer.current);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [globals, desktop]);

  function selectEffect(kind:EffectKind){
    setSelectedBuiltin(null);
    if(kind==='custom_leds'){
      if(scene.kind==='custom_leds')return;
      changeScene({kind:'custom_leds',per_led_colors:[globals.primary,globals.secondary],animation:'static',motion:'auto',speed:1,sensitivity:1});
      return;
    }
    const spec=effects[kind];
    changeScene(spec.kind==='breathing_halo'?{...spec,primary:globals.primary,secondary:globals.secondary}:spec);
  }
  function applyQuick(profile:SceneProfile){
    clearTimeout(globalsTimer.current);
    editingGlobals.current=false;
    setSelectedBuiltin(profile.name);
    localStorage.setItem('halo.activeBuiltin',profile.name);
    playUiSound('scene_apply', uiSounds);
    setGlobals({primary:profile.primary_color,secondary:profile.secondary_color,brightness:profile.brightness,speed:profile.speed});
    setEffect(profile.effect.kind==='static_color'?'solid_color':profile.effect.kind);
    setCustom(profile.effect);
    if(!desktop){
      setDemoActiveProfile(null);
      return;
    }
    setConfig(prev=>prev?{
      ...prev,
      active_profile:undefined,
      active_effect:profile.effect,
      brightness:profile.brightness,
      speed:profile.speed,
      primary_color:profile.primary_color,
      secondary_color:profile.secondary_color,
    }:prev);
    void persist('apply_quick_preset',{profile});
  }
  function setStartup(enabled:boolean){
    setAutostart(enabled);
    void tauriInvoke('set_autostart',{enabled}).catch(err=>{setAutostart(!enabled);setError(String(err))});
  }
  async function applyProfile(name: string) {
    clearTimeout(globalsTimer.current);
    editingGlobals.current=false;
    setSelectedBuiltin(null);
    const list = desktop ? (configRef.current?.profiles ?? []) : demoProfiles;
    const found = list.find(p => p.name === name);
    if (found) {
      setGlobals({
        primary: found.primary_color,
        secondary: found.secondary_color,
        brightness: found.brightness,
        speed: found.speed,
      });
      setEffect(found.effect.kind === 'static_color' ? 'solid_color' : found.effect.kind);
      setCustom(found.effect);
      if (desktop) {
        setConfig(prev => prev ? {
          ...prev,
          active_profile: found.name,
          active_effect: found.effect,
          brightness: found.brightness,
          speed: found.speed,
          primary_color: found.primary_color,
          secondary_color: found.secondary_color,
        } : prev);
      } else {
        setDemoActiveProfile(found.name);
      }
      playUiSound('scene_apply', uiSounds);
    }
    if (!desktop) return;
    if (await persist('apply_profile', { name })) {
      if (!found) playUiSound('scene_apply', uiSounds);
      refreshTray();
    }
  }

  async function saveProfile(name:string) {
    const clean = name.trim();
    if (!clean) return false;
    if(PRESET_CATALOG.some(p=>p.name.toLowerCase()===clean.toLowerCase())){setError('Choose a custom name that is different from a default preset.');return false}
    const profile: SceneProfile = {
      name: clean,
      effect: scene,
      brightness: globals.brightness,
      speed: globals.speed,
      primary_color: globals.primary,
      secondary_color: globals.secondary,
    };
    if (!desktop) {
      setDemoProfiles(prev => [...prev.filter(p => p.name.toLowerCase() !== clean.toLowerCase()), profile]);
      setSelectedBuiltin(null);
      setDemoActiveProfile(clean);
      playUiSound('preset_save', uiSounds);
      return true;
    }
    if (await persist('save_profile', { profile })) {
      playUiSound('preset_save', uiSounds);
      refreshTray();
      return true;
    }
    return false;
  }

  async function deleteProfileByName(name: string): Promise<boolean> {
    if (!desktop) {
      setDemoProfiles(prev => prev.filter(p => p.name.toLowerCase() !== name.toLowerCase()));
      if (demoActiveProfile?.toLowerCase() === name.toLowerCase()) setDemoActiveProfile(null);
      playUiSound('primary_action', uiSounds);
      return true;
    }
    if (await persist('delete_profile', { name })) {
      refreshTray();
      playUiSound('primary_action', uiSounds);
      return true;
    }
    return false;
  }

  async function deleteActiveProfile() {
    const active = desktop ? config?.active_profile : demoActiveProfile;
    if (active) await deleteProfileByName(active);
  }

  function handlePinPreset(name: string) {
    const next = pinPresetName(pins, name);
    setPins(next);
    savePins(next);
  }

  function handleUnpinPreset(name: string) {
    const next = unpinPresetName(pins, name);
    setPins(next);
    savePins(next);
  }

  async function handleDeletePreset(name: string, source: 'builtin' | 'custom'): Promise<'ok' | 'blocked' | 'failed'> {

    if (source === 'custom') {
      const ok = await deleteProfileByName(name);
      if (!ok) return 'failed';
    }
    const res = removeDeletedPreset(pins, deletedBuiltins, name, source);

    setPins(res.pins);
    savePins(res.pins);
    if (source === 'builtin') {
      if(selectedBuiltin===name)setSelectedBuiltin(null);
      setDeletedBuiltins(res.deletedBuiltins);
      saveDeletedBuiltins(res.deletedBuiltins);
    }
    return 'ok';
  }

  async function saveCustomized(profile:SceneProfile,source:'builtin'|'custom'){
    if(source==='builtin'){const next={...altered};const original=PRESET_CATALOG.find(p=>p.name===profile.name);if(original&&JSON.stringify(original)===JSON.stringify(profile))delete next[profile.name];else next[profile.name]=profile;setAltered(next);saveAltered(next);applyQuick(profile);return true}
    if(!desktop){setDemoProfiles(list=>list.map(p=>p.name===profile.name?profile:p));applyQuick(profile);setDemoActiveProfile(profile.name);setSelectedBuiltin(null);return true}
    const ok=await persist('save_and_apply_profile',{profile});if(ok){setSelectedBuiltin(null);refreshTray()}return ok;
  }
  function editActivePalette(next:PaletteProfile){
    clearTimeout(globalsTimer.current);editingGlobals.current=false;
    const candidate=desktop?config?.active_profile:demoActiveProfile;
    const customProfile=(desktop?config?.profiles:demoProfiles)?.find(p=>p.name===candidate);
    const name=selectedBuiltin??(customProfile?.effect.kind===next.effect.kind &&
      !factoryProfiles.some(p=>JSON.stringify(p)===JSON.stringify(customProfile)) ? candidate : null);
    const existing=selectedBuiltin?(altered[selectedBuiltin]??PRESET_CATALOG.find(p=>p.name===selectedBuiltin)):(desktop?config?.profiles:demoProfiles)?.find(p=>p.name===name);
    const active:SceneProfile={name:name??'',...next,brightness:globals.brightness,speed:globals.speed};
    setGlobals(g=>({...g,primary:next.primary_color,secondary:next.secondary_color}));
    setEffect(next.effect.kind==='static_color'?'solid_color':next.effect.kind);setCustom(next.effect);
    if(selectedBuiltin&&existing){
      setAltered(prev=>{const updated={...prev,[selectedBuiltin]:active};saveAltered(updated);return updated});
      if(desktop)void persist('apply_quick_preset',{profile:active});return;
    }
    if(name&&existing){
      if(!desktop){setDemoProfiles(prev=>prev.map(p=>p.name===name?active:p));return;}
      setConfig(prev=>prev?{...prev,active_effect:next.effect,primary_color:next.primary_color,secondary_color:next.secondary_color,profiles:(prev.profiles??[]).map(p=>p.name===name?active:p)}:prev);
      void persist('save_and_apply_profile',{profile:active}).then(ok=>{if(ok)refreshTray()});return;
    }
    if(desktop)void persist('apply_quick_preset',{profile:active});
  }
  function resetAltered(name:string){const next={...altered};delete next[name];setAltered(next);saveAltered(next);const original=PRESET_CATALOG.find(p=>p.name===name);if(original&&selectedBuiltin===name)applyQuick(original)}
  async function exportData(selected:Section[]){
    if(!selected.length)throw Error('Select at least one category.');
    await mutations.current;
    const data:Record<string,unknown>={format:TRANSFER_FORMAT,created_at:new Date().toISOString()};
    const raw=desktop?await invoke<Record<string,unknown>>('export_settings'):{profiles:demoProfiles,color_calibrations:demoCalibrations,settings:{room,active_effect:scene,primary_color:globals.primary,secondary_color:globals.secondary,brightness:globals.brightness,speed:globals.speed,device_overrides:demoOverrides}};
    for(const id of selected){
      if(id==='altered')data.altered=altered;
      else if(id==='preferences')data.preferences=Object.fromEntries([...PREF_KEYS,...Array.from({length:localStorage.length},(_,i)=>localStorage.key(i)??'').filter(k=>k.startsWith('halo.canvas.'))].map(k=>[k,localStorage.getItem(k)]));
      else data[id]=raw[id];
    }
    if(selected.includes('preferences'))data.preferences={...(data.preferences as object),autostart};
    data.complete=selected.length===5;
    const path=await downloadJson('halo-iro-'+(data.complete?'backup':'export')+'-'+new Date().toISOString().slice(0,10),data);
    setProfileStatus('Saved '+selected.length+' categories to '+path);
  }
  async function importData(data:any){
    if(!data||typeof data!=='object'||Array.isArray(data))throw Error('Invalid import file.');
    if(data.format==='halo-iro-profile-v1'){const profile=validateProfile(data.profile);if(PRESET_CATALOG.some(p=>p.name.toLowerCase()===profile.name.toLowerCase()))profile.name+=' (shared)';data={format:TRANSFER_FORMAT,profiles:[profile]}}
    if(data.format!==TRANSFER_FORMAT)throw Error('Unsupported file format. Choose a halo-iro settings or profile JSON file.');
    const profiles=data.profiles===undefined?undefined:(Array.isArray(data.profiles)?data.profiles.map(validateProfile):(()=>{throw Error('Invalid preset list')})());
    const nextAltered=data.altered===undefined?undefined:validateAltered(data.altered);
    const prefs=data.preferences;
    if(prefs!==undefined&&(!prefs||typeof prefs!=='object'||Array.isArray(prefs)))throw Error('Invalid preferences.');
    const cal=data.color_calibrations;
    if(cal!==undefined&&(!cal||typeof cal!=='object'||Array.isArray(cal)||Object.values(cal).some((v:any)=>!v||['r','g','b'].some(k=>typeof v[k]!=='number'||!Number.isFinite(v[k])||v[k]<0||v[k]>1))))throw Error('Invalid color calibration values.');
    if(!profiles&&!nextAltered&&!prefs&&cal===undefined&&data.settings===undefined)throw Error('No supported settings in this file.');
    await mutations.current;
    if(desktop){
      if(profiles||cal!==undefined||data.settings!==undefined){
        const ok=await persist('import_settings',{profiles:profiles??null,color_calibrations:cal??null,settings:data.settings??null,replace:data.complete===true});
        if(!ok)throw Error('Settings were not imported. Review the hardware or file error and retry.');
        refreshTray();
      }
    }else{
      if(profiles)setDemoProfiles(prev=>[...(data.complete?[]:prev.filter(p=>!profiles.some((i:SceneProfile)=>i.name.toLowerCase()===p.name.toLowerCase()))),...profiles]);
      if(cal!==undefined){const next={...(data.complete?{}:demoCalibrations),...cal};setDemoCalibrations(next);localStorage.setItem('halo.demoCalibrations',JSON.stringify(next))}
      if(data.settings){const v=data.settings;if(v.room)setRoom(v.room);if(v.active_effect)setCustom(v.active_effect);if(v.primary_color&&v.secondary_color)setGlobals(g=>({...g,primary:v.primary_color,secondary:v.secondary_color,brightness:v.brightness??g.brightness,speed:v.speed??g.speed}));if(v.device_overrides)setDemoOverrides(v.device_overrides)}
    }
    if(nextAltered){const next={...(data.complete?{}:altered),...nextAltered};setAltered(next);saveAltered(next)}
    if(data.settings)setSelectedBuiltin(null);
    if(prefs){
      for(const key of Object.keys(prefs).filter(k=>PREF_KEYS.includes(k)||k.startsWith('halo.canvas.'))){const value=prefs[key];if(typeof value==='string')localStorage.setItem(key,value);else if(value===null)localStorage.removeItem(key)}
      setPins(loadSavedPins());setDeletedBuiltins(loadDeletedBuiltins());setTheme(loadSavedTheme());setUiSounds(loadUiSoundsEnabled());
      if(desktop&&typeof prefs.autostart==='boolean')setStartup(prefs.autostart);
    }
    setProfileStatus('Import complete. Matching presets and calibrations were updated.');
    if(prefs)setTab('hardware');
  }
  function handleRestoreBuiltins() {
    setDeletedBuiltins([]);
    saveDeletedBuiltins([]);
  }

  useEffect(() => {
    let active = true;
    const reduced = typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    if (desktop) {
      void tauriInvoke<boolean>('should_skip_launch_intro')
        .then(skip => {
          if (active && skip) setShowSplash(false);
        })
        .catch(() => {});
    }
    const wordmarkTimer = reduced ? undefined : window.setTimeout(() => {
      if (active) setSplashWordmark(true);
    }, 320);
    const beatTimer = window.setTimeout(() => {
      if (active) setSplashBeatDone(true);
    }, reduced ? 200 : 860);
    return () => {
      active = false;
      if (wordmarkTimer !== undefined) window.clearTimeout(wordmarkTimer);
      window.clearTimeout(beatTimer);
    };
  }, [desktop]);

  useEffect(() => {
    if (!showSplash) return;
    const failsafe = window.setTimeout(() => setShowSplash(false), 3000);
    return () => window.clearTimeout(failsafe);
  }, [showSplash]);

  useEffect(() => {
    if (!showSplash || !splashBeatDone) return;
    if (!desktop || config !== null || error !== '') {
      setShowSplash(false);
    }
  }, [showSplash, splashBeatDone, desktop, config, error]);

  useEffect(() => {
    saveTheme(theme);
    document.documentElement.dataset.theme = theme;
    document.documentElement.classList.toggle('dark', isDarkTheme(theme));
  }, [theme]);

  useEffect(() => {
    saveUiSoundsEnabled(uiSounds);
  }, [uiSounds]);

  useEffect(() => {
    if (desktop) return;
    try {
      localStorage.setItem('halo.demoProfiles', JSON.stringify(demoProfiles));
      if (demoActiveProfile) localStorage.setItem('halo.demoActiveProfile', demoActiveProfile);
      else localStorage.removeItem('halo.demoActiveProfile');
    } catch {}
  }, [desktop, demoProfiles, demoActiveProfile]);

  useEffect(() => {
    if (!appearanceOpen) return;
    const onPointer = (e: PointerEvent) => {
      if (!appearanceRef.current?.contains(e.target as Node)) setAppearanceOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setAppearanceOpen(false);
    };
    document.addEventListener('pointerdown', onPointer);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('pointerdown', onPointer);
      document.removeEventListener('keydown', onKey);
    };
  }, [appearanceOpen]);

  async function identify(channel: ChannelMapping) {
    setSelectedKey(channelKey(channel));
    try {
      if (desktop) await invoke('start_identify', { deviceId: channel.device_id, channelIndex: channel.channel_index });
      setWizardTarget(channel);
    } catch (err) { setError(String(err)); }
  }

  async function closeWizard() {
    try { if (desktop) await invoke('stop_identify'); }
    catch (err) { setError(String(err)); }
    setCalibratingLeds(null);
    setWizardTarget(null);
  }

  function calibrate(count: number | null) {
    setCalibratingLeds(count);
    if (desktop && count !== null && wizardTarget) {
      void invoke('set_calibrate_led_count', { deviceId: wizardTarget.device_id,
        channelIndex: wizardTarget.channel_index, count }).catch(err => setError(String(err)));
    }
  }

  const [lightsOn,setLightsOn]=useState(true);
  const [setup,setSetup]=useState(false);
  const [layoutStart]=useState(INITIAL_DEVICES);
  const spotlightQueue=React.useRef(Promise.resolve());
  const clearTimer=React.useRef<number>();
  const spotKey=React.useRef('');
  const countTimer=React.useRef<number>();
  function queueSpot(action:()=>Promise<unknown>){
    if(!desktop)return;
    spotlightQueue.current=spotlightQueue.current.then(action).then(()=>{}).catch(e=>setError(String(e)));
  }
  function spotlight(d?:ChannelMapping){
    clearTimeout(clearTimer.current);clearTimeout(countTimer.current);
    spotKey.current=d?channelKey(d):'';
    queueSpot(()=>d?invoke('identify_channel',{channel_id:channelKey(d)}):invoke('stop_identify'));
  }
  function liveCount(d:ChannelMapping,n:number){
    if(spotKey.current!==channelKey(d))spotlight(d);
    const send=()=>queueSpot(()=>invoke('set_calibrate_led_count',{deviceId:d.device_id,channelIndex:d.channel_index,count:n}));
    if(setup)send();
    else {
      clearTimeout(countTimer.current);
      countTimer.current=window.setTimeout(send,45);
    }
    if(!setup){clearTimeout(clearTimer.current);clearTimer.current=window.setTimeout(()=>spotlight(),1800)}
  }
  const [installStep,setInstallStep]=useState('');
  async function configureRam(enable:boolean){
    if(!desktop) return true;
    if(!enable) {
      setError('');
      return !config?.pawnio_opt_in || persist('set_pawnio_opt_in',{enabled:false});
    }
    try {
      setInstallStep('Enabling hardware control…');
      if(!await persist('set_pawnio_opt_in',{enabled:true}))return false;
      let status=await invoke<PawnIoStatus>('get_pawnio_status');
      if(status.state==='not_installed'){
        setInstallStep('Waiting for the PawnIO installer. Approve the Windows prompt.');
        await invoke('install_pawnio');
        for(let i=0;i<90 && ['not_installed','service_stopped','registered'].includes(status.state);i++){
          await new Promise(resolve=>window.setTimeout(resolve,1500));
          status=await invoke<PawnIoStatus>('get_pawnio_status');
        }
      }
      setPawnIo(status);
      if(status.state!=='running')throw new Error(status.detail+' Check the installation or retry from Settings.');
      setInstallStep('Checking signed SMBus modules…');
      await invoke('fetch_pawnio_modules');
      const modules=await invoke<{ready:boolean;dir:string;missing:string[]}>('get_pawnio_modules');
      setPawnModules(modules);
      if(!modules.ready)throw new Error('Missing modules: '+modules.missing.join(', '));
      setInstallStep('Scanning for RGB RAM…');
      return await persist('set_pawnio_opt_in',{enabled:true});
    } catch(err) { setError(String(err));return false; }
    finally {setInstallStep('');}
  }
  function openSetup(){setSetup(true)}
  function closeSetup(){spotlight();setSetup(false)}
  async function finishSetup(){
    spotlight();
    await spotlightQueue.current;
    if(!desktop||await persist('complete_onboarding',{})){setSetup(false);setTab('home')}
  }
  function lockDevice(d:ChannelMapping,locked=!d.locked){
    if(desktop)void persist('set_device_locked',{channel_id:channelKey(d),locked});
    else preview({...d,locked});
  }
  function hideDevice(d:ChannelMapping,hidden:boolean){
    if(hidden&&d.locked)return;
    spotlight();
    if(desktop)void persist('set_device_hidden',{channel_id:channelKey(d),hidden});
    else preview({...d,hidden});
  }
  function resetDefaults(d:ChannelMapping){
    if(d.locked)return;
    spotlight();
    if(desktop) void persist('reset_device_defaults',{channel_id:channelKey(d)});
    else {
      setDemoOverrides(prev=>{const next={...prev};delete next[channelKey(d)];return next});
      preview(INITIAL_DEVICES.find(i=>channelKey(i)===channelKey(d))??d);
    }
  }
  async function resetAll(){
    window.clearTimeout(globalsTimer.current);
    editingGlobals.current=false;
    spotlight();
    await spotlightQueue.current;
    if(await persist('reset_all_defaults',{rerun_setup:rerunSetup})){
      setSelectedKey('');setOverlay(null);setSelectedBuiltin(null);
      setAltered({});saveAltered({});setDeletedBuiltins([]);saveDeletedBuiltins([]);
      localStorage.removeItem('halo.activeBuiltin');
      setTab(rerunSetup?'canvas':'home');setSetup(rerunSetup);setReload(n=>n+1);
    }
    resetDialog.current?.close();
  }
  function resetLayout(){
    if(desktop)void persist('reset_layout',{});
    else setDevices(prev=>prev.map((d,i)=>({...d,position:layoutStart[i].position,scale:1,rotation_deg:0})));
  }
  async function togglePower(){
    try{
      const next = desktop ? await invoke<boolean>('toggle') : !lightsOn;
      setLightsOn(next);
      playUiSound('primary_action', uiSounds);
    }catch(e){setError(String(e))}
  }
  useEffect(()=>{
    if(!desktop)return;
    const unsubscribe=listen<HaloConfig|boolean>('lighting-changed',({payload})=>{
      if(typeof payload==='boolean')setLightsOn(payload);else {setSelectedBuiltin(null);applyConfig(payload)}
    });
    return ()=>{void unsubscribe.then(stop=>stop());};
  },[desktop]);
  useEffect(()=>{
    if(!desktop)return;
    const unsubscribe=listen<{status:string;available?:boolean}>('update-available',({payload})=>{
      if(payload.available)setUpdateOffer({status:payload.status});
    });
    return ()=>{void unsubscribe.then(stop=>stop());};
  },[desktop]);
  async function installUpdate(){
    setUpdating(true);
    try{
      await tauriInvoke('check_updates',{install:true,automatic:false});
    }catch(e){
      setError(String(e));
      setUpdating(false);
    }
  }
  const activeConflicts=conflicts.filter(c=>c.policy!=='ignore').length;
  const [lighting,setLighting]=useState(false);
  const [prompt,setPrompt]=useState(false);
  const [closing,setClosing]=useState(false);
  const [healthIssue,setHealthIssue]=useState('');
  const checkedStartup=React.useRef(false);
  const healthDialog=React.useRef<HTMLDialogElement>(null);
  function option(name:string,enabled:boolean){void persist('set_health_option',{name,enabled})}
  async function recheck(){
    try{setLighting(await invoke<boolean>('dynamic_lighting'))}catch(e){setHealthIssue(String(e))}
  }
  async function forceClose(){
    setClosing(true);
    try{
      const issues=await invoke<string[]>('force_close_conflicts');
      setHealthIssue(issues.join(' '));
      const found=await invoke<DetectedConflict[]>('get_conflicts');
      setConflicts(found.map(item=>({...item.rule,matched_process:item.matched_process,policy:conflicts.find(c=>c.id===item.rule.id)?.policy})));
      setDevices(await readChannels());
    }catch(e){setHealthIssue(String(e))}finally{setClosing(false)}
  }
  const showHealth=prompt&&!setup&&(activeConflicts>0||lighting||!!healthIssue);
  useEffect(()=>{
    const dialog=healthDialog.current;
    if(showHealth&&!dialog?.open)dialog?.showModal();
    if(!showHealth&&dialog?.open)dialog.close();
  },[showHealth]);
  const healthControls=config&&<>
    {activeConflicts>0&&<div className="health-section">
      <strong>{conflicts.filter(c=>c.policy!=='ignore').map(c=>c.display_name).join(', ')}</strong>
      <p>These apps can block lighting control. Save your work before closing them. This also stops their lighting services.</p>
      <button className="hi-action hi-primary" disabled={busy||closing} onClick={()=>void forceClose()}>{closing?'Closing and rescanning...':'Force Close'}</button>
    </div>}
    {(!showHealth||activeConflicts>0)&&<label className="health-option"><span>Auto-kill conflicting apps<small>Close detected lighting apps and services at startup.</small></span><input type="checkbox" disabled={busy||closing} checked={!!config.auto_kill_conflicts} onChange={e=>option('auto_kill_conflicts',e.target.checked)}/></label>}
    {(!showHealth||lighting)&&<div className="health-section">
      <strong>Windows Dynamic Lighting</strong>
      {lighting&&<p>Turn off “Use Dynamic Lighting on my devices” under Personalization so Windows doesn't override your colors.</p>}
      <div className="flex flex-wrap gap-2"><button className="hi-action" onClick={()=>void invoke('open_lighting_settings').catch(e=>setHealthIssue(String(e)))}>Windows Settings</button><button className="hi-action" onClick={()=>void recheck()}>Re-check</button></div>
    </div>}
    {healthIssue&&<p role="alert">{healthIssue}</p>}
  </>;
  useEffect(()=>{
    if(!desktop||!config)return;
    let live=true;
    async function updateConflicts(){
      if(document.hidden)return;
      try{
        const found=await invoke<DetectedConflict[]>('get_conflicts');
        if(live)setConflicts(found.map(item=>({...item.rule,matched_process:item.matched_process,
          policy:({pause_and_take_over:'pause',yield_device:'yield',ignore:'ignore'} as const)[config?.conflict_policies?.[item.rule.id] as 'pause_and_take_over'|'yield_device'|'ignore']})));
      }catch(e){if(live)setError(String(e))}
    }
    if(tab==='hardware')void updateConflicts();
    const timer=window.setInterval(updateConflicts,15000);
    return ()=>{live=false;clearInterval(timer)};
  },[desktop,tab,!!config,JSON.stringify(config?.conflict_policies)]);
  const panel={
    devices:visible,selected,
    config:desktop?(config?{...config,profiles:(config.profiles??[]).filter(p=>!factoryProfiles.some(d=>JSON.stringify(p)===JSON.stringify(d)))}:null):{
      ...config,
      device_overrides:demoOverrides,
      profiles:demoProfiles,
      active_profile:demoActiveProfile,
      primary_color:globals.primary,
      secondary_color:globals.secondary,
      brightness:globals.brightness,
      speed:globals.speed,
      active_effect:scene,
    } as HaloConfig,
    busy,resetDefaults,save:saveTransform,mode:setSyncMode,spotlight,
    select:(d:ChannelMapping)=>setSelectedKey(channelKey(d)),
    identify:(d:ChannelMapping)=>{spotlight();void spotlightQueue.current.then(()=>identify(d))},
    lock:lockDevice,
    hide:(d:ChannelMapping)=>hideDevice(d,true),calibrate:liveCount,
    override:overrideDevice
  };

  if (showSplash) {
    const splashCanYield = !desktop || config !== null || error !== '';
    return (
      <main
        className="min-h-screen w-full hi-splash flex flex-col items-center justify-center gap-5 px-6 select-none"
        onClick={() => { if (splashCanYield) setShowSplash(false); }}
      >
        <div className="hi-splash-mark">
          <HaloEmblem size={82} animated />
        </div>
        <h1
          className="hi-splash-wordmark font-display text-4xl font-light lowercase"
          data-visible={splashWordmark}
          style={{ letterSpacing: '0.09em' }}
        >
          halo<span className="font-extralight opacity-60 mx-[0.05em]">-</span>iro
        </h1>
      </main>
    );
  }

  const activeTheme = THEMES.find(t => t.id === theme) ?? THEMES[0];

  return (
    <AppearanceProvider value={{ theme, uiSounds }}>
    <PresetActionsProvider altered={altered} pins={pins} deleted={deletedBuiltins} pin={handlePinPreset} unpin={handleUnpinPreset} remove={handleDeletePreset} restore={handleRestoreBuiltins} save={saveCustomized} reset={resetAltered} notify={setProfileStatus}>
    <div className="h-dvh w-full flex flex-col overflow-hidden app-bg" onContextMenu={e=>{if(!(e.target instanceof HTMLInputElement||e.target instanceof HTMLTextAreaElement))e.preventDefault()}}>
      {/* Header */}
      <header className="hi-header"><div className="header-inner">
        <div className="flex items-center gap-2.5" title={desktop ? 'halo-iro v1.0' : 'halo-iro v1.0 · Preview'}>
          <HaloEmblem size={28} />
          <span
            className="font-display text-lg font-light lowercase"
            style={{ letterSpacing: '0.08em' }}
          >
            halo<span className="font-extralight opacity-60 mx-[0.04em]">-</span>iro
          </span>
        </div>

        <nav aria-label="Main navigation">
          {[
            { id:'home',label:'Home',icon:HomeIcon },
            { id:'canvas',label:'2D Canvas',icon:Sparkles },
            { id:'calibration',label:'Color Calibration',icon:Contrast },
            { id:'bluetooth',label:'Bluetooth',icon:Bluetooth },
            { id:'hardware',label:'Settings',icon:Settings2 },
            { id:'about',label:'About',icon:Info },
          ].map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              aria-current={id===tab?"page":undefined} onClick={() => {setTab(id as Page);window.scrollTo(0,0)}}
              className="inline-flex items-center gap-2 font-medium"
            >
              <Icon className="w-4 h-4" strokeWidth={1.5} />
              {label}
              {id==='hardware'&&activeConflicts>0&&<span role="img" aria-label={activeConflicts+' active conflicts'} className="conflict-dot"/>}
            </button>
          ))}
        </nav>
        <div className="header-tools">
          <div className="appearance-menu" ref={appearanceRef}>
            <button
              type="button"
              className="appearance-trigger"
              aria-expanded={appearanceOpen}
              aria-haspopup="dialog"
              onClick={() => setAppearanceOpen(open => !open)}
              title={`Theme: ${activeTheme.name}`}
            >
              <Palette className="w-4 h-4 shrink-0" strokeWidth={1.5} />
              <span className="appearance-label">Appearance</span>
              <ChevronDown className="w-4 h-4 opacity-70 shrink-0" strokeWidth={1.5} />
            </button>
            {appearanceOpen && (
              <div className="appearance-pop" role="dialog" aria-label="Appearance settings">
                <div className="appearance-section">
                  <div className="appearance-heading">Theme</div>
                  <div className="appearance-theme-list" role="radiogroup" aria-label="Color theme">
                    {THEMES.map(t => (
                      <button
                        key={t.id}
                        type="button"
                        className="appearance-choice"
                        aria-pressed={theme === t.id}
                        onClick={() => setTheme(t.id)}
                      >
                        <span className="theme-swatches" aria-hidden="true">
                          {t.swatches.map(hex => <i key={hex} style={{ background: hex }} />)}
                        </span>
                        <span className="min-w-0 flex-1">
                          <span className="block font-medium leading-tight">{t.name}</span>
                          <span className="block text-xs opacity-75">{t.role}</span>
                        </span>
                        {theme === t.id && <Check className="w-4 h-4 shrink-0" strokeWidth={2} />}
                      </button>
                    ))}
                  </div>
                </div>
              </div>
            )}
          </div>
        </div>
      </div></header>

      <main className="workspace flex-1 min-h-0 flex flex-col overflow-y-auto overflow-x-hidden">
        {desktop && updateOffer && <aside role="status" className="frosted-panel rounded-xl p-4 mb-4 text-sm">
          {updateOffer.status} Lighting restarts with the app.
          <button type="button" className="ml-2 underline" disabled={updating} onClick={()=>void installUpdate()}>{updating ? 'Installing…' : 'Update and restart'}</button>
          <button type="button" className="ml-2 underline" disabled={updating} onClick={()=>setUpdateOffer(null)}>Later</button>
        </aside>}
        {desktop && admin===false && <aside role="status" className="frosted-panel rounded-xl p-4 mb-4 text-sm">
          Running in standard mode. Administrator access is needed for DDR4/DDR5 RAM and PawnIO hardware control - keyboards, mice, and USB ARGB headers still work without it.
          <button type="button" className="ml-2 underline" onClick={()=>void restartAdmin()}>Restart as Administrator</button>
        </aside>}
        {lamps.length>0 && <aside className="frosted-panel p-3 rounded-lg text-sm">Windows Dynamic Lighting controls access to {lamps.join(', ')}. <button className="underline" onClick={()=>void invoke('open_lighting_settings').catch(e=>setError(String(e)))}>Open lighting settings</button></aside>}
        {profileStatus && <div role="status" className="frosted-panel p-2 mb-3 text-sm">{profileStatus} <button className="underline ml-2" onClick={()=>setProfileStatus(null)}>Dismiss</button></div>}
        {error && <div role="alert" className="frosted-panel mb-4 rounded-lg p-3 text-sm">
          {error} <button className="underline" onClick={() => { setWizardTarget(null); setReload(n => n + 1); }}>Reload</button>
        </div>}
        {desktop && !config && !error && <p role="status">Loading settings and hardware status…</p>}
        {tab==='home'&&(!desktop||config)&&<Home
          panel={panel} diagram={diagram} studio={d=>{setTab('canvas');openStudio(d)}}
          desktop={desktop} room={room} bluetooth={bluetooth} saveRoom={saveRoom}
          themeId={theme} onTheme={setTheme} on={lightsOn} toggle={togglePower}
          brightness={globals.brightness} dim={brightness=>{editingGlobals.current=true;setGlobals(g=>({...g,brightness}))}}
          paletteProfile={{effect:scene,primary_color:globals.primary,secondary_color:globals.secondary}} editPalette={editActivePalette}
          effect={effect} change={selectEffect} startup={autostart} setStartup={setStartup}
          handoff={enabled=>void persist('set_keep_hardware_animating_on_quit',{enabled})}
          go={page=>{setTab(page);window.scrollTo(0,0)}}
          pins={pins} deletedBuiltins={deletedBuiltins} selectedBuiltin={selectedBuiltin}
          onPin={handlePinPreset} onUnpin={handleUnpinPreset} onDeletePreset={handleDeletePreset}
          onRestoreBuiltins={handleRestoreBuiltins}
          quick={applyQuick} load={applyProfile} save={saveProfile}/>}
        {tab==='bluetooth'&&!desktop&&<p className="hi-note mb-3">Bluetooth scanning is available in the Windows app.</p>}
        {tab==='bluetooth'&&(!desktop||config)&&<BluetoothStudio desktop={desktop} room={room} save={saveRoom} invoke={invoke} bluetooth={bluetooth}
          remove={address=>manageLight(address)} hide={address=>manageLight(address,true)}/>}
        {tab==='canvas'&&<SpatialCanvas panel={panel} room={room} saveRoom={saveRoom} diagram={diagram}
          frames={previewFrames} enabled={lightsOn} globals={globals} scene={scene} selectEffect={selectEffect}
          change={changeScene} editPalette={editActivePalette} adjust={patch=>{editingGlobals.current=true;setGlobals(g=>({...g,...patch}))}}
          desktop={desktop} load={applyProfile} quick={applyQuick} save={saveProfile} remove={deleteActiveProfile}
          pins={pins} deletedBuiltins={deletedBuiltins} selectedBuiltin={selectedBuiltin}
          onPin={handlePinPreset} onUnpin={handleUnpinPreset} onDeletePreset={handleDeletePreset}
          onRestoreBuiltins={handleRestoreBuiltins}
          reset={resetLayout} studio={openStudio} menu={(key,x,y)=>setOverlay({kind:'menu',key,x,y})}/>}
        {tab==='calibration'&&(!desktop||config)&&<><div className="flex justify-end mb-2"><button className="hi-action" onClick={()=>{setCalibrationOnly(true);setTransferOpen(true)}}>Import / export calibration</button></div><ColorCalibration
          devices={devices}
          room={room}
          calibrations={(desktop?config?.color_calibrations:demoCalibrations)??{}}
          pawnIoReady={!desktop||pawnIo.user_opted_in||pawnIo.driver_installed}
          desktop={desktop}
          busy={busy}
          selectedKey={calibrationKey}
          onSelectKey={setCalibrationKey}
          onChangeCalibration={changeCalibration}
          onPreviewTestColor={previewCalibrationColor}
        /></>}
        {tab==='about'&&<About desktop={desktop}/>}
        {tab==='hardware'&&<div className="settings-page">
          <div className="flex items-center justify-between gap-3">
            <h1 className="hi-title">Settings</h1>
            <span className="hi-hint-dot" title="Shortcuts: Ctrl+Alt+L toggles lighting · Ctrl+Alt+P cycles saved profiles">
              <Info size={14} strokeWidth={1.5}/>
            </span>
          </div>
          <div className="settings-layout">
          <div className="settings-col">
            <section className="settings-card frosted-panel">
              <h2><Palette strokeWidth={1.5}/>Appearance &amp; Startup</h2>
              <div className="theme-picker" role="radiogroup" aria-label="Appearance theme">
                {THEMES.map(t => (
                  <button key={t.id} type="button" className="theme-choice" aria-pressed={theme === t.id}
                    onClick={() => setTheme(t.id)}>
                    <span className="theme-swatches" aria-hidden="true">
                      {t.swatches.map(hex => <i key={hex} style={{ background: hex }} />)}
                    </span>
                    <span className="min-w-0">
                      <strong className="block text-sm font-medium leading-tight">{t.name}</strong>
                      <small className="block text-xs opacity-75">{t.role}</small>
                    </span>
                  </button>
                ))}
              </div>
              <label className="flex items-center justify-between gap-3 cursor-pointer" title="Subtle audio tones for saving presets and applying scenes. Sliders, hover, painting, and startup stay silent.">
                <span className="flex items-center gap-2">
                  {uiSounds ? <Volume2 size={16} strokeWidth={1.5} /> : <VolumeX size={16} strokeWidth={1.5} />}
                  <span>
                    <span className="block">UI sounds</span>
                    <small className="block">Subtle chimes for saving presets and applying scenes</small>
                  </span>
                </span>
                <input type="checkbox" checked={uiSounds} onChange={e => setUiSounds(e.target.checked)} />
              </label>
              {desktop && config && <label className="flex items-center justify-between gap-3 cursor-pointer" title="When quitting from tray, supported hardware switches to an autonomous animation while painted and Static Only devices hold still.">
                <span>Keep hardware animating on quit</span>
                <input type="checkbox" checked={config.keep_hardware_animating_on_quit??true} disabled={busy}
                  onChange={e=>void persist('set_keep_hardware_animating_on_quit',{enabled:e.target.checked})}/>
              </label>}
              {desktop && config && <label className="flex items-center justify-between gap-3 cursor-pointer" title="Needed for DDR4/DDR5 RAM control. Minimized startup always skips the prompt.">
                <span>Ask for Administrator access at launch</span>
                <input type="checkbox" checked={config.prompt_admin_on_launch} disabled={busy} onChange={e=>void persist('set_prompt_admin',{enabled:e.target.checked})}/>
              </label>}
              {desktop && (
                <label className="flex items-center justify-between gap-3 cursor-pointer" title="Launches minimized to the system tray at Windows sign-in (HKCU Run key, no admin required).">
                  <span className="flex items-center gap-2">
                    Start with Windows
                    {autostart && <CheckCircle2 className="w-4 h-4 opacity-80" strokeWidth={1.5} />}
                  </span>
                  <input type="checkbox" checked={autostart} disabled={busy} onChange={e=>setStartup(e.target.checked)} />
                </label>
              )}
            </section>

            {desktop && config && <UpdateSettings config={config} busy={busy} persist={persist}/>}

            {desktop && config && (
              <details className="settings-card settings-collapse frosted-panel">
                <summary className="settings-summary">
                  <span>Network &amp; Smart Lights</span>
                  <span className="summary-meta">{(config.network_devices ?? []).length} added</span>
                  <ChevronDown size={15} className="chevron"/>
                </summary>
                <div className="settings-collapse-body">
                  <div className="flex items-center justify-between gap-2 text-xs">
                    {lanScanNote ? <span className="opacity-75">{lanScanNote}</span> : <span className="opacity-60">WLED, DDP, E1.31, LIFX, Wiz, Govee, Yeelight, Hue</span>}
                    <button type="button" disabled={busy || scanningLan} className="hi-action"
                      onClick={async () => {
                        setScanningLan(true);
                        setLanScanNote(null);
                        try {
                          const found = await invoke<NetworkLightTarget[]>('discover_network_lights');
                          const existing = config.network_devices ?? [];
                          const seen = new Set(existing.map(v => `${v.protocol}::${v.host}`));
                          const fresh = found.filter(v => !seen.has(`${v.protocol}::${v.host}`));
                          if (fresh.length > 0) {
                            await persist('set_network_devices', { devices: [...existing, ...fresh] });
                            setLanScanNote(`Added ${fresh.length} light${fresh.length === 1 ? '' : 's'}`);
                          } else {
                            setLanScanNote(found.length > 0 ? 'All LAN lights already listed' : 'No LAN lights replied');
                          }
                        } catch (err) {
                          setLanScanNote(String(err));
                        } finally {
                          setScanningLan(false);
                        }
                      }}>
                      {scanningLan ? 'Scanning LAN…' : 'Scan LAN'}
                    </button>
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2 text-xs">
                    <input type="text" placeholder="Name" value={netDraft.name}
                      onChange={e=>setNetDraft({...netDraft, name: e.target.value})}
                      className="rounded-lg bg-[var(--field)] px-2.5 py-1.5"/>
                    <select value={netDraft.protocol}
                      onChange={e=>setNetDraft({...netDraft, protocol: e.target.value as NetworkLightProtocol})}
                      className="rounded-lg bg-[var(--field)] px-2.5 py-1.5">
                      <option value="wled_drgb">WLED DRGB (21324)</option>
                      <option value="wled_warls">WLED WARLS (21324)</option>
                      <option value="ddp">DDP (4048)</option>
                      <option value="e131_sacn">sACN / E1.31 (5568)</option>
                      <option value="lifx">LIFX LAN (56700)</option>
                      <option value="philips_wiz">Philips Wiz (38899)</option>
                      <option value="govee">Govee LAN (4003)</option>
                      <option value="yeelight">Yeelight (55443)</option>
                      <option value="elgato_light">Elgato Light (9123)</option>
                      <option value="nanoleaf">Nanoleaf (16021)</option>
                      <option value="philips_hue">Philips Hue (80)</option>
                      <option value="kasa_smart">TP-Link Kasa (9999)</option>
                    </select>
                    <input type="text" placeholder="Host / IP" value={netDraft.host}
                      onChange={e=>setNetDraft({...netDraft, host: e.target.value})}
                      className="rounded-lg bg-[var(--field)] px-2.5 py-1.5"/>
                    <input type="number" min={1} max={490} placeholder="LEDs" value={netDraft.led_count}
                      onChange={e=>setNetDraft({...netDraft, led_count: Math.max(1, Number(e.target.value)||1)})}
                      className="rounded-lg bg-[var(--field)] px-2.5 py-1.5"/>
                    <input type="text" placeholder="Token (opt.)" value={netDraft.token}
                      onChange={e=>setNetDraft({...netDraft, token: e.target.value})}
                      className="rounded-lg bg-[var(--field)] px-2.5 py-1.5"/>
                    <button type="button" disabled={busy || !netDraft.host.trim()}
                      onClick={() => {
                        const entry: NetworkLightTarget = {
                          id: `${netDraft.protocol}-${Date.now()}`,
                          name: netDraft.name.trim() || netDraft.host.trim(),
                          protocol: netDraft.protocol,
                          host: netDraft.host.trim(),
                          led_count: netDraft.led_count,
                          universe: netDraft.universe,
                          token: netDraft.token.trim() || null,
                          enabled: true,
                        };
                        const next = [...(config.network_devices ?? []), entry];
                        setNetDraft({ name: '', protocol: netDraft.protocol, host: '', led_count: 30, universe: 1, token: '' });
                        void persist('set_network_devices', { devices: next });
                      }}
                      className="hi-action hi-primary">
                      Add Light
                    </button>
                  </div>
                  {(config.network_devices ?? []).length > 0 && (
                    <div className="space-y-1.5 pt-1">
                      {(config.network_devices ?? []).map((t) => (
                        <div key={t.id} className="flex items-center justify-between gap-2 text-xs rounded-lg px-3 py-1.5 bg-[var(--field)]">
                          <label className="flex items-center gap-2 cursor-pointer">
                            <input type="checkbox" checked={t.enabled} disabled={busy}
                              onChange={e => {
                                const next = (config.network_devices ?? []).map(v => v.id === t.id ? { ...v, enabled: e.target.checked } : v);
                                void persist('set_network_devices', { devices: next });
                              }}/>
                            <span className="font-medium">{t.name}</span>
                            <span className="font-mono opacity-70">{t.protocol} · {t.host}</span>
                          </label>
                          <button type="button" disabled={busy}
                            onClick={() => {
                              const next = (config.network_devices ?? []).filter(v => v.id !== t.id);
                              void persist('set_network_devices', { devices: next });
                            }}
                            className="text-red-500 hover:underline">Remove</button>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </details>
            )}

            <details className="settings-card settings-collapse frosted-panel">
              <summary className="settings-summary">
                <span className="flex items-center gap-2.5"><Activity size={17}/>Diagnostics &amp; Reset</span>
                <span className="summary-meta">{diagError ? 'Issue logged' : 'Inspect'}</span>
                <ChevronDown size={15} className="chevron"/>
              </summary>
              <div className="settings-collapse-body">
                {desktop && (()=>{
                  const isQualifiedGpu=(line:string)=>line.includes(' qualified:');
                  const isQualifiedRam=(line:string)=>/^Slot \d+:|detected|qualified/i.test(line)&&!/locked|skip|fail|missing|error|no /i.test(line);
                  const gpuQualified=gpuDiag.filter(isQualifiedGpu);
                  const gpuSkipped=gpuDiag.filter(line=>!isQualifiedGpu(line));
                  const ramQualified=ramDiag.filter(isQualifiedRam);
                  const ramSkipped=ramDiag.filter(line=>!isQualifiedRam(line));
                  const unmatchedHid=hid.filter(h=>!devices.some(d=>{
                    if(d.device_id.startsWith('virtual::'))return false;
                    const pair=h.vendor_hex.slice(2)+'-'+h.product_hex.slice(2);
                    const idLower=d.device_id.toLowerCase();
                    return idLower.includes(h.path.toLowerCase()) ||
                      (pair==='352d-2383'&&idLower==='drunkdeer-a75') ||
                      (pair==='048d-5711'&&idLower==='gigabyte-ite-5711') ||
                      (pair==='2516-01b5'&&idLower==='intel-arc-a770-le') ||
                      idLower==='board-'+pair ||
                      idLower.startsWith('board-'+pair+'-') ||
                      idLower.startsWith('qmk-via-'+pair) ||
                      idLower.startsWith('qmk-keychron-'+pair) ||
                      idLower.startsWith('hid-'+pair);
                  }));
                  return <>
                    <details className="p-2.5 rounded-lg bg-[var(--field)]" open={gpuQualified.length>0||ramQualified.length>0}>
                      <summary className="text-xs font-medium">Qualified &amp; Detected Hardware</summary>
                      {gpuQualified.length>0 && <div className="mt-2 space-y-1">
                        <div className="text-xs font-medium opacity-80">GPU Controllers</div>
                        <ul>{gpuQualified.map((line,i)=><li key={i} className="text-xs font-mono opacity-80">{line}</li>)}</ul>
                      </div>}
                      {ramQualified.length>0 && <div className="mt-2 space-y-1">
                        <div className="text-xs font-medium opacity-80">RAM Controllers</div>
                        <ul>{ramQualified.map((line,i)=><li key={i} className="text-xs font-mono opacity-80">{line}</li>)}</ul>
                      </div>}
                      {gpuQualified.length===0 && ramQualified.length===0 && <p className="mt-2 text-xs opacity-70">No GPU or SMBus RAM controllers qualified yet.</p>}
                    </details>
                    <details className="p-2.5 rounded-lg bg-[var(--field)]">
                      <summary className="text-xs font-medium">Unsupported &amp; Skipped Devices</summary>
                      {ramSkipped.length>0 && <div className="mt-2 text-xs">RAM detection<ul>{ramSkipped.map(line=><li key={line}>{line}</li>)}</ul></div>}
                      {gpuSkipped.length>0 && <div className="mt-2 space-y-1">
                        <div className="text-xs font-medium opacity-80">Skipped GPU Probes</div>
                        <ul>{gpuSkipped.map((line,i)=><li key={i} className="text-xs font-mono opacity-80">{line}</li>)}</ul>
                      </div>}
                      {diagError && <div className="mt-2 text-xs font-mono text-red-500 dark:text-red-300">Active Write Error: {diagError}</div>}
                      <ul>{unmatchedHid.map(h=><li key={h.path} className="text-xs">{h.product_name || h.known_lighting_family || 'HID collection'}{h.is_webhid_peripheral?' (WebHID · Static Only)':''} · {h.vendor_hex}:{h.product_hex} · MI {h.interface_number}</li>)}</ul>
                      <button className="underline text-xs mt-2" onClick={()=>void invoke<string>('export_report').then(setExportPath).catch(e=>setError(String(e)))}>Export hardware-report.json</button>
                      {exportPath && <p role="status" className="text-xs mt-1">Saved to {exportPath}</p>}
                    </details>
                  </>;
                })()}
                {desktop && <button className="hi-action" disabled={busy||!config}
                  onClick={()=>{setRerunSetup(false);if(resetDialog.current&&!resetDialog.current.open)resetDialog.current.showModal()}}>Reset all settings</button>}
              </div>
            </details>
          </div>

          <div className="settings-col">
            <details className="settings-card settings-collapse frosted-panel" open>
              <summary className="settings-summary">
                <span className="flex items-center gap-2.5"><Cpu size={17}/>Hardware &amp; PawnIO</span>
                <span className="summary-meta">{pawnIo.driver_installed ? 'Driver ready' : 'Setup'}</span>
                <ChevronDown size={15} className="chevron"/>
              </summary>
              <div className="settings-collapse-body">
                {config && <label className="health-option"><span>Extended Hardware Engine<small>Look for additional devices after the built-in drivers finish.</small></span><input type="checkbox" disabled={busy} checked={config.extended_engine??true} onChange={e=>option("extended_engine",e.target.checked)}/></label>}
<button className="hi-action" onClick={openSetup}>Guided Device Setup</button>
                <label className="flex items-start gap-3 p-3 rounded-xl bg-[var(--field)] cursor-pointer" title="Requires administrator access. Uses signed modules and shares the global SMBus lock.">
                  <input type="checkbox" checked={pawnIo.user_opted_in} disabled={desktop && (!config || busy)}
                    onChange={(e) => {
                      const enabled = e.target.checked;
                      if (desktop) void persist('set_pawnio_opt_in', { enabled });
                      else setPawnIo(prev => ({ ...prev, user_opted_in: enabled }));
                    }}
                    className="mt-0.5 rounded" />
                  <span className="text-sm font-medium flex items-center gap-2">
                    Enable RAM lighting with PawnIO
                    {pawnIo.user_opted_in && <CheckCircle2 className="w-3.5 h-3.5 text-emerald-600" />}
                  </span>
                </label>
                {desktop && config && (
                  <div className="flex flex-wrap items-center gap-2">
                    <span role="status" title={pawnIo.detail} className={`hi-status-badge ${pawnIo.driver_installed ? 'success' : 'danger'}`}>
                      Driver: {pawnIo.driver_installed ? 'Installed' : 'Missing'}
                    </span>
                    <span role="status" title={pawnModules?.dir} className={`hi-status-badge ${pawnModules === null ? '' : pawnModules.ready ? 'success' : 'warn'}`}>
                      Modules: {pawnModules === null ? 'Checking…' : pawnModules.ready ? 'Ready' : `Missing (${pawnModules.missing.join(', ')})`}
                    </span>
                    {pawnIo.user_opted_in && pawnIo.state === 'not_installed' && <button type="button" className="hi-action hi-primary" onClick={() => void invoke('install_pawnio').catch(e => setError(String(e)))}>Install PawnIO</button>}
                    {pawnModules !== null && !pawnModules.ready && (
                      <button type="button" className="hi-action hi-primary" disabled={pawnModulesBusy || busy}
                        onClick={() => { setPawnModulesBusy(true); void invoke('fetch_pawnio_modules').then(() => { const m = invoke<{ ready: boolean; dir: string; missing: string[] }>('get_pawnio_modules'); void m.then(mm => { if (mm.ready) setPawnModules(mm); }); return m; }).catch(e => setError(String(e))).finally(() => setPawnModulesBusy(false)); }}>
                        {pawnModulesBusy ? 'Downloading…' : 'Download modules'}
                      </button>
                    )}
                  </div>
                )}
                {desktop && config && <label className="flex items-center justify-between gap-3 cursor-pointer" title="Try additional controller revisions, QMK/VIA keyboards, and compatible RAM modules.">
                  <span className="text-sm">Experimental / unverified devices</span>
                  <input type="checkbox" checked={config.experimental_devices??true} disabled={busy}
                    onChange={e=>void persist('set_experimental_devices',{enabled:e.target.checked})}/>
                </label>}
                {desktop && config && <label className="flex items-center justify-between gap-3 cursor-pointer" title="Expose controllers to local SDK clients on 127.0.0.1:6742.">
                  <span className="text-sm">Local lighting SDK (127.0.0.1:6742)</span>
                  <input type="checkbox" checked={config.openrgb_sdk_server??false} disabled={busy}
                    onChange={e=>void persist('set_openrgb_sdk',{enabled:e.target.checked})}/>
                </label>}
              </div>
            </details>
            <details className="settings-card settings-collapse frosted-panel" open>
              <summary className="settings-summary">
                <span className="flex items-center gap-2.5"><ShieldAlert size={17}/>Smart Conflict Guard</span>
                <span className="summary-meta">{activeConflicts > 0 ? `${activeConflicts} active` : 'Clear'}</span>
                <ChevronDown size={15} className="chevron"/>
              </summary>
              <div className="settings-collapse-body">
                {desktop&&config&&<>
                  {healthControls}
                  <label className="health-option">Show startup conflict &amp; Dynamic Lighting prompt<input type="checkbox" disabled={busy} checked={!config.suppress_startup_conflict_prompt} onChange={e=>option('suppress_startup_conflict_prompt',!e.target.checked)}/></label>
                </>}
                {desktop && config && conflicts.length === 0 && <p className="hi-note">No matching competing RGB processes detected.</p>}
                {conflicts.map((item) => (
                  <div key={item.id} className="rounded-lg p-3 bg-[var(--field)] flex flex-col gap-2.5">
                    <div>
                      <div className="text-sm font-medium">{item.display_name}</div>
                      <div className="text-xs font-mono opacity-70">{item.matched_process} · {item.note}</div>
                      {desktop && <select aria-label="Device to yield or reclaim" value={pairs[item.id]??''} onChange={e=>setPairs({...pairs,[item.id]:e.target.value})} className="mt-2"><option value="">Select USB device</option>{[...new Map(hid.map(d=>[d.vendor_hex.slice(2)+':'+d.product_hex.slice(2),d])).entries()].map(([pair,d])=><option key={pair} value={pair}>{d.product_name||'USB device'} · {pair}</option>)}</select>}
                    </div>
                    <div className="flex items-center gap-2 flex-wrap">
                      {([['pause', 'Pause & Take Over'], ['yield', 'Yield Device'], ['ignore', 'Ignore']] as const).map(([policy, text]) => (
                        <button key={policy} disabled={busy || (desktop && policy==='yield' && !pairs[item.id])}
                          onClick={async () => {
                            if(desktop && !(await persist('conflict_policy',{id:item.id,policy:{pause:'pause_and_take_over',yield:'yield_device',ignore:'ignore'}[policy],pair:pairs[item.id]||null})))return;
                            setConflicts(prev=>prev.map(c=>c.id===item.id?{...c,policy}:c));
                          }}
                          className="hi-action" aria-pressed={item.policy === policy}>
                          {text}
                        </button>
                      ))}
                    </div>
                  </div>
                ))}
              </div>
            </details>

            <details className="settings-card settings-collapse frosted-panel">
              <summary className="settings-summary">
                <span className="flex items-center gap-2.5"><EyeOff size={17}/>Hidden Devices</span>
                <span className="summary-meta">{devices.filter(d=>d.hidden).length + room.strips.filter(s=>s.hidden).length} hidden</span>
                <ChevronDown size={15} className="chevron"/>
              </summary>
              <div className="settings-collapse-body">
                {!devices.some(d=>d.hidden)&&!room.strips.some(s=>s.hidden)&&<p className="hi-note">No hidden devices.</p>}
                {devices.filter(d=>d.hidden).map(d=><div className="flex justify-between items-center text-sm gap-2" key={channelKey(d)}><DeviceIcon device={d}/><span className="flex-1 truncate">{label(d)}</span>
                  <button className="hi-action" onClick={()=>hideDevice(d,false)}>Restore</button></div>)}
                {room.strips.filter(s=>s.hidden).map(s=><div key={s.address} className="flex gap-2 items-center text-sm">
                  <Bluetooth size={17}/><span className="truncate flex-1">{s.name||s.address}</span>
                  <button className="hi-action" onClick={()=>manageLight(s.address,false)}>Restore</button>
                </div>)}
              </div>
            </details>

            <details className="settings-card settings-collapse frosted-panel" open>
              <summary className="settings-summary"><span>Import, export &amp; backup</span><ChevronDown size={15} className="chevron"/></summary>
              <div className="settings-collapse-body">
                <p className="hi-note">Share presets or keep a local backup of your settings. Factory defaults are excluded.</p>
                <button className="hi-action hi-primary" onClick={()=>{setCalibrationOnly(false);setTransferOpen(true)}}>Manage import / export</button>
                {desktop&&<label className="hi-action cursor-pointer">Import legacy .orp<input type="file" accept=".orp" className="hidden" onChange={e=>{const file=e.target.files?.[0];e.target.value='';if(file)void file.text().then(content=>persist('import_profile',{content,name:file.name.replace(/\.orp$/i,''),apply:true})).catch(e=>setError(String(e)))}}/></label>}
                {desktop&&<button className="hi-action" disabled={busy} onClick={()=>void persist('rediscover_devices',{}).then(ok=>{if(ok)setProfileStatus('Hardware scan complete.')})}>Rescan hardware</button>}
              </div>
            </details>
          </div>
        </div>
        </div>}
      </main>

      <TransferPanel open={transferOpen} calibrationOnly={calibrationOnly} busy={busy} close={()=>setTransferOpen(false)} onExport={exportData} onImport={importData}/>
      <dialog ref={healthDialog} className="hi-dialog health-dialog" aria-labelledby="health-title" onClose={()=>setPrompt(false)}>
        <h2 id="health-title" className="font-display text-xl">Check your lighting controls</h2>
        {healthControls}
        <div className="flex items-center justify-between gap-3">
          <label><input type="checkbox" checked={!!config?.suppress_startup_conflict_prompt} disabled={busy} onChange={e=>option('suppress_startup_conflict_prompt',e.target.checked)}/> Don't show this again</label>
          <button className="hi-action" onClick={()=>setPrompt(false)}>Continue</button>
        </div>
      </dialog>
      <dialog ref={resetDialog} className="hi-dialog" style={{maxWidth:460}} aria-labelledby="reset-heading"
        onCancel={e=>{if(busy)e.preventDefault()}}>
        <h2 id="reset-heading" className="font-display text-xl">Reset all settings?</h2>
        <p className="text-sm leading-relaxed my-4">This removes custom profiles, schedules, device settings and layouts. All devices will be visible again. RAM access will be turned off. This cannot be undone.</p>
        <label className="flex gap-2 items-center text-sm">
          <input type="checkbox" checked={rerunSetup} disabled={busy} onChange={e=>setRerunSetup(e.target.checked)}/>
          Guided Device Setup
        </label>
        <div className="flex justify-end gap-3 mt-6">
          <button className="hi-action" disabled={busy} onClick={()=>resetDialog.current?.close()}>Cancel</button>
          <button className="hi-action text-rose-700" disabled={busy} onClick={()=>void resetAll()}>Reset all settings</button>
        </div>
      </dialog>
      {editing && overlay && (overlay.kind==='menu'?
        <CardMenu p={panel} d={editing} x={overlay.x} y={overlay.y} close={()=>setOverlay(null)}
          open={rename=>openStudio(editing,rename)} reset={()=>resetDevice(editing)}/>:
        <DeviceStudio hardware={editing.hardware_capable && config && <label className="hardware-picker">Hardware Effect<select value={config.gpu_modes?.[channelKey(editing)]??""} disabled={busy||editing.locked} onChange={e=>void persist("set_gpu_mode",{key:channelKey(editing),mode:e.target.value||null})}><option value="">Live Canvas Sync</option>{["Rainbow","Gradient","Whirling","Breathing","Stacking"].map(name=><option key={name} value={name.toLowerCase()}>{name}</option>)}</select></label>} key={overlay.key} d={editing} p={panel} rename={overlay.kind==='rename'} error={error} close={()=>setOverlay(null)}>
          {diagram(editing,true)}
        </DeviceStudio>)}
      {setup && <SetupWizard offerRam={desktop&&!config?.pawnio_opt_in} admin={admin===true} restart={restartAdmin} installStep={installStep} configureRam={configureRam} panel={panel} close={closeSetup} finish={()=>void finishSetup()} error={error}/>}
      {wizardTarget && (
        <IdentifyWizardModal
          target={wizardTarget}
          onClose={() => void closeWizard()}
          onCalibratePreview={calibrate}
          onSave={async (updated) => {
            if (desktop) {
              const original = { scale: 1, rotation_deg: 0, ...updated };
              if (await persist('update_channel_mapping', {
                mapping: { ...original, sync_mode: config?.mappings[channelKey(updated)]?.sync_mode, nickname: updated.nickname, template: updated.template,
                  led_count: updated.led_count, led_count_calibrated: updated.resizable || false, mirrored_copies: updated.mirrored_copies },
              })) await closeWizard();
              return;
            }
            setDevices((prev) =>
              prev.map((d) =>
                d.device_id === updated.device_id && d.channel_index === updated.channel_index
                  ? updated
                  : d
              )
            );
            setWizardTarget(null);
          }}
        />
      )}
    </div>
    </PresetActionsProvider>
    </AppearanceProvider>
  );
}
export default App;
