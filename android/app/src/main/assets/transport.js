// Android-only adapter for the bundled player's controls. It owns no playback state.
(() => {
    if (window.GnevifyAndroidTransport) return;
    const get = id => document.getElementById(id);
    const timeline = () => get('progress');
    const isBuffering = () => get('player')?.classList.contains('buffering') === true;
    const isPlaying = () => get('play')?.dataset.playing === 'true';
    window.GnevifyAndroidTransport = {
        sample() {
            const bar = timeline();
            const seekable = !!bar && !bar.disabled;
            return [seekable ? Number(bar.value) : 0, seekable ? Number(bar.max) : 0, isBuffering()];
        },
        command(action, seconds) {
            const play = get('play');
            // Do not launch the station from a stale media button after the queue cleared.
            if (!play || !get('player')?.closest('.has-track')) return false;
            switch (action) {
                case 'play':
                case 'pause':
                    // Absolute commands, not unconditional toggles. Only the web player may
                    // start or pause a deck; this also preserves crossfade and EQ behavior.
                    if (isBuffering()) return false;
                    if (isPlaying() !== (action === 'play')) play.click();
                    return true;
                case 'previous':
                case 'next': {
                    const button = get(action === 'previous' ? 'now-prev' : 'next');
                    if (!button || button.disabled) return false;
                    button.click();
                    return true;
                }
                case 'seek': {
                    const bar = timeline();
                    if (!bar || bar.disabled || !Number.isFinite(seconds)) return false;
                    bar.value = Math.max(0, Math.min(seconds, Number(bar.max)));
                    bar.dispatchEvent(new Event('change', {bubbles: true}));
                    return true;
                }
                default:
                    return false;
            }
        }
    };

    // timeupdate is throttled; seek/pause/track updates are sent immediately. The
    // activity also samples on widget updates, which carry the selected track.
    let lastTick = -Infinity;
    function refresh(event) {
        if (!(event.target instanceof HTMLMediaElement)) return;
        const now = performance.now();
        if (event.type === 'timeupdate' && now - lastTick < 1000) return;
        lastTick = now;
        window.GnevifyWidget.refreshTimeline();
    }
    for (const type of ['timeupdate', 'seeked', 'playing', 'pause', 'durationchange', 'ended']) {
        document.addEventListener(type, refresh, true);
    }
})();
