//! Аудиоплеер: кэш-скачивание, DSP (EQ/нормализация/кроссфейд), анализ треков.

use crate::dsp::{DspSource, SharedEq};
use crate::meta::{self, SharedMeta, TrackMeta};
use crate::sc;
use crate::track::Track;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source as RodioSource};
use std::fs::File;
use std::io::BufReader;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use std::time::Duration;

pub enum PlayerEvent {
    /// Трек скачан в файл — можно запускать.
    Ready(PathBuf),
    /// Ошибка скачивания.
    DownloadError(PathBuf, String),
    Prepared(PathBuf, bool),
    Analyzed(String),
    /// Прогресс скачивания (0..1).
    DownloadProgress(f32),
}

struct Deck {
    sink: Sink,
    fade_out_ms: Arc<AtomicU32>,
    gain: Arc<AtomicU32>,
}

const LOOKAHEAD: usize = 4;
const MIX_FADE_SECONDS: f32 = 6.0;

pub struct Player {
    _stream: OutputStream,
    handle: OutputStreamHandle,
    http: reqwest::blocking::Client,
    tx: Sender<PlayerEvent>,
    events: Receiver<PlayerEvent>,

    sink: Option<Sink>,
    fading: Option<Sink>,
    normalization: Option<(String, Arc<AtomicU32>)>,
    fading_normalization: Option<(String, Arc<AtomicU32>)>,
    sc_id: String,
    fade_out_ms: Option<Arc<AtomicU32>>,
    preparing: HashSet<PathBuf>,
    failed_prefetch: HashSet<PathBuf>,
    analyses: HashSet<String>,
    analysis_failed: HashSet<String>,
    pending_start: Option<(PathBuf, f32)>,
    pub mix: bool,
    pub queue: Vec<Track>,
    pub index: Option<usize>,
    /// Бесконечный режим («волна»).
    pub endless: bool,
    waiting_for_wave: bool,
    pub smart_continuation: bool,
    waiting_for_smart: bool,
    pub playback_epoch: u64,

    pub volume: f32,
    pub paused: bool,
    pub downloading: bool,
    pub download_progress: f32,

    /// 10-полосный EQ (живой, общий с UI).
    pub eq: SharedEq,
    /// Нормализация громкости (одна громкость для всех треков).
    pub normalize: bool,
    /// Длительность кроссфейда, сек (0 = выкл).
    pub crossfade: f32,
    /// Кэш анализа: тональность/BPM/RMS.
    pub meta: SharedMeta,

    offset: Duration,
    pause_pos: Duration,
    current_path: Option<PathBuf>,
    decode_error: Option<String>,
}

impl Player {
    pub fn new() -> Self {
        let (stream, handle) =
            OutputStream::try_default().expect("не найдено аудиоустройство");
        let (tx, events) = std::sync::mpsc::channel();
        let http = reqwest::blocking::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0 Safari/537.36")
            .timeout(Duration::from_secs(90))
            .build()
            .expect("http-клиент");
        Self {
            _stream: stream,
            handle,
            http,
            tx,
            events,
            sink: None,
            fading: None,
            normalization: None,
            fading_normalization: None,
            sc_id: sc::DEFAULT_CLIENT_ID.to_string(),
            fade_out_ms: None,
            preparing: HashSet::new(),
            failed_prefetch: HashSet::new(),
            analyses: HashSet::new(),
            analysis_failed: HashSet::new(),
            pending_start: None,
            mix: false,
            queue: vec![],
            index: None,
            endless: false,
            waiting_for_wave: false,
            smart_continuation: false,
            waiting_for_smart: false,
            playback_epoch: 0,
            volume: 0.8,
            paused: false,
            downloading: false,
            download_progress: 0.0,
            eq: std::sync::Arc::new(crate::dsp::EqState::new(false, 0.0, [0.0; 10])),
            normalize: false,
            crossfade: 0.0,
            meta: meta::load_store(),
            offset: Duration::ZERO,
            pause_pos: Duration::ZERO,
            current_path: None,
            decode_error: None,
        }
    }

