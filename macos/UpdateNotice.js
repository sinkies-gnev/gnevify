(() => {
  'use strict';
  const dmgs = /^https:\/\/github\.com\/sinkies-gnev\/gnevify\/releases\/download\/[A-Za-z0-9][A-Za-z0-9._+-]{0,127}\/GNEVIFY-macOS\.dmg$/;
  const versionPattern = /^(?:0|[1-9][0-9]{0,8})(?:\.(?:0|[1-9][0-9]{0,8})){2}$/;
  let card;
  function clear() { card?.remove(); card = undefined; }
  function notice(title, detail, action) {
    clear();
    card = document.createElement('aside');
    card.id = 'gnevify-macos-update';
    card.setAttribute('aria-label', title);
    Object.assign(card.style, {
      position: 'fixed', right: '16px', top: '16px', zIndex: '2147483647',
      boxSizing: 'border-box', width: 'min(360px, calc(100% - 32px))',
      padding: '16px', color: '#ededed', background: '#171717', colorScheme: 'dark',
      border: '1px solid #474747', borderRadius: '14px', boxShadow: '0 8px 24px #000a',
      font: 'inherit', textAlign: 'left', overflowWrap: 'anywhere'
    });
    const label = document.createElement('strong');
    label.setAttribute('role', 'status');
    label.textContent = title;
    const body = document.createElement('p');
    body.textContent = detail;
    Object.assign(body.style, {margin: '8px 0 12px', color: '#c0c0c0', whiteSpace: 'pre-line',
      maxHeight: 'min(160px, 25vh)', overflowY: 'auto'});
    const buttons = document.createElement('div');
    Object.assign(buttons.style, {display: 'flex', flexWrap: 'wrap', gap: '8px'});
    function control(text, handler) {
      const link = typeof handler === 'string';
      const element = document.createElement(link ? 'a' : 'button');
      element.textContent = text;
      if (link) element.href = handler;
      else { element.type = 'button'; element.addEventListener('click', handler); }
      Object.assign(element.style, {display: 'inline-flex', alignItems: 'center', padding: '0 12px',
        minHeight: '44px', background: '#282828', color: '#ededed', textDecoration: 'none',
        border: '1px solid #555', borderRadius: '8px', font: 'inherit', cursor: 'pointer'});
      buttons.append(element);
    }
    if (action) control(action.label, action.target);
    control(action ? 'Позже' : 'Закрыть', clear);
    card.append(label, body, buttons);
    document.body.append(card);
  }
  function fromFeed(json, installed, interactive) {
    let feed;
    try { feed = JSON.parse(json); } catch { /* handled below */ }
    const update = feed?.schema === 1 && feed.macos;
    if (!update || typeof update.version !== 'string' || !versionPattern.test(update.version) ||
        typeof update.url !== 'string' || /\s/.test(update.url) || !dmgs.test(update.url) || !versionPattern.test(installed)) {
      if (interactive) notice('Не удалось проверить обновления', 'Попробуй позже.');
      return 'unavailable';
    }
    const oldParts = installed.split('.').map(Number);
    const difference = update.version.split('.').map((part, i) => Number(part) - oldParts[i]).find(n => n !== 0) ?? 0;
    if (difference <= 0) {
      if (interactive) notice('Установлена новейшая версия', 'Обновление не требуется.');
      return 'current';
    }
    notice(`Доступно обновление GNEVIFY ${update.version}`,
      typeof update.notes === 'string' && update.notes.trim() ? update.notes.slice(0, 500) : 'Скачай DMG и замени приложение вручную.',
      {label: 'Скачать DMG', target: update.url});
    return 'available';
  }
  function sparkle(version, open) {
    notice(`Доступно обновление GNEVIFY ${version.slice(0, 40)}`, 'Sparkle проверит подпись перед установкой.',
      {label: 'Открыть обновление…', target: open});
  }
  window.GnevifyUpdates = Object.freeze({clear, fromFeed, sparkle});
})();
