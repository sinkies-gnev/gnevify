(() => {
  'use strict';
  window.GnevifyNative = Object.freeze({
    request(id, url) {
      window.webkit.messageHandlers.gnevifyRequest.postMessage({id, url});
    },
    vkPlaylist(id, url) {
      window.webkit.messageHandlers.gnevifyVKPlaylist.postMessage({id, url});
    }
  });
})();
