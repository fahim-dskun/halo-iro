import React,{memo,useLayoutEffect,useMemo,useRef,useState} from 'react';
import {Pipette,PaintBucket,Undo2,Redo2,Eraser,Brush,BoxSelect,FlipHorizontal2,Trash2} from 'lucide-react';
import {sizePreview} from './previewSurface';
import {sample,sampleCustomLeds,scale,type Globals} from '../effects';
import {black,fromHex,gradient,strokeHits,mirrorIndices,boxHits,toHex,type Point} from '../painting';
import type {Color,Effect,HaloConfig} from '../settings';
import type {ChannelMapping} from '../types';
import {keyOf} from './DevicePanel';
import {useAppearance} from '../appearance';

export type Preview={bands?:number[];grid?:Color[]|null;offset:number;rate:number;scale:number;colors:Record<string,Color[]>};
type Props={dev:ChannelMapping;scene:Effect;globals:Globals;enabled:boolean;large:boolean;
  frames:React.MutableRefObject<Preview>;override?:NonNullable<HaloConfig['device_overrides']>[string];
  paint?:(colors:Color[])=>void};
const swatches=['#fff5df','#ff8193','#ffb675','#f4df68','#67deb3','#63cdff','#8798ff','#bf8cff','#ff90cb','#000000'];

import {geometry,drawCase,drawLight,previewLedCount,type Layout} from './hardware';
import {getHardwarePalette} from '../themes';

function fromOutput(c:Color|undefined, intensity:number):Color {
  if(!c||!Number.isFinite(intensity)||intensity<=0)return c??{r:0,g:0,b:0};
  const channel=(v:number)=>Math.min(255,Math.round(v/intensity));
  return {r:channel(c.r),g:channel(c.g),b:channel(c.b)};
}

