const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const path=require('node:path');
const window={GnevifyEngine:require('../web/engine.js')};
for(const name of ['authorized-import.js','import-api.js']) vm.runInNewContext(fs.readFileSync(path.join(__dirname,'../web',name),'utf8'),{window,URL});
const run=window.GnevifyImport.run;
const url='https://vk.ru/music/playlist/534973323_49_example';
const row={title:'Road',artists:['Example Band'],duration:183};
const hit={id:7,title:'Road',policy:'ALLOW',streamable:true,duration:183000,user:{username:'Example Band'},publisher_metadata:{artist:'Example Band'},media:{transcodings:[{format:{protocol:'hls',mime_type:'audio/mp4'},url:'https://api-v2.soundcloud.com/media/7'}]}};
test('VK share text uses the canonical resolver and reports missing rows',async()=>{
 const result=await run('Вот плейлист https://vk.com/music?z=audio_playlist534973323_49%2Fexample',{
  get:assert.fail,searchRaw:async()=>[hit],getVKPlaylist:async target=>{
   assert.equal(target,url);
   return {owner_id:'534973323',id:'49',title:'VK Playlist',total:5,tracks:[row,{...row,duration:null},row]};
  }});
 assert.equal(result.title,'VK Playlist');assert.deepEqual(Array.from(result.tracks,x=>x.id),[7,7]);
 assert.equal(result.skipped,3);assert.equal(result.omitted,2);
});
test('rejects a different playlist',async()=>{
 await assert.rejects(run(url,{get:assert.fail,searchRaw:assert.fail,getVKPlaylist:async()=>({owner_id:'534973323',id:'50',tracks:[row],total:1})}),/другого/);
});
test('rejects unsafe paths, lookalikes and individual tracks',async()=>{
 for(const link of [url.replace('vk.ru','vk.ru.example'),url.replace('music/playlist/','audio'),url.replace('music/playlist/','music/../music/playlist/')])
  await assert.rejects(run(link,{get:assert.fail,searchRaw:assert.fail,getVKPlaylist:assert.fail}),/Нужна ссылка/);
});
test('fails when VK renders no tracks',async()=>{
 await assert.rejects(run(url,{get:assert.fail,searchRaw:assert.fail,getVKPlaylist:async()=>({owner_id:'534973323',id:'49',title:'Empty',total:5,tracks:[]})}),/не показал|не вернул/);
});
test('accepts the compact VK playlist URL and keeps its IDs',async()=>{
 const res=await run('https://vk.ru/music/playlist534973323_49_example',{get:assert.fail,searchRaw:async()=>[hit],getVKPlaylist:async target=>{
  assert.equal(target,url);return {owner_id:534973323,id:49,title:'Public',total:1,tracks:[row]};
 }});assert.equal(res.tracks.length,1);
});
