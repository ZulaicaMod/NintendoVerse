//! Subsistema de audio: CPU Sony SPC700, 64 KB de RAM, ROM de arranque (IPL), cuatro
//! puertos y tres temporizadores hacia la CPU principal, y el DSP de sonido (voces BRR,
//! envolventes, ruido y eco).

use emu_core::{StateReader, StateWriter};

use crate::dsp::Dsp;

pub const IPL: [u8; 64] = [
    0xCD, 0xEF, 0xBD, 0xE8, 0x00, 0xC6, 0x1D, 0xD0, 0xFC, 0x8F, 0xAA, 0xF4, 0x8F, 0xBB, 0xF5, 0x78, 0xCC, 0xF4, 0xD0, 0xFB, 0x2F,
    0x19, 0xEB, 0xF4, 0xD0, 0xFC, 0x7E, 0xF4, 0xD0, 0x0B, 0xE4, 0xF5, 0xCB, 0xF4, 0xD7, 0x00, 0xFC, 0xD0, 0xF3, 0xAB, 0x01, 0x10,
    0xEF, 0x7E, 0xF4, 0x10, 0xEB, 0xBA, 0xF6, 0xDA, 0x00, 0xBA, 0xF4, 0xC4, 0xF4, 0xDD, 0x5D, 0xD0, 0xDB, 0x1F, 0x00, 0x00, 0xC0,
    0xFF,
];

/// Ciclos del SPC700 por opcode (aproximados; las ramas tomadas suman 2).
const CYCLES: [u8; 256] = [
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 5, 4, 5, 4, 6, 8, //
    4, 8, 4, 5, 4, 5, 5, 6, 5, 5, 6, 5, 2, 2, 4, 6, //
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 5, 4, 5, 4, 5, 4, //
    4, 8, 4, 5, 4, 5, 5, 6, 5, 5, 6, 5, 2, 2, 3, 8, //
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 4, 4, 5, 4, 6, 6, //
    4, 8, 4, 5, 4, 5, 5, 6, 5, 5, 4, 5, 2, 2, 4, 3, //
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 4, 4, 5, 4, 5, 5, //
    4, 8, 4, 5, 4, 5, 5, 6, 5, 5, 5, 5, 2, 2, 3, 6, //
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 5, 4, 5, 4, 5, 2, //
    4, 8, 4, 5, 4, 5, 5, 6, 5, 5, 5, 5, 2, 2, 12, 5, //
    3, 8, 4, 5, 3, 4, 3, 6, 2, 6, 4, 4, 5, 4, 5, 4, //
    4, 8, 4, 5, 4, 5, 5, 6, 5, 5, 5, 5, 2, 2, 3, 4, //
    3, 8, 4, 5, 4, 5, 4, 7, 2, 5, 6, 4, 5, 2, 4, 5, //
    4, 8, 4, 5, 5, 6, 6, 7, 4, 5, 5, 5, 2, 2, 6, 3, //
    2, 8, 4, 5, 3, 4, 3, 6, 2, 4, 5, 3, 4, 3, 4, 3, //
    2, 8, 4, 5, 4, 5, 5, 6, 3, 4, 5, 4, 2, 2, 4, 3, //
];

const FC: u8 = 0x01;
const FZ: u8 = 0x02;
const FI: u8 = 0x04;
const FH: u8 = 0x08;
const FB: u8 = 0x10;
const FP: u8 = 0x20;
const FV: u8 = 0x40;
const FN: u8 = 0x80;

/// Ciclos maestros del SNES por ciclo del SPC700 (21,477 MHz / 1,024 MHz ≈ 21).
const MASTER_PER_SPC: i64 = 21;

/// El DSP genera una muestra estéreo cada 32 ciclos del SPC700 (32 kHz).
pub const SPC_CYCLES_PER_DSP_SAMPLE: u32 = 32;

/// Frecuencia real de salida del DSP para un reloj maestro dado.
pub fn dsp_rate(master_hz: f64) -> u32 {
    (master_hz / (MASTER_PER_SPC as f64 * SPC_CYCLES_PER_DSP_SAMPLE as f64)).round() as u32
}

#[derive(Clone, Copy, Default)]
struct Timer {
    enabled: bool,
    target: u8,
    div: u32,
    s1: u16,
    s2: u8,
}

impl Timer {
    fn tick(&mut self, cycles: u32, period: u32) {
        self.div += cycles;
        while self.div >= period {
            self.div -= period;
            if self.enabled {
                self.s1 += 1;
                let target = if self.target == 0 { 256 } else { self.target as u16 };
                if self.s1 >= target {
                    self.s1 = 0;
                    self.s2 = (self.s2 + 1) & 0x0F;
                }
            }
        }
    }
}

pub struct Apu {
    pub ram: Vec<u8>,
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub psw: u8,
    /// Escritos por la CPU principal, leídos por el SPC700 en $F4-$F7.
    pub in_ports: [u8; 4],
    /// Escritos por el SPC700, leídos por la CPU principal en $2140-$2143.
    pub out_ports: [u8; 4],
    control: u8,
    dsp_addr: u8,
    pub dsp: Dsp,
    /// Muestras estéreo intercaladas (L, R) pendientes de entregar al frontend.
    pub samples: Vec<f32>,
    dsp_credit: u32,
    timers: [Timer; 3],
    pub ipl_on: bool,
    halted: bool,
    credit: i64,
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}

