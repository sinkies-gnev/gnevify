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
test('a bundled release replaces an obsolete value without manual input',async()=>{
 const storage=store();storage.setItem('gnevify.catalog-client',first);
 const app=boot(storage,second);await app.api.search('artist');
 assert.equal(app.calls[0].searchParams.get('client_id'),second);
 assert.equal(storage.getItem('gnevify.catalog-client'),second);
 assert.equal(typeof app.api.configureCatalog,'undefined');
 assert.doesNotMatch(fs.readFileSync(`${__dirname}/../web/index.html`,'utf8'), /id="catalog-client"/);
});
test('no bundle and no saved ID yields an error without a broken request',async()=>{
 const app=boot(store());await assert.rejects(app.api.search('artist'),/Каталог недоступен/);
 assert.equal(app.calls.length,0);
});
test('broken storage does not block a configured package',async()=>{
 const storage={getItem(){throw Error('unavailable')},setItem(){throw Error('unavailable')}};
 const app=boot(storage,first); await app.api.search('artist');assert.equal(app.calls[0].searchParams.get('client_id'),first);
});
