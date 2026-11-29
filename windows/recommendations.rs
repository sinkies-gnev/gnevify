use crate::{sc::ScClient, track::Track, wave::Seed};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const LIMIT: usize = 32;

#[derive(Clone)]
struct Profile {
    track: Track,
    genre: String,
    tags: HashSet<String>,
}
fn key(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|x| !x.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
        .replace('ё', "е")
}
fn genre(s: &str) -> String {
    let g = key(s);
    match g.as_str() {
        "hip hop rap" | "hip hop" | "rap" | "рэп" => "hip hop".into(),
        "drum bass" | "drum and bass" | "dnb" => "drum and bass".into(),
        "alt rock" => "alternative rock".into(),
        "" => String::new(),
        _ if g.chars().all(|c| c.is_ascii_digit()) => String::new(),
        _ => g,
    }
}
impl Profile {
    fn from_raw(track: Track, raw: &Value) -> Self {
        let genre = genre(raw["genre"].as_str().unwrap_or_default());
        let tags = raw["tag_list"]
            .as_str()
            .unwrap_or_default()
            .split_whitespace()
            .take(64)
            .map(key)
            .filter(|v| {
                v.len() >= 3
                    && !matches!(
                        v.as_str(),
                        "mix" | "prod" | "music" | "soundcloud" | "remix" | "featuring" | "feat"
                    )
            })
            .collect();
        Self { track, genre, tags }
    }
}
fn same_artist(a: &Track, b: &Track) -> bool {
    (a.owner_id > 0 && a.owner_id == b.owner_id) || key(&a.artist) == key(&b.artist)
}
fn relevance(seed: &Profile, candidate: &Profile, position: usize, votes: usize) -> Option<i32> {
    let genre_match = !seed.genre.is_empty() && seed.genre == candidate.genre;
    let tags = seed.tags.intersection(&candidate.tags).count().min(4) as i32;
    if !genre_match
        && tags == 0
        && ((votes < 2 && position >= 19)
            || (position >= 7
                && votes < 2
                && !seed.genre.is_empty()
                && !candidate.genre.is_empty()))
    {
        return None;
    }
    let familiar = same_artist(&seed.track, &candidate.track);
    let graph = 26 - (position.min(33) as i32) / 2;
    let conflict = !seed.genre.is_empty() && !candidate.genre.is_empty() && !genre_match;
    Some(
        graph
            + if genre_match {
                22
            } else if conflict {
                -18
            } else {
                0
            }
            + tags * 8
            + (votes.min(4) as i32 - 1) * 8
            + if familiar { -11 } else { 5 },
    )
    .filter(|score| *score >= 14)
}

struct Group {
    seed: Profile,
    peers: Vec<Profile>,
}
fn collect(client: &ScClient, seeds: &[Seed]) -> Vec<Group> {
    std::thread::scope(|scope| {
        let tasks: Vec<_> = seeds
            .iter()
            .take(5)
            .map(|seed| {
                scope.spawn(move || {
                    let (raw, rows) = std::thread::scope(|nested| {
                        let info =
                            nested.spawn(|| client.discovery_metadata(seed.id(), false).ok());
                        let rows = client.discovery_metadata(seed.id(), true).ok()?;
                        Some((info.join().ok().flatten(), rows))
                    })?;
                    let seed_track = raw
                        .as_ref()
                        .and_then(|v| crate::sc::parse_track(v, &client.client_id))
                        .unwrap_or_else(|| seed.placeholder());
                    let mut seed =
                        Profile::from_raw(seed_track, raw.as_ref().unwrap_or(&Value::Null));
                    let mut seen = HashSet::new();
                    let peers: Vec<_> = rows
                        .get("collection")?
                        .as_array()?
                        .iter()
                        .filter_map(|row| {
                            if matches!(row["policy"].as_str(), Some("BLOCK" | "SNIP"))
                                || row["streamable"].as_bool() == Some(false)
                            {
                                return None;
                            }
                            let t = crate::sc::parse_track(row, &client.client_id)?;
                            let url = &t.sc.as_ref()?.transcoding_url;
                            if row
                                .pointer("/media/transcodings")
                                .and_then(Value::as_array)
                                .is_some_and(|list| {
                                    list.iter().any(|v| {
                                        v["url"].as_str() == Some(url.as_str())
                                            && v["snipped"].as_bool() == Some(true)
                                    })
                                })
                            {
                                return None;
                            }
                            (t.id > 0 && t.id != seed.track.id && seen.insert(t.id))
                                .then(|| Profile::from_raw(t, row))
                        })
                        .collect();
                    if seed.genre.is_empty() {
                        let mut votes = HashMap::new();
                        for p in peers.iter().take(14).filter(|p| !p.genre.is_empty()) {
                            *votes.entry(p.genre.clone()).or_insert(0usize) +=
                                if same_artist(&seed.track, &p.track) {
                                    2
                                } else {
                                    1
                                };
                        }
                        if let Some((g, _)) = votes
                            .into_iter()
                            .filter(|(_, n)| *n >= 3)
                            .max_by_key(|(g, n)| (*n, g.clone()))
                        {
                            seed.genre = g;
                        }
                    }
                    Some(Group { seed, peers })
                })
            })
            .collect();
        tasks
            .into_iter()
            .filter_map(|t| t.join().ok().flatten())
            .collect()
    })
}

