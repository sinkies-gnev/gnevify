(() => {
    const testId = id => `[data-testid="${id}"]`;
    const list = document.querySelector(testId('MusicPlaylistPage_Tracks'));
    const allowedIdentities = new Set(['vk.ru', 'vk.com'].flatMap(host => [
        `https://${host}/music/playlist${expectedIdentity}`,
        `https://${host}/music/playlist/${expectedIdentity}`,
    ]));
    const playlist = [...document.querySelectorAll('script[type="application/ld+json"]')]
        .map(node => {
            try { return JSON.parse(node.textContent); } catch { return null; }
        })
        .find(data => data?.['@type'] === 'MusicPlaylist' &&
            [data['@id'], data.url].some(url => allowedIdentities.has(url)));
    if (!playlist || !Number.isSafeInteger(playlist.numTracks)) return null;
    if (!list && playlist.numTracks !== 0) return null;
    const displayed = node => node && node.getClientRects().length !== 0 &&
        getComputedStyle(node).visibility === 'visible';
    const expand = list?.querySelector(testId('audiolistitems-expandbutton'));
    if (displayed(expand) && !globalThis.__gnevifyPlaylistExpanded) {
        globalThis.__gnevifyPlaylistExpanded = true;
        expand.click();
    }
    // The JSON-LD expands alongside the rendered list. Use it only to supply
    // a missing duration for a rendered row with exactly the same public ID.
    const durations = new Map();
    const structured = playlist.track?.itemListElement;
    for (const entry of (Array.isArray(structured) ? structured : []).slice(0, 100)) {
        const item = entry?.item;
        const audio = /^https:\/\/vk\.(?:ru|com)\/audio(-?\d+_\d+)$/.exec(item?.['@id']);
        if (audio && typeof item.duration === 'string') durations.set(audio[1], item.duration);
    }
    const rows = [...(list?.querySelectorAll(testId('MusicPlaylistTracks_MusicTrackRow')) ?? [])]
        .filter(displayed).slice(0, 100).map(wrapper => {
            const title = wrapper.querySelector(testId('MusicTrackRow_Title'));
            const directText = [...(title?.childNodes ?? [])]
                .filter(node => node.nodeType === Node.TEXT_NODE).map(node => node.textContent).join('').trim();
            const fullTitle = title?.innerText?.trim() ?? '';
            const version = directText && fullTitle.startsWith(directText) ? fullTitle.slice(directText.length).trim() : '';
            const artists = [...wrapper.querySelectorAll(testId('MusicTrackRow_Authors'))]
                .filter(displayed).slice(0, 33).map(node => node.innerText.trim());
            const duration = wrapper.querySelector(testId('MusicTrackRow_Duration'));
            const id = wrapper.querySelector('[data-audio-id]')?.getAttribute('data-audio-id');
            return {
                title: version ? directText : fullTitle,
                version,
                artists,
                duration: displayed(duration) ? duration.innerText.trim().slice(0, 32) : null,
                structuredDuration: durations.get(id)?.slice(0, 32) ?? null,
            };
        });
    const identity = [playlist['@id'], playlist.url].find(url => allowedIdentities.has(url));
    return {identity, title: String(playlist.name ?? '').slice(0, 1024), total: playlist.numTracks, rows};
})()
