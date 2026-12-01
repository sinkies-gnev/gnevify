//! Public Yandex Music playlist metadata import.
//!
//! Yandex supplies metadata only. Imports return ordinary SoundCloud tracks.

use crate::sc::{self, ScClient};
use crate::track::Track;
use reqwest::redirect::Policy;
use reqwest::{
    StatusCode, Url,
    blocking::{Client, Response},
};
use serde_json::Value;
use std::{io::Read, time::Duration};

const YANDEX_API: &str = "https://api.music.yandex.ru";
const MAX_TRACKS: usize = 500;
const SEARCH_LIMIT: u32 = 40;
const MAX_JSON_BYTES: u64 = 16 * 1024 * 1024;
const DURATION_TOLERANCE_MS: u64 = 3_000;
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Import a public Yandex Music playlist, preserving Yandex order.
///
/// The tuple is `(playlist_title, resolved_soundcloud_tracks, skipped_count)`.
/// Blocking: call on a worker thread. Examines at most the first 500 entries
/// with several bounded SoundCloud searches per entry. The skipped count includes unmatched,
/// unavailable, and unexamined entries reported by Yandex. Provider errors
/// abort the import; no Yandex login is needed. Supports public UUID and chart
/// share links and legacy `users/{owner}/playlists/{kind}` URLs.
pub fn import(client: &mut ScClient, link: &str) -> Result<(String, Vec<Track>, usize), String> {
    let mut url = endpoint(link)?;
    url.query_pairs_mut()
        .append_pair("page-size", &MAX_TRACKS.to_string());
    // Do not forward SoundCloud headers/cookies or follow redirects from this API.
    let yandex = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("Яндекс Музыка: {e}"))?;
    let response = yandex
        .get(url)
        .header("User-Agent", "gnevify/2.1")
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(25))
        .send()
        .map_err(|e| format!("Яндекс Музыка: сеть: {e}"))?;
    let value = read_json(response, "Яндекс Музыка")?;
    let (title, entries, total) = parse_playlist(&value)?;
    match_catalog(client, title, entries, total)
}

pub(crate) fn match_catalog(
    client: &mut ScClient,
    title: String,
    entries: Vec<ImportTrack>,
    total: usize,
) -> Result<(String, Vec<Track>, usize), String> {
    let mut refreshed = false;
    resolve_entries(title, entries, total, |query, entry| {
        let mut queries = vec![query.to_owned()];
        let full_title = entry
            .version
            .as_ref()
            .map_or_else(|| entry.title.clone(), |v| format!("{} {v}", entry.title));
        let (base, _) = split_feature(&full_title);
        for query in [
            format!("{} {}", entry.artists[0], base),
            base.clone(),
            transliterate(&format!("{} {}", entry.artists[0], base)),
        ] {
            if !queries
                .iter()
                .any(|old| normalize(old) == normalize(&query))
            {
                queries.push(query);
            }
        }
        let mut candidates = Vec::new();
        for query in queries {
            let mut response = search(client, &query)?;
            if !refreshed
                && matches!(
                    response.status(),
                    StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
                )
            {
                client.client_id =
                    sc::refresh_client_id(&client.http).map_err(|e| format!("Каталог: {e}"))?;
                refreshed = true;
                response = search(client, &query)?;
            }
            let result = read_json(response, "Каталог")?;
            candidates.extend(
                result
                    .get("collection")
                    .and_then(Value::as_array)
                    .ok_or("Каталог: ответ поиска не содержит треков")?
                    .iter()
                    .take(SEARCH_LIMIT as usize)
                    .cloned(),
            );
            if let Some(track) = select_match(entry, &candidates, &client.client_id) {
                return Ok(Some(track));
            }
        }
        Ok(None)
    })
}

fn search(client: &ScClient, query: &str) -> Result<Response, String> {
    // ScClient::search drops publisher credits, exact duration, and stream policy.
    // Use the same search endpoint, then convert only an accepted candidate.
    client
        .http
        .get("https://api-v2.soundcloud.com/search/tracks")
        .query(&[
            ("q", query),
            ("limit", &SEARCH_LIMIT.to_string()),
            ("client_id", &client.client_id),
            ("app_locale", "en"),
        ])
        .header("User-Agent", UA)
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(15))
        .send()
        .map_err(|e| format!("Каталог: сеть: {}", e.without_url()))
}