    pub fn current(&self) -> Option<&Track> {
        self.index.map(|i| &self.queue[i])
    }

    pub fn duration(&self) -> Duration {
        self.current()
            .map(|t| Duration::from_secs(t.duration as u64))
            .unwrap_or_default()
    }

    pub fn position(&self) -> Duration {
        if self.paused {
            self.pause_pos
        } else {
            self.offset + self.sink.as_ref().map(Sink::get_pos).unwrap_or_default()
        }
    }

    pub fn is_finished(&self) -> bool {
        match &self.sink {
            Some(s) => s.empty(),
            None => false,
        }
    }

    pub fn take_decode_error(&mut self) -> Option<String> {
        self.decode_error.take()
    }

    /// Идёт ли сейчас кроссфейд.
    pub fn is_crossfading(&self) -> bool {
        self.fading.is_some()
    }

    pub fn poll(&mut self) -> Option<PlayerEvent> {
        match self.events.try_recv() {
            Ok(ev) => Some(ev),
            Err(_) => None,
        }
    }

    pub fn accepts(&self, path: &PathBuf) -> bool {
        self.current_path.as_deref() == Some(path.as_path())
    }

    pub fn play_queue(&mut self, queue: Vec<Track>, index: usize) {
        if queue.is_empty() || index >= queue.len() {
            self.stop();
            return;
        }
        self.queue = queue;
        self.failed_prefetch.clear();
        self.index = Some(index);
        self.endless = false;
        self.smart_continuation = false;
        self.waiting_for_smart = false;
        self.waiting_for_wave = false;
        self.start_current(0.06); // короткий fade против щелчка
    }

    pub fn waiting_for_wave(&self) -> bool { self.waiting_for_wave }

    pub fn append_wave(&mut self, tracks: Vec<Track>) {
        let Some(index) = self.index.filter(|_| self.endless && !tracks.is_empty()) else { return; };
        let prune = index.saturating_sub(crate::wave::QUEUE_LOOKBACK);
        self.queue.drain(..prune);
        self.index = Some(index - prune);
        self.queue.extend(tracks);
        if self.waiting_for_wave {
            self.advance();
        }
    }

    pub fn waiting_for_smart(&self) -> bool { self.waiting_for_smart }

    pub fn resume_smart_tail(&mut self) {
        if self.waiting_for_smart && self.index.is_some_and(|i| i + 1 < self.queue.len()) {
            self.advance();
        }
    }

    pub fn retry_current(&mut self) {
        self.start_current(0.06);
    }

    pub fn skip(&mut self) { self.advance(); }

    pub fn next(&mut self) {
        if self.mix && !self.paused && !self.downloading {
            if self.fading.is_none() && self.try_transition(2.0, false) { return; }
            if let Some(i) = self.index {
                if let Some(target) = self.mix_candidate(i) { self.queue[i + 1..=target].rotate_right(1); }
            }
        }
        self.advance();
    }

    fn advance(&mut self) {
        self.kill_fade();
        if let Some(i) = self.index {
            if i + 1 < self.queue.len() {
                self.index = Some(i + 1);
                self.start_current(0.06);
            } else if self.smart_continuation || self.endless {
                if !self.waiting_for_smart && !self.waiting_for_wave {
                    self.offset = self.position();
                    self.playback_epoch = self.playback_epoch.wrapping_add(1);
                    self.pending_start = None;
                    self.sink = None;
                    self.normalization = None;
                    self.current_path = None;
                    self.downloading = false;
                    self.paused = false;
                    self.waiting_for_smart = self.smart_continuation;
                    self.waiting_for_wave = self.endless;
                }
            } else {
                self.stop();
            }
        }
    }

    pub fn prev(&mut self) {
        self.kill_fade();
        if (self.waiting_for_smart || self.waiting_for_wave) && self.index.is_some() {
            self.start_current(0.06);
            return;
        }
        if let Some(i) = self.index {
            if self.position() > Duration::from_secs(3) {
                self.seek(Duration::ZERO);
            } else if i > 0 {
                self.index = Some(i - 1);
                self.start_current(0.06);
            } else {
                self.seek(Duration::ZERO);
            }
        }
    }

