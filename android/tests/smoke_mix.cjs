// Usage: node tests/smoke_mix.cjs <chromium.exe> <ffmpeg.exe> [mse|hls|wav]
const fs=require('node:fs'), path=require('node:path'), http=require('node:http');
const {spawn,execFileSync}=require('node:child_process'),assert=require('node:assert/strict');
const [chrome,ffmpeg,format='hls']=process.argv.slice(2);
if(!chrome||!ffmpeg||!['mse','hls','wav'].includes(format))throw Error('Pass Chromium executable, FFmpeg executable and optionally hls or wav');
const web=path.resolve(__dirname,'../web'),tmp=fs.mkdtempSync(path.resolve(__dirname,'mix-smoke-'));
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
async function until(fn,ms=8000){const end=Date.now()+ms;while(Date.now()<end){try{const v=await fn();if(v)return v;}catch{}await sleep(35);}throw Error('Timed out');}
const fixtures={};let hits=[];
const server=http.createServer((req,res)=>{
 const url=new URL(req.url,'http://localhost').pathname;
 const headers={'Cache-Control':'no-store'};
 if(url==='/provider.js'){
  res.writeHead(200,{...headers,'Content-Type':'application/javascript'});
  return res.end(`addEventListener('DOMContentLoaded',()=>{const tracks=[1,2,3].map(id=>({id,title:'Tone '+id,artist:'Fixture',duration:10}));GnevifyProvider.search=async()=>tracks;GnevifyProvider.stream=async t=>({url:'/fixture'+t.id+'.${format!=='wav'?'m3u8':'wav'}',hls:${format!=='wav'}});});`);
 }
 const name=url==='/'?'index.html':url.slice(1);
 const file=fixtures[name]||(!name.includes('/')&&path.join(web,name));
 if(!file||!fs.existsSync(file)||!fs.statSync(file).isFile()){res.writeHead(404);return res.end();}
 if(fixtures[name])hits.push(name);
 const mime={'.html':'text/html','.js':'application/javascript','.css':'text/css','.wav':'audio/wav','.m3u8':'application/vnd.apple.mpegurl','.m4s':'audio/mp4','.mp4':'audio/mp4'};
 res.writeHead(200,{...headers,'Content-Length':fs.statSync(file).size,'Content-Type':mime[path.extname(name)]||'application/octet-stream'});
 fs.createReadStream(file).pipe(res);
});
async function run(){
 for(const [i,hz] of [300,520,740].entries()){
  const name=`fixture${i+1}`,opts=format!=='wav'?['-c:a','aac','-f','hls','-hls_segment_type','fmp4','-hls_time','1','-hls_playlist_type','vod','-hls_fmp4_init_filename',`${name}-init.mp4`,`${name}.m3u8`]:[`${name}.wav`];
  execFileSync(ffmpeg,['-v','error','-f','lavfi','-i',`sine=frequency=${hz}:sample_rate=48000:duration=10`,...opts],{cwd:tmp});
 }
 for(const name of fs.readdirSync(tmp))fixtures[name]=path.join(tmp,name);
 server.listen(0,'127.0.0.1');await new Promise(r=>server.once('listening',r));
 const origin=`http://127.0.0.1:${server.address().port}`;
 let browser,ws;
 try{
  browser=spawn(chrome,['--headless','--disable-gpu','--no-first-run','--no-default-browser-check','--disable-background-networking','--remote-debugging-port=0',`--user-data-dir=${path.join(tmp,'profile')}`,'about:blank'],{stdio:'ignore'});
  browser.on('error',error=>console.error(error));
  const port=await until(()=>Number(fs.readFileSync(path.join(tmp,'profile','DevToolsActivePort'),'utf8').split('\n')[0]));
  const tab=(await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find(x=>x.type==='page');
  ws=new WebSocket(tab.webSocketDebuggerUrl);await new Promise((r,j)=>{ws.addEventListener('open',r);ws.addEventListener('error',j);});
  let serial=0;const replies=new Map(),errors=[];
  ws.addEventListener('message',e=>{const m=JSON.parse(e.data);if(m.id)replies.get(m.id)?.(m);else if(m.method==='Runtime.exceptionThrown')errors.push(m.params.exceptionDetails);});
  const cdp=(method,params={})=>new Promise((r,j)=>{const id=++serial;replies.set(id,m=>{replies.delete(id);m.error?j(Error(m.error.message)):r(m.result);});ws.send(JSON.stringify({id,method,params}));});
  const js=async expression=>{const r=await cdp('Runtime.evaluate',{expression,returnByValue:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description||r.exceptionDetails.text);return r.result.value;};
  await cdp('Runtime.enable');await cdp('Emulation.setDeviceMetricsOverride',{width:360,height:800,deviceScaleFactor:1,mobile:true});
  if(format==='mse')await cdp('Emulation.setUserAgentOverride',{userAgent:'Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.0.0 Mobile Safari/537.36'});
  await cdp('Page.navigate',{url:origin});await until(()=>js('typeof GnevifyProvider!=="undefined" && document.readyState==="complete"'));
  const click=async selector=>{
   const {x,y}=await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});e.scrollIntoView({block:'center'});const r=e.getBoundingClientRect(),x=r.x+r.width/2,y=r.y+r.height/2;if(!e.contains(document.elementFromPoint(x,y)))throw Error('Not hittable: '+e.id);return {x,y};})()`);
   await cdp('Input.dispatchMouseEvent',{type:'mousePressed',button:'left',clickCount:1,x,y});
   await cdp('Input.dispatchMouseEvent',{type:'mouseReleased',button:'left',clickCount:1,x,y});
  };
  await click('#wave-mix');assert.equal(await js('document.querySelector("#wave-mix").getAttribute("aria-pressed")'),'true');
  await click('button[data-view="search"]');await sleep(250);await click('#search-input');await cdp('Input.insertText',{text:'fixture'});
  await click("#search-submit");
  await until(()=>js('document.querySelector("#search-results .row-main")!==null'));
  await click('#search-results .row-main');
  const snapshot=()=>js(`(()=>{const a=document.querySelector('#audio'),b=document.querySelector('#audio-mix');return {a:a.currentTime,b:b.currentTime,av:a.volume,bv:b.volume,ap:a.paused,bp:b.paused,src:a.getAttribute('src'),title:document.querySelector('#track-title').textContent,mix:document.querySelector('#wave-mix-status').textContent};})()`);
  const initial=await until(async()=>{const s=await snapshot();return s.a>.25&&!s.ap&&s;});
  if(format==='mse')assert.ok(initial.src.startsWith('blob:'));
  const overlap=await until(async()=>{const s=await snapshot();return s.a>8&&s.b>.15&&!s.ap&&!s.bp&&s.av<.95&&s.av>.05&&s.bv>.05&&s.bv<.95&&s;},16000);
  const later=await until(async()=>{const s=await snapshot();return s.a>overlap.a&&s.b>overlap.b&&s.bv>overlap.bv&&!s.ap&&!s.bp&&s;},1500);
  assert.equal(later.mix,'Идёт переход');assert.ok(Math.abs(later.av+later.bv-1)<.001);
  const promoted=await until(async()=>{const s=await snapshot();return s.title==='Tone 2'&&s.ap&&!s.src&&!s.bp&&s.b>later.b&&s;});
  await click('#next');const skipped=await until(async()=>{const s=await snapshot();return s.title==='Tone 3'&&(!s.ap||!s.bp)&&(s.a>.25||s.b>.25)&&s;}).catch(async e=>{throw Error(e.message+': '+JSON.stringify(await snapshot())+' errors='+JSON.stringify(errors));});
  if(format!=='wav')assert.ok(hits.some(n=>n.startsWith('fixture2')&&n.endsWith('.m4s')));
  assert.deepEqual(errors,[]);
  console.log(JSON.stringify({format,initial,overlap,later,promoted,skipped,fixtureHits:[...new Set(hits)]},null,2));
 }finally{ws?.close();browser?.kill();}
}
run().catch(e=>{console.error(e);process.exitCode=1;}).finally(()=>server.close());
