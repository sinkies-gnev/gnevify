# GNEVIFY for iPhone

This Xcode project wraps the shared mobile web app with UIKit and `WKWebView`. It targets iOS 16 or later on iPhone. The shell is bundled with the app; no web hosting or local server is needed. SoundCloud search and streaming still need an internet connection.

## Build an unsigned IPA on a Mac

1. Install full Xcode 15 or newer (not just Command Line Tools), open it once, and make sure its iOS platform is installed. Check the selected Xcode with `xcodebuild -version` and `xcrun --sdk iphoneos --show-sdk-path`. If needed, select another installation for this invocation with `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`.
2. Copy this whole folder to the Mac, including `web/index.html` and all its sibling assets. If the shared front end is not in this checkout, copy its ready-to-run build into `web/` without changing its relative paths. Do not place source trees or secrets under `web/`: the entire folder is bundled.
3. From this folder, with Python 3.9 or later, run:

   ```sh
   python3 build_unsigned_ipa.py --check
   python3 build_unsigned_ipa.py --altstore
   ```

The second command builds the shared `GNEVIFY` scheme in Release for an arm64 iOS device. Both IPAs contain the app and `Payload/GNEVIFY.app/PlugIns/GNEVIFYWidget.appex`. It writes `dist/GNEVIFY-unsigned.ipa` and, with `--altstore`, also `dist/GNEVIFY-AltStore.ipa`. The latter adds ad-hoc signatures to the app and extension so AltStore can read their App Group entitlement requests.[1][2] The build uses no developer credentials or provisioning profiles. ZIP ordering, timestamps and permissions are fixed for identical inputs with the same Python/zlib toolchain.

For interactive development, open `GNEVIFY.xcodeproj`, choose the shared `GNEVIFY` scheme, and run on an iPhone simulator. To run directly on an iPhone from Xcode, select the same signing team and enable the same App Group for both targets under **Signing & Capabilities**. If your team needs a different bundle identifier, change `GNEVIFY_BUNDLE_IDENTIFIER` in `GNEVIFY/Shared.xcconfig`. The widget suffix and App Group derive from that value.

## Build from Windows with GitHub Actions

1. Push this **entire iOS folder** (including `.github/workflows/build.yml` and `web/`) to the `main` branch of a private GitHub repository. Keep certificates, provisioning profiles, credentials and local configuration out of Git. This workflow needs no repository secrets.
2. A push to `main` starts the build on `macos-15`. You can also start it from **Actions → Build iOS IPA → Run workflow** after the workflow is on the default branch. A standard macOS runner draws from the repository owner's [included GitHub Actions usage](https://docs.github.com/billing/concepts/product-billing/github-actions); check your allowance and spending settings first.
3. On the successful run's page, download **Artifacts → GNEVIFY-AltStore**, then extract `GNEVIFY-AltStore.ipa` from the ZIP. **GNEVIFY-unsigned** is also uploaded for other signing workflows. GitHub retains the artifacts for up to seven days, subject to repository policy.

GitHub provides the build machine, not hosting for the app. AltStore signs the resulting IPA during installation.

## Install with AltStore Classic

In AltStore Classic, use **My Apps → +** and choose `GNEVIFY-AltStore.ipa`. Keep the widget extension if AltStore offers to remove extensions. AltStore re-signs the app and widget with device provisioning profiles. Enable Developer Mode if prompted.[3] On a free Apple account, profiles expire after seven days and the limit is ten active App IDs. Budget two App IDs for GNEVIFY with its widget, including one for the extension.[4][5]

Apple lists App Groups for free Apple Developer accounts.[6] The inspected AltStore Classic code reads the entitlement request from each executable, provisions the group for each target, and can rewrite the group with a team suffix. Both GNEVIFY targets read the rewritten group from `ALTAppGroups` when present.[1][2][7] Actual provisioning is account- and signer-dependent. An unsigned ZIP or entitlement file alongside it gives AltStore no embedded entitlement to read. If a signing tool strips the entitlement or provisions different groups for the targets, the widget can only show its empty state. AltStore documents group-registration errors 3014 and 3015.[8]