impl Apu {
    pub fn new() -> Self {
        Self {
            ram: vec![0; 0x10000],
            a: 0,
            x: 0,
            y: 0,
            sp: 0xEF,
            pc: 0xFFC0,
            psw: 0,
            in_ports: [0; 4],
            out_ports: [0; 4],
            control: 0x80,
            dsp_addr: 0,
            dsp: {
                let mut d = Dsp::new();
                d.write(0x6C, 0xE0); // FLG: reset + silencio + eco desactivado
                d
            },
            samples: Vec::new(),
            dsp_credit: 0,
            timers: [Timer::default(); 3],
            ipl_on: true,
            halted: false,
            credit: 0,
        }
    }

    pub fn reset(&mut self) {
        let ram = std::mem::take(&mut self.ram);
        *self = Self::new();
        self.ram = ram;
    }

    // ---------------------------------------------------------------- puertos con la CPU principal
    pub fn cpu_read(&self, port: usize) -> u8 {
        self.out_ports[port & 3]
    }
    pub fn cpu_write(&mut self, port: usize, v: u8) {
        self.in_ports[port & 3] = v;
    }

    /// Avanza el SPC700 el tiempo que pasó en la CPU principal (ciclos maestros).
    pub fn run(&mut self, master: u32) {
        self.credit += master as i64;
        while self.credit > 0 {
            let cycles = self.step();
            self.credit -= cycles as i64 * MASTER_PER_SPC;
            self.dsp_credit += cycles;
            while self.dsp_credit >= SPC_CYCLES_PER_DSP_SAMPLE {
                self.dsp_credit -= SPC_CYCLES_PER_DSP_SAMPLE;
                let (l, r) = self.dsp.sample(&mut self.ram);
                self.samples.push(l as f32 / 32768.0);
                self.samples.push(r as f32 / 32768.0);
            }
        }
        // si nadie recoge el audio, no dejar que crezca sin límite
        if self.samples.len() > 1_048_576 {
            let drop = self.samples.len() - 262_144;
            self.samples.drain(..drop);
        }
    }

    /// Vacía el búfer de audio hacia el frontend (f32 estéreo intercalado).
    pub fn drain_audio(&mut self, out: &mut Vec<f32>) {
        out.extend_from_slice(&self.samples);
        self.samples.clear();
    }

    // ---------------------------------------------------------------- memoria
    fn rd(&mut self, a: u16) -> u8 {
        match a {
            0xF0 | 0xF1 => 0,
            0xF2 => self.dsp_addr,
            0xF3 => self.dsp.read(self.dsp_addr & 0x7F),
            0xF4..=0xF7 => self.in_ports[(a - 0xF4) as usize],
            0xFD..=0xFF => {
                let t = &mut self.timers[(a - 0xFD) as usize];
                std::mem::take(&mut t.s2)
            }
            0xFA..=0xFC => 0,
            0xFFC0..=0xFFFF if self.ipl_on => IPL[(a - 0xFFC0) as usize],
            _ => self.ram[a as usize],
        }
    }

    fn wr(&mut self, a: u16, v: u8) {
        match a {
            0xF1 => {
                for (i, t) in self.timers.iter_mut().enumerate() {
                    let on = v & (1 << i) != 0;
                    if on && !t.enabled {
                        t.s1 = 0;
                        t.s2 = 0;
                    }
                    t.enabled = on;
                }
                if v & 0x10 != 0 {
                    self.in_ports[0] = 0;
                    self.in_ports[1] = 0;
                }
                if v & 0x20 != 0 {
                    self.in_ports[2] = 0;
                    self.in_ports[3] = 0;
                }
                self.ipl_on = v & 0x80 != 0;
                self.control = v;
            }
            0xF2 => self.dsp_addr = v,
            0xF3 => {
                if self.dsp_addr < 0x80 {
                    self.dsp.write(self.dsp_addr, v);
                }
            }
            0xF4..=0xF7 => self.out_ports[(a - 0xF4) as usize] = v,
            0xFA..=0xFC => self.timers[(a - 0xFA) as usize].target = v,
            0xF0 | 0xFD..=0xFF => {}
            _ => self.ram[a as usize] = v,
        }
    }

    fn rd16_page(&mut self, a: u16) -> u16 {
        let lo = self.rd(a) as u16;
        let hi = self.rd((a & 0xFF00) | (a.wrapping_add(1) & 0xFF)) as u16;
        lo | hi << 8
    }

