const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { test } = require('node:test');
const { runInNewContext } = require('node:vm');

const window = {};
window.GnevifyEngine = require('../web/engine.js');
runInNewContext(readFileSync(join(__dirname, '../web/authorized-import.js'), 'utf8'), {window, URL, AbortSignal});
const api = window.GnevifyAuthorizedImport;
const plain = value => JSON.parse(JSON.stringify(value));

const vkUrl = 'https://vk.com/music/playlist/-2000002200_2200';
const sample = {title: 'Road', artist: 'Example Band', duration: 183, url: 'https://vk.invalid/source.mp3'};
function hit(id, title, artist = 'Example Band', duration = 183000) {
  return {id, title, policy: 'ALLOW', streamable: true, duration, user: {username: artist},
    publisher_metadata: {artist}, media: {transcodings: [{format: {protocol: 'hls', mime_type: 'audio/mp4'},
      url: `https://api-v2.soundcloud.com/media/${id}`}]}};
}

test('imports VK metadata into engine tracks in source order without persisting VK media', async () => {
  const progress = [], queries = [];
  const data = {title: 'For later', tracks: [sample, null, {...sample, title: 'Missing'}, sample]};
  const searchRaw = async q => {
    queries.push(q);
    return q.includes('Missing') ? [] : [hit(6, 'Road (Live)'), hit(7, 'Road')];
  };
  const result = await api.run({source: 'vk', link: vkUrl, exportText: JSON.stringify(data)}, {searchRaw}, p => progress.push(plain(p)));
  assert.equal(result.title, 'For later');
  assert.deepEqual(plain(result.tracks.map(track => track.id)), [7, 7]);
  assert.deepEqual(plain(result.unmatched), [{index: 1, reason: 'invalid-metadata'},
    {index: 2, reason: 'no-catalog-match', title: 'Missing', artists: ['Example Band']}]);
  assert.equal(result.skipped, 2);
  assert.equal(result.total, 4);
  assert.equal(queries.filter(q => q.includes('Road')).length, 1);
  assert.deepEqual(progress[0], {done: 0, total: 4});
  assert.deepEqual(progress.at(-1), {done: 4, total: 4});
  assert.doesNotMatch(JSON.stringify(result), /vk\.invalid/);
});


test('parses VK share links without accepting lookalike or ambiguous hosts and paths', () => {
  assert.deepEqual(plain(api.parseLink(vkUrl)), {provider: 'vk', kind: 'playlist', ownerId: '-2000002200', id: '2200'});
  assert.deepEqual(plain(api.parseLink('vk.ru/audio18608183_456239158_ba15902daeb0eea846?from=feed')),
    {provider: 'vk', kind: 'track', ownerId: '18608183', id: '456239158', accessKey: 'ba15902daeb0eea846'});
  assert.deepEqual(plain(api.parseLink('https://m.vk.com/audio?act=audio_playlist-2000002200_2200')),
    {provider: 'vk', kind: 'playlist', ownerId: '-2000002200', id: '2200'});
  assert.deepEqual(plain(api.parseLink('https://vk.com/music?z=audio_playlist534973323_49%2Fa51157dd17fd4f887e')),
    {provider: 'vk', kind: 'playlist', ownerId: '534973323', id: '49', accessKey: 'a51157dd17fd4f887e'});
  for (const link of ['http://vk.com/audio1_2', 'https://vk.com@evil.example/audio1_2',
    'https://vk.com:444/audio1_2', 'https://vk.com.evil.example/audio1_2', 'https://vk.com/foo/../audio1_2',
    'https://vk.com/audio01_2', 'https://vk.com/audio?z=audio_playlist1_2&z=audio_playlist3_4',
    'https://vk.com/audio?z=audio_playlist1_2&act=audio_playlist3_4', 'https://vk.com/audio1_%32']) {
    assert.equal(api.parseLink(link), null, link);
  }
});

test('uses only the explicitly authorized adapter for a VK link', async () => {
  const searchRaw = async () => [hit(7, 'Road')];
  await assert.rejects(api.run({source: 'vk', link: vkUrl}, {searchRaw}), {code: 'VK_EXPORT_REQUIRED'});
  const resolveVK = async target => {
    assert.deepEqual(plain(target), {provider: 'vk', kind: 'track', ownerId: '-12', id: '34'});
    return {...sample, owner_id: -12, id: 34};
  };
  const result = await api.run({source: 'vk', link: 'https://vk.com/audio-12_34'}, {resolveVK, searchRaw});
  assert.deepEqual(plain(result.tracks.map(track => track.id)), [7]);
});

test('an authorized VK adapter cannot substitute a different single track', async () => {
  await assert.rejects(api.run({source: 'vk', link: 'https://vk.com/audio-12_34'}, {
    resolveVK: async () => ({...sample, owner_id: -12, id: 35}), searchRaw: assert.fail,
  }), {code: 'INVALID_VK_RESPONSE'});
});

