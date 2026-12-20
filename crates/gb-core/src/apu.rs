//! Audio de Game Boy: 2 pulsos (el primero con barrido), onda y ruido.
//! Salida estéreo a 48 kHz, promediando todo lo que ocurre entre dos muestras.

use emu_core::{StateReader, StateWriter};

pub const SAMPLE_RATE: u32 = 48_000;
const CPU_HZ: f64 = 4_194_304.0;
const DUTY: [[u8; 8]; 4] = [
    [0, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 1, 1, 1],
    [0, 1, 1, 1, 1, 1, 1, 0],
];
const NOISE_DIV: [u32; 8] = [8, 16, 32, 48, 64, 80, 96, 112];

#[derive(Clone, Default)]
struct Envelope {
    initial: u8,
    up: bool,
    period: u8,
    volume: u8,
    timer: u8,
}

impl Envelope {
    fn write(&mut self, v: u8) {
        self.initial = v >> 4;
        self.up = v & 8 != 0;
        self.period = v & 7;
    }
    fn read(&self) -> u8 {
        self.initial << 4 | (self.up as u8) << 3 | self.period
    }
    fn dac(&self) -> bool {
        self.initial != 0 || self.up
    }
    fn trigger(&mut self) {
        self.volume = self.initial;
        self.timer = if self.period == 0 { 8 } else { self.period };
    }
    fn clock(&mut self) {
        if self.period == 0 {
            return;
        }
        self.timer = self.timer.saturating_sub(1);
        if self.timer == 0 {
            self.timer = self.period;
            if self.up && self.volume < 15 {
                self.volume += 1;
            } else if !self.up && self.volume > 0 {
                self.volume -= 1;
            }
        }
    }
    fn save(&self, w: &mut StateWriter) {
        for b in [self.initial, self.period, self.volume, self.timer] {
            w.u8(b);
        }
        w.bool(self.up);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.initial = r.u8();
        self.period = r.u8();
        self.volume = r.u8();
        self.timer = r.u8();
        self.up = r.bool();
    }
}

#[derive(Clone, Default)]
struct Square {
    enabled: bool,
    duty: u8,
    step: u8,
    freq: u16,
    timer: i32,
    length: u16,
    length_en: bool,
    env: Envelope,
    // barrido (solo canal 1)
    sweep_period: u8,
    sweep_down: bool,
    sweep_shift: u8,
    sweep_timer: u8,
    sweep_on: bool,
    shadow: u16,
}

impl Square {
    fn period(&self) -> i32 {
        (2048 - self.freq as i32) * 4
    }
    fn output(&self) -> u8 {
        if self.enabled && self.env.dac() {
            DUTY[self.duty as usize][self.step as usize] * self.env.volume
        } else {
            0
        }
    }
    fn tick(&mut self, mut c: i32) {
        while c > 0 {
            if self.timer > c {
                self.timer -= c;
                return;
            }
            c -= self.timer;
            self.timer = self.period();
            self.step = (self.step + 1) & 7;
        }
    }
    fn sweep_calc(&mut self) -> u16 {
        let d = self.shadow >> self.sweep_shift;
        let n = if self.sweep_down { self.shadow.wrapping_sub(d) } else { self.shadow + d };
        if n > 2047 {
            self.enabled = false;
        }
        n
    }
    fn clock_sweep(&mut self) {
        if self.sweep_timer > 0 {
            self.sweep_timer -= 1;
        }
        if self.sweep_timer == 0 {
            self.sweep_timer = if self.sweep_period == 0 { 8 } else { self.sweep_period };
            if self.sweep_on && self.sweep_period != 0 {
                let n = self.sweep_calc();
                if n <= 2047 && self.sweep_shift != 0 {
                    self.shadow = n;
                    self.freq = n;
                    self.sweep_calc();
                }
            }
        }
    }
    fn clock_length(&mut self) {
        if self.length_en && self.length > 0 {
            self.length -= 1;
            if self.length == 0 {
                self.enabled = false;
            }
        }
    }
    fn trigger(&mut self, has_sweep: bool) {
        self.enabled = self.env.dac();
        if self.length == 0 {
            self.length = 64;
        }
        self.timer = self.period();
        self.env.trigger();
        if has_sweep {
            self.shadow = self.freq;
            self.sweep_timer = if self.sweep_period == 0 { 8 } else { self.sweep_period };
            self.sweep_on = self.sweep_period != 0 || self.sweep_shift != 0;
            if self.sweep_shift != 0 {
                self.sweep_calc();
            }
        }
    }
    fn save(&self, w: &mut StateWriter) {
        w.bool(self.enabled);
        for b in [self.duty, self.step, self.sweep_period, self.sweep_shift, self.sweep_timer] {
            w.u8(b);
        }
        w.u16(self.freq);
        w.i32(self.timer);
        w.u16(self.length);
        w.bool(self.length_en);
        w.bool(self.sweep_down);
        w.bool(self.sweep_on);
        w.u16(self.shadow);
        self.env.save(w);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.enabled = r.bool();
        self.duty = r.u8() & 3;
        self.step = r.u8() & 7;
        self.sweep_period = r.u8();
        self.sweep_shift = r.u8();
        self.sweep_timer = r.u8();
        self.freq = r.u16() & 0x7FF;
        self.timer = r.i32().clamp(1, 8192 * 4);
        self.length = r.u16();
        self.length_en = r.bool();
        self.sweep_down = r.bool();
        self.sweep_on = r.bool();
        self.shadow = r.u16();
        self.env.load(r);
    }
}

