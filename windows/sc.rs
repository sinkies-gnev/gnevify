//! Клиент SoundCloud через api-v2 (неофициальный, но рабочий).
//!
//! Основной сайт soundcloud.com в РФ заблокирован, но API-хосты
//! (api-v2.soundcloud.com) и CDN (playback.media-streaming.soundcloud.cloud)
//! доступны. client_id добывается из веб-архива, если встроенный протух.

use crate::player::PlayerEvent;
use crate::track::{ScMeta, Source, Track};
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::Duration;

pub const DEFAULT_CLIENT_ID: &str = match option_env!("GNEVIFY_SC_CLIENT_ID") {
    Some(value) => value,
    None => "",
};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub struct ScClient {
    pub http: reqwest::blocking::Client,
    pub client_id: String,
}

impl ScClient {
    pub fn new(http: reqwest::blocking::Client, client_id: String) -> Self {
        Self { http, client_id }
    }

    fn get_json(&self, url: &str) -> Result<Value, String> {
        let resp = self
            .http
            .get(url)
            .header("User-Agent", UA)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(25))
            .send()
            .map_err(|e| format!("сеть: {}", e.without_url()))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        resp.json::<Value>()
            .map_err(|e| format!("ответ не JSON: {}", e.without_url()))
    }

    /// GET с автообновлением client_id при 401/403 и одним повтором.
    pub(crate) fn get_json_with_refresh(&mut self, url: &str) -> Result<Value, String> {
        match self.get_json(url) {
            Ok(v) => Ok(v),
            Err(e) if e.contains("HTTP 401") || e.contains("HTTP 403") => {
                let new_id = refresh_client_id(&self.http)?;
                self.client_id = new_id;
                let url2 = url_reclient(url, &self.client_id);
                self.get_json(&url2).map_err(|_| {
                    "SoundCloud отклонил ключ даже после обновления. Вставьте свежий client_id в настройках".to_string()
                })
            }
            Err(e) => Err(e),
        }
    }

    /// Поиск треков.
    pub fn search(&mut self, q: &str, limit: u32) -> Result<Vec<Track>, String> {
        if q.trim().is_empty() {
            return Ok(vec![]);
        }
        let enc = urlencode(q.trim());
        let url = format!(
            "https://api-v2.soundcloud.com/search/tracks?q={}&limit={}&client_id={}&app_locale=en",
            enc, limit, self.client_id
        );
        let v = self.get_json_with_refresh(&url)?;
        let cid = self.client_id.clone();
        Ok(parse_tracks(&v, &cid))
    }

    pub(crate) fn discovery_metadata(&self, id: i64, similar: bool) -> Result<Value, String> {
        let path = if similar {
            format!("/tracks/{id}/related?limit=36&")
        } else {
            format!("/tracks/{id}?")
        };
        self.http
            .get(format!(
                "https://api-v2.soundcloud.com{path}client_id={}&app_locale=en",
                urlencode(&self.client_id)
            ))
            .header("User-Agent", UA)
            .timeout(Duration::from_secs(6))
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json())
            .map_err(|e| format!("SoundCloud: {}", e.without_url()))
    }

    pub fn related(&self, id: i64, limit: u32) -> Result<Vec<Track>, String> {
        let url = format!(
            "https://api-v2.soundcloud.com/tracks/{id}/related?limit={limit}&client_id={}&app_locale=en",
            self.client_id
        );
        self.wave_tracks(&url)
    }

    pub fn search_for_wave(&self, artist: &str, limit: u32) -> Result<Vec<Track>, String> {
        let url = format!(
            "https://api-v2.soundcloud.com/search/tracks?q={}&limit={limit}&client_id={}&app_locale=en",
            urlencode(artist),
            self.client_id
        );
        self.wave_tracks(&url)
    }

    fn wave_tracks(&self, url: &str) -> Result<Vec<Track>, String> {
        let response: Value = self
            .http
            .get(url)
            .header("User-Agent", UA)
            .timeout(Duration::from_secs(5))
            .send()
            .and_then(|response| response.error_for_status())
            .and_then(|response| response.json())
            .map_err(|error| error.without_url().to_string())?;
        Ok(parse_tracks(&response, &self.client_id))
    }

    /// Топ-чарт — «волна» для SoundCloud.
    pub fn charts(&mut self, limit: u32) -> Result<Vec<Track>, String> {
        let url = format!(
            "https://api-v2.soundcloud.com/charts?kind=trending&genre=soundcloud%3Agenres%3Aall-music&limit={}&client_id={}&app_locale=en",
            limit, self.client_id
        );
        let v = self.get_json_with_refresh(&url)?;
        let cid = self.client_id.clone();
        let arr = match v.get("collection").and_then(|c| c.as_array()) {
            Some(a) => a,
            None => return Ok(vec![]),
        };
        let mut out = Vec::new();
        for entry in arr {
            if let Some(t) = entry.get("track") {
                if let Some(track) = parse_track(t, &cid) {
                    out.push(track);
                }
            }
        }
        Ok(out)
    }
}

