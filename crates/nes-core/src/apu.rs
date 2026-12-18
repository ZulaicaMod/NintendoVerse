//! APU del 2A03/2A07: dos pulsos, triángulo, ruido y DMC, con contador de cuadros,
//! mezclador no lineal (como el hardware) y filtros pasa-altos/pasa-bajos.

use crate::cartridge::Cartridge;
use crate::region::Region;
use emu_core::{StateReader, StateWriter};

pub const SAMPLE_RATE: u32 = 48_000;

const LENGTH_TABLE: [u8; 32] = [
    10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14,
    12, 16, 24, 18, 48, 20, 96, 22, 192, 24, 72, 26, 16, 28, 32, 30,
];
const DUTY: [[u8; 8]; 4] = [
    [0, 1, 0, 0, 0, 0, 0, 0],
    [0, 1, 1, 0, 0, 0, 0, 0],
    [0, 1, 1, 1, 1, 0, 0, 0],
    [1, 0, 0, 1, 1, 1, 1, 1],
];
const TRIANGLE_SEQ: [u8; 32] = [
    15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0,
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
];
const NOISE_PERIOD_NTSC: [u16; 16] = [4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068];
const NOISE_PERIOD_PAL: [u16; 16] = [4, 8, 14, 30, 60, 88, 118, 148, 188, 236, 354, 472, 708, 944, 1890, 3778];
const DMC_RATE_NTSC: [u16; 16] = [428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54];
const DMC_RATE_PAL: [u16; 16] = [398, 354, 316, 298, 276, 236, 210, 198, 176, 148, 132, 118, 98, 78, 66, 50];

/// Máximo de muestras acumuladas (si nadie las consume, se descartan las nuevas).
const MAX_BUFFERED: usize = 96_000;

#[derive(Default, Clone, Copy)]
struct Envelope {
    start: bool,
    looping: bool,
    constant: bool,
    volume: u8,
    divider: u8,
    decay: u8,
}

impl Envelope {
    fn save(&self, w: &mut StateWriter) {
        w.bool(self.start);
        w.bool(self.looping);
        w.bool(self.constant);
        w.u8(self.volume);
        w.u8(self.divider);
        w.u8(self.decay);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.start = r.bool();
        self.looping = r.bool();
        self.constant = r.bool();
        self.volume = r.u8();
        self.divider = r.u8();
        self.decay = r.u8();
    }

    fn clock(&mut self) {
        if self.start {
            self.start = false;
            self.decay = 15;
            self.divider = self.volume;
        } else if self.divider == 0 {
            self.divider = self.volume;
            if self.decay > 0 {
                self.decay -= 1;
            } else if self.looping {
                self.decay = 15;
            }
        } else {
            self.divider -= 1;
        }
    }

    fn output(&self) -> u8 {
        if self.constant { self.volume } else { self.decay }
    }
}

// ---------------- pulso ----------------
struct Pulse {
    ch: u8,
    enabled: bool,
    duty: u8,
    seq: u8,
    timer: u16,
    period: u16,
    env: Envelope,
    len: u8,
    halt: bool,
    sweep_enabled: bool,
    sweep_period: u8,
    sweep_negate: bool,
    sweep_shift: u8,
    sweep_reload: bool,
    sweep_divider: u8,
}

impl Pulse {
    fn save(&self, w: &mut StateWriter) {
        w.bool(self.enabled);
        w.u8(self.duty);
        w.u8(self.seq);
        w.u16(self.timer);
        w.u16(self.period);
        self.env.save(w);
        w.u8(self.len);
        w.bool(self.halt);
        w.bool(self.sweep_enabled);
        w.u8(self.sweep_period);
        w.bool(self.sweep_negate);
        w.u8(self.sweep_shift);
        w.bool(self.sweep_reload);
        w.u8(self.sweep_divider);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.enabled = r.bool();
        self.duty = r.u8() & 3;
        self.seq = r.u8() & 7;
        self.timer = r.u16();
        self.period = r.u16();
        self.env.load(r);
        self.len = r.u8();
        self.halt = r.bool();
        self.sweep_enabled = r.bool();
        self.sweep_period = r.u8();
        self.sweep_negate = r.bool();
        self.sweep_shift = r.u8() & 7;
        self.sweep_reload = r.bool();
        self.sweep_divider = r.u8();
    }

