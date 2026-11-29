(()=>{
'use strict';
const $=id=>document.getElementById(id),E=window.GnevifyEngine,S=window.GnevifyProvider;
if(!E||!S)throw new Error('GNEVIFY assets missing');
const modes=['По порядку','Обычное перемешивание','Умное перемешивание'];
function load(k,d){try{return JSON.parse(localStorage.getItem('gnevify.'+k))??d;}catch{return d;}}
function save(k,d){try{localStorage.setItem('gnevify.'+k,JSON.stringify(d));}catch{toast('Не удалось сохранить данные на устройстве');}}
const slim=t=>({id:t.id,artist:t.artist,title:t.title,duration:t.duration,owner:t.owner||0,genre:t.genre||'',tags:t.tags||'',art:validArt(t.art)});
let mode=load('mode',0);if(!modes[mode])mode=0;
let likes=load('likes',[]),lists=load('lists',[]),history=load('history',[]),q=null,openList=null,activeView='wave',waveRows=[],dailyDay='',dailyBusy=false,waveBusy=false;
let refill=0,loadEpoch=0,hls=null,pending=false,wanted=false,retry=0,fail=0,record={id:0,read:0,last:0,done:false},toastTimer,searchEpoch=0;
const fmt=s=>{s=Math.floor(Number(s)||0);return Math.floor(s/60)+':'+String(s%60).padStart(2,'0');};
const node=(tag,cls,text)=>{const n=document.createElement(tag);if(cls)n.className=cls;if(text!==undefined)n.textContent=text;return n;};
function button(text,cls,fn){const n=node('button',cls,text);n.type='button';n.addEventListener('click',fn);return n;}
function status(target,text){if(target)target.replaceChildren(node('p','empty-state status-row',text));}
function validArt(s){return /^https:\/\/i1\.sndcdn\.com\/[a-zA-Z0-9_.%/-]+$/.test(s||'')?s:'';}
function text(id,msg){const n=$(id);if(n)n.textContent=msg;}
function toast(msg){const n=$('toast');if(!n)return;n.hidden=false;n.textContent=msg;n.dataset.visible='true';clearTimeout(toastTimer);toastTimer=setTimeout(()=>{n.hidden=true;n.dataset.visible='false';},2400);}
function unique(items){const seen=new Set();return items.filter(t=>t?.id&&!seen.has(t.id)&&seen.add(t.id));}
function recentSeeds(){return unique([...history.filter(t=>!t.auto),...likes,...lists.flatMap(l=>l.tracks)]).slice(0,5);}
function view(name){if(!$("view-"+name))return;activeView=name;for(const k of ['wave','daily','search','library','about']){const active=k===name;const el=$('view-'+k);el.hidden=!active;el.classList.toggle('active',active);el.classList.toggle('is-active',active);}
 document.querySelectorAll('[data-view]').forEach(el=>{const b=el.dataset.view===name;el.setAttribute('aria-current',b?'page':'false');el.setAttribute('aria-selected',String(b));el.classList.toggle('active',b);el.classList.toggle('is-active',b);});
 const main=$('main');if(main)main.scrollTop=0;if(name==='daily')void daily();if(name==='library')library();
}
function trackRows(root,items, opts={}){
 if(!root)return;root.replaceChildren();if(!items.length){status(root,opts.empty||'Здесь пока нет треков');return;}
 const list=node('ul','track-list');root.append(list);
 for(const [i,t] of items.entries()){
  const row=node('li','track-row');const control=button('','row-main',()=>start(items,i,!!opts.radio));control.setAttribute('aria-label',`Слушать: ${t.title}, ${t.artist}`);
  const cover=node('span','cover','♪');if(validArt(t.art)){const img=node('img');img.alt='';img.loading='lazy';img.src=t.art;img.addEventListener('error',()=>img.remove());cover.append(img);}
  const labels=node('span','track-copy track-meta');labels.append(node('strong','track-title',t.title),node('span','track-artist',t.artist));control.append(cover,labels);
  const add=button('＋','track-action icon-button',()=>addTrack(t));add.setAttribute('aria-label','Добавить в плейлист');
  const heart=button(liked(t)?'♥':'♡','track-action icon-button',()=>{toggleLike(t);heart.textContent=liked(t)?'♥':'♡';});heart.setAttribute('aria-label','Мне нравится');
  row.append(control,node('span','row-end',fmt(t.duration)),heart,add);
  if(opts.remove){const rm=button('×','track-action icon-button',()=>opts.remove(i));rm.setAttribute('aria-label','Убрать из плейлиста');row.append(rm);}list.append(row);
 }
}
function liked(t){return likes.some(x=>x.id===t.id);}
function toggleLike(t){if(liked(t))likes=likes.filter(x=>x.id!==t.id);else likes.unshift(slim(t));save('likes',likes);if(activeView==='library')library();render();}
function newList(name){name=String(name||'').trim().slice(0,90);if(!name)return null;const item={id:String(Date.now())+Math.random().toString(36).slice(2,8),name,tracks:[]};lists.unshift(item);save('lists',lists);return item;}
function addTrack(t){
 const picker=node('dialog','sheet playlist-picker');const form=node('form');form.method='dialog';form.append(node('h2','', 'Добавить в плейлист'));
 const choices=node('div','playlist-options');for(const list of lists)choices.append(button(list.name,'button',()=>{if(!list.tracks.some(x=>x.id===t.id)){list.tracks.push(slim(t));save('lists',lists);}picker.close();toast('Добавлено в «'+list.name+'»');if(activeView==='library')library();}));form.append(choices);
 const input=node('input','playlist-name');input.placeholder='Название нового плейлиста';input.maxLength=90;input.setAttribute('aria-label','Название нового плейлиста');const create=button('Создать и добавить','button',()=>{const list=newList(input.value);if(!list)return input.focus();list.tracks.push(slim(t));save('lists',lists);picker.close();toast('Плейлист создан');if(activeView==='library')library();});
 form.append(input,create,button('Отмена','button',()=>picker.close()));picker.append(form);document.body.append(picker);picker.addEventListener('close',()=>picker.remove(),{once:true});picker.showModal();
}
function exportList(list){const doc={format:'gnevify-playlist',version:1,name:list.name,tracks:list.tracks.map(({id,artist,title,duration})=>({id,artist,title,duration}))};const blob=new Blob([JSON.stringify(doc,null,2)],{type:'application/json'});const filename=list.name.replace(/[<>:\x22/\\|?*]/g,'_')+'.json';const file=new File([blob],filename,{type:blob.type});if(navigator.canShare?.({files:[file]})){void navigator.share({files:[file]}).catch(e=>{if(e.name!=='AbortError')toast('Не удалось сохранить плейлист');});return;}const a=node('a');a.download=filename;const url=URL.createObjectURL(blob);a.href=url;a.click();setTimeout(()=>URL.revokeObjectURL(url),2000);}
function library(){const root=$('library-results');if(!root)return;root.replaceChildren();
 if(openList==='likes'){root.append(button('‹ Медиатека','button',()=>{openList=null;library();}));const r=node('div');root.append(r);trackRows(r,likes,{empty:'Отмечай понравившиеся треки сердечком'});return;}
 const list=lists.find(l=>l.id===openList);if(list){const toolbar=node('div','library-toolbar');toolbar.append(button('‹ Медиатека','button',()=>{openList=null;library();}),node('h2','',list.name));
 if(list.tracks.length)toolbar.append(button('Слушать','button',()=>start(list.tracks,0)));if(list.tracks.length)toolbar.append(button('Экспорт JSON','button',()=>exportList(list)));toolbar.append(button('Удалить плейлист','button',()=>{if(!confirm('Удалить «'+list.name+'»?'))return;lists=lists.filter(l=>l!==list);openList=null;save('lists',lists);library();}));root.append(toolbar);const r=node('div');root.append(r);trackRows(r,list.tracks,{remove:i=>{list.tracks.splice(i,1);save('lists',lists);library();}});return;}
 root.append(button('♡  Лайкнутые · '+likes.length,'playlist-card button',()=>{openList='likes';library();}));for(const l of lists)root.append(button(`${l.name} · ${l.tracks.length}`,'playlist-card button',()=>{openList=l.id;library();}));
}
function dateKey(){const d=new Date();return `${d.getFullYear()}-${d.getMonth()+1}-${d.getDate()}`;}
async function daily(){const root=$('daily-results');if(!root||dailyBusy||dailyDay===dateKey())return;const seeds=recentSeeds();if(!seeds.length){status(root,'Сначала послушай, лайкни или сохрани несколько треков.');return;}
 const today=dateKey();dailyBusy=true;status(root,'Собираем миксы дня…');
 try{const groups=await S.groups(seeds);const used=new Set();const mixes=[];for(const g of groups){let tracks=E.rank([g],used,12);if(tracks.length<3)continue;tracks.forEach(t=>used.add(t.id));mixes.push({title:E.genre(g.seed.genre)?`${g.seed.genre} · ${g.seed.artist}`:`Близкие по звучанию · ${g.seed.artist}`,tracks});if(mixes.length===4)break;}
 root.replaceChildren();if(!mixes.length){status(root,'Пока мало похожих треков для микса.');root.append(button('Обновить','button',()=>daily()));return;}
 for(const m of mixes){const card=node('article','mix-card');const head=node('div','mix-head');const info=node('div','mix-info');info.append(node('span','eyebrow','МИКС ДНЯ'),node('h3','',m.title));head.append(info,button('Слушать','button',()=>start(m.tracks,0)));card.append(head);const details=node('details');details.append(node('summary','',`${m.tracks.length} треков`));const r=node('div');details.append(r);trackRows(r,m.tracks);card.append(details);root.append(card);}
 dailyDay=today;
 }catch(e){status(root,'Не удалось собрать миксы. '+e.message);root.append(button('Повторить','button',()=>daily()));}finally{dailyBusy=false;}}
async function wave(){if(waveBusy)return;const root=$('wave-results');const seeds=recentSeeds();waveBusy=true;status(root,'Подбираем треки…');const epoch=loadEpoch;try{
 const tracks=seeds.length?E.rank(await S.groups(seeds),new Set(history.slice(0,25).map(t=>t.id))):await S.charts().catch(()=>[]);
 if(!tracks.length){status(root, seeds.length?'Недостаточно подходящих треков. Попробуй добавить больше музыки.':'Начни с поиска — после первых прослушиваний появится личная волна.');return;}
 waveRows=tracks;trackRows(root,tracks,{radio:true});if(epoch===loadEpoch)start(tracks,0,true);
 }catch(e){status(root,e.message);}finally{waveBusy=false;}}
// Equalizer dialog and local settings. The audio route supplies the live DSP callback.
const EQ=window.GnevifyEQ;
let eqState=EQ.clean(load('equalizer',null));
function bindEqualizer(apply){
 const dialog=$('equalizer'),enabled=$('eq-enabled'),presetRoot=$('eq-presets'),bandRoot=$('eq-bands');
 let opener=null;
 const fmtDb=x=>`${x>0?'+':''}${String(x).replace('.',',')} дБ`;
 const freq=x=>x<1000?`${x} Гц`:`${x/1000} кГц`;
 const setValue=(input,output,value)=>{input.value=String(value);output.value=fmtDb(value);input.style.setProperty('--fill',`${(value+12)/24*100}%`);};
 const presetButtons=EQ.presets.map(p=>{
  const b=button(p.name,'button',()=>change({...eqState,enabled:true,gains:p.gains}));
  presetRoot.append(b);return b;
 });
 const rows=EQ.bands.map((hz,i)=>{
  const name=freq(hz), id='eq-band-'+i, row=node('div','eq-control'), header=node('div');
  const label=node('label','',name), output=node('output'), input=node('input','slider');
  label.htmlFor=id;output.htmlFor.value=id;
  Object.assign(input,{type:'range',id,min:'-12',max:'12',step:'0.5'});
  input.oninput=()=>{const gains=eqState.gains.slice();gains[i]=Number(input.value);change({...eqState,gains});};
  header.append(label,output);row.append(header,input);bandRoot.append(row);return [input,output];
 });
 function paint(){
  enabled.checked=eqState.enabled;
  setValue($('eq-preamp'),$('eq-preamp-value'),eqState.preamp);
  rows.forEach(([input,output],i)=>setValue(input,output,eqState.gains[i]));
  presetButtons.forEach((b,i)=>b.setAttribute('aria-pressed',String(eqState.gains.every((v,n)=>v===EQ.presets[i].gains[n]))));
  text('eq-summary',eqState.enabled?'Вкл.':'Выкл.');
 }
 function change(next){const previous=eqState;eqState=EQ.clean(next);save('equalizer',eqState);paint();apply(previous);}
 enabled.onchange=()=>change({...eqState,enabled:enabled.checked});
 $('eq-preamp').oninput=e=>change({...eqState,preamp:Number(e.target.value)});
 for(const id of ['eq-open','now-eq'])on(id,'click',e=>{if(!dialog.open){opener=e.currentTarget;dialog.showModal();}});
 on('equalizer','close',()=>opener?.focus());
 paint();
}

// Keep an unprocessed element for sources that WebKit cannot route through Web Audio.
const plainAudio=$('audio'), processedAudio=$('audio-eq');
processedAudio.disableRemotePlayback=true;
let audio=plainAudio, audioContext=null, eqChain=null, eqAnalyser=null, eqSamples=null;
let streamInfo=null, eqFallback=false, routeEpoch=0, watchdog=0, seekRestore=0;
function prepareEQ(){
 try{
  if(!audioContext){
   const Audio=window.AudioContext||window.webkitAudioContext;
   if(!Audio)return false;
   audioContext=new Audio();
   eqAnalyser=audioContext.createAnalyser();eqSamples=new Float32Array(eqAnalyser.fftSize);
   eqAnalyser.connect(audioContext.destination);
   eqChain=EQ.createChain(audioContext,audioContext.createMediaElementSource(processedAudio),eqAnalyser);
   eqChain.apply(eqState);
  }
  if(audioContext.state!=='running')void audioContext.resume().catch(()=>{});
  return !!eqChain;
 }catch{return false;}
}
function eqStatus(){
 if(!eqState.enabled){text('eq-status','');return;}
 text('eq-status',!streamInfo?'Применится при воспроизведении':eqFallback?'Для этого потока эквалайзер недоступен. Трек играет без обработки.':audio===processedAudio?'Обработка включена':'Применится при воспроизведении');
}
function reportSilence(epoch,route){
 clearInterval(watchdog);
 if(audio!==processedAudio)return;
 let seconds=0, last=-1;
 watchdog=setInterval(()=>{
  if(epoch!==loadEpoch||route!==routeEpoch||audio!==processedAudio){clearInterval(watchdog);return;}
  if(!wanted||audio.paused||audio.seeking||audio.readyState<2||audio.volume<0.01){last=-1;return;}
  const now=audio.currentTime;
  if(last>=0&&now>last)seconds+=Math.min(1,now-last);
  last=now;
  eqAnalyser.getFloatTimeDomainData(eqSamples);
  if(eqSamples.some(v=>Math.abs(v)>1e-5)){seconds=0;return;}
  if(seconds>=3)fallbackEQ(epoch,route);
 },400);
}
function fallbackEQ(epoch,route){
 if(epoch!==loadEpoch||route!==routeEpoch||!streamInfo||audio!==processedAudio)return false;
 eqFallback=true;attachStream(streamInfo,epoch,audio.currentTime||seekRestore,false);return true;
}
function attachStream(info,epoch,position=0,useEQ=eqState.enabled&&!eqFallback){
 const route=++routeEpoch;clearAudio();
 if(useEQ&&!prepareEQ()){eqFallback=true;useEQ=false;}
 audio=useEQ?processedAudio:plainAudio;
 if($('volume'))audio.volume=Number($('volume').value);
 seekRestore=position;pending=true;eqStatus();render();
 const failed=()=>{if(epoch===loadEpoch&&route===routeEpoch&&!fallbackEQ(epoch,route))handleFailure(epoch);};
 // hls.js exposes decoded MSE media to Web Audio when the runtime supports it.
 const mse=info.hls&&window.Hls?.isSupported()&&(useEQ||/Android/i.test(navigator.userAgent)||!audio.canPlayType('application/vnd.apple.mpegurl'));
 if(mse){
  const session=new window.Hls({enableWorker:false,backBufferLength:15,maxBufferLength:18});hls=session;let mediaRecovery=false;
  session.on(window.Hls.Events.ERROR,(_,event)=>{if(!event.fatal||epoch!==loadEpoch||route!==routeEpoch||hls!==session)return;if(event.type===window.Hls.ErrorTypes.MEDIA_ERROR&&!mediaRecovery){mediaRecovery=true;session.recoverMediaError();return;}failed();});
  session.on(window.Hls.Events.MANIFEST_PARSED,()=>{if(epoch!==loadEpoch||route!==routeEpoch||hls!==session)return;pending=false;render();if(wanted)void attemptPlay(epoch,route);});
  session.attachMedia(audio);session.loadSource(info.url);
 }else{audio.src=info.url;if(wanted)void attemptPlay(epoch,route);}
 if(useEQ)reportSilence(epoch,route);
}
function changeAudioEQ(previous){
 eqChain?.apply(eqState);
 if(eqState.enabled)prepareEQ();
 if(previous.enabled!==eqState.enabled){
  if(eqState.enabled){
   eqFallback=false;
   if(streamInfo&&audio!==processedAudio)attachStream(streamInfo,loadEpoch,audio.currentTime||seekRestore);
  }
  // Disabling is a live unity bypass on an already-working EQ route.
 }
 eqStatus();
}

function updateTime(){const d=Number.isFinite(audio.duration)?audio.duration:(q?.items[q.at]?.duration||0);text('elapsed',fmt(audio.currentTime));text('duration',fmt(d));for(const id of ['progress','now-progress']){const el=$(id);if(!el)continue;el.min=0;el.max=d||1;if(!el.matches(':active'))el.value=audio.currentTime||0;el.disabled=!d||pending;el.style.setProperty('--fill',Math.min(100,(audio.currentTime||0)/Math.max(1,d)*100)+'%');}text('now-elapsed',fmt(audio.currentTime));text('now-duration',fmt(d));}
function render(message){const t=q?.items[q.at];const title=t?.title||'Сейчас ничего не играет';const credit=t ? (q.recs.has(t.id)?'Рекомендация · ':'')+t.artist : 'Выбери трек или запусти волну';
 $('player').parentElement.classList.toggle('has-track',!!t);
 text('track-title',title);text('track-artist',credit);text('now-title',title);text('now-artist',credit);
 const notice=message??(q?.waiting?'Подбираем похожие треки…':pending?'Готовим трек…':'');text('player-status',notice);text('now-status',notice);if($('player-status'))$('player-status').hidden=!notice;if($('now-status'))$('now-status').hidden=!notice;
 for(const id of ['track-art','now-art']){
  const image=$(id), art=validArt(t?.art);
  if(!image||image.dataset.art===art)continue;
  image.dataset.art=art;
  image.hidden=true;
  if(art){image.onload=()=>{image.hidden=false;};image.onerror=()=>{image.hidden=true;};image.src=art;}
  else image.removeAttribute('src');
 }
 const playing=!audio.paused&&!pending&&!q?.waiting, label=playing?'Пауза':'Воспроизвести';
 for(const id of ['play','now-play']){const b=$(id);if(b){b.dataset.playing=String(playing);b.setAttribute('aria-label',label);}}
 for(const id of ['shuffle','now-shuffle']){const b=$(id);if(b){b.dataset.mode=mode;b.classList.toggle('active',mode>0);b.setAttribute('aria-pressed',String(mode>0));b.setAttribute('aria-label',modes[mode]);b.title=modes[mode];}}
 for(const id of ['next','now-next','prev','now-prev']){const b=$(id);if(b)b.disabled=!t;}
 const heart=$('now-like');if(heart){heart.hidden=!t;heart.setAttribute('aria-pressed',String(!!t&&liked(t)));}updateTime();
}
function clearAudio(){clearInterval(watchdog);if(hls){const old=hls;hls=null;old.destroy();}audio.pause();audio.removeAttribute('src');audio.load();}
function selectMeta(t){if(!('mediaSession' in navigator)||!window.MediaMetadata)return;try{navigator.mediaSession.metadata=new MediaMetadata({title:t.title,artist:t.artist,artwork:t.art?[{src:t.art}]:[]});}catch{}}
function retryDelay(){return Math.min(20000,2000*2**Math.max(0,fail-1));}
function schedule(s){clearTimeout(retry);const delay=retryDelay();s.retryAt=Date.now()+delay;retry=setTimeout(()=>void prefill(s),delay);}
async function prefill(s,force=false){if(!s||q!==s||(!s.radio&&s.mode!==2)||s.busy||(!force&&!s.waiting&&s.items.length-s.at>6)||Date.now()<(s.retryAt||0))return;
 const serial=++refill;s.busy=true;const old=s.items.slice(0,s.at+1).reverse().filter(t=>s.recs.has(t.id));const offset=old.length?fail%old.length:0;
 const seeds=unique([s.anchor,s.items[s.at],...old.slice(offset,offset+2),...s.original.slice(0,3)]).slice(0,5);const lookback=fail<2?72:fail<4?24:6;
 try{const groups=await S.groups(seeds);if(q!==s||serial!==refill)return;
 const excluded=new Set([...s.original,...s.items.slice(Math.max(0,s.at-lookback))].map(t=>t.id));
 const n=E.fill(s,E.rank(groups,excluded),lookback);if(!n){fail++;schedule(s);if(s.waiting)render('Ищем дальше · повторим автоматически');return;}
 fail=0;s.retryAt=0;if(s.waiting&&wanted)step();
 }catch{if(s===q&&serial===refill){fail++;schedule(s);if(s.waiting)render('SoundCloud недоступен · повторим автоматически');}}
 finally{if(s===q&&serial===refill){s.busy=false;if(s.waiting&&wanted&&s.at+1<s.items.length)step();}}
}
async function attemptPlay(epoch,route=routeEpoch){
 if(audio===processedAudio)prepareEQ();
 try{await audio.play();}catch(e){if(epoch!==loadEpoch||route!==routeEpoch)return;
  if(e.name==='NotAllowedError'){wanted=false;render('Нажми ▶, чтобы начать воспроизведение');}
  else if(e.name!=='AbortError'&&!fallbackEQ(epoch,route))handleFailure(epoch);
 }
}
function handleFailure(epoch){if(epoch!==loadEpoch)return;pending=false;
 if((q?.mode===2||q?.radio)&&wanted){step();return;}wanted=false;render('Не удалось воспроизвести трек');}
function loadTrack(t){
 const epoch=++loadEpoch;++routeEpoch;record={id:t.id,read:0,last:0,done:false};
 clearAudio();streamInfo=null;eqFallback=false;seekRestore=0;pending=true;
 if(eqState.enabled)prepareEQ();eqStatus();selectMeta(t);render();
 void S.stream(t).then(info=>{if(epoch!==loadEpoch)return;streamInfo=info;attachStream(info,epoch);}).catch(()=>handleFailure(epoch));
}
function start(items,index,radio=false){if(!items[index])return;clearTimeout(retry);++refill;fail=0;wanted=true;q=E.queue(items,index,mode,radio);loadTrack(q.items[q.at]);void prefill(q,true);}
function step(){if(!q)return;const t=E.advance(q);if(t){wanted=true;loadTrack(t);void prefill(q);return;}
 ++loadEpoch;++routeEpoch;streamInfo=null;clearAudio();pending=false;if(q.waiting){render();void prefill(q);}else{wanted=false;render();}}
function previous(){if(!q||!q.items[q.at])return;if(audio.currentTime>3&&!q.waiting){audio.currentTime=0;return;}if(!q.waiting&&q.at>0)--q.at;q.waiting=false;wanted=true;loadTrack(q.items[q.at]);}
function toggle(){if(!q?.items[q.at]){void wave();return;}if(q.waiting){wanted=!wanted;if(wanted&&q.at+1<q.items.length){step();return;}if(wanted)void prefill(q);render(wanted?'Подбираем похожие треки…':'Поиск приостановлен');return;}
 if(wanted&&(!audio.paused||pending)){wanted=false;audio.pause();render();return;}wanted=true;if(audio.getAttribute('src')||hls)void attemptPlay(loadEpoch);else if(!pending)loadTrack(q.items[q.at]);render();}
function shuffle(){mode=(mode+1)%modes.length;save('mode',mode);if(q&&!q.radio){++refill;clearTimeout(retry);q.busy=false;q.retryAt=0;fail=0;E.setMode(q,mode);if(q.waiting&&mode!==2){q.waiting=false;step();}else if(mode===2)void prefill(q,true);}render();toast(modes[mode]);}
function seek(event){const value=Number(event.target.value);if(Number.isFinite(value)&&!pending){try{audio.currentTime=value;record.last=value;}catch{}}}
function heard(){updateTime();const t=q?.items[q.at];if(!t||!wanted||record.id!==t.id||record.done)return;const cur=audio.currentTime;const delta=cur-record.last;record.last=cur;if(delta>0&&delta<=2)record.read+=delta;if(record.read>=Math.min(10,Math.max(4,t.duration/4))){record.done=true;const prior=history.find(x=>x.id===t.id);const auto=(q.radio||q.recs.has(t.id))&&prior?.auto!==false;history=[{...slim(t),auto},...history.filter(x=>x.id!==t.id)].slice(0,240);save('history',history);dailyDay='';}}
const on=(id,event,fn)=>$(id)?.addEventListener(event,fn);
for(const key of ['play','now-play'])on(key,'click',toggle);for(const key of ['next','now-next'])on(key,'click',()=>{wanted=true;step();});for(const key of ['prev','now-prev'])on(key,'click',previous);for(const key of ['shuffle','now-shuffle'])on(key,'click',shuffle);for(const key of ['progress','now-progress'])on(key,'change',seek);
on('now-like','click',()=>{const t=q?.items[q.at];if(t)toggleLike(t);});
for(const key of ['player-open','player-cover','track-cover','track-title'])on(key,'click',()=>{const d=$('now-playing');if(d&&!d.open&&typeof d.showModal==='function')d.showModal();});
on('now-playing','close',()=>$('player-open')?.focus());
on('wave-refresh','click',()=>void wave());
const volume=$('volume');
if(volume){
 const updateVolume=()=>{const value=Number(volume.value);plainAudio.volume=value;processedAudio.volume=value;volume.style.setProperty('--fill',`${Math.round(value*100)}%`);text('volume-value',`${Math.round(value*100)}%`);};
 volume.value=String(load('volume',1));updateVolume();
 volume.addEventListener('input',()=>{updateVolume();save('volume',Number(volume.value));});
}
for(const media of [plainAudio,processedAudio]){
 for(const name of ['play','pause','playing','loadedmetadata'])media.addEventListener(name,()=>{
  if(media!==audio||!streamInfo)return;
  if(name==='loadedmetadata'&&seekRestore>0){
   const at=Number.isFinite(media.duration)?Math.min(seekRestore,Math.max(0,media.duration-.1)):seekRestore;
   seekRestore=0;try{media.currentTime=at;record.last=at;}catch{}
  }
  if(name==='loadedmetadata'||name==='playing')pending=false;render();
 });
 media.addEventListener('ended',()=>{if(media===audio&&wanted)step();});
 media.addEventListener('timeupdate',()=>{if(media===audio&&streamInfo)heard();});
 media.addEventListener('seeking',()=>{if(media===audio)record.last=media.currentTime;});
 media.addEventListener('error',()=>{if(media===audio&&streamInfo&&media.getAttribute('src')&&!hls&&!fallbackEQ(loadEpoch,routeEpoch))handleFailure(loadEpoch);});
}
if('mediaSession' in navigator)for(const [name,fn] of Object.entries({play:()=>{if(audio.paused||q?.waiting&&!wanted)toggle();},pause:()=>{wanted=false;audio.pause();},nexttrack:()=>{wanted=true;step();},previoustrack:previous,seekto:e=>{if(Number.isFinite(e.seekTime))audio.currentTime=e.seekTime;}})){try{navigator.mediaSession.setActionHandler(name,fn);}catch{}}
document.querySelectorAll('button[data-view]').forEach(b=>b.addEventListener('click',()=>view(b.dataset.view)));
on('wave-start','click',()=>waveRows.length?start(waveRows,0,true):void wave());
on('search-form','submit',async e=>{e.preventDefault();const root=$('search-results'),query=$('search-input').value.trim(),serial=++searchEpoch;if(!query){status(root,'Введи название трека или артиста');return;}status(root,'Ищем в SoundCloud…');try{const tracks=await S.search(query);if(serial===searchEpoch)trackRows(root,tracks,{empty:'Ничего не найдено'});}catch(e){if(serial===searchEpoch)status(root,e.message);}});
on('playlist-link-form','submit',async event=>{
 event.preventDefault();
 const input=$('playlist-link'), submit=$('playlist-link-submit');
 if(submit.disabled)return;
 const importer=window.GnevifyImport;
 if(!importer){text('playlist-link-status','Импорт по ссылке недоступен в этой сборке');return;}
 submit.disabled=true;
 text('playlist-link-status','Получаем плейлист…');
 try{
  const {title,tracks,skipped}=await importer.run(input.value,{get:S.get,searchRaw:S.searchRaw},({done,total})=>text('playlist-link-status',`Сопоставляем треки: ${done} из ${total}`));
  if(!tracks.length){text('playlist-link-status',`На SoundCloud не найдено полных совпадений. Пропущено: ${skipped}`);return;}
  const imported={id:String(Date.now())+Math.random().toString(36).slice(2,8),name:String(title||'Импортированный плейлист').slice(0,90),tracks:tracks.map(slim)};
  const updated=[imported,...lists];
  try{localStorage.setItem('gnevify.lists',JSON.stringify(updated));}
  catch{throw new Error('Не удалось сохранить плейлист на устройстве');}
  lists=updated;
  openList=imported.id;
  dailyDay='';
  input.value='';
  const message=`Добавлено: ${tracks.length}. Пропущено: ${skipped}`;
  text('playlist-link-status',message);
  if(activeView==='library')library();
  toast(message);
 }catch(error){text('playlist-link-status',error.message||'Не удалось импортировать плейлист');}
 finally{submit.disabled=false;}
});
on('playlist-new','click',()=>{const name=prompt('Название плейлиста');const l=newList(name);if(l){openList=l.id;library();}});
on('playlist-import','change',async e=>{const f=e.target.files?.[0];if(!f)return;try{if(f.size>8*1024*1024)throw Error('Файл больше 8 МБ');const d=JSON.parse(await f.text());if(d.format!=='gnevify-playlist'||d.version!==1||typeof d.name!=='string'||!d.name.trim()||!Array.isArray(d.tracks)||d.tracks.length>5000)throw Error('Нужен плейлист GNEVIFY (.json)');
 const tracks=d.tracks.map(t=>{if(!Number.isSafeInteger(t?.id)||t.id<=0||typeof t.title!=='string'||!t.title.trim())throw Error('Некорректный трек в плейлисте');return {id:t.id,title:t.title.slice(0,500),artist:String(t.artist||'—').slice(0,300),duration:Math.max(0,Math.min(86400,Number(t.duration)||0))};});const l=newList(d.name);l.tracks=tracks;save('lists',lists);openList=l.id;view('library');toast(`Импортировано: ${l.tracks.length}`);
 }catch(e){toast(e.message);}finally{e.target.value='';}});
bindEqualizer(changeAudioEQ);eqStatus();
view('wave');render();
})();
