(function(w){
'use strict';

const MAX_ROWS = 500;
const YANDEX_HOSTS = new Set(['music.yandex.ru', 'music.yandex.com', 'music.yandex.by',
  'music.yandex.kz', 'music.yandex.uz', 'music.yandex.com.tr']);
const YANDEX_ID = '(?:(?:ch|lk|ar)\\.)?[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}';
const SPOTIFY_ID = '[a-zA-Z0-9]{22}';
const INVALID = 'Нужна ссылка на публичный плейлист Яндекс Музыки, Spotify или ВКонтакте.';

function entriesFromLink(link) {
  if (typeof link !== 'string' || link.length > 8192) return [];
  return link.trim().split(/\s+/u).map(part => part.replace(/^[<(\["'«“]+|[>)\]"'»”,;。]+$/gu, ''));
}

function parseLink(part) {
  const uri = new RegExp(`^spotify:playlist:(${SPOTIFY_ID})$`).exec(part);
  if (uri) return { provider: 'spotify', id: uri[1] };
  // Validate the raw path before URL normalization can remove dot segments.
  const match = /^(?:https:\/\/)?([a-z][a-z0-9.-]*)\/([^\s?#]+)(?:[?#]\S*)?$/i.exec(part);
  if (!match) return null;
  const host = match[1].toLowerCase(), path = match[2].replace(/\/$/, '');
  if (host === 'open.spotify.com') {
    const id = new RegExp(`^(?:(?:embed|intl-[a-zA-Z]{2,8}(?:-[a-zA-Z0-9]{2,8})*)/)?playlist/(${SPOTIFY_ID})$`).exec(path)?.[1];
    return id ? { provider: 'spotify', id } : null;
  }
  if (!YANDEX_HOSTS.has(host)) return null;
  const modern = new RegExp(`^(?:(?:users/[a-z0-9_.-]{1,128}/)?playlists?|iframe/playlist/[a-z0-9_.-]{1,128})/(${YANDEX_ID})$`, 'i').exec(path);
  if (path.split('/').some(segment => segment === '.' || segment === '..')) return null;
  if (modern) return { url: `/playlist/${modern[1]}` };
  const legacy = /^(?:users\/([a-z0-9_.-]{1,128})\/playlists|iframe\/playlist\/([a-z0-9_.-]{1,128}))\/([1-9]\d{0,9})$/.exec(path);
  if (legacy && Number(legacy[3]) <= 4294967295)
    return { url: `/users/${legacy[1] || legacy[2]}/playlists/${legacy[3]}` };
  return null;
}

const text = value => typeof value === 'string' ? value.trim() : '';
const totalRows = (rows, count) => Math.max(rows.length, Number.isSafeInteger(count) ? count : 0);
function readJSON(body, limit, provider) {
  if (typeof body !== 'string' || body.length > limit) throw new Error(`${provider}: ответ слишком большой или недоступен.`);
  try { return JSON.parse(body); }
  catch { throw new Error(`${provider}: не удалось прочитать список треков.`); }
}

function entry(title, artists, duration, version = '') {
  title = text(title);
  if (!title || title.length > 512 || !Array.isArray(artists) || artists.length < 1 || artists.length > 32 ||
      artists.some(name => !name || name.length > 256) || !Number.isSafeInteger(duration) || duration < 5000) return null;
  return {title, artists, duration, version: text(version).slice(0, 256)};
}

function readYandex(body) {
  const list = readJSON(body, 16 * 1024 * 1024, 'Яндекс Музыка')?.result;
  if (!list || list.visibility !== 'public' || list.available === false)
    throw new Error('Яндекс Музыка: публичный плейлист недоступен.');
  const title = text(list.title), rows = list.tracks;
  if (!title || !Array.isArray(rows)) throw new Error('Яндекс Музыка: нет списка треков или названия.');
  return {title, total: totalRows(rows, list.trackCount), entries: rows.slice(0, MAX_ROWS).map(row => {
    const track = row?.track === undefined ? row : row.track;
    if (!track || !Array.isArray(track.artists) || track.artists.length > 32) return null;
    return entry(track.title, track.artists.map(a => text(a?.name)), track.durationMs, track.version);
  })};
}

function readSpotify(body, id) {
  const provider = 'Spotify';
  const limit = 4 * 1024 * 1024;
  if (typeof body !== 'string' || body.length > limit) throw new Error(`${provider}: ответ слишком большой или недоступен.`);
  // Read the inert JSON payload only. This also runs in WebViews without a DOM.
  const opening = /<script\b[^<>]*\sid\s*=\s*(['"])__NEXT_DATA__\1[^<>]*>/i.exec(body);
  if (!opening) throw new Error('Spotify: публичный плейлист недоступен.');
  const rest = body.slice(opening.index + opening[0].length);
  const end = rest.search(/<\/script\s*>/i);
  if (end < 0) throw new Error('Spotify: неполный ответ.');
  const list = readJSON(rest.slice(0, end), limit, provider)?.props?.pageProps?.state?.data?.entity;
  if (list?.type !== 'playlist' || list.id !== id || !Array.isArray(list.trackList))
    throw new Error('Spotify: публичный плейлист недоступен.');
  const rows = list.trackList;
  return {title: text(list.title) || text(list.name) || 'Плейлист Spotify',
    total: totalRows(rows, list.trackCount), entries: rows.slice(0, MAX_ROWS).map(row => {
      if (row?.entityType !== 'track' || typeof row.uri !== 'string' || !row.uri.startsWith('spotify:track:')) return null;
      const artists = text(row.subtitle).split(/,\s+|\s+[·•]\s+/u).map(text);
      return entry(row.title, artists, row.duration);
    })};
}

const SEARCH_LIMIT = 40;
const TRANSLIT = Object.fromEntries(Array.from('абвгдежзийклмнопрстуфхцчшщъыьэюя', (letter, i) =>
  [letter, 'a b v g d e zh z i i k l m n o p r s t u f kh ts ch sh shch - y - e yu ya'.split(' ')[i].replace('-', '')]));
const transliterate = value => value.toLowerCase().replace(/ё/g, 'е').replace(/[а-я]/g, c => TRANSLIT[c]);
const fold = (value, engine) => transliterate(engine.key(value.normalize('NFC').replace(/['’]/g, '')
  .replace(/\p{Script=Latin}/gu, c => c.normalize('NFD').replace(/\p{M}/gu, ''))));
const searchText = value => text(value).slice(0, 1024);
const FEATURE = /[ (\[]+(?:feat(?:uring)?|ft|with)\.?\s+([^()[\]]+?)[)\]]?\s*$/iu;
const CREDIT_DELIMITER = /,\s*|\s+(?:&|and)\s+/iu;
const OFFICIAL = /(?:\s+[([]?(?:official music video|official audio|official video)[)\]]?)\s*$/iu;
const TITLE_SEPARATOR = /\s+[-–—|]\s+|:\s+/gu;

function splitFeature(value) {
  const match = FEATURE.exec(value);
  return match ? [value.slice(0, match.index).trim(), match[1].trim()] : [value, ''];
}

function creditMatches(artists, credit, engine) {
  const normal = fold(credit, engine);
  const expected = artists.map(a => fold(a, engine));
  if (!normal || expected.some(a => !a)) return false;
  if (normal === expected.join(' ')) return true;
  if (artists.length === 1) {
    const artist = expected[0], alias = /^(.*?)\(([^()]+)\)\s*$/.exec(credit);
    return (artist.length >= 4 && [artist + ' official', artist + ' music', artist + 'music'].includes(normal)) ||
      !!(alias && [fold(alias[1], engine), fold(alias[2], engine)].includes(artist));
  }
  let rest = ` ${normal} `;
  // Match the longest credit first when artist names share a word.
  for (const artist of expected.sort((a,b) => b.length - a.length)) {
    const token = ` ${artist} `, at = rest.indexOf(token);
    if (at < 0) return false;
    rest = rest.slice(0, at) + ' ' + rest.slice(at + token.length);
  }
  return /^(?:(?:and|feat|ft|featuring|with)\s+)*$/u.test(rest.trimStart());
}

function sourceTitle(source, engine) {
  const [title, fromTitle] = splitFeature(source.title.replace(OFFICIAL, ''));
  const bareVersion = /^(?:feat(?:uring)?|ft|with)\.?\s+(.+)$/iu.exec(source.version);
  const [version, fromVersion] = splitFeature(bareVersion ? '' : source.version);
  const artists = source.artists.slice();
  for (const featuring of [fromTitle, fromVersion, bareVersion?.[1]].filter(Boolean)) {
    const names = featuring.split(CREDIT_DELIMITER).map(text).filter(Boolean);
    if (!creditMatches(artists.slice(1), featuring, engine)) {
      for (const name of names) if (!artists.some(artist => creditMatches([artist], name, engine))) artists.push(name);
    }
  }
  const base = [title, version].filter(Boolean).join(' ');
  return {base, artists, comparable: fold(base, engine), duration: source.duration};
}

function matchesTitle(expected, candidate, engine) {
  const value = fold(candidate, engine);
  return expected === value || expected === value.replace(/ original mix$/u, '');
}

function candidateScore(expected, raw, engine) {
  if (raw?.policy !== 'ALLOW' || raw.streamable !== true || !Number.isSafeInteger(raw.duration)) return null;
  const difference = Math.abs(expected.duration - raw.duration);
  if (difference > 3000 || !expected.comparable) return null;
  const title = searchText(raw.title).replace(OFFICIAL, '');
  if (!title || text(raw.title).length > 1024) return null;
  const publisher = searchText(raw.publisher_metadata?.artist), uploader = searchText(raw.user?.username);
  const artists = expected.artists, lead = artists.slice(0, 1);
  const scoreCredit = (credit, feature, titleCredit = '') => {
    const include = name => [name, feature].filter(Boolean).join(' ');
    if (feature) {
      const guests = artists.slice(1);
      const listed = feature.split(CREDIT_DELIMITER).map(text).filter(Boolean);
      if (!creditMatches(guests, feature, engine) &&
          (!listed.length || !listed.every(name => guests.some(artist => creditMatches([artist], name, engine))))) return 0;
    }
    if (credit && (creditMatches(artists, credit, engine) || creditMatches(artists, include(credit), engine)))
      return creditMatches(lead, uploader, engine) ? 6 : 5;
    if (credit && !creditMatches(lead, credit, engine)) return 0;
    if (titleCredit && (creditMatches(artists, titleCredit, engine) || creditMatches(artists, include(titleCredit), engine))) return 3;
    if (uploader && (creditMatches(artists, uploader, engine) || creditMatches(artists, include(uploader), engine))) return 2;
    return 0;
  };
  const [base, feature] = splitFeature(title);
  let score = matchesTitle(expected.comparable, base, engine) ? scoreCredit(publisher, feature) : 0;
  // For uploads titled "Artist (feat. Guest) - Song", separate credit before splitting the feature.
  for (const separator of title.matchAll(TITLE_SEPARATOR)) {
    const left = title.slice(0, separator.index), right = title.slice(separator.index + separator[0].length);
    for (const [song, credit] of [[right, left], [left, right]]) {
      const [songName, guest] = splitFeature(song);
      if (!matchesTitle(expected.comparable, songName, engine)) continue;
      const [credited, prefixGuest] = splitFeature(credit);
      const guests = guest || prefixGuest;
      if (!creditMatches(artists, credit, engine) && !creditMatches(artists, [credited, guests].filter(Boolean).join(' '), engine) &&
          !creditMatches(lead, credited, engine)) continue;
      score = Math.max(score, scoreCredit(publisher, guests, credited));
    }
  }
  if (!score && difference <= 350 && artists.length > 1) {
    const quoted = /^(.*?)\s+["'«“](.*)["'»”]\s*$/u.exec(title);
    if (quoted && matchesTitle(expected.comparable, quoted[2], engine)) {
      const [credit, guest] = splitFeature(quoted[1]);
      const names = guest.split(CREDIT_DELIMITER).map(text).filter(Boolean);
      const sourceGuests = artists.slice(1);
      const verifiedGuests = creditMatches(sourceGuests, guest, engine) ||
        (names.length > 0 && names.every(name => sourceGuests.some(artist => creditMatches([artist], name, engine))));
      if (verifiedGuests && creditMatches(lead, credit, engine) &&
          (!publisher || creditMatches(lead, publisher, engine) || creditMatches(artists, publisher, engine))) score = 1;
    }
  }
  if (!score || !Array.isArray(raw.media?.transcodings) || raw.media.transcodings.some(row => !row || typeof row !== 'object')) return null;
  const track = engine.parse(raw);
  return track ? {score, difference, track} : null;
}

function compareCandidates(a, b) {
  return b.score - a.score || a.difference - b.difference || a.track.id - b.track.id;
}

async function findTrack(source, searchRaw, engine) {
  const expected = sourceTitle(source, engine);
  const first = [...source.artists, source.title, source.version].filter(Boolean).join(' ');
  const byLead = `${source.artists[0]} ${expected.base}`;
  const queryKeys = new Set(), candidates = new Map();
  for (const input of [first, byLead, expected.base, transliterate(byLead)]) {
    const query = searchText(input), key = engine.key(query);
    if (!key || queryKeys.has(key)) continue;
    queryKeys.add(key);
    const rows = await searchRaw(query);
    if (!Array.isArray(rows)) throw new Error('В ответе каталога нет списка треков.');
    for (const row of rows.slice(0, SEARCH_LIMIT)) {
      const candidate = candidateScore(expected, row, engine);
      if (!candidate) continue;
      const old = candidates.get(candidate.track.id);
      if (!old || compareCandidates(candidate, old) < 0) candidates.set(candidate.track.id, candidate);
    }
    const [best] = [...candidates.values()].sort(compareCandidates);
    if (best && best.score >= 5) return best.track;
  }
  const [best, runnerUp] = [...candidates.values()].sort(compareCandidates);
  if (best && runnerUp && best.score === runnerUp.score && runnerUp.difference - best.difference > 750) return null;
  return best?.track || null;
}

async function readPlaylist(target, get) {
  const spotify = target.provider === 'spotify';
  const url = spotify ? `https://open.spotify.com/embed/playlist/${target.id}`
    : `https://api.music.yandex.ru${target.url}?page-size=${MAX_ROWS}`;
  let body;
  try {
    body = await get(url);
  } catch (error) {
    const status = error?.status;
    const detail = Number.isInteger(status) && status >= 100 && status <= 599 ? ` (HTTP ${status})` : '';
    throw new Error(`${spotify ? 'Spotify' : 'Яндекс Музыка'}: не удалось открыть публичный плейлист${detail}.`);
  }
  return spotify ? readSpotify(body, target.id) : readYandex(body);
}

// The bridge takes a URL and returns response text. The search adapter returns
// SoundCloud's raw collection (limit=40). Progress counts the rows examined.
async function run(link, {get, searchRaw, getVKPlaylist}, progress) {
  let target;
  for (const part of entriesFromLink(link)) {
    const vk = w.GnevifyAuthorizedImport?.parseLink(part);
    if (vk?.provider === 'vk' && vk.kind === 'playlist') {
      if (typeof getVKPlaylist !== 'function') throw new Error('Импорт ВКонтакте по ссылке недоступен в этой сборке.');
      const resolveVK = async ({ownerId, id, accessKey}) => {
        const suffix = accessKey ? `_${accessKey}` : '';
        const result = await getVKPlaylist(`https://vk.ru/music/playlist/${ownerId}_${id}${suffix}`);
        if (!Array.isArray(result?.tracks) || !result.tracks.length)
          throw Object.assign(new Error('ВКонтакте не показал треки этого плейлиста.'), {code:'VK_NO_VISIBLE_TRACKS'});
        return result;
      };
      return w.GnevifyAuthorizedImport.run({source:'vk', link:part}, {searchRaw,resolveVK}, progress);
    }
    target = parseLink(part);
    if (target) break;
  }
  if (!target) throw new Error(INVALID);
  const engine = w.GnevifyEngine;
  const list = await readPlaylist(target, get);
  const total = list.entries.length;
  let done = 0;
  const report = () => progress?.({done, total});
  report();

  const matches = new Array(total);
  const groups = new Map();
  for (const [index, source] of list.entries.entries()) {
    if (!source) {
      ++done;
      report();
      continue;
    }
    const key = JSON.stringify(source);
    if (!groups.has(key)) groups.set(key, {source, positions: []});
    groups.get(key).positions.push(index);
  }
  const jobs = [...groups.values()];
  let next = 0, stopped = false;
  async function search(query) {
    return stopped ? [] : searchRaw(query);
  }
  async function worker() {
    try {
      while (!stopped && next < jobs.length) {
        const {source, positions} = jobs[next++];
        const track = await findTrack(source, search, engine);
        if (stopped) break;
        for (const position of positions) {
          if (track) matches[position] = {...track};
          ++done;
          report();
        }
      }
    } catch (error) {
      stopped = true;
      throw error;
    }
  }
  await Promise.all(Array.from({length: Math.min(3, jobs.length)}, worker));
  const tracks = matches.filter(Boolean);
  return {title: list.title, tracks, skipped: list.total - tracks.length};
}

w.GnevifyImport = {run};
})(window);
