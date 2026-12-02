(()=>{
'use strict';
const $=id=>document.getElementById(id),E=window.GnevifyEngine,S=window.GnevifyProvider;
if(!E||!S)throw new Error('GNEVIFY assets missing');
const modes=['По порядку','Обычное перемешивание','Умное перемешивание'];
function load(k,d){try{return JSON.parse(localStorage.getItem('gnevify.'+k))??d;}catch{return d;}}
function save(k,d){try{localStorage.setItem('gnevify.'+k,JSON.stringify(d));}catch{toast('Не удалось сохранить данные на устройстве');}}
const slim=t=>({id:t.id,artist:t.artist,credit:t.credit||'',title:t.title,duration:t.duration,owner:t.owner||0,genre:t.genre||'',tags:t.tags||'',art:validArt(t.art)});
let mode=load('mode',0);if(!modes[mode])mode=0;
let likes=load('likes',[]),lists=load('lists',[]),history=load('history',[]),q=null,openList=null,activeView='wave',waveRows=[],dailyDay='',dailyBusy=false,waveBusy=false;
let aboutFrom='wave',libraryScroll=0,dailyRevision=0,dailyRefresh=false;
let refill=0,loadEpoch=0,hls=null,pending=false,wanted=false,retry=0,fail=0,record={id:0,read:0,last:0,done:false},toastTimer,searchEpoch=0;
const fmt=s=>{s=Math.floor(Number(s)||0);return Math.floor(s/60)+':'+String(s%60).padStart(2,'0');};
const node=(tag,cls,text)=>{const n=document.createElement(tag);if(cls)n.className=cls;if(text!==undefined)n.textContent=text;return n;};
function button(text,cls,fn){const n=node('button',cls,text);n.type='button';n.addEventListener('click',fn);return n;}
function status(target,text){if(target){target.textContent='';target.append(node('p','empty-state status-row',text));}}
function validArt(s){return /^https:\/\/i1\.sndcdn\.com\/[a-zA-Z0-9_.%/-]+$/.test(s||'')?s:'';}
function text(id,msg){const n=$(id);if(n)n.textContent=msg;}
function toast(msg){const n=$('toast');if(!n)return;n.hidden=false;n.textContent=msg;n.dataset.visible='true';clearTimeout(toastTimer);toastTimer=setTimeout(()=>{n.hidden=true;n.dataset.visible='false';},2400);}
function unique(items){const seen=new Set();return items.filter(t=>t?.id&&!seen.has(t.id)&&seen.add(t.id));}
function recentSeeds(){return E.tasteSeeds(history,likes,lists.flatMap(l=>l.tracks));}
let waveTaste=[], waveRound=0, waveSeedCursor=0;
function batchSeeds(pool,round){
 const start=round*5%Math.max(1,pool.length);
 return pool.slice(start).concat(pool.slice(0,start)).slice(0,5);
}
const views=['wave','daily','search','library','settings','playlist','artist','about'];
let catalogList=null,artistBack='search',detailEpoch=0,searchKind='tracks';
const icon=name=>{
 const ns='http://www.w3.org/2000/svg', svg=document.createElementNS(ns,'svg'), use=document.createElementNS(ns,'use');
 svg.setAttribute('class','icon');svg.setAttribute('aria-hidden','true');use.setAttribute('href','#i-'+name);svg.append(use);return svg;
};
function view(name,{restore=false,focus=false}={}){
 if(!views.includes(name))return;
 if(name==='about'&&activeView!=='about')aboutFrom=activeView;
 if(name!==activeView)++detailEpoch;
 activeView=name;for(const k of views)$('view-'+k).hidden=k!==name;
 document.querySelectorAll('button[data-view]').forEach(el=>{const b=el.dataset.view===(name==='playlist'?'library':name);if(b)el.setAttribute('aria-current','page');else el.removeAttribute('aria-current');});
 if(name==='daily')void daily();if(name==='library')library();if(name==='playlist')playlist();
 const main=$('main');main.scrollTop=restore?libraryScroll:0;
 if(focus){const heading=$('view-'+name).querySelector('h1');if(heading){heading.tabIndex=-1;heading.focus({preventScroll:true});}}
}
function openPlaylist(id){libraryScroll=activeView==='library'?$('main').scrollTop:0;catalogList=null;openList=id;view('playlist',{focus:true});}
function closePlaylist(){const remote=!!catalogList;catalogList=null;openList=null;view(remote?'search':'library',{restore:!remote,focus:true});}
function closeArtist(){view(artistBack,{focus:true});}
async function openArtist(t){
 if(!S.artistTracks)return;
 if(activeView!=='artist')artistBack=activeView;
 view('artist');const epoch=++detailEpoch,root=$('artist-results');
 text('artist-heading',t.artist);status(root,'Загружаем треки…');
 try{const tracks=await S.artistTracks(t);if(epoch===detailEpoch)trackRows(root,tracks,{empty:'Нет доступных треков'});}
 catch(e){if(epoch===detailEpoch)status(root,e.message||'Не удалось загрузить треки');}
}
async function openCatalogPlaylist(item){
 catalogList={...item,tracks:null};view('playlist',{focus:true});const epoch=++detailEpoch;
 try{const result=await S.playlist(item.id);if(epoch!==detailEpoch)return;catalogList=result;playlist();}
 catch(e){if(epoch===detailEpoch)status($('playlist-page'),e.message||'Не удалось открыть плейлист');}
}
window.GnevifyBack=()=>{
 const dialogs=document.querySelectorAll('dialog[open]');
 const modal=dialogs[dialogs.length-1];if(modal){modal.close();return true;}
 if(activeView==='playlist'){closePlaylist();return true;}
 if(activeView==='artist'){closeArtist();return true;}
 if(activeView==='about'){view(aboutFrom,{focus:true});return true;}
 if(activeView!=='wave'){view('wave',{focus:true});return true;}
 return false;
};
function trackRows(root,items, opts={}){
 if(!root)return;root.textContent='';if(!items.length){status(root,opts.empty||'Здесь пока нет треков');return;}
 const list=node('ul','track-list');root.append(list);
 for(const [i,t] of items.entries()){
  const row=node('li','track-row');const control=button('','row-main',()=>start(items,i,!!opts.radio));control.setAttribute('aria-label',`Слушать: ${t.title}, ${t.artist}`);
  const cover=node('span','cover');cover.append(icon('music'));if(validArt(t.art)){const img=node('img');img.alt='';img.loading='lazy';img.src=t.art.replace(/-large\.jpg$/,'-t300x300.jpg');img.onerror=()=>{if(img.dataset.fallback)img.remove();else {img.dataset.fallback='true';img.src=t.art;}};cover.append(img);}
  const labels=node('span','track-copy track-meta');labels.append(node('strong','track-title',t.title),node('span','track-artist',t.artist));control.append(cover,labels);
  const heart=button('','track-action icon-button',()=>{toggleLike(t);heart.setAttribute('aria-pressed',String(liked(t)));});heart.append(icon('heart'));heart.setAttribute('aria-label','Мне нравится');heart.setAttribute('aria-pressed',String(liked(t)));
  const more=button('','track-action icon-button',()=>trackMenu(t,opts.remove?()=>opts.remove(i):null));more.append(icon('dots'));more.setAttribute('aria-label','Действия с треком');more.setAttribute('aria-haspopup','dialog');
  row.append(control,node('span','row-end',fmt(t.duration)),heart,more);list.append(row);

 }
}
function liked(t){return likes.some(x=>x.id===t.id);}
function toggleLike(t){if(liked(t))likes=likes.filter(x=>x.id!==t.id);else likes.unshift(slim(t));save('likes',likes);if(activeView==='library')library();if(activeView==='playlist'&&openList==='likes')playlist();tasteChanged();render();}
function newList(name){name=String(name||'').trim().slice(0,90);if(!name)return null;const item={id:String(Date.now())+Math.random().toString(36).slice(2,8),name,tracks:[]};lists.unshift(item);save('lists',lists);return item;}
function actionSheet(title,build){
 const d=node('dialog','task-sheet'), body=node('div','task-content'), head=node('header','sheet-header');
 const close=button('','icon-button quiet',()=>d.close());close.append(icon('down'));close.setAttribute('aria-label','Закрыть');head.append(node('h2','',title),close);
 d.setAttribute('aria-label',title);body.append(head);build(body,()=>d.close());d.append(body);document.body.append(d);
 d.addEventListener('close',()=>d.remove(),{once:true});d.showModal();
}
function trackMenu(t,remove){
 actionSheet(t.title,(body,close)=>{
  body.append(button('Добавить в плейлист','button',()=>{close();addTrack(t);}));
  if(S.artistTracks)body.append(button('К исполнителю','button',()=>{close();void openArtist(t);}));
  if(remove)body.append(button('Убрать из плейлиста','button',()=>{close();remove();}));
 });
}
function addTrack(t){
 actionSheet('Добавить в плейлист',(body,close)=>{
  const choices=node('div','playlist-options');
  for(const list of lists)choices.append(button(list.name,'button',()=>{
   if(!list.tracks.some(x=>x.id===t.id)){list.tracks.push(slim(t));save('lists',lists);tasteChanged();}
   close();toast('Добавлено в «'+list.name+'»');if(activeView==='library')library();if(activeView==='playlist'&&openList===list.id)playlist();
  }));
  if(lists.length)body.append(choices);
  const input=node('input','field');input.placeholder='Название нового плейлиста';input.maxLength=90;input.setAttribute('aria-label',input.placeholder);
  body.append(input,button('Создать и добавить','button primary',()=>{const list=newList(input.value);if(!list){input.focus();return;}list.tracks.push(slim(t));save('lists',lists);tasteChanged();close();toast('Плейлист создан');if(activeView==='library')library();}));
 });
}
function exportList(list){const doc={format:'gnevify-playlist',version:1,name:list.name,tracks:list.tracks.map(({id,artist,title,duration})=>({id,artist,title,duration}))};const blob=new Blob([JSON.stringify(doc,null,2)],{type:'application/json'});const filename=list.name.replace(/[<>:\x22/\\|?*]/g,'_')+'.json';const file=new File([blob],filename,{type:blob.type});if(navigator.canShare?.({files:[file]})){void navigator.share({files:[file]}).catch(e=>{if(e.name!=='AbortError')toast('Не удалось сохранить плейлист');});return;}const a=node('a');a.download=filename;const url=URL.createObjectURL(blob);a.href=url;a.click();setTimeout(()=>URL.revokeObjectURL(url),2000);}
const tracksCount=n=>`${n} ${n%100>=11&&n%100<=14?'треков':n%10===1?'трек':n%10>=2&&n%10<=4?'трека':'треков'}`;
function library(){
 const root=$('library-results');root.textContent='';
 for(const item of [{id:'likes',name:'Лайкнутые',tracks:likes},...lists]){
  const open=button('','playlist-card',()=>openPlaylist(item.id)), mark=node('span','collection-mark');mark.append(icon(item.id==='likes'?'heart':'music'));
  const copy=node('span','collection-copy');copy.append(node('strong','',item.name),node('small','',tracksCount(item.tracks.length)));
  open.append(mark,copy,icon('next'));root.append(open);
 }
 if(!lists.length)root.append(node('p','status library-hint','Создай плейлист или перенеси его из другого сервиса.'));
}
function playlist(){
 const root=$('playlist-page'), remote=!!catalogList,smartList=!remote&&openList==='likes';
 const list=catalogList||(smartList?{name:'Лайкнутые',tracks:likes}:lists.find(l=>l.id===openList));
 text('playlist-back-label',remote?'Поиск':'Медиатека');
 if(!list){closePlaylist();return;}
 root.textContent='';
 const hero=node('header','playlist-title'), mark=node('span','collection-mark');mark.append(icon(smartList?'heart':'music'));
 const copy=node('div','page-heading'), name=node('h1','',list.name);name.id='playlist-heading';copy.append(name,node('p','',tracksCount(list.tracks?.length??list.count??0)));hero.append(mark,copy);root.append(hero);
 if(!list.tracks){root.append(node('p','status','Загружаем треки…'));return;}
 const toolbar=node('div','playlist-tools');
 if(list.tracks.length){const play=button('','button primary',()=>start(list.tracks,0));play.append(icon('play'),node('span','','Слушать'));toolbar.append(play);}
 if(!smartList&&!remote){
  const more=button('','icon-button bordered',()=>actionSheet('Плейлист',(body,close)=>{
   if(list.tracks.length)body.append(button('Экспортировать JSON','button',()=>{close();exportList(list);}));
   body.append(button('Удалить плейлист','button',()=>{
    close();actionSheet('Удалить плейлист?',(panel,dismiss)=>{panel.append(node('p','status',list.name),button('Удалить','button primary',()=>{lists=lists.filter(l=>l!==list);save('lists',lists);tasteChanged();dismiss();closePlaylist();}),button('Отмена','button',dismiss));});
   }));
  }));more.append(icon('dots'));more.setAttribute('aria-label','Действия с плейлистом');toolbar.append(more);
 }
 root.append(toolbar);const r=node('div','results');root.append(r);
 trackRows(r,list.tracks,remote?{empty:'Нет доступных треков'}:smartList?{empty:'Отмечай понравившиеся треки сердечком'}:{empty:'Добавляй сюда треки из поиска или волны',remove:i=>{list.tracks.splice(i,1);save('lists',lists);tasteChanged();const pos=$('main').scrollTop;playlist();$('main').scrollTop=pos;}});
}
function dateKey(){const d=new Date();return `${d.getFullYear()}-${d.getMonth()+1}-${d.getDate()}`;}
function tasteChanged(){dailyRevision++;dailyDay='';if(dailyBusy)dailyRefresh=true;}
async function daily(){
 const root=$('daily-results');if(dailyBusy||dailyDay===dateKey())return;
 const seeds=recentSeeds(), today=dateKey(), revision=dailyRevision;dailyBusy=true;root.setAttribute('aria-busy','true');status(root,'Собираем миксы…');
 try{
  const used=new Set(), mixes=[];
  if(seeds.length){
   const groups=await S.groups(seeds);
   for(const g of groups){const tracks=E.rank([g],used,12);if(tracks.length<3)continue;tracks.forEach(t=>used.add(t.id));mixes.push({title:E.genre(g.seed.genre)?`${g.seed.genre} · ${g.seed.artist}`:`В стиле ${g.seed.artist}`,tracks,label:'ПЕРСОНАЛЬНЫЙ МИКС'});if(mixes.length===4)break;}
  }else{
   const popular=unique(await S.charts());if(popular.length)mixes.push({title:'Сейчас популярно',tracks:popular.slice(0,15),label:'ПОПУЛЯРНОЕ'});
  }
  if(revision!==dailyRevision)return;
  root.textContent='';
  if(!mixes.length){status(root,seeds.length?'Пока мало похожих треков. Попробуй добавить музыку разных исполнителей.':'Сейчас не удалось получить треки из чарта.');root.append(button('Обновить','button',()=>daily()));return;}
  if(!seeds.length)root.append(node('p','status','Персональные миксы появятся после лайков или прослушиваний. Пока можно включить чарт.'));
  for(const m of mixes){
   const card=node('article','mix-card'), head=node('div','mix-head'), info=node('div','mix-info');
   const mark=node('div','mix-art');mark.append(icon('record'));
   info.append(node('span','eyebrow',m.label),node('h3','',m.title));
   const play=button('','icon-button primary',()=>start(m.tracks,0));play.append(icon('play'));play.setAttribute('aria-label',`Слушать: ${m.title}`);
   head.append(mark,info,play);card.append(head);
   const details=node('details'), r=node('div');details.append(node('summary','',tracksCount(m.tracks.length)),r);
   details.addEventListener('toggle',()=>{if(details.open&&!r.hasChildNodes())trackRows(r,m.tracks);});card.append(details);root.append(card);
  }
  dailyDay=today;
 }catch(e){if(revision===dailyRevision){status(root,'Не удалось собрать миксы. '+e.message);root.append(button('Повторить','button',()=>daily()));}}
 finally{dailyBusy=false;root.setAttribute('aria-busy','false');if(dailyRefresh){dailyRefresh=false;if(activeView==='daily')void daily();}}
}
async function wave(){if(waveBusy)return;const root=$('wave-results');const seeds=recentSeeds();waveBusy=true;status(root,'Подбираем треки…');const epoch=loadEpoch;try{
 const recent=history.slice(0,60);
 const round=waveRound++;
 const groups=seeds.length?await S.groups(batchSeeds(seeds,round)):[];
 const hydrated=new Map(groups.map(g=>[g.seed.id,g.seed]));
 const anchors=seeds.map(seed=>hydrated.get(seed.id)||seed);
 const tracks=seeds.length?E.rank(groups,new Set(recent.map(t=>t.id)),32,{anchors,recent}):await S.charts().catch(()=>[]);
 if(!tracks.length){status(root, seeds.length?'Недостаточно подходящих треков. Попробуй добавить больше музыки.':'Начни с поиска — после первых прослушиваний появится личная волна.');return;}
 waveTaste=anchors;waveSeedCursor=round+1;waveRows=tracks;trackRows(root,tracks,{radio:true});if(epoch===loadEpoch)start(tracks,0,true);
 }catch(e){status(root,e.message);}finally{waveBusy=false;}}
// Equalizer dialog and local settings. The audio route supplies the live DSP callback.
const EQ=window.GnevifyEQ;
let eqState=EQ.clean(load('equalizer',null));
function bindEqualizer(apply){
 const enabled=$('eq-enabled'),presetRoot=$('eq-presets');
 const fmtDb=x=>`${x>0?'+':''}${String(x).replace('.',',')} дБ`;
 const setValue=(input,output,value)=>{input.value=String(value);output.value=fmtDb(value);input.style.setProperty('--fill',`${(value+12)/24*100}%`);};
 const presetButtons=EQ.presets.map(p=>{
  const b=button(p.name,'button',()=>change({...eqState,enabled:true,gains:p.gains}));
  presetRoot.append(b);return b;
 });
 // Drive the editor and live audio from the same state; persist a drag once it ends.
 const persist=()=>save('equalizer',eqState);
 const plot=window.GnevifyEQEditor?.mount($('eq-response'),EQ.bands,(i,value,store)=>{
  if(eqState.gains[i]===value)return;
  const gains=eqState.gains.slice();gains[i]=value;
  change({...eqState,gains},store);
 },persist);
 function paint(){
  enabled.checked=eqState.enabled;
  setValue($('eq-preamp'),$('eq-preamp-value'),eqState.preamp);
  plot?.(eqState);
  presetButtons.forEach((b,i)=>b.setAttribute('aria-pressed',String(eqState.gains.every((v,n)=>v===EQ.presets[i].gains[n]))));
 }
 function change(next,store=true){const previous=eqState;eqState=EQ.clean(next);if(store)persist();paint();apply(previous);}
 enabled.onchange=()=>change({...eqState,enabled:enabled.checked});
 $('eq-preamp').oninput=e=>change({...eqState,preamp:Number(e.target.value)});
 paint();
}

// Dry elements stay outside Web Audio so they can play streams with no PCM access.
const plainAudio=$('audio'), mixAudio=$('audio-mix');
const processedAudio=$('audio-eq'), processedMix=$('audio-eq-mix');
const mediaDecks=[plainAudio,mixAudio,processedAudio,processedMix].filter(Boolean);
const graphs=new Map(), measured=new Map();
const Audio=window.AudioContext||window.webkitAudioContext;
const Level=window.GnevifyLoudness;
const isProcessed=deck=>deck===processedAudio||deck===processedMix;
for(const deck of [processedAudio,processedMix])if(deck)deck.disableRemotePlayback=true;
let audio=plainAudio, audioContext=null;
let streamInfo=null, eqFallback=false, routeEpoch=0, watchdog=0, seekRestore=0;
const webKit=/iPhone|iPad|iPod/.test(navigator.userAgent)||/AppleWebKit/.test(navigator.userAgent)&&!/Chrom(?:e|ium)\//.test(navigator.userAgent);
const dryMix=!!mixAudio&&/Chrom(?:e|ium)\//.test(navigator.userAgent)&&!webKit&&(()=>{
 try{plainAudio.volume=mixAudio.volume=.25;return plainAudio.volume===.25&&mixAudio.volume===.25;}
 catch{return false;}finally{try{plainAudio.volume=mixAudio.volume=1;}catch{}}
})();
const mixSupported=dryMix||!!(Audio&&processedMix);
let normalize=load('normalize',false)===true;
const wantsDSP=()=>eqState.enabled||(normalize&&!!Level)||(!dryMix&&mixSupported&&fadeDuration()>0);
const clamp=(n,min,max)=>Math.min(max,Math.max(min,n));
let mixEnabled=load('mix',false)===true;
let crossfade=clamp(Math.round(Number(load('crossfade',0))||0),0,12);
let overlap=null,missedLoad=-1;
const gain=()=>clamp(Number($('volume')?.value??1)||0,0,1);
// Preserve queue order and use a short automatic fade when Mix is enabled.
const fadeDuration=()=>crossfade||(mixEnabled?1.3:0);
const nextInQueue=()=>!q?.waiting&&q?.items[q.at+1]||null;
const canOverlap=()=>fadeDuration()>0&&(isProcessed(audio)?!!graphs.get(audio)?.signal:dryMix);
function paintMix(){
 const b=$('wave-mix'), amount=$('crossfade');
 if(!b||!amount)return;
 b.disabled=!mixSupported;b.setAttribute('aria-pressed',String(mixSupported&&mixEnabled));
 amount.disabled=!mixSupported;amount.value=String(crossfade);amount.style.setProperty('--fill',crossfade/12*100+'%');
 text('crossfade-value',crossfade?crossfade+' с':mixEnabled&&mixSupported?'1,3 с':'Выкл.');
 let status='Микс выключен';
 if(!mixSupported)status='Сведение недоступно на этом устройстве';
 else if(fadeDuration()&&streamInfo&&!isProcessed(audio)&&!dryMix)status='Для этого потока переход недоступен';
 else if(fadeDuration()&&isProcessed(audio)&&!graphs.get(audio)?.signal)status='Проверяем звук для перехода…';
 else if(overlap?.progress>0&&gain()>0)status='Идёт переход';
 else if((mixEnabled||crossfade)&&missedLoad===loadEpoch)status='Этот переход без сведения';
 else if(crossfade)status='Кроссфейд в порядке очереди';
 else if(mixEnabled)status='Короткие переходы в порядке очереди';
 text('wave-mix-status',status);
 text('crossfade-hint',!mixSupported?'На этом устройстве плавные переходы недоступны.':fadeDuration()?status:'Установи длительность плавного перехода между треками.');
}
function volumes(){
 const master=gain(), s=overlap;
 for(const deck of mediaDecks){
  const fade=deck===s?.deck?s.progress:deck===s?.from?1-s.progress:1;
  const graph=graphs.get(deck);
  if(graph){
   deck.volume=1;
   const correction=normalize?Level?.gain(graph.measurement)??1:1;
   graph.output.gain.setTargetAtTime(master*fade*correction,audioContext.currentTime,.035);
  }else deck.volume=master*fade;
 }
}
function releaseMedia(el,session){
 session?.destroy();el.pause();el.removeAttribute('src');el.preload='none';el.load();
 const graph=graphs.get(el);
 if(graph){graph.track=null;graph.measurement=null;graph.meter=null;graph.signal=false;}
}
function cancelOverlap(missed=false){
 const s=overlap;if(!s)return;
 overlap=null;if(missed)missedLoad=s.epoch;
 clearInterval(s.timer);releaseMedia(s.deck,s.hls);volumes();paintMix();
}
function overlapMatches(s){
 return overlap===s&&s.epoch===loadEpoch&&s.route===routeEpoch&&s.from===audio&&
  s.queue===q&&s.current===q?.items[q.at]&&s.next===nextInQueue();
}
function rejectOverlap(s){if(overlap===s)cancelOverlap(true);}
function openMedia(info,el,useEQ,isCurrent,failed,manifest){
 // Retain the existing native HLS / hls.js decision for both decks.
 const H=window.Hls;
 const mse=info.hls&&H?.isSupported()&&(useEQ||/Android/i.test(navigator.userAgent)||!el.canPlayType('application/vnd.apple.mpegurl'));
 if(!mse){el.src=info.url;return null;}
 const session=new H({enableWorker:false,backBufferLength:15,maxBufferLength:18});let mediaRecovery=false;
 session.on(H.Events.ERROR,(_,event)=>{if(!event.fatal||!isCurrent(session))return;
  if(event.type===H.ErrorTypes.MEDIA_ERROR&&!mediaRecovery){mediaRecovery=true;session.recoverMediaError();return;}
  failed();
 });
 session.on(H.Events.MANIFEST_PARSED,()=>{if(isCurrent(session))manifest();});
 session.attachMedia(el);session.loadSource(info.url);return session;
}
function prepareOverlap(next){
 const processed=isProcessed(audio);
 const deck=processed?(audio===processedAudio?processedMix:processedAudio):(audio===plainAudio?mixAudio:plainAudio);
 if(!deck||(processed&&!prepareGraph(deck))){missedLoad=loadEpoch;paintMix();return;}
 if(processed)resetGraph(deck,next);
 const s={deck,from:audio,queue:q,current:q.items[q.at],next,epoch:loadEpoch,route:routeEpoch,phase:'resolving',progress:0};
 overlap=s;deck.preload='auto';volumes();
 void S.stream(next).then(info=>{
  if(overlap!==s)return;
  if(!overlapMatches(s)){cancelOverlap();return;}
  if(processed&&!supportsDSP(info)){rejectOverlap(s);return;}
  s.info=info;s.phase='buffering';
  s.hls=openMedia(info,deck,processed,session=>overlap===s||(s.promoted&&audio===deck&&hls===session),()=>{
   // Once promoted, this deck's fatal hls.js errors belong to normal playback.
   if(s.promoted&&audio===deck&&hls===s.hls){if(!fallbackEQ(loadEpoch,routeEpoch))handleFailure(loadEpoch);}
   else rejectOverlap(s);
  },()=>{});
  if(!s.hls)deck.load();
 }).catch(()=>rejectOverlap(s));
}
function finishOverlap(s){
 if(!overlapMatches(s)||s.phase!=='fading'||!wanted||s.deck.paused||s.deck.ended||s.deck.readyState<2||s.deck.currentTime<=s.inStart||(isProcessed(s.deck)&&!graphs.get(s.deck)?.signal))return false;
 clearInterval(s.timer);overlap=null;s.promoted=true;
 const old=audio,oldHls=hls;
 ++loadEpoch;++routeEpoch;
 const t=E.advance(q);
 audio=s.deck;hls=s.hls;streamInfo=s.info;pending=false;eqFallback=false;seekRestore=0;
 // Only the foreground deck enters listening history. Start counting from the
 // promoted position so the overlap isn't attributed to either track twice.
 record={id:t.id,read:0,last:audio.currentTime,done:false};
 releaseMedia(old,oldHls);if(isProcessed(audio))reportSilence(loadEpoch,routeEpoch);volumes();eqStatus();selectMeta(t);render();void prefill(q);
 return true;
}
function tickOverlap(){
 const s=overlap;
 if(s&&!overlapMatches(s)){cancelOverlap();return;}
 if(!canOverlap()||!wanted||pending||audio.paused||audio.seeking||!streamInfo)return;
 const next=nextInQueue(), remaining=audio.duration-audio.currentTime;
 if(!next||!Number.isFinite(remaining)||remaining<=0)return;
 if(!s){if(missedLoad!==loadEpoch&&remaining<=fadeDuration()+8&&remaining>=.2)prepareOverlap(next);return;}
 if(s.phase==='fading'){
  if(s.deck.paused||s.deck.ended||s.deck.readyState<2){rejectOverlap(s);return;}
  const outgoing=s.from.currentTime-s.outStart, incoming=s.deck.currentTime-s.inStart;
  const graph=graphs.get(s.deck);
  if(graph&&!graph.signal){
   if(hasSignal(graph))graph.signal=true;
   else{if(outgoing>.4)rejectOverlap(s);return;}
  }
  // If either clock stalls, restore the foreground deck's original gain.
  if(Math.abs(outgoing-incoming)>.45){rejectOverlap(s);return;}
  const progress=clamp(Math.min(outgoing,incoming)/s.seconds,0,1);
  if(progress>s.progress){const started=s.progress===0;s.progress=progress;volumes();if(started)paintMix();}
  if(progress>=1)finishOverlap(s);
  return;
 }
 if(s.phase!=='buffering'||s.deck.readyState<3||s.deck.seeking||!Number.isFinite(s.deck.duration))return;
 const seconds=Math.min(fadeDuration(),audio.duration/2,s.deck.duration/3);
 if(remaining>seconds||remaining<.2)return;
 s.phase='starting';
 void (async()=>{
  try{
   await s.deck.play();
   if(!overlapMatches(s)||!wanted||!canOverlap()||audio.paused||audio.seeking||s.deck.paused)return rejectOverlap(s);
   s.outStart=audio.currentTime;s.inStart=s.deck.currentTime;
   s.seconds=Math.min(seconds,audio.duration-s.outStart);
   if(s.seconds<.2)return rejectOverlap(s);
   s.phase='fading';s.timer=setInterval(tickOverlap,50);
  }catch{rejectOverlap(s);}
 })();
}
function supportsDSP(info){
 return !!Audio&&(!info.hls||!webKit||window.Hls?.isSupported());
}
function prepareGraph(deck){
 if(!deck||!Audio)return false;
 try{
  if(!audioContext)audioContext=new Audio();
  if(!graphs.has(deck)){
   const source=audioContext.createMediaElementSource(deck);
   const splitter=audioContext.createChannelSplitter?.(2);
   // A mono analyser can cancel opposite-polarity stereo before measuring it.
   const probes=Array.from({length:splitter?2:1},(_,channel)=>{
    const analyser=audioContext.createAnalyser();
    if(splitter)splitter.connect(analyser,channel);else source.connect(analyser);
    return {analyser,samples:new Float32Array(analyser.fftSize)};
   });
   if(splitter)source.connect(splitter);
   const output=audioContext.createGain();
   output.gain.value=0;
   const chain=EQ.createChain(audioContext,source,output);
   const ceiling=audioContext.createDynamicsCompressor?.();
   if(ceiling){
    ceiling.threshold.value=-1;ceiling.knee.value=0;ceiling.ratio.value=20;
    ceiling.attack.value=.001;ceiling.release.value=.08;
    output.connect(ceiling);ceiling.connect(audioContext.destination);
   }else output.connect(audioContext.destination);
   const graph={source,probes,output,chain};
   graphs.set(deck,graph);chain.apply(eqState);
  }
  if(audioContext.state!=='running')void audioContext.resume().catch(()=>{});
  return true;
 }catch{return false;}
}
function bindMeter(deck,graph){
 if(graph.meterNode||!Level||!audioContext.createScriptProcessor)return;
 // Pull unclipped stereo PCM through a silent measurement branch. This branch
 // never feeds the audible output or modifies the EQ or transition envelope.
 const meterNode=audioContext.createScriptProcessor(2048,2,1);
 const silent=audioContext.createGain();silent.gain.value=0;
 meterNode.onaudioprocess=event=>{
  const buffer=event.inputBuffer;
  if(!normalize||!graph.track||deck.paused||deck.seeking||deck.readyState<2)return;
  if(!graph.meter)graph.meter=Level.createMeter(buffer.sampleRate);
  graph.meter.add(Array.from({length:Math.min(2,buffer.numberOfChannels)},(_,index)=>buffer.getChannelData(index)));
  if(++graph.callbacks%12!==0)return;
  const result=graph.meter.measure();
  if(!result)return;
  graph.measurement=result;
  if(result.seconds>=12){
   measured.delete(graph.track.id);measured.set(graph.track.id,result);
   if(measured.size>150)measured.delete(measured.keys().next().value);
  }
  volumes();if(deck===audio)eqStatus();
 };
 graph.source.connect(meterNode);meterNode.connect(silent);silent.connect(audioContext.destination);
 graph.meterNode=meterNode;
}
function resetGraph(deck,track){
 const graph=graphs.get(deck);if(!graph)return;
 graph.track=track;graph.measurement=measured.get(track?.id)||null;
 graph.meter=null;graph.callbacks=0;graph.signal=false;
 if(normalize)try{bindMeter(deck,graph);}catch{}
}
function hasSignal(graph){
 return graph.probes.some(({analyser,samples})=>{
  analyser.getFloatTimeDomainData(samples);
  return samples.some(value=>Math.abs(value)>1e-5);
 });
}
function eqStatus(){
 const graph=graphs.get(audio);
 text('eq-status',!eqState.enabled?'Обработка выключена':!streamInfo?'Применится при воспроизведении':eqFallback?'Для этого потока эквалайзер недоступен.':graph?.signal?'Обработка включена':'Ожидаем сигнал от плеера…');
 const label=!normalize?'Выключено':!Audio||!Level?'Обработка недоступна на этом устройстве':!streamInfo?'Применится при воспроизведении':eqFallback||!graph?.meterNode?'Для этого потока нормализация недоступна':graph.measurement?'Громкость выровнена':'Измеряем громкость трека…';
 if($('normalize-status')?.textContent!==label)text('normalize-status',label);
}
function reportSilence(epoch,route){
 clearInterval(watchdog);
 const deck=audio,graph=graphs.get(deck);if(!graph)return;
 let seconds=0,last=-1;
 watchdog=setInterval(()=>{
  if(epoch!==loadEpoch||route!==routeEpoch||deck!==audio)return;
  if(!wanted||deck.paused||deck.seeking||deck.readyState<2){last=-1;return;}
  const now=deck.currentTime;
  if(last>=0&&now>last)seconds+=Math.min(1,now-last);
  last=now;
  if(hasSignal(graph)){seconds=0;if(!graph.signal){graph.signal=true;eqStatus();paintMix();tickOverlap();}return;}
  // Once PCM has been observed, ordinary pauses in the recording are valid.
  if(!graph.signal&&seconds>=3)fallbackEQ(epoch,route);
 },250);
}
function fallbackEQ(epoch,route){
 if(epoch!==loadEpoch||route!==routeEpoch||!streamInfo||!isProcessed(audio))return false;
 eqFallback=true;attachStream(streamInfo,epoch,audio.currentTime||seekRestore,false);return true;
}
function attachStream(info,epoch,position=0,processed=wantsDSP()&&!eqFallback){
 if(processed&&(!supportsDSP(info)||!prepareGraph(processedAudio))){eqFallback=true;processed=false;}
 const route=++routeEpoch;clearAudio();
 audio=processed?processedAudio:plainAudio;
 if(processed)resetGraph(audio,q?.items[q.at]);
 volumes();seekRestore=position;pending=true;eqStatus();render();
 const failed=()=>{if(epoch===loadEpoch&&route===routeEpoch&&!fallbackEQ(epoch,route))handleFailure(epoch);};
 hls=openMedia(info,audio,processed,session=>epoch===loadEpoch&&route===routeEpoch&&hls===session,failed,()=>{
  pending=false;render();if(wanted)void attemptPlay(epoch,route);
 });
 if(!hls&&wanted)void attemptPlay(epoch,route);
 if(processed)reportSilence(epoch,route);
}
function enableDSP(){
 if(!wantsDSP()||eqFallback)return;
 if(streamInfo&&!supportsDSP(streamInfo)){eqFallback=true;eqStatus();return;}
 if(!prepareGraph(processedAudio)){if(streamInfo){eqFallback=true;eqStatus();}return;}
 if(streamInfo&&!isProcessed(audio))attachStream(streamInfo,loadEpoch,audio.currentTime||seekRestore,true);
}
function changeAudioEQ(previous){
 for(const graph of graphs.values())graph.chain.apply(eqState);
 if(previous.enabled!==eqState.enabled&&eqState.enabled)enableDSP();
 eqStatus();paintMix();
}

