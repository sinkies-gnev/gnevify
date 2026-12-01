(function(global){
'use strict';
const key = s => String(s || '').toLowerCase().replace(/ё/g,'е').replace(/[^\p{L}\p{N}]+/gu,' ').trim();
function genre(s){const k=key(s);return ({'hip hop rap':'hip hop',rap:'hip hop','рэп':'hip hop','drum bass':'drum and bass',dnb:'drum and bass','alt rock':'alternative rock'})[k] || (/^\d+$/.test(k) ? '' : k);}
const tagset=s=>new Set((String(s||'').match(/"[^"]+"|[^\s]+/g)||[]).slice(0,64).map(key).filter(k=>k.length>=3&&!['mix','prod','music','soundcloud','remix','featuring','feat'].includes(k)));
function parse(raw){
 if (!raw || !Number.isSafeInteger(raw.id) || raw.id<=0 || /^(BLOCK|SNIP)$/.test(raw.policy) || raw.streamable===false || Number(raw.duration)<5000) return null;
 const streams=(raw.media?.transcodings||[]).filter(v=>!v.snipped && /^https:\/\/(api-v2|api)\.soundcloud\.com\//i.test(v.url||''));
 const best=streams.find(v=>v.format?.protocol==='hls'&&v.format?.mime_type?.startsWith('audio/mp4')) || streams.find(v=>v.format?.protocol==='progressive'&&v.format?.mime_type?.startsWith('audio/mpeg'));
 if(!best) return null;
 return {id:raw.id,artist:String(raw.user?.username||'—'),credit:String(raw.publisher_metadata?.artist||'').slice(0,240),owner:raw.user?.id||0,title:String(raw.title||'Без названия'),genre:raw.genre||'',tags:raw.tag_list||'',duration:Math.floor(raw.duration/1000),art:/^https:\/\/i1\.sndcdn\.com\//.test(raw.artwork_url||'')?raw.artwork_url:'',stream:best.url,protocol:best.format.protocol,authorization:raw.track_authorization||''};
}
// Catalog genres and tags are noisy. In particular, "trap" appears on both rap
// and bass music; it is not enough to override an explicit genre mismatch.
const bassGenres=[
 ['dubstep',/\b(?:dubstep|tearout|brostep|riddim|deathstep|briddim)\b|дабстеп|риддим/],
 ['dnb',/\b(?:drum(?: and)? bass|dnb|d n b|jungle)\b|драм н бейс/],
 ['hard dance',/\b(?:hardbass|hard bass|hardstyle|jumpstyle)\b|хардбасс/],
 ['phonk house',/\b(?:phonk house|house phonk|brazilian phonk|drift phonk)\b/],
];
function bassStyles(track){
 const description=[genre(track.genre),...tagset(track.tags)].join(' / ');
 return bassGenres.filter(([,rule])=>rule.test(description)).map(([style])=>style);
}
function family(value){
 const g=genre(value);
 if(/^(?:hip hop(?: and rap)?|rap|trap(?: rap)?|drill|cloud rap|underground rap|boom bap|хип хоп)$/.test(g))return 'hip hop';
 if(/^(?:r b(?: soul)?|rnb|soul|neo soul)$/.test(g))return 'soul';
 if(/^(?:rock|alt rock|alternative rock|indie rock)$/.test(g))return 'rock';
 if(/^(?:electronic|music|other|unknown|all music|alternative)$/.test(g))return '';
 return g;
}
const artistKey=value=>key(String(value||'').replace(/\s+#\d{4}\s*$/u,''));
function performerKeys(track){
 const credit=String(track.credit||'').split(/\s*(?:,|&|\bfeat\.?\s)\s*/iu).map(artistKey).filter(Boolean);
 const prefix=String(track.title||'').match(/^(.{2,70}?)\s+[-–—]\s+\S/u)?.[1];
 return [...new Set([...(credit.length?credit:[artistKey(track.artist)]),artistKey(prefix)].filter(k=>k&&k!=='—'))];
}
const performer=t=>performerKeys(t)[0]||`owner ${t.owner||t.id}`;
const recording=t=>performer(t)+'\n'+key(t.title);
function tasteSeeds(history,likes,saved,limit=12){
 const out=[],artists=new Set(),titles=new Set();
 for(const track of [...history.filter(t=>!t.auto).slice(0,24),...likes.slice(0,24),...saved]){
  if(!track?.id)continue;
  const artist=performer(track), title=recording(track);
  if(artists.has(artist)||titles.has(title))continue;
  artists.add(artist);titles.add(title);out.push(track);
  if(out.length>=limit)break;
 }
 return out;
}
function rank(groups,exclude=new Set(),limit=32,{anchors=groups.map(g=>g.seed),recent=[]}={}){
 const trusted=new Set(anchors.map(t=>t.id));
 const familiar=new Set([...anchors,...recent].flatMap(performerKeys));
 const familiarKey=t=>performerKeys(t).find(artist=>familiar.has(artist));
 const seen=new Set([...exclude,...anchors.map(t=>t.id),...groups.map(g=>g.seed.id)]);
 const signatures=new Set([...anchors,...recent].map(recording));
 const votes=new Map();
 for(const {seed,tracks} of groups){
  if(!trusted.has(seed.id))continue;
  for(const id of new Set(tracks.map(t=>t.id)))votes.set(id,(votes.get(id)||0)+1);
 }
 const best=new Map();
 for(const {seed,tracks} of groups){
  if(!trusted.has(seed.id))continue;
  const sg=family(seed.genre), tags=tagset(seed.tags), bassTaste=new Set(bassStyles(seed));
  for(const [i,t] of tracks.entries()){
   if(!t?.id||seen.has(t.id)||signatures.has(recording(t))||bassStyles(t).some(style=>!bassTaste.has(style)))continue;
   const tg=family(t.genre), same=!!sg&&sg===tg, conflict=!!sg&&!!tg&&!same;
   const related=votes.get(t.id)||1;
   const overlap=[...tagset(t.tags)].filter(tag=>tags.has(tag)).length;
   // Missing metadata can use a strong graph edge; known conflicting genres
   // require corroboration as well as matching tags, not just a high list position.
   if(conflict?(related<2||overlap<2):(!same&&(i>12&&related<2&&overlap<1)))continue;
   const score=26-Math.min(i,42)*.52+(same?24:conflict?-20:0)+Math.min(overlap,3)*6+(Math.min(related,4)-1)*8;
   if(score<12)continue;
   const signature=recording(t), old=best.get(signature);
   if(!old||score>old.score)best.set(signature,{t,score});
  }
 }
 const sorted=[...best.values()].sort((a,b)=>(b.score-(familiarKey(b.t)?13:0))-(a.score-(familiarKey(a.t)?13:0)));
 const out=[],counts=new Map(),ids=new Set();
 for(const pass of ['new','familiar','more']){
  for(const {t} of sorted){
   if(out.length>=limit)return out;
   const known=familiarKey(t), artist=known||performer(t), count=counts.get(artist)||0;
   if(ids.has(t.id)||(pass==='new'&&(known||count))||(pass==='familiar'&&(!known||count))||(pass==='more'&&(known||count>=2)))continue;
   ids.add(t.id);counts.set(artist,count+1);out.push(t);
  }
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
const api={key,genre,parse,rank,tasteSeeds,queue,fill,advance,setMode};if(typeof module!=='undefined')module.exports=api;else global.GnevifyEngine=api;
})(globalThis);
