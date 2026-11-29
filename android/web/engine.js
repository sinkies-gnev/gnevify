(function(global){
'use strict';
const key = s => String(s || '').toLowerCase().replaceAll('ё','е').replace(/[^\p{L}\p{N}]+/gu,' ').trim();
function genre(s){const k=key(s);return ({'hip hop rap':'hip hop',rap:'hip hop','рэп':'hip hop','drum bass':'drum and bass',dnb:'drum and bass','alt rock':'alternative rock'})[k] || (/^\d+$/.test(k) ? '' : k);}
const tagset=s=>new Set((String(s||'').match(/"[^"]+"|[^\s]+/g)||[]).slice(0,64).map(key).filter(k=>k.length>=3&&!['mix','prod','music','soundcloud','remix','featuring','feat'].includes(k)));
function parse(raw){
 if (!raw || !Number.isSafeInteger(raw.id) || raw.id<=0 || /^(BLOCK|SNIP)$/.test(raw.policy) || raw.streamable===false || Number(raw.duration)<5000) return null;
 const streams=(raw.media?.transcodings||[]).filter(v=>!v.snipped && /^https:\/\/(api-v2|api)\.soundcloud\.com\//i.test(v.url||''));
 const best=streams.find(v=>v.format?.protocol==='hls'&&v.format?.mime_type?.startsWith('audio/mp4')) || streams.find(v=>v.format?.protocol==='progressive'&&v.format?.mime_type?.startsWith('audio/mpeg'));
 if(!best) return null;
 return {id:raw.id,artist:String(raw.user?.username||'—'),owner:raw.user?.id||0,title:String(raw.title||'Без названия'),genre:raw.genre||'',tags:raw.tag_list||'',duration:Math.floor(raw.duration/1000),art:/^https:\/\/i1\.sndcdn\.com\//.test(raw.artwork_url||'')?raw.artwork_url:'',stream:best.url,protocol:best.format.protocol,authorization:raw.track_authorization||''};
}
function rank(groups,exclude=new Set(),limit=32){
 const votes=new Map(); for(const g of groups) for(const id of new Set(g.tracks.map(t=>t.id)))votes.set(id,(votes.get(id)||0)+1);
 const sorted=groups.map(({seed,tracks})=>{
  let g=genre(seed.genre); const tags=tagset(seed.tags);
  if(!g){const modes={};for(const t of tracks.slice(0,14)){const k=genre(t.genre);if(k)modes[k]=(modes[k]||0)+1;}g=Object.keys(modes).sort((a,b)=>modes[b]-modes[a]).find(k=>modes[k]>=3)||'';}
  return tracks.map((t,i)=>{const tg=genre(t.genre),same=!!g&&g===tg,conflict=!!g&&!!tg&&!same,overlap=[...tagset(t.tags)].filter(x=>tags.has(x)).length,v=votes.get(t.id);const artist=(seed.owner&&seed.owner===t.owner)||key(seed.artist)===key(t.artist);
    const eligible=same||overlap||v>1||(!conflict&&i<19)||i<7;
    return {t,score:eligible?26-Math.min(i,33)*.5+(same?22:conflict?-18:0)+Math.min(overlap,4)*8+(Math.min(v,4)-1)*8+(artist?-11:5):-Infinity};}).filter(x=>x.score>=14).sort((a,b)=>b.score-a.score);
 });
 const seen=new Set([...exclude,...groups.map(g=>g.seed.id)]),names=new Set(),artists=new Map(),out=[];
 while(out.length<limit){let found=false;
  for(const list of sorted){let x;
   while((x=list.shift())){const t=x.t,k=key(t.artist),sig=k+'\n'+key(t.title);if(seen.has(t.id)||names.has(sig)||(artists.get(k)||0)>=3)continue;
    seen.add(t.id);names.add(sig);artists.set(k,(artists.get(k)||0)+1);out.push(t);found=true;break;}
   if(out.length>=limit)break;
  }
  if(!found)break;
 }
 return out;
}
function shuffled(items){for(let i=items.length-1;i>0;i--){const j=Math.floor(Math.random()*(i+1));[items[i],items[j]]=[items[j],items[i]];}return items;}
function queue(list,index,mode,radio=false){
 let items=list.slice();if(mode&&!radio&&index>=0&&index<list.length){const [first]=items.splice(index,1);items=[first,...shuffled(items)];index=0;}
 return {original:list.slice(),items,at:index,anchor:items[index],mode,radio,waiting:false,recs:new Set()};
}
function advance(q){if(q.at+1<q.items.length){q.waiting=false;return q.items[++q.at];}if(q.mode===2||q.radio)q.waiting=true;else q.at=q.items.length;return null;}
function fill(q,candidates,lookback=72){
 if ((!q.radio&&q.mode!==2)||!q.items[q.at])return 0;
 let removed=0;const cut=Math.max(0,q.at-lookback);
 q.items=q.items.filter((t,i)=>{if(i<cut&&q.recs.delete(t.id)){removed++;return false;}return true;});q.at-=removed;
 const seen=new Set(q.items.map(t=>t.id));const tail=q.items.splice(q.at+1);const slots=Math.max(Math.ceil(tail.length/3),8-tail.length);const built=[];
 for(const t of candidates){if(built.length>=slots)break;if(seen.has(t.id))continue;seen.add(t.id);q.recs.add(t.id);built.push(t);}
 let n=0;tail.forEach((t,i)=>{q.items.push(t);if(!q.radio&&(i%3===1||i+1===tail.length)&&built[n])q.items.push(built[n++]);});
 q.items.push(...built.slice(n));return built.length;
}
function setMode(q,mode){
 q.mode=mode;if(q.radio||!q.items[q.at])return;
 const counts=new Map();for(const t of q.items.slice(0,q.at+1))if(!q.recs.has(t.id))counts.set(t.id,(counts.get(t.id)||0)+1);
 const tail=q.original.filter(t=>{const n=counts.get(t.id)||0;if(n)counts.set(t.id,n-1);return !n;});if(mode)shuffled(tail);
 q.items=q.items.slice(0,q.at+1).concat(tail);q.recs=new Set(q.items.filter(t=>q.recs.has(t.id)).map(t=>t.id));
}
const api={key,genre,parse,rank,queue,fill,advance,setMode};if(typeof module!=='undefined')module.exports=api;else global.GnevifyEngine=api;
})(globalThis);
