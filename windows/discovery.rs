//! SoundCloud discovery for public playlists and an uploader's tracks.

use crate::sc::{ScClient, parse_track, urlencode};
use crate::track::Track;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const API: &str = "https://api-v2.soundcloud.com";
const SEARCH_LIMIT: usize = 20;
const HYDRATE_LIMIT: usize = 50;
const AUTHOR_PAGE_SIZE: usize = 50;
const AUTHOR_MAX_REQUESTS: usize = 6;
const AUTHOR_TRACK_LIMIT: usize = 100;

#[derive(Clone, Debug)]
pub struct PlaylistSummary {
    pub id: i64,
    pub title: String,
    pub author: String,
    pub count: usize,
    pub artwork: Option<String>,
}

/// A discovery page with tracks in display/playback order.
#[derive(Clone, Debug)]
pub struct RemotePage {
    pub title: String,
    pub subtitle: String,
    pub tracks: Vec<Track>,
    pub artwork: Option<String>,
}

/// Search public playlists without hydrating their tracks.
pub fn search_playlists(sc: &mut ScClient, query: &str) -> Result<Vec<PlaylistSummary>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let query = urlencode(query);
    let response = get(
        sc,
        "/search/playlists",
        &format!("&q={query}&limit={SEARCH_LIMIT}"),
    )?;
    parse_playlist_search(&response)
}

fn get(sc: &mut ScClient, path: &str, query: &str) -> Result<Value, String> {
    let client_id = urlencode(&sc.client_id);
    sc.get_json_with_refresh(&format!(
        "{API}{path}?client_id={client_id}&app_locale=en{query}"
    ))
    .map_err(|error| {
        // The HTTP helper may include the request URL in network/JSON errors.
        if error.contains("client_id=") {
            format!("SoundCloud: не удалось загрузить {path}")
        } else {
            error
        }
    })
}

fn parse_playlist_search(response: &Value) -> Result<Vec<PlaylistSummary>, String> {
    Ok(collection(response)?
        .iter()
        .filter_map(parse_summary)
        .collect())
}

fn collection(response: &Value) -> Result<&[Value], String> {
    response
        .get("collection")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| "SoundCloud: в ответе нет списка результатов".to_owned())
}

fn parse_summary(value: &Value) -> Option<PlaylistSummary> {
    if !is_public(value) {
        return None;
    }
    let count = value
        .get("track_count")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .or_else(|| value.get("tracks").and_then(Value::as_array).map(Vec::len))
        .unwrap_or_default();
    Some(PlaylistSummary {
        id: positive_id(value.get("id"))?,
        title: name(value.get("title"))?.to_owned(),
        author: uploader_name(value).unwrap_or("?").to_owned(),
        count,
        artwork: value["artwork_url"].as_str().and_then(crate::artwork::public_url),
    })
}

fn is_public(value: &Value) -> bool {
    // Responses sometimes omit visibility fields, notably playlist track stubs.
    value.get("public").and_then(Value::as_bool) != Some(false)
        && value
            .get("sharing")
            .and_then(Value::as_str)
            .is_none_or(|s| s == "public")
}

fn positive_id(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_i64).filter(|&id| id > 0)
}