#[derive(Clone, Default)]
struct Wave {
    enabled: bool,
    dac: bool,
    freq: u16,
    timer: i32,
    pos: u8,
    length: u16,
    length_en: bool,
    volume: u8,
    ram: [u8; 16],
}

impl Wave {
    fn period(&self) -> i32 {
        (2048 - self.freq as i32) * 2
    }
    fn output(&self) -> u8 {
        if !(self.enabled && self.dac) {
            return 0;
        }
        let b = self.ram[(self.pos >> 1) as usize];
        let s = if self.pos & 1 == 0 { b >> 4 } else { b & 0xF };
        match self.volume {
            0 => 0,
            1 => s,
            2 => s >> 1,
            _ => s >> 2,
        }
    }
    fn tick(&mut self, mut c: i32) {
        while c > 0 {
            if self.timer > c {
                self.timer -= c;
                return;
            }
            c -= self.timer;
            self.timer = self.period();
            self.pos = (self.pos + 1) & 31;
        }
    }
    fn clock_length(&mut self) {
        if self.length_en && self.length > 0 {
            self.length -= 1;
            if self.length == 0 {
                self.enabled = false;
            }
        }
    }
    fn trigger(&mut self) {
        self.enabled = self.dac;
        if self.length == 0 {
            self.length = 256;
        }
        self.timer = self.period() + 6;
        self.pos = 0;
    }
}

#[derive(Clone)]
struct Noise {
    enabled: bool,
    timer: i32,
    length: u16,
    length_en: bool,
    env: Envelope,
    shift: u8,
    narrow: bool,
    div: u8,
    lfsr: u16,
}

impl Default for Noise {
    fn default() -> Self {
        Self { enabled: false, timer: 8, length: 0, length_en: false, env: Envelope::default(), shift: 0, narrow: false, div: 0, lfsr: 0x7FFF }
    }
}

impl Noise {
    fn period(&self) -> i32 {
        (NOISE_DIV[self.div as usize] << self.shift) as i32
    }
    fn output(&self) -> u8 {
        if self.enabled && self.env.dac() && self.lfsr & 1 == 0 {
            self.env.volume
        } else {
            0
        }
    }
    fn tick(&mut self, mut c: i32) {
        if self.shift >= 14 {
            return;
        }
        while c > 0 {
            if self.timer > c {
                self.timer -= c;
                return;
            }
            c -= self.timer;
            self.timer = self.period();
            let x = (self.lfsr ^ (self.lfsr >> 1)) & 1;
            self.lfsr = (self.lfsr >> 1) | (x << 14);
            if self.narrow {
                self.lfsr = (self.lfsr & !0x40) | (x << 6);
            }
        }
    }
    fn clock_length(&mut self) {
        if self.length_en && self.length > 0 {
            self.length -= 1;
            if self.length == 0 {
                self.enabled = false;
            }
        }
    }
    fn trigger(&mut self) {
        self.enabled = self.env.dac();
        if self.length == 0 {
            self.length = 64;
        }
        self.timer = self.period();
        self.lfsr = 0x7FFF;
        self.env.trigger();
    }
}

