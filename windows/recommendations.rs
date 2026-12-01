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
        "hip hop rap" | "hip hop" | "rap" | "рэп" | "хип хоп" => "hip hop".into(),
        "drum bass" | "drum and bass" | "dnb" => "drum and bass".into(),
        "alt rock" => "alternative rock".into(),
        _ if g.chars().all(|c| c.is_ascii_digit()) => String::new(),
        _ => g,
    }
}

fn phrases(text: &str) -> HashSet<String> {
    text.split('"')
        .enumerate()
        .flat_map(|(part, chunk)| {
            if part % 2 == 0 {
                chunk.split_whitespace().collect::<Vec<_>>()
            } else {
                vec![chunk]
            }
        })
        .map(key)
        .filter(|tag| {
            tag.len() >= 3
                && !matches!(
                    tag.as_str(),
                    "mix"
                        | "prod"
                        | "music"
                        | "soundcloud"
                        | "remix"
                        | "featuring"
                        | "feat"
                        | "new"
                        | "popular"
                        | "viral"
                        | "russia"
                        | "russian"
                )
                && !tag.chars().all(|c| c.is_ascii_digit())
        })
        .take(64)
        .collect()
}

fn bass_style(text: &str) -> Option<&'static str> {
    let spaced = format!(" {} ", key(text));
    let has = |needle: &str| spaced.contains(&format!(" {needle} "));
    if ["hardbass", "hard bass", "хардбасс", "хард басс"]
        .iter()
        .any(|v| has(v))
    {
        Some("hardbass")
    } else if has("riddim") || has("риддим") {
        Some("riddim")
    } else if has("dubstep") || has("дабстеп") {
        Some("dubstep")
    } else {
        None
    }
}

impl Profile {
    fn from_raw(track: Track, raw: &Value) -> Self {
        let genre = genre(raw["genre"].as_str().unwrap_or_default());
        let tags = phrases(raw["tag_list"].as_str().unwrap_or_default());
        Self { track, genre, tags }
    }

    fn bass_style(&self) -> Option<&'static str> {
        bass_style(&self.genre)
            .or_else(|| bass_style(&self.track.title))
            .or_else(|| {
                ["hardbass", "riddim", "dubstep"]
                    .into_iter()
                    .find(|style| self.tags.iter().any(|tag| bass_style(tag) == Some(*style)))
            })
    }

    fn is_rap(&self) -> bool {
        self.genre == "hip hop"
            || self.tags.iter().any(|tag| {
                let tag = format!(" {tag} ");
                [
                    " rap ",
                    " hip hop ",
                    " рэп ",
                    " web3rap ",
                    " pluggnb ",
                    " plugg ",
                ]
                .iter()
                .any(|word| tag.contains(word))
            })
    }
}

fn same_artist(a: &Track, b: &Track) -> bool {
    (a.owner_id > 0 && a.owner_id == b.owner_id) || key(&a.artist) == key(&b.artist)
}

