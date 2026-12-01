(function (w) {
'use strict';

const SPOTIFY_ORIGIN = 'https://api.spotify.com';
const SPOTIFY_ID = /^[a-zA-Z0-9]{22}$/;
const VK_HOSTS = new Set(['vk.com', 'vk.ru', 'm.vk.com', 'm.vk.ru', 'www.vk.com', 'www.vk.ru']);
const VK_PAIR = /^(-?[1-9]\d{0,14})_([1-9]\d{0,14})(?:[_/]([a-zA-Z0-9]{1,128}))?$/;
const MAX_ROWS = 500;
const CATALOG_WORKERS = 3;
const MAX_EXPORT_CHARS = 1024 * 1024;
const MAX_DURATION = 24 * 60 * 60 * 1000;
const text = value => typeof value === 'string' ? value.trim() : '';

function problem(code, message) {
  return Object.assign(new Error(message), {code});
}

function entry(title, artists, duration) {
  title = text(title);
  if (!title || title.length > 512 || !Array.isArray(artists) || !artists.length || artists.length > 32 ||
      !Number.isSafeInteger(duration) || duration < 5000 || duration > MAX_DURATION) return null;
  artists = artists.map(text);
  return artists.every(name => name && name.length <= 256) ? {title, artists, duration} : null;
}

function parseLink(input) {
  const link = text(input);
  if (!link || link.length > 2048) return null;
  const uri = /^spotify:(track|playlist):([a-zA-Z0-9]{22})$/.exec(link);
  if (uri) return {provider: 'spotify', kind: uri[1], id: uri[2]};
  // Check raw path before URL normalizes dot segments or escaped characters.
  const match = /^(?:https:\/\/)?([a-z][a-z0-9.-]*)\/(?!\/)([^?#\s\\]*)(\?[^#\s\\]*)?(?:#[^\s\\]*)?$/i.exec(link);
  if (!match) return null;
  const host = match[1].toLowerCase();
  const path = match[2].replace(/\/$/, '');
  if (host === 'open.spotify.com') {
    const spotify = /^(?:(?:embed|intl-[a-zA-Z]{2,8}(?:-[a-zA-Z0-9]{2,8})*)\/)?(track|playlist)\/([a-zA-Z0-9]{22})$/.exec(path);
    return spotify ? {provider: 'spotify', kind: spotify[1], id: spotify[2]} : null;
  }
  if (!VK_HOSTS.has(host)) return null;
  const direct = /^(?:music\/(playlist)\/?|music\/(album)\/|audio)([^/]+)$/.exec(path);
  let kind, value;
  if (direct) {
    kind = direct[1] || direct[2] ? 'playlist' : 'track';
    value = direct[3];
  } else if (/^(?:audio|music|audios-?[1-9]\d{0,14})$/.test(path)) {
    const url = new URL(`https://${host}/${path}${match[3] || ''}`);
    const params = [...url.searchParams.getAll('z'), ...url.searchParams.getAll('act')];
    if (params.length !== 1) return null;
    if (params[0].startsWith('audio_playlist')) {
      kind = 'playlist';
      value = params[0].slice('audio_playlist'.length);
    } else if (params[0].startsWith('audio')) {
      kind = 'track';
      value = params[0].slice('audio'.length);
    }
  }
  const pair = VK_PAIR.exec(value || '');
  return pair ? {provider: 'vk', kind, ownerId: pair[1], id: pair[2], ...(pair[3] ? {accessKey: pair[3]} : {})} : null;
}

function vkEntry(row) {
  const names = row?.artists ?? (typeof row?.artist === 'string' ? [row.artist] : null);
  return entry(row?.title, names, row?.durationMs ?? (typeof row?.duration === 'number' ? row.duration * 1000 : null));
}

function vkExport(body) {
  if (typeof body !== 'string' || body.length > MAX_EXPORT_CHARS)
    throw problem('INVALID_EXPORT', 'Метаданные ВКонтакте должны быть в JSON длиной до 1 048 576 символов.');
  let data;
  try { data = JSON.parse(body.replace(/^\uFEFF/, '')); }
  catch { throw problem('INVALID_EXPORT', 'Не удалось прочитать JSON с метаданными ВКонтакте.'); }
  if (Array.isArray(data?.tracks)) return vkList(data);
  if (Array.isArray(data)) return vkList({tracks: data});
  const track = vkEntry(data);
  if (track) return {title: track.title, total: 1, rows: [track]};
  throw problem('INVALID_EXPORT', 'В JSON нужен один трек или массив tracks.');
}

function vkList(data, total = data.tracks.length) {
  return {title: text(data.title).slice(0, 256) || 'Плейлист ВКонтакте',
    total, rows: data.tracks.slice(0, MAX_ROWS).map(vkEntry)};
}

async function vkRead(input, resolveVK) {
  if (input.exportText !== undefined) return vkExport(input.exportText);
  const target = parseLink(input.link);
  if (!target || target.provider !== 'vk') throw problem('INVALID_LINK', 'Нужна ссылка на плейлист или трек ВКонтакте.');
  if (typeof resolveVK !== 'function')
    throw problem('VK_EXPORT_REQUIRED', 'Для этой ссылки нужен разрешённый доступ ВКонтакте или файл JSON с метаданными.');
  let data;
  try { data = await resolveVK(target); }
  catch (error) {
    if (error?.code === 'VK_NO_VISIBLE_TRACKS')
      throw problem('VK_NO_VISIBLE_TRACKS', 'ВКонтакте не показал треки этого плейлиста. Проверь доступ по ссылке.');
    if ([401, 403, 404].includes(error?.status) || [5, 7, 15].includes(error?.vkCode))
      throw problem('VK_ACCESS_DENIED', 'ВКонтакте не предоставил доступ к этому треку или плейлисту.');
    throw problem('VK_UNAVAILABLE', 'Не удалось получить метаданные ВКонтакте.');
  }
  if (String(data?.owner_id) !== target.ownerId || String(data?.id) !== target.id)
    throw problem('INVALID_VK_RESPONSE', 'ВКонтакте вернул метаданные другого трека или плейлиста.');
  if (target.kind === 'track') return {title: text(data.title).slice(0, 256) || 'Трек ВКонтакте', total: 1, rows: [vkEntry(data)]};
  const total = data.total ?? data.tracks?.length;
  if (!Array.isArray(data.tracks) || !Number.isSafeInteger(total) || total < data.tracks.length)
    throw problem('INVALID_VK_RESPONSE', 'ВКонтакте не вернул список треков плейлиста.');
  return vkList(data, total);
}

function spotifyPlayback(link) {
  const target = parseLink(link);
  if (target?.provider !== 'spotify') return null;
  const path = `${target.kind}/${target.id}`;
  return {openUrl: `https://open.spotify.com/${path}`, uri: `spotify:${target.kind}:${target.id}`,
    embedUrl: `https://open.spotify.com/embed/${path}`};
}

const spotifyAuthError = () => problem('SPOTIFY_AUTH_REQUIRED', 'Войдите в Spotify и разрешите чтение своих плейлистов.');
const spotifyResponseError = () => problem('INVALID_SPOTIFY_RESPONSE', 'Spotify вернул неполный или некорректный список треков.');

async function spotifyGet(path, token, fetcher) {
  let response;
  try {
    const signal = typeof AbortSignal !== 'undefined' ? AbortSignal.timeout?.(15000) : undefined;
    response = await fetcher(`${SPOTIFY_ORIGIN}${path}`, {method: 'GET', redirect: 'error', credentials: 'omit', cache: 'no-store',
      headers: {Authorization: `Bearer ${token}`, Accept: 'application/json'}, signal});
  } catch { throw problem('SPOTIFY_UNAVAILABLE', 'Не удалось подключиться к Spotify.'); }
  if (!response?.ok) {
    const status = Number(response?.status) || 0;
    let error;
    if (status === 401) error = spotifyAuthError();
    else if (status === 403 || status === 404)
      error = problem('SPOTIFY_ACCESS_DENIED', 'Spotify не предоставил доступ. Выберите плейлист, которым владеете или который редактируете.');
    else if (status === 429) {
      error = problem('SPOTIFY_RATE_LIMIT', 'Spotify ограничил частоту запросов. Повторите импорт позже.');
      const retry = response.headers?.get?.('retry-after');
      if (/^\d{1,8}$/.test(retry || '')) error.retryAfter = Number(retry);
    } else error = problem('SPOTIFY_UNAVAILABLE', 'Не удалось получить метаданные Spotify.');
    error.status = status;
    throw error;
  }
  try { return await response.json(); }
  catch { throw spotifyResponseError(); }
}

function spotifyEntry(row) {
  const track = row?.item === undefined ? row?.track : row.item;
  if (track?.type !== 'track' || row.is_local || track.is_local || !SPOTIFY_ID.test(text(track.id))) return null;
  return entry(track.name, Array.isArray(track.artists) ? track.artists.map(artist => artist?.name) : null, track.duration_ms);
}

function checkNext(next, path, offset) {
  let url;
  try { url = new URL(next); }
  catch { throw spotifyResponseError(); }
  const offsets = url.searchParams.getAll('offset');
  if (url.origin !== SPOTIFY_ORIGIN || url.pathname !== path || url.username || url.password || url.hash ||
      offsets.length !== 1 || offsets[0] !== String(offset)) throw spotifyResponseError();
}

async function spotifyRead(input, getSpotifyToken, fetcher) {
  const target = parseLink(input.link);
  if (target?.provider !== 'spotify' || target.kind !== 'playlist')
    throw problem('SPOTIFY_PLAYLIST_REQUIRED', 'Для переноса нужна ссылка на ваш плейлист Spotify.');
  let token;
  try { token = await getSpotifyToken?.(); }
  catch { throw spotifyAuthError(); }
  if (typeof token !== 'string' || !/^[a-zA-Z0-9._~+/-]{1,4096}=*$/.test(token) || token.length > 4096) throw spotifyAuthError();
  if (typeof fetcher !== 'function') throw problem('SPOTIFY_UNAVAILABLE', 'В этой сборке не настроен официальный API Spotify.');
  const base = `/v1/playlists/${target.id}`;
  const list = await spotifyGet(`${base}?fields=id%2Cname`, token, fetcher);
  if (list?.id !== target.id) throw spotifyResponseError();
  const rows = [], path = `${base}/items`;
  let total, offset = 0;
  while (offset < MAX_ROWS) {
    const limit = Math.min(50, MAX_ROWS - offset);
    const page = await spotifyGet(`${path}?limit=${limit}&offset=${offset}`, token, fetcher);
    if (!Array.isArray(page?.items) || page.items.length > limit || page.offset !== offset ||
        !Number.isSafeInteger(page.total) || page.total < offset + page.items.length ||
        (total !== undefined && total !== page.total)) throw spotifyResponseError();
    total = page.total;
    rows.push(...page.items.map(spotifyEntry));
    offset += page.items.length;
    if (page.next === null) {
      if (offset !== total) throw spotifyResponseError();
      break;
    }
    if (!page.items.length || offset >= total || typeof page.next !== 'string') throw spotifyResponseError();
    checkNext(page.next, path, offset);
  }
  return {title: text(list.name).slice(0, 256) || 'Плейлист Spotify', sourceUrl: spotifyPlayback(input.link).openUrl, rows, total};
}

function matchForms(source, engine) {
  const title = engine.key(source.title);
  const credit = source.artists.map(engine.key).join(' ');
  return {title, credit, combined: `${credit} ${title}`};
}

async function findTrack(source, searchRaw, engine) {
  const expected = matchForms(source, engine);
  if (!expected.title || !expected.credit.trim()) return null;
  const query = `${source.artists.join(' ')} ${source.title}`.slice(0, 1024);
  const results = await searchRaw(query, 40);
  if (!Array.isArray(results)) throw problem('INVALID_CATALOG', 'В ответе каталога нет списка треков.');
  const candidates = new Map();
  for (const raw of results.slice(0, 40)) {
    if (raw?.policy !== 'ALLOW' || raw.streamable !== true || !Number.isSafeInteger(raw.duration) ||
        !Array.isArray(raw.media?.transcodings) || raw.media.transcodings.some(row => !row ||
          typeof row.url !== 'string' || (row.format?.mime_type != null && typeof row.format.mime_type !== 'string'))) continue;
    const difference = Math.abs(raw.duration - source.duration);
    if (difference > 3000) continue;
    const title = engine.key(text(raw.title)), publisher = engine.key(text(raw.publisher_metadata?.artist));
    const uploader = engine.key(text(raw.user?.username));
    const exactTitle = title === expected.title && (publisher || uploader) === expected.credit;
    const prefixedTitle = title === expected.combined && (!publisher || publisher === expected.credit);
    if (!exactTitle && !prefixedTitle) continue;
    const track = engine.parse(raw);
    if (!track) continue;
    const confidence = exactTitle && publisher ? 3 : exactTitle ? 2 : 1;
    const previous = candidates.get(track.id);
    if (!previous || confidence > previous.confidence || (confidence === previous.confidence && difference < previous.difference))
      candidates.set(track.id, {track, difference, confidence});
  }
  const [best, second] = [...candidates.values()].sort((a, b) => b.confidence - a.confidence || a.difference - b.difference);
  if (best && second && best.confidence === second.confidence && second.difference - best.difference <= 750) return null;
  return best?.track || null;
}

async function matchList(list, searchRaw, progress) {
  const engine = w.GnevifyEngine;
  if (typeof searchRaw !== 'function' || !engine) throw problem('CATALOG_UNAVAILABLE', 'В этой сборке не настроен каталог для импорта.');
  const matches = [], misses = [], groups = new Map();
  let done = 0, cursor = 0, failed = false;
  const visit = () => progress?.({done, total: list.rows.length});
  visit();
  for (const [index, source] of list.rows.entries()) {
    if (!source) {
      misses[index] = {index, reason: 'invalid-metadata'};
      ++done;
      visit();
      continue;
    }
    const key = JSON.stringify(source);
    if (!groups.has(key)) groups.set(key, {source, indices: []});
    groups.get(key).indices.push(index);
  }
  const jobs = [...groups.values()];
  async function worker() {
    try {
      while (!failed && cursor < jobs.length) {
        const {source, indices} = jobs[cursor++];
        const track = await findTrack(source, searchRaw, engine);
        if (failed) return;
        for (const index of indices) {
          if (track) matches[index] = {...track};
          else misses[index] = {index, reason: 'no-catalog-match', title: source.title, artists: source.artists.slice()};
          ++done;
          visit();
        }
      }
    } catch (error) {
      failed = true;
      throw error;
    }
  }
  await Promise.all(Array.from({length: Math.min(CATALOG_WORKERS, jobs.length)}, worker));
  const tracks = matches.filter(Boolean);
  return {title: list.title, tracks, unmatched: misses.filter(Boolean), skipped: list.total - tracks.length,
    total: list.total, omitted: list.total - list.rows.length,
    ...(list.sourceUrl ? {sourceUrl: list.sourceUrl} : {})};
}

async function run(input, {searchRaw, resolveVK, getSpotifyToken, spotifyFetch = w.fetch?.bind(w)} = {}, progress) {
  const source = input?.source;
  if (source !== 'vk' && source !== 'spotify') throw problem('INVALID_SOURCE', 'Выберите источник метаданных.');
  const list = source === 'vk' ? await vkRead(input, resolveVK) : await spotifyRead(input, getSpotifyToken, spotifyFetch);
  return matchList(list, searchRaw, progress);
}

w.GnevifyAuthorizedImport = {parseLink, run, spotifyPlayback};
})(window);
