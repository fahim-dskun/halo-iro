import React,{useEffect,useMemo,useRef,useState} from 'react';
import {ArrowUpRight,ChevronDown,Cpu,Layers3,Grid3X3,Info,Link2,Lock,Maximize,Minus,Monitor,Paintbrush,Plus,RotateCcw,RotateCw,MoveDiagonal2,Save,Split,Unlock,Palette} from 'lucide-react';
import {shape} from './hardware';
import {CustomModeControls,Inspector,effectLabels,keyOf,label,type Props as Panel} from './DevicePanel';
import {StripNode} from './Room';
import {onCanvas,updateLights,type RoomConfig} from '../room';
import {sample,usesColorControls,type Globals} from '../effects';
import {effects,type Color,type Effect,type SceneProfile} from '../settings';
import {gradient} from '../painting';
import type {ChannelMapping as Channel, EffectKind} from '../types';
import {clamp, clampFocus, type Point} from './canvasBounds';
import {isPresetPinned, partitionPresets, PRESET_CATALOG, presetPreviewStyle} from '../presets';
import {DeletePresetDialog, MinimalPinIcon, PresetRow} from './PresetControls';
import {usePresetActions} from './PresetActions';
import {independentEffect,setPaletteColor,type PaletteProfile} from '../effectPalette';
import {PaletteSwatches} from './PaletteSwatches';
import type {Preview} from './LedPreview';
import {
  defaultTabsForChannels,
  detachDeviceToTab,
  isPeripheralDevice,
  mergeTabs,
  reconcileTabs,
  setTabIndependent,
  toggleTabLock,
  type CanvasTab,
} from '../canvasGroups';

type Props={
  panel:Panel;room:RoomConfig;saveRoom:(r:RoomConfig)=>void;diagram:(d:Channel,large?:boolean,onCanvasPalette?:boolean)=>React.ReactNode;
  frames:React.MutableRefObject<Preview>;enabled:boolean;globals:Globals;scene:Effect;
  selectEffect:(k:EffectKind)=>void;change:(e:Effect)=>void;adjust:(patch:Partial<Globals>)=>void;editPalette:(profile:PaletteProfile)=>void;
  desktop:boolean;load:(n:string)=>Promise<void>;quick:(preset:SceneProfile)=>void;save:(n:string)=>Promise<boolean>;remove:()=>Promise<void>;
  pins:string[];deletedBuiltins:string[];selectedBuiltin:string|null;
  onPin:(name:string)=>void;onUnpin:(name:string)=>void;
  onDeletePreset:(name:string,source:'builtin'|'custom')=>Promise<'ok'|'blocked'|'failed'>;
  onRestoreBuiltins:()=>void;
  reset:()=>void;studio:(d:Channel)=>void;menu:(key:string,x:number,y:number)=>void;
};

function LightField({scene,globals,frames}:Pick<Props,'scene'|'globals'|'frames'>){
  const ref=useRef<HTMLCanvasElement>(null);
  useEffect(()=>{
    const el=ref.current!,ctx=el.getContext('2d',{alpha:false});
    if(!ctx)return;
    const w=el.width,h=el.height,img=ctx.createImageData(w,h);
    const unit={...globals,speed:1};
    let raf=0,last=-Infinity,previous:Preview|undefined;
    const draw=(now:number)=>{
      raf=requestAnimationFrame(draw);
      if(now-last<30)return;
      if((scene.kind==='solid_color'||scene.kind==='static_color')&&previous?.scale===frames.current.scale)return;
      previous=frames.current;last=now;
      const {offset,rate,scale,bands,grid}=frames.current;
      const t=now/1000*rate+offset;
      const gain=Math.sqrt(globals.brightness*scale);
      for(let y=0,j=0;y<h;y++)for(let x=0;x<w;x++){
        const c=sample(x/(w-1),y/(h-1),scene,t,unit,bands,grid);
        img.data[j++]=c.r*gain;img.data[j++]=c.g*gain;img.data[j++]=c.b*gain;img.data[j++]=255;
      }
      ctx.putImageData(img,0,0);
    };
    draw(performance.now());
    return ()=>cancelAnimationFrame(raf);
  },[scene,globals,frames]);
  return <canvas ref={ref} aria-hidden width={96} height={56}/>;
}

function isPresetEntryActive(profile: SceneProfile, source: 'builtin' | 'custom', p: Props, tabScene: Effect, isIndependent: boolean): boolean {
  const cfg = p.panel.config;
  if (!isIndependent) {
    if (source === 'custom') return cfg?.active_profile === profile.name;
    if (cfg?.active_profile) return false;
    if (p.selectedBuiltin) {
      return p.selectedBuiltin.toLowerCase() === profile.name.toLowerCase() && tabScene.kind === profile.effect.kind;
    }
  }
  const sameKind = tabScene.kind === profile.effect.kind || (tabScene.kind === 'static_color' && profile.effect.kind === 'solid_color');
  if (!sameKind) return false;
  if (profile.effect.kind !== 'solid_color') return true;
  if (isIndependent) return true;
  const bMatch = Math.abs(p.globals.brightness - profile.brightness) < 0.04;
  const pMatch = p.globals.primary.r === profile.primary_color.r && p.globals.primary.g === profile.primary_color.g && p.globals.primary.b === profile.primary_color.b;
  return bMatch && pMatch;
}

