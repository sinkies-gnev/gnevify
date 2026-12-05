const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const read=name=>fs.readFileSync(`${__dirname}/../web/${name}`,'utf8');
const flush=async()=>{for(let i=0;i<8;i++)await Promise.resolve();};

function player({enabled=false,seconds=0,eq=false,normalize=false,pcm=true,antiPhase=false,audioAPI=true,ua='Chrome/130',volumeWorks=true,hls=false,history=[],fixtureTracks=null,discovery=async()=>[],mode=0}={}){
 const fixtures=fixtureTracks||[1,2,3].map(id=>({id,title:`Track ${id}`,artist:'Fixture',duration:30}));
 class Element {
  constructor(id){this.id=id;this.htmlFor={};this.listeners={};this.dataset={};this.children=[];this.attrs={};this.style={setProperty(){}};this.classList={toggle(){}};this.parentElement=this;this.value=id==='volume'?'1':'0';this.paused=true;this.currentTime=0;this.duration=30;this.readyState=0;this._volume=1;}
  get volume(){return this._volume;}
  set volume(value){if(volumeWorks)this._volume=value;}
  get src(){return this.getAttribute('src');}
  set src(value){this.setAttribute('src',value);this.readyState=4;}
  addEventListener(name,fn){(this.listeners[name]??=[]).push(fn);}
  emit(name){for(const fn of this.listeners[name]||[])fn({target:this,currentTarget:this});}
  setAttribute(name,value){this.attrs[name]=value;}
  getAttribute(name){return this.attrs[name]??null;}
  removeAttribute(name){delete this.attrs[name];}
  append(...kids){this.children.push(...kids);}
  set textContent(value){this._textContent=value;this.children=[];}
  get textContent(){return this._textContent;}
  replaceChildren(...kids){this.children=kids;}
  closest(){return this;}
  matches(){return false;}
  querySelector(){return null;}
  showModal(){this.open=true;}
  close(){this.open=false;this.emit('close');}
  remove(){}
  load(){this.currentTime=0;this.readyState=this.src?4:0;this.ended=false;}
  pause(){this.paused=true;}
  play(){this.playCalls=(this.playCalls||0)+1;if(this.playError)return Promise.reject(this.playError);this.paused=false;this.emit('playing');return Promise.resolve();}
 }
 const elements=new Map();const el=id=>{if(!elements.has(id))elements.set(id,new Element(id));return elements.get(id);};
 const stores=new Map(Object.entries({'gnevify.history':history,'gnevify.mode':mode,'gnevify.mix':enabled,'gnevify.normalize':normalize,'gnevify.crossfade':seconds,'gnevify.equalizer':{enabled:eq}}).map(([k,v])=>[k,JSON.stringify(v)]));
 const timers=new Map(),actions={},requests=[],snapshots=[],graphs=[];let serial=0,held;
 const info=id=>({url:`/tone${id}.wav`,hls});
 const modes=['tracks','playlists','artists'].map(kind=>{const x=new Element(kind);x.dataset.searchKind=kind;return x;});
 const context={document:{getElementById:el,querySelectorAll:s=>s==='[data-search-kind]'?modes:[],createElement:()=>new Element(''),createElementNS:()=>new Element(''),body:el('body')},navigator:{userAgent:ua,mediaSession:{setActionHandler:(name,fn)=>actions[name]=fn}},localStorage:{getItem:k=>stores.get(k)??null,setItem:(k,v)=>stores.set(k,v)},setTimeout:()=>0,clearTimeout(){},setInterval:fn=>{timers.set(++serial,fn);return serial;},clearInterval:id=>timers.delete(id),Float32Array};
 context.window=context;
 context.GnevifyWidget={update:json=>snapshots.push(JSON.parse(json))};
 context.GnevifyProvider={search:async()=>fixtures,stream(t){requests.push(t.id);return held?.id===t.id?held.wait:Promise.resolve(info(t.id));},groups:discovery,charts:async()=>{throw Error('chart must not be used in discovery');}};
 if(audioAPI)context.AudioContext=class {
  constructor(){this.state='running';this.sampleRate=48000;this.currentTime=0;this.destination={};}
  createAnalyser(){return {fftSize:8,connect(){},getFloatTimeDomainData(data){data.fill(pcm?(antiPhase?(this.channel===0?.2:this.channel===1?-.2:0):.2):0);}};}
  createChannelSplitter(){return {connect(analyser,channel){analyser.channel=channel;}};}
  createMediaElementSource(media){return {connect(){},media};}
  createGain(){const n={connect(){},gain:{value:1,setTargetAtTime(value){this.value=value;}}};graphs.push(n);return n;}
  createScriptProcessor(){return {connect(){},disconnect(){}};}
 };
 for(const name of ['engine.js','equalizer.js','loudness.js','app.js']){vm.runInNewContext(read(name),context,{filename:name});if(name==='equalizer.js'){const eq=context.GnevifyEQ;context.GnevifyEQ={...eq,createChain:()=>({apply(){}})};}}
 return {el,stores,actions,requests,snapshots,context,graphs,modes,hold(id){let resolve;const wait=new Promise(r=>resolve=r);held={id,wait};return ()=>{held=null;resolve(info(id));};},
 async start(index=0){el('search-input').value='tone';el('search-form').listeners.submit[0]({preventDefault(){}});await flush();el('search-results').children[0].children[index].children[0].emit('click');await flush();},
 async at(media,time){media.currentTime=time;media.emit('timeupdate');for(const fn of [...timers.values()])fn();await flush();},tick:async()=>{for(const fn of [...timers.values()])fn();await flush();},
 async end(media){media.currentTime=30;media.ended=true;media.paused=true;media.emit('ended');await flush();}};
}

