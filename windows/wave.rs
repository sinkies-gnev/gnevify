use crate::sc::ScClient;
use crate::track::Track;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HISTORY_LIMIT: usize = 300;
const MAX_SEEDS: usize = 4;
const TARGET: usize = 30;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct History {
    tracks: Vec<ListenedTrack>,
}

#[derive(Deserialize, Serialize)]
struct ListenedTrack {
    id: i64,
    artist: String,
    weight: f32,
    last_played: u64,
    #[serde(default)]
    owner_id: i64,
    #[serde(default)]
    from_radio: bool,
}

#[derive(Clone)]
pub struct Seed {
    id: i64,
    artist: String,
    score: f32,
    owner_id: i64,
}

impl Seed {
    pub fn id(&self) -> i64 { self.id }
    pub fn placeholder(&self) -> Track { Track { source: crate::track::Source::Sc, id:self.id, owner_id:self.owner_id, artist:self.artist.clone(), title:String::new(), duration:0, url:String::new(), sc:None } }
    pub fn from_track(track:&Track) -> Self { Self { id:track.id, artist:track.artist.clone(), score:3.0, owner_id:track.owner_id } }
}

#[derive(Default)]
pub struct ListenSession {
    track_id: Option<i64>,
    position: Duration,
    heard: Duration,
    recorded: bool,
}

impl ListenSession {
    pub fn reposition(&mut self, position: Duration) { self.position = position; }