/// Заменяет client_id=... в URL на новый.
fn url_reclient(url: &str, new_id: &str) -> String {
    if let Some(pos) = url.find("client_id=") {
        let rest = &url[pos + "client_id=".len()..];
        let end = rest.find('&').unwrap_or(rest.len());
        format!(
            "{}{}{}",
            &url[..pos + "client_id=".len()],
            new_id,
            &rest[end..]
        )
    } else {
        url.to_string()
    }
}

fn parse_tracks(resp: &Value, client_id: &str) -> Vec<Track> {
    let arr = match resp.get("collection").and_then(|v| v.as_array()) {
        Some(a) => a,
        None => return vec![],
    };
    let mut out = Vec::new();
    for it in arr {
        if let Some(t) = parse_track(it, client_id) {
            out.push(t);
        }
    }
    out
}

/// Разбор одного объекта трека SoundCloud.
pub fn parse_track(it: &Value, client_id: &str) -> Option<Track> {
    if matches!(it["policy"].as_str(), Some("BLOCK" | "SNIP"))
        || it["streamable"].as_bool() == Some(false)
    {
        return None;
    }
    let renditions = it.pointer("/media/transcodings")?.as_array()?;
    let (transcoding_url, progressive) = renditions
        .iter()
        .filter_map(|r| {
            if r["snipped"].as_bool() == Some(true) {
                return None;
            }
            let protocol = r.pointer("/format/protocol")?.as_str()?;
            let mime = r.pointer("/format/mime_type")?.as_str()?;
            let url = r["url"].as_str()?;
            match protocol {
                "hls" if mime.starts_with("audio/mp4") => Some((0, url, false)),
                "progressive" if mime.starts_with("audio/mpeg") => Some((1, url, true)),
                _ => None,
            }
        })
        .min_by_key(|&(priority, _, _)| priority)
        .map(|(_, url, progressive)| (url.to_owned(), progressive))?;
    let duration_ms = it.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
    if duration_ms < 5000 {
        return None;
    }
    Some(Track {
        source: Source::Sc,
        id: it.get("id").and_then(|v| v.as_i64()).unwrap_or(0),
        owner_id: it
            .pointer("/user/id")
            .or_else(|| it.get("user_id"))
            .and_then(Value::as_i64)
            .unwrap_or_default(),
        artist: it
            .pointer("/user/username")
            .and_then(|v| v.as_str())
            .unwrap_or("?")
            .to_string(),
        title: it
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("?")
            .to_string(),
        duration: (duration_ms / 1000) as u32,
        url: String::new(),
        sc: Some(ScMeta {
            transcoding_url,
            progressive,
            track_authorization: it
                .get("track_authorization")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            client_id: client_id.to_string(),
        }),
    })
}

/// Свежие данные SC-трека по id (transcoding-ссылки протухают).
pub fn refresh_track(
    http: &reqwest::blocking::Client,
    client_id: &str,
    track_id: i64,
) -> Result<Track, String> {
    let url = format!(
        "https://api-v2.soundcloud.com/tracks/{}?client_id={}&app_locale=en",
        track_id, client_id
    );
    let v: Value = match http
        .get(&url)
        .header("User-Agent", UA)
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(25))
        .send()
        .map_err(|e| format!("сеть: {}", e.without_url()))?
        .error_for_status()
        .map_err(|e| format!("{}", e))?
        .json()
    {
        Ok(v) => v,
        Err(e) => return Err(format!("{}", e)),
    };
    let cid = if v.get("id").is_some() {
        client_id.to_string()
    } else {
        return Err("трек недоступен".into());
    };
    parse_track(&v, &cid).ok_or_else(|| "нет подходящего потока".to_string())
}