    pub fn stop(&mut self) {
        self.playback_epoch = self.playback_epoch.wrapping_add(1);
        self.waiting_for_smart = false;
        self.waiting_for_wave = false;
        self.kill_fade();
        self.pending_start = None;
        self.sink = None;
        self.normalization = None;
        self.index = None;
        self.current_path = None;
        self.downloading = false;
        self.paused = false;
    }

    pub fn toggle(&mut self) {
        if self.waiting_for_wave {
            self.retry_current();
            return;
        }
        if self.downloading {
            return;
        }
        match &self.sink {
            Some(s) if !self.paused => {
                self.pause_pos = self.position();
                s.pause();
                if let Some(f) = &self.fading {
                    f.pause();
                }
                self.paused = true;
            }
            Some(_) => {
                if let Some(s) = &self.sink {
                    s.play();
                }
                if let Some(f) = &self.fading {
                    f.play();
                }
                self.paused = false;
            }
            None => {}
        }
    }

    pub fn seek(&mut self, pos: Duration) {
        if self.sink.is_none() || self.downloading {
            return;
        }
        let path = match self.current_path.clone() {
            Some(p) => p,
            None => return,
        };
        self.kill_fade();
        let clamped = pos.min(self.duration());
        self.sink = None;
        let ok = if is_fmp4(&path) {
            self.start_file_mp4(&path, Some(clamped), 0.06)
        } else {
            self.start_file_mp3(&path, Some(clamped), 0.15)
        };
        self.offset = clamped;
        self.pause_pos = clamped;
        if ok && self.paused {
            if let Some(s) = &self.sink {
                s.pause();
            }
        }
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        if let Some(s) = &self.sink { s.set_volume(self.volume); }
        if let Some(s) = &self.fading { s.set_volume(self.volume); }
    }

    pub fn tick(&mut self) {
        if self.fading.as_ref().is_some_and(Sink::empty) {
            self.fading = None;
            self.fading_normalization = None;
        }
        self.update_normalization();
        let duration = self.configured_fade();
        if duration > 0.05 || self.normalize || self.smart_continuation || self.endless { self.prepare_upcoming(); }
        if duration <= 0.05 { return; }
        if self.fading.is_some() || self.paused || self.downloading || self.is_finished() {
            return;
        }
        let remaining = self.duration().saturating_sub(self.position()).as_secs_f32();
        if remaining <= duration && remaining >= 0.2 {
            self.try_transition(remaining, true);
        }
    }

    pub fn configured_fade(&self) -> f32 {
        if self.mix && self.crossfade <= 0.05 { MIX_FADE_SECONDS } else { self.crossfade }
    }

    pub fn upcoming(&self) -> Option<&Track> {
        let i = self.index?;
        let next = self.mix_candidate(i).unwrap_or(i + 1);
        self.queue.get(next)
    }

    pub fn mix_ready_count(&self) -> usize {
        let Some(index) = self.index else { return 0; };
        let Ok(meta) = self.meta.lock() else { return 0; };
        self.queue.iter().skip(index + 1).take(LOOKAHEAD)
            .filter(|track| meta.contains_key(&track.full_id()) && cached(&cache_path(track))).count()
    }

    fn mix_candidate(&self, index: usize) -> Option<usize> {
        if !self.mix { return None; }
        let meta = self.meta.lock().ok()?;
        let current = *meta.get(&self.queue.get(index)?.full_id())?;
        let scores = self.queue.iter().skip(index + 1).take(LOOKAHEAD).map(|track| {
            if !cached(&cache_path(track)) { return None; }
            Some(current.mix_score(*meta.get(&track.full_id())?))
        });
        best_candidate(scores).map(|relative| index + 1 + relative)
    }