    fn new(ch: u8) -> Self {
        Self {
            ch,
            enabled: false,
            duty: 0,
            seq: 0,
            timer: 0,
            period: 0,
            env: Envelope::default(),
            len: 0,
            halt: false,
            sweep_enabled: false,
            sweep_period: 0,
            sweep_negate: false,
            sweep_shift: 0,
            sweep_reload: false,
            sweep_divider: 0,
        }
    }

    fn write(&mut self, reg: u16, val: u8) {
        match reg & 3 {
            0 => {
                self.duty = val >> 6;
                self.halt = val & 0x20 != 0;
                self.env.looping = self.halt;
                self.env.constant = val & 0x10 != 0;
                self.env.volume = val & 0x0F;
            }
            1 => {
                self.sweep_enabled = val & 0x80 != 0;
                self.sweep_period = (val >> 4) & 7;
                self.sweep_negate = val & 8 != 0;
                self.sweep_shift = val & 7;
                self.sweep_reload = true;
            }
            2 => self.period = (self.period & 0x700) | val as u16,
            _ => {
                self.period = (self.period & 0x0FF) | (((val & 7) as u16) << 8);
                if self.enabled {
                    self.len = LENGTH_TABLE[(val >> 3) as usize];
                }
                self.seq = 0;
                self.env.start = true;
            }
        }
    }

    fn tick_timer(&mut self) {
        if self.timer == 0 {
            self.timer = self.period;
            self.seq = (self.seq + 1) & 7;
        } else {
            self.timer -= 1;
        }
    }

    /// Pulso 1 usa complemento a uno (resta uno más), pulso 2 complemento a dos.
    fn target(&self) -> i32 {
        let change = (self.period >> self.sweep_shift) as i32;
        if self.sweep_negate {
            self.period as i32 - change - if self.ch == 1 { 1 } else { 0 }
        } else {
            self.period as i32 + change
        }
    }

    fn muted(&self) -> bool {
        let t = self.target();
        self.period < 8 || t < 0 || t > 0x7FF
    }

    fn clock_sweep(&mut self) {
        let t = self.target();
        if self.sweep_divider == 0 && self.sweep_enabled && self.sweep_shift > 0 && !self.muted() {
            self.period = t as u16;
        }
        if self.sweep_divider == 0 || self.sweep_reload {
            self.sweep_divider = self.sweep_period;
            self.sweep_reload = false;
        } else {
            self.sweep_divider -= 1;
        }
    }

    fn clock_length(&mut self) {
        if !self.halt && self.len > 0 {
            self.len -= 1;
        }
    }

    fn output(&self) -> u8 {
        if self.len == 0 || DUTY[self.duty as usize][self.seq as usize] == 0 || self.muted() {
            0
        } else {
            self.env.output()
        }
    }
}

// ---------------- triángulo ----------------
struct Triangle {
    enabled: bool,
    control: bool, // también detiene el contador de longitud
    linear_reload_val: u8,
    linear: u8,
    linear_reload: bool,
    period: u16,
    timer: u16,
    seq: u8,
    len: u8,
}

impl Triangle {
    fn save(&self, w: &mut StateWriter) {
        w.bool(self.enabled);
        w.bool(self.control);
        w.u8(self.linear_reload_val);
        w.u8(self.linear);
        w.bool(self.linear_reload);
        w.u16(self.period);
        w.u16(self.timer);
        w.u8(self.seq);
        w.u8(self.len);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.enabled = r.bool();
        self.control = r.bool();
        self.linear_reload_val = r.u8();
        self.linear = r.u8();
        self.linear_reload = r.bool();
        self.period = r.u16();
        self.timer = r.u16();
        self.seq = r.u8() & 31;
        self.len = r.u8();
    }

