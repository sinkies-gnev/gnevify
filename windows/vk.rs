//! Anonymous metadata from rendered public VK Music playlist rows.

use reqwest::Url;

#[path = "vk_webview.rs"]
mod webview;

type Metadata = (String, Vec<crate::yandex::ImportTrack>, usize, usize);

pub(crate) fn import(
    client: &mut crate::sc::ScClient,
    link: &str,
) -> Result<crate::OnlineImport, String> {
    let target = parse_link(link)?;
    let (title, entries, total, visible) = webview::read(&target)?;
    let (title, tracks, skipped) = crate::yandex::match_catalog(client, title, entries, visible)?;
    Ok(crate::OnlineImport {
        title,
        tracks,
        skipped,
        unread: total - visible,
    })
}

const LINK_ERROR: &str = "Нужна прямая ссылка на публичный плейлист VK Музыки.";

#[derive(Debug)]
struct Target {
    url: Url,
    identity: String,
}

pub(crate) fn is_vk_host(host: &str) -> bool {
    matches!(host, "vk.ru" | "vk.com")
}

fn parse_link(text: &str) -> Result<Target, String> {
    let link = crate::yandex::shared_link(text).ok_or(LINK_ERROR)?;
    let (host, path) = link
        .strip_prefix("https://")
        .and_then(|s| s.split(['?', '#']).next())
        .and_then(|s| s.split_once('/'))
        .ok_or(LINK_ERROR)?;
    if !is_vk_host(&host.to_ascii_lowercase()) {
        return Err(LINK_ERROR.into());
    }
    let id = path
        .strip_prefix("music/playlist/")
        .or_else(|| path.strip_prefix("music/playlist"))
        .ok_or(LINK_ERROR)?;
    let id = id.strip_suffix('/').unwrap_or(id);
    let mut parts = id.split('_');
    let owner = parts.next().ok_or(LINK_ERROR)?;
    let list = parts.next().ok_or(LINK_ERROR)?;
    let digits =
        |s: &str| !s.is_empty() && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(owner.strip_prefix('-').unwrap_or(owner))
        || owner.parse::<i64>().is_err()
        || !digits(list)
        || list.parse::<u64>().is_err()
        || parts.next().is_some_and(|s| {
            !(1..=128).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        || parts.next().is_some()
    {
        return Err(LINK_ERROR.into());
    }
    Ok(Target {
        url: Url::parse(&format!("https://vk.ru/music/playlist/{id}")).map_err(|_| LINK_ERROR)?,
        identity: format!("{owner}_{list}"),
    })
}

const MAX_ROWS: usize = 100;
const PAGE_ERROR: &str = "Не удалось прочитать публичный плейлист VK Музыки без входа.";

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageSnapshot {
    identity: String,
    title: String,
    total: usize,
    rows: Vec<VisibleRow>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct VisibleRow {
    title: String,
    version: Option<String>,
    artists: Vec<String>,
    duration: Option<String>,
    structured_duration: Option<String>,
}

fn parse_snapshot(target: &Target, snapshot: serde_json::Value) -> Result<Metadata, String> {
    let page: PageSnapshot = serde_json::from_value(snapshot).map_err(|_| PAGE_ERROR)?;
    if parse_link(&page.identity)?.identity != target.identity || page.total < page.rows.len() {
        return Err(PAGE_ERROR.into());
    }
    let title = page.title.trim().to_owned();
    if title.is_empty() || title.len() > 1024 || (page.rows.is_empty() && page.total > 0) {
        return Err(PAGE_ERROR.into());
    }
    let visible = page.rows.len().min(MAX_ROWS);
    let entries = page
        .rows
        .into_iter()
        .take(MAX_ROWS)
        .filter_map(|row| {
            let title = row.title.trim();
            let duration_ms = row
                .duration
                .as_deref()
                .and_then(duration_ms)
                .or_else(|| row.structured_duration.as_deref().and_then(duration_ms))?;
            let artists: Vec<String> = row.artists.iter().map(|s| s.trim().to_owned()).collect();
            if title.is_empty()
                || title.len() > 1024
                || row.version.as_ref().is_some_and(|s| s.len() > 512)
                || artists.is_empty()
                || artists.len() > 32
                || artists.iter().any(|a| a.is_empty() || a.len() > 512)
                || duration_ms < 5_000
            {
                return None;
            }
            Some(crate::yandex::ImportTrack {
                title: title.to_owned(),
                version: row
                    .version
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 512)
                    .map(str::to_owned),
                artists,
                duration_ms,
            })
        })
        .collect();
    Ok((title, entries, page.total, visible))
}

fn duration_ms(text: &str) -> Option<u64> {
    let seconds = if let Some(iso) = text.strip_prefix("PT") {
        let mut rest = iso;
        let mut total = 0u64;
        let mut count = 0;
        for (unit, multiplier) in [('H', 3600), ('M', 60), ('S', 1)] {
            if let Some((number, tail)) = rest.split_once(unit) {
                total = total.checked_add(number.parse::<u64>().ok()?.checked_mul(multiplier)?)?;
                rest = tail;
                count += 1;
            }
        }
        if count == 0 || !rest.is_empty() {
            return None;
        }
        total
    } else {
        if !text.bytes().all(|b| b.is_ascii_digit() || b == b':') {
            return None;
        }
        let parts: Vec<_> = text
            .split(':')
            .map(str::parse::<u64>)
            .collect::<Result<_, _>>()
            .ok()?;
        match parts.as_slice() {
            [m, s] if *s < 60 => m.checked_mul(60)?.checked_add(*s)?,
            [h, m, s] if *m < 60 && *s < 60 => h.checked_mul(3600)?.checked_add(m * 60 + s)?,
            _ => return None,
        }
    };
    seconds.checked_mul(1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_visible_order_and_repeats_and_accounts_for_unread_rows() {
        let target = parse_link("https://vk.ru/music/playlist/-19_5").unwrap();
        let row = serde_json::json!({"title":"Song", "version":"Radio Edit", "artists":["First", "Guest"], "duration":"3:01", "structuredDuration":"PT3M1S"});
        let value = serde_json::json!({"identity":"https://vk.ru/music/playlist-19_5", "title":"List", "total":100, "rows":[row, {"title":"Missing","artists":["Other"]}, {"title":"Structured","artists":["Other"], "structuredDuration":"PT1H2M3S"}, row]});
        let (title, entries, total, visible) = parse_snapshot(&target, value.clone()).unwrap();
        assert_eq!((title.as_str(), total, visible), ("List", 100, 4));
        assert_eq!(
            entries.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["Song", "Structured", "Song"]
        );
        assert_eq!(entries[0].version.as_deref(), Some("Radio Edit"));
        assert_eq!(entries[0].artists, ["First", "Guest"]);
        assert_eq!(entries[0].duration_ms, 181_000);
        assert_eq!(entries[1].duration_ms, 3_723_000);
        let other = parse_link("https://vk.ru/music/playlist/-19_6").unwrap();
        assert!(parse_snapshot(&other, value).is_err());
    }

    #[test]
    #[ignore = "requires WebView2 Runtime and anonymous access to the public VK page"]
    fn reads_live_public_playlist_without_a_browser_profile() {
        let target =
            parse_link("https://vk.ru/music/playlist/534973323_49_a51157dd17fd4f887e").unwrap();
        let (title, entries, total, visible) = webview::read(&target).unwrap();
        eprintln!(
            "{title}: {visible}/{total}, {} matchable entries",
            entries.len()
        );
        assert_eq!((visible, total), (20, 20));
        assert_eq!(entries.first().unwrap().title, "Ho Ho Hopefully");
        assert!(
            entries
                .iter()
                .any(|entry| entry.version.as_deref() == Some("Album Version"))
        );
    }

    #[test]
    #[ignore = "requires WebView2 Runtime and anonymous access to the public VK page"]
    fn reports_live_chart_partial_list() {
        let target = parse_link("https://vk.ru/music/playlist/-147845620_5").unwrap();
        let (title, entries, total, visible) = webview::read(&target).unwrap();
        eprintln!(
            "{title}: {visible}/{total}, {} matchable entries",
            entries.len()
        );
        assert_eq!(total, 100);
        assert!(visible >= 25 && visible <= total);
    }

    #[test]
    #[ignore = "requires live VK and catalog; set GNEVIFY_DATA_DIR to an empty scratch directory"]
    fn imports_live_playlist_through_the_app_and_reloads_the_saved_tracks() {
        let dir = std::env::var_os("GNEVIFY_DATA_DIR")
            .expect("set GNEVIFY_DATA_DIR to an empty scratch directory");
        assert!(
            !std::path::Path::new(&dir).join("config.json").exists(),
            "test must not use an existing library"
        );
        let mut app = crate::MusicApp::new();
        app.import_open = true;
        app.import_url = "https://vk.ru/music/playlist/534973323_49_a51157dd17fd4f887e".into();
        app.start_online_import();
        assert!(app.import_busy);
        while app.import_busy {
            let message = app
                .api_rx
                .recv_timeout(std::time::Duration::from_secs(180))
                .expect("import worker returned no result");
            app.handle_api(message);
        }
        assert!(app.import_error.is_none(), "{:?}", app.import_error);
        let saved = crate::Config::load();
        let [playlist] = saved.playlists.as_slice() else {
            panic!("expected one persisted playlist");
        };
        assert!(!app.import_open);
        assert!(!playlist.tracks.is_empty());
        assert!(
            playlist
                .tracks
                .iter()
                .all(|track| track.source == crate::track::Source::Sc)
        );
        eprintln!("Persisted {} of 20 source tracks", playlist.tracks.len());
    }

    #[test]
    fn validates_only_direct_vk_playlist_links() {
        let target = parse_link("Плейлист: vk.com/music/playlist/-19_5_aabbcc?utm=x").unwrap();
        assert_eq!(
            target.url.as_str(),
            "https://vk.ru/music/playlist/-19_5_aabbcc"
        );
        assert_eq!(target.identity, "-19_5");
        for invalid in [
            "https://vk.ru.evil.test/music/playlist/-19_5",
            "https://vk.ru:443/music/playlist/-19_5",
            "https://user@vk.ru/music/playlist/-19_5",
            "https://vk.ru/music/x/../playlist/-19_5",
            "https://vk.ru/music/playlist/-19_5_%2Ffoo",
            "https://vk.ru/music/playlist/-19_5/other",
            "https://vk.ru/music/playlist/019_5",
            "https://vk.ru/music/playlist/-19_0",
            "http://vk.ru/music/playlist/-19_5",
        ] {
            assert!(parse_link(invalid).is_err(), "{invalid}");
        }
    }
}