    fn try_transition(&mut self, seconds: f32, at_end: bool) -> bool {
        let Some(index) = self.index else { return false; };
        if self.sink.as_ref().is_none_or(Sink::empty) { return false; }
        let harmonic = self.mix_candidate(index);
        let target = harmonic.unwrap_or(index + 1);
        let Some(track) = self.queue.get(target) else { return false; };
        let path = cache_path(track);
        if !cached(&path) || self.failed_prefetch.contains(&path) { return false; }
        if self.normalize && self.meta_of(track).and_then(|m| m.loudness).is_none()
            && !self.analysis_failed.contains(&track.full_id()) { return false; }
        // Keep dissonant/unknown pairs overlapped for less time.
        let compatible = self.current().and_then(|t| self.meta_of(t)).zip(self.meta_of(track))
            .is_some_and(|(a,b)| a.mix_score(b) < 8.0);
        let seconds = seconds.min(track.duration as f32 / 3.0);
        if self.mix && !compatible && at_end && seconds > 1.3 { return false; }
        let seconds = if self.mix && !compatible { seconds.min(1.3) } else { seconds };
        let Ok(source) = File::open(&path).map_err(|e| e.to_string())
            .and_then(crate::symph::SymphoniaSource::new) else {
                self.failed_prefetch.insert(path);
                return false;
            };
        let Ok(next) = self.make_deck(source, self.norm_gain_for(track), seconds, true) else { return false; };
        // Start both envelopes only after the incoming deck is decoded and armed.
        if let Some(flag) = self.fade_out_ms.take() {
            flag.store((seconds * 1000.0).max(1.0) as u32, Ordering::Relaxed);
        }
        self.fading = self.sink.take();
        self.fading_normalization = self.normalization.take();
        self.normalization = Some((track.full_id(), next.gain));
        self.fade_out_ms = Some(next.fade_out_ms);
        next.sink.play();
        self.sink = Some(next.sink);
        self.queue[index + 1..=target].rotate_right(1);
        self.index = Some(index + 1);
        self.current_path = Some(path);
        self.playback_epoch = self.playback_epoch.wrapping_add(1);
        self.offset = Duration::ZERO;
        self.pause_pos = Duration::ZERO;
        self.download_progress = 1.0;
        true
    }

    fn prepare_upcoming(&mut self) {
        if self.downloading && self.pending_start.is_none() { return; }
        let Some(index) = self.index else { return; };
        let count = if self.mix { LOOKAHEAD } else { 1 };
        let candidates: Vec<_> = self.queue.iter().skip(index + 1).take(count).cloned().collect();
        for track in candidates {
            let path = cache_path(&track);
            if cached(&path) {
                if self.mix || self.normalize { self.analyze_track(track, path); }
            } else if self.preparing.len() < 2 && !self.failed_prefetch.contains(&path)
                && self.preparing.insert(path.clone()) {
                let tx = self.tx.clone();
                let http = self.http.clone();
                let client_id = self.sc_id.clone();
                thread::spawn(move || {
                    let (quiet, _ignored) = std::sync::mpsc::channel();
                    let ok = download_with_metadata(&http, track, &client_id, &path, &quiet).is_ok();
                    let _ = tx.send(PlayerEvent::Prepared(path, ok));
                });
            }
        }
    }

    pub fn on_prepared(&mut self, path: PathBuf, ok: bool) {
        self.preparing.remove(&path);
        if !ok { self.failed_prefetch.insert(path.clone()); }
        if self.downloading && self.accepts(&path) {
            if ok && self.pending_start.is_none() { self.on_ready(path); }
            else if ok { return; }
            else if let Some(track) = self.current().cloned() { self.spawn_download(track, path); }
        }
    }

    fn kill_fade(&mut self) {
        self.fading_normalization = None;
        if let Some(s) = self.fading.take() { s.stop(); }
    }

    // --- внутреннее ---