## iPhone home-screen widget

Add **GNEVIFY** from the home-screen widget gallery after installing and opening the app. The small and medium widgets show the last published title, artist and playback state. On iOS 17 and later, the system can apply its own home-screen tint. Tapping the widget opens GNEVIFY’s player via `gnevify://now-playing`. Playback controls remain in the app. With no usable snapshot the widget displays “Нет данных о треке”.

The shared web app publishes through the native shell with this contract.

```js
window.GnevifyWidget?.update(JSON.stringify({
  title: track?.title ?? null,
  artist: track?.artist ?? '',
  playing: Boolean(track && playing),
  art: track?.art || null
}));
```

`title` is a string or `null`. `artist` is a string, `playing` a boolean, and `art` an optional string URL or `null`. The monochrome widget uses a system glyph and ignores `art`. A null or blank title clears the snapshot. Send on initialization and any track/playback change, and resend about every five minutes while a track is active. Native state suppresses redundant updates inside that interval. Snapshots expire after 30 minutes without an update. WidgetKit schedules timeline refreshes, so changes can appear later than in the app.[9]

On an iPhone, verify the two widget sizes, empty state, title and artist after a track change, play/pause state, and taps with the app both running and terminated. Repeat with the actual AltStore-signed build to verify the shared container.

## Wrapper behavior and checks

- Native requests use the shared provider's `window.GnevifyNative.request(id, url)` / `GnevifyReply(id, status, text)` interface. The bridge accepts HTTPS GETs only to `api-v2.soundcloud.com`, `api.soundcloud.com`, or `soundcloud.com`, and checks redirects against the same rules. The web audio element handles media URLs directly. No ATS exceptions or private WebKit settings are enabled. The bundled app runs from `file://`, so it cannot rely on HTTP-origin features such as service workers.
- The wrapper uses WebKit's persistent data store, enables inline media, configures an audio playback session and declares background audio. The player resolves URLs asynchronously after the initial track selection, so the wrapper does not require another WebKit media gesture. iOS/WebKit still controls background behavior. Playlist prompts and confirmations are shown natively; the shared file input uses the system picker.
- `python3 -B -m unittest discover -s tests -v` checks the IPA and extension with synthetic bundle fixtures. `node tests/test_bridge.cjs` and `node tests/test_widget_bridge.cjs` exercise the bridge contracts. macOS CI compiles and runs the shared Swift snapshot tests before building and checking both IPAs.
- On a real iPhone, verify search and playback (`currentTime` advances), next track, screen lock, lock-screen controls, library and history persistence across relaunch, and playlist import/export. Simulator or desktop tests cannot establish these behaviors or AltStore compatibility.

## Sources

- [1] [AltSign executable entitlement reader](https://github.com/rileytestut/AltSign/blob/master/AltSign/Model/ALTApplication.mm#L155-L192)
- [2] [AltStore Classic provisioning code](https://github.com/altstoreio/AltStore/blob/56854e66fef2eac32dad88dcbad1dc131d430e60/AltStore/Operations/FetchProvisioningProfilesOperation.swift)
- [3] [AltStore Classic installation](https://faq.altstore.io/altstore-classic/altserver)
- [4] [Apple developer account limits](https://developer.apple.com/help/account/basics/about-your-developer-account/)
- [5] [AltStore Classic App IDs](https://faq.altstore.io/altstore-classic/app-ids)
- [6] [Apple iOS capability table](https://developer.apple.com/help/account/reference/supported-capabilities-ios/)
- [7] [AltStore Classic re-signing code](https://github.com/altstoreio/AltStore/blob/56854e66fef2eac32dad88dcbad1dc131d430e60/AltStore/Operations/ResignAppOperation.swift#L126-L136)
- [8] [AltStore Classic error codes](https://faq.altstore.io/altstore-classic/error-codes)
- [9] [Apple WidgetKit timeline and refresh behavior](https://developer.apple.com/documentation/widgetkit/keeping-a-widget-up-to-date)
