const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs'),vm=require('node:vm');
const w={};vm.runInNewContext(fs.readFileSync(`${__dirname}/../web/visual-eq.js`,'utf8'),{window:w});
const editor=w.GnevifyEQEditor;
test('point drag maps to half-decibels and clamps at both ends',()=>{
 const box={top:100,height:240};
 for(const [y,expected] of [[20,12],[100,12],[165,5.5],[220,0],[323,-10.5],[350,-12]])assert.equal(editor.gainAt(y,box),expected);
 assert.equal(editor.gainAt(20,{top:0,height:0}),null);
});
test('dragging from an off-centre grab preserves the initial gain and tracks movement',()=>{
 const box={top:100,height:240};
 assert.equal(editor.gainAt(207,box,17),3);
 assert.equal(editor.gainAt(182,box,17),5.5);
});
test('gain handles and graph share a fixed scale independent of preamp',()=>{
 assert.deepEqual([-12,0,12].map(editor.position),[100,50,0]);
});

test('initial paint keeps the drag hint until a band is selected',()=>{
 class Fake {
  constructor(){this.style={};this.dataset={};this.children=[];this.events={};}
  append(child){this.children.push(child);}
  setAttribute(){} removeAttribute(){}
  addEventListener(name,fn){this.events[name]=fn;}
 }
 const names=['.eq-plot','.eq-point-controls','.eq-response-frequencies','.eq-response-line','.eq-response-fill','.eq-response-bands','.eq-readout'];
 const parts=Object.fromEntries(names.map(name=>[name,new Fake()]));
 parts['.eq-readout'].textContent='Потяни за точку';
 const chart=new Fake();chart.querySelector=name=>parts[name];chart.ownerDocument={createElement:()=>new Fake()};
 const paint=editor.mount(chart,[31,62],()=>{},()=>{});
 paint({enabled:true,preamp:12,gains:[-6,3]});
 assert.equal(parts['.eq-readout'].textContent,'Потяни за точку');
 parts['.eq-point-controls'].children[1].children[0].events.focus();
 assert.equal(parts['.eq-readout'].textContent,'62 Гц · +3 дБ');
});