function updateTime(){const d=Number.isFinite(audio.duration)?audio.duration:(q?.items[q.at]?.duration||0);text('elapsed',fmt(audio.currentTime));text('duration',fmt(d));for(const id of ['progress','now-progress']){const el=$(id);if(!el)continue;el.min=0;el.max=d||1;if(!el.matches(':active'))el.value=audio.currentTime||0;el.disabled=!d||pending;el.style.setProperty('--fill',Math.min(100,(audio.currentTime||0)/Math.max(1,d)*100)+'%');}text('now-elapsed',fmt(audio.currentTime));text('now-duration',fmt(d));}
let lastWidgetSnapshot='', lastWidgetUpdate=0;
function publishWidget(track,playing){
 const bridge=window.GnevifyWidget;
 if(typeof bridge?.update!=='function')return;
 const snapshot=JSON.stringify({title:track?.title||'',artist:track?.artist||'',playing:!!track&&playing,art:validArt(track?.art)});
 const now=Date.now();
 if(snapshot===lastWidgetSnapshot&&(!playing||now-lastWidgetUpdate<5*60*1000))return;
 try{bridge.update(snapshot);lastWidgetSnapshot=snapshot;lastWidgetUpdate=now;}catch{}
}
function render(message){const t=q?.items[q.at];const title=t?.title||'Сейчас ничего не играет';const credit=t ? (q.recs.has(t.id)?'Рекомендация · ':'')+t.artist : 'Выбери трек или запусти волну';
 $('player').closest('.dock').classList.toggle('has-track',!!t);
 const next=q?.items[q.at+1];text('wave-next-title',next?.title||(t?'Конец очереди':'Очередь пуста'));text('wave-next-artist',next?.artist||'');$('wave-next-artist').hidden=!next?.artist;
 text('track-title',title);text('track-artist',credit);text('now-title',title);text('now-artist',credit);
 const notice=message??(q?.waiting?'Подбираем похожие треки…':pending?'Готовим трек…':'');text('player-status',notice);$('player').classList.toggle('buffering',pending);text('now-status',notice);if($('player-status'))$('player-status').hidden=!notice;if($('now-status'))$('now-status').hidden=!notice;
 for(const id of ['track-art','now-art']){
  const image=$(id), art=validArt(t?.art).replace(/-large\.jpg$/,id==='now-art'?'-t500x500.jpg':'-t300x300.jpg');
  if(!image||image.dataset.art===art)continue;
  image.dataset.art=art;
  image.hidden=true;
  if(art){image.alt='';image.onload=()=>{image.hidden=false;};image.onerror=()=>{if(image.dataset.art===art&&art!==t.art&&image.getAttribute('src')!==t.art){image.src=t.art;}else image.hidden=true;};image.src=art;}
  else image.removeAttribute('src');
 }
 const playing=!audio.paused&&!pending&&!q?.waiting, label=playing?'Пауза':'Воспроизвести';
 publishWidget(streamInfo&&!q?.waiting&&audio.ended!==true?t:null,playing);
 $('wave-start').dataset.playing=String(playing&&!!q?.radio);text('wave-start-label',q?.radio&&t?(playing?'Пауза':'Продолжить волну'):'Запустить волну');
 for(const id of ['play','now-play']){const b=$(id);if(b){b.dataset.playing=String(playing);b.setAttribute('aria-label',label);}}
 for(const id of ['shuffle','now-shuffle']){const b=$(id);if(b){b.dataset.mode=mode;b.classList.toggle('active',mode>0);b.setAttribute('aria-pressed',String(mode>0));b.setAttribute('aria-label',modes[mode]);b.title=modes[mode];}}
 for(const id of ['next','now-next','prev','now-prev']){const b=$(id);if(b)b.disabled=!t;}
 const add=$('now-add');if(add)add.hidden=!t;
 const artistLink=$('now-artist');if(artistLink)artistLink.disabled=!t||!S.artistTracks;
 const heart=$('now-like');if(heart){heart.hidden=!t;heart.setAttribute('aria-pressed',String(!!t&&liked(t)));}updateTime();paintMix();
}
function clearAudio(){cancelOverlap();clearInterval(watchdog);const old=hls;hls=null;releaseMedia(audio,old);}
function selectMeta(t){if(!('mediaSession' in navigator)||!window.MediaMetadata)return;try{navigator.mediaSession.metadata=new MediaMetadata({title:t.title,artist:t.artist,artwork:t.art?[{src:t.art}]:[]});}catch{}}
function retryDelay(){return Math.min(20000,2000*2**Math.max(0,fail-1));}
function schedule(s){clearTimeout(retry);const delay=retryDelay();s.retryAt=Date.now()+delay;retry=setTimeout(()=>void prefill(s),delay);}
async function prefill(s,force=false){if(!s||q!==s||(!s.radio&&s.mode!==2)||s.busy||(!force&&!s.waiting&&s.items.length-s.at>6)||Date.now()<(s.retryAt||0))return;
 const serial=++refill;
 const pool=s.radio?E.tasteSeeds([],s.taste,recentSeeds()):s.taste;
 const seeds=batchSeeds(pool,s.discoveryRound++);
 if(!seeds.length){if(s.waiting)render('Подборка закончилась');return;}
 s.busy=true;
 try{const groups=await S.groups(seeds);if(q!==s||serial!==refill)return;
 const recent=unique([...s.items.slice(Math.max(0,s.at-24),s.at+1),...history.slice(0,60)]);
 const excluded=new Set([...s.original,...s.items,...recent].map(t=>t.id));
 const hydrated=new Map(groups.map(g=>[g.seed.id,g.seed]));
 const anchors=pool.map(seed=>hydrated.get(seed.id)||seed);
 s.taste=s.taste.map(seed=>hydrated.get(seed.id)||seed);
 const n=E.fill(s,E.rank(groups,excluded,32,{anchors,recent}));if(overlap&&!overlapMatches(overlap))cancelOverlap();paintMix();if(!n){fail++;schedule(s);if(s.waiting)render('Ищем дальше · повторим автоматически');return;}
 fail=0;s.retryAt=0;if(s.waiting&&wanted)step();
 }catch{if(s===q&&serial===refill){fail++;schedule(s);if(s.waiting)render('Каталог недоступен · повторим автоматически');}}
 finally{if(s===q&&serial===refill){s.busy=false;if(s.waiting&&wanted&&s.at+1<s.items.length)step();}}
}
async function attemptPlay(epoch,route=routeEpoch){
 if(isProcessed(audio))prepareGraph(audio);
 try{await audio.play();}catch(e){if(epoch!==loadEpoch||route!==routeEpoch)return;
  if(e.name==='NotAllowedError'){wanted=false;render('Нажми ▶, чтобы начать воспроизведение');}
  else if(e.name!=='AbortError'&&!fallbackEQ(epoch,route))handleFailure(epoch);
 }
}
function handleFailure(epoch){if(epoch!==loadEpoch)return;cancelOverlap();pending=false;
 if((q?.mode===2||q?.radio)&&wanted){step();return;}wanted=false;render('Не удалось воспроизвести трек');}
