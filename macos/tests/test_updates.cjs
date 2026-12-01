const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const vm = require('node:vm');
const {test} = require('node:test');
const assert = require('node:assert/strict');

function setup() {
  const body = {children: [], append(node) { this.children.push(node); }};
  const document = {body, createElement(tag) {
    return {tag, style: {}, children: [], setAttribute() {}, append(...items) { this.children.push(...items); },
      addEventListener(_, fn) { this.click = fn; }, remove() { body.children = body.children.filter(x => x !== this); }};
  }};
  const window = {};
  vm.runInNewContext(readFileSync(join(__dirname, '..', 'UpdateNotice.js'), 'utf8'), {document, window});
  return {updates: window.GnevifyUpdates, body};
}
const asset = 'https://github.com/sinkies-gnev/gnevify/releases/download/updates-v1/GNEVIFY-macOS.dmg';
const feed = (version, url = asset, notes = '<img src=x onerror=alert(1)>') => JSON.stringify({schema: 1, macos: {version, url, notes}});

test('fallback offers the newer project DMG in a dark notice; notes remain plain text', () => {
  const {updates, body} = setup();
  assert.equal(updates.fromFeed(feed('1.10.0'), '1.9.0', false), 'available');
  const [card] = body.children;
  assert.equal(card.style.background, '#171717');
  assert.equal(card.children[0].textContent, 'Доступно обновление GNEVIFY 1.10.0');
  assert.match(card.children[1].textContent, /<img/);
  assert.equal(card.children[2].children[0].href, asset);
  card.children[2].children[1].click();
  assert.equal(body.children.length, 0);
});

test('scheduled fallback is quiet for equal, old, malformed and off-project releases', () => {
  const {updates, body} = setup();
  for (const payload of [feed('1.1.0'), feed('1.0.99'), feed('1.2.0-beta'), feed('1.2.0\n'), '{',
    feed('1.2.0', asset.replace('sinkies-gnev', 'other')), feed('1.2.0', asset + '?x=1'),
    feed('1.2.0', asset.replace('updates-v1', '..')), feed('1.2.0', asset.replace('.dmg', '.zip'))]) {
    assert.notEqual(updates.fromFeed(payload, '1.1.0', false), 'available');
    assert.equal(body.children.length, 0);
  }
});

test('foreground checks return a distinct already-current or unavailable status', () => {
  const {updates, body} = setup();
  assert.equal(updates.fromFeed(feed('1.1.0'), '1.1.0', true), 'current');
  assert.match(body.children[0].children[0].textContent, /новейшая/);
  assert.equal(updates.fromFeed('', '1.1.0', true), 'unavailable');
  assert.equal(body.children.length, 1);
  assert.match(body.children[0].children[0].textContent, /Не удалось/);
});

test('Sparkle notice opens only the native updater and clears on demand', () => {
  const {updates, body} = setup();
  let clicked = false;
  updates.sparkle('1.2.0', () => { clicked = true; });
  const button = body.children[0].children[2].children[0];
  assert.equal(button.tag, 'button');
  assert.equal(button.href, undefined);
  button.click();
  assert.equal(clicked, true);
  updates.clear();
  assert.equal(body.children.length, 0);
});