function AllPresetsMenu({
  p,
  tabScene,
  isIndependent,
  onApplyPreset,
  onPaintCustom,
  onRequestDelete,
}: {
  p: Props;
  tabScene: Effect;
  isIndependent: boolean;
  onApplyPreset: (profile: SceneProfile, source: 'builtin' | 'custom') => void;
  onPaintCustom: () => void;
  onRequestDelete: (name: string, source: 'builtin' | 'custom') => void;
}) {
  const actions=usePresetActions();
  const { profiles = [] } = p.panel.config ?? {};
  const [menuTab, setMenuTab] = useState<'builtin' | 'custom'>('builtin');
  const [creating, setCreating] = useState(false);
  const [name, setName] = useState('');
  const pop = useRef<HTMLDetailsElement>(null);

  const deletedSet = new Set(p.deletedBuiltins.map(n => n.toLowerCase()));
  const allBuiltins = actions.catalog.filter(item => !deletedSet.has(item.name.toLowerCase()));

  function close() {
    if (pop.current) pop.current.open = false;
    setCreating(false);
    setName('');
  }

  useEffect(() => {
    const outside = (e: PointerEvent) => {
      if (!pop.current?.contains(e.target as Node)) close();
    };
    document.addEventListener('pointerdown', outside);
    return () => document.removeEventListener('pointerdown', outside);
  }, []);

  async function saveNew(n: string) {
    if (await p.save(n)) {
      setCreating(false);
      setName('');
      setMenuTab('custom');
      await p.load(n);
    }
  }

  const duplicate = profiles.some(s => s.name.toLowerCase() === name.trim().toLowerCase());

  return (
    <details className="profiles" ref={pop} onKeyDown={e => { if (e.key === 'Escape') close(); }}>
      <summary className="hi-action">
        <Layers3 size={15} />
        <span>All Presets</span>
        <ChevronDown size={14} />
      </summary>
      <div className="profile-pop all-presets-pop">
        <div className="all-presets-header">
          <div className="presets-tabs" role="tablist" aria-label="All preset collections">
            <button
              type="button"
              role="tab"
              className="presets-tab"
              aria-selected={menuTab === 'builtin'}
              onClick={() => setMenuTab('builtin')}
            >
              All Presets ({allBuiltins.length})
            </button>
            <button
              type="button"
              role="tab"
              className="presets-tab"
              aria-selected={menuTab === 'custom'}
              onClick={() => setMenuTab('custom')}
            >
              Custom ({profiles.length})
            </button>
          </div>
          {p.deletedBuiltins.length > 0 && (
            <button type="button" className="hi-action text-xs !min-h-[30px] !px-2.5" onClick={actions.restore}>
              <RotateCcw size={12} />Restore
            </button>
          )}
        </div>

        <div className="all-presets-list">
          {menuTab === 'builtin' ? (
            allBuiltins.length > 0 ? allBuiltins.map(item => {
              const pinned = isPresetPinned(p.pins, item.name);
              const active = isPresetEntryActive(item, 'builtin', p, tabScene, isIndependent);
              return (
                <PresetRow
                  key={`all-builtin:${item.name}`}
                  profile={item}
                  source="builtin"
                  active={active}
                  pinned={pinned}
                  showDelete={!pinned}
                  onApply={() => { onApplyPreset(item, 'builtin'); close(); }}
                  onTogglePin={() => pinned ? p.onUnpin(item.name) : p.onPin(item.name)}
                  onDelete={() => { close(); onRequestDelete(item.name, 'builtin'); }}
                />
              );
            }) : <p className="hi-note p-2">All built-in presets removed. Click Restore to bring them back.</p>
          ) : (
            profiles.length > 0 ? profiles.map(item => {
              const pinned = isPresetPinned(p.pins, item.name);
              const active = isPresetEntryActive(item, 'custom', p, tabScene, isIndependent);
              return (
                <PresetRow
                  key={`all-custom:${item.name}`}
                  profile={item}
                  source="custom"
                  active={active}
                  pinned={pinned}
                  showDelete={!pinned}
                  onApply={() => { onApplyPreset(item, 'custom'); close(); }}
                  onTogglePin={() => pinned ? p.onUnpin(item.name) : p.onPin(item.name)}
                  onDelete={() => { close(); onRequestDelete(item.name, 'custom'); }}
                />
              );
            }) : <p className="hi-note p-2">No custom presets yet. Save your current look below.</p>
          )}
        </div>

        <div className="all-presets-footer">
          <button
            type="button"
            className="hi-action"
            aria-pressed={tabScene.kind === 'custom_leds'}
            onClick={() => { onPaintCustom(); close(); }}
          >
            <Paintbrush size={14} />Custom LED Paint
          </button>
          <button
            type="button"
            className="hi-action"
            disabled={p.panel.busy}
            onClick={() => setCreating(v => !v)}
          >
            <Save size={14} />Save current
          </button>
        </div>

        {creating && (
          <form className="mt-2" onSubmit={e => { e.preventDefault(); void saveNew(name.trim()); }}>
            <input
              autoFocus
              placeholder="Preset name"
              aria-label="Preset name"
              maxLength={60}
              value={name}
              onChange={e => setName(e.target.value)}
            />
            <button type="submit" className="hi-action hi-primary" disabled={!name.trim() || p.panel.busy}>
              {duplicate ? 'Update' : 'Save'}
            </button>
          </form>
        )}
      </div>
    </details>
  );
}

// Keep the draft local while scrubbing, including during a pending IPC response.
function Parameter({name,value,min,max,step,commit}:{name:string;value:number;min:number;max:number;step:number;commit:(v:number)=>void}){
  const [draft,set]=useState<number>();
  const pending=useRef<number>();
  const last=useRef(0);
  const flush=()=>{if(pending.current!==undefined){commit(pending.current);pending.current=undefined;set(undefined)}};
  function slide(n:number){
    pending.current=n;set(n);
    if(performance.now()-last.current>100){commit(n);last.current=performance.now()}
  }
  return <label>{name}<input type="range" min={min} max={max} step={step} value={draft??value}
    onChange={e=>slide(e.target.valueAsNumber)}
    onPointerUp={flush} onPointerCancel={flush} onKeyUp={flush} onBlur={flush}/>
    <output>{+(draft??value).toFixed(2)}{name==='Angle'?'°':'×'}</output></label>
}