fn read_json(response: Response, provider: &str) -> Result<Value, String> {
    if !response.status().is_success() {
        return Err(format!("{provider}: HTTP {}", response.status().as_u16()));
    }
    let mut bytes = Vec::new();
    response
        .take(MAX_JSON_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{provider}: {e}"))?;
    if bytes.len() as u64 > MAX_JSON_BYTES {
        return Err(format!("{provider}: слишком большой ответ"));
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("{provider}: ответ не JSON: {e}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImportTrack {
    pub title: String,
    pub version: Option<String>,
    pub artists: Vec<String>,
    pub duration_ms: u64,
}

#[cfg(test)]
fn resolve_playlist(
    value: &Value,
    lookup: impl FnMut(&str, &ImportTrack) -> Result<Option<Track>, String>,
) -> Result<(String, Vec<Track>, usize), String> {
    let (title, entries, total) = parse_playlist(value)?;
    resolve_entries(title, entries, total, lookup)
}

fn resolve_entries(
    title: String,
    entries: Vec<ImportTrack>,
    total: usize,
    mut lookup: impl FnMut(&str, &ImportTrack) -> Result<Option<Track>, String>,
) -> Result<(String, Vec<Track>, usize), String> {
    let mut tracks = Vec::with_capacity(entries.len());
    for entry in entries {
        let mut query = format!("{} {}", entry.artists.join(" "), entry.title);
        if let Some(version) = &entry.version {
            query.push(' ');
            query.push_str(version);
        }
        if let Some(track) = lookup(&query, &entry)? {
            tracks.push(track);
        }
    }
    let skipped = total - tracks.len();
    Ok((title, tracks, skipped))
}

fn parse_playlist(value: &Value) -> Result<(String, Vec<ImportTrack>, usize), String> {
    let result = value.get("result").ok_or("Яндекс Музыка: нет result")?;
    if result.get("visibility").and_then(Value::as_str) != Some("public") {
        return Err("Плейлист Яндекс Музыки не является публичным".into());
    }
    if result.get("available").and_then(Value::as_bool) == Some(false) {
        return Err("Плейлист Яндекс Музыки недоступен".into());
    }
    let title = result
        .get("title")
        .and_then(Value::as_str)
        .filter(|title| !title.trim().is_empty())
        .ok_or("Яндекс Музыка: у плейлиста нет названия")?
        .to_owned();
    let raw_tracks = result
        .get("tracks")
        .and_then(Value::as_array)
        .ok_or("Яндекс Музыка: у плейлиста нет списка треков")?;
    let entries = raw_tracks
        .iter()
        .take(MAX_TRACKS)
        .filter_map(|item| item.get("track").unwrap_or(item).as_object())
        .filter_map(|track| {
            let title = track.get("title")?.as_str()?.trim();
            let duration_ms = track.get("durationMs")?.as_u64()?;
            if normalize(title).is_empty() || duration_ms < 5_000 {
                return None;
            }
            let artists = track
                .get("artists")?
                .as_array()?
                .iter()
                .map(|artist| {
                    let name = artist.get("name")?.as_str()?.trim();
                    (!normalize(name).is_empty()).then(|| name.to_owned())
                })
                .collect::<Option<Vec<_>>>()?;
            if artists.is_empty() {
                return None;
            }
            Some(ImportTrack {
                title: title.to_owned(),
                version: track
                    .get("version")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(ToOwned::to_owned),
                artists,
                duration_ms,
            })
        })
        .collect();
    // trackCount can include entries whose metadata is missing; pager.total
    // can include hidden/unavailable rows that the service already excluded.
    let total = result
        .get("trackCount")
        .and_then(Value::as_u64)
        .and_then(|count| usize::try_from(count).ok())
        .unwrap_or(raw_tracks.len())
        .max(raw_tracks.len());
    Ok((title, entries, total))
}

fn select_match(entry: &ImportTrack, candidates: &[Value], client_id: &str) -> Option<Track> {
    let title = entry.version.as_ref().map_or_else(
        || entry.title.clone(),
        |version| format!("{} {version}", entry.title),
    );
    let mut seen = std::collections::HashSet::new();
    let mut matches: Vec<_> = candidates
        .iter()
        .filter_map(|raw| {
            let (score, difference) = match_score(entry, &title, raw)?;
            let track = sc::parse_track(raw, client_id)
                .filter(|track| track.id > 0 && seen.insert(track.id))?;
            Some((score, difference, track))
        })
        .collect();
    matches.sort_by_key(|(score, difference, track)| {
        (std::cmp::Reverse(*score), *difference, track.id)
    });
    if let [first, second, ..] = &matches[..] {
        // Pick the closest upload for near-identical cuts. If two weakly credited
        // copies differ appreciably, require stronger evidence before choosing.
        if first.0 == second.0 && first.0 < 4 && first.1.abs_diff(second.1) > 750 {
            return None;
        }
    }
    matches.into_iter().next().map(|(_, _, track)| track)
}

fn match_score(entry: &ImportTrack, source_title: &str, raw: &Value) -> Option<(u8, u64)> {
    let diff = raw["duration"].as_u64()?.abs_diff(entry.duration_ms);
    if entry.duration_ms < 5_000
        || diff > DURATION_TOLERANCE_MS
        || raw["policy"].as_str()? != "ALLOW"
        || !raw["streamable"].as_bool()?
    {
        return None;
    }

    let raw_title = raw["title"].as_str()?;
    let (base, extra) = split_feature(source_title);
    let mut artists = entry.artists.clone();
    if let Some(extra) = extra.as_deref() {
        let normalized_extra = comparable(extra);
        if !artists
            .iter()
            .skip(1)
            .any(|a| credit_contains(&normalized_extra, a))
        {
            artists.push(extra.to_owned());
        }
    }
    // Some reposts use Artist ft. Guest 'Title' rather than a dash separator.
    // Recover this only with an explicit matching guest and a near-exact length.
    if diff <= 350
        && artists.len() > 1
        && let Some(credit) = quoted_title_credit(raw_title, &base)
        && let (lead, Some(guest)) = split_feature(credit)
        && artists_match(&artists[..1], &lead)
        && artists
            .iter()
            .skip(1)
            .any(|artist| artists_match(std::slice::from_ref(artist), &guest))
        && raw
            .pointer("/publisher_metadata/artist")
            .and_then(Value::as_str)
            .is_none_or(|publisher| {
                publisher.trim().is_empty()
                    || artists_match(&artists[..1], publisher)
                    || artists_match(&artists, publisher)
            })
    {
        return Some((1, diff));
    }
    let (candidate_base, feature) = split_feature(raw_title);
    if let Some(feature) = &feature {
        let feature = comparable(feature);
        if artists.len() < 2 || !artists.iter().skip(1).any(|a| credit_contains(&feature, a)) {
            return None;
        }
    }
    let mut credit_from_title = None;
    if !same_title(&base, &candidate_base) {
        for separator in [" - ", " – ", " — ", " | ", ": "] {
            if let Some((credit, name)) = candidate_base.split_once(separator) {
                if same_title(&base, name) {
                    credit_from_title = Some(credit);
                    break;
                }
                if same_title(&base, credit) {
                    credit_from_title = Some(name);
                    break;
                }
            }
        }
        credit_from_title?;
    }
    let publisher = raw
        .pointer("/publisher_metadata/artist")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());
    let uploader = raw
        .pointer("/user/username")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let with_feature = |credit: &str| {
        feature
            .as_ref()
            .map_or_else(|| credit.to_owned(), |guest| format!("{credit} {guest}"))
    };
    if let Some(publisher) = publisher {
        if artists_match(&artists, publisher) || artists_match(&artists, &with_feature(publisher)) {
            let score = if artists_match(&artists[..1], uploader) {
                6
            } else {
                5
            };
            return Some((score, diff));
        }
        // Publisher credit sometimes lists just the lead. Require independent
        // matching title credits before treating that as a complete match.
        if !artists_match(&artists[..1], publisher) {
            return None;
        }
    }
    if let Some(credit) = credit_from_title {
        if artists_match(&artists, &with_feature(credit)) {
            return Some((3, diff));
        }
    }
    if artists_match(&artists, &with_feature(uploader)) {
        return Some((2, diff));
    }
    None
}

fn quoted_title_credit<'a>(title: &'a str, expected: &str) -> Option<&'a str> {
    for (open, close) in [('\'', '\''), ('"', '"'), ('«', '»'), ('‘', '’')] {
        if let Some(rest) = title.trim().strip_suffix(close)
            && let Some((credit, song)) = rest.rsplit_once(open)
            && same_title(expected, song)
        {
            return Some(credit.trim());
        }
    }
    None
}