function loadTrack(t){
 const epoch=++loadEpoch;++routeEpoch;record={id:t.id,read:0,last:0,done:false};
 clearAudio();streamInfo=null;eqFallback=false;seekRestore=0;pending=true;
 if(wantsDSP())prepareGraph(processedAudio);eqStatus();selectMeta(t);render();
 void S.stream(t).then(info=>{if(epoch!==loadEpoch)return;streamInfo=info;attachStream(info,epoch);}).catch(()=>handleFailure(epoch));
}
function start(items,index,radio=false){if(!items[index])return;clearTimeout(retry);++refill;fail=0;wanted=true;q=E.queue(items,index,mode,radio);q.taste=radio?waveTaste:E.tasteSeeds([q.anchor],[],items);q.discoveryRound=radio?waveSeedCursor:0;loadTrack(q.items[q.at]);void prefill(q,true);}
function step(){if(!q)return;const t=E.advance(q);if(t){wanted=true;loadTrack(t);void prefill(q);return;}
 ++loadEpoch;++routeEpoch;streamInfo=null;clearAudio();pending=false;if(q.waiting){render();void prefill(q);}else{wanted=false;render();}}
function previous(){if(!q||!q.items[q.at])return;cancelOverlap();if(audio.currentTime>3&&!q.waiting){audio.currentTime=0;return;}if(!q.waiting&&q.at>0)--q.at;q.waiting=false;wanted=true;loadTrack(q.items[q.at]);}
function toggle(){if(!q?.items[q.at]){void wave();return;}if(q.waiting){wanted=!wanted;if(wanted&&q.at+1<q.items.length){step();return;}if(wanted)void prefill(q);render(wanted?'Подбираем похожие треки…':'Поиск приостановлен');return;}
 if(wanted&&(!audio.paused||pending)){pausePlayback();return;}wanted=true;if(audio.getAttribute('src')||hls)void attemptPlay(loadEpoch);else if(!pending)loadTrack(q.items[q.at]);render();}