function defaultCustomPalette(count:number,primary:Color,secondary:Color):Color[]{
  return gradient(primary,secondary,Math.max(1,count));
}

function Mixer({p,scene,selected,selectEffect,change,editPalette}:{p:Props;scene:Effect;selected?:Channel;selectEffect:(k:EffectKind)=>void;change:(e:Effect)=>void;editPalette:(profile:PaletteProfile)=>void}){
  const {globals:g,adjust}=p;
  const s=scene;
  void selectEffect;
  const controls=usesColorControls(s);
  const selectedOv=selected?p.panel.config?.device_overrides?.[keyOf(selected)]:undefined;
  const customSpec:Extract<Effect,{kind:'custom_leds'}>|null=
    selectedOv?.effect_override?.kind==='custom_leds'?selectedOv.effect_override
    :s.kind==='custom_leds'?s:null;

  function updateCustom(next:Extract<Effect,{kind:'custom_leds'}>){
    if(selected&&!selected.locked){
      const existing=selectedOv?.effect_override?.kind==='custom_leds'?selectedOv.effect_override.per_led_colors:next.per_led_colors;
      const per_led_colors=existing.length===selected.led_count?existing:defaultCustomPalette(selected.led_count,g.primary,g.secondary);
      p.panel.override(selected,{effect_override:{...next,per_led_colors},color_override:null});
    }
    if(s.kind==='custom_leds'){
      change({...s,animation:next.animation,speed:next.speed,sensitivity:next.sensitivity});
    }
  }

  const localPaint = s.kind==='custom_leds' && selected && selectedOv?.effect_override?.kind==='custom_leds';
  const paletteProfile={effect:localPaint ? selectedOv.effect_override! : s,primary_color:g.primary,secondary_color:g.secondary};
  return <div className="mixer">
    <label>Brightness<input type="range" value={g.brightness} min=".01" max="1" step=".01" onChange={e=>adjust({brightness:e.target.valueAsNumber})}/><output>{Math.round(g.brightness*100)}%</output></label>
    {controls.speed&&<label>Speed<input type="range" value={g.speed} min=".1" max="3" step=".05" onChange={e=>adjust({speed:e.target.valueAsNumber})}/><output>{+g.speed.toFixed(2)}×</output></label>}
    <PaletteSwatches profile={paletteProfile} disabled={Boolean(localPaint&&selected?.locked)} change={(index,color)=>{
      const next=setPaletteColor(paletteProfile,index,color);
      if(localPaint&&selected){if(!selected.locked)p.panel.override(selected,{effect_override:next.effect,color_override:null});return}
      editPalette(next);
    }}/>
    {s.kind==='custom_leds'&&customSpec&&<CustomModeControls device={selected} spec={customSpec} onChange={updateCustom}/>}
    {(s.kind==='halo_iro'||s.kind==='halo_iro_v2')&&<>
      <Parameter name="Angle" min={0} max={360} step={1} value={s.angle_deg??0} commit={angle_deg=>change({...s,angle_deg})}/>
      <Parameter name="Density" min={.25} max={4} step={.05} value={s.density??1} commit={density=>change({...s,density})}/>
    </>}
    {s.kind==='spectrum_wave'&&<>
      <Parameter name="Angle" min={-180} max={180} step={1} value={s.angle_deg} commit={angle_deg=>change({...s,angle_deg})}/>
      <Parameter name="Density" min={.25} max={4} step={.05} value={s.density??1} commit={density=>change({...s,density})}/>
      <label><input type="checkbox" checked={s.reverse??false} onChange={e=>change({...s,reverse:e.target.checked})}/>Reverse</label>
    </>}
    {s.kind==='starlight'&&<Parameter name="Density" min={.5} max={4} step={.1} value={s.density??1} commit={density=>change({...s,density})}/>}
    {(s.kind==='plasma_flow'||s.kind==='digital_rain')&&<Parameter name="Density" min={.4} max={3} step={.1} value={s.density??1} commit={density=>change({...s,density})}/>}
    {s.kind==='ambient_screen'&&<select aria-label="Picture mode" value={s.picture_mode??'standard'} onChange={e=>change({...s,picture_mode:e.target.value as 'standard'|'vivid'|'cinema'})}>
      <option value="standard">Standard</option><option value="vivid">Vivid</option><option value="cinema">Cinema</option>
    </select>}
    {s.kind==='breathing_halo'&&<label><input type="checkbox" checked={s.dual_color??false} onChange={e=>change({...s,dual_color:e.target.checked,primary:g.primary,secondary:g.secondary})}/>Alternate colors</label>}
    {s.kind==='music'&&<>
      <Parameter name="Sensitivity" min={.1} max={3} step={.05} value={s.sensitivity} commit={sensitivity=>change({...s,sensitivity})}/>
      <select aria-label="Mode" value={s.mode} onChange={e=>change({...s,mode:e.target.value as typeof s.mode})}><option value="spectrum">Spectrum</option><option value="bass_pulse">Bass Pulse</option></select>
      <select aria-label="Color style" value={s.color_style} onChange={e=>change({...s,color_style:e.target.value as typeof s.color_style,palette:undefined})}><option value="rainbow">Rainbow</option><option value="primary_secondary">Two-tone</option></select>
    </>}
  </div>;
}

type Gesture={kind:'pan'|'move'|'rotate'|'scale';id:number;start:Point;rect:DOMRect;origin:Point;device?:Channel;next?:Channel;center:Point;angle:number;distance:number};
const middle={x:.5,y:.5};
const distance=(a:Point,b:Point)=>Math.hypot(a.x-b.x,a.y-b.y);
const angle=(a:Point,b:Point)=>Math.atan2(a.y-b.y,a.x-b.x)*180/Math.PI;
const percent=(x:number)=>100*x+'%';

