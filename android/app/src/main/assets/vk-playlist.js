(() => {
  'use strict';
  const clean = e => (e?.textContent || '').trim();
  if (location.origin === 'https://m.vk.ru' && location.pathname === '/audio') {
    const pair = /^audio_playlist(-?[1-9]\d{0,14})_([1-9]\d{0,14})(?:[_/][A-Za-z0-9]{1,128})?$/.exec(new URLSearchParams(location.search).get('act') || '');
    const title = clean(document.querySelector('.audioPlaylist__title')).slice(0,256);
    const stats = clean(document.querySelector('.audioPlaylist__footer'));
    const label = /^(\d{1,3}(?:[\s\u00a0\u202f,.]\d{3})*|\d+)\s+(?:tracks?\b|трек(?:а|ов)?(?=\W|$)|композици(?:я|и|й)(?=\W|$))/i.exec(stats);
    const total = label ? Number(label[1].replace(/\D/g,'')) : 0;
    const tracks = [...document.querySelectorAll('.audio_item .ai_info')].slice(0,500).map(info => {
      const artists = [...info.querySelectorAll('.ai_artist_link')].map(clean).filter(Boolean);
      if (!artists.length && clean(info.querySelector('.ai_artist'))) artists.push(clean(info.querySelector('.ai_artist')));
      const seconds = Number(info.querySelector('.ai_dur[data-dur]')?.getAttribute('data-dur'));
      return {title:clean(info.querySelector('.ai_title')).slice(0,512),artists:artists.slice(0,32).map(a=>a.slice(0,256)),duration:Number.isSafeInteger(seconds) && seconds >= 5 ? seconds : undefined};
    });
    return pair && title && total >= tracks.length && tracks.length ?
      {owner_id:pair[1],id:pair[2],title,total,tracks} : null;
  }
  const expected = /^\/music\/playlist\/(-?[1-9]\d{0,14})_([1-9]\d{0,14})(?:_[A-Za-z0-9]{1,128})?$/.exec(location.pathname);
  if (location.origin !== 'https://vk.ru' || !expected) return null;
  const matching = new Set([`https://vk.ru/music/playlist${expected[1]}_${expected[2]}`, `https://vk.ru/music/playlist/${expected[1]}_${expected[2]}`]);
  let playlist;
  for (const script of document.querySelectorAll('script[type="application/ld+json"]')) {
    if (script.textContent.length > 200000) continue;
    try {
      const model = JSON.parse(script.textContent);
      if (model['@type'] === 'MusicPlaylist' && matching.has(model['@id'])) { playlist = model; break; }
    } catch {}
  }
  if (!playlist || !Number.isSafeInteger(playlist.numTracks) || playlist.numTracks < 1 || typeof playlist.name !== 'string') return null;
  const get = (e, part) => e?.querySelector(`[data-testid="MusicTrackRow_${part}"]`);
  const rows = [...document.querySelectorAll('[data-testid="MusicTrackRow_Info"]')].slice(0,500);
  const durations = new Map();
  const getTrackId = s => /^(?:https:\/\/vk\.ru)?\/audio(-?[1-9]\d{0,14}_[1-9]\d{0,14})(?:_[A-Za-z0-9]+)?$/.exec(s || '')?.[1];
  for (const r of (Array.isArray(playlist.track?.itemListElement) ? playlist.track.itemListElement.slice(0,500) : [])) {
    const item = r?.item, id = getTrackId(item?.['@id']);
    const dur = /^PT(?:(\d{1,2})H)?(?:(\d{1,4})M)?(?:(\d{1,4})S)?$/.exec(item?.duration || '');
    if (id && dur) durations.set(id,(+dur[1]||0)*3600+(+dur[2]||0)*60+(+dur[3]||0));
  }
  const tracks = rows.map(info => {
    const link = get(info,'Title');
    const artist = get(info,'Authors');
    const names = [...info.querySelectorAll('a[data-testid="MusicTrackRow_Authors"], [data-testid="MusicTrackRow_Authors"] a')].map(clean).filter(Boolean);
    if (!names.length && clean(artist)) names.push(clean(artist));
    let container = info;
    for (let i=0;i<3 && container.parentElement && !get(container,'Duration');i++) {
      if (container.parentElement.querySelectorAll('[data-testid="MusicTrackRow_Info"]').length !== 1) break;
      container=container.parentElement;
    }
    const time = /^(?:(\d{1,2}):)?(\d{1,3}):([0-5]\d)$/.exec(clean(get(container,'Duration')));
    const duration = time ? (+time[1]||0)*3600 + +time[2]*60 + +time[3] : durations.get(getTrackId(link?.getAttribute('href')));
    return {title:clean(link).slice(0,512),artists:names.slice(0,32).map(name=>name.slice(0,256)),duration};
  });
  const expand = [...document.querySelectorAll('button,a,[role="button"]')].find(e =>
    e.getClientRects().length && /^(show all|показать вс[её]|показать все треки)$/i.test(clean(e)));
  if (expand && !expand.dataset.gnevifyExpanded) { expand.dataset.gnevifyExpanded='1'; expand.click(); }
  if (!tracks.length || tracks.length > playlist.numTracks) return null;
  return {owner_id:expected[1],id:expected[2],title:playlist.name.slice(0,256),total:playlist.numTracks,tracks};
})();
