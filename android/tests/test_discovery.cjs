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
 const result=E.rank([{seed:rap,tracks:[dub,rec]},{seed:drumSeed,tracks:[dub,drumRec]}]);
 assert.ok(result.some(t=>t.id===31));
 assert.ok(result.some(t=>t.id===5));
 assert.ok(!result.some(t=>t.id===3));
});