pub struct Apu {
    on: bool,
    ch1: Square,
    ch2: Square,
    ch3: Wave,
    ch4: Noise,
    nr50: u8,
    nr51: u8,
    seq_timer: i32,
    seq_step: u8,
    /// Muestras estéreo intercaladas (L, R).
    pub samples: Vec<f32>,
    sum_l: f32,
    sum_r: f32,
    sum_n: f32,
    frac: f64,
    cap_l: f32,
    cap_r: f32,
}

impl Apu {
    pub fn new() -> Self {
        let mut a = Self {
            on: true,
            ch1: Square::default(),
            ch2: Square::default(),
            ch3: Wave::default(),
            ch4: Noise::default(),
            nr50: 0x77,
            nr51: 0xF3,
            seq_timer: 8192,
            seq_step: 0,
            samples: Vec::new(),
            sum_l: 0.0,
            sum_r: 0.0,
            sum_n: 0.0,
            frac: 0.0,
            cap_l: 0.0,
            cap_r: 0.0,
        };
        a.ch1.duty = 2;
        a.ch1.env.write(0xF3);
        a.ch1.freq = 0x7FF;
        a.ch1.timer = a.ch1.period();
        a.ch2.timer = a.ch2.period();
        a.ch3.timer = a.ch3.period();
        // Valores iniciales de la onda tras el arranque de la consola.
        for (i, b) in a.ch3.ram.iter_mut().enumerate() {
            *b = if i % 2 == 0 { 0x00 } else { 0xFF };
        }
        a
    }

    fn mix(&self) -> (f32, f32) {
        let outs = [self.ch1.output(), self.ch2.output(), self.ch3.output(), self.ch4.output()];
        let dacs = [self.ch1.env.dac(), self.ch2.env.dac(), self.ch3.dac, self.ch4.env.dac()];
        let (mut l, mut r) = (0.0f32, 0.0f32);
        for i in 0..4 {
            if !dacs[i] {
                continue;
            }
            let v = outs[i] as f32 / 7.5 - 1.0;
            if self.nr51 & (0x10 << i) != 0 {
                l += v;
            }
            if self.nr51 & (1 << i) != 0 {
                r += v;
            }
        }
        let lv = ((self.nr50 >> 4) & 7) as f32 + 1.0;
        let rv = (self.nr50 & 7) as f32 + 1.0;
        (l * lv / 8.0 / 4.0, r * rv / 8.0 / 4.0)
    }

    /// Avanza `cycles` ciclos de reloj a 4,19 MHz (velocidad normal).
    pub fn tick(&mut self, mut cycles: u32) {
        if !self.on {
            // Apagado: silencio, pero se sigue generando muestras para no desfasar el audio.
            self.frac += cycles as f64;
            let per = CPU_HZ / SAMPLE_RATE as f64;
            while self.frac >= per {
                self.frac -= per;
                self.samples.push(0.0);
                self.samples.push(0.0);
            }
            return;
        }
        while cycles > 0 {
            let step = cycles.min(4);
            cycles -= step;
            let c = step as i32;
            self.ch1.tick(c);
            self.ch2.tick(c);
            self.ch3.tick(c);
            self.ch4.tick(c);
            self.seq_timer -= c;
            if self.seq_timer <= 0 {
                self.seq_timer += 8192;
                self.clock_sequencer();
            }
            let (l, r) = self.mix();
            self.sum_l += l * step as f32;
            self.sum_r += r * step as f32;
            self.sum_n += step as f32;
            self.frac += step as f64;
            let per = CPU_HZ / SAMPLE_RATE as f64;
            if self.frac >= per {
                self.frac -= per;
                let (l, r) = (self.sum_l / self.sum_n, self.sum_r / self.sum_n);
                self.sum_l = 0.0;
                self.sum_r = 0.0;
                self.sum_n = 0.0;
                // filtro pasa-altos: quita el nivel de continua como el condensador real
                let (ol, or) = (l - self.cap_l, r - self.cap_r);
                self.cap_l = l - ol * 0.996;
                self.cap_r = r - or * 0.996;
                self.samples.push(ol);
                self.samples.push(or);
            }
        }
    }

