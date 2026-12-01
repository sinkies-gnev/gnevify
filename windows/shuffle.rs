use rand::{Rng, seq::SliceRandom};
use std::collections::{HashMap, HashSet};

use crate::track::Track;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Off,
    Normal,
    Smart,
}

impl Mode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Normal,
            Self::Normal => Self::Smart,
            Self::Smart => Self::Off,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "По порядку",
            Self::Normal => "Обычное перемешивание",
            Self::Smart => "Умное перемешивание",
        }
    }
}

pub fn shuffled(list: &[Track], selected: usize, rng: &mut impl Rng) -> Vec<Track> {
    let mut queue = list.to_vec();
    if selected >= queue.len() {
        return queue;
    }
    let first = queue.remove(selected);
    queue.shuffle(rng);
    queue.insert(0, first);
    queue
}

pub fn remaining(base: &[Track], played: &[Track]) -> Vec<Track> {
    let mut counts = HashMap::new();
    for t in played {
        *counts.entry(t.id).or_insert(0usize) += 1;
    }
    base.iter()
        .filter(|t| {
            if let Some(n) = counts.get_mut(&t.id)
                && *n > 0
            {
                *n -= 1;
                false
            } else {
                true
            }
        })
        .cloned()
        .collect()
}

pub fn inject(queue: &mut Vec<Track>, current: usize, suggestions: &[Track]) -> HashSet<i64> {
    if current >= queue.len() {
        return HashSet::new();
    }
    let mut seen: HashSet<_> = queue.iter().map(|t| t.id).collect();
    let mut added = HashSet::new();
    let tail = queue.split_off(current + 1);
    let slots = tail
        .len()
        .div_ceil(3)
        .max(8usize.saturating_sub(tail.len()));
    let mut next = suggestions.iter().filter(|t| seen.insert(t.id)).take(slots);
    let length = tail.len();
    for (i, t) in tail.into_iter().enumerate() {
        queue.push(t);
        if (i % 3 == 1 || i + 1 == length)
            && let Some(t) = next.next()
        {
            added.insert(t.id);
            queue.push(t.clone());
        }
    }
    for t in next {
        added.insert(t.id);
        queue.push(t.clone());
    }
    added
}

/// Bound the old autoplay history without dropping any original playlist occurrence.
pub fn prune_recommendations(
    queue: &mut Vec<Track>,
    smart: &mut HashSet<i64>,
    before: usize,
) -> usize {
    let mut index = 0;
    let mut removed = 0;
    queue.retain(|t| {
        let keep = index >= before || !smart.remove(&t.id);
        index += 1;
        if !keep {
            removed += 1;
        }
        keep
    });
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{SeedableRng, rngs::StdRng};
    fn track(id: i64) -> Track {
        Track {
            id,
            source: crate::track::Source::Sc,
            owner_id: 0,
            artist: format!("a{id}"),
            title: format!("t{id}"),
            duration: 180, artwork: None,
            url: String::new(),
            sc: None,
        }
    }
    fn ids(list: &[Track]) -> Vec<i64> {
        list.iter().map(|t| t.id).collect()
    }
    #[test]
    fn normal_keeps_selected_and_every_other_track() {
        let list = [track(1), track(2), track(3), track(4)];
        let queue = shuffled(&list, 2, &mut StdRng::seed_from_u64(4));
        assert_eq!(queue[0].id, 3);
        let mut all = ids(&queue);
        all.sort();
        assert_eq!(all, [1, 2, 3, 4]);
    }
    #[test]
    fn smart_preserves_originals_and_filters_repeated_suggestions() {
        let mut queue = vec![track(1), track(2), track(3), track(4), track(5), track(2)];
        let added = inject(
            &mut queue,
            1,
            &[track(8), track(4), track(8), track(9), track(10)],
        );
        assert_eq!(ids(&queue), [1, 2, 3, 4, 8, 5, 2, 9, 10]);
        assert_eq!(added.len(), 3);
        assert!(!added.contains(&4));
    }
    #[test]
    fn one_track_playlist_buffers_enough_tracks_for_multiple_skips() {
        let mut queue = vec![track(1)];
        let candidates: Vec<_> = (2..=20).map(track).collect();
        let added = inject(&mut queue, 0, &candidates);
        assert!(added.len() >= 8, "singleton buffered only {}", added.len());
        assert_eq!(ids(&queue[..3]), [1, 2, 3]);
    }
    #[test]
    fn off_restores_unplayed_playlist_while_preserving_duplicate_entries() {
        let base = [track(1), track(2), track(3), track(2), track(4)];
        let active = [
            track(3),
            track(8),
            track(2),
            track(9),
            track(4),
            track(2),
            track(1),
        ];
        assert_eq!(ids(&remaining(&base, &active[..=2])), [1, 2, 4]);
    }
}