export const LedPreview=memo(function LedPreview({dev,scene,globals,enabled,large,frames,override,paint,onCanvasPalette}:Props & {onCanvasPalette?:boolean}){
  const {theme}=useAppearance();
  const palette=useMemo(()=>getHardwarePalette(onCanvasPalette ? 'dark' : theme),[theme,onCanvasPalette]);
  const stage=useRef<HTMLDivElement>(null);
  const canvas=useRef<HTMLCanvasElement>(null);
  const world=useMemo(()=>generateLedPositions(dev),[dev]);
  const key=keyOf(dev);
  const locked=!!dev.locked;
  const fixed=(dev.sync_mode??dev.default_sync_mode)==='static_only';
  const spec=override?.effect_override??scene;
  const custom=spec.kind==='custom_leds'&&!override?.color_override;
  const [brush,setBrush]=useState('#bf8cff');
  const [end,setEnd]=useState('#67deb3');
  const [tool,setTool]=useState<'brush'|'erase'|'box'|'pick'>('brush');
  const [mirror,setMirror]=useState(false);
  const [hex,setHex]=useState(brush);
  const [redoCount,setRedoCount]=useState(0);
  const future=useRef<Color[][]>([]);
  const box=useRef<{a:Point;b:Point}>();
  const pick=tool==='pick';
  function ink(value:string){setHex(value);setBrush(value);setTool('brush')}
  const [undoCount,setUndoCount]=useState(0);
  const history=useRef<Color[][]>([]);
  const raw=useRef<Color[]>([]);
  const stroke=useRef<{id:number;last:Point;colors:Color[];dirty:boolean;sent:number}|null>(null);
  const hit=useRef<Layout>(useMemo(()=>geometry(dev,1,1),[dev]));
  const redraw=useRef<()=>void>(()=>{});
  const cursor=useRef(-1);
  const caption=useRef<HTMLOutputElement>(null);
  const count=world.length;

  const renderState=useRef({dev,enabled,globals,override,spec,fixed,custom,palette});
  renderState.current={dev,enabled,globals,override,spec,fixed,custom,palette};

  useLayoutEffect(()=>{
    history.current=[];future.current=[];box.current=undefined;setRedoCount(0);setUndoCount(0);
    stroke.current=null;cursor.current=-1;
  },[key,count]);
  useLayoutEffect(()=>{
    const el=canvas.current!, host=stage.current!;
    const ctx=el.getContext('2d');
    if(!ctx)return;
    let raf=0,visible=true,width=0,height=0,dpr=1;
    let last:Preview|undefined;
    let lastStateKey='';
    const draw=(now:number,force=false)=>{
      if(!width||!height)return;
      const st=renderState.current;
      const moving=st.enabled&&!st.fixed&&!st.override?.color_override&&(st.spec.kind==='custom_leds'?(st.spec.animation??'static')!=='static':!['solid_color','static_color'].includes(st.spec.kind));
      const live=frames.current;
      const sent=live.colors[key];
      const draft=stroke.current?.colors;
      const stateKey=`${st.enabled}|${st.fixed}|${st.custom}|${st.spec.kind}|${st.globals.brightness}`;
      if(!force&&last===live&&stateKey===lastStateKey&&(!moving||sent||draft))return;
      last=live;
      lastStateKey=stateKey;
      const unit={...st.globals,speed:1};
      const t=now/1000*live.rate+live.offset;
      const intensity=st.globals.brightness*(st.override?.brightness_override??1)*live.scale;
      ctx.setTransform(dpr,0,0,dpr,0,0);
      ctx.clearRect(0,0,width,height);
      const breath=st.spec.kind==='breathing_halo'?sample(0,0,st.spec,t,unit):null;
      const customFrame=st.spec.kind==='custom_leds'&&!draft&&!st.override?.color_override
        ?sampleCustomLeds(st.dev,world,st.spec,t,unit,live.bands)
        :null;
      const layout=hit.current;
      drawCase(ctx,layout,st.palette);
      for(let i=0;i<count;i++){
        const pt=world[i],index=i;
        const basePainted=st.spec.kind==='custom_leds'?st.spec.per_led_colors[index]??black:null;
        const color=draft?.[index]??st.override?.color_override??(st.spec.kind==='custom_leds'
          ?customFrame?.[index]??basePainted??black
          :st.fixed&&st.spec.kind!=='static_color'?('palette' in st.spec&&st.spec.palette?.[0]||st.globals.primary):breath??sample((st.spec.kind==='rainbow_cycle'||st.spec.kind==='halo_iro')&&count>1?i/count:pt.x,pt.y,st.spec,t,unit,live.bands,live.grid));
        const c=(!draft&&!st.custom&&sent?.[index])||scale(color,intensity);
        // Keep brush colors unscaled so repeated edits never compound brightness.
        if(large)raw.current[i]=draft?.[index]??(st.spec.kind==='custom_leds'&&!st.override?.color_override
          ?scale(basePainted??black,1)
          :!st.fixed&&st.spec.kind==='ambient_screen'&&sent?.[index]&&intensity>0
            ?fromOutput(sent[index],intensity):scale(color,1));
        drawLight(ctx,layout,i,st.enabled?c:black,large&&cursor.current===i,st.palette);
      }
      if(box.current){
        const {a,b}=box.current;
        ctx.fillStyle='#c8c1ff44';ctx.strokeStyle='#e7e2ff';ctx.lineWidth=1;
        ctx.fillRect(a.x,a.y,b.x-a.x,b.y-a.y);ctx.strokeRect(a.x,a.y,b.x-a.x,b.y-a.y);
      }
    };
    const resize=()=>{
      dpr=window.devicePixelRatio||1;
      ({width,height}=sizePreview(host,el,dpr));
      if(!width||!height)return;
      hit.current=geometry(dev,width,height);
      draw(performance.now(),true);
    };
    const loop=(now:number)=>{if(visible){if(dpr!==(window.devicePixelRatio||1))resize();else draw(now);raf=requestAnimationFrame(loop)}};
    const observer=new ResizeObserver(resize);
    const visibility=new IntersectionObserver(([entry])=>{
      visible=entry.isIntersecting;
      cancelAnimationFrame(raf);
      if(visible){draw(performance.now(),true);raf=requestAnimationFrame(loop)}
    });
    redraw.current=()=>draw(performance.now(),true);
    resize();observer.observe(host);visibility.observe(host);
    return ()=>{observer.disconnect();visibility.disconnect();cancelAnimationFrame(raf)};
  },[world,count,dev,large,frames,key]);
  useLayoutEffect(()=>{
    redraw.current();
  },[enabled,globals,override,spec,fixed,custom,palette]);

  function remember(){
    future.current=[];setRedoCount(0);
    history.current=[...history.current.slice(-39),raw.current.slice(0,count)];
    setUndoCount(history.current.length);
  }
  function apply(colors:Color[]){raw.current=colors;paint?.(colors)}
  function fill(colors:Color[]){remember();apply(colors)}
  function undo(redo=false){
    const source=redo?future:history,target=redo?history:future;
    const colors=source.current.pop();
    if(colors){target.current.push(raw.current.slice(0,count));apply(colors)}
    setUndoCount(history.current.length);setRedoCount(future.current.length);
  }
  function mirrored(indices:number[]){
    return mirror?mirrorIndices(hit.current.points,indices,hit.current.center,hit.current.kind==='ram'):indices;
  }
  function at(pt:Point){
    const {points,radius}=hit.current;
    return points.findIndex(c=>Math.abs(pt.x-c.x)<=Math.max(c.w/2,radius)&&Math.abs(pt.y-c.y)<=Math.max(c.h/2,radius));
  }
  function pos(e:React.PointerEvent<HTMLCanvasElement>){
    const rect=e.currentTarget.getBoundingClientRect();
    return {x:e.clientX-rect.left,y:e.clientY-rect.top};
  }
  function highlight(i:number){
    if(cursor.current===i)return;
    cursor.current=i;
    if(caption.current)caption.current.textContent=i<0?'':('LED '+(i+1)+' / '+count);
    redraw.current();
  }
  function mark(pt:Point){
    const s=stroke.current;
    if(!s)return;
    if(box.current){box.current.b=pt;redraw.current();return}
    const indices=strokeHits(hit.current.points,s.last,pt,hit.current.radius);
    const target=at(pt);
    if(target>=0&&!indices.includes(target))indices.push(target);
    s.last=pt;
    if(!indices.length)return;
    if(!s.dirty)remember();
    s.dirty=true;
    const c=tool==='erase'?black:fromHex(brush);
    for(const i of mirrored(indices))s.colors[i]=c;
    redraw.current();
    // Keep the last stroke local on profile-backed WebHID peripherals.
    if(!dev.is_webhid_peripheral&&performance.now()-s.sent>=85){
      s.sent=performance.now();paint?.(s.colors.slice());
    }
  }
  function finish(e:React.PointerEvent<HTMLCanvasElement>){
    const s=stroke.current;
    if(!s||s.id!==e.pointerId)return;
    stroke.current=null;
    if(box.current){
      const {a,b}=box.current;box.current=undefined;
      const indices=mirrored(boxHits(hit.current.points,a,b));
      if(indices.length&&e.type!=='pointercancel'){
        remember();
        for(const i of indices)s.colors[i]=fromHex(brush);
        s.dirty=true;
      }
      redraw.current();
    }
    if(s.dirty)apply(s.colors);
  }
  const surface=<canvas ref={canvas} className={large?'hi-large':undefined}
    aria-label={large?'Paint LEDs. Use arrow keys to select, then Space to paint.':'Live LED preview'}
    tabIndex={large?0:undefined}
    onKeyDown={!large||locked?undefined:e=>{
      if(e.ctrlKey&&['z','y'].includes(e.key.toLowerCase())){e.preventDefault();undo(e.shiftKey||e.key==='y');return}
      if(['ArrowLeft','ArrowRight','ArrowUp','ArrowDown'].includes(e.key)){
        e.preventDefault();
        highlight(cursor.current<0?0:(cursor.current+count+(['ArrowLeft','ArrowUp'].includes(e.key)?-1:1))%count);
      }else if(e.key===' '||e.key==='Enter'){
        e.preventDefault();const i=Math.max(0,cursor.current);highlight(i);
        if(pick){ink(toHex(raw.current[i]??black))}
        else{const colors=raw.current.slice(0,count);for(const j of mirrored([i]))colors[j]=tool==='erase'?black:fromHex(brush);fill(colors)}
      }
    }}
    onPointerDown={!large||locked?undefined:e=>{
      if(!e.isPrimary||e.button!==0)return;
      const pt=pos(e);
      const i=at(pt);
      if(pick){if(i>=0)ink(toHex(raw.current[i]));return}
      if(tool==='box')box.current={a:pt,b:pt};
      e.currentTarget.setPointerCapture(e.pointerId);
      stroke.current={id:e.pointerId,last:pt,colors:raw.current.slice(0,count),dirty:false,sent:performance.now()};
      mark(pt);
    }}
    onPointerMove={!large?undefined:e=>{
      const pt=pos(e);
      if(stroke.current?.id===e.pointerId)mark(pt);
      highlight(at(pt));
    }}
    onPointerLeave={!large?undefined:()=>highlight(-1)}
    onPointerUp={finish} onLostPointerCapture={finish} onPointerCancel={finish}/>;
  if(!large)return <div className="hi-diagram preview-surface" ref={stage}>{surface}</div>;
  return <>
    <div className="hi-paint-heading">
      <strong>{pick?'Pick a color':custom?'Custom LEDs':'Paint LEDs'}</strong>
      <output ref={caption} className="font-mono" aria-live="polite"/>
    </div>
    <div ref={stage} className="preview-surface paint-stage">{surface}</div>
    <div className="hi-paint-tools">
      <div className="hi-paint-row">
        <label>Brush <input type="color" disabled={locked} aria-label="Brush color" value={brush} onChange={e=>{ink(e.target.value)}}/></label>
        <input className="hex" disabled={locked} aria-label="Brush hex" maxLength={7} value={hex} onBlur={()=>setHex(brush)} onChange={e=>{
          const value=e.target.value;setHex(value);
          if(/^#?[0-9a-f]{6}$/i.test(value))ink('#'+value.replace('#','').toLowerCase());
        }}/>
        {swatches.map(hex=><button key={hex} disabled={locked} className="hi-swatch" style={{background:hex}} title={hex} aria-label={'Use '+hex}
          aria-pressed={brush===hex} onClick={()=>{ink(hex)}}/>)}
      </div>
      <div className="hi-paint-row">
        {([['brush',Brush,'Brush'],['box',BoxSelect,'Box select'],['erase',Eraser,'Eraser'],['pick',Pipette,'Eyedropper']] as const).map(([k,Icon,name])=>
          <button key={k} disabled={locked} className="hi-action" aria-pressed={tool===k} onClick={()=>setTool(k)}><Icon/>{name}</button>)}
        <button disabled={locked} className="hi-action" aria-pressed={mirror} onClick={()=>setMirror(!mirror)}><FlipHorizontal2/>Mirror</button>
      </div>
      <div className="hi-paint-row">
        <button disabled={locked} className="hi-action" onClick={()=>fill(Array(count).fill(fromHex(brush)))}><PaintBucket/>Paint All</button>
        <div className="hi-gradient">
          <input type="color" disabled={locked} value={end} title="Gradient end color" aria-label="Gradient end color" onChange={e=>setEnd(e.target.value)}/>
          <button disabled={locked} className="hi-action" title="Fill from the brush color to the end color in LED order"
            onClick={()=>fill(gradient(fromHex(brush),fromHex(end),count))}>
            <span style={{background:'linear-gradient(90deg,'+brush+','+end+')'}}/> Gradient Fill
          </button>
        </div>
        <button className="hi-action" disabled={locked||!undoCount} onClick={()=>undo()}><Undo2/>Undo</button>
        <button className="hi-action" disabled={locked||!redoCount} onClick={()=>undo(true)}><Redo2/>Redo</button>
        <button disabled={locked} className="hi-action" onClick={()=>fill(Array(count).fill(black))}><Trash2/>Clear</button>
      </div>
      <p className="hi-note">{locked?'Device is locked. Unlock it to paint or modify LEDs.':tool==='box'?'Drag a box to paint the selected LEDs on release.':pick?'Choose an LED to sample its color.':'Click or drag to paint. '+(dev.is_webhid_peripheral?'This device updates when you release the brush.':'Changes apply automatically.')}</p>
    </div>
  </>;
});

const clamp01=(v:number)=>Math.min(1,Math.max(0,v));
function generateLedPositions(dev: ChannelMapping): { x: number; y: number }[] {
  const count = previewLedCount(dev);
  const radius = 0.08 * Math.min(3, Math.max(0.3, dev.scale ?? 1));
  const angle = ((dev.rotation_deg ?? 0) * Math.PI) / 180;
  const cos = Math.cos(angle);
  const sin = Math.sin(angle);
  const place = (fx: number, fy: number) => ({
    x: clamp01(dev.position.x + fx * cos - fy * sin),
    y: clamp01(dev.position.y + fx * sin + fy * cos),
  });
  if(dev.physical_positions?.length===count)return dev.physical_positions.map(p=>place(p.x*radius*3.2,p.y*radius*3.2));
  const t = dev.template;
  if (t === 'case_fan' || t === 'mirrored_fan_hub' || t === 'aio_pump') {
    return Array.from({ length: count }, (_, i) => {
      const theta = angle + (i / count) * Math.PI * 2;
      return { x: clamp01(dev.position.x + radius * Math.cos(theta)), y: clamp01(dev.position.y + radius * Math.sin(theta)) };
    });
  }
  if (t === 'ram_stick') {
    return Array.from({ length: count }, (_, i) => {
      const frac = count === 1 ? 0.5 : i / (count - 1);
      const dy = (frac - 0.5) * radius * 2.4;
      return { x: clamp01(dev.position.x - dy * sin), y: clamp01(dev.position.y + dy * cos) };
    });
  }
  const grid = (cols: number, rows: number, spreadX: number, spreadY: number) =>
    Array.from({ length: count }, (_, i) => {
      const col = i % cols;
      const row = Math.floor(i / cols);
      const fx = (cols === 1 ? 0 : col / (cols - 1) - 0.5) * radius * spreadX;
      const fy = (rows === 1 ? 0 : row / (rows - 1) - 0.5) * radius * spreadY;
      return place(fx, fy);
    });
  if (t === 'keyboard') {
    if (count === 82 && (dev.device_id === 'virtual::keyboard' || dev.device_id.includes('drunkdeer-a75'))) {
      // ANSI centers in key widths, matching the six sparse Antler rows.
      const run = (n: number, x: number) => Array.from({length: n}, (_, i) => x + i);
      const rows = [
        [0, ...run(4, 1.25), ...run(4, 5.5), ...run(4, 9.75), 14],
        [...run(13, 0), 13.5, 15.25],
        [0.25, ...run(12, 1.5), 13.75, 15.25],
        [0.375, ...run(11, 1.75), 13.375, 15.25],
        [0.625, ...run(10, 2.25), 12.625, 14.25, 15.25],
        [0.125, 1.375, 2.625, 6.375, 10, 11, 12, 13.25, 14.25, 15.25],
      ];
      return rows.flatMap((row, i) => row.map(x => {
        const arrow = (i === 4 && x === 14.25) || (i === 5 && x >= 13.25);
        const y = i === 0 ? 0 : i + (arrow ? 0.5 : 0.25);
        return place((x / 15.25 - 0.5) * radius * 3.2, (y / 5.5 - 0.5) * radius * 1.4);
      }));
    }
    const cols = Math.max(1, Math.ceil(Math.sqrt(count) * 2.2));
    const rows = Math.max(1, Math.ceil(count / cols));
    return grid(cols, rows, 3.2, 1.4);
  }
  return Array.from({ length: count }, (_, i) => {
    const frac = count === 1 ? 0.5 : i / (count - 1);
    const dx = (frac - 0.5) * radius * 2.6;
    return { x: clamp01(dev.position.x + dx * cos), y: clamp01(dev.position.y + dx * sin) };
  });
}