    fn new() -> Self {
        Self {
            enabled: false,
            control: false,
            linear_reload_val: 0,
            linear: 0,
            linear_reload: false,
            period: 0,
            timer: 0,
            seq: 0,
            len: 0,
        }
    }

    fn write(&mut self, reg: u16, val: u8) {
        match reg & 3 {
            0 => {
                self.control = val & 0x80 != 0;
                self.linear_reload_val = val & 0x7F;
            }
            2 => self.period = (self.period & 0x700) | val as u16,
            3 => {
                self.period = (self.period & 0x0FF) | (((val & 7) as u16) << 8);
                if self.enabled {
                    self.len = LENGTH_TABLE[(val >> 3) as usize];
                }
                self.linear_reload = true;
            }
            _ => {}
        }
    }

    fn tick_timer(&mut self) {
        if self.timer == 0 {
            self.timer = self.period;
            if self.len > 0 && self.linear > 0 {
                self.seq = (self.seq + 1) & 31;
            }
        } else {
            self.timer -= 1;
        }
    }

    fn clock_linear(&mut self) {
        if self.linear_reload {
            self.linear = self.linear_reload_val;
        } else if self.linear > 0 {
            self.linear -= 1;
        }
        if !self.control {
            self.linear_reload = false;
        }
    }

    fn clock_length(&mut self) {
        if !self.control && self.len > 0 {
            self.len -= 1;
        }
    }

    fn output(&self) -> u8 {
        if self.period < 2 { 7 } else { TRIANGLE_SEQ[self.seq as usize] } // ultrasónico: nivel medio
    }
}

// ---------------- ruido ----------------
struct Noise {
    enabled: bool,
    env: Envelope,
    halt: bool,
    mode: bool,
    period_idx: u8,
    timer: u16,
    shift: u16,
    len: u8,
}

impl Noise {
    fn save(&self, w: &mut StateWriter) {
        w.bool(self.enabled);
        self.env.save(w);
        w.bool(self.halt);
        w.bool(self.mode);
        w.u8(self.period_idx);
        w.u16(self.timer);
        w.u16(self.shift);
        w.u8(self.len);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.enabled = r.bool();
        self.env.load(r);
        self.halt = r.bool();
        self.mode = r.bool();
        self.period_idx = r.u8() & 15;
        self.timer = r.u16();
        self.shift = r.u16().max(1);
        self.len = r.u8();
    }

    fn new() -> Self {
        Self { enabled: false, env: Envelope::default(), halt: false, mode: false, period_idx: 0, timer: 0, shift: 1, len: 0 }
    }

    fn write(&mut self, reg: u16, val: u8) {
        match reg & 3 {
            0 => {
                self.halt = val & 0x20 != 0;
                self.env.looping = self.halt;
                self.env.constant = val & 0x10 != 0;
                self.env.volume = val & 0x0F;
            }
            2 => {
                self.mode = val & 0x80 != 0;
                self.period_idx = val & 0x0F;
            }
            3 => {
                if self.enabled {
                    self.len = LENGTH_TABLE[(val >> 3) as usize];
                }
                self.env.start = true;
            }
            _ => {}
        }
    }

    fn tick(&mut self, period: u16) {
        if self.timer == 0 {
            self.timer = period - 1;
            let bit = if self.mode { 6 } else { 1 };
            let feedback = (self.shift & 1) ^ ((self.shift >> bit) & 1);
            self.shift = (self.shift >> 1) | (feedback << 14);
        } else {
            self.timer -= 1;
        }
    }

    fn clock_length(&mut self) {
        if !self.halt && self.len > 0 {
            self.len -= 1;
        }
    }

    fn output(&self) -> u8 {
        if self.len == 0 || self.shift & 1 == 1 { 0 } else { self.env.output() }
    }
}