    fn start_current(&mut self, fade_secs: f32) {
        let idx = match self.index {
            Some(i) if i < self.queue.len() => i,
            _ => {
                self.stop();
                return;
            }
        };
        let track = self.queue[idx].clone();
        self.playback_epoch = self.playback_epoch.wrapping_add(1);
        self.waiting_for_smart = false;
        self.waiting_for_wave = false;
        self.decode_error = None;
        self.kill_fade();
        self.pending_start = None;
        self.sink = None;
        self.normalization = None;
        self.offset = Duration::ZERO;
        self.pause_pos = Duration::ZERO;
        self.paused = false;
        self.downloading = true;
        self.download_progress = 0.0;

        let path = cache_path(&track);
        self.current_path = Some(path.clone());

        if cached(&path) {
            self.start_cached(path, fade_secs);
        } else if !self.preparing.contains(&path) {
            self.spawn_download(track, path);
        }
    }

    pub fn measuring_loudness(&self) -> bool { self.pending_start.is_some() }

    fn start_cached(&mut self, path: PathBuf, fade: f32) {
        let Some(track) = self.current().cloned() else { return; };
        let id = track.full_id();
        if self.normalize && self.meta_of(&track).and_then(|m| m.loudness).is_none()
            && !self.analysis_failed.contains(&id) {
            self.pending_start = Some((path.clone(), fade));
            self.download_progress = 1.0;
            self.analyze_track(track, path);
            return;
        }
        self.downloading = false;
        if self.start_by_extension(&path, None, fade) {
            self.analyze_track(track, path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }

    fn analyze_track(&mut self, track: Track, path: PathBuf) {
        if !cached(&path) || self.meta_of(&track).is_some_and(|m| m.loudness.is_some()) { return; }
        let id = track.full_id();
        if self.analysis_failed.contains(&id) || !self.analyses.insert(id.clone()) { return; }
        let store = self.meta.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            if let Some(data) = meta::analyze(&path) {
                if let Ok(mut map) = store.lock() { map.insert(id.clone(), data); }
            }
            let _ = tx.send(PlayerEvent::Analyzed(id));
            meta::save_store(&store);
        });
    }

    pub fn on_analyzed(&mut self, id: String) {
        self.analyses.remove(&id);
        if self.meta.lock().is_ok_and(|map| map.get(&id).and_then(|m| m.loudness).is_none()) {
            self.analysis_failed.insert(id.clone());
        }
        if self.current().is_some_and(|track| track.full_id() == id) {
            if let Some((path, fade)) = self.pending_start.take() { self.start_cached(path, fade); }
        }
        self.update_normalization();
    }

    fn start_by_extension(&mut self, path: &PathBuf, seek_to: Option<Duration>, fade_secs: f32) -> bool {
        if is_fmp4(path) {
            self.start_file_mp4(path, seek_to, fade_secs)
        } else {
            self.start_file_mp3(path, seek_to, fade_secs)
        }
    }

    fn spawn_download(&mut self, track: Track, path: PathBuf) {
        self.downloading = true;
        self.download_progress = 0.0;
        let tx = self.tx.clone();
        let http = self.http.clone();
        let client_id = self.sc_id.clone();
        thread::spawn(move || {
            if let Err(e) = download_with_metadata(&http, track, &client_id, &path, &tx) {
                let _ = tx.send(PlayerEvent::DownloadError(path, e));
            }
        });
    }

    /// Вызывается из UI по событию Ready.
    pub fn on_ready(&mut self, path: PathBuf) {
        if self.downloading && self.pending_start.is_none() { self.start_cached(path, 0.06); }
    }

    pub fn on_download_error(&mut self, e: String) {
        self.downloading = false;
        self.decode_error = Some(format!("скачивание: {}", e));
    }