function pausePlayback(){wanted=false;cancelOverlap();audio.pause();render();}
function shuffle(){if(q&&!q.radio)cancelOverlap();mode=(mode+1)%modes.length;save('mode',mode);if(q&&!q.radio){++refill;clearTimeout(retry);q.busy=false;q.retryAt=0;fail=0;E.setMode(q,mode);if(q.waiting&&mode!==2){q.waiting=false;step();}else if(mode===2)void prefill(q,true);}render();toast(modes[mode]);}
function seekTo(value){if(Number.isFinite(value)&&!pending){cancelOverlap();try{audio.currentTime=value;record.last=value;}catch{}}}
function seek(event){seekTo(Number(event.target.value));}
function heard(){updateTime();const t=q?.items[q.at];if(!t||!wanted||record.id!==t.id||record.done)return;const cur=audio.currentTime;const delta=cur-record.last;record.last=cur;if(delta>0&&delta<=2)record.read+=delta;if(record.read>=Math.min(10,Math.max(4,t.duration/4))){record.done=true;const prior=history.find(x=>x.id===t.id);const auto=(q.radio||q.recs.has(t.id))&&prior?.auto!==false;history=[{...slim(t),auto},...history.filter(x=>x.id!==t.id)].slice(0,240);save('history',history);if(!auto)tasteChanged();}}
const on=(id,event,fn)=>$(id)?.addEventListener(event,fn);
for(const key of ['play','now-play'])on(key,'click',toggle);for(const key of ['next','now-next'])on(key,'click',()=>{wanted=true;step();});for(const key of ['prev','now-prev'])on(key,'click',previous);for(const key of ['shuffle','now-shuffle'])on(key,'click',shuffle);for(const key of ['progress','now-progress'])on(key,'change',seek);
on('now-like','click',()=>{const t=q?.items[q.at];if(t)toggleLike(t);});
on('now-add','click',()=>{const t=q?.items[q.at];if(t)addTrack(t);});
on('now-artist','click',()=>{const t=q?.items[q.at];if(t){if($('now-playing')?.open)$('now-playing').close();void openArtist(t);}});
on('artist-back','click',closeArtist);
for(const key of ['player-open','player-cover','track-cover','track-title'])on(key,'click',()=>{const d=$('now-playing');if(d&&!d.open&&typeof d.showModal==='function')d.showModal();});
on('now-eq','click',()=>{$('now-playing').close();view('settings',{focus:true});});
on('now-playing','close',()=>{if(activeView!=='settings')$('player-open')?.focus({preventScroll:true});});
on('wave-refresh','click',()=>void wave());
const volume=$('volume');
if(volume){
 const updateVolume=()=>{const value=Number(volume.value);volumes();paintMix();volume.style.setProperty('--fill',`${Math.round(value*100)}%`);text('volume-value',`${Math.round(value*100)}%`);};
 volume.value=String(load('volume',1));updateVolume();
 volume.addEventListener('input',()=>{updateVolume();save('volume',Number(volume.value));});
}
for(const media of mediaDecks){
 for(const name of ['play','pause','playing','loadedmetadata'])media.addEventListener(name,()=>{
  if(media!==audio||!streamInfo)return;
  if(name==='loadedmetadata'&&seekRestore>0){
   const at=Number.isFinite(media.duration)?Math.min(seekRestore,Math.max(0,media.duration-.1)):seekRestore;
   seekRestore=0;try{media.currentTime=at;record.last=at;}catch{}
  }
  if(name==='loadedmetadata'||name==='playing')pending=false;render();
 });
 media.addEventListener('ended',()=>{
  if(media===overlap?.deck){rejectOverlap(overlap);return;}
  if(media===audio&&media.ended&&wanted&&!(overlap&&finishOverlap(overlap)))step();
 });
 media.addEventListener('timeupdate',()=>{if(media===audio&&streamInfo){heard();tickOverlap();if(window.GnevifyWidget&&Date.now()-lastWidgetUpdate>=5*60*1000)publishWidget(q?.waiting?null:q?.items[q.at],!audio.paused&&!pending&&!audio.ended);}});
 media.addEventListener('seeking',()=>{if(media===audio){cancelOverlap();record.last=media.currentTime;}});
 media.addEventListener('pause',()=>{if(media===audio&&media.paused&&!media.ended)cancelOverlap();});
 media.addEventListener('error',()=>{
  if(!media.error)return;
  if(media===overlap?.deck){rejectOverlap(overlap);return;}
  if(media===audio&&streamInfo&&media.getAttribute('src')&&!hls&&!fallbackEQ(loadEpoch,routeEpoch))handleFailure(loadEpoch);
 });
}
if('mediaSession' in navigator)for(const [name,fn] of Object.entries({play:()=>{if(audio.paused||q?.waiting&&!wanted)toggle();},pause:pausePlayback,nexttrack:()=>{wanted=true;step();},previoustrack:previous,seekto:e=>seekTo(e.seekTime)})){try{navigator.mediaSession.setActionHandler(name,fn);}catch{}}
document.querySelectorAll('button[data-view]').forEach(b=>b.addEventListener('click',()=>{if(b.dataset.view==='library')openList=null;view(b.dataset.view,{focus:true});}));
on('wave-start','click',()=>q?.radio&&q.items[q.at]?toggle():waveRows.length?start(waveRows,0,true):void wave());
async function searchCatalog(){
 const root=$('search-results'),query=$('search-input').value.trim(),serial=++searchEpoch,kind=searchKind;
 if(!query){status(root,'Введи название или имя исполнителя');return;}
 status(root,kind==='playlists'?'Ищем плейлисты…':'Ищем треки…');
 try{
  const rows=kind==='playlists'?await S.searchPlaylists(query):await S.search(query);
  if(serial!==searchEpoch)return;
  if(kind!=='playlists'){trackRows(root,rows,{empty:'Ничего не найдено'});return;}
  if(!rows.length){status(root,'Плейлисты не найдены');return;}
  root.textContent='';
  for(const row of rows){
   const open=button('','playlist-card',()=>void openCatalogPlaylist(row)),mark=node('span','collection-mark'),copy=node('span','collection-copy');
   mark.append(icon('music'));
   if(validArt(row.art)){const image=node('img');image.alt='';image.src=row.art;image.addEventListener('error',()=>image.remove());mark.append(image);}
   copy.append(node('strong','',row.name),node('small','',[row.artist,tracksCount(row.count||0)].filter(Boolean).join(' · ')));
   open.setAttribute('aria-label',row.name);open.append(mark,copy,icon('next'));root.append(open);
  }
 }catch(e){if(serial===searchEpoch)status(root,e.message||'Ошибка поиска');}
}
on('search-form','submit',e=>{e.preventDefault();void searchCatalog();});
const searchModes=document.querySelectorAll('[data-search-kind]');
for(const b of searchModes)b.addEventListener('click',()=>{
 if(!['tracks','playlists'].includes(b.dataset.searchKind)||searchKind===b.dataset.searchKind)return;
 searchKind=b.dataset.searchKind;
 for(const item of searchModes)item.setAttribute('aria-pressed',String(item===b));
 if($('search-input').value.trim())void searchCatalog();
});
function saveImportedPlaylist({title,tracks,skipped,omitted=0}){
 const unavailable=omitted?` ВКонтакте не показал: ${omitted}.`:"";
 if(!tracks.length)throw new Error(`В каталоге не найдено полных совпадений. Пропущено: ${skipped}.${unavailable}`);
 const imported={id:String(Date.now())+Math.random().toString(36).slice(2,8),name:String(title||'Импортированный плейлист').slice(0,90),tracks:tracks.map(slim)};
 const updated=[imported,...lists];
 try{localStorage.setItem('gnevify.lists',JSON.stringify(updated));}
 catch{throw new Error('Не удалось сохранить плейлист на устройстве');}
 lists=updated;tasteChanged();
 const message=`Добавлено: ${tracks.length}. Пропущено: ${skipped}.${unavailable}`;
 text('playlist-link-status',message);
 if($('import-playlist').open){$('import-playlist').close();openPlaylist(imported.id);}
 else if(activeView==='library')library();
 toast(message);
}
let importingVK=false;
on('vk-import','change',async event=>{
 const input=event.target,file=input.files?.[0];if(!file||importingVK||$('playlist-link-submit').disabled){input.value='';return;}
 importingVK=true;input.disabled=true;
 const submit=$('playlist-link-submit'),wasDisabled=submit.disabled;submit.disabled=true;
 try{
  if(file.size>1024*1024)throw new Error('Файл ВКонтакте больше 1 МБ');
  text('playlist-link-status','Читаем метаданные ВКонтакте…');
  const result=await window.GnevifyAuthorizedImport.run({source:'vk',exportText:await file.text()},{searchRaw:S.searchRaw},({done,total})=>text('playlist-link-status',`Сопоставляем треки: ${done} из ${total}`));
  saveImportedPlaylist(result);
 }catch(error){text('playlist-link-status',error.message||'Не удалось импортировать файл ВКонтакте');}
 finally{input.value='';input.disabled=false;submit.disabled=wasDisabled;importingVK=false;}
});
on('playlist-link-form','submit',async event=>{
 event.preventDefault();
 const input=$('playlist-link'), submit=$('playlist-link-submit');
 if(submit.disabled)return;
 const importer=window.GnevifyImport;
 if(!importer){text('playlist-link-status','Импорт по ссылке недоступен в этой сборке');return;}
 submit.disabled=true;
 text('playlist-link-status','Получаем плейлист…');
 try{
  const {title,tracks,skipped,omitted}=await importer.run(input.value,{get:S.get,searchRaw:S.searchRaw,getVKPlaylist:S.getVKPlaylist},({done,total})=>text('playlist-link-status',`Сопоставляем треки: ${done} из ${total}`));
  saveImportedPlaylist({title,tracks,skipped,omitted});
  input.value='';
 }catch(error){text('playlist-link-status',error.message||'Не удалось импортировать плейлист');}
 finally{submit.disabled=false;}
});
on('playlist-back','click',closePlaylist);
on('about-back','click',()=>view(aboutFrom,{focus:true}));
on('playlist-new','click',()=>{$('create-name').value='';$('create-playlist').showModal();});
on('create-form','submit',event=>{event.preventDefault();const l=newList($('create-name').value);if(!l){$('create-name').focus();return;}$('create-playlist').close();openPlaylist(l.id);});
on('import-open','click',()=>$('import-playlist').showModal());
document.querySelectorAll('[data-dismiss]').forEach(b=>b.addEventListener('click',()=>$(b.dataset.dismiss).close()));
on('playlist-import','change',async e=>{const f=e.target.files?.[0];if(!f)return;try{if(f.size>8*1024*1024)throw Error('Файл больше 8 МБ');const d=JSON.parse(await f.text());if(d.format!=='gnevify-playlist'||d.version!==1||typeof d.name!=='string'||!d.name.trim()||!Array.isArray(d.tracks)||d.tracks.length>5000)throw Error('Нужен плейлист GNEVIFY (.json)');
 const tracks=d.tracks.map(t=>{if(!Number.isSafeInteger(t?.id)||t.id<=0||typeof t.title!=='string'||!t.title.trim())throw Error('Некорректный трек в плейлисте');return {id:t.id,title:t.title.slice(0,500),artist:String(t.artist||'—').slice(0,300),duration:Math.max(0,Math.min(86400,Number(t.duration)||0))};});const l=newList(d.name);l.tracks=tracks;save('lists',lists);tasteChanged();if($('import-playlist').open){$('import-playlist').close();openPlaylist(l.id);}else if(activeView==='library')library();toast(`Импортировано: ${l.tracks.length}`);
 }catch(e){text('playlist-link-status',e.message);if(!$('import-playlist').open)toast(e.message);}finally{e.target.value='';}});