// ---------------- DMC ----------------
struct Dmc {
    irq_enable: bool,
    looping: bool,
    rate_idx: u8,
    timer: u16,
    level: u8,
    addr_reg: u16,
    len_reg: u16,
    cur_addr: u16,
    remaining: u16,
    buffer: Option<u8>,
    shift: u8,
    bits_left: u8,
    silence: bool,
    irq_flag: bool,
}

impl Dmc {
    fn save(&self, w: &mut StateWriter) {
        w.bool(self.irq_enable);
        w.bool(self.looping);
        w.u8(self.rate_idx);
        w.u16(self.timer);
        w.u8(self.level);
        w.u16(self.addr_reg);
        w.u16(self.len_reg);
        w.u16(self.cur_addr);
        w.u16(self.remaining);
        w.bool(self.buffer.is_some());
        w.u8(self.buffer.unwrap_or(0));
        w.u8(self.shift);
        w.u8(self.bits_left);
        w.bool(self.silence);
        w.bool(self.irq_flag);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.irq_enable = r.bool();
        self.looping = r.bool();
        self.rate_idx = r.u8() & 15;
        self.timer = r.u16();
        self.level = r.u8() & 0x7F;
        self.addr_reg = r.u16();
        self.len_reg = r.u16();
        self.cur_addr = r.u16();
        self.remaining = r.u16();
        let has = r.bool();
        let b = r.u8();
        self.buffer = has.then_some(b);
        self.shift = r.u8();
        self.bits_left = r.u8().clamp(1, 8);
        self.silence = r.bool();
        self.irq_flag = r.bool();
    }

    fn new() -> Self {
        Self {
            irq_enable: false,
            looping: false,
            rate_idx: 0,
            timer: 0,
            level: 0,
            addr_reg: 0xC000,
            len_reg: 1,
            cur_addr: 0xC000,
            remaining: 0,
            buffer: None,
            shift: 0,
            bits_left: 8,
            silence: true,
            irq_flag: false,
        }
    }

    fn write(&mut self, reg: u16, val: u8) {
        match reg & 3 {
            0 => {
                self.irq_enable = val & 0x80 != 0;
                self.looping = val & 0x40 != 0;
                self.rate_idx = val & 0x0F;
                if !self.irq_enable {
                    self.irq_flag = false;
                }
            }
            1 => self.level = val & 0x7F,
            2 => self.addr_reg = 0xC000 | ((val as u16) << 6),
            _ => self.len_reg = ((val as u16) << 4) | 1,
        }
    }

    fn restart(&mut self) {
        self.cur_addr = self.addr_reg;
        self.remaining = self.len_reg;
    }

    /// Lee el siguiente byte de la muestra (roba ciclos a la CPU).
    fn fetch(&mut self, cart: &Cartridge) -> u32 {
        if self.buffer.is_some() || self.remaining == 0 {
            return 0;
        }
        self.buffer = Some(cart.cpu_read(self.cur_addr));
        self.cur_addr = if self.cur_addr == 0xFFFF { 0x8000 } else { self.cur_addr + 1 };
        self.remaining -= 1;
        if self.remaining == 0 {
            if self.looping {
                self.restart();
            } else if self.irq_enable {
                self.irq_flag = true;
            }
        }
        4
    }

    fn tick(&mut self, rates: &[u16; 16], cart: &Cartridge) -> u32 {
        if self.timer == 0 {
            self.timer = rates[self.rate_idx as usize] - 1;
            if !self.silence {
                if self.shift & 1 != 0 {
                    if self.level <= 125 {
                        self.level += 2;
                    }
                } else if self.level >= 2 {
                    self.level -= 2;
                }
            }
            self.shift >>= 1;
            self.bits_left -= 1;
            if self.bits_left == 0 {
                self.bits_left = 8;
                match self.buffer.take() {
                    Some(b) => {
                        self.shift = b;
                        self.silence = false;
                    }
                    None => self.silence = true,
                }
            }
        } else {
            self.timer -= 1;
        }
        self.fetch(cart)
    }
}

