//! Salida de audio con rodio. Cada partida abre su propio "sink": el hilo de emulación
//! escribe muestras en un búfer y el dispositivo de audio las va leyendo.

use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use rodio::{OutputStream, OutputStreamHandle, Source};

/// Mantiene vivo el dispositivo de audio (debe vivir en el hilo de la interfaz).
pub struct AudioOut {
    _stream: OutputStream,
    handle: OutputStreamHandle,
}

impl AudioOut {
    pub fn new() -> Option<Self> {
        let (stream, handle) = OutputStream::try_default().ok()?;
        Some(Self { _stream: stream, handle })
    }

    pub fn open_sink(&self, rate: u32, channels: usize) -> Option<AudioSink> {
        let channels = channels.max(1);
        let per_second = rate as usize * channels;
        let sink = AudioSink {
            buf: Arc::new(Mutex::new(VecDeque::new())),
            volume: Arc::new(AtomicU32::new(0.8f32.to_bits())),
            mute: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
            max_len: per_second / 4, // como mucho 250 ms de audio en espera
        };
        let source = SinkSource {
            buf: Arc::clone(&sink.buf),
            volume: Arc::clone(&sink.volume),
            mute: Arc::clone(&sink.mute),
            stop: Arc::clone(&sink.stop),
            channels: channels as u16,
            rate,
            prime: per_second / 25, // espera 40 ms antes de empezar a sonar
            primed: false,
            local: Vec::new(),
            pos: 0,
        };
        self.handle.play_raw(source).ok()?;
        Some(sink)
    }
}

#[derive(Clone)]
pub struct AudioSink {
    buf: Arc<Mutex<VecDeque<f32>>>,
    volume: Arc<AtomicU32>,
    mute: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    max_len: usize,
}

impl AudioSink {
    pub fn push(&self, samples: &[f32]) {
        let mut b = self.buf.lock().unwrap();
        b.extend(samples.iter().copied());
        let len = b.len();
        if len > self.max_len {
            b.drain(..len - self.max_len); // si el audio se atrasa, descarta lo más viejo
        }
    }

    pub fn set_volume(&self, volume: f32, mute: bool) {
        self.volume.store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        self.mute.store(mute, Ordering::Relaxed);
    }

    pub fn close(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct SinkSource {
    buf: Arc<Mutex<VecDeque<f32>>>,
    volume: Arc<AtomicU32>,
    mute: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    channels: u16,
    rate: u32,
    prime: usize,
    primed: bool,
    local: Vec<f32>,
    pos: usize,
}

impl Iterator for SinkSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.stop.load(Ordering::Relaxed) {
            return None;
        }
        if self.pos >= self.local.len() {
            self.local.clear();
            self.pos = 0;
            {
                let mut b = self.buf.lock().unwrap();
                if !self.primed && b.len() >= self.prime {
                    self.primed = true;
                }
                if self.primed {
                    let n = b.len().min(512);
                    self.local.extend(b.drain(..n));
                    if n == 0 {
                        self.primed = false; // se vació: vuelve a acumular un colchón
                    }
                }
            }
            if self.local.is_empty() {
                return Some(0.0); // silencio mientras llega más audio
            }
        }
        let s = self.local[self.pos];
        self.pos += 1;
        let gain = if self.mute.load(Ordering::Relaxed) { 0.0 } else { f32::from_bits(self.volume.load(Ordering::Relaxed)) };
        Some(s * gain)
    }
}

impl Source for SinkSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
