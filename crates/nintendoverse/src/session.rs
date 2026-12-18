//! Una partida activa: hilo de emulación a la velocidad de la consola. La interfaz
//! le manda los botones (máscara de bits) y recoge el último cuadro; el audio va
//! directo al dispositivo de sonido.

use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicU16, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use emu_core::{Button, Console};

use crate::audio::AudioSink;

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

/// Pedido de estado guardado que viaja al hilo de emulación.
enum StateCmd {
    Save(usize),
    Load(usize, Vec<u8>),
}

/// Respuesta del hilo de emulación.
pub enum StateReply {
    Saved { slot: usize, payload: Vec<u8>, rgba: Vec<u8>, w: usize, h: usize },
    Loaded(usize),
    Failed(String),
}

struct Shot {
    seq: u64,
    rgba: Vec<u8>,
}

#[derive(Default)]
struct Control {
    stop: AtomicBool,
    pause: AtomicBool,
    reset: AtomicBool,
    input: AtomicU16,
    variant: Mutex<Option<String>>,
    cmds: Mutex<VecDeque<StateCmd>>,
    replies: Mutex<VecDeque<StateReply>>,
}

struct Live {
    measured_fps: f64,
    variant: String,
}

pub struct Session {
    pub title: String,
    pub console_name: &'static str,
    pub width: usize,
    pub height: usize,
    /// ¿El núcleo sabe guardar su estado?
    pub can_state: bool,
    ctl: Arc<Control>,
    shot: Arc<Mutex<Shot>>,
    live: Arc<Mutex<Live>>,
    handle: Option<JoinHandle<()>>,
}

impl Session {
    pub fn start(title: String, console: Box<dyn Console>, audio: Option<AudioSink>) -> Session {
        let (width, height) = console.resolution();
        let console_name = console.name();
        let can_state = console.supports_state();
        let ctl = Arc::new(Control::default());
        let shot = Arc::new(Mutex::new(Shot { seq: 0, rgba: vec![0; width * height * 4] }));
        let live = Arc::new(Mutex::new(Live { measured_fps: 0.0, variant: console.variant().to_string() }));

        let (c2, s2, l2) = (Arc::clone(&ctl), Arc::clone(&shot), Arc::clone(&live));
        let handle = thread::spawn(move || run_loop(console, c2, s2, l2, audio, width, height));

        Session { title, console_name, width, height, can_state, ctl, shot, live, handle: Some(handle) }
    }

    pub fn set_input(&self, mask: u16) {
        self.ctl.input.store(mask, Ordering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        self.ctl.pause.store(paused, Ordering::Relaxed);
    }

    pub fn reset(&self) {
        self.ctl.reset.store(true, Ordering::Relaxed);
    }

    /// Cambia de modelo/región; la consola se reinicia con los nuevos tiempos.
    pub fn set_variant(&self, id: &str) {
        *self.ctl.variant.lock().unwrap() = Some(id.to_string());
    }

    pub fn request_save(&self, slot: usize) {
        self.ctl.cmds.lock().unwrap().push_back(StateCmd::Save(slot));
    }

    pub fn request_load(&self, slot: usize, payload: Vec<u8>) {
        self.ctl.cmds.lock().unwrap().push_back(StateCmd::Load(slot, payload));
    }

    /// Siguiente respuesta de un guardado/carga (None si no hay).
    pub fn poll_reply(&self) -> Option<StateReply> {
        self.ctl.replies.lock().unwrap().pop_front()
    }

    /// Copia el último cuadro a `out` si es más nuevo que `last_seq`.
    pub fn take_frame(&self, last_seq: &mut u64, out: &mut Vec<u8>) -> bool {
        let g = self.shot.lock().unwrap();
        if g.seq == *last_seq {
            return false;
        }
        *last_seq = g.seq;
        out.clear();
        out.extend_from_slice(&g.rgba);
        true
    }

    /// (cuadros por segundo reales, modelo/región activo)
    pub fn live(&self) -> (f64, String) {
        let l = self.live.lock().unwrap();
        (l.measured_fps, l.variant.clone())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.ctl.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Framebuffer 0x00RRGGBB -> RGBA.
fn fill_rgba(console: &dyn Console, rgba: &mut [u8], w: usize, h: usize) {
    for (i, &px) in console.framebuffer().iter().take(w * h).enumerate() {
        rgba[i * 4] = (px >> 16) as u8;
        rgba[i * 4 + 1] = (px >> 8) as u8;
        rgba[i * 4 + 2] = px as u8;
        rgba[i * 4 + 3] = 255;
    }
}

fn run_loop(
    mut console: Box<dyn Console>,
    ctl: Arc<Control>,
    shot: Arc<Mutex<Shot>>,
    live: Arc<Mutex<Live>>,
    audio: Option<AudioSink>,
    w: usize,
    h: usize,
) {
    let mut frame_time = Duration::from_secs_f64(1.0 / console.fps());
    let mut rgba = vec![255u8; w * h * 4];
    let mut samples: Vec<f32> = Vec::new();
    let mut next = Instant::now();
    let mut counted = 0u32;
    let mut window_start = Instant::now();

    while !ctl.stop.load(Ordering::Relaxed) {
        let pending = ctl.variant.lock().unwrap().take();
        if let Some(v) = pending {
            if console.set_variant(&v) {
                frame_time = Duration::from_secs_f64(1.0 / console.fps());
                next = Instant::now();
                live.lock().unwrap().variant = console.variant().to_string();
            }
        }
        if ctl.reset.swap(false, Ordering::Relaxed) {
            console.reset();
        }

        // estados guardados (también con el juego en pausa)
        loop {
            let cmd = ctl.cmds.lock().unwrap().pop_front();
            let Some(cmd) = cmd else { break };
            let reply = match cmd {
                StateCmd::Save(slot) => match console.save_state() {
                    Some(payload) => {
                        fill_rgba(console.as_ref(), &mut rgba, w, h);
                        StateReply::Saved { slot, payload, rgba: rgba.clone(), w, h }
                    }
                    None => StateReply::Failed("Esta consola aún no admite estados guardados".into()),
                },
                StateCmd::Load(slot, data) => match console.load_state(&data) {
                    Ok(()) => {
                        samples.clear();
                        console.drain_audio(&mut samples);
                        samples.clear();
                        fill_rgba(console.as_ref(), &mut rgba, w, h);
                        {
                            let mut g = shot.lock().unwrap();
                            g.seq += 1;
                            g.rgba.copy_from_slice(&rgba);
                        }
                        frame_time = Duration::from_secs_f64(1.0 / console.fps());
                        next = Instant::now();
                        live.lock().unwrap().variant = console.variant().to_string();
                        StateReply::Loaded(slot)
                    }
                    Err(e) => StateReply::Failed(e),
                },
            };
            ctl.replies.lock().unwrap().push_back(reply);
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

        fill_rgba(console.as_ref(), &mut rgba, w, h);
        samples.clear();
        console.drain_audio(&mut samples);
        if let Some(a) = &audio {
            if !samples.is_empty() {
                a.push(&samples);
            }
        }
        {
            let mut g = shot.lock().unwrap();
            g.seq += 1;
            g.rgba.copy_from_slice(&rgba);
        }

        counted += 1;
        if window_start.elapsed() >= Duration::from_secs(1) {
            live.lock().unwrap().measured_fps = counted as f64 / window_start.elapsed().as_secs_f64();
            counted = 0;
            window_start = Instant::now();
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
    if let Some(a) = &audio {
        a.close();
    }
}