fn rank(groups: &[Group]) -> Vec<Vec<Track>> {
    let mut votes = HashMap::new();
    for g in groups {
        for p in &g.peers {
            *votes.entry(p.track.id).or_insert(0usize) += 1;
        }
    }
    groups
        .iter()
        .map(|g| {
            let mut scores: Vec<_> = g
                .peers
                .iter()
                .enumerate()
                .filter_map(|(pos, p)| {
                    relevance(&g.seed, p, pos, votes[&p.track.id]).map(|score| (score, pos, p))
                })
                .collect();
            scores.sort_by_key(|(score, pos, _)| (std::cmp::Reverse(*score), *pos));
            scores
                .into_iter()
                .map(|(_, _, p)| p.track.clone())
                .collect()
        })
        .collect()
}

fn signature(t: &Track) -> (String, String) {
    (key(&t.artist), key(&t.title))
}
pub fn suggestions(client: &ScClient, seeds: &[Seed], excluded: &HashSet<i64>) -> Vec<Track> {
    let groups = collect(client, seeds);
    let mut ranked: Vec<_> = rank(&groups).into_iter().map(Vec::into_iter).collect();
    let mut ids = excluded.clone();
    ids.extend(seeds.iter().map(Seed::id));
    let mut tracks = Vec::new();
    let mut names = HashSet::new();
    let mut artists = HashMap::new();
    while tracks.len() < LIMIT {
        let before = tracks.len();
        for src in &mut ranked {
            if let Some(t) = src.find(|t| {
                !ids.contains(&t.id)
                    && artists.get(&key(&t.artist)).copied().unwrap_or(0) < 3
                    && names.insert(signature(t))
            }) {
                ids.insert(t.id);
                *artists.entry(key(&t.artist)).or_insert(0) += 1;
                tracks.push(t);
            }
            if tracks.len() >= LIMIT {
                break;
            }
        }
        if tracks.len() == before {
            break;
        }
    }
    tracks
}