test('Mix defaults off: no idle deck loads and ordinary ended advances',async()=>{
 const p=player();await p.start();await p.at(p.el('audio'),29.5);assert.deepEqual(p.requests,[1]);
 await p.end(p.el('audio'));assert.equal(p.el('track-title').textContent,'Track 2');
});
test('Mix overlaps advancing tracks, transfers ownership once and reuses the idle deck',async()=>{
 const p=player({enabled:true});await p.start();const a=p.el('audio'),b=p.el('audio-mix');
 await p.at(a,22);assert.equal(b.src,'/tone2.wav');assert.equal(b.paused,true);
 await p.at(a,28.85);assert.equal(a.volume,1);assert.equal(b.paused,false);assert.equal(b.volume,0);
 await p.at(b,.3);await p.at(a,29.2);assert.ok(a.volume<1&&a.volume>0);assert.ok(b.volume>0&&b.volume<1);
 assert.equal(p.el('track-title').textContent,'Track 1');
 await p.end(a);assert.equal(p.el('track-title').textContent,'Track 2');assert.equal(a.src,null);assert.equal(b.volume,1);assert.equal(b.currentTime,.3);
 await p.at(b,22);assert.equal(a.src,'/tone3.wav');
});

test('blocked incoming play leaves full gain and ordinary advancement',async()=>{
 const p=player({enabled:true});await p.start();const a=p.el('audio'),b=p.el('audio-mix');
 await p.at(a,22);b.playError={name:'NotAllowedError'};await p.at(a,29);
 assert.equal(a.volume,1);assert.equal(b.src,null);await p.end(a);
 assert.equal(p.el('track-title').textContent,'Track 2');assert.equal(a.src,'/tone2.wav');
});
test('manual Next invalidates a pending stream and advances once',async()=>{
 const p=player({enabled:true});await p.start();const a=p.el('audio'),b=p.el('audio-mix');
 const release=p.hold(2);await p.at(a,22);p.el('next').emit('click');release();await flush();
 assert.equal(b.src,null);assert.equal(a.src,'/tone2.wav');assert.equal(p.el('track-title').textContent,'Track 2');
 await p.end(a);assert.equal(p.el('track-title').textContent,'Track 3');
});
test('seek and Media Session pause drop the overlap and restore master gain',async()=>{
 const p=player({enabled:true});await p.start();const a=p.el('audio'),b=p.el('audio-mix');
 await p.at(a,22);await p.at(a,29);await p.at(b,.3);await p.at(a,29.3);
 p.el('volume').value='.5';p.el('volume').emit('input');assert.ok(Math.abs(a.volume+b.volume-.5)<1e-7);
 p.actions.seekto({seekTime:19});assert.equal(a.currentTime,19);assert.equal(b.src,null);assert.equal(a.volume,.5);
 await p.at(a,22);await p.at(a,29);p.actions.pause();assert.ok(a.paused&&b.paused);assert.equal(b.src,null);assert.equal(a.volume,.5);
});
test('a stalled incoming clock does not produce a fade or eat the next track',async()=>{
 const p=player({enabled:true});await p.start();const a=p.el('audio'),b=p.el('audio-mix');
 await p.at(a,22);await p.at(a,29);await p.at(a,29.6);assert.equal(a.volume,1);assert.equal(b.src,null);
 await p.end(a);assert.equal(p.el('track-title').textContent,'Track 2');
});
test('crossfade without Mix honors the slider and preserves queue order',async()=>{
 const p=player({seconds:5});await p.start();const a=p.el('audio'),b=p.el('audio-mix');
 await p.at(a,20);await p.at(a,24.9);assert.ok(b.paused);await p.at(a,25);assert.equal(b.paused,false);
 b.currentTime=2.5;await p.at(a,27.5);assert.equal(a.volume,.5);assert.equal(b.volume,.5);
});
test('unsupported host or volume implementation leaves ordinary playback intact',async()=>{
 for(const opts of [{ua:'iPhone Safari',audioAPI:false},{volumeWorks:false,audioAPI:false}]){
  const p=player({enabled:true,seconds:8,...opts});await p.start();const a=p.el('audio');
  assert.equal(p.el('wave-mix').disabled,true);assert.equal(p.el('wave-mix').getAttribute('aria-pressed'),'false');
  await p.at(a,29.5);assert.deepEqual(p.requests,[1]);await p.end(a);assert.equal(a.src,'/tone2.wav');
 }
});
test('enabling EQ mid-overlap cancels it and routes foreground through its separate element',async()=>{
 const p=player({enabled:true});await p.start();const a=p.el('audio'),b=p.el('audio-mix');
 await p.at(a,22);await p.at(a,29);p.el('eq-enabled').checked=true;p.el('eq-enabled').onchange();await flush();
 const eq=p.el('audio-eq');assert.equal(eq.src,'/tone1.wav');assert.equal(b.src,null);assert.ok(a.paused);
 eq.emit('loadedmetadata');assert.equal(eq.currentTime,29);
 await p.at(eq,29.5);assert.deepEqual(p.requests,[1,2,2]);
 assert.equal(p.el('audio-eq-mix').src,'/tone2.wav');
 await p.end(eq);assert.equal(eq.src,'/tone2.wav');
});
test('Mix toggle persists and can cancel an active transition without a skip',async()=>{
 const p=player();await p.start();const a=p.el('audio'),b=p.el('audio-mix');
 p.el('wave-mix').emit('click');assert.equal(p.stores.get('gnevify.mix'),'true');
 await p.at(a,22);await p.at(a,29);assert.equal(b.paused,false);
 p.el('wave-mix').emit('click');assert.equal(p.stores.get('gnevify.mix'),'false');assert.equal(b.src,null);assert.equal(a.paused,false);assert.equal(p.el('track-title').textContent,'Track 1');
});

