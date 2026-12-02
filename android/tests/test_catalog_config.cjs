const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const source=fs.readFileSync(`${__dirname}/../web/provider-api.js`,'utf8');
const first='A'.repeat(32), second='B'.repeat(32);
function boot(storage, bundled) {
 const calls=[];
 const window={GnevifyPublicClient:bundled,localStorage:storage,GnevifyEngine:{parse:()=>null},GnevifyNative:{request(id,input){
  calls.push(new URL(input));window.GnevifyReply(id,200,'{"collection":[]}');
 }}};
 vm.runInNewContext(source,{window,URL,setTimeout,clearTimeout});return {api:window.GnevifyProvider,calls};
}
function store() {
 const data=new Map();return {getItem:k=>data.get(k)??null,setItem:(k,v)=>data.set(k,v)};
}
test('a configured installation seeds storage and playback catalog survives a public upgrade',async()=>{
 const storage=store(); const before=boot(storage,first); await before.api.search('artist');
 const after=boot(storage); await after.api.search('artist');
 assert.equal(after.calls[0].searchParams.get('client_id'),first);
});
test('public install accepts a local setting, keeps previous value for malformed input, and persists it',async()=>{
 const storage=store();const app=boot(storage);
 await assert.rejects(app.api.search('artist'),/Настройки/);assert.equal(app.calls.length,0);
 app.api.configureCatalog(` ${second} `);
 assert.throws(()=>app.api.configureCatalog('invalid'));
 const next=boot(storage,first);await next.api.search('artist');assert.equal(next.calls[0].searchParams.get('client_id'),second);
});
test('broken web storage does not block a configured package or claim a save succeeded',async()=>{
 const storage={getItem(){throw Error('unavailable')},setItem(){throw Error('unavailable')}};
 const app=boot(storage,first); await app.api.search('artist');assert.equal(app.calls[0].searchParams.get('client_id'),first);
 assert.throws(()=>app.api.configureCatalog(second),/сохранить/);
});