fn name(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn uploader_name(value: &Value) -> Option<&str> {
    name(value.pointer("/user/username"))
}

/// Load a public playlist's playable tracks in playlist order, retaining duplicates.
/// Tracks omitted by SoundCloud or unsupported by the player are skipped.
pub fn load_playlist(sc: &mut ScClient, id: i64) -> Result<RemotePage, String> {
    if id <= 0 {
        return Err("SoundCloud: неверный ID плейлиста".to_owned());
    }
    let response = get(sc, &format!("/playlists/{id}"), "")?;
    let detail = hydrate_playlist(response, id, |ids| {
        let ids = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        get(sc, "/tracks", &format!("&ids={ids}"))
    })?;
    Ok(detail.into_page(&sc.client_id))
}

struct PlaylistDetail {
    summary: PlaylistSummary,
    order: Vec<i64>,
    tracks_by_id: HashMap<i64, Value>,
}

impl PlaylistDetail {
    fn into_page(self, client_id: &str) -> RemotePage {
        RemotePage {
            title: self.summary.title,
            subtitle: self.summary.author,
            artwork: self.summary.artwork,
            tracks: self
                .order
                .iter()
                .filter_map(|id| self.tracks_by_id.get(id))
                .filter_map(|value| parse_discovery_track(value, client_id))
                .collect(),
        }
    }
}

fn hydrate_playlist(
    mut response: Value,
    id: i64,
    mut fetch_batch: impl FnMut(&[i64]) -> Result<Value, String>,
) -> Result<PlaylistDetail, String> {
    let summary = parse_summary(&response)
        .filter(|summary| summary.id == id)
        .ok_or_else(|| "SoundCloud: публичный плейлист не найден".to_owned())?;
    let Some(Value::Array(entries)) = response.get_mut("tracks").map(Value::take) else {
        return Err("SoundCloud: в ответе нет треков плейлиста".to_owned());
    };

    let mut order = Vec::with_capacity(entries.len());
    let mut tracks_by_id = HashMap::new();
    for entry in entries {
        let Some(track_id) = positive_id(entry.get("id")).filter(|_| is_public(&entry)) else {
            continue;
        };
        order.push(track_id);
        // The detail endpoint includes complete objects followed by ID-only stubs.
        if entry
            .pointer("/media/transcodings")
            .is_some_and(Value::is_array)
        {
            tracks_by_id.entry(track_id).or_insert(entry);
        }
    }

    let mut seen = HashSet::new();
    let missing: Vec<i64> = order
        .iter()
        .copied()
        .filter(|id| !tracks_by_id.contains_key(id) && seen.insert(*id))
        .collect();
    for ids in missing.chunks(HYDRATE_LIMIT) {
        let Value::Array(batch) = fetch_batch(ids)? else {
            return Err("SoundCloud: неверный ответ при загрузке треков плейлиста".to_owned());
        };
        // /tracks?ids=... is not guaranteed to return results in the requested order.
        for track in batch {
            if let Some(track_id) = positive_id(track.get("id")).filter(|id| ids.contains(id)) {
                tracks_by_id.entry(track_id).or_insert(track);
            }
        }
    }
    Ok(PlaylistDetail {
        summary,
        order,
        tracks_by_id,
    })
}

fn parse_discovery_track(value: &Value, client_id: &str) -> Option<Track> {
    positive_id(value.get("id")).filter(|_| is_public(value))?;
    let mut track = parse_track(value, client_id)?;
    track.owner_id = uploader_id(value).unwrap_or_default();
    Some(track)
}

fn uploader_id(value: &Value) -> Option<i64> {
    positive_id(value.pointer("/user/id")).or_else(|| positive_id(value.get("user_id")))
}

/// Load up to 100 playable public uploads. Legacy tracks with no owner are
/// resolved via `/tracks/{id}`. At most six upload pages are fetched.
pub fn load_author(sc: &mut ScClient, track: &Track) -> Result<RemotePage, String> {
    let (author_id, author_name) = resolve_author(track, |track_id| {
        get(sc, &format!("/tracks/{track_id}"), "")
    })?;
    let mut tracks = Vec::new();
    let mut seen = HashSet::new();
    let mut offset = None;
    let mut visited_offsets = HashSet::new();
    for _ in 0..AUTHOR_MAX_REQUESTS {
        let query = offset
            .as_deref()
            .map(|value| format!("&offset={}", urlencode(value)))
            .unwrap_or_default();
        let page = get(
            sc,
            &format!("/users/{author_id}/tracks"),
            &format!("&limit={AUTHOR_PAGE_SIZE}{query}"),
        )?;
        append_author_tracks(&page, author_id, &sc.client_id, &mut tracks, &mut seen)?;
        offset = author_offset(&page, author_id);
        if tracks.len() >= AUTHOR_TRACK_LIMIT
            || !offset
                .as_ref()
                .is_some_and(|next| visited_offsets.insert(next.clone()))
        {
            break;
        }
    }
    tracks.truncate(AUTHOR_TRACK_LIMIT);
    Ok(RemotePage {
        title: author_name,
        subtitle: format!("SoundCloud • Треков: {}", tracks.len()),
        artwork: None,
        tracks,
    })
}

fn resolve_author(
    track: &Track,
    mut fetch_legacy: impl FnMut(i64) -> Result<Value, String>,
) -> Result<(i64, String), String> {
    if track.owner_id > 0 {
        return Ok((track.owner_id, track.artist.clone()));
    }
    if track.id <= 0 {
        return Err("SoundCloud: неверный ID трека".to_owned());
    }
    let value = fetch_legacy(track.id)?;
    if positive_id(value.get("id")) != Some(track.id) {
        return Err("SoundCloud: трек не найден".to_owned());
    }
    let id = uploader_id(&value).ok_or_else(|| "SoundCloud: у трека нет автора".to_owned())?;
    let author = uploader_name(&value).unwrap_or(&track.artist).to_owned();
    Ok((id, author))
}

fn append_author_tracks(
    response: &Value,
    author_id: i64,
    client_id: &str,
    tracks: &mut Vec<Track>,
    seen: &mut HashSet<i64>,
) -> Result<(), String> {
    for value in collection(response)? {
        if let Some(track) = parse_discovery_track(value, client_id) {
            if track.owner_id == author_id && seen.insert(track.id) {
                tracks.push(track);
            }
        }
    }
    Ok(())
}

fn author_offset(response: &Value, author_id: i64) -> Option<String> {
    let next = response.get("next_href")?.as_str()?;
    let parsed = reqwest::Url::parse(next).ok()?;
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("api-v2.soundcloud.com")
        || parsed.path() != format!("/users/{author_id}/tracks")
    {
        return None;
    }
    parsed
        .query_pairs()
        .find(|(key, value)| key == "offset" && !value.is_empty())
        .map(|(_, value)| value.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn search_summaries_only_include_public_playlists() {
        let response = json!({"collection": [
            {"id": 42, "title": "Mix", "public": true, "sharing": "public",
             "user": {"username": "DJ"}, "track_count": 15, "tracks": [{"id": 1}]},
            {"id": 51, "title": "Private", "sharing": "private"},
            {"id": 52, "title": "Unlisted", "public": false},
            {"id": 0, "title": "Broken"},
            {"id": 53, "title": "Fallback", "tracks": [{"id": 2}, {"id": 3}]}
        ]});
        let summaries = parse_playlist_search(&response).unwrap();
        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries[0].id, 42);
        assert_eq!(summaries[0].title, "Mix");
        assert_eq!(summaries[0].author, "DJ");
        assert_eq!(summaries[0].count, 15);
        assert_eq!(summaries[1].count, 2);
        assert!(parse_playlist_search(&json!({"collection": null})).is_err());
    }

    #[test]
    fn playlist_hydration_keeps_order_and_duplicates() {
        let response = json!({"id": 42, "title": "Mix", "user": {"username": "DJ"}, "tracks": [
            {"id": 20}, playable(10, 1), {"id": 30}, {"id": 20},
            {"id": 40}, {"id": 50, "sharing": "private"},
        ]});
        let page = hydrate_playlist(response, 42, |ids| {
            assert_eq!(ids, &[20, 30, 40]);
            Ok(json!([{"id": 30, "media": {"transcodings": []}}, playable(20, 2)]))
        })
        .unwrap()
        .into_page("client");
        assert_eq!((page.title.as_str(), page.subtitle.as_str()), ("Mix", "DJ"));
        assert_eq!(
            page.tracks.iter().map(|t| t.id).collect::<Vec<_>>(),
            [20, 10, 20]
        );
        assert_eq!(page.tracks[0].owner_id, 2);
    }

    #[test]
    fn playlist_hydration_batches_stubs_and_rejects_malformed_responses() {
        let entries: Vec<_> = (1..=51).map(|id| json!({"id": id})).collect();
        let response = json!({"id": 42, "title": "Mix", "tracks": entries});
        let mut sizes = Vec::new();
        let result = hydrate_playlist(response, 42, |ids| {
            sizes.push(ids.len());
            if ids == [51] {
                Ok(json!({"collection": []}))
            } else {
                Ok(json!([]))
            }
        });
        assert_eq!(sizes, [50, 1]);
        assert!(result.is_err());
    }

    #[test]
    fn private_playlists_are_not_hydrated() {
        let response = json!({"id": 42, "title": "Private", "public": false,
            "tracks": [{"id": 51}]});
        assert!(hydrate_playlist(response, 42, |_| panic!("unexpected track lookup")).is_err());
    }

    fn playable(id: i64, user_id: i64) -> Value {
        json!({"id": id, "duration": 60_000, "user_id": user_id, "title": "Track",
            "media": {"transcodings": [{"url": "https://example.com/media",
                "format": {"protocol": "hls", "mime_type": "audio/mp4"}}]}})
    }

    #[test]
    fn author_resolution_uses_stored_id_or_fetches_legacy_track() {
        let mut track = parse_discovery_track(&playable(10, 20), "client").unwrap();
        assert_eq!(
            resolve_author(&track, |_| panic!("unexpected legacy lookup")).unwrap(),
            (20, "?".into())
        );
        track.owner_id = 0;
        let (id, title) = resolve_author(&track, |track_id| {
            assert_eq!(track_id, 10);
            // Even an unplayable track's metadata can identify its uploader.
            Ok(json!({"id": 10, "user": {"id": null, "username": "DJ"}, "user_id": 30}))
        })
        .unwrap();
        assert_eq!((id, title), (30, "DJ".into()));
        assert!(resolve_author(&track, |_| Ok(json!({"id": 10}))).is_err());
        assert!(resolve_author(&track, |_| Ok(json!({"id": 11, "user_id": 30}))).is_err());
    }

    #[test]
    fn author_parser_keeps_playable_uploads_in_page_order() {
        let mut other = playable(100, 2);
        other["public"] = json!(false);
        let response = json!({"collection": [playable(2, 20), other, playable(3, 20),
            playable(4, 90), {"id": 7, "user_id": 20}, playable(2, 20)]});
        let mut tracks = Vec::new();
        let mut seen = HashSet::new();
        append_author_tracks(&response, 20, "client", &mut tracks, &mut seen).unwrap();
        assert_eq!(tracks.iter().map(|t| t.id).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn author_cursor_uses_only_offset_from_expected_endpoint() {
        let cursor = json!({"next_href": "https://api-v2.soundcloud.com/users/20/tracks?offset=foo%2Cbar&client_id=ignore"});
        assert_eq!(author_offset(&cursor, 20).as_deref(), Some("foo,bar"));
        assert_eq!(author_offset(&cursor, 21), None);
        assert_eq!(
            author_offset(
                &json!({"next_href": "https://example.com/users/20/tracks?offset=1"}),
                20
            ),
            None
        );
    }
}