test('widget receives playback changes and delegates its controls to the current queue',async()=>{
 const p=player();assert.deepEqual(p.snapshots,[{title:'',artist:'',playing:false,art:''}]);
 await p.start();assert.deepEqual(p.snapshots.at(-1),{title:'Track 1',artist:'Fixture',playing:true,art:''});
 const command=p.context.GnevifyWidgetCommand;
 assert.equal(command('unexpected'),false);assert.equal(command('toggle'),true);
 assert.equal(p.snapshots.at(-1).playing,false);
 assert.equal(command('next'),true);await flush();
 assert.equal(p.snapshots.at(-1).title,'Track 2');assert.equal(p.snapshots.at(-1).playing,true);
 const n=p.snapshots.length;await p.at(p.el('audio'),2);assert.equal(p.snapshots.length,n);
});

test('EQ keeps crossfade active on two independent processed decks',async()=>{
 const p=player({seconds:5,eq:true});await p.start();const a=p.el('audio-eq'),b=p.el('audio-eq-mix');
 await p.at(a,20);assert.equal(b.src,'/tone2.wav');await p.at(a,25);
 assert.equal(b.paused,false);assert.equal(b.volume,1);
 b.currentTime=2.5;await p.at(a,27.5);
 assert.equal(p.graphs[0].gain.value,.5);assert.equal(p.graphs[1].gain.value,.5);
 await p.end(a);assert.equal(p.el('track-title').textContent,'Track 2');assert.equal(p.graphs[1].gain.value,1);
});
test('normalization can activate its processing route with EQ disabled',async()=>{
 const p=player();await p.start();const a=p.el('audio'),b=p.el('audio-eq');
 await p.at(a,8);p.el('normalize-enabled').checked=true;p.el('normalize-enabled').emit('change');await flush();
 assert.equal(p.stores.get('gnevify.normalize'),'true');assert.equal(b.src,'/tone1.wav');
 b.emit('loadedmetadata');assert.equal(b.currentTime,8);assert.ok(a.paused);
 assert.equal(p.el('normalize-status').textContent,'Измеряем громкость трека…');
});