// ---------------- filtros ----------------
struct HighPass {
    a: f32,
    prev_in: f32,
    prev_out: f32,
}

impl HighPass {
    fn save(&self, w: &mut StateWriter) {
        w.f32(self.prev_in);
        w.f32(self.prev_out);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.prev_in = r.f32();
        self.prev_out = r.f32();
    }

    fn new(fc: f32) -> Self {
        let rc = 1.0 / (2.0 * std::f32::consts::PI * fc);
        let dt = 1.0 / SAMPLE_RATE as f32;
        Self { a: rc / (rc + dt), prev_in: 0.0, prev_out: 0.0 }
    }

    fn process(&mut self, x: f32) -> f32 {
        let y = self.a * (self.prev_out + x - self.prev_in);
        self.prev_in = x;
        self.prev_out = y;
        y
    }
}

struct LowPass {
    a: f32,
    prev: f32,
}

impl LowPass {
    fn save(&self, w: &mut StateWriter) {
        w.f32(self.prev);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.prev = r.f32();
    }

    fn new(fc: f32) -> Self {
        let rc = 1.0 / (2.0 * std::f32::consts::PI * fc);
        let dt = 1.0 / SAMPLE_RATE as f32;
        Self { a: dt / (rc + dt), prev: 0.0 }
    }

    fn process(&mut self, x: f32) -> f32 {
        self.prev += self.a * (x - self.prev);
        self.prev
    }
}

// ---------------- APU ----------------
pub struct Apu {
    region: Region,
    pulse: [Pulse; 2],
    triangle: Triangle,
    noise: Noise,
    dmc: Dmc,

    mode5: bool,
    irq_inhibit: bool,
    fc_cycle: u32,
    frame_irq: bool,
    odd: bool,

    pulse_table: [f32; 31],
    tnd_table: [f32; 203],
    cycles_per_sample: f64,
    phase: f64,
    acc: f32,
    acc_n: u32,
    hp1: HighPass,
    hp2: HighPass,
    lp: LowPass,

    pub samples: Vec<f32>,
}

impl Apu {
    pub fn save_state(&self, w: &mut StateWriter) {
        self.pulse[0].save(w);
        self.pulse[1].save(w);
        self.triangle.save(w);
        self.noise.save(w);
        self.dmc.save(w);
        w.bool(self.mode5);
        w.bool(self.irq_inhibit);
        w.u32(self.fc_cycle);
        w.bool(self.frame_irq);
        w.bool(self.odd);
        w.f64(self.phase);
        w.f32(self.acc);
        w.u32(self.acc_n);
        self.hp1.save(w);
        self.hp2.save(w);
        self.lp.save(w);
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        self.pulse[0].load(r);
        self.pulse[1].load(r);
        self.triangle.load(r);
        self.noise.load(r);
        self.dmc.load(r);
        self.mode5 = r.bool();
        self.irq_inhibit = r.bool();
        self.fc_cycle = r.u32();
        self.frame_irq = r.bool();
        self.odd = r.bool();
        self.phase = r.f64();
        self.acc = r.f32();
        self.acc_n = r.u32();
        self.hp1.load(r);
        self.hp2.load(r);
        self.lp.load(r);
        self.samples.clear();
    }

    pub fn new(region: Region) -> Self {
        let mut pulse_table = [0.0f32; 31];
        for n in 1..31 {
            pulse_table[n] = 95.52 / (8128.0 / n as f32 + 100.0);
        }
        let mut tnd_table = [0.0f32; 203];
        for n in 1..203 {
            tnd_table[n] = 163.67 / (24329.0 / n as f32 + 100.0);
        }
        Self {
            region,
            pulse: [Pulse::new(1), Pulse::new(2)],
            triangle: Triangle::new(),
            noise: Noise::new(),
            dmc: Dmc::new(),
            mode5: false,
            irq_inhibit: false,
            fc_cycle: 0,
            frame_irq: false,
            odd: false,
            pulse_table,
            tnd_table,
            cycles_per_sample: region.cpu_hz() / SAMPLE_RATE as f64,
            phase: 0.0,
            acc: 0.0,
            acc_n: 0,
            hp1: HighPass::new(90.0),
            hp2: HighPass::new(442.0),
            lp: LowPass::new(14_000.0),
            samples: Vec::new(),
        }
    }