fn relevance(seed: &Profile, candidate: &Profile, position: usize, votes: usize) -> Option<i32> {
    if let Some(style) = candidate.bass_style()
        && (seed.is_rap() || seed.bass_style() != Some(style))
    {
        return None;
    }
    let genre_match = (!seed.genre.is_empty() && seed.genre == candidate.genre)
        || (seed.is_rap() && candidate.is_rap());
    let tags = seed.tags.intersection(&candidate.tags).count().min(5) as i32;
    let conflict = !seed.genre.is_empty() && !candidate.genre.is_empty() && !genre_match;
    if (conflict && (tags < 2 || position >= 12))
        || (!genre_match && tags == 0 && (position >= 19 || (position >= 8 && votes < 2)))
    {
        return None;
    }
    let graph = 27 - (position.min(35) as i32) / 2;
    let score = graph
        + if genre_match {
            29
        } else if conflict {
            -23
        } else {
            0
        }
        + tags * 12
        + votes.saturating_sub(1).min(3) as i32 * 9
        + if same_artist(&seed.track, &candidate.track) {
            -13
        } else {
            6
        };
    (score >= 19).then_some(score)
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
                    let seed = Profile::from_raw(seed_track, raw.as_ref().unwrap_or(&Value::Null));
                    let mut seen = HashSet::new();
                    let peers: Vec<_> = rows
                        .get("collection")?
                        .as_array()?
                        .iter()
                        .filter_map(|row| {
                            let t = crate::sc::parse_track(row, &client.client_id)?;
                            (t.id > 0 && t.id != seed.track.id && seen.insert(t.id))
                                .then(|| Profile::from_raw(t, row))
                        })
                        .collect();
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
        for (pos, p) in g.peers.iter().enumerate() {
            if relevance(&g.seed, p, pos, 1).is_some() {
                *votes.entry(p.track.id).or_insert(0usize) += 1;
            }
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
                    relevance(
                        &g.seed,
                        p,
                        pos,
                        votes.get(&p.track.id).copied().unwrap_or_default(),
                    )
                    .map(|score| (score, pos, p))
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
fn assemble(
    groups: &[Group],
    seeds: &[Seed],
    excluded: &HashSet<i64>,
    familiar_artists: &HashSet<String>,
    limit: usize,
) -> Vec<Track> {
    let mut support = HashMap::<i64, usize>::new();
    for group in groups {
        for (pos, p) in group.peers.iter().enumerate() {
            if relevance(&group.seed, p, pos, 1).is_some() {
                *support.entry(p.track.id).or_default() += 1;
            }
        }
    }
    let seed_ids: HashSet<_> = seeds.iter().map(Seed::id).collect();
    let familiarity = |t: &Track| {
        familiar_artists.contains(&key(&t.artist))
            || seeds.iter().any(|s| s.matches_artist(t))
            || groups.iter().any(|g| same_artist(&g.seed.track, t))
    };
    let mut best = HashMap::<i64, (i32, &Track)>::new();
    for group in groups {
        let affinity = seeds
            .iter()
            .find(|seed| seed.id() == group.seed.track.id)
            .map_or(0, |seed| (seed.affinity().min(12.0) * 2.0).round() as i32);
        for (pos, p) in group.peers.iter().enumerate() {
            let id = p.track.id;
            if excluded.contains(&id) || seed_ids.contains(&id) {
                continue;
            }
            let Some(relevance) =
                relevance(&group.seed, p, pos, support.get(&id).copied().unwrap_or(0))
            else {
                continue;
            };
            let score = relevance + affinity + if familiarity(&p.track) { -12 } else { 8 };
            let item = best.entry(id).or_insert((score, &p.track));
            if score > item.0 {
                *item = (score, &p.track);
            }
        }
    }
    let mut pool: Vec<_> = best.into_values().collect();
    pool.sort_unstable_by_key(|(score, t)| (std::cmp::Reverse(*score), t.id));
    let mut tracks: Vec<Track> = Vec::new();
    let mut names = HashSet::new();
    // First pass puts one track from each new artist ahead of repeat artists.
    for pass in 0..3 {
        for &(_, track) in &pool {
            if tracks.len() == limit {
                return tracks;
            }
            let familiar = familiarity(track);
            let count = tracks.iter().filter(|t| same_artist(t, track)).count();
            let allowed = match pass {
                0 => !familiar && count == 0,
                1 => !familiar && count < 2,
                _ => familiar && count == 0,
            };
            if allowed && names.insert(signature(track)) {
                tracks.push(track.clone());
            }
        }
    }
    tracks
}

pub(crate) fn artist_key(s: &str) -> String {
    key(s)
}

pub fn suggestions(
    client: &ScClient,
    seeds: &[Seed],
    excluded: &HashSet<i64>,
    familiar: &HashSet<String>,
) -> Vec<Track> {
    assemble(&collect(client, seeds), seeds, excluded, familiar, LIMIT)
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
    #[test]
    fn shared_rap_tags_do_not_admit_unrelated_bass() {
        let seed = item(1, "dark prince", "Rap", "\"underground rap\" hyperpop");
        for (genre, title) in [
            ("Dubstep", "Track"),
            ("Electronic", "HARD BASS 2026"),
            ("Rap", "Riddim VIP"),
        ] {
            let mut candidate = item(2, "Other", genre, "\"underground rap\" hyperpop");
            candidate.track.title = title.into();
            assert!(
                relevance(&seed, &candidate, 0, 4).is_none(),
                "{genre}: {title}"
            );
        }
    }
    fn item(id: i64, artist: &str, genre: &str, tags: &str) -> Profile {
        let track = Track {
            id,
            source: crate::track::Source::Sc,
            owner_id: id,
            artist: artist.into(),
            title: format!("track {id}"),
            duration: 180,
            artwork: None,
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
    fn novel_artists_are_spread_and_familiar_artists_are_capped() {
        let seed = item(1, "ONDA ANDAR", "Rap", "\"underground rap\"");
        let peers = (2..=12)
            .map(|id| {
                item(
                    id,
                    match id {
                        2..=5 => "ONDA ANDAR",
                        6..=9 => "New one",
                        10 => "New two",
                        _ => "New three",
                    },
                    "Rap",
                    "\"underground rap\"",
                )
            })
            .collect();
        let groups = [Group { seed, peers }];
        let seeds = [Seed::weighted(&groups[0].seed.track, 3.0)];
        let tracks = assemble(&groups, &seeds, &HashSet::from([10]), &HashSet::new(), 30);
        let artists: Vec<_> = tracks.iter().map(|t| t.artist.as_str()).collect();
        assert_eq!(&artists[..2], &["New one", "New three"]);
        assert_eq!(artists.iter().filter(|&&a| a == "ONDA ANDAR").count(), 1);
        assert_eq!(artists.iter().filter(|&&a| a == "New one").count(), 2);
    }
    #[test]
    fn strong_positive_affinity_beats_a_weaker_graph_position() {
        let seed_a = item(1, "A", "rap", "\"underground rap\"");
        let seed_b = item(2, "B", "rap", "\"underground rap\"");
        let groups = [
            Group {
                seed: seed_a,
                peers: vec![item(4, "Weak", "rap", "\"underground rap\"")],
            },
            Group {
                seed: seed_b,
                peers: vec![item(3, "Liked scene", "rap", "\"underground rap\"")],
            },
        ];
        let seeds = [
            Seed::weighted(&groups[0].seed.track, 0.8),
            Seed::weighted(&groups[1].seed.track, 9.0),
        ];
        let queue = assemble(&groups, &seeds, &HashSet::new(), &HashSet::new(), 32);
        assert_eq!(queue.iter().map(|t| t.id).collect::<Vec<_>>(), [3, 4]);
    }
    #[test]
    fn intentional_bass_seed_can_suggest_its_own_style() {
        let seed = item(1, "A", "Dubstep", "140");
        assert!(relevance(&seed, &item(2, "B", "Dubstep", "140"), 4, 1).is_some());
        assert!(relevance(&seed, &item(3, "C", "Hard Bass", "140"), 0, 4).is_none());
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