test('accepts one locally exported VK track and masks access failures', async () => {
  const result = await api.run({source: 'vk', exportText: JSON.stringify(sample)}, {searchRaw: async () => [hit(7, 'Road')]});
  assert.equal(result.title, 'Road');
  assert.equal(result.tracks.length, 1);
  await assert.rejects(api.run({source: 'vk', link: vkUrl}, {
    resolveVK: async () => { throw Object.assign(new Error('secret access key'), {status: 403}); }, searchRaw: assert.fail,
  }), error => error.code === 'VK_ACCESS_DENIED' && !error.message.includes('secret'));
});


const playlistId = '3cEYpjA9oz9GiPac4AsH4n';
const spotifyId = '2up3OPMp9Tb4dAKM2erWXQ';
const playlistUrl = `https://open.spotify.com/playlist/${playlistId}`;
const itemsPath = `/v1/playlists/${playlistId}/items`;
const spTrack = {type: 'track', id: spotifyId, name: 'Road', artists: [{name:'Example Band'}], duration_ms: 183000,
  preview_url: 'https://spotify.invalid/preview', external_urls: {spotify: 'https://imposter.invalid/'}};
const reply = (data, status = 200, headers = {}) => ({ok: status === 200, status,
  headers: {get: k => headers[k] ?? null}, json: async () => data});

test('reads Spotify playlist metadata with bearer OAuth and preserves order across pages', async () => {
  const requests = [];
  const spotifyFetch = async (url, init) => {
    const request = new URL(url);
    assert.equal(request.origin, 'https://api.spotify.com');
    assert.equal(init.headers.Authorization, 'Bearer fixture-token');
    assert.equal(init.redirect, 'error');
    assert.equal(init.credentials, 'omit');
    assert.doesNotMatch(url, /fixture-token/);
    requests.push(request.pathname + request.search);
    if (request.pathname.endsWith(playlistId)) return reply({id: playlistId, name:'My mix'});
    const offset = Number(request.searchParams.get('offset'));
    if (!offset) return reply({offset, total: 4, limit: 2, items: [{item: spTrack}, {item: {type:'episode'}}],
      next: `https://api.spotify.com${itemsPath}?offset=2&limit=2`});
    return reply({offset, total: 4, items: [{track:{...spTrack, name:'Bridge'}}, {item:spTrack}], next:null});
  };
  const result = await api.run({source:'spotify', link:playlistUrl}, {getSpotifyToken:async () => 'fixture-token', spotifyFetch,
    searchRaw: async q => q.endsWith('Bridge') ? [hit(8,'Bridge')] : [hit(7,'Road')]});
  assert.deepEqual(plain(result.tracks.map(t => t.id)), [7, 8, 7]);
  assert.equal(result.title, 'My mix');
  assert.equal(result.skipped, 1);
  assert.deepEqual(plain(result.unmatched), [{index:1, reason:'invalid-metadata'}]);
  assert.equal(result.sourceUrl, playlistUrl);
  assert.deepEqual(requests, [`/v1/playlists/${playlistId}?fields=id%2Cname`, `${itemsPath}?limit=50&offset=0`, `${itemsPath}?limit=50&offset=2`]);
  assert.doesNotMatch(JSON.stringify(result), /spotify\.invalid|imposter\.invalid|fixture-token/);
});

test('never follows an untrusted Spotify continuation or repeats a page', async () => {
  for (const next of [`https://evil.example${itemsPath}?offset=50`,
    `https://api.spotify.com${itemsPath}?offset=0`, `https://api.spotify.com${itemsPath}?offset=1&offset=2`]) {
    let calls = 0;
    const spotifyFetch = async () => ++calls === 1 ? reply({id:playlistId, name:'My mix'}) :
      reply({offset:0, total: 42, items:[{item:spTrack}], next});
    await assert.rejects(api.run({source:'spotify', link:playlistUrl}, {getSpotifyToken:async () => 't',
      spotifyFetch, searchRaw:assert.fail}), {code:'INVALID_SPOTIFY_RESPONSE'});
    assert.equal(calls, 2);
  }
});

test('Spotify requires OAuth and surfaces 403/429 without a scrape fallback', async () => {
  await assert.rejects(api.run({source:'spotify', link:playlistUrl}, {spotifyFetch:assert.fail, searchRaw:assert.fail}),
    {code:'SPOTIFY_AUTH_REQUIRED'});
  for (const [status, code] of [[401,'SPOTIFY_AUTH_REQUIRED'], [403,'SPOTIFY_ACCESS_DENIED'], [429,'SPOTIFY_RATE_LIMIT']]) {
    let calls = 0;
    await assert.rejects(api.run({source:'spotify', link:playlistUrl}, {getSpotifyToken:async () => 't',
      spotifyFetch: async () => ++calls === 1 ? reply({id:playlistId}) : reply({}, status, {'retry-after':'15'}), searchRaw:assert.fail}),
    {code, status, ...(status === 429 ? {retryAfter:15} : {})});
    assert.equal(calls, 2);
  }
});

