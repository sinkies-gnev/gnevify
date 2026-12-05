(function(w){
'use strict';
const E=w.GnevifyEngine, requests=new Map();let seq=0;
w.GnevifyReply=(id,status,text)=>{const complete=requests.get(String(id));if(complete)complete(Number(status),text);};
class HttpError extends Error {constructor(status){super(status?`Ошибка каталога: HTTP ${status}`:'Не удалось подключиться к каталогу');this.status=status;}}
function nativeGet(method, url, timeout, bridge=w.GnevifyNative){
 return new Promise((resolve,reject)=>{
  const id=String(++seq);
  const done=(status,value)=>{
   if(!requests.delete(id))return;
   clearTimeout(timer);
   if(status>=200&&status<300)resolve(value);else reject(new HttpError(status));
  };
  const timer=setTimeout(()=>done(0),timeout);
  requests.set(id,done);
  try{bridge[method](id,url);}catch{done(0);}
 });
}
function get(url){
 if(w.GnevifyNative?.request)return nativeGet('request',url,16000);
 return fetch(url,{signal:AbortSignal.timeout(15000)}).then(r=>{if(!r.ok)throw new HttpError(r.status);return r.text();});
}
const getVKPlaylist = w.GnevifyNative?.vkPlaylist
 ? async url => JSON.parse(await nativeGet('vkPlaylist',url,32000))
 : w.GnevifyVK?.vkPlaylist ? async url => JSON.parse(await nativeGet('vkPlaylist',url,32000,w.GnevifyVK)) : undefined;
const base='https://api-v2.soundcloud.com';
const catalogKey='gnevify.catalog-client';
const catalogId=value=>typeof value==='string'&&/^[A-Za-z0-9]{32}$/.test(value.trim())?value.trim():'';
let savedClient='';
const bundledClient=catalogId(w.GnevifyPublicClient);
try {
 savedClient=catalogId(w.localStorage.getItem(catalogKey));
 if(bundledClient&&savedClient!==bundledClient)w.localStorage.setItem(catalogKey,bundledClient);
}catch{/* The bundled catalog works without persistent storage. */}
function client(){
 const value=bundledClient||savedClient||w.GnevifyPublicClient;
 if(typeof value!=='string'||!value.trim())throw new Error('Каталог недоступен в этой сборке.');
 return value.trim();
}
async function api(path,params={},origin=base){const url=new URL(path,origin);url.searchParams.set('client_id',client());for(const [k,v] of Object.entries(params))if(v!==undefined&&v!=='')url.searchParams.set(k,v);return JSON.parse(await get(url.href));}
const tracks=data=>(data?.collection||[]).map(E.parse).filter(Boolean);
const track=async id=>E.parse(await api(`/tracks/${id}`));
const related=async id=>tracks(await api(`/tracks/${id}/related`,{limit:42}));
const search=async q=>tracks(await api('/search/tracks',{q,limit:36}));
const searchRaw=async (q,limit=40)=>(await api('/search/tracks',{q,limit:Math.max(1,Math.min(50,Number(limit)||40))})).collection||[];
const positiveId=id=>Number.isSafeInteger(id)&&id>0;
function playlistSummary(raw){
 if(!positiveId(raw?.id)||raw.sharing==='private'||raw.kind!=='playlist'||typeof raw.title!=='string'||!raw.title.trim())return null;
 return {id:raw.id,name:raw.title.slice(0,240),artist:String(raw.user?.username||'').slice(0,160),count:Math.max(0,Number(raw.track_count)||0),art:raw.artwork_url||''};
}
const collection=data=>Array.isArray(data)?data:Array.isArray(data?.collection)?data.collection:[];
const searchPlaylists=async q=>collection(await api('/search/playlists',{q,limit:30})).map(playlistSummary).filter(Boolean);
async function playlist(id){
 if(!positiveId(id))throw new Error('Плейлист недоступен');
 const raw=await api(`/playlists/${id}`), info=playlistSummary(raw);
 if(!info||info.id!==id||!Array.isArray(raw.tracks))throw new Error('Плейлист недоступен');
 const input=raw.tracks.filter(t=>positiveId(t?.id)).slice(0,500);
 const byId=new Map(), stubIds=new Set();
 for(const row of input){
  const parsed=E.parse(row);
  if(parsed)byId.set(row.id,parsed);
  else if(!row.media&&(!row.policy||row.policy==='ALLOW')&&row.streamable!==false)stubIds.add(row.id);
 }
 const missing=[...stubIds].filter(id=>!byId.has(id));
 for(let at=0;at<missing.length;at+=40){
  const batch=missing.slice(at,at+40), requested=new Set(batch);
  const rows=collection(await api('/tracks',{ids:batch.join(',')}));
  for(const row of rows){const t=E.parse(row);if(t&&requested.has(t.id))byId.set(t.id,t);}
 }
 return {...info,tracks:input.map(row=>byId.get(row.id)).filter(Boolean)};
}
async function artistTracks(item){
 let owner=item?.owner;
 if(!positiveId(owner)&&positiveId(item?.id))owner=(await api(`/tracks/${item.id}`))?.user?.id;
 if(!positiveId(owner))return [];
 const path=`/users/${owner}/tracks`, out=new Map();let offset=0;
 for(let page=0;page<4;page++){
  const data=await api(path,{limit:30,offset,linked_partitioning:1});
  for(const raw of collection(data)){const t=E.parse(raw);if(t&&(!t.owner||t.owner===owner))out.set(t.id,t);}
  if(!data?.next_href)break;
  try{
   const next=new URL(data.next_href,base), value=next.searchParams.get('offset');
   if(next.origin!==base||next.pathname!==path||!/^\d{1,5}$/.test(value||'')||Number(value)<=offset)break;
   offset=Number(value);
  }catch{break;}
 }
 return [...out.values()];
}
const charts=async(round=0)=>{
 const rows=await api('/charts',{kind:'trending',genre:'soundcloud:genres:all-music',limit:28,offset:(round%8)*28});
 return (rows.collection||[]).map(r=>E.parse(r.track||r)).filter(Boolean);
};
async function groups(seeds,round=0){
 const batch=await Promise.allSettled(seeds.slice(0,5).map(async seed=>{
  const [info,first]=await Promise.all([seed.stream?seed:track(seed.id).catch(()=>null),related(seed.id)]);
  const peers=first.filter(E.recommendationTrack);
  if(!round||!peers.length)return {seed:info||seed,tracks:peers};
  const anchor=peers[(round-1)%peers.length];
  const more=await related(anchor.id).catch(()=>[]);
  return {seed:info||seed,tracks:[...peers,...more.filter(E.recommendationTrack)]};
 }));
 if(batch.length&&batch.every(r=>r.status==='rejected'))throw batch[0].reason;
 return batch.flatMap(r=>r.status==='fulfilled'?[r.value]:[]);
}
function checkedStream(s){const u=new URL(s);if(u.protocol!=='https:'||u.username||u.password||u.port||!/(^|\.)(sndcdn\.com|soundcloud\.cloud)$/.test(u.hostname))throw new Error('Получен неподдерживаемый адрес аудио');return u.href;}
async function stream(value){
 const resolve=async t=>{if(!t?.stream)throw new Error('Трек недоступен');return {url:checkedStream((await api(t.stream,{track_authorization:t.authorization||undefined})).url),hls:t.protocol==='hls'};};
 if(value.stream){try{return await resolve(value);}catch{/* resolve expired metadata again */}}
 return resolve(await track(value.id));
}
w.GnevifyProvider={track,related,search,searchPlaylists,playlist,artistTracks,charts,groups,stream,get,searchRaw,getVKPlaylist};
})(window);
