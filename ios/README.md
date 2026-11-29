# GNEVIFY for iPhone

This Xcode project wraps the shared mobile web app with UIKit and `WKWebView`. It targets iOS 16 or later on iPhone. The shell is bundled with the app; no web hosting or local server is needed. SoundCloud search and streaming still need an internet connection.

## Build an unsigned IPA on a Mac

1. Install full Xcode 15 or newer (not just Command Line Tools), open it once, and make sure its iOS platform is installed. Check the selected Xcode with `xcodebuild -version` and `xcrun --sdk iphoneos --show-sdk-path`. If needed, select another installation for this invocation with `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`.
2. Copy this whole folder to the Mac, including `web/index.html` and all its sibling assets. If the shared front end is not in this checkout, copy its ready-to-run build into `web/` without changing its relative paths. Do not place source trees or secrets under `web/`: the entire folder is bundled.
3. From this folder, with Python 3.9 or later, run:

   ```sh
   python3 build_unsigned_ipa.py --check
   python3 build_unsigned_ipa.py
   ```

The second command builds the shared `GNEVIFY` scheme in Release for a generic iOS device (`arm64`) and writes `dist/GNEVIFY-unsigned.ipa`, containing `Payload/GNEVIFY.app/`. It does not request a signing identity, provisioning profile, Apple account, or paid membership. The ZIP layout, entry order, timestamps and permissions are fixed for identical app files with the same Python/zlib toolchain. This is not a claim that Xcode produces bit-identical binaries across builds or versions. Use the same Xcode, Python and input files when comparing artifacts.

For interactive development, open `GNEVIFY.xcodeproj`, choose the shared `GNEVIFY` scheme, and run on an iPhone simulator. To run directly on an iPhone from Xcode, select a signing team under **Signing & Capabilities** (and change `PRODUCT_BUNDLE_IDENTIFIER` in `GNEVIFY/App.xcconfig` if your team needs a different identifier).

## Build from Windows with GitHub Actions

1. Push this **entire iOS folder** (including `.github/workflows/build.yml` and `web/`) to the `main` branch of a private GitHub repository. Keep certificates, provisioning profiles, credentials and local configuration out of Git. This workflow needs no repository secrets.
2. A push to `main` starts the build on `macos-15`. You can also start it from **Actions → Build iOS IPA → Run workflow** after the workflow is on the default branch. A standard macOS runner draws from the repository owner's [included GitHub Actions usage](https://docs.github.com/billing/concepts/product-billing/github-actions); check your allowance and spending settings first.
3. On the successful run's page, download **Artifacts → GNEVIFY-unsigned**, then extract `GNEVIFY-unsigned.ipa` from the downloaded ZIP. Only the extracted `.ipa` goes into AltStore Classic. GitHub retains the artifact for up to seven days, subject to repository policy.

GitHub provides the build machine, not hosting for the app. AltStore signs the resulting IPA during installation.

## Install with AltStore Classic

The unsigned IPA cannot be installed as-is. With [AltStore Classic and AltServer](https://faq.altstore.io/altstore-classic/altserver) already running, transfer the IPA to Files on your iPhone. In AltStore Classic, go to **My Apps → +**, choose the IPA, and let AltStore sign and install it with your Apple account. Enable Developer Mode if prompted. A free Apple account normally requires a refresh every seven days; the build script does not handle device signing or refresh. AltServer on Windows can handle sideloading after a Mac has built the IPA.

## Wrapper behavior and checks

- Native requests use the shared provider's `window.GnevifyNative.request(id, url)` / `GnevifyReply(id, status, text)` interface. The bridge accepts HTTPS GETs only to `api-v2.soundcloud.com`, `api.soundcloud.com`, or `soundcloud.com`, and checks redirects against the same rules. The web audio element handles media URLs directly. No ATS exceptions or private WebKit settings are enabled. The bundled app runs from `file://`, so it cannot rely on HTTP-origin features such as service workers.
- The wrapper uses WebKit's persistent data store, enables inline media, configures an audio playback session and declares background audio. The player resolves URLs asynchronously after the initial track selection, so the wrapper does not require another WebKit media gesture. iOS/WebKit still controls background behavior. Playlist prompts and confirmations are shown natively; the shared file input uses the system picker.
- `python3 -B -m unittest discover -s tests -v` tests package validation, ZIP structure and repeatability using a synthetic fixture, not an installable app. `node tests/test_bridge.cjs` checks the bridge's JavaScript contract and, when present, the shared provider's callback handling.
- On a real iPhone, verify search and playback (`currentTime` advances), next track, screen lock, lock-screen controls, library and history persistence across relaunch, and playlist import/export. Simulator or desktop tests cannot establish these behaviors or AltStore compatibility.

## SoundCloud configuration for source builds

Before packaging, set `window.GnevifyPublicClient` in your local copy of `web/provider.js` to your own SoundCloud client ID. Never commit that local change. The public repository intentionally has no embedded credential.