export function SpatialCanvas(p:Props){
  const actions=usePresetActions();
  const {panel,room}=p;
  const strips=room.strips.filter(onCanvas);
  const [tabs,setTabs]=useState<CanvasTab[]>(()=>{
    try{
      const raw=localStorage.getItem('halo.canvasTabs');
      return raw?reconcileTabs(JSON.parse(raw) as CanvasTab[],panel.devices):defaultTabsForChannels(panel.devices);
    }catch{
      return defaultTabsForChannels(panel.devices);
    }
  });
  const [activeTabId,setActiveTabId]=useState<string>(()=>localStorage.getItem('halo.activeCanvasTab')||'casing');
  type DragItem={kind:'tab';tabId:string}|{kind:'device';sourceId:string;key:string;name:string};
  const dragRef=useRef<DragItem|null>(null);
  const [dragState,setDragState]=useState<DragItem|null>(null);
  const [dropHover,setDropHover]=useState<string|null>(null);
  function beginDrag(e:React.DragEvent,item:DragItem){
    dragRef.current=item;
    e.dataTransfer.effectAllowed='move';
    try{
      e.dataTransfer.setData('application/x-halo-drag',JSON.stringify(item));
      e.dataTransfer.setData('text/plain',item.kind==='tab'?item.tabId:item.key);
    }catch{}
    requestAnimationFrame(()=>{if(dragRef.current)setDragState(item)});
  }
  function readDrag(e:React.DragEvent):DragItem|null{
    if(dragRef.current)return dragRef.current;
    try{
      const raw=e.dataTransfer.getData('application/x-halo-drag');
      if(raw)return JSON.parse(raw) as DragItem;
    }catch{}
    return null;
  }
  function clearDrag(){
    dragRef.current=null;
    setDragState(null);
    setDropHover(null);
  }
  useEffect(()=>{
    setTabs(prev=>reconcileTabs(prev,panel.devices));
  },[panel.devices]);
  useEffect(()=>{
    try{localStorage.setItem('halo.canvasTabs',JSON.stringify(tabs))}catch{}
  },[tabs]);
  useEffect(()=>{
    try{localStorage.setItem('halo.activeCanvasTab',activeTabId)}catch{}
  },[activeTabId]);
  const activeTab=useMemo(()=>tabs.find(t=>t.id===activeTabId)??tabs[0],[tabs,activeTabId]);
  const tabDevices=useMemo(()=>{
    if(!activeTab)return panel.devices;
    const keys=new Set(activeTab.deviceKeys);
    return panel.devices.filter(d=>keys.has(keyOf(d)));
  },[panel.devices,activeTab]);
  const tabSelected=useMemo(()=>tabDevices.find(d=>panel.selected&&keyOf(d)===keyOf(panel.selected))??tabDevices[0],[tabDevices,panel.selected]);
  const tabPanel:Panel=useMemo(()=>({...panel,devices:tabDevices,selected:tabSelected}),[panel,tabDevices,tabSelected]);
  const isIndependent=Boolean(activeTab?.independent);
  const tabScene:Effect=useMemo(()=>{
    if(!isIndependent||!tabDevices.length)return p.scene;
    const first=panel.config?.device_overrides?.[keyOf(tabDevices[0])]?.effect_override;
    return first??p.scene;
  },[isIndependent,tabDevices,panel.config?.device_overrides,p.scene]);
  function selectTabEffect(k:EffectKind){
    const makeSpec=(d?:Channel):Effect=>{
      if(k!=='custom_leds')return effects[k];
      const existing=d?panel.config?.device_overrides?.[keyOf(d)]?.effect_override:undefined;
      if(existing?.kind==='custom_leds'&&existing.per_led_colors.length)return existing;
      if(tabScene.kind==='custom_leds'&&tabScene.per_led_colors.length)return tabScene;
      const count=d?.led_count??8;
      return {kind:'custom_leds',per_led_colors:defaultCustomPalette(count,p.globals.primary,p.globals.secondary),animation:'static',motion:'auto',speed:1,sensitivity:1};
    };
    if(!isIndependent){p.selectEffect(k);return}
    for(const d of tabDevices){if(!d.locked)panel.override(d,{effect_override:makeSpec(d),color_override:null})}
  }
  function changeTabScene(next:Effect){
    if(!isIndependent){p.change(next);return}
    for(const d of tabDevices){if(!d.locked)panel.override(d,{effect_override:next})}
  }
  function handleToggleIndependent(tabId:string){
    const target=tabs.find(t=>t.id===tabId);
    if(!target)return;
    const nextInd=!target.independent;
    setTabs(prev=>setTabIndependent(prev,tabId,nextInd));
    const keys=new Set(target.deviceKeys);
    for(const d of panel.devices.filter(v=>keys.has(keyOf(v)))){
      if(!d.locked)panel.override(d,{effect_override:nextInd?p.scene:null});
    }
  }
  function handleMergeTabs(sourceId:string,targetId:string){
    const source=tabs.find(t=>t.id===sourceId);
    const target=tabs.find(t=>t.id===targetId);
    if(!source||!target||sourceId===targetId)return;
    setTabs(prev=>mergeTabs(prev,sourceId,targetId));
    setActiveTabId(targetId);
    if(!target.independent){
      const keys=new Set(source.deviceKeys);
      for(const d of panel.devices.filter(v=>keys.has(keyOf(v)))){
        if(!d.locked&&panel.config?.device_overrides?.[keyOf(d)]?.effect_override){
          panel.override(d,{effect_override:null});
        }
      }
    }
  }
  function handleDetachDevice(sourceId:string,deviceKey:string,deviceName:string){
    const res=detachDeviceToTab(tabs,sourceId,deviceKey,deviceName);
    if(!res.createdTabId)return;
    setTabs(res.tabs);
    setActiveTabId(res.createdTabId);
    const d=panel.devices.find(v=>keyOf(v)===deviceKey);
    if(d&&!d.locked&&!panel.config?.device_overrides?.[deviceKey]?.effect_override){
      panel.override(d,{effect_override:p.scene});
    }
  }
  const [pendingDelete,setPendingDelete]=useState<{name:string;source:'builtin'|'custom'}|null>(null);
  const deleteDialog=useRef<HTMLDialogElement>(null);
  const customProfiles=panel.config?.profiles??[];
  const {pinned:pinnedEntries}=useMemo(
    ()=>partitionPresets(actions.catalog,customProfiles,p.pins,p.deletedBuiltins),
    [actions.catalog,customProfiles,p.pins,p.deletedBuiltins],
  );
  function applyPreset(profile:SceneProfile,source:'builtin'|'custom'){
    if(isIndependent){
      const spec=independentEffect(profile);
      for(const d of tabDevices){if(!d.locked)panel.override(d,{effect_override:spec,color_override:null,brightness_override:profile.brightness})}
      return;
    }
    if(source==='custom')void p.load(profile.name);
    else p.quick(profile);
  }
  function requestDelete(name:string,source:'builtin'|'custom'){
    setPendingDelete({name,source});
    if(deleteDialog.current&&!deleteDialog.current.open)deleteDialog.current.showModal();
  }
  async function confirmDelete(){
    if(!pendingDelete)return;
    await p.onDeletePreset(pendingDelete.name,pendingDelete.source);
    setPendingDelete(null);
    deleteDialog.current?.close();
  }
  const showSplitButton=tabs.length===1
    && panel.devices.some(d=>isPeripheralDevice(d))
    && panel.devices.some(d=>!isPeripheralDevice(d));
  const [zoom,setZoom]=useState(1);
  const [focus,setFocus]=useState(middle);
  const [canvasLocked,setCanvasLocked]=useState(()=>localStorage.getItem('halo.canvasLock')!=='false');
  const [snap,setSnap]=useState(()=>localStorage.getItem('halo.snap')==='true');
  const [opacity,setOpacity]=useState(()=>clamp(Number(localStorage.getItem('halo.field')??.62)));
  const [draft,setDraft]=useState<Channel>();
  const [hover,setHover]=useState<string>();
  const [lockNote,setLockNote]=useState<string>();
  const [guides,setGuides]=useState<Partial<Point>>({});
  const gesture=useRef<Gesture>();
  const world=useRef<HTMLDivElement>(null);
  const view=useRef<HTMLDivElement>(null);
  const savedOpacity=useRef(opacity||.62);
  useEffect(()=>{localStorage.setItem('halo.field',String(opacity));if(opacity)savedOpacity.current=opacity},[opacity]);
  useEffect(()=>{localStorage.setItem('halo.snap',String(snap))},[snap]);
  useEffect(()=>{localStorage.setItem('halo.canvasLock',String(canvasLocked))},[canvasLocked]);
  useEffect(()=>{
    if(!lockNote)return;
    const timer=window.setTimeout(()=>setLockNote(undefined),4000);
    return ()=>window.clearTimeout(timer);
  },[lockNote]);
  function applyZoom(next:number,locked=canvasLocked){
    const z=clamp(next,locked?1:.25,3);
    setZoom(z);
    setFocus(f=>clampFocus(f,z,locked));
  }
  function toggleCanvasLock(){
    const next=!canvasLocked;
    setCanvasLocked(next);
    if(next){
      const z=clamp(zoom,1,3);
      setZoom(z);
      setFocus(f=>clampFocus(f,z,true));
    }
  }
  function fit(){
    const v=view.current!.getBoundingClientRect(),w=world.current!.getBoundingClientRect();
    const items=[...world.current!.querySelectorAll('.fixture,.room-marker')].map(el=>el.getBoundingClientRect());
    if(!items.length){setFocus(middle);setZoom(1);return}
    const l=Math.min(...items.map(r=>r.left)),r=Math.max(...items.map(r=>r.right));
    const t=Math.min(...items.map(r=>r.top)),b=Math.max(...items.map(r=>r.bottom));
    const nextZoom=clamp(Math.min((v.width-96)/(r-l),(v.height-148)/(b-t))*zoom,canvasLocked?1:.25,2.5);
    setZoom(nextZoom);
    setFocus(clampFocus({x:((l+r)/2-w.left)/w.width,y:((t+b)/2-w.top)/w.height},nextZoom,canvasLocked));
  }
  function start(e:React.PointerEvent<HTMLDivElement>){
    if(e.button!==0||!e.isPrimary)return;
    const target=e.target as HTMLElement;
    if(target.closest('.room-marker'))return;
    const el=target.closest<HTMLElement>('.fixture');
    const device=tabPanel.devices.find(d=>keyOf(d)===el?.dataset.key);
    if(device){
      panel.select(device);
      if(device.locked){
        setLockNote(label(device)+' is locked. Unlock it on the Devices card to move it.');
        return;
      }
    }else if(canvasLocked&&zoom<=1){
      return;
    }
    const kind=target.closest('[data-rotate]')?'rotate':target.closest('[data-scale]')?'scale':device?'move':'pan';
    const rect=world.current!.getBoundingClientRect();
    const r=el?.getBoundingClientRect()??rect;
    const center={x:r.left+r.width/2,y:r.top+r.height/2};
    const pt={x:e.clientX,y:e.clientY};
    gesture.current={kind,id:e.pointerId,start:pt,rect,origin:focus,device,center,angle:angle(pt,center),distance:Math.max(1,distance(pt,center))};
    (target.closest('button')??el??e.currentTarget).setPointerCapture(e.pointerId);
  }
  function move(e:React.PointerEvent){
    const g=gesture.current;
    if(!g||g.id!==e.pointerId)return;
    const pt={x:e.clientX,y:e.clientY};
    if(distance(pt,g.start)<3&&!g.next)return;
    const dx=(pt.x-g.start.x)/g.rect.width,dy=(pt.y-g.start.y)/g.rect.height;
    const d=g.device;
    if(!d){setFocus(clampFocus({x:g.origin.x-dx,y:g.origin.y-dy},zoom,canvasLocked));return}
    if(d.locked)return;
    if(g.kind==='rotate'){
      const value=(d.rotation_deg??0)+angle(pt,g.center)-g.angle;
      const step=e.shiftKey||snap?15:1;
      g.next={...d,rotation_deg:((Math.round(value/step)*step+900)%360)-180};
    }else if(g.kind==='scale'){
      g.next={...d,scale:clamp(Math.round((d.scale??1)*distance(pt,g.center)/g.distance*100)/100,.3,3)};
    }else{
      const lines:Partial<Point>={};
      const anchors=[middle,...tabPanel.devices.filter(v=>keyOf(v)!==keyOf(d)).map(v=>v.position),...strips.map(v=>v.position)];
      function align(axis:keyof Point,n:number){
        const pos=clamp(snap?Math.round(n*20)/20:n);
        const a=anchors.find(v=>Math.abs(v[axis]-pos)*(axis==='x'?g!.rect.width:g!.rect.height)<5);
        if(snap||a)lines[axis]=snap?pos:a![axis];
        return lines[axis]??pos;
      }
      g.next={...d,position:{x:align('x',d.position.x+dx),y:align('y',d.position.y+dy)}};
      setGuides(lines);
    }
    setDraft(g.next);
  }
  function finish(e:React.PointerEvent){
    const g=gesture.current;
    if(g?.id!==e.pointerId)return;
    gesture.current=undefined;setDraft(undefined);setGuides({});
    if(g.next&&e.type==='pointerup')panel.save(g.next);
  }
  const selected=tabPanel.selected;
  const named=draft??tabPanel.devices.find(d=>keyOf(d)===hover)??selected;
  const x=named?.position.x??0,y=named?.position.y??0;
  const screenX=.5+(x-focus.x)*zoom,screenY=.5+(y-focus.y)*zoom;
  const extent=named?({keyboard:.28/2.48,ram:.037/.245,fan:.14,gpu:.22/3.7,strip:.22/7,bulb:.14,panel:.16,bar:.18/2.6,headset:.20/1.42}[shape(named)]):0;
  const cos=Math.abs(Math.cos((named?.rotation_deg??0)*Math.PI/180));
  const sin=Math.abs(Math.sin((named?.rotation_deg??0)*Math.PI/180));
  const width=named?({keyboard:.28,ram:.037,fan:.14,gpu:.22,strip:.22,bulb:.14,panel:.16,bar:.18,headset:.20}[shape(named)]):0;
  const shift=(cos*extent+sin*width)*(named?.scale??1)*zoom*50;
  const above=screenY>.68;
  return <section className="spatial frosted-panel">
    <header>
      <div className="flex items-center gap-2.5">
        <h1 className="hi-title">2D Spatial Canvas</h1>
        <span className="hi-hint-dot" title={(panel.devices.some(d=>d.device_id.startsWith('virtual::'))?'Virtual preview active · ':'')+'Drag tabs onto Casing to unify · Unlock a tab to detach any component'}>
          <Info size={14} strokeWidth={1.5}/>
        </span>
      </div>
      <AllPresetsMenu
        p={p}
        tabScene={tabScene}
        isIndependent={isIndependent}
        onApplyPreset={applyPreset}
        onPaintCustom={()=>selectTabEffect('custom_leds')}
        onRequestDelete={requestDelete}
      />
    </header>
    <div className="canvas-tabs-wrap">
      <div className="canvas-tabs" role="tablist" aria-label="Canvas workspaces">
        {tabs.map(t=>{
          const active=activeTab?.id===t.id;
          const tabIcon=t.id==='casing'?<Cpu size={13}/>:t.id==='peripherals'?<Monitor size={13}/>:<SparkleBadge/>;
          const allowTabDrop=(e:React.DragEvent)=>{
            const item=readDrag(e);
            if(item&&((item.kind==='tab'&&item.tabId!==t.id)||(item.kind==='device'&&item.sourceId!==t.id))){
              e.preventDefault();
              e.dataTransfer.dropEffect='move';
              if(dropHover!==t.id)setDropHover(t.id);
            }else if(!item&&e.dataTransfer.types.length>0){
              e.preventDefault();
              e.dataTransfer.dropEffect='move';
            }
          };
          return <div key={t.id} role="tab" aria-selected={active} data-active={active}
            className={'canvas-tab'+(dropHover===t.id?' drop-hover':'')+(dragState?' drag-active':'')}
            draggable
            onDragStart={e=>beginDrag(e,{kind:'tab',tabId:t.id})}
            onDragEnd={clearDrag}
            onDragEnter={allowTabDrop}
            onDragOver={allowTabDrop}
            onDragLeave={e=>{if(!e.currentTarget.contains(e.relatedTarget as Node|null)&&dropHover===t.id)setDropHover(null)}}
            onDrop={e=>{
              e.preventDefault();
              const item=readDrag(e);
              clearDrag();
              if(!item)return;
              if(item.kind==='tab')handleMergeTabs(item.tabId,t.id);
              else if(item.kind==='device'&&item.sourceId!==t.id){
                setTabs(prev=>prev.map(v=>v.id===item.sourceId?{...v,deviceKeys:v.deviceKeys.filter(k=>k!==item.key)}:v.id===t.id?{...v,deviceKeys:[...v.deviceKeys,item.key]}:v).filter(v=>v.deviceKeys.length>0||v.id==='casing'||v.id==='peripherals'));
                setActiveTabId(t.id);
                if(!t.independent){
                  const dev=panel.devices.find(v=>keyOf(v)===item.key);
                  if(dev&&!dev.locked&&panel.config?.device_overrides?.[item.key]?.effect_override){
                    panel.override(dev,{effect_override:null});
                  }
                }
              }
            }}>
            <button type="button" className="canvas-tab-main" onClick={()=>setActiveTabId(t.id)}>
              {tabIcon}
              <span>{t.label}</span>
              <span className="canvas-tab-count">({t.deviceKeys.length})</span>
            </button>
            {t.deviceKeys.length>1&&<button type="button" className="canvas-tab-icon"
              title={t.locked?'Unlock group to drag out individual components':'Lock group'}
              aria-label={t.locked?'Unlock group':'Lock group'}
              onClick={()=>setTabs(prev=>toggleTabLock(prev,t.id))}>
              {t.locked?<Lock/>:<Unlock/>}
            </button>}
            {tabs.length>1&&<button type="button" className="canvas-tab-icon"
              title={t.independent?'Independent effect active · Click to sync with global':'Synced with global · Click to give this tab its own effect'}
              aria-pressed={Boolean(t.independent)}
              onClick={()=>handleToggleIndependent(t.id)}>
              <Link2/>
            </button>}
          </div>;
        })}
        {dragState?.kind==='device'&&<div
          className={'detach-zone'+(dropHover==='new-tab'?' drop-hover':'')}
          onDragEnter={e=>{e.preventDefault();e.dataTransfer.dropEffect='move';setDropHover('new-tab')}}
          onDragOver={e=>{e.preventDefault();e.dataTransfer.dropEffect='move';if(dropHover!=='new-tab')setDropHover('new-tab')}}
          onDragLeave={e=>{if(!e.currentTarget.contains(e.relatedTarget as Node|null)&&dropHover==='new-tab')setDropHover(null)}}
          onDrop={e=>{
            e.preventDefault();
            const item=readDrag(e);
            clearDrag();
            if(item?.kind==='device')handleDetachDevice(item.sourceId,item.key,item.name);
          }}>
          <Plus size={13}/>Drop to create standalone tab
        </div>}
        {showSplitButton&&<button type="button" className="detach-zone" onClick={()=>{
          const next=defaultTabsForChannels(panel.devices);
          setTabs(next);
          setActiveTabId('casing');
        }}><Split size={13}/>Split Casing &amp; Peripherals</button>}
      </div>
      {activeTab&&!activeTab.locked&&tabDevices.length>1&&<div className="tab-components" title="Group unlocked: drag any component pill onto a tab or the detach zone">
        {tabDevices.map(d=>{
          const k=keyOf(d),name=label(d);
          return <span key={k} className="component-pill" draggable
            onDragStart={e=>beginDrag(e,{kind:'device',sourceId:activeTab.id,key:k,name})}
            onDragEnd={clearDrag}>
            <span>{name}</span>
            <button type="button" title={`Detach ${name} to its own tab`} aria-label={`Detach ${name}`}
              onClick={()=>handleDetachDevice(activeTab.id,k,name)}><ArrowUpRight size={12}/></button>
          </span>;
        })}
      </div>}
    </div>
    <div className="tile-rail" role="list" aria-label="Pinned Presets">
      {pinnedEntries.length > 0 ? pinnedEntries.map(entry => {
        const { profile, source } = entry;
        const active = isPresetEntryActive(profile, source, p, tabScene, isIndependent);
        return (
          <div key={`canvas-pin:${source}:${profile.name}`} className="canvas-preset-pill" data-active={active} onContextMenu={e=>actions.open(e,{profile,source,apply:()=>applyPreset(profile,source)})}>
            <button
              type="button"
              className="canvas-preset-apply"
              aria-pressed={active}
              title={`Apply ${profile.name}`}
              onClick={() => applyPreset(profile, source)}
            >
              <span
                className="palette"
                style={presetPreviewStyle(profile,actions.isAltered(profile.name)&&source==='builtin'?'custom':source)}
              />
              <span className="truncate">{profile.name}</span>
            </button>
            <button
              type="button"
              className="canvas-preset-unpin"
              title={`Unpin ${profile.name} from 2D Canvas`}
              aria-label={`Unpin ${profile.name}`}
              onClick={() => p.onUnpin(profile.name)}
            >
              <MinimalPinIcon pinned size={12} />
            </button>
          </div>
        );
      }) : (
        <span className="hi-note px-1">No pinned presets - open All Presets to pin presets here.</span>
      )}
    </div>
    <Mixer p={p} scene={tabScene} selected={selected} selectEffect={selectTabEffect} change={changeTabScene} editPalette={profile=>{if(isIndependent){changeTabScene(profile.effect.kind==='solid_color'?{kind:'static_color',color:profile.primary_color,brightness:1}:profile.effect)}else p.editPalette(profile)}}/>
    <div className="spatial-layout">
      <div className={'spatial-stage'+(tabScene.kind==='custom_leds'&&selected?' with-custom-paint':'')}>
        <div className="viewport" ref={view}>
        <div className={'world'+(canvasLocked&&zoom<=1?' canvas-locked':'')} ref={world}
          style={{transform:'translate('+percent(.5-focus.x*zoom)+','+percent(.5-focus.y*zoom)+') scale('+zoom+')'}}
          onPointerDown={start} onPointerMove={move} onPointerUp={finish} onPointerCancel={finish} onLostPointerCapture={finish}>
          {p.enabled&&opacity>0&&<div className="field" style={{opacity}}><LightField scene={tabScene} globals={p.globals} frames={p.frames}/></div>}
          <div className="grid-dots"/>
          {guides.x!==undefined&&<i className="guide vertical" style={{left:percent(guides.x)}}/>}
          {guides.y!==undefined&&<i className="guide horizontal" style={{top:percent(guides.y)}}/>}
          {(activeTab?.id==='peripherals'||tabs.length===1)&&strips.map(s=><StripNode key={s.address} s={s} save={position=>p.saveRoom(updateLights(room,[s.address],{position}))}/>)}
          {tabPanel.devices.map(original=>{
            const key=keyOf(original);
            const d=draft&&keyOf(draft)===key?draft:original;
            const active=selected&&keyOf(selected)===key;
            const rotation=d.rotation_deg??0;
            return <div key={key} data-key={key} className={'fixture '+shape(d)+(active?' selected':'')+(d.locked?' locked':'')}
              style={{left:percent(d.position.x),top:percent(d.position.y),'--size':d.scale??1,transform:'translate(-50%,-50%) rotate('+rotation+'deg)'} as React.CSSProperties}
              onPointerEnter={()=>setHover(key)} onPointerLeave={()=>setHover(undefined)}
              onContextMenu={e=>{e.preventDefault();panel.select(d);p.menu(key,e.clientX,e.clientY)}}>
              <button className="fixture-body" title={label(d)+(d.locked?' (Locked)':'')} aria-label={label(d)+(d.locked?' (Locked)':'')} aria-pressed={!!active}
                onClick={()=>panel.select(d)} onDoubleClick={()=>p.studio(d)}
                onKeyDown={e=>{if(e.key==='Enter')p.studio(d)}}>
                {p.diagram(d,false,true)}
              </button>
              {d.locked&&<span className="fixture-lock" title="Locked"><Lock size={10}/></span>}
              {active&&!d.locked&&<>
                <button onKeyDown={e=>{
                  if(['ArrowLeft','ArrowRight'].includes(e.key)){e.preventDefault();panel.save({...d,rotation_deg:clamp(rotation+(e.key==='ArrowLeft'?-15:15),-180,180)})}
                }} className="handle spin" data-rotate aria-label="Rotate" title="Rotate · Shift for 15° steps"><RotateCw/></button>
                <button onKeyDown={e=>{
                  if(['ArrowLeft','ArrowRight'].includes(e.key)){e.preventDefault();panel.save({...d,scale:clamp((d.scale??1)+(e.key==='ArrowLeft'?-.1:.1),.3,3)})}
                }} className="handle size" data-scale aria-label="Resize" title="Resize"><MoveDiagonal2/></button>
              </>}
            </div>
          })}
        </div>
        {named&&screenX>=0&&screenX<=1&&screenY>=0&&screenY<=1&&
          <span className="fixture-name" style={{left:'clamp(min(116px,50%),'+percent(screenX)+',max(50%,100% - 116px))',
            top:'clamp(60px,calc('+percent(screenY)+(above?' - ':' + ')+shift+'cqw '+(above?'- 36px':'+ 13px')+'),100% - 90px)',
            transform:above?'translate(-50%,-100%)':'translateX(-50%)'}}>{label(named)}</span>}
        {!tabPanel.devices.length&&!strips.length&&<p className="empty-world">No devices in this tab yet - drag a component or switch tabs.</p>}
        {lockNote&&<p className="canvas-lock-note" role="status">{lockNote}</p>}
        <div className="float-bar top">
          <button title="Zoom out" aria-label="Zoom out" disabled={canvasLocked&&zoom<=1} onClick={()=>applyZoom(zoom-.15)}><Minus/></button>
          <button title="Actual size (100%)" onClick={()=>{setZoom(1);setFocus(middle)}}>{Math.round(zoom*100)}%</button>
          <button title="Zoom in" aria-label="Zoom in" onClick={()=>applyZoom(zoom+.15)}><Plus/></button>
          <button onClick={fit} title="Fit all devices inside canvas"><Maximize/></button>
          <button aria-pressed={canvasLocked} onClick={toggleCanvasLock} title={canvasLocked?'Canvas bounds locked · Click to unlock free pan & zoom':'Canvas bounds unlocked · Click to lock inside viewport'}>{canvasLocked?<Lock/>:<Unlock/>}</button>
          <button aria-pressed={snap} onClick={()=>setSnap(!snap)} title="Snap devices to grid"><Grid3X3/></button>
          <button onClick={()=>{setZoom(1);setFocus(middle);p.reset()}} title="Reset layout positions & zoom"><RotateCcw/></button>
        </div>
        <div className="float-bar bottom" title="Light field backdrop preview opacity">
          <button title="Toggle backdrop" aria-pressed={opacity>0} onClick={()=>setOpacity(opacity?0:savedOpacity.current)}><Layers3/></button>
          <input type="range" aria-label="Backdrop opacity" min={0} max={1} step={.01} value={opacity} onChange={e=>setOpacity(e.target.valueAsNumber)}/>
          <output>{Math.round(opacity*100)}%</output>
        </div>
        {selected&&<button className="open-studio float-bar" title="Open full Device Studio for painting & details" onClick={()=>p.studio(selected)}><Palette/><span>Studio</span></button>}
        </div>
        {tabScene.kind==='custom_leds'&&selected&&<div className="custom-paint-dock frosted-panel" key={keyOf(selected)}>
          <div className="hi-paint">{p.diagram(selected,true)}</div>
        </div>}
      </div>
      <Inspector {...tabPanel}/>
    </div>
    <DeletePresetDialog
      dialogRef={deleteDialog}
      pending={pendingDelete}
      busy={panel.busy}
      onCancel={()=>{setPendingDelete(null);deleteDialog.current?.close()}}
      onConfirm={()=>void confirmDelete()}
    />
  </section>;
}

function SparkleBadge(){return <span style={{width:7,height:7,borderRadius:'50%',background:'currentColor',display:'inline-block'}}/>}
