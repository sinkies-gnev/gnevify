(function (root) {
'use strict';
const endpoint = 'https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/';
const feedURL = endpoint + 'stable.json';
const altStore = 'altstore://source?url=' + encodeURIComponent(endpoint + 'altstore.json');
const release = /^https:\/\/github\.com\/sinkies-gnev\/gnevify\/releases\/download\/[A-Za-z0-9][A-Za-z0-9._-]{0,63}\/([A-Za-z0-9._-]+)$/;
const files = {ios:['GNEVIFY-AltStore.ipa','GNEVIFY-iphone.ipa'],android:['GNEVIFY-android.apk','GNEVIFY.apk']};
function version(s) {
  if (typeof s !== 'string' || !/^(0|[1-9][0-9]{0,5})\.(0|[1-9][0-9]{0,5})\.(0|[1-9][0-9]{0,5})$/.test(s)) return null;
  return s.split('.').map(Number);
}
function available(raw, platform, installed) {
  if (typeof raw !== 'string' || raw.length > 65536) throw Error('Invalid update response');
  const feed = JSON.parse(raw);
  if (feed?.schema !== 1) throw Error('Unsupported update feed');
  const entry = feed[platform], current = version(installed), next = version(entry?.version);
  if (!current || !next || !files[platform] || typeof entry.url !== 'string') return null;
  const path = release.exec(entry.url);
  if (!path || path[0] !== entry.url || !files[platform].includes(path[1])) return null;
  const diff = next[0]-current[0] || next[1]-current[1] || next[2]-current[2];
  if (diff <= 0) return null;
  const notes = typeof entry.notes === 'string' ? entry.notes.slice(0,1500) : '';
  return {version:entry.version,url:entry.url,notes};
}
if (typeof module !== 'undefined' && module.exports) {
  module.exports = {available,altStore};
  return;
}
const doc = root.document, ua = root.navigator.userAgent;
const platform = /Android/i.test(ua) ? 'android' : /iPhone|iPad|iPod/i.test(ua) ? 'ios' : '';
const card = doc.getElementById('update-controls');
if (!platform || !root.GnevifyNative || !card) return;
const installed = doc.querySelector('meta[name="gnevify-version"]')?.content;
if (!version(installed)) return;
const byId = id => doc.getElementById(id);
const dialog = byId('updates-dialog'), check = byId('updates-check'), text = byId('updates-status');
const action = byId('updates-action'), source = byId('updates-source');
let pending = false, offered = null, nextCheck = 0, snoozed = '';
try { snoozed = root.localStorage.getItem('gnevify.update-snoozed') || ''; } catch {}
card.hidden = false;
byId('updates-installed').textContent = 'Текущая версия: ' + installed;
if (platform === 'ios') { source.href = altStore; source.hidden = false; }
function show() {
  if (!offered || dialog.open || doc.querySelector('dialog[open]')) return;
  if (typeof dialog.showModal !== 'function') return;
  byId('updates-heading').textContent = 'Доступно обновление ' + offered.version;
  byId('updates-notes').textContent = offered.notes || 'Новая версия GNEVIFY готова к установке.';
  byId('updates-hint').textContent = platform === 'ios'
    ? 'Добавьте источник GNEVIFY в AltStore Classic, затем обновите приложение в AltStore.'
    : 'Откройте APK и подтвердите установку поверх текущей версии.';
  action.href = platform === 'ios' ? altStore : offered.url;
  action.textContent = platform === 'ios' ? 'Открыть AltStore' : 'Скачать APK';
  dialog.showModal();
}
dialog.addEventListener('close', () => {
  if (!offered) return;
  snoozed = offered.version;
  try { root.localStorage.setItem('gnevify.update-snoozed', snoozed); } catch {}
});
async function poll(manual) {
  if (pending || (!manual && Date.now()<nextCheck)) return;
  pending = true; check.disabled = true;
  if (manual) text.textContent = 'Проверяем…';
  try {
    offered = available(await root.GnevifyProvider.get(feedURL),platform,installed);
    nextCheck = Date.now()+6*60*60*1000;
    text.textContent = offered ? 'Доступна версия ' + offered.version : 'Обновлений нет';
    if (offered && (manual || offered.version !== snoozed)) show();
  } catch {
    nextCheck = Date.now()+15*60*1000;
    if (manual) text.textContent = 'Не удалось проверить обновления. Попробуй позже.';
  } finally { pending = false; check.disabled = false; }
}
check.addEventListener('click',() => void poll(true));
doc.addEventListener('visibilitychange',() => { if (!doc.hidden) void poll(false); });
root.setTimeout(() => { if (!doc.hidden) void poll(false); }, 2200);
})(typeof window !== 'undefined' ? window : null);
