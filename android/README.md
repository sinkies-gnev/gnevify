# GNEVIFY Android wrapper

Build on Windows with Python 3.11+ and a JDK on PATH (tested with JDK 25). Stage the shared web bundle in `web/`, with `web/index.html` as the entry. The build includes that tree verbatim and refuses to build if the entry is missing. Only include intended public app assets, not account credentials or unrelated files.

```powershell
# Run from the android project directory.
python .\provision-sdk.py "$env:LOCALAPPDATA\GnevifyAndroidBuild"
python .\build.py
python .\build.py --verify-only
& "$env:LOCALAPPDATA\GnevifyAndroidBuild\sdk\platform-tools\adb.exe" install -r .\dist\GNEVIFY.apk
```

The build uses Google's Android SDK Platform 36, Build Tools 36.1.0, and Platform Tools. It needs no Gradle. Downloads come from Google's official Android repository and are size/checksum checked against pinned metadata. The app is `com.gnevify.app` (minimum Android 6/API 23, target API 35). Output `dist/GNEVIFY.apk` is signed for local sideloading, not distribution. Reuse the local build cache to keep the same signing key for updates.

## Shared web contract

- Entry: `https://appassets.androidplatform.net/index.html`, served from packaged files. JavaScript, DOM storage and asynchronous audio starts are enabled. External top-level navigation and iframes are blocked. Vendor any JS dependencies (including hls.js) in `web/` rather than linking to a CDN.
- `window.GnevifyNative.request(id, url)`: async HTTPS GET with the ID passed as a string. Completion calls `window.GnevifyReply(id, status, text)`, where `status` is an HTTP integer (`0` for network/read failures); `text` is UTF-8. The bridge is for text responses, not audio bytes. No caller-provided headers, request bodies, cookies, or account credentials are added by the wrapper. It rechecks exact allowed hosts at each redirect. Browser audio/artwork is separate from the API bridge.
- `<input type="file">` opens the system picker. No storage permission is requested.
- No native audio interface is defined. Keep audio in the web player until a separate native audio contract is agreed.

## SoundCloud configuration for source builds

Before packaging, set `window.GnevifyPublicClient` in your local copy of `web/provider.js` to your own SoundCloud client ID. Never commit that local change. The public repository intentionally has no embedded credential.
