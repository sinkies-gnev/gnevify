const {test}=require('node:test');
const assert=require('node:assert/strict');
const U=require('../web/updater.js');
const asset=(name,tag='updates-v1')=>`https://github.com/sinkies-gnev/gnevify/releases/download/${tag}/${name}`;
const feed=(platform,entry)=>JSON.stringify({schema:1,[platform]:entry});
test('compares versions numerically and never offers an older or same release',()=>{
 for(const v of ['1.4.3','1.3.9','1.4.3-beta','1.04.4'])
  assert.equal(U.available(feed('ios',{version:v,url:asset('GNEVIFY-AltStore.ipa')}),'ios','1.4.3'),null);
 assert.equal(U.available(feed('ios',{version:'1.4.10',url:asset('GNEVIFY-AltStore.ipa')}),'ios','1.4.3').version,'1.4.10');
});
test('only the exact project and expected release assets are accepted',()=>{
 const valid=asset('GNEVIFY-android.apk');
 for(const url of [valid.replace('github.com','github.com.example.com'),valid.replace('https:','http:'),valid+'?a=b',asset('file.exe'),asset('GNEVIFY-android.apk','%2e%2e'),valid.replace('github.com','x@github.com'),valid.replace('sinkies-gnev','other')])
  assert.equal(U.available(feed('android',{version:'1.4.4',url}),'android','1.4.3'),null);
 const offered=U.available(feed('android',{version:'1.4.4',url:valid,notes:'<b>Тест</b>'}),'android','1.4.3');
 assert.equal(offered.url,valid);assert.equal(offered.notes,'<b>Тест</b>');
});
test('invalid and oversized feeds fail closed',()=>{
 for(const raw of ['x','null','{"schema":2}',' '.repeat(70000)])assert.throws(()=>U.available(raw,'ios','1.4.3'));
});
test('AltStore link is tied to the canonical source and not to feed input',()=>{
 const url=new URL(U.altStore);
 assert.equal(url.protocol,'altstore:');assert.equal(url.host,'source');
 assert.equal(url.searchParams.get('url'),'https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/altstore.json');
});
