// Body of WKWebView.callAsyncJavaScript, evaluated only in a VK content world.
if (location.origin !== 'https://vk.ru' || location.pathname !== path || location.search || location.hash) {
  return 'null';
}

const identity = `https://vk.ru/music/playlist${owner}_${playlist}`;
let metadata;
for (const script of document.querySelectorAll('script[type="application/ld+json"]')) {
  if (script.textContent.length > 200000) continue;
  try {
    const candidate = JSON.parse(script.textContent);
    if (candidate?.['@type'] === 'MusicPlaylist' && candidate['@id'] === identity) {
      metadata = candidate;
      break;
    }
  } catch {
    // Ignore unrelated or invalid structured data.
  }
}
const total = metadata?.numTracks;
const title = typeof metadata?.name === 'string' ? metadata.name.trim().slice(0, 256) : '';
const items = document.querySelector('[data-testid="MusicPlaylistPage"] [data-testid="MusicPlaylistTracks_Items"]');
if (!items || !title || !Number.isSafeInteger(total) || total < 0) return 'null';

function recordingID(href) {
  return /^(?:https:\/\/vk\.ru)?\/audio(-?[1-9]\d{0,14}_[1-9]\d{0,14})(?:_[a-zA-Z0-9]+)?$/.exec(href)?.[1];
}

function duration(text, iso) {
  const parts = (iso ? /^PT(?:(\d{1,2})H)?(?:(\d{1,4})M)?(?:(\d{1,5})S)?$/ :
    /^(?:(\d{1,2}):)?(\d{1,4}):([0-5]\d)$/).exec(text);
  if (!parts) return undefined;
  const seconds = (Number(parts[1]) || 0) * 3600 + (Number(parts[2]) || 0) * 60 + (Number(parts[3]) || 0);
  return seconds > 0 && seconds <= 86400 ? seconds : undefined;
}

const durations = new Map();
const durationsByCredit = new Map();
const creditKey = (name, artists) => JSON.stringify([name, artists]);
const structuredTracks = metadata.track?.itemListElement;
if (Array.isArray(structuredTracks)) {
  for (const entry of structuredTracks.slice(0, 500)) {
    const item = entry?.item;
    const seconds = duration(item?.duration, true);
    if (seconds === undefined) continue;
    const id = recordingID(item['@id']);
    if (id) durations.set(id, seconds);
    if (typeof item.name !== 'string') continue;
    const artists = (Array.isArray(item.byArtist) ? item.byArtist : [item.byArtist])
      .map(artist => typeof artist?.name === 'string' ? artist.name.trim() : '');
    if (!artists.length || !artists.every(Boolean)) continue;
    const key = creditKey(item.name.trim(), artists);
    const previous = durationsByCredit.get(key);
    durationsByCredit.set(key, previous === undefined || previous === seconds ? seconds : null);
  }
}

const rows = items.querySelectorAll('[data-testid="MusicTrackRow"]');
const tracks = [];
for (let index = 0; index < Math.min(rows.length, total, 500); index++) {
  const row = rows[index];
  const titleNode = row.querySelector('[data-testid="MusicTrackRow_Title"]');
  const title = titleNode?.textContent.trim().slice(0, 512);
  const artists = Array.from(row.querySelectorAll('[data-testid="MusicTrackRow_Authors"]'))
    .slice(0, 32).map(node => node.textContent.trim().slice(0, 256)).filter(Boolean);
  if (!title || !artists.length) continue;
  const time = row.querySelector('[data-testid="MusicTrackRow_Duration"]')?.textContent.trim();
  const id = recordingID(titleNode.getAttribute('href'));
  // VK appends a version subtitle in a child element; schema.org uses the base title.
  const first = titleNode.firstChild;
  const baseTitle = first?.nodeType === 3 ? first.nodeValue.trim() || title : title;
  const fallback = id ? durations.get(id) : durationsByCredit.get(creditKey(baseTitle, artists));
  const seconds = duration(time, false) ?? fallback ?? undefined;
  tracks.push({title, artists, duration: seconds});
}

const button = items.querySelector('[data-testid="audiolistitems-expandbutton"]');
const label = (button?.getAttribute('label') || button?.textContent || '').trim();
const canExpand = document.readyState === 'complete' && !!button && rows.length < Math.min(total, 500) &&
  /^(show all|показать вс[её])$/i.test(label) && button.getClientRects().length > 0 &&
  getComputedStyle(button).visibility === 'visible' && button.getAttribute('aria-disabled') !== 'true';
const clicked = canExpand && mayExpand;
if (clicked) button.click();
return JSON.stringify({canExpand, clicked, playlist: {owner_id: owner, id: playlist, title, total, tracks}});
