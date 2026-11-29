//! Анализ треков: тональность (хрома + профили Крумхансла), BPM (автокорреляция
//! onset-огибающей), интегральная громкость EBU R128. Кэш в meta.json.

use crate::symph::SymphoniaSource;
use rodio::{Decoder, Source};
use std::collections::HashMap;
use std::io::BufReader;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct TrackMeta {
    /// Тоника: 0=C, 1=C#, ..., 11=B.
    pub tonic: u8,
    /// Минорная тональность?
    pub minor: bool,
    pub bpm: f32,
    #[serde(default)]
    pub loudness: Option<Loudness>,
}

pub type SharedMeta = Arc<Mutex<HashMap<String, TrackMeta>>>;

const KRUMHANSL_MAJOR: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const KRUMHANSL_MINOR: [f32; 12] = [
    6.33, 2.68, 3.52, 5.19, 2.39, 3.66, 2.29, 4.90, 3.34, 2.47, 2.48, 3.47,
];

const TARGET_LUFS: f32 = -14.0;
const PEAK_CEILING_DBTP: f32 = -1.0;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Loudness {
    pub lufs: f32,
    pub peak_dbtp: f32,
}

impl Loudness {
    pub fn gain(self) -> f32 {
        let correction = (TARGET_LUFS - self.lufs).min(PEAK_CEILING_DBTP - self.peak_dbtp);
        10f32.powf(correction / 20.0)
    }
}

impl TrackMeta {
    /// Число по колесу Камелота (1..12).
    pub fn camelot_num(&self) -> u8 {
        let relative_major = (self.tonic as i32 + if self.minor { 3 } else { 0 }) % 12;
        (1 + (7 + relative_major * 7).rem_euclid(12)) as u8
    }

    /// Строка вида «8A» / «8B».
    pub fn camelot(&self) -> String {
        format!("{}{}", self.camelot_num(), if self.minor { 'A' } else { 'B' })
    }

    /// Совместимость двух тональностей: 0 — идеально, 3 — плохо.
    pub fn key_compat(a_tonic: u8, a_minor: bool, b_tonic: u8, b_minor: bool) -> u32 {
        if a_tonic == b_tonic && a_minor == b_minor { return 0; }
        let (major, minor) = if a_minor { (b_tonic, a_tonic) } else { (a_tonic, b_tonic) };
        if a_minor != b_minor && (major + 9) % 12 == minor { return 0; }
        if a_minor == b_minor && matches!(a_tonic.abs_diff(b_tonic), 5 | 7) { return 1; }
        3
    }

    pub fn mix_score(self, next: Self) -> f32 {
        let key = Self::key_compat(self.tonic, self.minor, next.tonic, next.minor);
        let tempo = if self.bpm > 0.0 && next.bpm > 0.0 {
            let octaves = (next.bpm / self.bpm).log2();
            (octaves - octaves.round()).abs()
        } else { 0.5 };
        key as f32 * 4.0 + tempo * 6.0
    }
}

pub fn store_path() -> std::path::PathBuf {
    crate::config_dir().join("meta.json")
}