    fn clock_sequencer(&mut self) {
        let s = self.seq_step;
        if s & 1 == 0 {
            self.ch1.clock_length();
            self.ch2.clock_length();
            self.ch3.clock_length();
            self.ch4.clock_length();
        }
        if s == 2 || s == 6 {
            self.ch1.clock_sweep();
        }
        if s == 7 {
            self.ch1.env.clock();
            self.ch2.env.clock();
            self.ch4.env.clock();
        }
        self.seq_step = (s + 1) & 7;
    }

    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0xFF10 => {
                0x80 | self.ch1.sweep_period << 4 | (self.ch1.sweep_down as u8) << 3 | self.ch1.sweep_shift
            }
            0xFF11 => self.ch1.duty << 6 | 0x3F,
            0xFF12 => self.ch1.env.read(),
            0xFF13 => 0xFF,
            0xFF14 => 0xBF | (self.ch1.length_en as u8) << 6,
            0xFF16 => self.ch2.duty << 6 | 0x3F,
            0xFF17 => self.ch2.env.read(),
            0xFF18 => 0xFF,
            0xFF19 => 0xBF | (self.ch2.length_en as u8) << 6,
            0xFF1A => 0x7F | (self.ch3.dac as u8) << 7,
            0xFF1B => 0xFF,
            0xFF1C => 0x9F | self.ch3.volume << 5,
            0xFF1D => 0xFF,
            0xFF1E => 0xBF | (self.ch3.length_en as u8) << 6,
            0xFF20 => 0xFF,
            0xFF21 => self.ch4.env.read(),
            0xFF22 => self.ch4.shift << 4 | (self.ch4.narrow as u8) << 3 | self.ch4.div,
            0xFF23 => 0xBF | (self.ch4.length_en as u8) << 6,
            0xFF24 => self.nr50,
            0xFF25 => self.nr51,
            0xFF26 => {
                0x70 | (self.on as u8) << 7
                    | (self.ch4.enabled as u8) << 3
                    | (self.ch3.enabled as u8) << 2
                    | (self.ch2.enabled as u8) << 1
                    | self.ch1.enabled as u8
            }
            0xFF30..=0xFF3F => self.ch3.ram[(addr - 0xFF30) as usize],
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, addr: u16, v: u8) {
        if let 0xFF30..=0xFF3F = addr {
            self.ch3.ram[(addr - 0xFF30) as usize] = v;
            return;
        }
        if addr == 0xFF26 {
            let on = v & 0x80 != 0;
            if self.on && !on {
                self.power_off();
            } else if !self.on && on {
                self.seq_step = 0;
                self.seq_timer = 8192;
            }
            self.on = on;
            return;
        }
        if !self.on {
            return;
        }
        let len_trigger_extra = |len_en_before: bool, len_en_now: bool, seq_step: u8, length: u16| -> bool {
            // Al activar la longitud en un paso que no la cuenta, se cuenta una vez de más.
            !len_en_before && len_en_now && seq_step & 1 == 1 && length > 0
        };
        match addr {
            0xFF10 => {
                self.ch1.sweep_period = (v >> 4) & 7;
                self.ch1.sweep_down = v & 8 != 0;
                self.ch1.sweep_shift = v & 7;
            }
            0xFF11 => {
                self.ch1.duty = v >> 6;
                self.ch1.length = 64 - (v & 0x3F) as u16;
            }
            0xFF12 => {
                self.ch1.env.write(v);
                if !self.ch1.env.dac() {
                    self.ch1.enabled = false;
                }
            }
            0xFF13 => self.ch1.freq = (self.ch1.freq & 0x700) | v as u16,
            0xFF14 => {
                let before = self.ch1.length_en;
                self.ch1.freq = (self.ch1.freq & 0xFF) | ((v as u16 & 7) << 8);
                self.ch1.length_en = v & 0x40 != 0;
                if len_trigger_extra(before, self.ch1.length_en, self.seq_step, self.ch1.length) {
                    self.ch1.clock_length();
                }
                if v & 0x80 != 0 {
                    self.ch1.trigger(true);
                }
            }
            0xFF16 => {
                self.ch2.duty = v >> 6;
                self.ch2.length = 64 - (v & 0x3F) as u16;
            }
            0xFF17 => {
                self.ch2.env.write(v);
                if !self.ch2.env.dac() {
                    self.ch2.enabled = false;
                }
            }
            0xFF18 => self.ch2.freq = (self.ch2.freq & 0x700) | v as u16,
            0xFF19 => {
                let before = self.ch2.length_en;
                self.ch2.freq = (self.ch2.freq & 0xFF) | ((v as u16 & 7) << 8);
                self.ch2.length_en = v & 0x40 != 0;
                if len_trigger_extra(before, self.ch2.length_en, self.seq_step, self.ch2.length) {
                    self.ch2.clock_length();
                }
                if v & 0x80 != 0 {
                    self.ch2.trigger(false);
                }
            }
            0xFF1A => {
                self.ch3.dac = v & 0x80 != 0;
                if !self.ch3.dac {
                    self.ch3.enabled = false;
                }
            }
            0xFF1B => self.ch3.length = 256 - v as u16,
            0xFF1C => self.ch3.volume = (v >> 5) & 3,
            0xFF1D => self.ch3.freq = (self.ch3.freq & 0x700) | v as u16,
            0xFF1E => {
                let before = self.ch3.length_en;
                self.ch3.freq = (self.ch3.freq & 0xFF) | ((v as u16 & 7) << 8);
                self.ch3.length_en = v & 0x40 != 0;
                if len_trigger_extra(before, self.ch3.length_en, self.seq_step, self.ch3.length) {
                    self.ch3.clock_length();
                }
                if v & 0x80 != 0 {
                    self.ch3.trigger();
                }
            }
            0xFF20 => self.ch4.length = 64 - (v & 0x3F) as u16,
            0xFF21 => {
                self.ch4.env.write(v);
                if !self.ch4.env.dac() {
                    self.ch4.enabled = false;
                }
            }
            0xFF22 => {
                self.ch4.shift = v >> 4;
                self.ch4.narrow = v & 8 != 0;
                self.ch4.div = v & 7;
            }
            0xFF23 => {
                let before = self.ch4.length_en;
                self.ch4.length_en = v & 0x40 != 0;
                if len_trigger_extra(before, self.ch4.length_en, self.seq_step, self.ch4.length) {
                    self.ch4.clock_length();
                }
                if v & 0x80 != 0 {
                    self.ch4.trigger();
                }
            }
            0xFF24 => self.nr50 = v,
            0xFF25 => self.nr51 = v,
            _ => {}
        }
    }

    fn power_off(&mut self) {
        let ram = self.ch3.ram;
        self.ch1 = Square::default();
        self.ch2 = Square::default();
        self.ch3 = Wave::default();
        self.ch3.ram = ram;
        self.ch4 = Noise::default();
        self.nr50 = 0;
        self.nr51 = 0;
        self.ch1.timer = 8192;
        self.ch2.timer = 8192;
        self.ch3.timer = 4096;
    }

    pub fn save_state(&self, w: &mut StateWriter) {
        w.bool(self.on);
        self.ch1.save(w);
        self.ch2.save(w);
        w.bool(self.ch3.enabled);
        w.bool(self.ch3.dac);
        w.u16(self.ch3.freq);
        w.i32(self.ch3.timer);
        w.u8(self.ch3.pos);
        w.u16(self.ch3.length);
        w.bool(self.ch3.length_en);
        w.u8(self.ch3.volume);
        w.bytes(&self.ch3.ram);
        let n = &self.ch4;
        w.bool(n.enabled);
        w.i32(n.timer);
        w.u16(n.length);
        w.bool(n.length_en);
        n.env.save(w);
        w.u8(n.shift);
        w.bool(n.narrow);
        w.u8(n.div);
        w.u16(n.lfsr);
        w.u8(self.nr50);
        w.u8(self.nr51);
        w.i32(self.seq_timer);
        w.u8(self.seq_step);
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        self.on = r.bool();
        self.ch1.load(r);
        self.ch2.load(r);
        let c = &mut self.ch3;
        c.enabled = r.bool();
        c.dac = r.bool();
        c.freq = r.u16() & 0x7FF;
        c.timer = r.i32().clamp(1, 8192 * 2);
        c.pos = r.u8() & 31;
        c.length = r.u16();
        c.length_en = r.bool();
        c.volume = r.u8() & 3;
        r.bytes_into(&mut c.ram);
        let n = &mut self.ch4;
        n.enabled = r.bool();
        n.timer = r.i32().clamp(1, 112 << 15);
        n.length = r.u16();
        n.length_en = r.bool();
        n.env.load(r);
        n.shift = r.u8() & 15;
        n.narrow = r.bool();
        n.div = r.u8() & 7;
        n.lfsr = r.u16() & 0x7FFF;
        self.nr50 = r.u8();
        self.nr51 = r.u8();
        self.seq_timer = r.i32().clamp(1, 8192);
        self.seq_step = r.u8() & 7;
        self.samples.clear();
        self.sum_l = 0.0;
        self.sum_r = 0.0;
        self.sum_n = 0.0;
    }
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}