test('describes only official Spotify playback surfaces and rejects track metadata transfer', async () => {
  const link = `https://open.spotify.com/intl-pt-BR/track/${spotifyId}?si=tracking`;
  assert.deepEqual(plain(api.parseLink(link)), {provider:'spotify', kind:'track', id:spotifyId});
  assert.deepEqual(plain(api.spotifyPlayback(link)), {openUrl:`https://open.spotify.com/track/${spotifyId}`,
    uri:`spotify:track:${spotifyId}`, embedUrl:`https://open.spotify.com/embed/track/${spotifyId}`});
  assert.equal(api.spotifyPlayback(`https://spotify.example/track/${spotifyId}`), null);
  assert.equal(api.spotifyPlayback(`https://open.spotify.com/foo/../track/${spotifyId}`), null);
  await assert.rejects(api.run({source:'spotify', link}, {getSpotifyToken:assert.fail, searchRaw:assert.fail}),
    {code:'SPOTIFY_PLAYLIST_REQUIRED'});
});


test('declines ambiguous catalog matches, wrong credits, versions, previews and invalid transcodes', async () => {
  const searchRaw = async () => [hit(1,'Road','Other Band'), hit(2,'Road (Remix)'),
    {...hit(3, 'Road'), policy:'SNIP'}, {...hit(4,'Road'), media:{transcodings:[null]}},
    hit(5,'Road','Example Band',183300), hit(6,'Road','Example Band',183700)];
  const result = await api.run({source:'vk', exportText:JSON.stringify(sample)}, {searchRaw});
  assert.equal(result.tracks.length, 0);
  assert.equal(result.unmatched[0].reason, 'no-catalog-match');
});

test('tracks completing out of order retain playlist order and expose omitted rows separately', async () => {
  const source = Array.from({length:501}, (_, i) => ({...sample,title:`Road ${i}`}));
  let releaseFirst, markFirstStarted;
  const first = new Promise(resolve => { releaseFirst = resolve; });
  const firstStarted = new Promise(resolve => { markFirstStarted = resolve; });
  let secondStarted = false;
  let examined = 0;
  let active = 0, peak = 0;
  const searchRaw = async q => {
    const index = Number(q.split(' ').at(-1));
    ++active;
    peak = Math.max(peak, active);
    if (index === 0) {
      markFirstStarted();
      await first;
    }
    if (index === 1) secondStarted = true;
    await Promise.resolve();
    --active;
    return [hit(index + 1, `Road ${index}`)];
  };
  const resultPromise = api.run({source:'vk',exportText:JSON.stringify(source)}, {searchRaw}, p => examined = p.done);
  await firstStarted;
  const startedBeforeRelease = secondStarted;
  releaseFirst();
  const result = await resultPromise;
  assert.equal(startedBeforeRelease, true, 'catalog lookups are concurrent');
  assert.ok(peak <= 3);
  assert.equal(examined, 500);
  assert.equal(result.total, 501);
  assert.equal(result.skipped, 1);
  assert.equal(result.omitted, 1);
  assert.deepEqual(plain(result.tracks.map(t => t.id)), Array.from({length:500}, (_, i) => i + 1));
});


test('Spotify stops after the first 500 entries and counts rows beyond the limit', async () => {
  const offsets = [];
  const spotifyFetch = async url => {
    const u = new URL(url);
    if (u.pathname.endsWith(playlistId)) return reply({id:playlistId});
    const offset = Number(u.searchParams.get('offset'));
    offsets.push(offset);
    return reply({offset, total:532, items:Array(50).fill({item:spTrack}),
      next:`https://api.spotify.com${itemsPath}?offset=${offset + 50}`});
  };
  let searches = 0;
  const result = await api.run({source:'spotify', link:playlistUrl}, {getSpotifyToken:async () => 't', spotifyFetch,
    searchRaw:async () => { ++searches; return [hit(7,'Road')]; }});
  assert.equal(searches, 1);
  assert.deepEqual(offsets, Array.from({length:10}, (_, i) => i * 50));
  assert.equal(result.tracks.length, 500);
  assert.equal(result.total, 532);
  assert.equal(result.skipped, 32);
  assert.equal(result.omitted, 32);
});


test('VK playlist adapter reports missing source rows and preserves the submitted identifiers', async () => {
  const link = 'https://vk.ru/music/playlist/-2000002200_2200_becc04fc11973e4b92';
  const result = await api.run({source:'vk', link}, {
    resolveVK: async target => {
      assert.deepEqual(plain(target), {provider:'vk', kind:'playlist', ownerId:'-2000002200', id:'2200', accessKey:'becc04fc11973e4b92'});
      return {owner_id:target.ownerId, id:target.id, title:'VK playlist', tracks:[sample, null], total:4};
    }, searchRaw:async () => [hit(7,'Road')],
  });
  assert.equal(result.title, 'VK playlist');
  assert.equal(result.total, 4);
  assert.equal(result.skipped, 3);
  assert.equal(result.omitted, 2);
  assert.deepEqual(plain(result.unmatched), [{index:1, reason:'invalid-metadata'}]);
  assert.doesNotMatch(JSON.stringify(result), /becc04fc11973e4b92/);
});