pub fn load_store() -> SharedMeta {
    let map: HashMap<String, TrackMeta> = std::fs::read_to_string(store_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    Arc::new(Mutex::new(map))
}

pub fn save_store(store: &SharedMeta) {
    if let Ok(map) = store.lock() {
        let path = store_path();
        if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
        if let Ok(json) = serde_json::to_vec(&*map) {
            let temp = path.with_extension("json.tmp");
            if std::fs::write(&temp, json).is_ok() { let _ = std::fs::rename(temp, path); }
        }
    }
}

/// Measure the original channels over the full file, retaining a bounded mono preview for key/BPM.
pub fn analyze(path: &Path) -> Option<TrackMeta> {
    let file = std::fs::File::open(path).ok()?;
    if path.extension().is_some_and(|ext| ext == "mp4") {
        analyze_source(SymphoniaSource::new(file).ok()?)
    } else {
        analyze_source(Decoder::new(BufReader::new(file)).ok()?)
    }
}

fn analyze_source<S: Source<Item = i16>>(source: S) -> Option<TrackMeta> {
    use ebur128::{EbuR128, Mode};
    let channels = source.channels() as usize;
    let rate = source.sample_rate();
    let mut meter = EbuR128::new(channels as u32, rate, Mode::I | Mode::TRUE_PEAK | Mode::HISTOGRAM).ok()?;
    let preview_limit = rate as usize * 90;
    let mut mono = Vec::new();
    let chunk_size = 4096 * channels;
    let mut chunk = Vec::with_capacity(chunk_size);
    let mut source = source;
    loop {
        chunk.clear();
        chunk.extend(source.by_ref().take(chunk_size));
        let complete = chunk.len() / channels * channels;
        if complete == 0 { break; }
        let frames = &chunk[..complete];
        meter.add_frames_i16(frames).ok()?;
        let remaining = preview_limit.saturating_sub(mono.len());
        mono.extend(frames.chunks_exact(channels).take(remaining).map(|frame| {
            frame.iter().map(|s| *s as f32).sum::<f32>() / (32768.0 * channels as f32)
        }));
    }
    let peak = (0..channels as u32).filter_map(|channel| meter.true_peak(channel).ok()).fold(0.0_f64, f64::max);
    let lufs = meter.loudness_global().ok()? as f32;
    if !lufs.is_finite() || peak <= 0.0 { return None; }
    let (tonic, minor) = detect_key(&mono, rate).unwrap_or((0, false));
    Some(TrackMeta {
        tonic, minor, bpm: detect_bpm(&mono, rate),
        loudness: Some(Loudness { lufs, peak_dbtp: (20.0 * peak.log10()) as f32 }),
    })
}

fn detect_key(mono: &[f32], sr: u32) -> Option<(u8, bool)> {
    // Гёрцель по 24 полутонам (C3..B4), свёртка в 12 классов высоты.
    const WIN: usize = 8192;
    let base = 130.813; // C3
    let mut freqs = [0f32; 24];
    for k in 0..24 {
        freqs[k] = base * 2f32.powf(k as f32 / 12.0);
    }
    let mut chroma = [0f64; 12];
    let mut windows = 0usize;
    let step = WIN / 2;
    let mut start = 0usize;
    while start + WIN <= mono.len() && windows < 120 {
        let w = &mono[start..start + WIN];
        for (k, &f) in freqs.iter().enumerate() {
            let coeff = 2.0 * (2.0 * std::f32::consts::PI * f / sr as f32).cos();
            let mut s1 = 0f32;
            let mut s2 = 0f32;
            for &v in w {
                let s0 = v + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let power = (s1 as f64) * (s1 as f64) + (s2 as f64) * (s2 as f64) - (coeff as f64) * (s1 as f64) * (s2 as f64);
            chroma[k % 12] += power.max(0.0);
        }
        windows += 1;
        start += step;
    }
    if windows == 0 {
        return None;
    }
    // нормализуем и коррелируем с профилями
    let sum: f64 = chroma.iter().sum();
    if sum <= 0.0 {
        return None;
    }
    for c in chroma.iter_mut() {
        *c /= sum;
    }
    let corr = |profile: &[f32; 12], shift: usize| -> f64 {
        let mut acc = 0.0;
        for i in 0..12 {
            let v = chroma[(i + shift) % 12];
            let p = profile[i] as f64 / 71.0; // ~норма профиля
            acc += v * p;
        }
        acc
    };
    let mut best: (u8, bool, f64) = (0, false, f64::MIN);
    for shift in 0..12 {
        let maj = corr(&KRUMHANSL_MAJOR, shift);
        let min = corr(&KRUMHANSL_MINOR, shift);
        if maj > best.2 {
            best = (shift as u8, false, maj);
        }
        if min > best.2 {
            best = (shift as u8, true, min);
        }
    }
    Some((best.0, best.1))
}

fn detect_bpm(mono: &[f32], sr: u32) -> f32 {
    // Огибающая энергии (hop 512), onset = полуволновая разность минус скользящее среднее.
    const HOP: usize = 512;
    let n_env = mono.len() / HOP;
    if n_env < 64 {
        return 0.0;
    }
    let mut env = Vec::with_capacity(n_env);
    for i in 0..n_env {
        let w = &mono[i * HOP..(i + 1) * HOP];
        let r: f32 = w.iter().map(|x| x * x).sum::<f32>() / HOP as f32;
        env.push(r.sqrt());
    }
    let mut onset = vec![0f32; n_env];
    for i in 1..n_env {
        onset[i] = (env[i] - env[i - 1]).max(0.0);
    }
    // скользящее среднее
    let win = 32usize;
    let mut smooth = vec![0f32; n_env];
    for i in 0..n_env {
        let a = i.saturating_sub(win);
        let b = (i + win).min(n_env);
        smooth[i] = onset[a..b].iter().sum::<f32>() / (b - a) as f32;
    }
    for i in 0..n_env {
        onset[i] = (onset[i] - smooth[i]).max(0.0);
    }
    // автокорреляция по лагам 60..180 BPM
    let fps = sr as f32 / HOP as f32;
    let lag_min = (fps * 60.0 / 180.0) as usize;
    let lag_max = (fps * 60.0 / 60.0) as usize;
    let mut best_lag = 0usize;
    let mut best_val = 0f32;
    for lag in lag_min..=lag_max.min(n_env / 2) {
        let mut acc = 0f32;
        for i in 0..(n_env - lag) {
            acc += onset[i] * onset[i + lag];
        }
        // лёгкая штрафная за очень длинные лаги
        let score = acc / (n_env - lag) as f32;
        if score > best_val {
            best_val = score;
            best_lag = lag;
        }
    }
    if best_lag == 0 {
        return 0.0;
    }
    let bpm = 60.0 * fps / best_lag as f32;
    // приводим в диапазон 70..170 (двойной/половинный темп)
    let mut bpm = bpm;
    while bpm < 70.0 {
        bpm *= 2.0;
    }
    while bpm > 170.0 {
        bpm /= 2.0;
    }
    bpm
}

#[cfg(test)]
mod harmonic_tests {
    use super::*;
    fn key(tonic: u8, minor: bool) -> TrackMeta {
        TrackMeta { tonic, minor, bpm: 120.0, loudness: None }
    }
    #[test]
    fn relative_keys_share_a_camelot_number() {
        for tonic in 0..12 {
            let major = key(tonic, false).camelot_num();
            assert!((1..=12).contains(&major), "invalid Camelot number {major}");
            assert_eq!(major, key((tonic + 9) % 12, true).camelot_num());
        }
        assert_eq!(key(0, false).camelot(), "8B");
        assert_eq!(key(9, true).camelot(), "8A");
    }
    #[test]
    fn unrelated_mode_pair_is_not_mistaken_for_relative_keys() {
        assert_eq!(TrackMeta::key_compat(0, false, 9, true), 0);
        assert_ne!(TrackMeta::key_compat(0, false, 3, true), 0);
    }
}

#[cfg(test)]
mod loudness_tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;

    #[test]
    fn quiet_and_loud_stereo_material_reach_the_same_lufs_even_in_antiphase() {
        for amplitude in [0.045_f32, 0.65] {
            let samples: Vec<i16> = (0..96_000).flat_map(|i| {
                let phase = i as f32 * std::f32::consts::TAU * 1000.0 / 48000.0;
                let sample = (amplitude * phase.sin() * i16::MAX as f32) as i16;
                [sample, -sample]
            }).collect();
            let measured = analyze_source(SamplesBuffer::new(2, 48_000, samples)).unwrap().loudness.unwrap();
            assert!((measured.lufs + 20.0 * measured.gain().log10() - TARGET_LUFS).abs() < 0.15);
        }
    }

    #[test]
    fn sparse_peaks_limit_gain() {
        let measured = Loudness { lufs: -25.0, peak_dbtp: -2.0 };
        assert!((measured.peak_dbtp + 20.0 * measured.gain().log10() - PEAK_CEILING_DBTP).abs() < 0.01);
    }
}