/// Обновление client_id: свежий снимок soundcloud.com из веб-архива.
pub fn refresh_client_id(http: &reqwest::blocking::Client) -> Result<String, String> {
    let resp: Value = http
        .get("https://archive.org/wayback/available?url=soundcloud.com")
        .header("User-Agent", UA)
        .timeout(Duration::from_secs(25))
        .send()
        .map_err(|e| format!("архив недоступен: {}", e))?
        .json()
        .map_err(|e| format!("архив: {}", e))?;
    let snap = resp
        .pointer("/archived_snapshots/closest/url")
        .and_then(|v| v.as_str())
        .ok_or("в архиве нет снимка soundcloud.com")?;
    let html = http
        .get(snap)
        .header("User-Agent", UA)
        .timeout(Duration::from_secs(60))
        .send()
        .map_err(|e| format!("снимок не открылся: {}", e))?
        .text()
        .map_err(|e| format!("снимок: {}", e))?;
    extract_client_id_from_html(&html).ok_or_else(|| "client_id не найден в снимке".to_string())
}

/// Ищет apiClient -> id в __sc_hydration страницы.
pub fn extract_client_id_from_html(html: &str) -> Option<String> {
    let pos = html.find("\"apiClient\"")?;
    let window = &html[pos..(pos + 400).min(html.len())];
    let id_pos = window.find("\"id\"")?;
    let rest = &window[id_pos + 4..];
    let rest = rest.trim_start().trim_start_matches(':').trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let end = rest[1..].find('"')?;
    let id = &rest[1..1 + end];
    if id.len() < 20 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(id.to_string())
}

// ---------- скачивание HLS-потока ----------

/// Скачивает HLS-поток SoundCloud в один файл fMP4 (init + сегменты).
pub fn download_track(
    http: &reqwest::blocking::Client,
    track: &Track,
    path: &Path,
    tx: &Sender<PlayerEvent>,
) -> Result<(), String> {
    let meta = track.sc.as_ref().ok_or("нет данных SoundCloud")?;
    // 1. резолвим transcoding -> url плейлиста
    let mut turl = format!("{}?client_id={}", meta.transcoding_url, meta.client_id);
    if let Some(ta) = &meta.track_authorization {
        turl.push_str("&track_authorization=");
        turl.push_str(ta);
    }
    let stream: Value = http
        .get(&turl)
        .header("User-Agent", UA)
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(25))
        .send()
        .map_err(|e| format!("поток: {}", e.without_url()))?
        .json()
        .map_err(|e| format!("поток: не JSON: {}", e))?;
    let mut playlist_url = stream
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or("в ответе нет url плейлиста")?
        .to_string();

    if meta.progressive {
        let mut response = http
            .get(&playlist_url)
            .header("User-Agent", UA)
            .timeout(Duration::from_secs(60))
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("MP3: {}", e.without_url()))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let part = path.with_extension("part");
        let result = (|| -> Result<(), String> {
            const MAX_MP3: u64 = 256 * 1024 * 1024;
            let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
            let mut limited = std::io::Read::take(&mut response, MAX_MP3 + 1);
            let bytes = std::io::copy(&mut limited, &mut file).map_err(|e| e.to_string())?;
            drop(file);
            if !(4096..=MAX_MP3).contains(&bytes) {
                return Err("Получен MP3 неожиданного размера".into());
            }
            // Keep the same cache layout. Symphonia probes the bytes for both formats.
            crate::symph::SymphoniaSource::new(
                std::fs::File::open(&part).map_err(|e| e.to_string())?,
            )?;
            std::fs::rename(&part, path).map_err(|e| e.to_string())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        result?;
        let _ = tx.send(PlayerEvent::Ready(path.to_path_buf()));
        return Ok(());
    }

    // 2. получаем плейлист (может быть мастер — тогда спускаемся на вариант)
    let mut m3u8 = fetch_text(http, &playlist_url)?;
    if m3u8.contains("#EXT-X-STREAM-INF") {
        let variant = m3u8
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
            .next()
            .ok_or("мастер-плейлист пуст")?;
        playlist_url = absolutize(&playlist_url, variant);
        m3u8 = fetch_text(http, &playlist_url)?;
    }

    // 3. парсим init-сегмент и список сегментов
    let mut init_url: Option<String> = None;
    for line in m3u8.lines() {
        if let Some(rest) = line.strip_prefix("#EXT-X-MAP:URI=") {
            let u = rest.trim().trim_matches('"');
            init_url = Some(absolutize(&playlist_url, u));
        }
    }
    let segments: Vec<String> = m3u8
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|l| absolutize(&playlist_url, l))
        .collect();
    if segments.is_empty() {
        return Err("плейлист без сегментов".into());
    }

    // 4. скачиваем всё подряд в один файл
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let part = path.with_extension("part");
    let mut file = std::fs::File::create(&part).map_err(|e| format!("{}", e))?;
    let total = segments.len() + usize::from(init_url.is_some());
    let mut done = 0usize;
    let mut bytes = 0u64;
    if let Some(iu) = &init_url {
        let d = fetch_bytes(http, iu)?;
        file.write_all(&d).map_err(|e| format!("{}", e))?;
        bytes += d.len() as u64;
        done += 1;
        let _ = tx.send(PlayerEvent::DownloadProgress(done as f32 / total as f32));
    }
    for seg in &segments {
        let d = fetch_bytes(http, seg)?;
        file.write_all(&d).map_err(|e| format!("{}", e))?;
        bytes += d.len() as u64;
        done += 1;
        if done % 4 == 0 || done == total {
            let _ = tx.send(PlayerEvent::DownloadProgress(done as f32 / total as f32));
        }
    }
    drop(file);
    if bytes < 4096 {
        let _ = std::fs::remove_file(&part);
        return Err("скачалось слишком мало данных".into());
    }
    std::fs::rename(&part, path).map_err(|e| format!("{}", e))?;
    let _ = tx.send(PlayerEvent::Ready(path.to_path_buf()));
    Ok(())
}

