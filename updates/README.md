# GNEVIFY release feeds

Expected public URLs (once published on `main`):

- Cross-platform stable feed: `https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/stable.json`
- AltStore **Classic** source: `https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/altstore.json`

The checked-in AltStore source is intentionally empty. There is no live `stable.json` in the bootstrap. The existing `v1` and `v1.1` releases do not satisfy this generator's policy; do not edit or reuse them for the feed. The example plan is not publishable as-is.

## Preparing a release

1. Confirm the app versions in the built packages. Review and test the intended files before publishing them, and compute SHA-256 on **those build outputs**, not by copying the hashes back from GitHub. For example, use `sha256sum FILE` or `Get-FileHash -Algorithm SHA256 FILE` (lowercase the hex for the plan). For iOS, use the output of `ios/build_unsigned_ipa.py --altstore`, not `GNEVIFY-unsigned.ipa`. Check both targets' signatures on macOS and test the IPA with AltStore Classic on a real iPhone, including the widget.
2. A maintainer must arrange a **public, stable, immutable** GitHub Release with the following exact asset names. Choose a fresh `updates-vN` tag; `updates-v1` is the initial plan. For immutability, enable GitHub's [immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases) and attach the reviewed assets before publishing the release from its draft. This tool does not create releases or upload files. Never point the feeds at expiring Actions artifacts, a `latest` URL, or a GitHub-generated source archive.

   | Feed entry | Exact release asset |
   | --- | --- |
   | `windows` | `gnevify-windows.exe` |
   | `android` | `GNEVIFY-android.apk` |
   | `ios` | `GNEVIFY-AltStore.ipa` |
   | `macos` | `GNEVIFY-macOS.dmg` |

3. Copy `updates/release-plan.example.json` to `updates/release-plan.json`, and replace each placeholder with the independently reviewed hash. Set each platform's exact tag, app version (`MAJOR.MINOR.PATCH`), and plain-text notes. Tags are independent of app versions, so an unchanged platform can keep its previous tag. For iOS, copy `CFBundleShortVersionString`, `CFBundleVersion` and `MinimumOSVersion` from the reviewed IPA into `version`, `buildVersion` and `minOSVersion`. A new artifact needs a new URL and new app version in the stable feed (a build number alone is not enough); an unchanged app version keeps its existing URL.
4. From the repository root (Python 3.9+, no dependencies or tokens):

   ```sh
   python -B updates/release_feed.py generate
   python -B updates/release_feed.py verify
   ```

   Both commands accept `--plan PATH`. `generate` writes only `updates/stable.json` and `updates/altstore.json` after **all** artifacts pass; it checks existing feeds for version rollbacks and same-version URL changes. It stages both files, then replaces them one at a time. Do not run concurrent generators; if interrupted, rerun `generate` and `verify` before publishing. Run generation against the current feeds rather than deleting them; rollback protection uses those files as its baseline. `verify` checks both files byte-for-byte against freshly downloaded and verified inputs and does not rewrite either. Review the plan and both generated files together. The actual publication is a separate maintainer action.

## Contract and trust boundary

- The generator derives all URLs from the public repository, explicit tags and the names above. It makes unauthenticated HTTPS GETs, refuses API redirects, and permits only the GitHub release-asset CDN redirect for downloads. It checks the expected upload state, size, GitHub SHA-256, and SHA-256 of the actual response bytes against the reviewed plan. It does not run artifacts or extract files from an IPA. Inputs are release metadata and a local reviewed plan, not release descriptions, credentials, or `provider.js`.
- `stable.json` contains integer `schema: 1` and one object per platform with `version`, `url` and `notes`. It does not include a hash or claim to provide client-side signature verification. For the non-iOS packages, the operator is responsible for confirming the version/architecture and any publisher signature before pinning the hash.
- `altstore.json` uses the [AltStore source format](https://faq.altstore.io/developers/make-a-source), a public repo icon, and a single current version rather than maintaining a fallback history. It sets `sha256` for clients that check it. The generator inspects the IPA's app and widget bundle metadata and their embedded XML entitlement requests. It requires the GNEVIFY App Group on both targets, with no additional permissions. It does not validate Mach-O signing identities or prove that Apple provisioning, installation, or widget sharing will work on a device.

Offline tests from the repository root:

```sh
cd updates
python -B -m unittest discover -s tests -v
```