fn feature_pattern() -> &'static regex::Regex {
    static PATTERN: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    PATTERN.get_or_init(|| {
        regex::Regex::new(r"(?i)[ (\[]+(?:feat(?:uring)?\.?|ft\.?|with)\s+([^()\[\]]+?)[)\]]?\s*$")
            .unwrap()
    })
}

fn split_feature(value: &str) -> (String, Option<String>) {
    if let Some(parts) = feature_pattern().captures(value) {
        return (
            value[..parts.get(0).unwrap().start()].trim().to_owned(),
            Some(parts[1].trim().to_owned()),
        );
    }
    (value.trim().to_owned(), None)
}

fn same_title(expected: &str, candidate: &str) -> bool {
    let expected = comparable(expected);
    let candidate = comparable(candidate);
    let actual = [
        " official audio",
        " official music video",
        " official video",
        " original mix",
    ]
    .iter()
    .find_map(|suffix| candidate.strip_suffix(suffix))
    .unwrap_or(&candidate);
    !expected.is_empty() && (expected == candidate || expected == actual)
}

fn artists_match(artists: &[String], credit: &str) -> bool {
    let alias = if artists.len() == 1 && credit.trim_end().ends_with(')') {
        credit.rsplit_once('(')
    } else {
        None
    };
    let credit = comparable(credit);
    if credit.is_empty() || artists.is_empty() {
        return false;
    }
    let credits = comparable(&artists.join(" "));
    if credit == credits {
        return true;
    }
    if artists.len() == 1 {
        // Short names must be exact. Longer credited names may carry an alias
        // in parentheses or an official account suffix.
        return credits.chars().count() >= 4
            && (credit == format!("{credits} official")
                || credit == format!("{credits} music")
                || credit == format!("{credits}music"))
            || alias.is_some_and(|(main, alternate)| {
                comparable(main) == credits || comparable(alternate) == credits
            });
    }
    let mut rest = format!(" {credit} ");
    for artist in artists {
        let key = format!(" {} ", comparable(artist));
        let Some(index) = rest.find(&key) else {
            return false;
        };
        rest.replace_range(index..index + key.len(), " ");
    }
    rest.split_whitespace()
        .all(|word| matches!(word, "and" | "feat" | "ft" | "featuring" | "with"))
}