    pub fn write_reg(&mut self, addr: u16, val: u8) {
        match addr {
            0x4000..=0x4003 => self.pulse[0].write(addr, val),
            0x4004..=0x4007 => self.pulse[1].write(addr, val),
            0x4008..=0x400B => self.triangle.write(addr, val),
            0x400C..=0x400F => self.noise.write(addr, val),
            0x4010..=0x4013 => self.dmc.write(addr, val),
            0x4015 => {
                for (i, p) in self.pulse.iter_mut().enumerate() {
                    p.enabled = val & (1 << i) != 0;
                    if !p.enabled {
                        p.len = 0;
                    }
                }
                self.triangle.enabled = val & 4 != 0;
                if !self.triangle.enabled {
                    self.triangle.len = 0;
                }
                self.noise.enabled = val & 8 != 0;
                if !self.noise.enabled {
                    self.noise.len = 0;
                }
                self.dmc.irq_flag = false;
                if val & 0x10 != 0 {
                    if self.dmc.remaining == 0 {
                        self.dmc.restart();
                    }
                } else {
                    self.dmc.remaining = 0;
                }
            }
            0x4017 => {
                self.mode5 = val & 0x80 != 0;
                self.irq_inhibit = val & 0x40 != 0;
                if self.irq_inhibit {
                    self.frame_irq = false;
                }
                self.fc_cycle = 0;
                if self.mode5 {
                    self.quarter_frame();
                    self.half_frame();
                }
            }
            _ => {}
        }
    }

    /// Lectura de $4015 (estado de los canales e interrupciones).
    pub fn read_status(&mut self) -> u8 {
        let mut s = 0;
        if self.pulse[0].len > 0 {
            s |= 0x01;
        }
        if self.pulse[1].len > 0 {
            s |= 0x02;
        }
        if self.triangle.len > 0 {
            s |= 0x04;
        }
        if self.noise.len > 0 {
            s |= 0x08;
        }
        if self.dmc.remaining > 0 {
            s |= 0x10;
        }
        if self.frame_irq {
            s |= 0x40;
        }
        if self.dmc.irq_flag {
            s |= 0x80;
        }
        self.frame_irq = false;
        s
    }

    pub fn irq_pending(&self) -> bool {
        self.frame_irq || self.dmc.irq_flag
    }

    fn quarter_frame(&mut self) {
        for p in self.pulse.iter_mut() {
            p.env.clock();
        }
        self.noise.env.clock();
        self.triangle.clock_linear();
    }

    fn half_frame(&mut self) {
        for p in self.pulse.iter_mut() {
            p.clock_length();
            p.clock_sweep();
        }
        self.triangle.clock_length();
        self.noise.clock_length();
    }

    fn clock_frame_counter(&mut self) {
        let steps: [u32; 5] = if self.region == Region::Pal {
            [8313, 16627, 24939, 33253, 41565]
        } else {
            [7457, 14913, 22371, 29829, 37281]
        };
        self.fc_cycle += 1;
        let c = self.fc_cycle;
        if !self.mode5 {
            if c == steps[0] {
                self.quarter_frame();
            } else if c == steps[1] {
                self.quarter_frame();
                self.half_frame();
            } else if c == steps[2] {
                self.quarter_frame();
            } else if c == steps[3] {
                self.quarter_frame();
                self.half_frame();
                if !self.irq_inhibit {
                    self.frame_irq = true;
                }
                self.fc_cycle = 0;
            }
        } else if c == steps[0] {
            self.quarter_frame();
        } else if c == steps[1] {
            self.quarter_frame();
            self.half_frame();
        } else if c == steps[2] {
            self.quarter_frame();
        } else if c == steps[4] {
            self.quarter_frame();
            self.half_frame();
            self.fc_cycle = 0;
        }
    }