    fn f8(&mut self) -> u8 {
        let v = self.rd(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn f16(&mut self) -> u16 {
        let lo = self.f8() as u16;
        lo | (self.f8() as u16) << 8
    }

    fn dpb(&self) -> u16 {
        if self.psw & FP != 0 { 0x100 } else { 0 }
    }
    fn dp(&mut self) -> u16 {
        self.f8() as u16 | self.dpb()
    }
    fn dpx(&mut self) -> u16 {
        self.f8().wrapping_add(self.x) as u16 | self.dpb()
    }
    fn dp_ind_x(&mut self) -> u16 {
        let p = self.dpx();
        self.rd16_page(p)
    }
    fn dp_ind_y(&mut self) -> u16 {
        let p = self.dp();
        self.rd16_page(p).wrapping_add(self.y as u16)
    }

    fn push(&mut self, v: u8) {
        self.ram[0x100 | self.sp as usize] = v;
        self.sp = self.sp.wrapping_sub(1);
    }
    fn pop(&mut self) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        self.ram[0x100 | self.sp as usize]
    }
    fn push16(&mut self, v: u16) {
        self.push((v >> 8) as u8);
        self.push(v as u8);
    }
    fn pop16(&mut self) -> u16 {
        let lo = self.pop() as u16;
        lo | (self.pop() as u16) << 8
    }

    // ---------------------------------------------------------------- banderas y aritmética
    fn nz(&mut self, v: u8) -> u8 {
        self.psw = (self.psw & !(FN | FZ)) | (v & 0x80) | if v == 0 { FZ } else { 0 };
        v
    }
    fn set(&mut self, f: u8, on: bool) {
        self.psw = (self.psw & !f) | if on { f } else { 0 };
    }

    fn adc(&mut self, a: u8, b: u8) -> u8 {
        let c = (self.psw & FC) as u16;
        let r = a as u16 + b as u16 + c;
        self.set(FC, r > 0xFF);
        self.set(FH, (a & 0xF) + (b & 0xF) + c as u8 > 0xF);
        self.set(FV, (!(a ^ b) & (a ^ r as u8) & 0x80) != 0);
        self.nz(r as u8)
    }

    fn sbc(&mut self, a: u8, b: u8) -> u8 {
        self.adc(a, !b)
    }

    fn cmp(&mut self, a: u8, b: u8) {
        let r = a.wrapping_sub(b);
        self.set(FC, a >= b);
        self.nz(r);
    }

    /// 0 OR, 1 AND, 2 EOR, 3 CMP, 4 ADC, 5 SBC. Devuelve el resultado (CMP no lo guarda).
    fn alu(&mut self, kind: u8, a: u8, b: u8) -> u8 {
        match kind {
            0 => self.nz(a | b),
            1 => self.nz(a & b),
            2 => self.nz(a ^ b),
            3 => {
                self.cmp(a, b);
                a
            }
            4 => self.adc(a, b),
            _ => self.sbc(a, b),
        }
    }

    fn shift(&mut self, kind: u8, v: u8) -> u8 {
        let c = self.psw & FC != 0;
        let (r, out) = match kind {
            0 => (v << 1, v & 0x80 != 0),
            1 => ((v << 1) | c as u8, v & 0x80 != 0),
            2 => (v >> 1, v & 1 != 0),
            _ => ((v >> 1) | if c { 0x80 } else { 0 }, v & 1 != 0),
        };
        self.set(FC, out);
        self.nz(r)
    }

    fn branch(&mut self, cond: bool, cycles: &mut u32) {
        let off = self.f8() as i8;
        if cond {
            self.pc = self.pc.wrapping_add(off as i16 as u16);
            *cycles += 2;
        }
    }

    fn mem_bit(&mut self) -> (u16, u8) {
        let m = self.f16();
        (m & 0x1FFF, (m >> 13) as u8)
    }

    // ---------------------------------------------------------------- ejecución
    /// Ejecuta una instrucción y devuelve los ciclos del SPC700 que tardó.
    pub fn step(&mut self) -> u32 {
        for (i, t) in self.timers.iter_mut().enumerate() {
            let _ = (i, t); // los temporizadores avanzan abajo con los ciclos de la instrucción
        }
        if self.halted {
            self.tick_timers(2);
            return 2;
        }
        let op = self.f8();
        let mut cycles = CYCLES[op as usize] as u32;
        self.exec(op, &mut cycles);
        self.tick_timers(cycles);
        cycles
    }

    fn tick_timers(&mut self, cycles: u32) {
        self.timers[0].tick(cycles, 128);
        self.timers[1].tick(cycles, 128);
        self.timers[2].tick(cycles, 16);
    }

    fn exec(&mut self, op: u8, cycles: &mut u32) {
        // ---- OR / AND / EOR / CMP / ADC / SBC ----
        if op < 0xC0 && (4..=9).contains(&(op & 0x0F)) {
            let kind = op >> 5;
            let odd = op & 0x10 != 0;
            match (op & 0x0F, odd) {
                (9, false) => {
                    let s = self.dp();
                    let d = self.dp();
                    let (b, a) = (self.rd(s), self.rd(d));
                    let r = self.alu(kind, a, b);
                    if kind != 3 {
                        self.wr(d, r);
                    }
                }
                (8, true) => {
                    let imm = self.f8();
                    let d = self.dp();
                    let a = self.rd(d);
                    let r = self.alu(kind, a, imm);
                    if kind != 3 {
                        self.wr(d, r);
                    }
                }
                (9, true) => {
                    let (xa, ya) = (self.x as u16 | self.dpb(), self.y as u16 | self.dpb());
                    let (a, b) = (self.rd(xa), self.rd(ya));
                    let r = self.alu(kind, a, b);
                    if kind != 3 {
                        self.wr(xa, r);
                    }
                }
                (low, _) => {
                    let b = match (low, odd) {
                        (4, false) => {
                            let a = self.dp();
                            self.rd(a)
                        }
                        (5, false) => {
                            let a = self.f16();
                            self.rd(a)
                        }
                        (6, false) => {
                            let a = self.x as u16 | self.dpb();
                            self.rd(a)
                        }
                        (7, false) => {
                            let a = self.dp_ind_x();
                            self.rd(a)
                        }
                        (8, false) => self.f8(),
                        (4, true) => {
                            let a = self.dpx();
                            self.rd(a)
                        }
                        (5, true) => {
                            let a = self.f16().wrapping_add(self.x as u16);
                            self.rd(a)
                        }
                        (6, true) => {
                            let a = self.f16().wrapping_add(self.y as u16);
                            self.rd(a)
                        }
                        _ => {
                            let a = self.dp_ind_y();
                            self.rd(a)
                        }
                    };
                    let r = self.alu(kind, self.a, b);
                    if kind != 3 {
                        self.a = r;
                    }
                }
            }
            return;
        }

        match op {
            0x00 => {}
            // ---- MOV a registros ----
            0xE8 => {
                let v = self.f8();
                self.a = self.nz(v);
            }
            0xE6 => {
                let a = self.x as u16 | self.dpb();
                let v = self.rd(a);
                self.a = self.nz(v);
            }
            0xBF => {
                let a = self.x as u16 | self.dpb();
                let v = self.rd(a);
                self.x = self.x.wrapping_add(1);
                self.a = self.nz(v);
            }
            0xE4 => {
                let a = self.dp();
                let v = self.rd(a);
                self.a = self.nz(v);
            }
            0xF4 => {
                let a = self.dpx();
                let v = self.rd(a);
                self.a = self.nz(v);
            }
            0xE5 => {
                let a = self.f16();
                let v = self.rd(a);
                self.a = self.nz(v);
            }
            0xF5 => {
                let a = self.f16().wrapping_add(self.x as u16);
                let v = self.rd(a);
                self.a = self.nz(v);
            }
            0xF6 => {
                let a = self.f16().wrapping_add(self.y as u16);
                let v = self.rd(a);
                self.a = self.nz(v);
            }
            0xE7 => {
                let a = self.dp_ind_x();
                let v = self.rd(a);
                self.a = self.nz(v);
            }
            0xF7 => {
                let a = self.dp_ind_y();
                let v = self.rd(a);
                self.a = self.nz(v);
            }
            0xCD => {
                let v = self.f8();
                self.x = self.nz(v);
            }
            0xF8 => {
                let a = self.dp();
                let v = self.rd(a);
                self.x = self.nz(v);
            }
            0xF9 => {
                let a = self.f8().wrapping_add(self.y) as u16 | self.dpb();
                let v = self.rd(a);
                self.x = self.nz(v);
            }
            0xE9 => {
                let a = self.f16();
                let v = self.rd(a);
                self.x = self.nz(v);
            }
            0x8D => {
                let v = self.f8();
                self.y = self.nz(v);
            }
            0xEB => {
                let a = self.dp();
                let v = self.rd(a);
                self.y = self.nz(v);
            }
            0xFB => {
                let a = self.dpx();
                let v = self.rd(a);
                self.y = self.nz(v);
            }
            0xEC => {
                let a = self.f16();
                let v = self.rd(a);
                self.y = self.nz(v);
            }
            // ---- MOV a memoria ----
            0xC4 => {
                let a = self.dp();
                self.wr(a, self.a);
            }
            0xD4 => {
                let a = self.dpx();
                self.wr(a, self.a);
            }
            0xC5 => {
                let a = self.f16();
                self.wr(a, self.a);
            }
            0xD5 => {
                let a = self.f16().wrapping_add(self.x as u16);
                self.wr(a, self.a);
            }
            0xD6 => {
                let a = self.f16().wrapping_add(self.y as u16);
                self.wr(a, self.a);
            }
            0xC6 => {
                let a = self.x as u16 | self.dpb();
                self.wr(a, self.a);
            }
            0xAF => {
                let a = self.x as u16 | self.dpb();
                self.wr(a, self.a);
                self.x = self.x.wrapping_add(1);
            }
            0xC7 => {
                let a = self.dp_ind_x();
                self.wr(a, self.a);
            }
            0xD7 => {
                let a = self.dp_ind_y();
                self.wr(a, self.a);
            }
            0xD8 => {
                let a = self.dp();
                self.wr(a, self.x);
            }
            0xD9 => {
                let a = self.f8().wrapping_add(self.y) as u16 | self.dpb();
                self.wr(a, self.x);
            }
            0xC9 => {
                let a = self.f16();
                self.wr(a, self.x);
            }
            0xCB => {
                let a = self.dp();
                self.wr(a, self.y);
            }
            0xDB => {
                let a = self.dpx();
                self.wr(a, self.y);
            }
            0xCC => {
                let a = self.f16();
                self.wr(a, self.y);
            }
            0x8F => {
                let imm = self.f8();
                let a = self.dp();
                self.wr(a, imm);
            }
            0xFA => {
                let s = self.dp();
                let d = self.dp();
                let v = self.rd(s);
                self.wr(d, v);
            }
            // ---- MOV entre registros ----
            0x5D => self.x = self.nz(self.a),
            0x7D => self.a = self.nz(self.x),
            0xDD => self.a = self.nz(self.y),
            0xFD => self.y = self.nz(self.a),
            0x9D => self.x = self.nz(self.sp),
            0xBD => self.sp = self.x,
            // ---- MOVW / INCW / DECW / ADDW / SUBW / CMPW ----
            0xBA => {
                let a = self.dp();
                let lo = self.rd(a);
                let hi = self.rd((a & 0xFF00) | (a.wrapping_add(1) & 0xFF));
                self.a = lo;
                self.y = hi;
                let v = (hi as u16) << 8 | lo as u16;
                self.set(FN, v & 0x8000 != 0);
                self.set(FZ, v == 0);
            }
            0xDA => {
                let a = self.dp();
                self.wr(a, self.a);
                self.wr((a & 0xFF00) | (a.wrapping_add(1) & 0xFF), self.y);
            }
            0x3A | 0x1A => {
                let a = self.dp();
                let lo = self.rd(a);
                let hi = self.rd((a & 0xFF00) | (a.wrapping_add(1) & 0xFF));
                let v = ((hi as u16) << 8 | lo as u16).wrapping_add(if op == 0x3A { 1 } else { 0xFFFF });
                self.wr(a, v as u8);
                self.wr((a & 0xFF00) | (a.wrapping_add(1) & 0xFF), (v >> 8) as u8);
                self.set(FN, v & 0x8000 != 0);
                self.set(FZ, v == 0);
            }
            0x7A | 0x9A => {
                let a = self.dp();
                let lo = self.rd(a);
                let hi = self.rd((a & 0xFF00) | (a.wrapping_add(1) & 0xFF));
                if op == 0x7A {
                    self.psw &= !FC;
                    self.a = self.adc(self.a, lo);
                    self.y = self.adc(self.y, hi);
                } else {
                    self.psw |= FC;
                    self.a = self.sbc(self.a, lo);
                    self.y = self.sbc(self.y, hi);
                }
                let v = (self.y as u16) << 8 | self.a as u16;
                self.set(FZ, v == 0);
            }
            0x5A => {
                let a = self.dp();
                let lo = self.rd(a);
                let hi = self.rd((a & 0xFF00) | (a.wrapping_add(1) & 0xFF));
                let m = (hi as u16) << 8 | lo as u16;
                let ya = (self.y as u16) << 8 | self.a as u16;
                self.set(FC, ya >= m);
                let r = ya.wrapping_sub(m);
                self.set(FN, r & 0x8000 != 0);
                self.set(FZ, r == 0);
            }
            // ---- pila ----
            0x2D => self.push(self.a),
            0x4D => self.push(self.x),
            0x6D => self.push(self.y),
            0x0D => self.push(self.psw),
            0xAE => self.a = self.pop(),
            0xCE => self.x = self.pop(),
            0xEE => self.y = self.pop(),
            0x8E => self.psw = self.pop(),
            // ---- INC / DEC ----
            0xBC => self.a = self.nz(self.a.wrapping_add(1)),
            0x3D => self.x = self.nz(self.x.wrapping_add(1)),
            0xFC => self.y = self.nz(self.y.wrapping_add(1)),
            0x9C => self.a = self.nz(self.a.wrapping_sub(1)),
            0x1D => self.x = self.nz(self.x.wrapping_sub(1)),
            0xDC => self.y = self.nz(self.y.wrapping_sub(1)),
            0xAB | 0xBB | 0xAC | 0x8B | 0x9B | 0x8C => {
                let a = match op {
                    0xAB | 0x8B => self.dp(),
                    0xBB | 0x9B => self.dpx(),
                    _ => self.f16(),
                };
                let v = self.rd(a);
                let r = if op < 0xB0 || op == 0xBB { v.wrapping_add(1) } else { v.wrapping_sub(1) };
                let r = self.nz(r);
                self.wr(a, r);
            }
            // ---- desplazamientos ----
            0x1C | 0x3C | 0x5C | 0x7C => {
                let r = self.shift((op >> 5) & 3, self.a);
                self.a = r;
            }
            0x0B | 0x2B | 0x4B | 0x6B | 0x1B | 0x3B | 0x5B | 0x7B | 0x0C | 0x2C | 0x4C | 0x6C => {
                let a = match op & 0x0F {
                    0x0B if op & 0x10 == 0 => self.dp(),
                    0x0B => self.dpx(),
                    _ => self.f16(),
                };
                let v = self.rd(a);
                let r = self.shift((op >> 5) & 3, v);
                self.wr(a, r);
            }
            // ---- CMP X / Y ----
            0xC8 | 0x3E | 0x1E | 0xAD | 0x7E | 0x5E => {
                let b = match op {
                    0xC8 | 0xAD => self.f8(),
                    0x3E | 0x7E => {
                        let a = self.dp();
                        self.rd(a)
                    }
                    _ => {
                        let a = self.f16();
                        self.rd(a)
                    }
                };
                let r = if matches!(op, 0xC8 | 0x3E | 0x1E) { self.x } else { self.y };
                self.cmp(r, b);
            }
            // ---- multiplicar, dividir, ajuste decimal ----
            0xCF => {
                let r = self.y as u16 * self.a as u16;
                self.a = r as u8;
                self.y = (r >> 8) as u8;
                self.nz(self.y);
            }
            0x9E => {
                let ya = (self.y as u32) << 8 | self.a as u32;
                let x = self.x as u32;
                self.set(FH, (self.y & 0xF) >= (self.x & 0xF));
                self.set(FV, self.y >= self.x);
                if (self.y as u32) < (x << 1) {
                    self.a = (ya / x) as u8;
                    self.y = (ya % x) as u8;
                } else {
                    let t = ya - (x << 9);
                    self.a = (255 - t / (256 - x)) as u8;
                    self.y = (x + t % (256 - x)) as u8;
                }
                self.nz(self.a);
            }
            0xDF => {
                if self.psw & FC != 0 || self.a > 0x99 {
                    self.a = self.a.wrapping_add(0x60);
                    self.psw |= FC;
                }
                if self.psw & FH != 0 || (self.a & 0xF) > 9 {
                    self.a = self.a.wrapping_add(6);
                }
                self.nz(self.a);
            }
            0xBE => {
                if self.psw & FC == 0 || self.a > 0x99 {
                    self.a = self.a.wrapping_sub(0x60);
                    self.psw &= !FC;
                }
                if self.psw & FH == 0 || (self.a & 0xF) > 9 {
                    self.a = self.a.wrapping_sub(6);
                }
                self.nz(self.a);
            }
            0x9F => {
                self.a = self.a.rotate_left(4);
                self.nz(self.a);
            }
            // ---- banderas ----
            0x60 => self.psw &= !FC,
            0x80 => self.psw |= FC,
            0xED => self.psw ^= FC,
            0xE0 => self.psw &= !(FV | FH),
            0x20 => self.psw &= !FP,
            0x40 => self.psw |= FP,
            0xA0 => self.psw |= FI,
            0xC0 => self.psw &= !FI,
            // ---- ramas ----
            0x10 => self.branch(self.psw & FN == 0, cycles),
            0x30 => self.branch(self.psw & FN != 0, cycles),
            0x50 => self.branch(self.psw & FV == 0, cycles),
            0x70 => self.branch(self.psw & FV != 0, cycles),
            0x90 => self.branch(self.psw & FC == 0, cycles),
            0xB0 => self.branch(self.psw & FC != 0, cycles),
            0xD0 => self.branch(self.psw & FZ == 0, cycles),
            0xF0 => self.branch(self.psw & FZ != 0, cycles),
            0x2F => self.branch(true, cycles),
            0x2E | 0xDE => {
                let a = if op == 0x2E { self.dp() } else { self.dpx() };
                let v = self.rd(a);
                self.branch(self.a != v, cycles);
            }
            0x6E => {
                let a = self.dp();
                let v = self.rd(a).wrapping_sub(1);
                self.wr(a, v);
                self.branch(v != 0, cycles);
            }
            0xFE => {
                self.y = self.y.wrapping_sub(1);
                self.branch(self.y != 0, cycles);
            }
            // ---- bits sueltos ----
            _ if op & 0x0F == 0x02 => {
                let bit = op >> 5;
                let a = self.dp();
                let v = self.rd(a);
                self.wr(a, if op & 0x10 == 0 { v | 1 << bit } else { v & !(1 << bit) });
            }
            _ if op & 0x0F == 0x03 => {
                let bit = op >> 5;
                let a = self.dp();
                let v = self.rd(a);
                let want = op & 0x10 == 0;
                self.branch(((v >> bit) & 1 != 0) == want, cycles);
            }
            0x0E | 0x4E => {
                let a = self.f16();
                let v = self.rd(a);
                self.nz(self.a.wrapping_sub(v));
                self.wr(a, if op == 0x0E { v | self.a } else { v & !self.a });
            }
            0x0A | 0x2A | 0x4A | 0x6A | 0x8A => {
                let (a, bit) = self.mem_bit();
                let m = (self.rd(a) >> bit) & 1 != 0;
                let c = self.psw & FC != 0;
                let r = match op {
                    0x0A => c | m,
                    0x2A => c | !m,
                    0x4A => c & m,
                    0x6A => c & !m,
                    _ => c ^ m,
                };
                self.set(FC, r);
            }
            0xAA => {
                let (a, bit) = self.mem_bit();
                let m = (self.rd(a) >> bit) & 1 != 0;
                self.set(FC, m);
            }
            0xCA => {
                let (a, bit) = self.mem_bit();
                let v = self.rd(a);
                let c = self.psw & FC != 0;
                self.wr(a, (v & !(1 << bit)) | (c as u8) << bit);
            }
            0xEA => {
                let (a, bit) = self.mem_bit();
                let v = self.rd(a);
                self.wr(a, v ^ (1 << bit));
            }
            // ---- saltos y llamadas ----
            0x5F => self.pc = self.f16(),
            0x1F => {
                let a = self.f16().wrapping_add(self.x as u16);
                let lo = self.rd(a) as u16;
                let hi = self.rd(a.wrapping_add(1)) as u16;
                self.pc = lo | hi << 8;
            }
            0x3F => {
                let t = self.f16();
                self.push16(self.pc);
                self.pc = t;
            }
            0x4F => {
                let u = self.f8();
                self.push16(self.pc);
                self.pc = 0xFF00 | u as u16;
            }
            0x01 | 0x11 | 0x21 | 0x31 | 0x41 | 0x51 | 0x61 | 0x71 | 0x81 | 0x91 | 0xA1 | 0xB1 | 0xC1 | 0xD1 | 0xE1 | 0xF1 => {
                let n = (op >> 4) as u16;
                self.push16(self.pc);
                let v = 0xFFDE - 2 * n;
                let lo = self.rd(v) as u16;
                let hi = self.rd(v + 1) as u16;
                self.pc = lo | hi << 8;
            }
            0x0F => {
                self.push16(self.pc);
                self.push(self.psw);
                self.psw |= FB;
                self.psw &= !FI;
                let lo = self.rd(0xFFDE) as u16;
                let hi = self.rd(0xFFDF) as u16;
                self.pc = lo | hi << 8;
            }
            0x6F => self.pc = self.pop16(),
            0x7F => {
                self.psw = self.pop();
                self.pc = self.pop16();
            }
            0xEF | 0xFF => {
                self.halted = true;
                self.pc = self.pc.wrapping_sub(1);
            }
            _ => unreachable!("opcode SPC700 {op:#04X} sin manejar"),
        }
    }

    // ---------------------------------------------------------------- estado guardado
    pub fn save_state(&self, w: &mut StateWriter) {
        w.bytes(&self.ram);
        for v in [self.a, self.x, self.y, self.sp, self.psw, self.control, self.dsp_addr] {
            w.u8(v);
        }
        w.u16(self.pc);
        w.bytes(&self.in_ports);
        w.bytes(&self.out_ports);
        w.bytes(&self.dsp.reg);
        for t in &self.timers {
            w.bool(t.enabled);
            w.u8(t.target);
            w.u32(t.div);
            w.u16(t.s1);
            w.u8(t.s2);
        }
        w.bool(self.ipl_on);
        w.bool(self.halted);
        w.u64(self.credit as u64);
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        r.bytes_into(&mut self.ram);
        self.a = r.u8();
        self.x = r.u8();
        self.y = r.u8();
        self.sp = r.u8();
        self.psw = r.u8();
        self.control = r.u8();
        self.dsp_addr = r.u8();
        self.pc = r.u16();
        r.bytes_into(&mut self.in_ports);
        r.bytes_into(&mut self.out_ports);
        let mut regs = [0u8; 128];
        r.bytes_into(&mut regs);
        self.dsp.restore_registers(&regs);
        self.samples.clear();
        self.dsp_credit = 0;
        for t in self.timers.iter_mut() {
            t.enabled = r.bool();
            t.target = r.u8();
            t.div = r.u32();
            t.s1 = r.u16();
            t.s2 = r.u8() & 0x0F;
        }
        self.ipl_on = r.bool();
        self.halted = r.bool();
        self.credit = r.u64() as i64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Corre `prog` (cargado en $0200, IPL apagada) hasta que el PC llegue a `end`.
    fn run_prog(prog: &[u8]) -> Apu {
        let mut a = Apu::new();
        a.ipl_on = false;
        a.ram[0x200..0x200 + prog.len()].copy_from_slice(prog);
        a.pc = 0x200;
        let end = 0x200 + prog.len() as u16;
        for _ in 0..10_000 {
            if a.pc == end {
                return a;
            }
            a.step();
        }
        panic!("no terminó");
    }

    #[test]
    fn la_rom_de_arranque_mide_64_bytes_y_termina_en_el_vector() {
        assert_eq!(IPL.len(), 64);
        assert_eq!(&IPL[62..], &[0xC0, 0xFF]); // vector de reset = $FFC0
    }

    #[test]
    fn arranque_avisa_aa_bb() {
        // la IPL primero borra la RAM baja (~2400 ciclos) y recién avisa
        let mut a = Apu::new();
        a.run(21 * 500);
        assert_eq!((a.cpu_read(0), a.cpu_read(1)), (0, 0), "todavía no debe avisar");
        a.run(21 * 4000);
        assert_eq!((a.cpu_read(0), a.cpu_read(1)), (0xAA, 0xBB));
    }

    /// Hace de CPU principal: sube un programa por los puertos como los juegos reales y lo ejecuta.
    #[test]
    fn subida_de_programa_por_los_puertos() {
        let mut a = Apu::new();
        a.run(21 * 4000);
        assert_eq!((a.cpu_read(0), a.cpu_read(1)), (0xAA, 0xBB));

        // MOV A,#$42 ; MOV $10,A ; BRA -2 (bucle)
        let prog = [0xE8, 0x42, 0xC4, 0x10, 0x2F, 0xFE];
        // iniciar transferencia a $0200
        a.cpu_write(2, 0x00);
        a.cpu_write(3, 0x02);
        a.cpu_write(1, 0x01);
        a.cpu_write(0, 0xCC);
        a.run(21 * 300);
        assert_eq!(a.cpu_read(0), 0xCC, "la IPL debe confirmar el comando");
        for (i, &b) in prog.iter().enumerate() {
            a.cpu_write(1, b);
            a.cpu_write(0, i as u8);
            a.run(21 * 300);
            assert_eq!(a.cpu_read(0), i as u8, "byte {i} sin confirmar");
        }
        // ejecutar en $0200
        a.cpu_write(2, 0x00);
        a.cpu_write(3, 0x02);
        a.cpu_write(1, 0x00);
        a.cpu_write(0, prog.len() as u8 + 1);
        a.run(21 * 400);
        assert_eq!(&a.ram[0x200..0x206], &prog);
        assert_eq!(a.ram[0x10], 0x42, "el programa subido debe correr");
    }

    #[test]
    fn aritmetica_y_banderas() {
        // CLRC ; MOV A,#$7F ; ADC A,#$01
        let a = run_prog(&[0x60, 0xE8, 0x7F, 0x88, 0x01]);
        assert_eq!(a.a, 0x80);
        assert_eq!(a.psw & (FN | FV | FH | FC | FZ), FN | FV | FH);
        // SETC ; MOV A,#$05 ; SBC A,#$03
        let a = run_prog(&[0x80, 0xE8, 0x05, 0xA8, 0x03]);
        assert_eq!(a.a, 2);
        assert_eq!(a.psw & FC, FC);
        // CMP A,#$10 con A=$10
        let a = run_prog(&[0xE8, 0x10, 0x68, 0x10]);
        assert_eq!(a.psw & (FZ | FC), FZ | FC);
    }

    #[test]
    fn mul_div_y_16_bits() {
        let a = run_prog(&[0x8D, 0x0C, 0xE8, 0x0B, 0xCF]); // Y=12 A=11 MUL
        assert_eq!((a.y, a.a), (0, 132));
        // YA = 1000 ($03E8), X = 10 -> A=100, Y=0
        let a = run_prog(&[0x8D, 0x03, 0xE8, 0xE8, 0xCD, 0x0A, 0x9E]);
        assert_eq!((a.a, a.y), (100, 0));
        // MOVW YA,$20 con $20=$34 $21=$12 ; ADDW YA,$22 con $0001
        let mut p = Apu::new();
        p.ipl_on = false;
        p.ram[0x20..0x24].copy_from_slice(&[0x34, 0x12, 0x01, 0x00]);
        let prog = [0xBA, 0x20, 0x7A, 0x22];
        p.ram[0x200..0x204].copy_from_slice(&prog);
        p.pc = 0x200;
        p.step();
        p.step();
        assert_eq!((p.y, p.a), (0x12, 0x35));
    }

    #[test]
    fn bits_pila_y_llamadas() {
        // SET1 $10.3 ; BBS $10.3,+2 ; MOV A,#1 (se salta) ; MOV X,#9
        let a = run_prog(&[0x62, 0x10, 0x63, 0x10, 0x02, 0xE8, 0x01, 0xCD, 0x09]);
        assert_eq!(a.ram[0x10], 0x08);
        assert_eq!(a.a, 0);
        assert_eq!(a.x, 9);
        // CALL $0208 ; BRA fin ; (en $0208) MOV A,#$55 ; RET
        let mut p = Apu::new();
        p.ipl_on = false;
        let prog = [0x3F, 0x08, 0x02, 0x2F, 0x04, 0x00, 0x00, 0x00, 0xE8, 0x55, 0x6F];
        p.ram[0x200..0x200 + prog.len()].copy_from_slice(&prog);
        p.pc = 0x200;
        for _ in 0..4 {
            p.step();
        }
        assert_eq!(p.a, 0x55);
        assert_eq!(p.pc, 0x209); // BRA +4 desde $0205
    }

    #[test]
    fn temporizador_cuenta() {
        let mut a = Apu::new();
        a.ipl_on = false;
        a.wr(0xFC, 4); // T2: objetivo 4 (64 kHz: 16 ciclos por tic)
        a.wr(0xF1, 0x04);
        a.tick_timers(16 * 4 * 3);
        assert_eq!(a.rd(0xFF), 3);
        assert_eq!(a.rd(0xFF), 0, "leer limpia el contador");
    }

    #[test]
    fn los_256_opcodes_se_ejecutan() {
        for op in 0..=255u8 {
            let mut a = Apu::new();
            a.ipl_on = false;
            a.ram[0x200] = op;
            a.ram[0x201] = 0x10;
            a.ram[0x202] = 0x00;
            a.pc = 0x200;
            let c = a.step();
            assert!(c >= 2);
        }
    }

    #[test]
    fn estado_ida_y_vuelta() {
        let mut a = Apu::new();
        a.run(21 * 500);
        let mut w = StateWriter::new();
        a.save_state(&mut w);
        let d = w.into_inner();
        let mut b = Apu::new();
        let mut r = StateReader::new(&d);
        b.load_state(&mut r);
        assert!(r.finish().is_ok());
        assert_eq!((b.pc, b.out_ports), (a.pc, a.out_ports));
    }
}
