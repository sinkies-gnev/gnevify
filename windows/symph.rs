//! Источник звука на symphonia для fMP4/AAC и MP3 (SoundCloud).
//! Обходить rodio::Decoder, который паникует на фрагментированном MP4.

use rodio::Source;
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymphError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

pub struct SymphoniaSource {
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    format: Box<dyn FormatReader>,
    track_id: u32,
    buffer: SampleBuffer<i16>,
    spec: symphonia::core::audio::SignalSpec,
    offset: usize, // сколько сэмплов из buffer уже отдано
    frames_total: Option<u64>,
}

impl SymphoniaSource {
    pub fn new(file: std::fs::File) -> Result<Self, String> {
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let hint = Hint::new();
        let format_opts = FormatOptions {
            enable_gapless: true,
            ..Default::default()
        };
        let probed = symphonia::default::get_probe()
            .format(&hint, mss, &format_opts, &MetadataOptions::default())
            .map_err(|e| format!("аудиоформат: {}", e))?;
        let track = probed
            .format
            .default_track()
            .ok_or("в файле нет аудиодорожек")?
            .clone();
        if track.codec_params.codec == CODEC_TYPE_NULL {
            return Err("кодек не определён".into());
        }
        let mut decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| format!("кодек: {}", e))?;
        let frames_total = track.codec_params.n_frames;
        let track_id = track.id;
        let mut format = probed.format;
        // сразу декодируем первый пакет: spec берём из decoded (надёжно)
        let (buffer, spec) = loop {
            let packet = match format.next_packet() {
                Ok(p) => p,
                Err(SymphError::IoError(_)) => return Err("пустой поток".into()),
                Err(e) => return Err(format!("{}", e)),
            };
            if packet.track_id() != track_id {
                continue;
            }
            match decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = decoded.spec().to_owned();
                    let dur = symphonia::core::units::Duration::from(decoded.capacity() as u64);
                    let mut buf = SampleBuffer::<i16>::new(dur, spec.clone());
                    buf.copy_interleaved_ref(decoded);
                    if buf.samples().is_empty() {
                        continue;
                    }
                    break (buf, spec);
                }
                Err(SymphError::DecodeError(_)) => continue,
                Err(e) => return Err(format!("{}", e)),
            }
        };
        Ok(Self {
            decoder,
            format,
            track_id,
            buffer,
            spec,
            offset: 0,
            frames_total,
        })
    }

    /// Декодирует очередной пакет в буфер. Err — фатальная ошибка.
    fn pull_packet(&mut self) -> Result<(), String> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymphError::IoError(ref e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Err("EOF".into());
                }
                Err(SymphError::IoError(_)) => return Err("EOF".into()),
                Err(e) => return Err(format!("{}", e)),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let need = decoded.frames() * self.spec.channels.count();
                    if need > self.buffer.capacity() {
                        // пакет больше буфера — пересоздаём
                        let dur = symphonia::core::units::Duration::from(decoded.capacity() as u64);
                        self.buffer = SampleBuffer::<i16>::new(dur, self.spec.clone());
                    }
                    self.buffer.copy_interleaved_ref(decoded);
                    self.offset = 0;
                    if self.buffer.samples().is_empty() {
                        continue;
                    }
                    return Ok(());
                }
                Err(SymphError::DecodeError(_)) => continue, // битый пакет — пропускаем
                Err(e) => return Err(format!("{}", e)),
            }
        }
    }

    /// Перемотка средствами демуксера (быстрая, по времени).
    pub fn seek(&mut self, pos: Duration) -> Result<(), String> {
        let time = Time {
            seconds: pos.as_secs(),
            frac: pos.subsec_nanos() as f64 / 1e9,
        };
        let to = SeekTo::Time {
            time,
            track_id: Some(self.track_id),
        };
        self.format
            .seek(SeekMode::Coarse, to)
            .map_err(|e| format!("seek: {}", e))?;
        self.decoder.reset();
        self.offset = usize::MAX;
        self.pull_packet()
            .map_err(|e| format!("после seek: {}", e))?;
        Ok(())
    }
}

impl Iterator for SymphoniaSource {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        loop {
            if self.offset < self.buffer.samples().len() {
                let s = self.buffer.samples()[self.offset];
                self.offset += 1;
                return Some(s);
            }
            // буфер исчерпан — тянем следующий пакет
            match self.pull_packet() {
                Ok(()) => continue,
                Err(_) => return None, // конец потока или фатальная ошибка
            }
        }
    }
}

impl Source for SymphoniaSource {
    fn current_frame_len(&self) -> Option<usize> {
        if self.offset >= self.buffer.samples().len() {
            Some(0)
        } else {
            Some(self.buffer.samples().len() - self.offset)
        }
    }

    fn channels(&self) -> u16 {
        self.spec.channels.count() as u16
    }

    fn sample_rate(&self) -> u32 {
        self.spec.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        self.frames_total
            .map(|f| Duration::from_nanos(f * 1_000_000_000 / self.spec.rate as u64))
    }
}