    /// Un ciclo de CPU. Devuelve los ciclos que el DMC le roba a la CPU.
    pub fn tick(&mut self, cart: &Cartridge) -> u32 {
        self.clock_frame_counter();
        self.triangle.tick_timer();
        self.odd = !self.odd;
        if self.odd {
            self.pulse[0].tick_timer();
            self.pulse[1].tick_timer();
        }

        let pal = self.region == Region::Pal;
        let noise_table = if pal { &NOISE_PERIOD_PAL } else { &NOISE_PERIOD_NTSC };
        let noise_period = noise_table[self.noise.period_idx as usize];
        self.noise.tick(noise_period);

        let rates = if pal { &DMC_RATE_PAL } else { &DMC_RATE_NTSC };
        let stall = self.dmc.tick(rates, cart);

        self.output_sample();
        stall
    }

    fn output_sample(&mut self) {
        let p = (self.pulse[0].output() + self.pulse[1].output()) as usize;
        let t = self.triangle.output() as usize * 3 + self.noise.output() as usize * 2 + self.dmc.level as usize;
        self.acc += self.pulse_table[p] + self.tnd_table[t];
        self.acc_n += 1;
        self.phase += 1.0;
        if self.phase >= self.cycles_per_sample {
            self.phase -= self.cycles_per_sample;
            let raw = self.acc / self.acc_n as f32;
            self.acc = 0.0;
            self.acc_n = 0;
            let s = self.lp.process(self.hp2.process(self.hp1.process(raw)));
            if self.samples.len() < MAX_BUFFERED {
                self.samples.push(s.clamp(-1.0, 1.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cart() -> Cartridge {
        let mut rom = vec![0u8; 16 + 16 * 1024 + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1;
        rom[5] = 1;
        Cartridge::from_ines(&rom).unwrap()
    }

    #[test]
    fn genera_48000_muestras_por_segundo() {
        let cart = cart();
        let mut apu = Apu::new(Region::Ntsc);
        for _ in 0..1_789_773 {
            apu.tick(&cart);
        }
        assert!((apu.samples.len() as i64 - 48_000).abs() <= 2, "muestras: {}", apu.samples.len());
    }

    #[test]
    fn contador_de_longitud_y_estado() {
        let mut apu = Apu::new(Region::Ntsc);
        apu.write_reg(0x4015, 0x01);
        apu.write_reg(0x4003, 0x08); // longitud índice 1 = 254
        assert!(apu.read_status() & 1 != 0);
        apu.write_reg(0x4015, 0x00);
        assert_eq!(apu.read_status() & 1, 0);
    }

    #[test]
    fn irq_del_contador_de_cuadros() {
        let cart = cart();
        let mut apu = Apu::new(Region::Ntsc);
        for _ in 0..29_831 {
            apu.tick(&cart);
        }
        assert!(apu.irq_pending());
        assert!(apu.read_status() & 0x40 != 0);
        assert!(!apu.irq_pending()); // leer $4015 lo reconoce
    }

    #[test]
    fn el_pulso_suena() {
        let cart = cart();
        let mut apu = Apu::new(Region::Ntsc);
        apu.write_reg(0x4015, 0x01);
        apu.write_reg(0x4000, 0xBF); // ciclo 50 %, volumen fijo 15, longitud detenida
        apu.write_reg(0x4002, 0xFD);
        apu.write_reg(0x4003, 0x00);
        for _ in 0..100_000 {
            apu.tick(&cart);
        }
        let max = apu.samples.iter().cloned().fold(f32::MIN, f32::max);
        let min = apu.samples.iter().cloned().fold(f32::MAX, f32::min);
        assert!(max - min > 0.02, "rango: {}", max - min);
    }
}
