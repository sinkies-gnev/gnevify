(function(w){
'use strict';
const E=w.GnevifyEngine, requests=new Map();let seq=0;
w.GnevifyReply=(id,status,text)=>{const complete=requests.get(String(id));if(complete)complete(Number(status),text);};
class HttpError extends Error {constructor(status){super(status?`Ошибка каталога: HTTP ${status}`:'Не удалось подключиться к каталогу');this.status=status;}}
function get(url){
 if(w.GnevifyNative?.request)return new Promise((resolve,reject)=>{const id=String(++seq);const done=(status,value)=>{if(!requests.delete(id))return;clearTimeout(timer);if(status>=200&&status<300)resolve(value);else reject(new HttpError(status));};const timer=setTimeout(()=>done(0),16000);requests.set(id,done);try{w.GnevifyNative.request(id,url);}catch{done(0);}});
 return fetch(url,{signal:AbortSignal.timeout(15000)}).then(r=>{if(!r.ok)throw new HttpError(r.status);return r.text();});
}
const base='https://api-v2.soundcloud.com';
function client(){
 const value=w.GnevifyPublicClient;
 if(typeof value!=='string'||!value.trim())throw new Error('Каталог не настроен в этой сборке');
 return value.trim();
}
async function api(path,params={},origin=base){const url=new URL(path,origin);url.searchParams.set('client_id',client());for(const [k,v] of Object.entries(params))if(v!==undefined&&v!=='')url.searchParams.set(k,v);return JSON.parse(await get(url.href));}
const tracks=data=>(data?.collection||[]).map(E.parse).filter(Boolean);
const track=async id=>E.parse(await api(`/tracks/${id}`));
const related=async id=>tracks(await api(`/tracks/${id}/related`,{limit:42}));
const search=async q=>tracks(await api('/search/tracks',{q,limit:36}));
const searchRaw=async (q,limit=40)=>(await api('/search/tracks',{q,limit:Math.max(1,Math.min(50,Number(limit)||40))})).collection||[];
const charts=async()=>{
 const rows=await api('/charts',{kind:'trending',genre:'soundcloud:genres:all-music',limit:28});
 return (rows.collection||[]).map(r=>E.parse(r.track||r)).filter(Boolean);
};
const groups=async seeds=>(await Promise.allSettled(seeds.slice(0,5).map(async seed=>{
 const [info,peers]=await Promise.all([seed.stream?seed:track(seed.id).catch(()=>null),related(seed.id)]);
 return {seed:info||seed,tracks:peers};
}))).flatMap(r=>r.status==='fulfilled'?[r.value]:[]);
function checkedStream(s){const u=new URL(s);if(u.protocol!=='https:'||u.username||u.password||u.port||!/(^|\.)(sndcdn\.com|soundcloud\.cloud)$/.test(u.hostname))throw new Error('Получен неподдерживаемый адрес аудио');return u.href;}
async function stream(value){
 const resolve=async t=>{if(!t?.stream)throw new Error('Трек недоступен');return {url:checkedStream((await api(t.stream,{track_authorization:t.authorization||undefined})).url),hls:t.protocol==='hls'};};
 if(value.stream){try{return await resolve(value);}catch{/* resolve expired metadata again */}}
 return resolve(await track(value.id));
}
w.GnevifyProvider={track,related,search,charts,groups,stream,get,searchRaw};
})(window);
