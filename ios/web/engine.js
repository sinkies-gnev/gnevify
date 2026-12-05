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
 ['dnb',/\b(?:drum(?: and| n| in)? bass|dnb|d n b|d b|jungle|neurofunk)\b|драм[ -]н[ -]б[эе]йс/],
 ['hard dance',/\b(?:hardbass|hard bass|hardstyle|jumpstyle)\b|хардбасс/],
 ['phonk house',/\b(?:phonk house|house phonk|brazilian phonk|drift phonk)\b/],
];
function bassStyles(track){
 const description=[genre(track.genre),key(track.title),...tagset(track.tags)].join(' / ');
 return bassGenres.filter(([,rule])=>rule.test(description)).map(([style])=>style);
}
function family(value){
 const g=genre(value);
 if(/^(?:hip hop(?: and rap)?|rap|trap(?: rap)?|drill|cloud rap|underground rap|boom bap|хип хоп)$/.test(g))return 'hip hop';
 if(/^(?:r b(?: soul)?|rnb|soul|neo soul)$/.test(g))return 'soul';
 if(/^(?:rock|alt rock|alternative rock|indie rock)$/.test(g))return 'rock';
 if(/^(?:music|other|unknown|all music|alternative|none|not set)$/.test(g))return '';
 return g;
}
const artistKey=value=>key(String(value||'').replace(/\s+#\d{4}\s*$/u,''));
function performerKeys(track){
 const credit=String(track.credit||'').split(/\s*(?:,|&|\bfeat\.?\s)\s*/iu).map(artistKey).filter(Boolean);
 const prefix=String(track.title||'').match(/^(.{2,70}?)\s+[-–—]\s+\S/u)?.[1];
 return [...new Set([...(credit.length?credit:[artistKey(track.artist)]),artistKey(prefix)].filter(k=>k&&k!=='—'))];
}
const performer=t=>performerKeys(t)[0]||`owner ${t.owner||t.id}`;
function recording(t){
 const title=String(t.title||'');
 const prefixed=title.match(/^(.{2,70}?)\s+[-–—]\s+(.+)$/u);
 const artist=prefixed&&!t.credit?artistKey(prefixed[1]):performer(t);
 return artist+'\n'+key(prefixed&&performerKeys(t).includes(artistKey(prefixed[1]))?prefixed[2]:title);
}
function samePerformer(a,b){
 return !!a&&!!b&&((a.owner>0&&a.owner===b.owner)||performerKeys(a).some(k=>performerKeys(b).includes(k)));
}
const scenePatterns=[
 ['dark trap',/\bdark trap\b/], ['phonk',/\b(?:memphis rap|phonk)\b/],
 ['cloud rap',/\bcloud rap\b/], ['plugg',/\b(?:plugg|pluggnb)\b/],
 ['hyperpop',/\bhyperpop\b/], ['house',/\b(?:house|edm|techno|trance|indie dance)\b/],
 ['latin',/\b(?:latin|reggaeton|regional mexicano|corridos?)\b/],
];
function soundStyle(t){
 const g=family(t.genre), tags=tagset(t.tags);
 const desc=[genre(t.genre),...tags].join(' / ');
 const styles=scenePatterns.filter(([,rule])=>rule.test(desc)).map(([style])=>style);
 return {g,tags,styles,bass:bassStyles(t)};
}
function recommendationTrack(track){
 const seconds=Number(track?.duration)||0;
 return !!track?.id&&seconds<=900&&!(seconds>=360&&/\b(?:setmix|dj (?:set|mix)|continuous mix|full album|full set|radio show)\b/.test(key(track.title)));
}
function tasteSeeds(history,likes,saved,limit=12){
 const out=[],artists=new Set(),titles=new Set();
 for(const track of [...history.filter(t=>!t.auto).slice(0,24),...likes.slice(0,24),...saved]){
  if(!recommendationTrack(track))continue;
  const artist=performer(track), title=recording(track);
  if(artists.has(artist)||titles.has(title))continue;
  artists.add(artist);titles.add(title);out.push(track);
  if(out.length>=limit)break;
 }
 return out;
}
function rank(groups,exclude=new Set(),limit=32,{anchors=groups.map(g=>g.seed),recent=[],boundary=null}={}){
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
 const best=new Map(), metadata=new Map();
 const style=t=>{if(!metadata.has(t))metadata.set(t,soundStyle(t));return metadata.get(t);};
 const seedsById=new Map(anchors.filter(recommendationTrack).map(t=>[t.id,t]));
 for(const {seed} of groups){if(seedsById.has(seed.id)&&recommendationTrack(seed))seedsById.set(seed.id,seed);}
 const eligible=[...seedsById.values()];
 const known=eligible.map(style).filter(s=>s.g||s.styles.length||s.bass.length);
 const permitsBass=value=>{
  const matching=eligible.filter(t=>style(t).bass.includes(value));
  const independent=new Set(matching.map(performer));
  const other=known.some(s=>!s.bass.length&&(s.g||s.styles.length));
  return independent.size>=2||(independent.size===1&&!other);
 };
 const bassAllowed=new Map(bassGenres.map(([value])=>[value,permitsBass(value)]));
 for(const {seed,tracks} of groups){
  if(!trusted.has(seed.id))continue;
  if(!seedsById.has(seed.id))continue;
  const a=style(seed);
  if(a.bass.some(value=>!bassAllowed.get(value)))continue;
  for(const [i,t] of tracks.entries()){
   if(!recommendationTrack(t)||seen.has(t.id)||signatures.has(recording(t)))continue;
   const b=style(t), related=votes.get(t.id)||1;
   if(b.bass.some(value=>!bassAllowed.get(value)||!a.bass.includes(value)))continue;
   if(!a.g&&!a.styles.length&&b.g&&known.length&&!known.some(s=>s.g===b.g||s.styles.some(value=>b.styles.includes(value))))continue;
   const match=a.styles.some(value=>b.styles.includes(value))||a.bass.some(value=>b.bass.includes(value));
   if(b.styles.length&&!match&&(!a.g||a.g!==b.g||a.styles.length))continue;
   if(a.g&&b.g&&a.g!==b.g&&!match)continue;
   const same=!!a.g&&a.g===b.g;
   const overlap=[...b.tags].filter(tag=>a.tags.has(tag)).length;
   if(a.styles.length&&!match&&overlap<2&&related<2)continue;
   if(!same&&!match&&overlap===0&&i>8&&related<2)continue;
   const score=26-Math.min(i,42)*.52+(same?24:0)+(match?26:0)+Math.min(overlap,3)*6+(Math.min(related,4)-1)*8;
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
   if(ids.has(t.id)||(boundary!==null&&samePerformer(out[out.length-1]||boundary,t))||(pass==='new'&&(known||count))||(pass==='familiar'&&(!known||count))||(pass==='more'&&(known||count>=2)))continue;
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
 q.items=q.items.filter((t,i)=>{if(i<cut&&(q.recs.delete(t.id)||q.radio)){removed++;return false;}return true;});q.at-=removed;
 const seen=new Set(q.items.map(t=>t.id));
 if(q.radio){
  const signatures=new Set(q.items.map(recording)),pool=candidates.filter(recommendationTrack);
  let added=0;
  while(q.items.length-q.at-1<20){
   const i=pool.findIndex(t=>!seen.has(t.id)&&!signatures.has(recording(t))&&!samePerformer(q.items[q.items.length-1],t));
   if(i<0)break;
   const [t]=pool.splice(i,1);seen.add(t.id);signatures.add(recording(t));q.recs.add(t.id);q.items.push(t);added++;
  }
  return added;
 }
 const tail=q.items.splice(q.at+1);const slots=Math.max(Math.ceil(tail.length/3),8-tail.length);const built=[];
 const signatures=new Set([...q.original,...q.items,...tail].map(recording));
 for(const t of candidates){if(built.length>=slots)break;if(!recommendationTrack(t)||seen.has(t.id)||signatures.has(recording(t)))continue;signatures.add(recording(t));seen.add(t.id);q.recs.add(t.id);built.push(t);}
 let n=0;tail.forEach((t,i)=>{q.items.push(t);if(!q.radio&&(i%3===1||i+1===tail.length)&&built[n])q.items.push(built[n++]);});
 q.items.push(...built.slice(n));return built.length;
}
function setMode(q,mode){
 q.mode=mode;if(q.radio||!q.items[q.at])return;
 const counts=new Map();for(const t of q.items.slice(0,q.at+1))if(!q.recs.has(t.id))counts.set(t.id,(counts.get(t.id)||0)+1);
 const tail=q.original.filter(t=>{const n=counts.get(t.id)||0;if(n)counts.set(t.id,n-1);return !n;});if(mode)shuffled(tail);
 q.items=q.items.slice(0,q.at+1).concat(tail);q.recs=new Set(q.items.filter(t=>q.recs.has(t.id)).map(t=>t.id));
}
const api={key,genre,parse,rank,tasteSeeds,recommendationTrack,queue,fill,advance,setMode};if(typeof module!=='undefined')module.exports=api;else global.GnevifyEngine=api;
})(globalThis);