test('WebKit crossfade uses verified PCM and graph gains when element volume is ignored',async()=>{
 const p=player({seconds:5,ua:'iPhone Safari',volumeWorks:false});await p.start();
 const a=p.el('audio-eq'),b=p.el('audio-eq-mix');
 await p.at(a,20);assert.equal(b.src,'/tone2.wav');await p.at(a,25);
 b.currentTime=2.5;await p.at(a,27.5);
 assert.equal(a.volume,1);assert.equal(b.volume,1);
 assert.equal(p.graphs[0].gain.value,.5);assert.equal(p.graphs[1].gain.value,.5);
});
test('silent WebKit graph returns to the dry route at the current position',async()=>{
 const p=player({seconds:5,ua:'iPhone Safari',volumeWorks:false,pcm:false});await p.start();
 const a=p.el('audio-eq'),dry=p.el('audio');
 for(let n=1;n<=4;n++)await p.at(a,n);
 assert.equal(dry.src,'/tone1.wav');dry.emit('loadedmetadata');assert.equal(dry.currentTime,4);
 assert.equal(p.el('crossfade-hint').textContent,'Для этого потока переход недоступен');
});


test('changing crossfade does not reload unsupported native HLS',async()=>{
 const p=player({ua:'iPhone Safari',volumeWorks:false,hls:true});await p.start();
 const dry=p.el('audio'), slider=p.el('crossfade');await p.at(dry,8);
 const playCalls=dry.playCalls;
 for(const seconds of [2,4,6]){slider.value=seconds;slider.emit('input');await flush();}
 assert.equal(dry.currentTime,8);
 assert.equal(dry.playCalls,playCalls);
 assert.equal(dry.paused,false);
});
test('slider does not retry a WebKit graph that already fell back after silence',async()=>{
 const p=player({seconds:5,ua:'iPhone Safari',volumeWorks:false,pcm:false});await p.start();
 const processed=p.el('audio-eq'),dry=p.el('audio');
 for(let n=1;n<=4;n++)await p.at(processed,n);
 dry.emit('loadedmetadata');
 p.el('crossfade').value=8;p.el('crossfade').emit('input');await flush();
 assert.equal(processed.src,null);
 assert.equal(dry.currentTime,4);
 assert.equal(dry.paused,false);
});
test('opposite-polarity stereo is valid PCM on both processed decks',async()=>{
 const p=player({seconds:5,ua:'iPhone Safari',volumeWorks:false,antiPhase:true});await p.start();
 const a=p.el('audio-eq'),b=p.el('audio-eq-mix');
 await p.at(a,20);await p.at(a,25);b.currentTime=2.5;await p.at(a,27.5);
 assert.equal(p.graphs[0].gain.value,.5);
 assert.equal(p.graphs[1].gain.value,.5);
});


