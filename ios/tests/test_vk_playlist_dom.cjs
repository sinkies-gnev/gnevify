const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {test} = require('node:test');
const vm = require('node:vm');

const path = '/music/playlist/-42_7';
const playlistID = 'https://vk.ru/music/playlist-42_7';

function fixture({total = 100, playlist = playlistID, rowCount = 5, showAll = true,
                  visible = true, locationPath = path, readyState = 'complete', plainTitle = false, version = ''} = {}) {
  let clicks = 0;
  const expand = {
    getAttribute: name => name === 'label' ? 'Show all' : null,
    textContent: '',
    getClientRects: () => visible ? [1] : [],
    click: () => { clicks++; rowCount = Math.min(25, total); showAll = false; }
  };
  const row = index => ({
    querySelector(selector) {
      switch (selector) {
        case '[data-testid="MusicTrackRow_Title"]':
          return {textContent: ` Track ${index} ${version}`,
            firstChild: {nodeType: 3, nodeValue: ` Track ${index} `},
            getAttribute: () => plainTitle ? null : `/audio-99_${index}_publickey`};
        case '[data-testid="MusicTrackRow_Duration"]':
          return index > 1 ? {textContent: '3:15'} : null;
        default: throw new Error(`Unexpected track selector: ${selector}`);
      }
    },
    querySelectorAll(selector) {
      assert.equal(selector, '[data-testid="MusicTrackRow_Authors"]');
      return [{textContent: 'First artist'}, {textContent: 'Second artist'}];
    }
  });
  const items = {
    querySelector: () => showAll ? expand : null,
    querySelectorAll: () => Array.from({length: rowCount}, (_, index) => row(index + 1))
  };
  const structured = {
    '@type': 'MusicPlaylist', '@id': playlist, name: 'Public playlist', numTracks: total,
    track: {itemListElement: [{item: {'@id': 'https://vk.ru/audio-99_1', name: 'Track 1',
      byArtist: [{name: 'First artist'}, {name: 'Second artist'}], duration: 'PT3M14S'}}]}
  };
  const document = {
    readyState,
    querySelector: () => items,
    querySelectorAll: () => [{textContent: JSON.stringify(structured)}]
  };
  const read = (mayExpand = true) => JSON.parse(vm.runInNewContext(
    `(function (path, owner, playlist, mayExpand) {${readFileSync(join(__dirname, '../GNEVIFY/VKPublicPlaylistDOM.js'), 'utf8')}\n})(path, '-42', '7', mayExpand)`,
    {document, location: {origin: 'https://vk.ru', pathname: locationPath}, path, mayExpand,
      getComputedStyle: () => ({visibility: 'visible', display: 'block'})}
  ));
  return {read, clicks: () => clicks};
}

test('expands visible VK rows once and preserves the declared total and track order', () => {
  const page = fixture();
  const pending = page.read(false);
  assert.equal(pending.canExpand, true);
  assert.equal(pending.clicked, false);
  assert.equal(page.clicks(), 0);
  assert.equal(page.read().clicked, true);
  const expanded = page.read(false);
  assert.equal(page.clicks(), 1);
  assert.deepEqual(expanded.playlist, {owner_id: '-42', id: '7', title: 'Public playlist', total: 100,
    tracks: Array.from({length: 25}, (_, index) => ({title: `Track ${index + 1}`,
      artists: ['First artist', 'Second artist'], duration: index === 0 ? 194 : 195}))});
});

test('rejects a mismatched playlist identity or missing total', () => {
  assert.equal(fixture({playlist: 'https://vk.ru/music/playlist-42_8'}).read(), null);
  assert.equal(fixture({total: null}).read(), null);
  assert.equal(fixture({locationPath: '/music/playlist/-42_8'}).read(), null);
});

test('does not click before page load or when the public control is hidden', () => {
  const hidden = fixture({visible: false});
  assert.equal(hidden.read().clicked, false);
  assert.equal(hidden.clicks(), 0);
  const loading = fixture({readyState: 'interactive'});
  assert.equal(loading.read().clicked, false);
  assert.equal(loading.clicks(), 0);
});

test('uses matching public structured duration when a visible title has no track link', () => {
  assert.equal(fixture({plainTitle: true}).read(false).playlist.tracks[0].duration, 194);
});

test('matches the base title when VK shows a separate version subtitle', () => {
  const [track] = fixture({plainTitle: true, version: 'Single Version'}).read(false).playlist.tracks;
  assert.equal(track.title, 'Track 1 Single Version');
  assert.equal(track.duration, 194);
});
