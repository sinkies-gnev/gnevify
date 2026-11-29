//! Read metadata from Spotify's public embed, then match playable SoundCloud tracks.
use crate::{
    sc::ScClient,
    track::Track,
    yandex::{ImportTrack, match_catalog, resolve_short, shared_link},
};
use reqwest::{Url, blocking::Client};
use serde_json::Value;
use std::{io::Read, time::Duration};

const MAX_ROWS: usize = 500;
const MAX_HTML: u64 = 4 * 1024 * 1024;
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/132.0.0.0 Safari/537.36";

pub fn import(client: &mut ScClient, link: &str) -> Result<(String, Vec<Track>, usize), String> {
    let link = shared_link(link).ok_or_else(invalid)?;
    let id = if let Ok(url) = Url::parse(&link)
        && short_host(url.host_str().unwrap_or_default())
    {
        let url = resolve_short(
            url,
            short_host,
            |_| false,
            |host| host == "open.spotify.com",
            "Spotify",
        )?;
        playlist_id(url.as_str())?
    } else {
        playlist_id(&link)?
    };
    let html = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| "Spotify: не удалось создать HTTP-клиент")?
        .get(format!("https://open.spotify.com/embed/playlist/{id}"))
        .header("User-Agent", UA)
        .send()
        .map_err(|e| format!("Spotify: сеть: {}", e.without_url()))?;
    if !html.status().is_success() {
        return Err(format!(
            "Spotify: не удалось открыть публичный плейлист (HTTP {}).",
            html.status().as_u16()
        ));
    }
    let mut text = String::new();
    html.take(MAX_HTML + 1)
        .read_to_string(&mut text)
        .map_err(|_| "Spotify: не удалось прочитать ответ")?;
    if text.len() as u64 > MAX_HTML {
        return Err("Spotify: ответ слишком большой".into());
    }
    let (title, entries, total) = read_embed(&text, &id)?;
    match_catalog(client, title, entries, total)
}

fn read_embed(html: &str, id: &str) -> Result<(String, Vec<ImportTrack>, usize), String> {
    let tag = regex::Regex::new(r#"<script\b[^>]*\bid=["']__NEXT_DATA__["'][^>]*>"#)
        .expect("fixed script pattern");
    let rest = &html[tag
        .find(html)
        .ok_or("Spotify: страница не передала список треков. Проверь, что плейлист публичный.")?
        .end()..];
    let (json, _) = rest
        .split_once("</script>")
        .ok_or("Spotify: неполный ответ")?;
    let data: Value =
        serde_json::from_str(json).map_err(|_| "Spotify: не удалось прочитать список треков")?;
    let entity = &data["props"]["pageProps"]["state"]["data"]["entity"];
    if entity["type"].as_str() != Some("playlist") || entity["id"].as_str() != Some(id) {
        return Err("Spotify: публичный плейлист недоступен".into());
    }
    let title = entity["title"]
        .as_str()
        .or_else(|| entity["name"].as_str())
        .unwrap_or("Плейлист Spotify")
        .to_owned();
    let rows = entity["trackList"]
        .as_array()
        .ok_or("Spotify: плейлист не передал список треков")?;
    let entries = rows
        .iter()
        .take(MAX_ROWS)
        .filter_map(|row| {
            if row["entityType"].as_str() != Some("track")
                || !row["uri"].as_str()?.starts_with("spotify:track:")
            {
                return None;
            }
            let title = row["title"].as_str()?.trim();
            let duration_ms = row["duration"].as_u64()?;
            let credits = row["subtitle"].as_str()?.trim();
            let normalized_credits = credits
                .replace(" · ", ", ")
                .replace(" • ", ", ")
                .replace(",\u{a0}", ", ");
            let artists: Vec<_> = normalized_credits
                .split(", ")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            (duration_ms >= 5000 && !artists.is_empty() && !title.is_empty()).then(|| ImportTrack {
                title: title.to_owned(),
                artists,
                duration_ms,
                version: None,
            })
        })
        .collect();
    let total = entity["trackCount"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
        .max(rows.len());
    Ok((title, entries, total))
}

fn invalid() -> String {
    "Нужна ссылка на публичный плейлист Spotify: open.spotify.com/playlist/…".into()
}
fn short_host(host: &str) -> bool {
    matches!(host, "spotify.link" | "spoti.fi")
}
fn playlist_id(link: &str) -> Result<String, String> {
    let id = if let Some(id) = link.strip_prefix("spotify:playlist:") {
        id.to_owned()
    } else {
        let url = Url::parse(link).map_err(|_| invalid())?;
        if url.scheme() != "https"
            || url.host_str() != Some("open.spotify.com")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return Err(invalid());
        }
        let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
        match parts.as_slice() {
            ["playlist", id] | ["embed", "playlist", id] => *id,
            [locale, "playlist", id] if locale.starts_with("intl-") => *id,
            _ => return Err(invalid()),
        }
        .to_owned()
    };
    (id.len() == 22 && id.bytes().all(|c| c.is_ascii_alphanumeric()))
        .then_some(id)
        .ok_or_else(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "1bzc044j4Zq0kaLrLpCBDI";
    #[test]
    fn accepts_playlist_shares_and_rejects_other_targets() {
        for prefix in [
            "https://open.spotify.com/playlist/",
            "https://open.spotify.com/intl-de/playlist/",
            "https://open.spotify.com/embed/playlist/",
        ] {
            assert_eq!(playlist_id(&format!("{prefix}{ID}?si=abc")).unwrap(), ID);
        }
        assert_eq!(playlist_id(&format!("spotify:playlist:{ID}")).unwrap(), ID);
        assert!(playlist_id(&format!("https://open.spotify.com.bad.test/playlist/{ID}")).is_err());
        assert!(playlist_id(&format!("https://open.spotify.com/track/{ID}")).is_err());
    }
    #[test]
    fn retains_order_credits_and_unavailable_rows_for_reporting() {
        let entity = serde_json::json!({"id":ID,"type":"playlist","title":"Example","trackCount":4,"trackList":[
            {"uri":"spotify:track:a","entityType":"track","title":"Radio Edit","subtitle":"Foo,\u{a0}Bar","duration":130000,"isPlayable":false},
            {"uri":"spotify:episode:c","entityType":"episode"},
            {"uri":"spotify:track:b","entityType":"track","title":"Other","subtitle":"Name","duration":90000}
        ]});
        let doc = serde_json::json!({"props":{"pageProps":{"state":{"data":{"entity":entity}}}}});
        let html = format!("<script type='application/json' id='__NEXT_DATA__'>{doc}</script>");
        let (title, tracks, total) = read_embed(&html, ID).unwrap();
        assert_eq!((title.as_str(), total, tracks.len()), ("Example", 4, 2));
        assert_eq!(tracks[0].artists, ["Foo", "Bar"]);
        assert_eq!(tracks[1].title, "Other");
    }
}
