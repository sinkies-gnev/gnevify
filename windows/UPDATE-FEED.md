# GNEVIFY Windows updates

The Windows app checks once at startup and on demand under **О приложении → Проверить обновления**. A startup check stays quiet unless a newer stable version is available. No installer is fetched or executed by GNEVIFY.

## Feed contract

The client reads only `https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/stable.json` over HTTPS. It rejects redirects and responses over 16 KiB. Schema 1 example for the 2.2.0 bootstrap:

```json
{
  "schema": 1,
  "windows": {
    "version": "2.2.0",
    "url": "https://github.com/sinkies-gnev/gnevify/releases/download/updates-v1/gnevify-windows.exe",
    "notes": "Исправления и улучшения."
  }
}
```

- `version` must be a stable SemVer (`MAJOR.MINOR.PATCH`); it is offered only if strictly newer than the app's Cargo package version.
- The asset URL must match the repository, an `updates-vN` tag, and the case-sensitive `gnevify-windows.exe` filename exactly. Notes are plain text and limited to 4 KiB UTF-8.
- The **Открыть страницу релиза** button opens the matching release page, not the executable URL. Users download the executable there, verify its expected publisher signature if one is supplied, close GNEVIFY, keep a copy of the old executable, and replace it manually. Do not bypass Windows security warnings. The updater does not authenticate or replace binaries itself.
- When publishing a future release separately, make the release and exact asset available before updating the feed. The example above is not a published feed.

## Local verification

```text
cargo test --release --locked --offline
cargo build --release --locked --offline
```

Updater tests use in-process egui input and a loopback-only HTTP fixture; no live feed or executable download is needed.
