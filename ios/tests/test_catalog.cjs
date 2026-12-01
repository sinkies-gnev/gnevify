const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
const fs=require('node:fs');
const source=fs.readFileSync(`${__dirname}/../web/provider-api.js`,'utf8');
function catalog(reply){
 const calls=[];
 const window={GnevifyPublicClient:'fixture',GnevifyEngine:{parse:t=>t?.playable?t:null},GnevifyNative:{request(id,input){
  const url=new URL(input);calls.push(url);
  try{window.GnevifyReply(id,200,JSON.stringify(reply(url)));}catch{window.GnevifyReply(id,404,'');}
 }}};
 vm.runInNewContext(source,{window,URL,setTimeout,clearTimeout});return {api:window.GnevifyProvider,calls};
}
test('playlist search excludes private, malformed, and non-playlist rows',async()=>{
 const {api,calls}=catalog(()=>({collection:[{id:9,kind:'playlist',title:'Public list',track_count:5,user:{username:'Curator'}},{id:8,kind:'playlist',sharing:'private',title:'Private'},{id:-6,title:'Invalid'},{id:10,kind:'track',title:'Wrong kind'}]}));
 const result=await api.searchPlaylists('jazz');
 assert.deepEqual(Array.from(result,x=>x.id),[9]);
 assert.equal(calls[0].pathname,'/search/playlists');
 assert.equal(calls[0].searchParams.get('q'),'jazz');
});
test('playlist restores duplicate stubs in source order and skips unavailable recordings',async()=>{
 const {api,calls}=catalog(url=>{
  if(url.pathname==='/playlists/7')return {id:7,kind:'playlist',title:'Night set',tracks:[{id:2,policy:'ALLOW'},{id:1,playable:true},{id:2,policy:'ALLOW'},{id:3},{id:4,policy:'BLOCK'},{id:5,policy:'SNIP'}]};
  if(url.pathname==='/tracks')return [{id:3,playable:false},{id:2,playable:true}];
  throw Error('unexpected path');
 });
 const result=await api.playlist(7);
 assert.deepEqual(Array.from(result.tracks,t=>t.id),[2,1,2]);
 assert.equal(calls[1].searchParams.get('ids'),'2,3');
});
test('artist catalog resolves legacy saved tracks and follows bounded next offsets',async()=>{
 const {api,calls}=catalog(url=>{
  if(url.pathname==='/tracks/19')return {id:19,playable:true,user:{id:42}};
  if(url.pathname==='/users/42/tracks')return url.searchParams.get('offset')==='10'?{collection:[{id:20,playable:true,owner:42}]}:{collection:[],next_href:'https://api-v2.soundcloud.com/users/42/tracks?offset=10'};
  throw Error('unexpected path');
 });
 const result=await api.artistTracks({id:19});
 assert.deepEqual(Array.from(result,t=>t.id),[20]);
 assert.equal(calls.length,3);
});