    fn start_file_mp3(&mut self, path: &PathBuf, seek_to: Option<Duration>, fade_secs: f32) -> bool {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(e) => {
                self.decode_error = Some(format!("файл: {}", e));
                return false;
            }
        };
        let skip = seek_to.unwrap_or(self.offset);
        let src = match Decoder::new(BufReader::new(file)) {
            Ok(d) => d.skip_duration(skip),
            Err(e) => {
                self.decode_error = Some(format!("декодирование: {}", e));
                return false;
            }
        };
        self.append_source(src, fade_secs)
    }

    fn start_file_mp4(&mut self, path: &PathBuf, seek_to: Option<Duration>, fade_secs: f32) -> bool {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(e) => {
                self.decode_error = Some(format!("файл: {}", e));
                return false;
            }
        };
        let mut src = match crate::symph::SymphoniaSource::new(file) {
            Ok(s) => s,
            Err(e) => {
                self.decode_error = Some(format!("mp4: {}", e));
                return false;
            }
        };
        if let Some(pos) = seek_to {
            if let Err(e) = src.seek(pos) {
                self.decode_error = Some(e);
                return false;
            }
        }
        self.append_source(src, fade_secs)
    }

    pub fn set_normalize(&mut self, on: bool) {
        self.normalize = on;
        if !on {
            if let Some((path, fade)) = self.pending_start.take() { self.start_cached(path, fade); }
        }
        self.update_normalization();
    }

    pub fn set_soundcloud_id(&mut self, client_id: String) {
        self.sc_id = client_id;
    }

    fn update_normalization(&self) {
        if self.normalization.is_none() && self.fading_normalization.is_none() { return; }
        let Ok(store) = self.meta.lock() else { return; };
        for (track_id, target) in self.normalization.iter().chain(self.fading_normalization.iter()) {
            let gain = if self.normalize {
                store.get(track_id).and_then(|m| m.loudness).map_or(1.0, meta::Loudness::gain)
            } else { 1.0 };
            target.store(gain.to_bits(), Ordering::Relaxed);
        }
    }

    /// Нормализация: усиление из анализа трека (если включена).
    fn norm_gain_for(&self, t: &Track) -> f32 {
        if !self.normalize {
            return 1.0;
        }
        if let Ok(store) = self.meta.lock() {
            if let Some(m) = store.get(&t.full_id()) {
                return m.loudness.map_or(1.0, meta::Loudness::gain);
            }
        }
        1.0
    }

    fn make_deck<S>(&self, src: S, gain: f32, seconds: f32, paused: bool) -> Result<Deck, String>
    where S: RodioSource<Item = i16> + Send + 'static {
        let sink = Sink::try_new(&self.handle).map_err(|e| format!("Аудиовыход: {e}"))?;
        if paused { sink.pause(); }
        let fade_out_ms = Arc::new(AtomicU32::new(0));
        let gain = Arc::new(AtomicU32::new(gain.to_bits()));
        let dsp = DspSource::new(src, self.eq.clone(), gain.clone(), seconds, fade_out_ms.clone());
        sink.set_volume(self.volume);
        sink.append(dsp);
        Ok(Deck { sink, fade_out_ms, gain })
    }

    fn append_source<S>(&mut self, src: S, fade_secs: f32) -> bool
    where S: RodioSource<Item = i16> + Send + 'static {
        let gain = self.current().map(|t| self.norm_gain_for(t)).unwrap_or(1.0);
        match self.make_deck(src, gain, fade_secs, self.paused) {
            Ok(deck) => {
                self.normalization = self.current().map(|track| (track.full_id(), deck.gain));
                self.fade_out_ms = Some(deck.fade_out_ms);
                self.sink = Some(deck.sink);
                true
            }
            Err(error) => { self.decode_error = Some(error); false }
        }
    }

    /// Есть ли мета (тональность/BPM) для трека.
    pub fn meta_of(&self, t: &Track) -> Option<TrackMeta> {
        self.meta.lock().ok().and_then(|s| s.get(&t.full_id()).copied())
    }
}

fn download_with_metadata(http: &reqwest::blocking::Client, mut track: Track, client_id: &str, path: &Path, tx: &Sender<PlayerEvent>) -> Result<(), String> {
    if track.sc.is_none() {
        track = sc::refresh_track(http, client_id, track.id)?;
    }
    sc::download_track(http, &track, path, tx)
}

fn is_fmp4(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("mp4")
}

fn cache_path(track: &Track) -> PathBuf {
    let dir = std::env::temp_dir().join("vk-music");
    dir.join(format!("sc_{}.mp4", track.id))
}


fn cached(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|info| info.len() > 1024)
}