fn credit_contains(credit: &str, artist: &str) -> bool {
    let key = comparable(artist);
    !key.is_empty() && format!(" {credit} ").contains(&format!(" {key} "))
}

fn normalize(value: &str) -> String {
    value
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
        .replace('ё', "е")
}

fn comparable(value: &str) -> String {
    transliterate(&normalize(value))
}

fn transliterate(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        let lower = ch.to_lowercase().next().unwrap_or(ch);
        out.push_str(match lower {
            'а' => "a",
            'б' => "b",
            'в' => "v",
            'г' => "g",
            'д' => "d",
            'е' | 'ё' => "e",
            'ж' => "zh",
            'з' => "z",
            'и' | 'й' => "i",
            'к' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'о' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' => "u",
            'ф' => "f",
            'х' => "kh",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "shch",
            'ы' => "y",
            'э' => "e",
            'ю' => "yu",
            'я' => "ya",
            'ь' | 'ъ' => "",
            _ => {
                out.push(ch);
                continue;
            }
        });
    }
    out
}

pub(crate) fn shared_link(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|word| {
        let word = word.trim_matches(|c: char| {
            matches!(
                c,
                '<' | '>' | '(' | ')' | '"' | '\'' | '«' | '»' | ',' | ';' | '。' | '\u{feff}'
            )
        });
        if word.starts_with("spotify:playlist:") || word.starts_with("https://") {
            return Some(word.to_owned());
        }
        let host = word.split_once('/')?.0;
        (is_music_host(host)
            || is_short_host(host)
            || matches!(host, "open.spotify.com" | "spotify.link" | "spoti.fi" | "vk.ru" | "vk.com"))
        .then(|| format!("https://{word}"))
    })
}

