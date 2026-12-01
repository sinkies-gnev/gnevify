//! Portable gnevify playlists, with only public track IDs and display metadata.

use crate::Playlist;
use crate::track::{Source, Track};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

const FORMAT: &str = "gnevify-playlist";
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Document {
    format: String,
    version: u32,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    artwork: Option<String>,
    tracks: Vec<PublicTrack>,
}

#[derive(Serialize, Deserialize)]
struct PublicTrack {
    id: i64,
    artist: String,
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    artwork: Option<String>,
    duration: u32,
}

pub fn write(path: &Path, playlist: &Playlist) -> Result<(), String> {
    let document = Document {
        format: FORMAT.to_owned(),
        version: 1,
        name: playlist.name.clone(),
        artwork: playlist.artwork.as_deref().and_then(crate::artwork::public_url),
        tracks: playlist.tracks.iter().map(|track| PublicTrack {
            id: track.id,
            artist: track.artist.clone(),
            title: track.title.clone(),
            artwork: track.artwork.as_deref().and_then(crate::artwork::public_url),
            duration: track.duration,
        }).collect(),
    };
    let bytes = serde_json::to_vec_pretty(&document).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES { return Err("Файл плейлиста слишком большой".into()); }
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

pub fn read(path: &Path) -> Result<Playlist, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(|e| e.to_string())?.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES { return Err("Файл плейлиста слишком большой".into()); }
    decode(&bytes)
}

fn decode(bytes: &[u8]) -> Result<Playlist, String> {
    let doc: Document = serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
        .map_err(|_| "Не удалось прочитать JSON-плейлист gnevify".to_string())?;
    if doc.format != FORMAT || doc.version != 1 { return Err("Версия формата плейлиста не поддерживается".into()); }
    let name = doc.name.trim().chars().take(90).collect::<String>();
    if name.is_empty() { return Err("У плейлиста нет названия".into()); }
    let mut seen = HashSet::new();
    let mut tracks = Vec::new();
    for track in doc.tracks {
        if track.id <= 0 || track.title.trim().is_empty() { return Err("В плейлисте есть некорректный трек".into()); }
        if seen.insert(track.id) {
            tracks.push(Track {
                source: Source::Sc, id: track.id, owner_id: 0,
                artist: track.artist, title: track.title, duration: track.duration, artwork: track.artwork.as_deref().and_then(crate::artwork::public_url),
                url: String::new(), sc: None,
            });
        }
    }
    Ok(Playlist { id: 0, name, artwork: doc.artwork.as_deref().and_then(crate::artwork::public_url), tracks })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_track_order_and_excludes_stream_credentials() {
        let path = std::env::temp_dir().join(format!("gnevify-playlist-test-{}.json", std::process::id()));
        let data = br#"{"format":"gnevify-playlist","version":1,"name":"Test","tracks":[
            {"id":3,"artist":"A","title":"One","duration":60},
            {"id":1,"artist":"B","title":"Two","duration":90},
            {"id":3,"artist":"A","title":"One","duration":60}]}"#;
        let mut original = decode(data).unwrap();
        original.artwork = Some("https://i1.sndcdn.com/playlist-t300x300.jpg".into());
        original.tracks[0].artwork = Some("https://i1.sndcdn.com/track-t300x300.jpg".into());
        original.tracks[1].artwork = Some("https://other.example/not-public.jpg".into());
        original.tracks[0].url = "test-stream".into();
        original.tracks[0].sc = Some(crate::track::ScMeta { transcoding_url: "test-stream".into(), progressive: false, track_authorization: Some("test-auth".into()), client_id: "test-client".into() });
        write(&path, &original).unwrap();
        let output = std::fs::read_to_string(&path).unwrap();
        let imported = read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(imported.name, "Test");
        assert_eq!(imported.artwork, original.artwork);
        assert_eq!(imported.tracks[0].artwork, original.tracks[0].artwork);
        assert!(imported.tracks[1].artwork.is_none());
        assert_eq!(imported.tracks.iter().map(|t| t.id).collect::<Vec<_>>(), [3,1]);
        assert!(!output.contains("test-stream") && !output.contains("test-auth") && !output.contains("test-client"));
        assert!(imported.tracks.iter().all(|t| t.sc.is_none()));
    }
}