// Globally affects playback (Wave, library, search and daily collections).
if($('wave-mix-card'))$('wave-mix-card').hidden=false;
const normalizeInput=$('normalize-enabled');
if(normalizeInput){
 normalizeInput.checked=normalize;normalizeInput.disabled=!Audio||!Level;
 normalizeInput.addEventListener('change',()=>{
  normalize=normalizeInput.checked;save('normalize',normalize);
  if(normalize){enableDSP();for(const [deck,graph] of graphs)try{bindMeter(deck,graph);}catch{}}
  volumes();eqStatus();
 });
}
on('wave-mix','click',()=>{if(!mixSupported)return;cancelOverlap();mixEnabled=!mixEnabled;save('mix',mixEnabled);if(mixEnabled&&!dryMix)enableDSP();paintMix();});
on('crossfade','input',e=>{if(!mixSupported)return;cancelOverlap();crossfade=clamp(Math.round(Number(e.target.value)||0),0,12);save('crossfade',crossfade);if(crossfade&&!dryMix)enableDSP();paintMix();});
const catalogForm=$('catalog-config');
if(catalogForm&&typeof S.configureCatalog==='function'){
 const input=$('catalog-client');
 const showCatalogStatus=message=>text('catalog-config-status',message || (S.hasCatalog()?'Каталог настроен на этом устройстве.':'Введи Client ID для доступа к музыкальному каталогу.'));
 showCatalogStatus();
 catalogForm.addEventListener('submit',event=>{
  event.preventDefault();
  try{
   S.configureCatalog(input.value);
   input.value='';
   showCatalogStatus('Настройка сохранена. Можно открыть поиск и включить музыку.');
  }catch(error){showCatalogStatus(error.message);}
 });
}
bindEqualizer(changeAudioEQ);eqStatus();
window.GnevifyWidgetCommand=command=>{
 if(command==='open'){const dialog=$('now-playing');if(q?.items[q.at]&&!dialog.open)dialog.showModal();return true;}
 if(!q?.items[q.at])return false;
 if(command==='toggle')toggle();
 else if(command==='next'){wanted=true;step();}
 else return false;
 return true;
};
library();view('wave');render();
})();
