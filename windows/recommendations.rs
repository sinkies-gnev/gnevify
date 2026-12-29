use crate::{sc::ScClient, track::Track, wave::Seed};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const LIMIT: usize = 32;

pub(crate) fn recommendation_track(track: &Track) -> bool {
    track.duration <= 15 * 60 && (track.duration < 6 * 60 || !{
        let title = format!(" {} ", key(&track.title));
        ["setmix", "dj set", "dj mix", "continuous mix", "full album", "full set", "radio show"]
            .iter().any(|phrase| title.contains(&format!(" {phrase} ")))
    })
}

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
    } else if ["drum and bass", "drum bass", "drum n bass", "drum in bass", "dnb", "d n b", "d b", "jungle", "neurofunk", "драм н бейс", "драм н бэйс"].iter().any(|v| has(v)) {
        Some("drum and bass")
    } else if has("riddim") || has("риддим") {
        Some("riddim")
    } else if ["dubstep", "brostep", "tearout", "deathstep", "briddim", "дабстеп"].iter().any(|v| has(v)) {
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
                ["hardbass", "riddim", "dubstep", "drum and bass"]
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

pub(crate) fn same_artist(a: &Track, b: &Track) -> bool {
    (a.owner_id > 0 && a.owner_id == b.owner_id) || key(&a.artist) == key(&b.artist)
}

fn relevance(seed: &Profile, candidate: &Profile, position: usize, votes: usize) -> Option<i32> {
    if !recommendation_track(&candidate.track) { return None; }
    let seed_bass = seed.bass_style();
    let candidate_bass = candidate.bass_style();
    if candidate_bass.is_some() && seed_bass != candidate_bass { return None; }
    let seed_style = WaveStyle::from_profile(seed);
    let candidate_style = WaveStyle::from_profile(candidate);
    if matches!((&seed_style, &candidate_style), (Some(a), Some(b)) if !a.admits(b)) {
        return None;
    }
    let genre_match = matches!((&seed_style, &candidate_style), (Some(a), Some(b)) if a.admits(b))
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
    collect_groups(client, &seeds[..seeds.len().min(5)], false)
}

fn collect_groups(client: &ScClient, seeds: &[Seed], keep_metadata_only: bool) -> Vec<Group> {
    std::thread::scope(|scope| {
        let tasks: Vec<_> = seeds
            .iter()
            .map(|seed| {
                scope.spawn(move || {
                    let (raw, rows) = std::thread::scope(|nested| {
                        let info =
                            nested.spawn(|| client.discovery_metadata(seed.id(), false).ok());
                        let rows = client.discovery_metadata(seed.id(), true).ok();
                        (info.join().ok().flatten(), rows)
                    });
                    let rows = rows
                        .as_ref()
                        .and_then(|v| v.get("collection"))
                        .and_then(Value::as_array);
                    if rows.is_none() && (!keep_metadata_only || raw.is_none()) {
                        return None;
                    }
                    let seed_track = raw
                        .as_ref()
                        .and_then(|v| crate::sc::parse_track(v, &client.client_id))
                        .unwrap_or_else(|| seed.placeholder());
                    let seed = Profile::from_raw(seed_track, raw.as_ref().unwrap_or(&Value::Null));
                    let mut seen = HashSet::new();
                    let peers: Vec<_> = rows
                        .into_iter()
                        .flatten()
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

pub(crate) fn signature(t: &Track) -> (String, String) {
    (key(&t.artist), key(&t.title))
}
fn assemble(
    groups: &[Group],
    seeds: &[Seed],
    excluded: &HashSet<i64>,
    familiar_artists: &HashSet<String>,
    limit: usize,
) -> Vec<Track> {
    let permitted = allowed_bass(groups);
    let has_genre = groups.iter().any(|g| recommendation_track(&g.seed.track) && WaveStyle::from_profile(&g.seed).is_some());
    let taste = Taste::learn(groups, seeds);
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
        if !recommendation_track(&group.seed.track) || group.seed.bass_style().is_some_and(|s| !permitted.contains(s)) { continue; }
        let affinity = seeds
            .iter()
            .find(|seed| seed.id() == group.seed.track.id)
            .map_or(0, |seed| (seed.affinity().min(12.0) * 2.0).round() as i32);
        for (pos, p) in group.peers.iter().enumerate() {
            let id = p.track.id;
            if excluded.contains(&id) || seed_ids.contains(&id)
                || !taste.allows(&group.seed, p)
                || p.bass_style().is_some_and(|s| !permitted.contains(s))
                || (has_genre && WaveStyle::from_profile(&group.seed).is_none() && WaveStyle::from_profile(p).is_some())
            {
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

// A broad genre on one upload is not an artist scene. Require a second
// connection for multi-seed mixes, even when genre metadata is missing.
fn connected(groups: &mut [Group], familiar: &HashSet<String>) {
    if groups.len() < 2 { return; }
    let mut artists = HashMap::<String, HashSet<i64>>::new();
    let mut ids = HashMap::<i64, HashSet<i64>>::new();
    for g in groups.iter() {
        for p in &g.peers {
            artists.entry(artist_key(&p.track.artist)).or_default().insert(g.seed.track.id);
            ids.entry(p.track.id).or_default().insert(g.seed.track.id);
        }
    }
    for g in groups {
        let seed = &g.seed;
        let title = key(&seed.track.title);
        let producer = title.split_once("prod ").map(|(_, s)| s.trim()).filter(|s| s.len() >= 4);
        g.peers.retain(|p| {
            let artist = artist_key(&p.track.artist);
            let shared_tag = seed.tags.intersection(&p.tags).any(|t| {
                t.len() >= 5 && t != &seed.genre && t != &p.genre &&
                !matches!(t.as_str(), "ambient" | "music" | "remix" | "chill" | "soundcloud" | "original")
            });
            ids[&p.track.id].len() >= 2 || (!artist.is_empty() &&
                (artists[&artist].len() >= 2 || familiar.contains(&artist))) || shared_tag
                || producer.is_some_and(|name| key(&p.track.title).contains(name))
        });
    }
}

pub fn suggestions(
    client: &ScClient,
    seeds: &[Seed],
    excluded: &HashSet<i64>,
    familiar: &HashSet<String>,
) -> Vec<Track> {
    let mut groups = collect(client, seeds);
    connected(&mut groups, familiar);
    assemble(&groups, seeds, excluded, familiar, LIMIT)
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct WaveStyle {
    name: String,
    family: String,
}

impl WaveStyle {
    fn parse(label: &str) -> Option<Self> {
        let label = genre(label);
        let (name, family) = match label.as_str() {
            "" | "other" | "music" | "all music" | "unknown" | "none" | "not set" => return None,
            "phonk" | "drift phonk" | "brazilian phonk" | "фонк" => ("phonk", "hip hop"),
            "trap" | "underground rap" | "web3rap" | "plugg" | "pluggnb" => (&*label, "hip hop"),
            "k pop" | "kpop" | "кей поп" => ("k pop", "pop"),
            "mexi pop" | "mexipop" | "mexican pop" => ("mexipop", "pop"),
            "j pop" | "jpop" => ("j pop", "pop"),
            "hyperpop" | "dance pop" | "indie pop" | "synthpop" => (&*label, "pop"),
            "classical" | "classical music" | "классика" | "классическая музыка" => {
                ("classical", "classical")
            }
            "dubstep" | "дабстеп" => ("dubstep", "electronic"),
            "riddim" | "риддим" => ("riddim", "electronic"),
            "hard bass" | "hardbass" | "хардбасс" | "хард басс" => {
                ("hardbass", "electronic")
            }
            "edm" | "dance edm" | "dance and edm" | "electronic" => ("electronic", "electronic"),
            "drum and bass" | "house" | "techno" | "trance" | "ambient" | "hardstyle"
            | "garage" => (&*label, "electronic"),
            "alternative rock" | "indie rock" | "punk rock" | "hard rock" | "metal"
            | "metalcore" => (&*label, "rock"),
            "r b" | "rnb" | "r b soul" => ("rnb", "rnb"),
            _ => (&*label, &*label),
        };
        Some(Self {
            name: name.into(),
            family: family.into(),
        })
    }

    fn is_broad(&self) -> bool {
        self.name == self.family
            && matches!(
                self.name.as_str(),
                "hip hop" | "pop" | "electronic" | "rock" | "rnb"
            )
    }

    fn from_profile(profile: &Profile) -> Option<Self> {
        if let Some(style) = profile.bass_style() { return Self::parse(style); }
        let primary = Self::parse(&profile.genre);
        if primary.as_ref().is_some_and(|style| !style.is_broad()) {
            return primary;
        }
        let mut styles: Vec<_> = profile
            .tags
            .iter()
            .filter_map(|tag| Self::parse(tag))
            .filter(|style| {
                style.name != style.family
                    || matches!(
                        style.name.as_str(),
                        "classical" | "jazz" | "reggae" | "folk" | "country" | "blues"
                    )
            })
            .filter(|style| {
                primary.as_ref().is_none_or(|base| {
                    base.family == style.family
                        || (base.family == "electronic" && style.name == "phonk")
                })
            })
            .collect();
        styles.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        styles.dedup();
        if styles.len() == 1 {
            styles.pop()
        } else {
            primary
        }
    }

    fn admits(&self, candidate: &Self) -> bool {
        self.name == candidate.name || (self.is_broad() && self.family == candidate.family)
    }
}

// Title script is a proxy, not a language detector. Mixed libraries keep both.
#[derive(Default)]
struct Taste {
    cyrillic: f32,
    latin: f32,
    rap: f32,
    known: f32,
}

impl Taste {
    fn script(track: &Track) -> Option<bool> {
        let title = track.title.split(['(', '[']).next().unwrap_or_default();
        if title.chars().any(|c| matches!(c, '\u{0400}'..='\u{04ff}')) {
            Some(true)
        } else if title.chars().filter(char::is_ascii_alphabetic).count() >= 3 {
            Some(false)
        } else {
            None
        }
    }

    fn rap(profile: &Profile) -> bool {
        match WaveStyle::from_profile(profile) {
            Some(s) if s.name == "phonk" => false,
            Some(s) if s.family == "hip hop" => true,
            _ => profile.is_rap(),
        }
    }

    fn learn(groups: &[Group], seeds: &[Seed]) -> Self {
        let mut taste = Self::default();
        for group in groups {
            let seed = &group.seed;
            let weight = seeds.iter().find(|s| s.id() == seed.track.id)
                .map_or(1.0, |s| s.affinity().clamp(0.5, 12.0));
            match Self::script(&seed.track) {
                Some(true) => taste.cyrillic += weight,
                Some(false) => taste.latin += weight,
                None => (),
            }
            if Self::rap(seed) {
                taste.rap += weight;
                taste.known += weight;
            } else if WaveStyle::from_profile(seed).is_some() {
                taste.known += weight;
            }
        }
        taste
    }

    fn allows(&self, seed: &Profile, peer: &Profile) -> bool {
        let marked = |p: &Profile| {
            let text = format!(" {} {} ", key(&p.track.artist), key(&p.track.title));
            [" dj ", " диджей ", " ost ", " qawwali ", " ambient ", " rework "]
                .iter().any(|marker| text.contains(marker))
        };
        if marked(peer) && !marked(seed) { return false; }
        if Self::rap(peer) && (!Self::rap(seed) || self.rap * 6.0 < self.known) {
            return false;
        }
        match Self::script(&peer.track) {
            Some(false) => self.cyrillic <= 4.0 * self.latin,
            Some(true) => self.latin <= 4.0 * self.cyrillic,
            None => true,
        }
    }
}

fn allowed_bass(groups: &[Group]) -> HashSet<&'static str> {
    let has_other_taste = groups.iter().any(|g| {
        recommendation_track(&g.seed.track) && g.seed.bass_style().is_none()
            && WaveStyle::from_profile(&g.seed).is_some()
    });
    let mut artists = HashMap::<_, Vec<&Track>>::new();
    for seed in groups.iter().map(|g| &g.seed).filter(|seed| recommendation_track(&seed.track)) {
        let Some(style) = seed.bass_style() else { continue; };
        let entries = artists.entry(style).or_default();
        if !entries.iter().any(|track| same_artist(track, &seed.track)) {
            entries.push(&seed.track);
        }
    }
    artists.into_iter().filter_map(|(style, entries)| {
        (entries.len() >= 2 || !has_other_taste).then_some(style)
    }).collect()
}

fn wave_candidates(
    groups: &[Group],
    fresh: &[Profile],
    seeds: &[Seed],
    excluded: &HashSet<i64>,
    familiar: &HashSet<String>,
    limit: usize,
) -> Vec<Track> {
    let styles: Vec<_> = groups
        .iter()
        .map(|group| WaveStyle::from_profile(&group.seed))
        .collect();
    let permitted = allowed_bass(groups);
    let taste = Taste::learn(groups, seeds);
    let has_style = styles.iter().any(Option::is_some);
    let mut seen = excluded.clone();
    seen.extend(seeds.iter().map(Seed::id));
    let mut names = HashSet::new();
    let mut tracks: Vec<Track> = Vec::new();
    let mut related = Vec::new();
    let mut additional = Vec::new();
    let mut used_styles = HashMap::new();
    for (group, style) in groups.iter().zip(&styles) {
        if !recommendation_track(&group.seed.track) || group.seed.bass_style().is_some_and(|s| !permitted.contains(s)) { continue; }
        let affinity = seeds
            .iter()
            .find(|seed| seed.id() == group.seed.track.id)
            .map_or(0, |seed| (seed.affinity().min(12.0) * 2.0).round() as i32);
        let score = |candidate: &Profile, position: usize, discovery: bool| {
            if !recommendation_track(&candidate.track)
                || !taste.allows(&group.seed, candidate)
                || candidate.bass_style().is_some_and(|s| !permitted.contains(s) || group.seed.bass_style() != Some(s))
            { return None; }
            let candidate_style = WaveStyle::from_profile(candidate);
            let genre_points = match (style, &candidate_style) {
                (Some(base), _) if discovery && (base.is_broad() || base.name == "ambient")
                    && group.seed.tags.is_disjoint(&candidate.tags) => return None,
                (Some(base), Some(peer)) if base.admits(peer) => 42,
                (Some(_), Some(_)) => return None,
                (None, Some(_)) if has_style => return None,
                _ if discovery => return None,
                _ if position >= 8 => return None,
                (Some(_), None)
                    if position >= 3 && group.seed.tags.is_disjoint(&candidate.tags) =>
                {
                    return None;
                }
                _ => 0,
            };
            let track = &candidate.track;
            let tags = group.seed.tags.intersection(&candidate.tags).count().min(4) as i32;
            let familiar = familiar.contains(&key(&track.artist))
                || seeds.iter().any(|s| s.matches_artist(track));
            Some(
                genre_points + affinity + tags * 5
                    - position.min(80) as i32 / 3
                    - if familiar { 16 } else { 0 },
            )
        };
        let lane = *used_styles.entry(style.clone()).or_insert_with(|| {
            related.push(Vec::new());
            additional.push(Vec::new());
            related.len() - 1
        });
        related[lane].extend(
            group.peers.iter().enumerate().filter_map(|(pos, cand)| {
                score(cand, pos, false).map(|score| (score, &cand.track))
            }),
        );
        additional[lane].extend(
            fresh
                .iter()
                .enumerate()
                .filter_map(|(pos, cand)| score(cand, pos, true).map(|score| (score, &cand.track))),
        );
    }
    let related_ids: HashSet<_> = related
        .iter()
        .flatten()
        .map(|(_, track)| track.id)
        .collect();
    let related_names: HashSet<_> = related
        .iter()
        .flatten()
        .map(|(_, track)| signature(track))
        .collect();
    for lane in &mut additional {
        lane.retain(|(_, track)| {
            !related_ids.contains(&track.id) && !related_names.contains(&signature(track))
        });
    }
    for lane in related.iter_mut().chain(&mut additional) {
        lane.sort_unstable_by_key(|(score, track)| (std::cmp::Reverse(*score), track.id));
    }
    for slot in 0..limit {
        let selected = {
            let take = |lanes: &mut [Vec<(i32, &Track)>]| {
                let len = lanes.len();
                for offset in 0..len {
                    let lane = &mut lanes[(slot + offset) % len];
                    if let Some(index) = lane.iter().position(|(_, track)| {
                        !seen.contains(&track.id)
                            && !names.contains(&signature(track))
                            && tracks.last().is_none_or(|last| !same_artist(last, track))
                            && tracks
                                .iter()
                                .filter(|entry| same_artist(entry, track))
                                .take(2)
                                .count()
                                < 2
                    }) {
                        return Some(lane.remove(index).1.clone());
                    }
                }
                None
            };
            if slot % 4 == 3 {
                take(&mut additional).or_else(|| take(&mut related))
            } else {
                take(&mut related).or_else(|| take(&mut additional))
            }
        };
        let Some(track) = selected else {
            break;
        };
        seen.insert(track.id);
        names.insert(signature(&track));
        tracks.push(track);
    }
    tracks
}

pub fn wave_suggestions(
    client: &ScClient,
    seeds: &[Seed],
    excluded: &HashSet<i64>,
    familiar: &HashSet<String>,
    batch: usize,
    limit: usize,
) -> Vec<Track> {
    let mut groups = collect_groups(client, seeds, true);
    connected(&mut groups, familiar);
    if groups.len() > 1 {
        return wave_candidates(&groups, &[], seeds, excluded, familiar, limit);
    }
    let mut styles = HashSet::new();
    let queries: Vec<_> = groups
        .iter()
        .filter_map(|group| WaveStyle::from_profile(&group.seed))
        .filter(|style| styles.insert(style.name.clone()))
        .collect();
    let fresh = std::thread::scope(|scope| {
        let requests: Vec<_> = queries
            .iter()
            .cycle()
            .skip(batch.wrapping_mul(3) % queries.len().max(1))
            .take(queries.len().min(3))
            .map(|style| {
                scope.spawn(move || {
                    client
                        .wave_search(&style.name, (batch % 5) * 30)
                        .unwrap_or_default()
                })
            })
            .collect();
        requests
            .into_iter()
            .filter_map(|job| job.join().ok())
            .flatten()
            .filter_map(|row| {
                crate::sc::parse_track(&row, &client.client_id)
                    .map(|track| Profile::from_raw(track, &row))
            })
            .collect::<Vec<_>>()
    });
    wave_candidates(&groups, &fresh, seeds, excluded, familiar, limit)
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
    fn hours_long_sets_and_isolated_bass_seeds_do_not_fill_a_rap_queue() {
        let mut set = item(3, "CAFEDJ PERFIL 01", "Hip-hop & Rap", "");
        set.track.title = "SETMIX - HIP HOP ANTIGO TRAXX (VOLUME 01)".into();
        set.track.duration = 2488;
        let groups = [
            Group { seed: item(1, "Rap artist", "Hip-hop & Rap", ""), peers: vec![set, item(4, "Rap peer", "Rap", "")] },
            Group { seed: item(2, "ONDA ANDAR", "Drum & Bass", ""), peers: vec![item(5, "Drum&BassArena", "Drum & Bass", "jungle")] },
        ];
        let seeds = [Seed::weighted(&groups[0].seed.track, 5.0), Seed::weighted(&groups[1].seed.track, 8.0)];
        let excluded = HashSet::new();
        let familiar = HashSet::new();
        assert_eq!(wave_candidates(&groups, &[], &seeds, &excluded, &familiar, 30).iter().map(|t| t.id).collect::<Vec<_>>(), [4]);
        assert_eq!(assemble(&groups, &seeds, &excluded, &familiar, 30).iter().map(|t| t.id).collect::<Vec<_>>(), [4]);
        assert_eq!(wave_candidates(&groups[1..], &[], &seeds[1..], &excluded, &familiar, 30)[0].id, 5);
    }

    #[test]
    fn wave_rejects_known_conflicts_despite_shared_tags_and_uses_both_tastes() {
        let groups = [
            Group {
                seed: item(1, "A", "Phonk", "night drive underground"),
                peers: vec![
                    item(3, "C", "Mexipop", "night drive underground"),
                    item(4, "D", "Hip Hop/Rap", "phonk night drive"),
                ],
            },
            Group {
                seed: item(2, "B", "Classical", "night drive underground"),
                peers: vec![
                    item(5, "E", "K-Pop", "night drive underground"),
                    item(6, "F", "Classical", "piano"),
                ],
            },
        ];
        let seeds = [
            Seed::weighted(&groups[0].seed.track, 5.0),
            Seed::weighted(&groups[1].seed.track, 4.0),
        ];
        let queue = wave_candidates(&groups, &[], &seeds, &HashSet::new(), &HashSet::new(), 30);
        assert_eq!(
            queue.iter().map(|t| t.id).collect::<HashSet<_>>(),
            HashSet::from([4, 6])
        );
    }

    #[test]
    fn fresh_wave_candidates_are_separate_from_related_and_genre_gated() {
        let groups = [Group {
            seed: item(1, "A", "K-pop", "dance upbeat"),
            peers: vec![
                item(2, "B", "K-pop", "dance"),
                item(3, "C", "K-pop", ""),
                item(4, "D", "K-pop", ""),
                item(5, "E", "K-pop", ""),
            ],
        }];
        let fresh = [
            item(5, "E", "K-pop", "dance upbeat"),
            item(6, "F", "Mexipop", "dance upbeat"),
            item(7, "G", "Pop", "kpop"),
            item(8, "H", "", "dance upbeat"),
        ];
        let seeds = [Seed::weighted(&groups[0].seed.track, 5.0)];
        let queue = wave_candidates(
            &groups,
            &fresh,
            &seeds,
            &HashSet::new(),
            &HashSet::new(),
            30,
        );
        assert_eq!(
            queue.iter().map(|t| t.id).collect::<Vec<_>>(),
            [2, 3, 4, 7, 5]
        );
    }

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
    fn generic_genre_alone_does_not_admit_djs_or_unrelated_uploads() {
        let mut bad = item(2, "DJ Marvello", "Ambient", "");
        bad.track.title = "Running Back to You".into();
        let groups = [Group { seed: item(1, "Artist", "Ambient", "darkwave"),
            peers: vec![bad, item(3, "Other", "Ambient", "darkwave")] }];
        let fresh = [item(4, "Ambient", "Ambient", "")];
        let ids = HashSet::new();
        let artists = HashSet::new();
        let wave = wave_candidates(&groups, &fresh, &[], &ids, &artists, 10);
        let smart = assemble(&groups, &[], &ids, &artists, 10);
        for mix in [wave, smart] {
            assert_eq!(mix.iter().map(|t| t.id).collect::<Vec<_>>(), [3]);
        }
    }
    #[test]
    fn personal_mixes_follow_title_script_and_reject_unrelated_rap() {
        let mut seed = item(1, "A", "rock", "");
        seed.track.title = "Город".into();
        let mut other = item(2, "B", "rock", "");
        other.track.title = "Дорога".into();
        let mut rap = item(3, "C", "", "rap");
        rap.track.title = "Район".into();
        let groups = [Group { seed, peers: vec![item(4, "D", "rock", ""), rap, other] }];
        let empty = HashSet::new();
        let artists = HashSet::new();
        let smart = assemble(&groups, &[], &empty, &artists, 8);
        let wave = wave_candidates(&groups, &[item(5, "E", "rock", "")], &[], &empty, &artists, 8);
        for mix in [smart, wave] {
            assert_eq!(mix.iter().map(|t| t.id).collect::<Vec<_>>(), [2]);
        }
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