fn is_music_host(host: &str) -> bool {
    matches!(
        host,
        "music.yandex.ru"
            | "music.yandex.com"
            | "music.yandex.by"
            | "music.yandex.kz"
            | "music.yandex.uz"
            | "music.yandex.com.tr"
    )
}
fn is_short_host(host: &str) -> bool {
    matches!(host, "clck.ru" | "ya.cc")
}

fn safe_https(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
}

fn endpoint(text: &str) -> Result<Url, String> {
    let invalid = || {
        "Нужна прямая или короткая ссылка на публичный плейлист Яндекс Музыки, не на альбом или трек.".to_owned()
    };
    let link = shared_link(text).ok_or_else(invalid)?;
    let url = Url::parse(&link).map_err(|_| invalid())?;
    if !safe_https(&url) {
        return Err(invalid());
    }
    if is_short_host(url.host_str().unwrap_or_default()) {
        let code = url.path().trim_matches('/');
        if !(2..=40).contains(&code.len()) || !code.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(invalid());
        }
        let target = resolve_short(
            url,
            is_short_host,
            |h| h == "sba.yandex.ru",
            is_music_host,
            "Яндекс Музыка",
        )?;
        return direct_endpoint(target.as_str());
    }
    direct_endpoint(&link)
}

pub(crate) fn resolve_short(
    mut url: Url,
    short: fn(&str) -> bool,
    relay: fn(&str) -> bool,
    destination: fn(&str) -> bool,
    provider: &str,
) -> Result<Url, String> {
    let invalid = || {
        format!(
            "{provider}: не удалось раскрыть короткую ссылку. Вставь прямую ссылку из адресной строки."
        )
    };
    let client = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(7))
        .build()
        .map_err(|_| invalid())?;
    for _ in 0..4 {
        if !safe_https(&url) {
            return Err(invalid());
        }
        let host = url.host_str().unwrap_or_default();
        if destination(host) {
            return Ok(url);
        }
        if !short(host) && !relay(host) {
            return Err(invalid());
        }
        let response = client
            .get(url.clone())
            .header("User-Agent", UA)
            .send()
            .map_err(|_| invalid())?;
        if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            return Err(invalid());
        }
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(invalid)?;
        url = url.join(location).map_err(|_| invalid())?;
    }
    Err(invalid())
}

fn direct_endpoint(link: &str) -> Result<Url, String> {
    let invalid = || {
        "Ссылка должна вести на публичный плейлист Яндекс Музыки. Открой плейлист и нажми «Поделиться» → «Копировать ссылку».".to_owned()
    };
    let url = Url::parse(link).map_err(|_| invalid())?;
    let raw = link
        .split(['?', '#'])
        .next()
        .and_then(|v| v.strip_prefix("https://"))
        .and_then(|v| v.split_once('/'))
        .ok_or_else(invalid)?;
    if !safe_https(&url)
        || !is_music_host(url.host_str().unwrap_or_default())
        || !raw
            .0
            .eq_ignore_ascii_case(url.host_str().unwrap_or_default())
    {
        return Err(invalid());
    }
    if !raw
        .1
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
        || raw.1.split('/').any(|part| matches!(part, "." | ".."))
    {
        return Err(invalid());
    }
    let parts: Vec<_> = raw
        .1
        .strip_suffix('/')
        .unwrap_or(raw.1)
        .split('/')
        .collect();
    let route = match parts.as_slice() {
        ["playlists" | "playlist", id] if playlist_uuid(id) => format!("/playlist/{id}"),
        ["users", owner, "playlists", id]
            if !owner.is_empty() && owner.len() <= 128 && playlist_uuid(id) =>
        {
            format!("/playlist/{id}")
        }
        ["users", owner, "playlists", kind]
            if !owner.is_empty()
                && owner.len() <= 128
                && !kind.starts_with('0')
                && kind.bytes().all(|b| b.is_ascii_digit())
                && kind.parse::<u32>().is_ok() =>
        {
            format!("/users/{owner}/playlists/{kind}")
        }
        _ => return Err(invalid()),
    };
    Url::parse(&format!("{YANDEX_API}{route}")).map_err(|_| invalid())
}

