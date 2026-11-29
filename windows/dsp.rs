//! DSP-цепочка: 10-полосный эквалайзер (пиковые би-квад-фильтры),
//! нормализация громкости, fade-in для кроссфейда и мягкий лимитер.

use rodio::Source;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Частоты полос эквалайзера (Гц).
pub const EQ_BANDS: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

#[derive(Clone, Copy)]
struct Coeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

#[derive(Clone, Copy, Default)]
struct BqState {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

fn peaking(fs: f32, f0: f32, q: f32, dbgain: f32) -> Coeffs {
    let a = 10f32.powf(dbgain / 40.0);
    let w0 = 2.0 * std::f32::consts::PI * f0 / fs;
    let cw = w0.cos();
    let sw = w0.sin();
    let alpha = sw / (2.0 * q);
    let b0 = 1.0 + alpha * a;
    let b1 = -2.0 * cw;
    let b2 = 1.0 - alpha * a;
    let a0 = 1.0 + alpha / a;
    Coeffs {
        b0: b0 / a0,
        b1: b1 / a0,
        b2: b2 / a0,
        a1: (-2.0 * cw) / a0,
        a2: (1.0 - alpha / a) / a0,
    }
}

fn process_bq(c: Coeffs, st: &mut BqState, x: f32) -> f32 {
    let y = c.b0 * x + c.b1 * st.x1 + c.b2 * st.x2 - c.a1 * st.y1 - c.a2 * st.y2;
    st.x2 = st.x1;
    st.x1 = x;
    st.y2 = st.y1;
    st.y1 = y;
    y
}

/// Данные эквалайзера.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EqData {
    pub enabled: bool,
    pub preamp_db: f32,
    pub gains_db: [f32; 10],
}

/// Живое состояние эквалайзера: доступно UI и аудио-потоку.
pub struct EqState {
    data: std::sync::Mutex<EqData>,
    revision: AtomicU32,
}

impl EqState {
    pub fn new(enabled: bool, preamp_db: f32, gains_db: [f32; 10]) -> Self {
        Self {
            data: std::sync::Mutex::new(EqData { enabled, preamp_db, gains_db }),
            revision: AtomicU32::new(1),
        }
    }

    /// Изменить данные (помечает фильтры грязными).
    pub fn with<R>(&self, f: impl FnOnce(&mut EqData) -> R) -> R {
        let r = f(&mut self.data.lock().unwrap());
        self.revision.fetch_add(1, Ordering::Release);
        r
    }

    /// Снимок данных (без изменения).
    pub fn snapshot(&self) -> EqData {
        *self.data.lock().unwrap()
    }

    fn revision(&self) -> u32 {
        self.revision.load(Ordering::Acquire)
    }
}

pub type SharedEq = Arc<EqState>;

/// Мягкий лимитер (защита от клиппинга после EQ/усиления).
fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 {
        x
    } else if a >= 1.2 {
        x.signum() * 0.985
    } else {
        // плавный изгиб в зоне 0.8..1.2
        let t = (a - 0.8) / 0.4;
        let shaped = 0.8 + 0.185 * (1.0 - (1.0 - t) * (1.0 - t));
        x.signum() * shaped
    }
}

pub fn fade_gain(progress: f32, incoming: bool) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
    let angle = progress * std::f32::consts::FRAC_PI_2;
    // A small dip around the middle leaves headroom when the two signals sum.
    let (rise, fall) = angle.sin_cos();
    let headroom = (0.82 * (rise + fall)).max(1.0);
    if incoming { rise / headroom } else { fall / headroom }
}

/// Источник поверх декодера: EQ -> нормализация -> fade-in -> лимитер.
pub struct DspSource<S> {
    inner: S,
    ch: usize,
    coeffs: Vec<Coeffs>,   // [полоса][канал]
    states: Vec<BqState>,  // [полоса][канал]
    eq: SharedEq,
    gain: f32,
    gain_target: Arc<AtomicU32>,
    gain_smoothing: f32,
    master: f32,           // preamp
    fade_len: u64,         // длина fade-in в сэмплах
    revision: u32,
    outgoing: Arc<AtomicU32>,
    fade_out: Option<(u64, u64)>,
    frame_gain: f32,
    pos: u64,              // выдано сэмплов
}

