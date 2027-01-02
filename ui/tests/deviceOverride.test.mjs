import test from 'node:test'
import assert from 'node:assert/strict'
import {effectChoice,savedLighting} from '../src/deviceOverride.ts'
const pink={r:212,g:78,b:208}
const labels={starlight:'Starlight',solid_color:'Solid Color'}

test('a device without saved lighting follows the scene',()=>{
  for(const ov of [undefined,null,{},{color_override:null,effect_override:null},{brightness_override:0.5}]){
    assert.equal(effectChoice(ov),'')
    assert.equal(savedLighting(ov,labels),null)
  }
})

test('a saved color is reported, even over a saved effect',()=>{
  for(const ov of [{color_override:pink},{color_override:pink,effect_override:{kind:'starlight'}}]){
    assert.equal(effectChoice(ov),'color')
    assert.deepEqual(savedLighting(ov,labels),{text:'Saved color #D44ED0',color:'#d44ed0'})
  }
})

test('a saved effect is named, and static color shows as Solid Color',()=>{
  assert.deepEqual(savedLighting({effect_override:{kind:'starlight'}},labels),{text:'Saved effect: Starlight'})
  assert.equal(effectChoice({effect_override:{kind:'static_color'}}),'solid_color')
  assert.deepEqual(savedLighting({effect_override:{kind:'static_color'}},labels),{text:'Saved effect: Solid Color'})
})
