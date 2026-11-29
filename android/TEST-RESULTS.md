# Android validation

Wrapper: 37 host URL/redirect/asset-path checks passed. Production Java and D8 compilation passed. The separate wrapper-only validation APK (in the local build cache) passed zipalign and apksigner v1/v2/v3 verification; it installed and launched on the Android 11 emulator. Its packaged page verified the HTTPS appassets origin, DOM storage and bridge callbacks (200 for SoundCloud oEmbed, 403 for a disallowed URL). The Android document picker opened; returning JSON bytes was not confirmed. The validation APK is not the product APK.

## HLS smoke test

Public SoundCloud track `2402609709`, AAC/fMP4. The live playlist, initialization segment and first media segment returned HTTP 200 with `Access-Control-Allow-Origin: *` with the wrapper origin. Tested in a separate WebView smoke APK, with muted players and about 7 seconds of observation:

| Emulator | Direct `<audio>` | hls.js |
|---|---|---|
| Android 11 / WebView 83.0.4103.120 | Decode error (code 3), 0 s, paused | 6.65 s, playing |
| Android 16 / WebView 133.0.6943.137 | 6.15 s, playing | 6.48 s, playing |

`canPlayType('application/vnd.apple.mpegurl')` returned `maybe` on both, so use hls.js first on Android where supported, or retry after a direct playback/decode error. Platform `android.media.MediaPlayer` returned error 1/-1007 on both emulators against a Google Shaka AAC/fMP4 control fixture. No production native audio bridge was added. No account credentials or signed stream URLs were written to test fixtures.
