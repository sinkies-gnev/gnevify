const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const vm = require('node:vm');
const {test} = require('node:test');
const assert = require('node:assert/strict');

test('shell forwards the same catalog request contract as iOS', () => {
  let sent;
  const window = {webkit: {messageHandlers: {gnevifyRequest: {postMessage: message => { sent = message; }}}}};
  vm.runInNewContext(readFileSync(join(__dirname, '..', 'ShellBridge.js'), 'utf8'), {window});
  window.GnevifyNative.request('42', 'https://api-v2.soundcloud.com/search/tracks');
  assert.equal(sent.id, '42');
  assert.equal(sent.url, 'https://api-v2.soundcloud.com/search/tracks');
  assert.equal(Object.isFrozen(window.GnevifyNative), true);
  assert.equal(window.GnevifyWidget, undefined);
});
