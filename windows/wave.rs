use crate::sc::ScClient;
use crate::track::Track;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const QUEUE_LOOKBACK: usize = 80;
const HISTORY_LIMIT: usize = 300;
const MAX_SEEDS: usize = 4;
const TARGET: usize = 30;
const PREFETCH_AT: usize = 12;
const RETRY_DELAYS: [u64; 3] = [3, 8, 20];

#[derive(Default)]
pub struct Refill {
    failures: usize,
    retry_at: Option<Instant>,
}

impl Refill {
    pub fn should_request(&self, now: Instant, remaining: usize) -> bool {
        remaining <= PREFETCH_AT && !self.exhausted() && self.retry_at.is_none_or(|due| now >= due)
    }

    pub fn exhausted(&self) -> bool {
        self.failures > RETRY_DELAYS.len()
    }

    pub fn failed(&mut self, now: Instant) {
        self.retry_at = RETRY_DELAYS
            .get(self.failures)
            .map(|delay| now + Duration::from_secs(*delay));
        self.failures += 1;
    }
}

pub fn order_batch(queue: &[Track], mut batch: Vec<Track>) -> Vec<Track> {
    use crate::recommendations::{same_artist, signature};
    let mut ids = queue.iter().map(|t| t.id).collect::<HashSet<_>>();
    let mut names = queue.iter().map(signature).collect::<HashSet<_>>();
    batch.retain(|track| ids.insert(track.id) && names.insert(signature(track)));
    let mut ordered = Vec::new();
    while !batch.is_empty() {
        let previous = ordered.last().or_else(|| queue.last());
        let next = batch
            .iter()
            .position(|track| previous.is_none_or(|last| !same_artist(last, track)));
        let Some(next) = next else {
            break;
        };
        ordered.push(batch.remove(next));
    }
    ordered
}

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
    #[serde(default)]
    last_intentional: Option<u64>,
}

impl ListenedTrack {
    fn intentional_time(&self) -> Option<u64> {
        self.last_intentional
            .or_else(|| (!self.from_radio && self.weight >= 1.0).then_some(self.last_played))
    }
}

#[derive(Clone)]
pub struct Seed {
    id: i64,
    artist: String,
    score: f32,
    owner_id: i64,
}

impl Seed {
    pub fn id(&self) -> i64 {
        self.id
    }
    pub fn affinity(&self) -> f32 {
        self.score
    }
    pub fn matches_artist(&self, track: &Track) -> bool {
        (self.owner_id > 0 && self.owner_id == track.owner_id)
            || crate::recommendations::artist_key(&self.artist)
                == crate::recommendations::artist_key(&track.artist)
    }
    pub fn placeholder(&self) -> Track {
        Track {
            source: crate::track::Source::Sc,
            id: self.id,
            owner_id: self.owner_id,
            artist: self.artist.clone(),
            title: String::new(),
            duration: 0,
            artwork: None,
            url: String::new(),
            sc: None,
        }
    }
    pub fn weighted(track: &Track, score: f32) -> Self {
        Self {
            id: track.id,
            artist: track.artist.clone(),
            score,
            owner_id: track.owner_id,
        }
    }
}

#[derive(Default)]
pub struct ListenSession {
    track_id: Option<i64>,
    position: Duration,
    heard: Duration,
    recorded: bool,
}

impl ListenSession {
    pub fn reposition(&mut self, position: Duration) {
        self.position = position;
    }