    pub fn observe(&mut self, track: &Track, position: Duration, playing: bool) -> bool {
        if self.track_id != Some(track.id) {
            *self = Self {track_id: Some(track.id), position, ..Self::default()};
            return false;
        }
        let delta = position.saturating_sub(self.position);
        self.position = position;
        // Large jumps are seeks, not listening time. Normal UI ticks are 16–100 ms.
        if playing && delta <= Duration::from_secs(2) { self.heard += delta; }
        let threshold = Duration::from_secs(u64::from((track.duration / 4).clamp(4, 10)));
        if !self.recorded && self.heard >= threshold {
            self.recorded = true;
            return true;
        }
        false
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl History {
    fn path() -> std::path::PathBuf { crate::config_dir().join("listening-history.json") }

    pub fn load() -> Self {
        std::fs::read(Self::path()).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    pub fn record(&mut self, track: &Track, is_wave: bool) {
        let weight = if is_wave { 0.4 } else { 1.0 };
        if let Some(i) = self.tracks.iter().position(|entry| entry.id == track.id) {
            let prior = self.tracks.remove(i);
            self.tracks.insert(0, ListenedTrack { id:track.id, artist:track.artist.clone(),
                weight: (prior.weight + weight).min(10.0), last_played:now(), owner_id: track.owner_id.max(prior.owner_id), from_radio: is_wave && prior.from_radio });
        } else {
            self.tracks.insert(0, ListenedTrack { id:track.id, artist:track.artist.clone(), weight, last_played:now(), owner_id: track.owner_id, from_radio: is_wave });
        }
        self.tracks.truncate(HISTORY_LIMIT);
        let path = Self::path();
        let temp = path.with_extension("json.tmp");
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            std::fs::create_dir_all(crate::config_dir())?;
            std::fs::write(&temp, serde_json::to_vec(self)?)?;
            std::fs::rename(temp, path)?;
            Ok(())
        })();
        if let Err(error) = result { eprintln!("История прослушивания: {error}"); }
    }

    pub fn seeds(&self, liked: &[Track], library: &[Track]) -> Vec<Seed> {
        let cutoff = now();
        let mut candidates: HashMap<i64, Seed> = self.tracks.iter().filter(|t| t.id > 0 && !t.from_radio && t.weight >= 1.0).map(|t| {
            let days = cutoff.saturating_sub(t.last_played) as f32 / 86_400.0;
            let score = 3.0 * t.weight.sqrt() / (1.0 + days / 21.0);
            (t.id, Seed { id:t.id, artist:t.artist.clone(), score, owner_id: t.owner_id })
        }).collect();
        for (i, track) in liked.iter().rev().take(40).enumerate() {
            if track.id <= 0 { continue; }
            let seed = candidates.entry(track.id).or_insert_with(|| Seed {id:track.id,artist:track.artist.clone(),score:0.0,owner_id: track.owner_id});
            seed.score += 2.4 / (1.0 + i as f32 * 0.05);
        }
        if candidates.len() < MAX_SEEDS {
            let mut known = HashSet::new();
            for (i, track) in library.iter().filter(|t| t.id > 0 && known.insert(t.id)).take(120).enumerate() {
                candidates.entry(track.id).or_insert_with(|| Seed {
                    id:track.id, artist:track.artist.clone(), score: 0.8 / (1.0 + i as f32 * 0.015), owner_id:track.owner_id,
                });
            }
        }
        let mut candidates: Vec<_> = candidates.into_values().collect();
        candidates.sort_by(|a,b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
        let mut artists = HashSet::new();
        let mut seeds = Vec::new();
        for seed in &candidates {
            if artists.insert(seed.artist.trim().to_lowercase()) { seeds.push(seed.clone()); }
            if seeds.len() == MAX_SEEDS { return seeds; }
        }
        for seed in candidates {
            if !seeds.iter().any(|entry| entry.id == seed.id) { seeds.push(seed); }
            if seeds.len() == MAX_SEEDS { break; }
        }
        seeds
    }

    pub fn is_empty(&self) -> bool { self.tracks.is_empty() }

    pub fn recent(&self) -> impl Iterator<Item = i64> + '_ { self.tracks.iter().take(25).map(|t|t.id) }
}

fn key(name: &str) -> String { name.trim().to_lowercase().replace('ё', "е") }
fn cyrillic(text: &str) -> bool { text.chars().any(|c| ('\u{0400}'..='\u{052f}').contains(&c)) }

pub fn build(client: &mut ScClient, seeds: Vec<Seed>, recent: &HashSet<i64>) -> Result<(Vec<Track>, bool), String> {
    let personal = !seeds.is_empty();
    let known_ids: HashSet<_> = seeds.iter().map(|s| s.id).collect();
    let known_artists: HashSet<_> = seeds.iter().map(|s| key(&s.artist)).collect();
    let catalog = std::thread::scope(|scope| {
        let jobs = seeds.into_iter().map(|seed| {
            let http = client.http.clone();
            let cid = client.client_id.clone();
            scope.spawn(move || {
                let client = ScClient::new(http, cid);
                let mut out = client.related(seed.id, 28).unwrap_or_default();
                if !seed.artist.trim().is_empty() && seed.artist.trim() != "?" {
                    let exact = client.search_for_wave(&seed.artist, 30).unwrap_or_default().into_iter()
                        .filter(|t| key(&t.artist) == key(&seed.artist) || (seed.owner_id > 0 && seed.owner_id == t.owner_id));
                    out.extend(exact);
                }
                (seed, out)
            })
        }).collect::<Vec<_>>();
        jobs.into_iter().filter_map(|j| j.join().ok()).collect::<Vec<_>>()
    });
    let mut votes = HashMap::<i64, usize>::new();
    for (_, options) in &catalog {
        let unique: HashSet<_> = options.iter().map(|t| t.id).collect();
        for id in unique { *votes.entry(id).or_default() += 1; }
    }
    let local_scene = catalog.iter().any(|(seed, options)| {
        cyrillic(&seed.artist) || options.iter().take(10).filter(|t| cyrillic(&t.artist) || cyrillic(&t.title)).count() >= 3
    });
    let mut sources = catalog.into_iter().map(|(seed, options)| {
        let mut set = HashSet::new();
        let mut ranked = options.into_iter().enumerate().filter_map(|(idx, t)| {
            if known_ids.contains(&t.id) || !set.insert(t.id) { return None; }
            let artist = key(&t.artist);
            let familiar = known_artists.contains(&artist);
            let count = votes.get(&t.id).copied().unwrap_or_default();
            let matching_scene = cyrillic(&t.artist) || cyrillic(&t.title);
            let endorsed = idx < 5 || count > 1;
            if !(familiar || count > 1 || (local_scene && matching_scene && idx < 20) || (!local_scene && idx < 12)) { return None; }
            let score = (if familiar { 32 } else { 0 }) + (count.min(5) * 8) as i32
                + if local_scene && matching_scene { 9 } else { 0 }
                + if endorsed { 4 } else { 0 } - (idx / 3) as i32;
            Some((score, idx, t))
        }).collect::<Vec<_>>();
        ranked.sort_by_key(|(score, idx, _)| (std::cmp::Reverse(*score), *idx));
        (seed.score, ranked.into_iter().map(|(_,_,t)| t).collect::<Vec<_>>())
    }).collect::<Vec<_>>();
    sources.sort_by(|(a,_),(b,_)| b.total_cmp(a));
    let mut sources = sources.into_iter().map(|(_,list)| list.into_iter()).collect::<Vec<_>>();
    let mut seen = recent.clone();
    let recommendations = interleave(&mut sources, &mut seen, TARGET);
    finish_wave(recommendations, personal, &mut seen, || client.charts(55))
}

fn finish_wave(mut recommendations: Vec<Track>, personal: bool, seen: &mut HashSet<i64>,
    charts: impl FnOnce() -> Result<Vec<Track>, String>) -> Result<(Vec<Track>, bool), String> {
    if !personal {
        let trending = charts()?;
        recommendations.extend(trending.iter().filter(|t|seen.insert(t.id)).take(TARGET).cloned());
        if recommendations.is_empty() {
            let mut unique = HashSet::new();
            recommendations.extend(trending.into_iter().filter(|t|unique.insert(t.id)).take(TARGET));
        }
    }
    if recommendations.is_empty() {
        return Err("Не нашли новых похожих треков. Послушай ещё пару треков или добавь их в любимые — общие чарты не подмешиваем.".into());
    }
    Ok((recommendations, personal))
}

fn interleave(sources: &mut [std::vec::IntoIter<Track>], seen: &mut HashSet<i64>, limit: usize) -> Vec<Track> {
    let mut output = Vec::new();
    loop {
        let before = output.len();
        for source in sources.iter_mut() {
            if output.len() == limit { return output; }
            if let Some(track) = source.find(|track| seen.insert(track.id)) { output.push(track); }
        }
        if output.len() == before { return output; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track(id: i64) -> Track {
        Track { id, source: crate::track::Source::Sc, owner_id:0, artist:format!("Artist {id}"), title:format!("Track {id}"), duration:200, url:String::new(),sc:None }
    }
    #[test]
    fn library_bootstraps_before_unrelated_auto_play() {
        let history = History { tracks: vec![ListenedTrack { id: 1, artist: "Dubstep".into(), weight: 0.4, last_played: now(), owner_id:0, from_radio:true }] };
        let library = [track(2), track(3), track(2)];
        let seeds = history.seeds(&[], &library);
        assert_eq!(seeds.iter().map(|s|s.id).collect::<Vec<_>>(), [2,3]);
    }
    #[test]
    fn intentional_plays_outrank_saved_tracks() {
        let history = History { tracks: vec![ListenedTrack { id: 9, artist: "Intentional".into(), weight: 1.0, last_played: now(), owner_id:1, from_radio:false }] };
        assert_eq!(history.seeds(&[track(2)], &[track(3)])[0].id, 9);
    }
    #[test]
    fn warm_wave_never_requests_trends() {
        let mut called=false;
        let (list, personal)=finish_wave(vec![track(2)], true, &mut HashSet::new(), || {
            called=true; Ok(vec![track(99)])
        }).unwrap();
        assert!(!called && personal);
        assert_eq!(list.iter().map(|t|t.id).collect::<Vec<_>>(), [2]);
    }
    #[test]
    fn seeking_and_pausing_do_not_count_as_listening() {
        let mut session = ListenSession::default();
        let track = track(1);
        assert!(!session.observe(&track, Duration::ZERO, true));
        assert!(!session.observe(&track, Duration::from_secs(85), true));
        assert!(!session.observe(&track, Duration::from_secs(86), false));
        for time in 87..96 { assert!(!session.observe(&track, Duration::from_secs(time), true)); }
        assert!(session.observe(&track, Duration::from_secs(96), true));
        assert!(!session.observe(&track, Duration::from_secs(97), true));
    }
    #[test]
    fn recommendations_mix_seeds_and_exclude_recent_tracks() {
        let mut sources = [vec![track(1), track(2), track(3)].into_iter(), vec![track(2),track(4),track(5)].into_iter()];
        let result=interleave(&mut sources, &mut HashSet::from([1]), 5);
        assert_eq!(result.iter().map(|track|track.id).collect::<Vec<_>>(), [2,4,3,5]);
    }
}
