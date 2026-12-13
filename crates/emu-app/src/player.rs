//! Una partida activa: hilo de emulación a la velocidad de la consola, entrada
//! por máscara de bits y emisión de cuadros (video + audio) al navegador.
//!
//! Formato de cada mensaje del flujo (tamaño fijo `stride`):
//!   [RGB: ancho*alto*3] [u16 LE: nº de muestras] [i16 LE × n: audio] [ceros]

use std::{
    io::{self, Read},
    sync::{
        atomic::{AtomicBool, AtomicU16, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use emu_core::{Button, Console};

/// Bit de la máscara de entrada → botón.
const BUTTONS: [(u16, Button); 13] = [
    (1 << 0, Button::A),
    (1 << 1, Button::B),
    (1 << 2, Button::Select),
    (1 << 3, Button::Start),
    (1 << 4, Button::Up),
    (1 << 5, Button::Down),
    (1 << 6, Button::Left),
    (1 << 7, Button::Right),
    (1 << 8, Button::X),
    (1 << 9, Button::Y),
    (1 << 10, Button::L),
    (1 << 11, Button::R),
    (1 << 12, Button::Z),
];

/// Muestras (intercaladas) que caben en cada mensaje.
const MAX_AUDIO_SAMPLES: usize = 4096;
/// Audio pendiente máximo si el navegador se atrasa (≈ 1 s a 48 kHz mono).
const MAX_PENDING_AUDIO: usize = 48_000;

struct Latest {
    seq: u64,
    video: Vec<u8>,
    audio: Vec<i16>,
}

struct Hub {
    slot: Mutex<Latest>,
    cv: Condvar,
}

#[derive(Default)]
struct Control {
    stop: AtomicBool,
    pause: AtomicBool,
    reset: AtomicBool,
    input: AtomicU16,
    variant: Mutex<Option<String>>,
}

struct Session {
    ctl: Arc<Control>,
    hub: Arc<Hub>,
    stride: usize,
}

pub struct SessionInfo {
    pub name: &'static str,
    pub width: usize,
    pub height: usize,
    /// Bytes por mensaje del flujo (RGB + audio + relleno a múltiplo de 64 KB).
    pub stride: usize,
    pub fps: f64,
    pub audio_rate: u32,
    pub audio_channels: usize,
    pub variants: Vec<(&'static str, &'static str)>,
    pub variant: &'static str,
}

#[derive(Default)]
pub struct Player {
    current: Mutex<Option<Session>>,
}

impl Player {
    pub fn start(&self, console: Box<dyn Console>) -> SessionInfo {
        let (w, h) = console.resolution();
        // El relleno hace que cada mensaje sea múltiplo del tamaño de bloque del
        // envío por chunks y llegue completo al navegador sin esperar al siguiente.
        let stride = ((w * h * 3 + 2 + MAX_AUDIO_SAMPLES * 2 + 65535) / 65536) * 65536;

        let info = SessionInfo {
            name: console.name(),
            width: w,
            height: h,
            stride,
            fps: console.fps(),
            audio_rate: console.audio_rate(),
            audio_channels: console.audio_channels(),
            variants: console.variants().iter().map(|v| (v.id, v.name)).collect(),
            variant: console.variant(),
        };

        let ctl = Arc::new(Control::default());
        let hub = Arc::new(Hub {
            slot: Mutex::new(Latest { seq: 0, video: Vec::new(), audio: Vec::new() }),
            cv: Condvar::new(),
        });

        {
            let mut cur = self.current.lock().unwrap();
            if let Some(old) = cur.take() {
                old.ctl.stop.store(true, Ordering::Relaxed);
                old.hub.cv.notify_all();
            }
            *cur = Some(Session { ctl: Arc::clone(&ctl), hub: Arc::clone(&hub), stride });
        }

        thread::spawn(move || run_loop(console, ctl, hub, w, h));
        info
    }

    pub fn stream(&self) -> Option<FrameStream> {
        let cur = self.current.lock().unwrap();
        cur.as_ref().map(|s| FrameStream {
            hub: Arc::clone(&s.hub),
            ctl: Arc::clone(&s.ctl),
            stride: s.stride,
            last_seq: 0,
            buf: Vec::new(),
            pos: 0,
        })
    }

    pub fn set_input(&self, mask: u16) {
        if let Some(s) = self.current.lock().unwrap().as_ref() {
            s.ctl.input.store(mask, Ordering::Relaxed);
        }
    }

    /// Cambia de modelo/región (la consola se reinicia con los nuevos tiempos).
    pub fn set_variant(&self, id: &str) {
        if let Some(s) = self.current.lock().unwrap().as_ref() {
            *s.ctl.variant.lock().unwrap() = Some(id.to_string());
        }
    }

    /// pause | resume | reset | stop. Devuelve false si el comando no existe.
    pub fn control(&self, cmd: &str) -> bool {
        let mut cur = self.current.lock().unwrap();
        match cmd {
            "stop" => {
                if let Some(s) = cur.take() {
                    s.ctl.stop.store(true, Ordering::Relaxed);
                    s.hub.cv.notify_all();
                }
                true
            }
            "pause" | "resume" | "reset" => {
                if let Some(s) = cur.as_ref() {
                    match cmd {
                        "pause" => s.ctl.pause.store(true, Ordering::Relaxed),
                        "resume" => s.ctl.pause.store(false, Ordering::Relaxed),
                        _ => s.ctl.reset.store(true, Ordering::Relaxed),
                    }
                }
                true
            }
            _ => false,
        }
    }
}

fn run_loop(mut console: Box<dyn Console>, ctl: Arc<Control>, hub: Arc<Hub>, w: usize, h: usize) {
    let mut frame_time = Duration::from_secs_f64(1.0 / console.fps());
    let mut rgb = vec![0u8; w * h * 3];
    let mut audio: Vec<f32> = Vec::new();
    let mut next = Instant::now();

    while !ctl.stop.load(Ordering::Relaxed) {
        let pending_variant = ctl.variant.lock().unwrap().take();
        if let Some(v) = pending_variant {
            if console.set_variant(&v) {
                frame_time = Duration::from_secs_f64(1.0 / console.fps());
                next = Instant::now();
            }
        }
        if ctl.reset.swap(false, Ordering::Relaxed) {
            console.reset();
        }

        let mask = ctl.input.load(Ordering::Relaxed);
        for (bit, button) in BUTTONS {
            console.set_button(0, button, mask & bit != 0);
        }

        if ctl.pause.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(16));
            next = Instant::now();
            continue;
        }

        console.run_frame();

        for (i, &px) in console.framebuffer().iter().take(w * h).enumerate() {
            rgb[i * 3] = (px >> 16) as u8;
            rgb[i * 3 + 1] = (px >> 8) as u8;
            rgb[i * 3 + 2] = px as u8;
        }
        audio.clear();
        console.drain_audio(&mut audio);

        {
            let mut g = hub.slot.lock().unwrap();
            g.seq += 1;
            g.video.clear();
            g.video.extend_from_slice(&rgb);
            g.audio.extend(audio.iter().map(|&s| (s.clamp(-1.0, 1.0) * 32767.0) as i16));
            let len = g.audio.len();
            if len > MAX_PENDING_AUDIO {
                g.audio.drain(..len - MAX_PENDING_AUDIO);
            }
            hub.cv.notify_all();
        }

        // Mantener el ritmo real de la consola (sleep + espera activa al final).
        next += frame_time;
        let now = Instant::now();
        if now > next + Duration::from_millis(100) {
            next = now; // se atrasó demasiado: no intentar recuperar
        }
        loop {
            let now = Instant::now();
            if now >= next {
                break;
            }
            let left = next - now;
            if left > Duration::from_millis(2) {
                thread::sleep(left - Duration::from_millis(1));
            } else {
                std::hint::spin_loop();
            }
        }
    }
    hub.cv.notify_all();
}

/// Cuerpo de la respuesta HTTP: entrega cada cuadro nuevo. Si el navegador se atrasa
/// se descartan cuadros de video (la latencia no se acumula) pero el audio se conserva.
pub struct FrameStream {
    hub: Arc<Hub>,
    ctl: Arc<Control>,
    stride: usize,
    last_seq: u64,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for FrameStream {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.buf.len() {
            let mut g = self.hub.slot.lock().unwrap();
            while g.seq == self.last_seq {
                if self.ctl.stop.load(Ordering::Relaxed) {
                    return Ok(0); // fin del flujo
                }
                let (ng, _) = self.hub.cv.wait_timeout(g, Duration::from_millis(200)).unwrap();
                g = ng;
            }
            self.last_seq = g.seq;
            self.buf.clear();
            self.buf.extend_from_slice(&g.video);
            let n = g.audio.len().min(MAX_AUDIO_SAMPLES);
            self.buf.extend_from_slice(&(n as u16).to_le_bytes());
            for s in g.audio.drain(..n) {
                self.buf.extend_from_slice(&s.to_le_bytes());
            }
            self.buf.resize(self.stride, 0);
            self.pos = 0;
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}