test('empty provider configuration fails before making a request',async()=>{
 const source=fs.readFileSync(`${__dirname}/../web/provider-api.js`,'utf8');
 const context={GnevifyEngine:{parse:()=>null},GnevifyPublicClient:'',fetch:()=>{throw Error('request should not run')}};
 context.window=context;context.URL=URL;
 vm.runInNewContext(source,context);
 await assert.rejects(()=>context.GnevifyProvider.search('fixture'),/Каталог недоступен/);
});


test('the playing track can be saved directly to a playlist',async()=>{
 const p=player();await p.start();
 p.el('now-add').emit('click');
 const sheet=p.el('body').children.at(-1);
 assert.equal(sheet.getAttribute('aria-label'),'Добавить в плейлист');
 const controls=sheet.children[0].children;
 controls.find(el=>el.placeholder==='Название нового плейлиста').value='Из волны';
 controls.find(el=>el.textContent==='Создать и добавить').emit('click');
 assert.equal(JSON.parse(p.stores.get('gnevify.lists'))[0].tracks[0].id,1);
});


test('playlist search opens a detail page without starting playback',async()=>{
 const p=player();
 p.context.GnevifyProvider.searchPlaylists=async()=>[{id:7,name:'Night set',count:5}];
 p.context.GnevifyProvider.playlist=async id=>{assert.equal(id,7);return {id,name:'Night set',tracks:[]};};
 p.el('search-input').value='night';p.modes[1].emit('click');await flush();
 const result=p.el('search-results').children[0];assert.equal(result.getAttribute('aria-label'),'Night set');result.emit('click');await flush();
 assert.equal(p.el('view-playlist').hidden,false);
 assert.deepEqual(p.requests,[]);
});
test('current artist opens a dedicated page without changing playback',async()=>{
 const p=player();await p.start();
 p.context.GnevifyProvider.artistTracks=async t=>{assert.equal(t.id,1);return [];};
 p.el('now-artist').emit('click');await flush();
 assert.equal(p.el('view-artist').hidden,false);
 assert.equal(p.el('artist-heading').textContent,'Fixture');
 assert.deepEqual(p.requests,[1]);
});


test('personal wave rotates its intentional seeds on refresh without using autoplay history',async()=>{
 const tracks=Array.from({length:7},(_,i)=>({id:i+1,title:`Seed ${i+1}`,artist:`Artist ${i+1}`,genre:'Rap'}));
 const calls=[];
 const p=player({history:[{...tracks[0],auto:true},...tracks.slice(1)],discovery:async seeds=>{
  calls.push(Array.from(seeds,s=>s.id));return Array.from(seeds,seed=>({seed,tracks:[{...seed,id:100+seed.id,title:`Discovery ${seed.id}`,artist:`New ${seed.id}`}]}));
 }});
 p.el('wave-refresh').emit('click');await flush();await flush();
 assert.deepEqual(calls[0],[2,3,4,5,6]);
 p.el('wave-refresh').emit('click');await flush();await flush();
 assert.deepEqual(calls[2],[7,2,3,4,5]);
 assert.ok(calls.every(seeds=>seeds.every(id=>id>=2&&id<=7)));
});


test('wave continues through multiple new batches before the original queue drains',async()=>{
 const seeds=[{id:80,title:'Anchor',artist:'Listener pick',genre:'Hip Hop'}];
 const make=(first,count)=>Array.from({length:count},(_,i)=>({id:first+i,title:`Wave ${first+i}`,artist:`Act ${first+i}`,genre:'Hip Hop',duration:30}));
 let calls=0;
 const p=player({history:seeds,discovery:async selected=>[{seed:selected[0],tracks:make(100+(calls++)*20,17)}]});
 p.el('wave-start').emit('click');await flush();
 const a=p.el('audio');await p.end(a);await p.end(a);
 assert.ok(calls>=2,'refill should start while more than ten tracks remain');
 for(let i=0;i<32;i++)await p.end(a);
 assert.equal(p.requests.length,35);
 assert.equal(new Set(p.requests).size,35);
 assert.ok(calls>=3);
});