    pub fn observe(&mut self, track: &Track, position: Duration, playing: bool) -> bool {
        if self.track_id != Some(track.id) {
            *self = Self {
                track_id: Some(track.id),
                position,
                ..Self::default()
            };
            return false;
        }
        let delta = position.saturating_sub(self.position);
        self.position = position;
        // Large jumps are seeks, not listening time. Normal UI ticks are 16–100 ms.
        if playing && delta <= Duration::from_secs(2) {
            self.heard += delta;
        }
        let threshold = Duration::from_secs(u64::from((track.duration / 4).clamp(4, 10)));
        if !self.recorded && self.heard >= threshold {
            self.recorded = true;
            return true;
        }
        false
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl History {
    fn path() -> std::path::PathBuf {
        crate::config_dir().join("listening-history.json")
    }

    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    pub fn record(&mut self, track: &Track, is_wave: bool) {
        let weight = if is_wave { 0.0 } else { 1.0 };
        let timestamp = now();
        if let Some(i) = self.tracks.iter().position(|entry| entry.id == track.id) {
            let prior = self.tracks.remove(i);
            self.tracks.insert(
                0,
                ListenedTrack {
                    id: track.id,
                    artist: track.artist.clone(),
                    weight: (prior.weight + weight).min(10.0),
                    last_played: timestamp,
                    owner_id: track.owner_id.max(prior.owner_id),
                    from_radio: is_wave && prior.from_radio,
                    last_intentional: if is_wave {
                        prior.intentional_time()
                    } else {
                        Some(timestamp)
                    },
                },
            );
        } else {
            self.tracks.insert(
                0,
                ListenedTrack {
                    id: track.id,
                    artist: track.artist.clone(),
                    weight,
                    last_played: timestamp,
                    owner_id: track.owner_id,
                    from_radio: is_wave,
                    last_intentional: (!is_wave).then_some(timestamp),
                },
            );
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
        if let Err(error) = result {
            eprintln!("История прослушивания: {error}");
        }
    }

    pub fn seeds(&self, liked: &[Track], library: &[Track]) -> Vec<Seed> {
        self.ranked_seeds(liked, library, false)
    }

    pub fn wave_seeds(&self, liked: &[Track], library: &[Track], batch: usize) -> Vec<Seed> {
        let mut seeds = self.ranked_seeds(liked, library, true);
        // Reserve two discovery slots for recent manual plays, even with many likes.
        let mut slot = 2;
        for play in self.tracks.iter().filter(|t| !t.from_radio && t.weight >= 1.0)
            .filter(|t| now().saturating_sub(t.intentional_time().unwrap_or(t.last_played)) < 7 * 86400)
            .take(2)
        {
            if let Some(i) = seeds.iter().position(|s| s.id == play.id) {
                if i > slot { seeds[slot..=i].rotate_right(1); }
                slot += 1;
            }
        }
        let anchor_count = seeds.len().min(6);
        let tail = &mut seeds[anchor_count..];
        if !tail.is_empty() {
            tail.rotate_left(batch.wrapping_mul(4) % tail.len());
        }
        seeds.truncate(10);
        seeds
    }

    fn ranked_seeds(&self, liked: &[Track], library: &[Track], wave: bool) -> Vec<Seed> {
        let cutoff = now();
        let mut candidates: HashMap<i64, Seed> = self
            .tracks
            .iter()
            .filter(|t| t.id > 0 && !t.from_radio && t.weight >= 1.0)
            .map(|t| {
                let last = if wave {
                    t.intentional_time().unwrap_or(t.last_played)
                } else {
                    t.last_played
                };
                let days = cutoff.saturating_sub(last) as f32 / 86_400.0;
                let score = 4.0 * t.weight.sqrt() / (1.0 + days / 21.0);
                (
                    t.id,
                    Seed {
                        id: t.id,
                        artist: t.artist.clone(),
                        score,
                        owner_id: t.owner_id,
                    },
                )
            })
            .collect();
        for (i, track) in liked.iter().rev().take(40).enumerate() {
            if track.id <= 0 {
                continue;
            }
            let seed = candidates.entry(track.id).or_insert_with(|| Seed {
                id: track.id,
                artist: track.artist.clone(),
                score: 0.0,
                owner_id: track.owner_id,
            });
            seed.score += 5.0 / (1.0 + i as f32 * 0.05);
        }
        if candidates.len() < MAX_SEEDS {
            let saved_limit = if wave && !candidates.is_empty() {
                MAX_SEEDS
            } else {
                120
            };
            let mut known = HashSet::new();
            for (i, track) in library
                .iter()
                .filter(|t| t.id > 0 && known.insert(t.id))
                .take(if wave { 500 } else { 120 })
                .enumerate()
            {
                candidates.entry(track.id).or_insert_with(|| Seed {
                    id: track.id,
                    artist: track.artist.clone(),
                    score: 0.8 / (1.0 + i as f32 * 0.015),
                    owner_id: track.owner_id,
                });
                if wave && candidates.len() >= saved_limit {
                    break;
                }
            }
        }
        let mut candidates: Vec<_> = candidates.into_values().collect();
        candidates.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
        if wave {
            return candidates;
        }
        let mut artists = HashSet::new();
        let mut seeds = Vec::new();
        for seed in &candidates {
            if artists.insert(seed.artist.trim().to_lowercase()) {
                seeds.push(seed.clone());
            }
            if seeds.len() == MAX_SEEDS {
                return seeds;
            }
        }
        for seed in candidates {
            if !seeds.iter().any(|entry| entry.id == seed.id) {
                seeds.push(seed);
            }
            if seeds.len() == MAX_SEEDS {
                break;
            }
        }
        seeds
    }

    pub fn familiar_artists(&self, liked: &[Track], library: &[Track]) -> HashSet<String> {
        self.tracks
            .iter()
            .filter(|t| !t.from_radio)
            .map(|t| t.artist.as_str())
            .chain(liked.iter().chain(library).map(|t| t.artist.as_str()))
            .map(crate::recommendations::artist_key)
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn recent(&self) -> impl Iterator<Item = i64> + '_ {
        self.tracks.iter().take(120).map(|t| t.id)
    }
}

pub fn build(
    client: &mut ScClient,
    seeds: Vec<Seed>,
    recent: &HashSet<i64>,
    familiar: &HashSet<String>,
    batch: usize,
) -> Result<(Vec<Track>, bool), String> {
    let personal = !seeds.is_empty();
    let mut seen = recent.clone();
    let recommendations = if personal {
        crate::recommendations::wave_suggestions(client, &seeds, recent, familiar, batch, TARGET)
    } else {
        Vec::new()
    };
    finish_wave(recommendations, personal, &mut seen, || {
        client.charts(55, (batch % 8) * 55)
    })
}

fn finish_wave(
    mut recommendations: Vec<Track>,
    personal: bool,
    seen: &mut HashSet<i64>,
    charts: impl FnOnce() -> Result<Vec<Track>, String>,
) -> Result<(Vec<Track>, bool), String> {
    if !personal {
        recommendations = order_batch(
            &[],
            charts()?
                .into_iter()
                .filter(|t| crate::recommendations::recommendation_track(t) && seen.insert(t.id))
                .collect(),
        );
        recommendations.truncate(TARGET);
    }
    if recommendations.is_empty() {
        return Err(if personal {
            "Не нашли новых похожих треков. Послушай ещё пару треков или добавь их в любимые."
        } else {
            "Не нашли новых треков в чартах."
        }
        .into());
    }
    Ok((recommendations, personal))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track(id: i64) -> Track {
        Track {
            id,
            source: crate::track::Source::Sc,
            owner_id: 0,
            artist: format!("Artist {id}"),
            title: format!("Track {id}"),
            duration: 200,
            artwork: None,
            url: String::new(),
            sc: None,
        }
    }
    #[test]
    fn wave_prefetch_and_retries_are_bounded() {
        let mut refill = Refill::default();
        let mut now = Instant::now();
        assert!(!refill.should_request(now, 13));
        assert!(refill.should_request(now, 12));
        for delay in [3, 8, 20] {
            refill.failed(now);
            assert!(!refill.should_request(now + Duration::from_secs(delay - 1), 0));
            now += Duration::from_secs(delay);
            assert!(refill.should_request(now, 0));
        }
        refill.failed(now);
        assert!(!refill.should_request(now + Duration::from_secs(3600), 0));
    }

    #[test]
    fn wave_batches_dedupe_by_id_and_credit_across_the_boundary() {
        let mut queued = track(1);
        queued.artist = "A".into();
        queued.owner_id = 40;
        let mut alternate = track(7);
        alternate.artist = "a!".into();
        alternate.title = queued.title.to_lowercase();
        let mut same_uploader = track(2);
        same_uploader.owner_id = 40;
        let batch = order_batch(
            &[queued.clone()],
            vec![queued, alternate, same_uploader, track(3)],
        );
        assert_eq!(batch.iter().map(|t| t.id).collect::<Vec<_>>(), [3, 2]);
    }

    #[test]
    fn cold_refill_does_not_replay_an_exhausted_chart_page() {
        assert!(
            finish_wave(vec![], false, &mut HashSet::from([3]), || Ok(vec![track(
                3
            )]))
            .is_err()
        );
    }

    #[test]
    fn recent_manual_play_survives_many_likes() {
        let history = History { tracks: vec![ListenedTrack {
            id: 99, artist: "Other".into(), weight: 1.0, last_played: now(),
            owner_id: 99, from_radio: false, last_intentional: Some(now()),
        }] };
        let likes: Vec<_> = (1..=40).map(track).collect();
        assert!(history.wave_seeds(&likes, &[], 0).iter().take(5).any(|s| s.id() == 99));
    }
    #[test]
    fn rotating_wave_seeds_keep_likes_and_surface_more_intentional_tracks() {
        let history = History {
            tracks: (2..=20)
                .map(|id| ListenedTrack {
                    id,
                    artist: format!("Artist {id}"),
                    weight: 1.0,
                    last_played: now(),
                    owner_id: id,
                    from_radio: id == 20,
                    last_intentional: None,
                })
                .collect(),
        };
        let first = history.wave_seeds(&[track(1)], &[], 0);
        let next = history.wave_seeds(&[track(1)], &[], 1);
        assert_eq!(first[0].id(), 1);
        assert_eq!(next[0].id(), 1);
        assert!(!next.iter().any(|seed| seed.id() == 20));
        assert!(
            next.iter()
                .any(|seed| !first.iter().any(|prior| prior.id() == seed.id()))
        );
    }

    #[test]
    fn library_bootstraps_before_unrelated_auto_play() {
        let history = History {
            tracks: vec![ListenedTrack {
                id: 1,
                artist: "Dubstep".into(),
                weight: 0.4,
                last_played: now(),
                owner_id: 0,
                from_radio: true,
                last_intentional: None,
            }],
        };
        let library = [track(2), track(3), track(2)];
        let seeds = history.seeds(&[], &library);
        assert_eq!(seeds.iter().map(|s| s.id).collect::<Vec<_>>(), [2, 3]);
    }
    #[test]
    fn explicit_likes_then_intentional_plays_outrank_saved_tracks() {
        let history = History {
            tracks: vec![ListenedTrack {
                id: 9,
                artist: "Intentional".into(),
                weight: 1.0,
                last_played: now(),
                owner_id: 1,
                from_radio: false,
                last_intentional: None,
            }],
        };
        assert_eq!(history.seeds(&[track(2)], &[track(3)])[0].id, 2);
    }
    #[test]
    fn warm_wave_never_requests_trends() {
        let mut called = false;
        let (list, personal) = finish_wave(vec![track(2)], true, &mut HashSet::new(), || {
            called = true;
            Ok(vec![track(99)])
        })
        .unwrap();
        assert!(!called && personal);
        assert_eq!(list.iter().map(|t| t.id).collect::<Vec<_>>(), [2]);
    }
    #[test]
    fn seeking_and_pausing_do_not_count_as_listening() {
        let mut session = ListenSession::default();
        let track = track(1);
        assert!(!session.observe(&track, Duration::ZERO, true));
        assert!(!session.observe(&track, Duration::from_secs(85), true));
        assert!(!session.observe(&track, Duration::from_secs(86), false));
        for time in 87..96 {
            assert!(!session.observe(&track, Duration::from_secs(time), true));
        }
        assert!(session.observe(&track, Duration::from_secs(96), true));
        assert!(!session.observe(&track, Duration::from_secs(97), true));
    }
    #[test]
    fn cold_start_requests_charts_while_empty_personal_queue_does_not() {
        let mut called = 0;
        let (tracks, personal) = finish_wave(vec![], false, &mut HashSet::new(), || {
            called += 1;
            Ok(vec![track(3)])
        })
        .unwrap();
        assert_eq!((tracks[0].id, personal, called), (3, false, 1));
        assert!(
            finish_wave(vec![], true, &mut HashSet::new(), || panic!(
                "chart padding"
            ))
            .is_err()
        );
    }
}
