import type {HaloConfig} from './settings';
import {hex} from './room.ts';

type Override = NonNullable<HaloConfig['device_overrides']>[string];

/** Value for a device's effect menu. A saved color wins over a saved effect, as in the engine. */
export function effectChoice(ov?:Override|null):string{
  if(ov?.color_override)return 'color';
  const kind=ov?.effect_override?.kind;
  return kind==='static_color'?'solid_color':kind??'';
}

/** The saved lighting that stops a device from following the scene, or null if it follows. */
export function savedLighting(ov:Override|null|undefined,labels:Partial<Record<string,string>>):{text:string;color?:string}|null{
  if(ov?.color_override){
    const color=hex(ov.color_override);
    return {text:'Saved color '+color.toUpperCase(),color};
  }
  const choice=effectChoice(ov);
  return choice?{text:'Saved effect: '+(labels[choice]??choice)}:null;
}