fn playlist_uuid(id: &str) -> bool {
    let uuid = id.strip_prefix("ch.").unwrap_or(id);
    uuid.len() == 36
        && uuid.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Source;

    fn candidate(artist: &str, title: &str) -> Track {
        Track {
            source: Source::Sc,
            id: 1,
            owner_id: 0,
            artist: artist.into(),
            title: title.into(),
            duration: 1, artwork: None,
            url: String::new(),
            sc: None,
        }
    }

    #[test]
    fn parses_public_playlist_entries_in_order() {
        let value = serde_json::json!({"result": {"visibility":"public", "available":true, "title":"Fixture", "tracks":[
            {"track":{"title":"First", "durationMs":200000,"artists":[{"name":"Artist"}]}},
            {"track":{"title":"Second", "durationMs":200000,"version":"Radio Edit", "artists":[{"name":"Other"}]}}
        ]}});
        let (title, tracks, _) = parse_playlist(&value).unwrap();
        assert_eq!(title, "Fixture");
        assert_eq!(tracks[0].title, "First");
        assert_eq!(tracks[1].version.as_deref(), Some("Radio Edit"));
    }

    fn yandex_track(version: Option<&str>) -> ImportTrack {
        ImportTrack {
            title: "Song".into(),
            version: version.map(str::to_owned),
            artists: vec!["Artist".into()],
            duration_ms: 200000,
        }
    }

    fn raw_candidate(
        id: i64,
        uploader: &str,
        publisher: Option<&str>,
        title: &str,
        duration: u64,
        policy: &str,
    ) -> Value {
        serde_json::json!({"id":id, "title":title, "user":{"username":uploader},
            "publisher_metadata":{"artist":publisher}, "duration":duration, "policy":policy, "streamable":true,
            "media":{"transcodings":[{"url":"https://api-v2.soundcloud.com/media/test", "snipped":false,
            "format":{"protocol":"hls", "mime_type":"audio/mp4"}}]}})
    }

    #[test]
    fn matches_publisher_over_uploader_and_rejects_previews() {
        let entry = yandex_track(None);
        let candidates = vec![
            raw_candidate(1, "Artist", None, "Song", 200000, "SNIP"),
            raw_candidate(2, "Artist", None, "Song", 210000, "ALLOW"),
            raw_candidate(3, "Artist", Some("Other"), "Song", 200000, "ALLOW"),
            raw_candidate(4, "A label", Some("ARTIST"), "song", 199950, "ALLOW"),
        ];
        assert_eq!(select_match(&entry, &candidates, "test").unwrap().id, 4);
    }

    #[test]
    fn rejects_preview_renditions_and_nonmatching_titles() {
        let entry = yandex_track(None);
        let mut snippet = raw_candidate(1, "Artist", None, "Song", 200000, "ALLOW");
        snippet["media"]["transcodings"][0]["snipped"] = Value::Bool(true);
        let cover = raw_candidate(2, "Artist", None, "Song (Cover)", 200000, "ALLOW");
        let mashup = raw_candidate(3, "Artist", None, "New Song", 200000, "ALLOW");
        assert!(select_match(&entry, &[snippet, cover, mashup], "test").is_none());
    }

    #[test]
    fn rejects_wrong_version_and_ambiguous_uploads() {
        let entry = yandex_track(Some("Radio Edit"));
        let base = raw_candidate(1, "Artist", None, "Song", 200000, "ALLOW");
        let extended = raw_candidate(2, "Artist", None, "Song (Extended Mix)", 200000, "ALLOW");
        assert!(select_match(&entry, &[base, extended], "test").is_none());
        let edit = raw_candidate(
            3,
            "Label",
            None,
            "Artist — Song (Radio Edit)",
            200000,
            "ALLOW",
        );
        assert_eq!(
            select_match(&entry, std::slice::from_ref(&edit), "test")
                .unwrap()
                .id,
            3
        );
        let another_edit = raw_candidate(
            4,
            "Someone",
            None,
            "Artist - Song [Radio Edit]",
            199000,
            "ALLOW",
        );
        assert!(select_match(&entry, &[edit, another_edit], "test").is_none());
    }

    #[test]
    fn requires_all_credited_artists_when_matching() {
        let mut entry = yandex_track(None);
        entry.artists.push("Другой".into());
        let lead_only = raw_candidate(1, "Artist", None, "Song", 200000, "ALLOW");
        let all = raw_candidate(2, "Label", Some("Artist & ДРУГОЙ"), "Song", 200000, "ALLOW");
        assert!(select_match(&entry, std::slice::from_ref(&lead_only), "test").is_none());
        assert_eq!(
            select_match(&entry, &[lead_only, all], "test").unwrap().id,
            2
        );
    }

    #[test]
    fn finds_verified_artist_alias_without_accepting_uncredited_upload() {
        let mut entry = yandex_track(None);
        entry.artists = vec!["Хелависа".into()];
        let wrong = raw_candidate(1, "Random uploader", None, "Song", 200000, "ALLOW");
        let matching = raw_candidate(2, "Хелависа (Hellawes)", None, "Song", 200100, "ALLOW");
        assert_eq!(
            select_match(&entry, &[wrong, matching], "test").unwrap().id,
            2
        );
    }

    #[test]
    fn chooses_closest_duplicate_with_same_recording_credits() {
        let entry = yandex_track(None);
        let copies = [
            raw_candidate(1, "Listener", None, "Artist - Song", 200400, "ALLOW"),
            raw_candidate(2, "Archive", None, "Artist - Song", 200045, "ALLOW"),
        ];
        assert_eq!(select_match(&entry, &copies, "test").unwrap().id, 2);
    }

    #[test]
    fn recognizes_feature_credit_in_title_and_reversed_publisher_order() {
        let mut entry = yandex_track(None);
        entry.artists.push("Guest Artist".into());
        let wrong = raw_candidate(1, "Artist", None, "Song (feat. Other)", 200000, "ALLOW");
        let matching = raw_candidate(
            2,
            "Artist",
            Some("Guest Artist, Artist"),
            "Song (feat. Guest Artist)",
            200060,
            "ALLOW",
        );
        assert_eq!(
            select_match(&entry, &[wrong, matching], "test").unwrap().id,
            2
        );
    }

    #[test]
    fn explicit_guest_and_near_exact_duration_recover_partial_yandex_credit() {
        let mut entry = yandex_track(None);
        entry
            .artists
            .extend(["Guest".into(), "Additional credit".into()]);
        let wrong = raw_candidate(
            1,
            "Uploader",
            None,
            "Artist ft. Someone 'Song'",
            200001,
            "ALLOW",
        );
        let cover = raw_candidate(
            2,
            "Uploader",
            None,
            "Artist ft. Guest 'Song' (Cover)",
            200002,
            "ALLOW",
        );
        let matching = raw_candidate(
            3,
            "Uploader",
            None,
            "Artist ft. Guest 'Song'",
            200105,
            "ALLOW",
        );
        assert_eq!(
            select_match(&entry, &[wrong, cover, matching], "test")
                .unwrap()
                .id,
            3
        );
    }

    #[test]
    fn rejects_private_unavailable_and_malformed_playlists() {
        for value in [
            serde_json::json!({"error":{"name":"playlist-not-found"}}),
            serde_json::json!({"result":{"title":"Fixture", "visibility":"private", "tracks":[]}}),
            serde_json::json!({"result":{"title":"Fixture", "visibility":"public", "available":false, "tracks":[]}}),
            serde_json::json!({"result":{"title":"Fixture", "visibility":"public"}}),
        ] {
            assert!(parse_playlist(&value).is_err());
        }
    }

    #[test]
    fn skips_entries_without_enough_metadata_to_match() {
        let value = serde_json::json!({"result": {"visibility":"public", "title":"Fixture", "tracks":[
            {"track":{"title":"First", "artists":[{"name":"Artist"}]}},
            {"track":{"title":"Second", "durationMs":180000,"artists":[{"name":"Artist"},{"id":123}]}},
            {"track":{"title":"Third", "durationMs":200000,"artists":[{"name":"Artist"}]}}
        ]}});
        let (_, tracks, skipped) = resolve_playlist(&value, |query, _| {
            assert_eq!(query, "Artist Third");
            Ok(None)
        })
        .unwrap();
        assert!(tracks.is_empty());
        assert_eq!(skipped, 3);
    }

    #[test]
    fn bounds_searches_and_counts_entries_beyond_the_cap() {
        let row = serde_json::json!({"track":{"title":"Song", "durationMs":200000,"artists":[{"name":"Artist"}]}});
        let value = serde_json::json!({"result": {"visibility":"public", "title":"Fixture", "tracks":vec![row; MAX_TRACKS + 3]}});
        let mut searches = 0;
        let (_, matched, skipped) = resolve_playlist(&value, |_, _| {
            searches += 1;
            Ok(Some(candidate("Artist", "Song")))
        })
        .unwrap();
        assert_eq!(searches, MAX_TRACKS);
        assert_eq!(matched.len(), MAX_TRACKS);
        assert_eq!(skipped, 3);
    }

    #[test]
    fn resolver_counts_unavailable_entries_and_propagates_search_failure() {
        let value = serde_json::json!({"result": {"visibility":"public", "title":"Fixture", "trackCount":5, "tracks":[
            {"track":{"title":"First", "durationMs":200000,"artists":[{"name":"Artist"}]}},
            {"track":null},
            {"track":{"title":"Not returned", "durationMs":200000,"artists":[{"name":"Artist"}]}},
            {"track":{"title":"First", "durationMs":200000,"artists":[{"name":"Artist"}]}}
        ]}});
        let mut queries = Vec::new();
        let (title, matched, skipped) = resolve_playlist(&value, |query, _| {
            queries.push(query.to_owned());
            Ok(if query.contains("First") {
                Some(candidate("Artist", "First"))
            } else {
                None
            })
        })
        .unwrap();
        assert_eq!(title, "Fixture");
        assert_eq!(
            queries,
            ["Artist First", "Artist Not returned", "Artist First"]
        );
        assert_eq!(
            matched.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["First", "First"]
        );
        assert_eq!(skipped, 3);
        assert_eq!(
            resolve_playlist(&value, |_, _| Err("SoundCloud unavailable".into())).unwrap_err(),
            "SoundCloud unavailable"
        );
    }

    #[test]
    fn accepts_copied_share_text_without_scheme() {
        let url = endpoint("Поделиться плейлистом: music.yandex.ru/playlist/2042ead9-189e-094a-b8d9-d6c8cd0ba35c?utm_source=share").unwrap();
        assert_eq!(url.path(), "/playlist/2042ead9-189e-094a-b8d9-d6c8cd0ba35c");
    }

    #[test]
    fn builds_only_verified_api_routes() {
        let uuid = "2042ead9-189e-094a-b8d9-d6c8cd0ba35c";
        for (link, path) in [
            (
                format!("https://music.yandex.ru/playlists/{uuid}?utm_source=share#tracks"),
                format!("/playlist/{uuid}"),
            ),
            (
                format!("https://music.yandex.by/playlists/ch.{uuid}/"),
                format!("/playlist/ch.{uuid}"),
            ),
            (
                format!("https://music.yandex.ru/users/music.partners/playlists/{uuid}"),
                format!("/playlist/{uuid}"),
            ),
            (
                " https://music.yandex.kz/users/music.partners/playlists/1245/ ".into(),
                "/users/music.partners/playlists/1245".into(),
            ),
        ] {
            assert_eq!(
                endpoint(&link).unwrap().as_str(),
                format!("https://api.music.yandex.ru{path}")
            );
        }
        for link in [
            "https://music.yandex.ru.evil.test/playlists/",
            "https://music.yandex.ru@localhost/",
            "https://user@music.yandex.ru/users/alice/playlists/123",
            "https://music.yandex.ru:444/users/alice/playlists/123",
            "https://music.yandex.ru/users/%2Falice/playlists/1",
            "https://music.yandex.ru/users/alice/../alice/playlists/1",
            "https://music.yandex.ru/users/alice/playlists/001",
            "https://music.yandex.ru/users/alice/playlists/1/extra",
            "https://music.yandex.ru/users/alice/playlists/0",
            "https://music.yandex.ru/album/1",
        ] {
            assert!(endpoint(link).is_err(), "accepted {link}");
        }
    }
}
