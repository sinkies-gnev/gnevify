(() => {
  'use strict';
  window.GnevifyNative = Object.freeze({
    request(id, url) {
      window.webkit.messageHandlers.gnevifyRequest.postMessage({ id, url });
    }
  });
})();
