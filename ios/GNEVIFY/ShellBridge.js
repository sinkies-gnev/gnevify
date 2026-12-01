(() => {
  'use strict';
  window.GnevifyNative = Object.freeze({
    request(id, url) {
      window.webkit.messageHandlers.gnevifyRequest.postMessage({ id, url });
    },
    vkPlaylist(id, url) {
      window.webkit.messageHandlers.gnevifyVKPlaylist.postMessage({ id, url });
    }
  });
  window.GnevifyWidget = Object.freeze({
    update(json) {
      if (typeof json === 'string') window.webkit?.messageHandlers?.gnevifyWidget?.postMessage(json);
    },
    openPlayer() {
      document.getElementById('player-open')?.click();
    }
  });
})();