fn fetch_text(http: &reqwest::blocking::Client, url: &str) -> Result<String, String> {
    http.get(url)
        .header("User-Agent", UA)
        .timeout(Duration::from_secs(30))
        .send()
        .map_err(|e| format!("плейлист: {}", e))?
        .error_for_status()
        .map_err(|e| format!("плейлист: {}", e))?
        .text()
        .map_err(|e| format!("плейлист: {}", e))
}

fn fetch_bytes(http: &reqwest::blocking::Client, url: &str) -> Result<Vec<u8>, String> {
    http.get(url)
        .header("User-Agent", UA)
        .timeout(Duration::from_secs(60))
        .send()
        .map_err(|e| format!("сегмент: {}", e))?
        .error_for_status()
        .map_err(|e| format!("сегмент: {}", e))?
        .bytes()
        .map(|b| b.to_vec())
        .map_err(|e| format!("сегмент: {}", e))
}

fn absolutize(base: &str, uri: &str) -> String {
    if uri.starts_with("http://") || uri.starts_with("https://") {
        return uri.to_string();
    }
    // каталог базового URL
    let dir = match base.rfind('/') {
        Some(p) => &base[..p + 1],
        None => base,
    };
    if uri.starts_with('/') {
        // от корня хоста
        if let Some(pos) = base.find("://") {
            let host_end = base[pos + 3..]
                .find('/')
                .map(|p| pos + 3 + p)
                .unwrap_or(base.len());
            return format!("{}{}", &base[..host_end], uri);
        }
    }
    format!("{}{}", dir, uri)
}

pub(crate) fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

#[cfg(test)]
mod rendition_tests {
    #[test]
    fn progressive_full_mp3_is_supported_but_previews_and_protected_hls_are_not() {
        let mut raw = serde_json::json!({"id":1,"duration":200000,"policy":"ALLOW","streamable":true,
        "media":{"transcodings":[
            {"url":"https://api-v2.soundcloud.com/media/protected", "format":{"protocol":"cbc-encrypted-hls", "mime_type":"audio/mp4"}},
            {"url":"https://api-v2.soundcloud.com/media/preview", "snipped":true,"format":{"protocol":"hls", "mime_type":"audio/mp4"}},
            {"url":"https://api-v2.soundcloud.com/media/full", "snipped":false,"format":{"protocol":"progressive", "mime_type":"audio/mpeg"}}
        ]}});
        assert!(
            super::parse_track(&raw, "test")
                .unwrap()
                .sc
                .unwrap()
                .transcoding_url
                .ends_with("/full")
        );
        raw["media"]["transcodings"][2]["snipped"] = serde_json::Value::Bool(true);
        assert!(super::parse_track(&raw, "test").is_none());
    }
}