impl<S: Source<Item = i16>> DspSource<S> {
    pub fn new(inner: S, eq: SharedEq, gain_target: Arc<AtomicU32>, fade_secs: f32, outgoing: Arc<AtomicU32>) -> Self {
        let ch = inner.channels().max(1) as usize;
        let sr = inner.sample_rate().max(1) as f32;
        let fade_len = (fade_secs.max(0.0) * sr * ch as f32) as u64;
        let mut s = Self {
            inner,
            ch,
            coeffs: Vec::with_capacity(10 * ch),
            states: vec![BqState::default(); 10 * ch],
            eq,
            gain: f32::from_bits(gain_target.load(Ordering::Relaxed)),
            gain_target,
            gain_smoothing: 1.0 - (-1.0 / (sr * 0.16)).exp(),
            master: 1.0,
            fade_len,
            revision: 0, outgoing, fade_out: None, frame_gain: 1.0, pos: 0,
        };
        s.rebuild_coeffs(sr);
        s
    }

    fn rebuild_coeffs(&mut self, sr: f32) {
        self.revision = self.eq.revision();
        let eqd = self.eq.snapshot();
        let eq_on = eqd.enabled;
        let pre = if eq_on { eqd.preamp_db } else { 0.0 };
        self.master = 10f32.powf(pre / 20.0);
        self.coeffs.clear();
        for (band_idx, &f0) in EQ_BANDS.iter().enumerate() {
            let g = if eq_on { eqd.gains_db[band_idx] } else { 0.0 };
            let f = f0.min(sr * 0.45);
            let c = peaking(sr, f, 1.1, g);
            for _ in 0..self.ch {
                self.coeffs.push(c);
            }
        }
    }
}

impl<S: Source<Item = i16>> Iterator for DspSource<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let ch = self.pos as usize % self.ch;
        if ch == 0 {
            let target = f32::from_bits(self.gain_target.load(Ordering::Relaxed));
            self.gain += (target - self.gain) * self.gain_smoothing;
            if (self.pos / self.ch as u64) % 128 == 0 && self.eq.revision() != self.revision {
                self.rebuild_coeffs(self.inner.sample_rate().max(1) as f32);
            }
            let fade_ms = self.outgoing.load(Ordering::Relaxed);
            if fade_ms > 0 && self.fade_out.is_none() {
                let samples = (fade_ms as u64 * self.inner.sample_rate() as u64 / 1_000)
                    .max(1) * self.ch as u64;
                self.fade_out = Some((self.pos, samples));
            }
            let incoming = if self.pos < self.fade_len {
                fade_gain(self.pos as f32 / self.fade_len as f32, true)
            } else { 1.0 };
            let outgoing = if let Some((start, length)) = self.fade_out {
                let elapsed = self.pos - start;
                if elapsed >= length { return None; }
                fade_gain(elapsed as f32 / length as f32, false)
            } else { 1.0 };
            self.frame_gain = incoming * outgoing;
        }
        let mut y = self.inner.next()? as f32 / 32768.0;
        for band in 0..10 {
            let idx = band * self.ch + ch;
            y = process_bq(self.coeffs[idx], &mut self.states[idx], y);
        }
        self.pos += 1;
        Some(soft_clip(y * self.gain * self.master) * self.frame_gain)
    }
}

impl<S: Source<Item = i16>> Source for DspSource<S> {
    fn current_frame_len(&self) -> Option<usize> {
        match self.fade_out {
            Some((start, len)) => {
                let remaining = (start + len).saturating_sub(self.pos) as usize;
                Some(self.inner.current_frame_len().unwrap_or(remaining).min(remaining))
            }
            None => self.inner.current_frame_len(),
        }
    }
    fn channels(&self) -> u16 {
        self.inner.channels()
    }
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        self.inner.total_duration()
    }
}

#[cfg(test)]
#[test]
fn normalization_updates_an_existing_source_smoothly() {
    let gain = Arc::new(AtomicU32::new(1.0_f32.to_bits()));
    let eq = Arc::new(EqState::new(false, 0.0, [0.0; 10]));
    let samples = rodio::buffer::SamplesBuffer::new(2, 48000, vec![4096_i16; 100_000]);
    let mut source = DspSource::new(samples, eq, gain.clone(), 0.0, Arc::new(AtomicU32::new(0)));
    let before = source.next().unwrap();
    source.next();
    gain.store(2.0_f32.to_bits(), Ordering::Relaxed);
    assert!((before - source.next().unwrap()).abs() < 0.001);
    let after = source.nth(96000).unwrap();
    assert!((after / before - 2.0).abs() < 0.015);
}
