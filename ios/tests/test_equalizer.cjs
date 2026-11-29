const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const sandbox={window:{}};
const source=fs.existsSync(`${__dirname}/equalizer.js`)?`${__dirname}/equalizer.js`:`${__dirname}/../web/equalizer.js`;
if(fs.existsSync(source))vm.runInNewContext(fs.readFileSync(source,'utf8'),sandbox);
const eq=sandbox.window.GnevifyEQ;
test('10 desktop bands and all seven presets are available',()=>{
 assert.ok(eq,'equalizer module is missing');
 assert.deepEqual(Array.from(eq.bands),[31,62,125,250,500,1000,2000,4000,8000,16000]);
 assert.equal(eq.presets.length,7);
 assert.ok(eq.presets.every(p=>p.gains.length===10));
});
test('configuration clamps preamp and bands, and ignores malformed input',()=>{
 const v=eq.clean({enabled:true,preamp:60,gains:[-55,3,'7',Infinity]});
 assert.equal(v.enabled,true); assert.equal(v.preamp,12);
 assert.deepEqual(Array.from(v.gains),[-12,3,0,0,0,0,0,0,0,0]);
 assert.equal(eq.clean(null).enabled,false);
});
test('processing connects ten peaking filters in series and bypass is unity',()=>{
 const path=[];
 function param(){return {value:0,setTargetAtTime(v){this.value=v;}};}
 const ctx={sampleRate:48000,currentTime:2,destination:{id:'out'},createGain:()=>({id:'preamp',gain:param(),connect(x){path.push([this.id,x.id]);}}),createBiquadFilter:()=>({id:'band',frequency:param(),Q:param(),gain:param(),connect(x){path.push([this.id,x.id]);}})};
 const input={id:'in',connect(x){path.push([this.id,x.id]);}};
 const chain=eq.createChain(ctx,input);
 assert.equal(path.length,12); assert.equal(path.at(-1)[1],'out');
 chain.apply({enabled:true,preamp:-6,gains:Array(10).fill(4)});
 assert.ok(Math.abs(chain.preamp.gain.value-10**(-6/20))<1e-9);
 assert.deepEqual(Array.from(chain.filters,b=>b.gain.value),Array(10).fill(4));
 assert.deepEqual(Array.from(chain.filters,b=>b.frequency.value),Array.from(eq.bands));
 chain.apply({enabled:false,preamp:5,gains:Array(10).fill(8)});
 assert.equal(chain.preamp.gain.value,1);
 assert.ok(chain.filters.every(f=>f.gain.value===0));
});