fn best_candidate(scores: impl Iterator<Item = Option<f32>>) -> Option<usize> {
    scores.enumerate().filter_map(|(i, score)| score.map(|score| (i, score)))
        .min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_next_at_the_end_keeps_the_session_until_refill_arrives() {
        let mut p = Player::new();
        let seed = crate::wave::Seed::weighted(&crate::track::Track {
            id: 1, source: crate::track::Source::Sc, owner_id: 0,
            artist: "Seed".into(), title: "Seed".into(), duration: 40, artwork: None,
            url: String::new(), sc: None,
        }, 3.0);
        p.queue.push(seed.placeholder());
        p.index = Some(0);
        p.smart_continuation = true;
        for _ in 0..6 { p.next(); }
        assert_eq!(p.current().map(|t| t.id), Some(1));
        assert!(p.waiting_for_smart());
        let next = Track { id: 2, ..p.queue[0].clone() };
        p.queue.push(next);
        p.resume_smart_tail();
        assert_eq!(p.current().map(|t| t.id), Some(2));
        assert!(!p.waiting_for_smart());
    }
    #[test]
    fn repeated_next_at_wave_tail_keeps_the_current_track() {
        let mut p = Player::new();
        p.queue.push(wave_track(101, "A"));
        p.index = Some(0);
        p.endless = true;
        p.offset = Duration::from_secs(17);
        for _ in 0..6 { p.next(); }
        assert_eq!(p.current().map(|t| t.id), Some(101));
        assert_eq!(p.position(), Duration::from_secs(17));
        let epoch = p.playback_epoch;
        assert!(p.waiting_for_wave());
        assert!(!p.is_finished());
        p.append_wave(vec![wave_track(102, "B")]);
        assert_eq!(p.current().map(|t| t.id), Some(102));
        assert_eq!(p.queue.iter().map(|t| t.id).collect::<Vec<_>>(), [101, 102]);
        assert_eq!(p.playback_epoch, epoch + 1);
        assert!(!p.waiting_for_wave());
    }

    #[test]
    fn appending_a_wave_batch_keeps_the_live_audio_clock_advancing() {
        use rodio::Source;
        let mut p = Player::new();
        p.queue = vec![wave_track(101, "A"), wave_track(102, "B")];
        p.index = Some(0);
        p.endless = true;
        p.set_volume(0.0);
        let audio = rodio::source::SineWave::new(440.0).take_duration(Duration::from_secs(5)).convert_samples::<i16>();
        assert!(p.append_source(audio, 0.06));
        let elapsed = |player: &Player, threshold| {
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while player.position() < threshold && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(player.position() >= threshold);
        };
        elapsed(&p, Duration::from_millis(100));
        let before = p.position();
        let epoch = p.playback_epoch;
        p.append_wave(vec![wave_track(103, "C")]);
        assert_eq!(p.current().map(|t| t.id), Some(101));
        assert_eq!(p.playback_epoch, epoch);
        assert!(p.position() >= before);
        elapsed(&p, before + Duration::from_millis(150));
    }

    fn wave_track(id: i64, artist: &str) -> Track {
        Track {
            id, source: crate::track::Source::Sc, owner_id: 0,
            artist: artist.into(), title: format!("Track {id}"), duration: 40, artwork: None,
            url: String::new(), sc: None,
        }
    }

    #[test]
    fn mix_uses_best_ready_track_and_keeps_queue_order_on_a_tie() {
        assert_eq!(best_candidate([None, Some(4.2), Some(0.1), Some(0.1)].into_iter()), Some(2));
        assert_eq!(best_candidate([None, None].into_iter()), None);
    }
    #[test]
    fn fade_envelopes_have_clean_endpoints_and_similar_midpoint_levels() {
        let gain = crate::dsp::fade_gain;
        assert_eq!(gain(0.0, true), 0.0);
        assert!(gain(1.0, false).abs() < 0.0001);
        assert_eq!(gain(0.0, false), 1.0);
        assert_eq!(gain(1.0, true), 1.0);
        assert!((gain(0.5, true) - gain(0.5, false)).abs() < 0.0001);
    }
}
