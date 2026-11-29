(()=>{
'use strict';
const bands=Object.freeze([31,62,125,250,500,1000,2000,4000,8000,16000]);
const presets=Object.freeze([
 ['Плоский',[0,0,0,0,0,0,0,0,0,0]],
 ['Басы',[6,5,4,2,0,0,0,0,0,0]],
 ['Вокал',[-2,-1,0,2,4,4,2,0,-1,-2]],
 ['Электроника',[5,4,1,0,-2,1,2,3,4,5]],
 ['Рок',[4,3,1,0,-1,1,3,4,3,2]],
 ['Акустика',[3,2,0,1,2,3,2,1,2,3]],
 ['Ночь',[-3,-2,0,2,3,3,2,1,-1,-3]],
].map(([name,gains])=>Object.freeze({name,gains:Object.freeze(gains)})));
const db=value=>Number.isFinite(value)?Math.max(-12,Math.min(12,value)):0;
function clean(value){
 const gains=Array.isArray(value?.gains)?value.gains:[];
 return {enabled:value?.enabled===true,preamp:db(value?.preamp),gains:bands.map((_,i)=>db(gains[i]))};
}
function createChain(ctx,input,output=ctx.destination){
 const preamp=ctx.createGain(); input.connect(preamp);
 let tail=preamp;
 const filters=bands.map(hz=>{
  const f=ctx.createBiquadFilter();f.type='peaking';f.frequency.value=Math.min(hz,ctx.sampleRate*0.49); f.Q.value=1.4;
  tail.connect(f);tail=f;return f;
 });
 tail.connect(output);
 function apply(value){
  const v=clean(value),time=ctx.currentTime;
  const gains=v.enabled?v.gains:bands.map(()=>0);
  preamp.gain.setTargetAtTime(10**((v.enabled?v.preamp:0)/20),time,0.015);
  filters.forEach((f,i)=>f.gain.setTargetAtTime(gains[i],time,0.015));
 }
 return {preamp,filters,apply};
}
window.GnevifyEQ=Object.freeze({bands,presets,clean,createChain});
})();
