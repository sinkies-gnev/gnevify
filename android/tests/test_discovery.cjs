const {test}=require('node:test');
const assert=require('node:assert/strict');
const E=require('../web/engine.js');
const track=(id,artist,genre,tags='',title='Track '+id,owner=0)=>({id,artist,genre,tags,title,owner});
const rap=track(1,'dark prince','Hip-hop & Rap','trap underground');
const onda=track(2,'ONDA ANDAR','Hip Hop','underground trap');
const dub=track(3,'Wrong Genre','Dubstep','trap underground');
const bass=track(4,'Wrong Bass','Electronic','"tearout dubstep" trap underground');
const rec=track(5,'New Artist','Hip-hop & Rap','trap');

test('shared tags and multiple related votes do not override a hard bass mismatch',()=>{
 const ids=E.rank([{seed:rap,tracks:[dub,bass,rec]},{seed:onda,tracks:[bass,dub,rec]}]).map(t=>t.id);
 assert.deepEqual(ids,[5]);
});
test('hard bass is allowed when it is an actual seed taste, not a discovered track',()=>{
 const ids=E.rank([{seed:rap,tracks:[dub,bass,rec]},{seed:dub,tracks:[bass]}],new Set(),32,{anchors:[rap]}).map(t=>t.id);
 assert.deepEqual(ids,[5]);
 assert.deepEqual(E.rank([{seed:dub,tracks:[bass]}]).map(t=>t.id),[4]);
});
test('prime slots favor different and not already familiar artists',()=>{
 const familiar=[track(6,'dark prince','Rap'),track(7,'dark prince','Rap'),track(8,'ONDA ANDAR','Rap')];
 const fresh=Array.from({length:5},(_,i)=>track(i+9,'Artist '+i,'Rap'));
 const out=E.rank([{seed:rap,tracks:[...familiar,...fresh]}],new Set(),16,{anchors:[rap,onda]});
 assert.deepEqual(out.slice(0,5).map(t=>t.id),fresh.map(t=>t.id));
 assert.equal(out.filter(t=>t.artist==='dark prince').length,1);
});
test('taste seeds ignore autoplay, spread across artists, and use saved music to fill',()=>{
 const queue=E.tasteSeeds([{...dub,auto:true},rap,track(12,'dark prince','Rap')],[onda],[rec]);
 assert.deepEqual(queue.map(t=>t.id),[1,2,5]);
});
test('discovery deduplicates tracks by title and recording artist across uploader aliases',()=>{
 const a=track(20,'Performer','Rap','','Single',123),b=track(21,'Label','Rap','','Single',456);
 assert.deepEqual(E.rank([{seed:rap,tracks:[{...a,credit:'Performer'},{...b,credit:'Performer'}]}]).map(t=>t.id),[20]);
});


test('collaborations and fan uploads do not disguise a familiar artist in the first slots',()=>{
 const alias=track(23,'ONDA ANDAR','Rap');alias.credit='ONDA ANDAR #2016';
 const fan=track(24,'unofficial uploader','Rap','','ONDA ANDAR — Rare Song');
 const collab=track(25,'another archive','Rap');collab.credit='ONDA ANDAR, Friend';
 const fresh=[track(26,'Unfamiliar A','Rap'),track(27,'Unfamiliar B','Rap')];
 const rows=E.rank([{seed:onda,tracks:[alias,fan,collab,...fresh]}]);
 assert.deepEqual(rows.slice(0,2).map(t=>t.id),[26,27]);
 assert.equal(rows.length,3);
});


test('drum and bass in a mixed listening history does not authorize dubstep',()=>{
 const drumSeed=track(30,'Drum artist','Drum & Bass');
 const drumRec=track(31,'Another drum artist','Drum and Bass');
 const second=track(32,'Second Drum artist','Drum & Bass');
 const result=E.rank([{seed:rap,tracks:[dub,rec]},{seed:drumSeed,tracks:[dub,drumRec]}],new Set(),32,{anchors:[rap,drumSeed,second]});
 assert.ok(result.some(t=>t.id===31));
 assert.ok(result.some(t=>t.id===5));
 assert.ok(!result.some(t=>t.id===3));
});


test('multiple related lists and generic tags cannot admit an explicitly foreign genre',()=>{
 const wrong=track(101,'Majix','Latin','trap underground');
 assert.deepEqual(E.rank([{seed:rap,tracks:[wrong,rec]},{seed:onda,tracks:[wrong,rec]}]).map(t=>t.id),[rec.id]);
 assert.deepEqual(E.rank([{seed:wrong,tracks:[track(102,'Another latin artist','Latin'),rec]}]).map(t=>t.id),[102]);
});

test('radio refill deduplicates recordings and spaces artists across the batch seam',()=>{
 const previous=track(103,'New Artist','Rap','','Single');
 const q=E.queue([previous],0,0,true);
 const clone=track(104,'Archive','Rap','','New Artist — Single');
 const same=track(105,'New Artist','Rap');
 const fresh=track(106,'Other Artist','Rap');
 assert.equal(E.fill(q,[clone,same,fresh]),2);
 assert.deepEqual(q.items.map(t=>t.id),[103,106,105]);
});

test('specific scene evidence wins over plain broad genre labels',()=>{
 const seed=track(110,'A','Hip Hop','"dark trap" underground');
 const generic=track(111,'B','Hip Hop');
 const similar=track(112,'C','Hip Hop','"dark trap" underground');
 assert.deepEqual(E.rank([{seed,tracks:[generic,similar]}]).map(t=>t.id),[112]);
 assert.deepEqual(E.rank([{seed:generic,tracks:[track(113,'D','Hip Hop')]}]).map(t=>t.id),[113]);
});


test('a seed without metadata cannot override an established genre',()=>{
 const unknown=track(120,'Unlabelled listener pick','');
 const disco=track(121,'Remixer','Disco');
 const electronica=track(122,'Dance Act','Electronic');
 const connected=track(123,'Related Act','');
 const groups=[{seed:rap,tracks:[rec]},{seed:unknown,tracks:[disco,electronica,connected]}];
 const ids=E.rank(groups).map(t=>t.id);
 assert.ok(ids.includes(rec.id)&&ids.includes(connected.id));
 assert.ok(!ids.includes(disco.id)&&!ids.includes(electronica.id));
});


test('radio and smart discovery omit long DJ sets and require more than a lone bass seed',()=>{
 const dnb=track(130,'ONDA ANDAR','Drum & Bass');
 const peer={...track(131,'Drum&BassArena','Drum & Bass','','Flava D - Energy ft. Stush (Napes Remix)'),duration:228};
 const set={...track(132,'CAFEDJ PERFIL 01','Hip-hop & Rap','','SETMIX - HIP HOP ANTIGO TRAXX'),duration:2488};
 const genres=[{seed:rap,tracks:[set,rec]},{seed:dnb,tracks:[peer]}];
 assert.deepEqual(E.rank(genres).map(t=>t.id),[rec.id]);
 assert.deepEqual(E.rank([genres[1]]).map(t=>t.id),[peer.id]);
 assert.deepEqual(E.queue([set],0,2).items.map(t=>t.id),[set.id]);
});