#[derive(Clone, Serialize, Deserialize)]
pub struct DailyMix {
    pub name: String,
    pub subtitle: String,
    pub tracks: Vec<Track>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Daily {
    pub day: u64,
    pub mixes: Vec<DailyMix>,
}
pub fn day() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86_400
}
impl Daily {
    fn path() -> std::path::PathBuf {
        crate::config_dir().join("daily-mixes.json")
    }
    pub fn load() -> Option<Self> {
        let data = std::fs::read(Self::path()).ok()?;
        let daily: Self = serde_json::from_slice(&data).ok()?;
        (daily.day == day() && !daily.mixes.is_empty()).then_some(daily)
    }
    pub fn save(&self) {
        let path = Self::path();
        let tmp = path.with_extension("json.tmp");
        let mut portable = self.clone();
        for t in portable.mixes.iter_mut().flat_map(|m| m.tracks.iter_mut()) {
            t.sc = None;
            t.url.clear();
        }
        if std::fs::create_dir_all(crate::config_dir()).is_ok()
            && let Ok(data) = serde_json::to_vec(&portable)
            && std::fs::write(&tmp, data).is_ok()
        {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}
fn daily_mixes(groups: &[Group], day: u64) -> Vec<DailyMix> {
    let ranked = rank(groups);
    let mut mixes = Vec::new();
    let mut used = HashSet::new();
    for (g, list) in groups.iter().zip(ranked) {
        let mut count = HashMap::new();
        let mut chosen = Vec::new();
        let mut names = HashSet::new();
        // Vary equally promising candidates by day, without moving lower-quality tracks to the top.
        let mut list = list;
        for chunk in list.chunks_mut(4) {
            if !chunk.is_empty() {
                chunk.rotate_left((day % chunk.len() as u64) as usize);
            }
        }
        for t in list {
            let author = key(&t.artist);
            let n = count.entry(author).or_insert(0);
            if *n >= 2 || used.contains(&t.id) || !names.insert(signature(&t)) {
                continue;
            }
            *n += 1;
            chosen.push(t);
            if chosen.len() == 12 {
                break;
            }
        }
        if chosen.len() < 3 || count.len() < 2 {
            continue;
        }
        used.extend(chosen.iter().map(|t| t.id));
        let mut peers = Vec::new();
        let mut names = HashSet::new();
        for t in &chosen {
            if names.insert(key(&t.artist)) && peers.len() < 3 {
                peers.push(t.artist.as_str());
            }
        }
        let genre = match g.seed.genre.as_str() {
            "hip hop" => "Хип-хоп и рэп",
            "drum and bass" => "Drum & Bass",
            "" => "Близкие по звучанию",
            other => other,
        };
        mixes.push(DailyMix {
            name: format!("{genre} · {}", g.seed.track.artist),
            subtitle: peers.join(" · "),
            tracks: chosen,
        });
        if mixes.len() == 4 {
            break;
        }
    }
    mixes
}
pub fn build_daily(client: &ScClient, seeds: &[Seed], today: u64) -> Result<Daily, String> {
    if seeds.is_empty() {
        return Err(
            "Послушай несколько треков или добавь их в любимые, чтобы появились миксы.".into(),
        );
    }
    let groups = collect(client, seeds);
    let mixes = daily_mixes(&groups, today);
    if mixes.is_empty() {
        return Err("Пока не нашли достаточно похожих треков. Попробуй обновить позже.".into());
    }
    Ok(Daily { day: today, mixes })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(id: i64, artist: &str, genre: &str, tags: &str) -> Profile {
        let track = Track {
            id,
            source: crate::track::Source::Sc,
            owner_id: id,
            artist: artist.into(),
            title: format!("track {id}"),
            duration: 180,
            url: String::new(),
            sc: None,
        };
        Profile::from_raw(track, &serde_json::json!({"genre":genre,"tag_list":tags}))
    }
    #[test]
    fn ranks_genre_match_by_another_artist_above_same_artist_and_off_genre() {
        let seed = item(1, "First", "Hip-hop & Rap", "web3rap");
        let same_artist = item(2, "First", "Hip-hop & Rap", "web3rap");
        let other = item(3, "Second", "Hip-hop & Rap", "web3rap");
        let unrelated = item(4, "Third", "Dubstep", "dubstep");
        assert!(relevance(&seed, &other, 6, 1) > relevance(&seed, &same_artist, 1, 1));
        assert!(relevance(&seed, &unrelated, 0, 1).is_none());
    }
    #[test]
    fn uses_related_graph_without_tags_or_same_script() {
        let seed = item(1, "Тёмный принц", "", "");
        let peer = item(2, "madk1d", "", "");
        assert!(relevance(&seed, &peer, 2, 1).is_some());
        assert!(relevance(&seed, &peer, 32, 1).is_none());
    }
    #[test]
    fn daily_mixes_are_short_diverse_and_do_not_share_track_ids() {
        let seed_a = item(1, "Seed A", "Hip-hop & Rap", "web3rap");
        let seed_b = item(2, "Seed B", "Drum & Bass", "liquid");
        let peers_a = (3..20)
            .map(|id| {
                item(
                    id,
                    if id < 10 { "First" } else { "Second" },
                    "Rap",
                    "web3rap",
                )
            })
            .collect();
        let peers_b = (20..40)
            .map(|id| {
                item(
                    id,
                    if id < 28 { "Third" } else { "Fourth" },
                    "DNB",
                    "liquid",
                )
            })
            .collect();
        let mixes = daily_mixes(
            &[
                Group {
                    seed: seed_a,
                    peers: peers_a,
                },
                Group {
                    seed: seed_b,
                    peers: peers_b,
                },
            ],
            20,
        );
        assert_eq!(mixes.len(), 2);
        assert!(mixes.iter().all(|mix| {
            (3..=12).contains(&mix.tracks.len())
                && mix
                    .tracks
                    .iter()
                    .map(|track| track.artist.as_str())
                    .collect::<HashSet<_>>()
                    .len()
                    >= 2
        }));
        let ids = mixes
            .iter()
            .flat_map(|mix| mix.tracks.iter().map(|t| t.id))
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
    }
}
