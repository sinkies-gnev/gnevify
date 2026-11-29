const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const context={};context.window=context;
vm.runInNewContext(fs.existsSync(`${__dirname}/../web/loudness.js`)?fs.readFileSync(`${__dirname}/../web/loudness.js`,'utf8'):'',context);
const level=context.GnevifyLoudness;
const close=(actual,expected,tol)=>assert.ok(Math.abs(actual-expected)<tol,`got ${actual}, expected ${expected} ± ${tol}`);
function tones(amplitude,rate=48000,seconds=4,hz=1000){
 const meter=level.createMeter(rate);
 for(let offset=0;offset<rate*seconds;offset+=128){
  const left=Float32Array.from({length:Math.min(128,rate*seconds-offset)},(_,index)=>amplitude*Math.sin(2*Math.PI*hz*(offset+index)/rate));
  meter.add([left,Float32Array.from(left,x=>-x)]);
 }
 return meter;
}
test('per-track measured gains bring loud and quiet stereo tones to the same level',()=>{
 for(const [rate,volume] of [[48000,.08],[44100,.5]]){
  const m=tones(volume,rate).measure();
  close(m.lufs+20*Math.log10(level.gain(m)),-14,.05);
  close(m.lufs,20*Math.log10(volume)+.01,.2);
 }
});
test('silence is excluded by the absolute gate',()=>{
 const meter=tones(.2),before=meter.measure();
 const silence=new Float32Array(48000);
 for(let n=0;n<12;n++)meter.add([silence,silence]);
 close(meter.measure().lufs,before.lufs,.6);
 assert.equal(tones(0).measure(),null);
});
test('headroom limits boosts and unmeasured sound uses unity gain',()=>{
 assert.equal(level.gain(null),1);
 assert.ok(level.gain({lufs:-30,peak:.99})*.99<=10**(-1/20)+1e-9);
 assert.ok(level.gain({lufs:-55,peak:.001})<=10**(12/20)+1e-9);
});
