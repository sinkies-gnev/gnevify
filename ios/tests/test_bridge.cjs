const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');

const source = fs.readFileSync(path.join(__dirname, '../GNEVIFY/ShellBridge.js'), 'utf8');
const requests = [];
const window = { webkit: { messageHandlers: { gnevifyRequest: { postMessage: (body) => requests.push(body) } } } };
vm.runInNewContext(source, { window });
window.GnevifyNative.request(7, 'https://api.soundcloud.com/tracks');
window.GnevifyNative.request('search-1', 'https://api-v2.soundcloud.com/search');
assert.deepEqual(JSON.parse(JSON.stringify(requests)), [
  { id: 7, url: 'https://api.soundcloud.com/tracks' },
  { id: 'search-1', url: 'https://api-v2.soundcloud.com/search' },
]);
console.log('Bridge forwards numeric and string IDs unchanged.');

// Use the shared provider when present; the two sample replies are test fixtures.
const provider = path.join(__dirname, '../web/provider-api.js');
if (fs.existsSync(provider)) {
  const replies = [];
  window.GnevifyEngine = { parse: (track) => track };
  window.GnevifyPublicClient = 'fixture';
  vm.runInNewContext(fs.readFileSync(provider, 'utf8'), { window, URL, setTimeout, clearTimeout });
  (async () => {
    const pending = window.GnevifyProvider.search('example');
    const request = requests.at(-1);
    assert.equal(typeof request.id, 'string');
    const url = new URL(request.url);
    assert.equal(url.origin, 'https://api-v2.soundcloud.com');
    assert.equal(url.pathname, '/search/tracks');
    assert.equal(url.searchParams.get('q'), 'example');
    window.GnevifyReply(request.id, 200, JSON.stringify({ collection: [{ id: 17 }] }));
    replies.push(...await pending);
    assert.equal(replies[0].id, 17);
    const failed = window.GnevifyProvider.search('example');
    window.GnevifyReply(requests.at(-1).id, 429, 'test rate limit');
    await assert.rejects(failed, { status: 429 });
    console.log('Shared provider handles native bridge success and HTTP errors.');
  })().catch((error) => { console.error(error); process.exitCode = 1; });
}
