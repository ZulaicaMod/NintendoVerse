//! CPU Ricoh 5A22 (núcleo 65C816): los 256 opcodes, modo emulación (6502) y nativo,
//! registros de 8/16 bits, modo decimal, bloques MVN/MVP e interrupciones.
//! Cada acceso a memoria pasa por `Bus`, que cobra los ciclos maestros que corresponden.

use emu_core::{StateReader, StateWriter};

pub trait Bus {
    fn read(&mut self, addr: u32) -> u8;
    fn write(&mut self, addr: u32, val: u8);
    /// Ciclo interno (sin acceso a memoria).
    fn idle(&mut self);
    /// ¿Hay un NMI nuevo? (lo consume)
    fn take_nmi(&mut self) -> bool;
    fn irq_line(&mut self) -> bool;
}

pub const C: u8 = 0x01;
pub const Z: u8 = 0x02;
pub const I: u8 = 0x04;
pub const D: u8 = 0x08;
pub const X: u8 = 0x10;
pub const M: u8 = 0x20;
pub const V: u8 = 0x40;
pub const N: u8 = 0x80;

/// (dirección de 24 bits, ¿el segundo byte da la vuelta dentro del banco 0?)
type Ea = (u32, bool);

#[derive(Clone, Copy)]
enum Am {
    Dp,
    DpX,
    DpY,
    DpInd,
    DpIndX,
    DpIndY,
    DpLong,
    DpLongY,
    Sr,
    SrIndY,
    Abs,
    AbsX,
    AbsY,
    Long,
    LongX,
}

#[derive(Clone, Copy, PartialEq)]
enum Int {
    Nmi,
    Irq,
    Brk,
    Cop,
}

#[derive(Clone, Debug)]
pub struct Cpu {
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    pub d: u16,
    pub db: u8,
    pub pb: u8,
    pub pc: u16,
    pub p: u8,
    pub e: bool,
    pub waiting: bool,
    pub stopped: bool,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

fn is_alu(op: u8) -> bool {
    op != 0x89
        && matches!(op & 0x1F, 0x01 | 0x03 | 0x05 | 0x07 | 0x09 | 0x0D | 0x0F | 0x11 | 0x12 | 0x13 | 0x15 | 0x17 | 0x19 | 0x1D | 0x1F)
}

fn alu_mode(op: u8) -> Option<Am> {
    Some(match op & 0x1F {
        0x01 => Am::DpIndX,
        0x03 => Am::Sr,
        0x05 => Am::Dp,
        0x07 => Am::DpLong,
        0x09 => return None, // inmediato
        0x0D => Am::Abs,
        0x0F => Am::Long,
        0x11 => Am::DpIndY,
        0x12 => Am::DpInd,
        0x13 => Am::SrIndY,
        0x15 => Am::DpX,
        0x17 => Am::DpLongY,
        0x19 => Am::AbsY,
        0x1D => Am::AbsX,
        _ => Am::LongX, // 0x1F
    })
}

impl Cpu {
    pub fn new() -> Self {
        Self { a: 0, x: 0, y: 0, s: 0x01FF, d: 0, db: 0, pb: 0, pc: 0, p: M | X | I, e: true, waiting: false, stopped: false }
    }

    pub fn reset<B: Bus>(&mut self, bus: &mut B) {
        self.e = true;
        self.p = M | X | I;
        self.s = 0x0100 | (self.s & 0xFF);
        self.d = 0;
        self.db = 0;
        self.pb = 0;
        self.x &= 0xFF;
        self.y &= 0xFF;
        self.waiting = false;
        self.stopped = false;
        self.pc = self.rd16_lin(bus, 0xFFFC);
    }

    pub fn save_state(&self, w: &mut StateWriter) {
        for v in [self.a, self.x, self.y, self.s, self.d, self.pc] {
            w.u16(v);
        }
        for v in [self.db, self.pb, self.p] {
            w.u8(v);
        }
        w.bool(self.e);
        w.bool(self.waiting);
        w.bool(self.stopped);
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        self.a = r.u16();
        self.x = r.u16();
        self.y = r.u16();
        self.s = r.u16();
        self.d = r.u16();
        self.pc = r.u16();
        self.db = r.u8();
        self.pb = r.u8();
        self.p = r.u8();
        self.e = r.bool();
        self.waiting = r.bool();
        self.stopped = r.bool();
    }

    // ---------------------------------------------------------------- utilidades
    #[inline]
    fn m8(&self) -> bool {
        self.e || self.p & M != 0
    }
    #[inline]
    fn x8(&self) -> bool {
        self.e || self.p & X != 0
    }

    fn set_p(&mut self, mut p: u8) {
        if self.e {
            p |= M | X;
        }
        self.p = p;
        if self.p & X != 0 {
            self.x &= 0xFF;
            self.y &= 0xFF;
        }
    }

    fn nz(&mut self, v: u16, wide: bool) {
        let (zero, neg) = if wide { (v == 0, v & 0x8000 != 0) } else { (v & 0xFF == 0, v & 0x80 != 0) };
        self.p = (self.p & !(N | Z)) | if zero { Z } else { 0 } | if neg { N } else { 0 };
    }

    fn rd<B: Bus>(&self, bus: &mut B, a: u32) -> u8 {
        bus.read(a & 0xFF_FFFF)
    }
    fn rd16_lin<B: Bus>(&self, bus: &mut B, a: u32) -> u16 {
        let lo = self.rd(bus, a) as u16;
        let hi = self.rd(bus, a.wrapping_add(1)) as u16;
        lo | hi << 8
    }
    /// Lectura de 16 bits dentro del banco 0 (da la vuelta en $FFFF).
    fn rd16_b0<B: Bus>(&self, bus: &mut B, a: u32) -> u16 {
        let lo = self.rd(bus, a & 0xFFFF) as u16;
        let hi = self.rd(bus, a.wrapping_add(1) & 0xFFFF) as u16;
        lo | hi << 8
    }
    fn rd24_b0<B: Bus>(&self, bus: &mut B, a: u32) -> u32 {
        let lo = self.rd16_b0(bus, a) as u32;
        let hi = self.rd(bus, a.wrapping_add(2) & 0xFFFF) as u32;
        lo | hi << 16
    }

    fn read_val<B: Bus>(&self, bus: &mut B, ea: Ea, wide: bool) -> u16 {
        let lo = self.rd(bus, ea.0) as u16;
        if !wide {
            return lo;
        }
        let hi = if ea.1 { self.rd(bus, ea.0.wrapping_add(1) & 0xFFFF) } else { self.rd(bus, ea.0.wrapping_add(1)) };
        lo | (hi as u16) << 8
    }

    fn write_val<B: Bus>(&self, bus: &mut B, ea: Ea, v: u16, wide: bool) {
        bus.write(ea.0 & 0xFF_FFFF, v as u8);
        if wide {
            let a = if ea.1 { ea.0.wrapping_add(1) & 0xFFFF } else { ea.0.wrapping_add(1) & 0xFF_FFFF };
            bus.write(a, (v >> 8) as u8);
        }
    }

    /// Lectura-modificación-escritura de 16 bits: el hardware escribe primero el byte alto.
    fn write_rmw<B: Bus>(&self, bus: &mut B, ea: Ea, v: u16, wide: bool) {
        if wide {
            let a = if ea.1 { ea.0.wrapping_add(1) & 0xFFFF } else { ea.0.wrapping_add(1) & 0xFF_FFFF };
            bus.write(a, (v >> 8) as u8);
        }
        bus.write(ea.0 & 0xFF_FFFF, v as u8);
    }

    fn f8<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let v = bus.read((self.pb as u32) << 16 | self.pc as u32);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn f16<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.f8(bus) as u16;
        lo | (self.f8(bus) as u16) << 8
    }
    fn f24<B: Bus>(&mut self, bus: &mut B) -> u32 {
        let lo = self.f16(bus) as u32;
        lo | (self.f8(bus) as u32) << 16
    }

    fn push8<B: Bus>(&mut self, bus: &mut B, v: u8) {
        bus.write(self.s as u32, v);
        self.s = if self.e { 0x0100 | (self.s.wrapping_sub(1) & 0xFF) } else { self.s.wrapping_sub(1) };
    }
    fn pull8<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.s = if self.e { 0x0100 | (self.s.wrapping_add(1) & 0xFF) } else { self.s.wrapping_add(1) };
        bus.read(self.s as u32)
    }
    fn push16<B: Bus>(&mut self, bus: &mut B, v: u16) {
        self.push8(bus, (v >> 8) as u8);
        self.push8(bus, v as u8);
    }
    fn pull16<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.pull8(bus) as u16;
        lo | (self.pull8(bus) as u16) << 8
    }

    // ---------------------------------------------------------------- modos de direccionamiento
    fn dp_addr(&self, off: u16) -> u32 {
        if self.e && self.d & 0xFF == 0 {
            (self.d | (off & 0xFF)) as u32
        } else {
            self.d.wrapping_add(off) as u32
        }
    }

    fn dp_idx(&self, off: u8, idx: u16) -> u32 {
        if self.e && self.d & 0xFF == 0 {
            (self.d | ((off as u16 + idx) & 0xFF)) as u32
        } else {
            self.d.wrapping_add(off as u16).wrapping_add(idx) as u32
        }
    }

    fn ea<B: Bus>(&mut self, bus: &mut B, am: Am, write: bool) -> Ea {
        let dbase = (self.db as u32) << 16;
        match am {
            Am::Dp => {
                let off = self.f8(bus);
                if self.d & 0xFF != 0 {
                    bus.idle();
                }
                (self.dp_addr(off as u16), true)
            }
            Am::DpX | Am::DpY => {
                let off = self.f8(bus);
                if self.d & 0xFF != 0 {
                    bus.idle();
                }
                bus.idle();
                let idx = if matches!(am, Am::DpX) { self.x } else { self.y };
                (self.dp_idx(off, idx), true)
            }
            Am::DpInd | Am::DpIndX | Am::DpIndY | Am::DpLong | Am::DpLongY => {
                let off = self.f8(bus);
                if self.d & 0xFF != 0 {
                    bus.idle();
                }
                match am {
                    Am::DpIndX => {
                        bus.idle();
                        let p = self.dp_idx(off, self.x);
                        let ptr = self.rd16_b0(bus, p) as u32;
                        (dbase | ptr, false)
                    }
                    Am::DpInd => {
                        let ptr = self.rd16_b0(bus, self.dp_addr(off as u16)) as u32;
                        (dbase | ptr, false)
                    }
                    Am::DpIndY => {
                        let ptr = self.rd16_b0(bus, self.dp_addr(off as u16)) as u32;
                        let base = dbase | ptr;
                        let ea = base.wrapping_add(self.y as u32) & 0xFF_FFFF;
                        if write || !self.x8() || (base & 0xFF00) != (ea & 0xFF00) {
                            bus.idle();
                        }
                        (ea, false)
                    }
                    Am::DpLong => (self.rd24_b0(bus, self.dp_addr(off as u16)), false),
                    _ => {
                        let base = self.rd24_b0(bus, self.dp_addr(off as u16));
                        (base.wrapping_add(self.y as u32) & 0xFF_FFFF, false)
                    }
                }
            }
            Am::Sr => {
                let off = self.f8(bus) as u16;
                bus.idle();
                (self.s.wrapping_add(off) as u32, true)
            }
            Am::SrIndY => {
                let off = self.f8(bus) as u16;
                bus.idle();
                let ptr = self.rd16_b0(bus, self.s.wrapping_add(off) as u32) as u32;
                bus.idle();
                ((dbase | ptr).wrapping_add(self.y as u32) & 0xFF_FFFF, false)
            }
            Am::Abs => {
                let a = self.f16(bus) as u32;
                (dbase | a, false)
            }
            Am::AbsX | Am::AbsY => {
                let a = self.f16(bus) as u32;
                let idx = if matches!(am, Am::AbsX) { self.x } else { self.y } as u32;
                let base = dbase | a;
                let ea = base.wrapping_add(idx) & 0xFF_FFFF;
                if write || !self.x8() || (base & 0xFF00) != (ea & 0xFF00) {
                    bus.idle();
                }
                (ea, false)
            }
            Am::Long => (self.f24(bus), false),
            Am::LongX => (self.f24(bus).wrapping_add(self.x as u32) & 0xFF_FFFF, false),
        }
    }

    // ---------------------------------------------------------------- aritmética
    fn adc(&mut self, v: u16, wide: bool) {
        let nib = if wide { 4 } else { 2 };
        let a = self.a as i32 & if wide { 0xFFFF } else { 0xFF };
        let v = v as i32 & if wide { 0xFFFF } else { 0xFF };
        let sign: i32 = if wide { 0x8000 } else { 0x80 };
        let mut c = (self.p & C) as i32;
        let (result, overflow);
        if self.p & D == 0 {
            let r = a + v + c;
            overflow = !(a ^ v) & (a ^ r) & sign != 0;
            c = (r > if wide { 0xFFFF } else { 0xFF }) as i32;
            result = r;
        } else {
            let mut r = 0i32;
            for i in 0..nib {
                let sh = 4 * i;
                let mut t = ((a >> sh) & 0xF) + ((v >> sh) & 0xF) + c;
                if i == nib - 1 {
                    // el V se calcula antes del ajuste del último dígito
                    let partial = r | (t << sh);
                    overflow_set(&mut self.p, !(a ^ v) & (a ^ partial) & sign != 0);
                }
                if t > 9 {
                    t += 6;
                }
                c = (t > 0xF) as i32;
                r |= (t & 0xF) << sh;
            }
            result = r;
            overflow = self.p & V != 0;
        }
        let mask = if wide { 0xFFFF } else { 0xFF };
        self.p = (self.p & !(C | V)) | if c != 0 { C } else { 0 } | if overflow { V } else { 0 };
        let r = (result & mask) as u16;
        self.a = if wide { r } else { (self.a & 0xFF00) | r };
        self.nz(r, wide);
    }

    fn sbc(&mut self, v: u16, wide: bool) {
        let mask: i32 = if wide { 0xFFFF } else { 0xFF };
        let nib = if wide { 4 } else { 2 };
        let a = self.a as i32 & mask;
        let v = !(v as i32) & mask;
        let sign: i32 = if wide { 0x8000 } else { 0x80 };
        let mut c = (self.p & C) as i32;
        let (result, overflow);
        if self.p & D == 0 {
            let r = a + v + c;
            overflow = !(a ^ v) & (a ^ r) & sign != 0;
            c = (r > mask) as i32;
            result = r;
        } else {
            let mut r = 0i32;
            let mut ov = false;
            for i in 0..nib {
                let sh = 4 * i;
                let mut t = ((a >> sh) & 0xF) + ((v >> sh) & 0xF) + c;
                if i == nib - 1 {
                    let partial = r | ((t & 0xF) << sh);
                    ov = !(a ^ v) & (a ^ partial) & sign != 0;
                }
                if t <= 0xF {
                    t -= 6;
                }
                c = (t > 0xF) as i32;
                r |= (t & 0xF) << sh;
            }
            result = r;
            overflow = ov;
        }
        self.p = (self.p & !(C | V)) | if c != 0 { C } else { 0 } | if overflow { V } else { 0 };
        let r = (result & mask) as u16;
        self.a = if wide { r } else { (self.a & 0xFF00) | r };
        self.nz(r, wide);
    }

    fn cmp(&mut self, reg: u16, v: u16, wide: bool) {
        let mask: u32 = if wide { 0xFFFF } else { 0xFF };
        let (r, v) = (reg as u32 & mask, v as u32 & mask);
        let res = r.wrapping_sub(v) & mask;
        self.p = (self.p & !C) | if r >= v { C } else { 0 };
        self.nz(res as u16, wide);
    }

    fn shift(&mut self, kind: u8, v: u16, wide: bool) -> u16 {
        let (msb, mask) = if wide { (0x8000u32, 0xFFFFu32) } else { (0x80, 0xFF) };
        let v = v as u32 & mask;
        let cin = (self.p & C) as u32;
        let (r, cout) = match kind {
            0 => ((v << 1) & mask, v & msb != 0),
            1 => (((v << 1) | cin) & mask, v & msb != 0),
            2 => (v >> 1, v & 1 != 0),
            _ => ((v >> 1) | if cin != 0 { msb } else { 0 }, v & 1 != 0),
        };
        self.p = (self.p & !C) | if cout { C } else { 0 };
        self.nz(r as u16, wide);
        r as u16
    }

    fn set_a(&mut self, v: u16, wide: bool) {
        self.a = if wide { v } else { (self.a & 0xFF00) | (v & 0xFF) };
    }

    fn branch<B: Bus>(&mut self, bus: &mut B, cond: bool) {
        let off = self.f8(bus) as i8;
        if cond {
            bus.idle();
            self.pc = self.pc.wrapping_add(off as i16 as u16);
        }
    }

    // ---------------------------------------------------------------- interrupciones
    fn interrupt<B: Bus>(&mut self, bus: &mut B, kind: Int) {
        let vector: u32 = if self.e {
            match kind {
                Int::Nmi => 0xFFFA,
                Int::Irq | Int::Brk => 0xFFFE,
                Int::Cop => 0xFFF4,
            }
        } else {
            match kind {
                Int::Nmi => 0xFFEA,
                Int::Irq => 0xFFEE,
                Int::Brk => 0xFFE6,
                Int::Cop => 0xFFE4,
            }
        };
        bus.idle();
        if !self.e {
            let pb = self.pb;
            self.push8(bus, pb);
        }
        let pc = self.pc;
        self.push16(bus, pc);
        let mut p = self.p;
        if self.e && matches!(kind, Int::Nmi | Int::Irq) {
            p &= !0x10; // B = 0 en interrupciones de hardware
        }
        self.push8(bus, p);
        self.p |= I;
        self.p &= !D;
        self.pb = 0;
        self.pc = self.rd16_lin(bus, vector);
    }

    // ---------------------------------------------------------------- ejecución
    pub fn step<B: Bus>(&mut self, bus: &mut B) {
        if self.stopped {
            bus.idle();
            return;
        }
        if bus.take_nmi() {
            self.waiting = false;
            self.interrupt(bus, Int::Nmi);
            return;
        }
        let irq = bus.irq_line();
        if self.waiting {
            if irq {
                self.waiting = false;
                if self.p & I == 0 {
                    self.interrupt(bus, Int::Irq);
                    return;
                }
            } else {
                bus.idle();
                return;
            }
        } else if irq && self.p & I == 0 {
            self.interrupt(bus, Int::Irq);
            return;
        }
        let op = self.f8(bus);
        self.exec(bus, op);
    }

    fn exec<B: Bus>(&mut self, bus: &mut B, op: u8) {
        // ---- grupo ORA / AND / EOR / ADC / STA / LDA / CMP / SBC ----
        if is_alu(op) {
            let wide = !self.m8();
            let kind = op >> 5;
            if kind == 4 {
                let ea = self.ea(bus, alu_mode(op).unwrap_or(Am::Dp), true);
                self.write_val(bus, ea, self.a, wide);
                return;
            }
            let v = match alu_mode(op) {
                Some(am) => {
                    let ea = self.ea(bus, am, false);
                    self.read_val(bus, ea, wide)
                }
                None => {
                    if wide {
                        self.f16(bus)
                    } else {
                        self.f8(bus) as u16
                    }
                }
            };
            match kind {
                0 => {
                    let r = self.a | v;
                    self.set_a(r, wide);
                    self.nz(r, wide);
                }
                1 => {
                    let r = if wide { self.a & v } else { (self.a & v & 0xFF) | (self.a & 0xFF00) };
                    self.set_a(r, wide);
                    self.nz(r, wide);
                }
                2 => {
                    let r = self.a ^ v;
                    self.set_a(r, wide);
                    self.nz(r, wide);
                }
                3 => self.adc(v, wide),
                5 => {
                    self.set_a(v, wide);
                    self.nz(v, wide);
                }
                6 => self.cmp(self.a, v, wide),
                _ => self.sbc(v, wide),
            }
            return;
        }

        let xw = !self.x8();
        let mw = !self.m8();
        match op {
            // ---- rotaciones y desplazamientos de memoria, INC, DEC ----
            0x06 | 0x0E | 0x16 | 0x1E | 0x26 | 0x2E | 0x36 | 0x3E | 0x46 | 0x4E | 0x56 | 0x5E | 0x66 | 0x6E | 0x76 | 0x7E
            | 0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE => {
                let am = match op & 0x1F {
                    0x06 => Am::Dp,
                    0x0E => Am::Abs,
                    0x16 => Am::DpX,
                    _ => Am::AbsX,
                };
                let ea = self.ea(bus, am, true);
                let v = self.read_val(bus, ea, mw);
                bus.idle();
                let r = if op >= 0xE0 {
                    let r = v.wrapping_add(1);
                    self.nz(r, mw);
                    r
                } else if op >= 0xC0 {
                    let r = v.wrapping_sub(1);
                    self.nz(r, mw);
                    r
                } else {
                    self.shift((op >> 5) & 3, v, mw)
                };
                self.write_rmw(bus, ea, r, mw);
            }
            // ---- acumulador: ASL ROL LSR ROR INC DEC ----
            0x0A | 0x2A | 0x4A | 0x6A => {
                bus.idle();
                let r = self.shift((op >> 5) & 3, self.a, mw);
                self.set_a(r, mw);
            }
            0x1A => {
                bus.idle();
                let r = self.a.wrapping_add(1);
                self.set_a(r, mw);
                self.nz(r, mw);
            }
            0x3A => {
                bus.idle();
                let r = self.a.wrapping_sub(1);
                self.set_a(r, mw);
                self.nz(r, mw);
            }
            // ---- LDX / LDY / STX / STY / STZ ----
            0xA2 | 0xA6 | 0xAE | 0xB6 | 0xBE | 0xA0 | 0xA4 | 0xAC | 0xB4 | 0xBC => {
                let v = match op {
                    0xA2 | 0xA0 => {
                        if xw {
                            self.f16(bus)
                        } else {
                            self.f8(bus) as u16
                        }
                    }
                    _ => {
                        let am = match op {
                            0xA6 | 0xA4 => Am::Dp,
                            0xAE | 0xAC => Am::Abs,
                            0xB6 => Am::DpY,
                            0xB4 => Am::DpX,
                            0xBE => Am::AbsY,
                            _ => Am::AbsX,
                        };
                        let ea = self.ea(bus, am, false);
                        self.read_val(bus, ea, xw)
                    }
                };
                if matches!(op, 0xA2 | 0xA6 | 0xAE | 0xB6 | 0xBE) {
                    self.x = v;
                } else {
                    self.y = v;
                }
                self.nz(v, xw);
            }
            0x86 | 0x8E | 0x96 | 0x84 | 0x8C | 0x94 => {
                let am = match op {
                    0x86 | 0x84 => Am::Dp,
                    0x8E | 0x8C => Am::Abs,
                    0x96 => Am::DpY,
                    _ => Am::DpX,
                };
                let ea = self.ea(bus, am, true);
                let v = if matches!(op, 0x86 | 0x8E | 0x96) { self.x } else { self.y };
                self.write_val(bus, ea, v, xw);
            }
            0x64 | 0x74 | 0x9C | 0x9E => {
                let am = match op {
                    0x64 => Am::Dp,
                    0x74 => Am::DpX,
                    0x9C => Am::Abs,
                    _ => Am::AbsX,
                };
                let ea = self.ea(bus, am, true);
                self.write_val(bus, ea, 0, mw);
            }
            // ---- CPX / CPY ----
            0xE0 | 0xE4 | 0xEC | 0xC0 | 0xC4 | 0xCC => {
                let v = match op {
                    0xE0 | 0xC0 => {
                        if xw {
                            self.f16(bus)
                        } else {
                            self.f8(bus) as u16
                        }
                    }
                    _ => {
                        let am = if matches!(op, 0xE4 | 0xC4) { Am::Dp } else { Am::Abs };
                        let ea = self.ea(bus, am, false);
                        self.read_val(bus, ea, xw)
                    }
                };
                let reg = if op >= 0xE0 { self.x } else { self.y };
                self.cmp(reg, v, xw);
            }
            // ---- BIT ----
            0x24 | 0x2C | 0x34 | 0x3C | 0x89 => {
                let imm = op == 0x89;
                let v = if imm {
                    if mw {
                        self.f16(bus)
                    } else {
                        self.f8(bus) as u16
                    }
                } else {
                    let am = match op {
                        0x24 => Am::Dp,
                        0x2C => Am::Abs,
                        0x34 => Am::DpX,
                        _ => Am::AbsX,
                    };
                    let ea = self.ea(bus, am, false);
                    self.read_val(bus, ea, mw)
                };
                let zero = if mw { self.a & v == 0 } else { self.a & v & 0xFF == 0 };
                self.p = (self.p & !Z) | if zero { Z } else { 0 };
                if !imm {
                    let (n, vv) = if mw { (v & 0x8000 != 0, v & 0x4000 != 0) } else { (v & 0x80 != 0, v & 0x40 != 0) };
                    self.p = (self.p & !(N | V)) | if n { N } else { 0 } | if vv { V } else { 0 };
                }
            }
            // ---- TSB / TRB ----
            0x04 | 0x0C | 0x14 | 0x1C => {
                let am = if op & 8 == 0 { Am::Dp } else { Am::Abs };
                let ea = self.ea(bus, am, true);
                let v = self.read_val(bus, ea, mw);
                bus.idle();
                let zero = if mw { self.a & v == 0 } else { self.a & v & 0xFF == 0 };
                self.p = (self.p & !Z) | if zero { Z } else { 0 };
                let r = if op < 0x10 { v | self.a } else { v & !self.a };
                self.write_rmw(bus, ea, r, mw);
            }
            // ---- ramas ----
            0x10 => self.branch(bus, self.p & N == 0),
            0x30 => self.branch(bus, self.p & N != 0),
            0x50 => self.branch(bus, self.p & V == 0),
            0x70 => self.branch(bus, self.p & V != 0),
            0x90 => self.branch(bus, self.p & C == 0),
            0xB0 => self.branch(bus, self.p & C != 0),
            0xD0 => self.branch(bus, self.p & Z == 0),
            0xF0 => self.branch(bus, self.p & Z != 0),
            0x80 => self.branch(bus, true),
            0x82 => {
                let off = self.f16(bus);
                bus.idle();
                self.pc = self.pc.wrapping_add(off);
            }
            // ---- saltos y llamadas ----
            0x4C => self.pc = self.f16(bus),
            0x5C => {
                let a = self.f24(bus);
                self.pc = a as u16;
                self.pb = (a >> 16) as u8;
            }
            0x6C => {
                let ptr = self.f16(bus) as u32;
                self.pc = self.rd16_b0(bus, ptr);
            }
            0x7C => {
                let ptr = self.f16(bus).wrapping_add(self.x) as u32;
                bus.idle();
                self.pc = self.rd16_lin(bus, (self.pb as u32) << 16 | ptr);
            }
            0xDC => {
                let ptr = self.f16(bus) as u32;
                let t = self.rd24_b0(bus, ptr);
                self.pc = t as u16;
                self.pb = (t >> 16) as u8;
            }
            0x20 => {
                let t = self.f16(bus);
                bus.idle();
                let r = self.pc.wrapping_sub(1);
                self.push16(bus, r);
                self.pc = t;
            }
            0x22 => {
                let t = self.f24(bus);
                let pb = self.pb;
                self.push8(bus, pb);
                bus.idle();
                let r = self.pc.wrapping_sub(1);
                self.push16(bus, r);
                self.pc = t as u16;
                self.pb = (t >> 16) as u8;
            }
            0xFC => {
                let ptr = self.f16(bus);
                let r = self.pc.wrapping_sub(1);
                self.push16(bus, r);
                bus.idle();
                let a = (self.pb as u32) << 16 | ptr.wrapping_add(self.x) as u32;
                self.pc = self.rd16_lin(bus, a);
            }
            0x60 => {
                bus.idle();
                bus.idle();
                self.pc = self.pull16(bus).wrapping_add(1);
                bus.idle();
            }
            0x6B => {
                bus.idle();
                bus.idle();
                self.pc = self.pull16(bus).wrapping_add(1);
                self.pb = self.pull8(bus);
            }
            0x40 => {
                bus.idle();
                bus.idle();
                let p = self.pull8(bus);
                self.set_p(p);
                self.pc = self.pull16(bus);
                if !self.e {
                    self.pb = self.pull8(bus);
                }
            }
            0x00 | 0x02 => {
                let _signature = self.f8(bus);
                self.interrupt(bus, if op == 0 { Int::Brk } else { Int::Cop });
            }
            // ---- pila ----
            0x48 => {
                bus.idle();
                if mw {
                    self.push16(bus, self.a);
                } else {
                    self.push8(bus, self.a as u8);
                }
            }
            0xDA | 0x5A => {
                bus.idle();
                let v = if op == 0xDA { self.x } else { self.y };
                if xw {
                    self.push16(bus, v);
                } else {
                    self.push8(bus, v as u8);
                }
            }
            0x68 => {
                bus.idle();
                bus.idle();
                let v = if mw { self.pull16(bus) } else { self.pull8(bus) as u16 };
                self.set_a(v, mw);
                self.nz(v, mw);
            }
            0xFA | 0x7A => {
                bus.idle();
                bus.idle();
                let v = if xw { self.pull16(bus) } else { self.pull8(bus) as u16 };
                if op == 0xFA {
                    self.x = v;
                } else {
                    self.y = v;
                }
                self.nz(v, xw);
            }
            0x08 => {
                bus.idle();
                let p = self.p;
                self.push8(bus, p);
            }
            0x28 => {
                bus.idle();
                bus.idle();
                let p = self.pull8(bus);
                self.set_p(p);
            }
            0x0B => {
                bus.idle();
                let d = self.d;
                self.push16(bus, d);
            }
            0x2B => {
                bus.idle();
                bus.idle();
                self.d = self.pull16(bus);
                self.nz(self.d, true);
            }
            0x8B => {
                bus.idle();
                let db = self.db;
                self.push8(bus, db);
            }
            0xAB => {
                bus.idle();
                bus.idle();
                self.db = self.pull8(bus);
                self.nz(self.db as u16, false);
            }
            0x4B => {
                bus.idle();
                let pb = self.pb;
                self.push8(bus, pb);
            }
            0xF4 => {
                let v = self.f16(bus);
                self.push16(bus, v);
            }
            0xD4 => {
                let off = self.f8(bus);
                if self.d & 0xFF != 0 {
                    bus.idle();
                }
                let v = self.rd16_b0(bus, self.dp_addr(off as u16));
                self.push16(bus, v);
            }
            0x62 => {
                let off = self.f16(bus);
                bus.idle();
                let v = self.pc.wrapping_add(off);
                self.push16(bus, v);
            }
            // ---- banderas ----
            0x18 => {
                bus.idle();
                self.p &= !C;
            }
            0x38 => {
                bus.idle();
                self.p |= C;
            }
            0x58 => {
                bus.idle();
                self.p &= !I;
            }
            0x78 => {
                bus.idle();
                self.p |= I;
            }
            0xD8 => {
                bus.idle();
                self.p &= !D;
            }
            0xF8 => {
                bus.idle();
                self.p |= D;
            }
            0xB8 => {
                bus.idle();
                self.p &= !V;
            }
            0xC2 => {
                let m = self.f8(bus);
                bus.idle();
                let p = self.p & !m;
                self.set_p(p);
            }
            0xE2 => {
                let m = self.f8(bus);
                bus.idle();
                let p = self.p | m;
                self.set_p(p);
            }
            0xFB => {
                bus.idle();
                let carry = self.p & C != 0;
                let old_e = self.e;
                self.p = (self.p & !C) | old_e as u8;
                self.e = carry;
                if self.e {
                    self.p |= M | X;
                    self.x &= 0xFF;
                    self.y &= 0xFF;
                    self.s = 0x0100 | (self.s & 0xFF);
                }
            }
            // ---- transferencias ----
            0xAA | 0xA8 => {
                bus.idle();
                let v = if xw { self.a } else { self.a & 0xFF };
                if op == 0xAA {
                    self.x = v;
                } else {
                    self.y = v;
                }
                self.nz(v, xw);
            }
            0x8A | 0x98 => {
                bus.idle();
                let v = if op == 0x8A { self.x } else { self.y };
                self.set_a(v, mw);
                self.nz(if mw { v & 0xFF } else { v }, mw);
            }
            0x9B | 0xBB => {
                bus.idle();
                let v = if op == 0x9B { self.x } else { self.y };
                if op == 0x9B {
                    self.y = v;
                } else {
                    self.x = v;
                }
                self.nz(v, xw);
            }
            0xBA => {
                bus.idle();
                self.x = if xw { self.s } else { self.s & 0xFF };
                self.nz(self.x, xw);
            }
            0x9A => {
                bus.idle();
                self.s = if self.e { 0x0100 | (self.x & 0xFF) } else { self.x };
            }
            0x1B => {
                bus.idle();
                self.s = if self.e { 0x0100 | (self.a & 0xFF) } else { self.a };
            }
            0x3B => {
                bus.idle();
                self.a = self.s;
                self.nz(self.a, true);
            }
            0x5B => {
                bus.idle();
                self.d = self.a;
                self.nz(self.d, true);
            }
            0x7B => {
                bus.idle();
                self.a = self.d;
                self.nz(self.a, true);
            }
            0xEB => {
                bus.idle();
                bus.idle();
                self.a = self.a.swap_bytes();
                self.nz(self.a & 0xFF, false);
            }
            // ---- INX INY DEX DEY ----
            0xE8 | 0xC8 | 0xCA | 0x88 => {
                bus.idle();
                let mask: u16 = if xw { 0xFFFF } else { 0xFF };
                let (reg, up) = match op {
                    0xE8 => (&mut self.x, true),
                    0xC8 => (&mut self.y, true),
                    0xCA => (&mut self.x, false),
                    _ => (&mut self.y, false),
                };
                *reg = if up { reg.wrapping_add(1) } else { reg.wrapping_sub(1) } & mask;
                let v = *reg;
                self.nz(v, xw);
            }
            // ---- bloques ----
            0x44 | 0x54 => {
                let dst = self.f8(bus);
                let src = self.f8(bus);
                self.db = dst;
                let v = bus.read((src as u32) << 16 | self.x as u32);
                bus.write((dst as u32) << 16 | self.y as u32, v);
                bus.idle();
                bus.idle();
                let mask: u16 = if xw { 0xFFFF } else { 0xFF };
                if op == 0x54 {
                    self.x = self.x.wrapping_add(1) & mask;
                    self.y = self.y.wrapping_add(1) & mask;
                } else {
                    self.x = self.x.wrapping_sub(1) & mask;
                    self.y = self.y.wrapping_sub(1) & mask;
                }
                self.a = self.a.wrapping_sub(1);
                if self.a != 0xFFFF {
                    self.pc = self.pc.wrapping_sub(3); // repite hasta que C sea $FFFF
                }
            }
            // ---- varios ----
            0xEA => bus.idle(),
            0x42 => {
                let _ = self.f8(bus); // WDM
            }
            0xCB => {
                bus.idle();
                bus.idle();
                self.waiting = true;
            }
            0xDB => {
                bus.idle();
                bus.idle();
                self.stopped = true;
            }
            _ => unreachable!("opcode {op:#04X} sin manejar"),
        }
    }
}

fn overflow_set(p: &mut u8, on: bool) {
    *p = (*p & !V) | if on { V } else { 0 };
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat {
        mem: Vec<u8>,
        nmi: bool,
        idles: u32,
    }

    impl Flat {
        fn new() -> Self {
            Self { mem: vec![0; 1 << 24], nmi: false, idles: 0 }
        }
    }

    impl Bus for Flat {
        fn read(&mut self, a: u32) -> u8 {
            self.mem[a as usize]
        }
        fn write(&mut self, a: u32, v: u8) {
            self.mem[a as usize] = v;
        }
        fn idle(&mut self) {
            self.idles += 1;
        }
        fn take_nmi(&mut self) -> bool {
            std::mem::take(&mut self.nmi)
        }
        fn irq_line(&mut self) -> bool {
            false
        }
    }

    /// Carga `code` en $00:8000 (más un STP al final) y corre hasta el STP.
    fn run(code: &[u8]) -> (Cpu, Flat) {
        let mut bus = Flat::new();
        bus.mem[0x8000..0x8000 + code.len()].copy_from_slice(code);
        bus.mem[0x8000 + code.len()] = 0xDB;
        bus.mem[0xFFFC] = 0x00;
        bus.mem[0xFFFD] = 0x80;
        let mut cpu = Cpu::new();
        cpu.reset(&mut bus);
        assert_eq!(cpu.pc, 0x8000);
        for _ in 0..100_000 {
            if cpu.stopped {
                return (cpu, bus);
            }
            cpu.step(&mut bus);
        }
        panic!("el programa no terminó");
    }

    // Prefijo: pasa a modo nativo con A, X, Y de 16 bits.
    const NATIVE16: [u8; 4] = [0x18, 0xFB, 0xC2, 0x30]; // CLC XCE REP #$30
    fn native16(body: &[u8]) -> (Cpu, Flat) {
        let mut code = NATIVE16.to_vec();
        code.extend_from_slice(body);
        run(&code)
    }

    #[test]
    fn reset_deja_emulacion_con_flags() {
        let mut bus = Flat::new();
        bus.mem[0xFFFC] = 0x34;
        bus.mem[0xFFFD] = 0x12;
        let mut c = Cpu::new();
        c.reset(&mut bus);
        assert!(c.e);
        assert_eq!(c.pc, 0x1234);
        assert_eq!(c.p & (M | X | I), M | X | I);
        assert_eq!(c.s >> 8, 1);
    }

    #[test]
    fn lda_y_adc_de_8_bits() {
        let (c, _) = run(&[0xA9, 0x7F, 0x18, 0x69, 0x01]); // LDA #$7F CLC ADC #$01
        assert_eq!(c.a & 0xFF, 0x80);
        assert_eq!(c.p & (N | V | Z | C), N | V);
        let (c, _) = run(&[0xA9, 0xFF, 0x18, 0x69, 0x01]);
        assert_eq!(c.a & 0xFF, 0);
        assert_eq!(c.p & (N | V | Z | C), Z | C);
    }

    #[test]
    fn modo_nativo_de_16_bits() {
        let (c, _) = native16(&[0xA9, 0x34, 0x12, 0x18, 0x69, 0x11, 0x11]); // LDA #$1234; CLC; ADC #$1111
        assert!(!c.e);
        assert_eq!(c.a, 0x2345);
        assert_eq!(c.p & (N | Z | C | V), 0);
        let (c, _) = native16(&[0xA9, 0xFF, 0xFF, 0x18, 0x69, 0x01, 0x00]);
        assert_eq!(c.a, 0);
        assert_eq!(c.p & (Z | C), Z | C);
    }

    #[test]
    fn modo_decimal() {
        let (c, _) = run(&[0xF8, 0x18, 0xA9, 0x19, 0x69, 0x28]); // SED CLC LDA #$19 ADC #$28
        assert_eq!(c.a & 0xFF, 0x47);
        let (c, _) = run(&[0xF8, 0x38, 0xA9, 0x50, 0xE9, 0x25]); // SED SEC LDA #$50 SBC #$25
        assert_eq!(c.a & 0xFF, 0x25);
        assert_eq!(c.p & C, C);
        let (c, _) = run(&[0xF8, 0x18, 0xA9, 0x99, 0x69, 0x01]); // 99 + 01 = 00 con acarreo
        assert_eq!(c.a & 0xFF, 0x00);
        assert_eq!(c.p & C, C);
        let (c, _) = native16(&[0xF8, 0x18, 0xA9, 0x99, 0x19, 0x69, 0x01, 0x00]); // SED CLC; 1999 + 1 = 2000
        assert_eq!(c.a, 0x2000);
    }

    #[test]
    fn sbc_binario_con_desbordamiento() {
        let (c, _) = run(&[0xA9, 0x50, 0x38, 0xE9, 0xB0]); // $50 - $B0
        assert_eq!(c.a & 0xFF, 0xA0);
        assert_eq!(c.p & (V | C | N), V | N);
        let (c, _) = run(&[0xA9, 0x05, 0x38, 0xE9, 0x03]);
        assert_eq!(c.a & 0xFF, 2);
        assert_eq!(c.p & (C | Z | N | V), C);
    }

    #[test]
    fn bucle_con_bne() {
        let (c, _) = run(&[0xA2, 0x05, 0xCA, 0xD0, 0xFD]); // LDX #5; DEX; BNE -3
        assert_eq!(c.x, 0);
        assert_eq!(c.p & Z, Z);
    }

    #[test]
    fn jsr_rts_jsl_rtl() {
        // $8000: JSR $8010 ; JSL $018020 ; STP
        let mut bus = Flat::new();
        let main = [0x20, 0x10, 0x80, 0x22, 0x20, 0x80, 0x01, 0xDB];
        bus.mem[0x8000..0x8008].copy_from_slice(&main);
        bus.mem[0x8010..0x8013].copy_from_slice(&[0xA2, 0x07, 0x60]); // LDX #7; RTS
        bus.mem[0x01_8020..0x01_8023].copy_from_slice(&[0xA0, 0x09, 0x6B]); // LDY #9; RTL
        bus.mem[0xFFFC] = 0;
        bus.mem[0xFFFD] = 0x80;
        let mut c = Cpu::new();
        c.reset(&mut bus);
        // JSL necesita modo nativo para empujar el banco; en emulación igual lo empuja la instrucción
        for _ in 0..20 {
            if c.stopped {
                break;
            }
            c.step(&mut bus);
        }
        assert!(c.stopped);
        assert_eq!((c.x, c.y), (7, 9));
        assert_eq!(c.pb, 0);
        assert_eq!(c.pc, 0x8008);
    }

    #[test]
    fn pila_y_banderas() {
        let (c, bus) = run(&[0xA9, 0x42, 0x48, 0xA9, 0x00, 0x68]); // LDA #$42 PHA LDA #0 PLA
        assert_eq!(c.a & 0xFF, 0x42);
        assert_eq!(bus.mem[0x01FF], 0x42);
        let (c, _) = native16(&[0xF4, 0x34, 0x12, 0x68]); // PEA $1234; PLA
        assert_eq!(c.a, 0x1234);
        let (c, _) = run(&[0x38, 0x08, 0x18, 0x28]); // SEC PHP CLC PLP
        assert_eq!(c.p & C, C);
    }

    #[test]
    fn mvn_copia_un_bloque() {
        let mut code = NATIVE16.to_vec();
        // LDX #$9000; LDY #$A000; LDA #$0003; MVN $02,$01 (destino $02, origen $01)
        code.extend_from_slice(&[0xA2, 0x00, 0x90, 0xA0, 0x00, 0xA0, 0xA9, 0x03, 0x00, 0x54, 0x02, 0x01]);
        let mut bus = Flat::new();
        bus.mem[0x8000..0x8000 + code.len()].copy_from_slice(&code);
        bus.mem[0x8000 + code.len()] = 0xDB;
        bus.mem[0xFFFC] = 0;
        bus.mem[0xFFFD] = 0x80;
        bus.mem[0x01_9000..0x01_9004].copy_from_slice(&[1, 2, 3, 4]);
        let mut c = Cpu::new();
        c.reset(&mut bus);
        for _ in 0..200 {
            if c.stopped {
                break;
            }
            c.step(&mut bus);
        }
        assert_eq!(&bus.mem[0x02_A000..0x02_A004], &[1, 2, 3, 4]);
        assert_eq!(c.a, 0xFFFF);
        assert_eq!(c.x, 0x9004);
        assert_eq!(c.db, 2);
    }

    #[test]
    fn brk_nativo_y_rti() {
        let mut bus = Flat::new();
        // modo nativo; BRK; después del retorno: LDX #$55 STP
        let code = [0x18, 0xFB, 0x00, 0x00, 0xA2, 0x55, 0xDB];
        bus.mem[0x8000..0x8007].copy_from_slice(&code);
        bus.mem[0xFFFC] = 0;
        bus.mem[0xFFFD] = 0x80;
        bus.mem[0xFFE6] = 0x00; // vector BRK nativo -> $9000
        bus.mem[0xFFE7] = 0x90;
        bus.mem[0x9000] = 0x40; // RTI
        let mut c = Cpu::new();
        c.reset(&mut bus);
        for _ in 0..30 {
            if c.stopped {
                break;
            }
            c.step(&mut bus);
        }
        assert!(c.stopped);
        assert_eq!(c.x & 0xFF, 0x55);
        assert_eq!(c.s, 0x01FF);
    }

    #[test]
    fn nmi_salta_al_vector() {
        let mut bus = Flat::new();
        bus.mem[0xFFFC] = 0;
        bus.mem[0xFFFD] = 0x80;
        bus.mem[0xFFFA] = 0x00; // NMI de emulación -> $A000
        bus.mem[0xFFFB] = 0xA0;
        bus.mem[0xA000..0xA003].copy_from_slice(&[0xA9, 0x99, 0xDB]);
        bus.mem[0x8000] = 0xEA;
        let mut c = Cpu::new();
        c.reset(&mut bus);
        bus.nmi = true;
        for _ in 0..10 {
            if c.stopped {
                break;
            }
            c.step(&mut bus);
        }
        assert_eq!(c.a & 0xFF, 0x99);
        assert_eq!(bus.mem[0x01FF], 0x80); // PCH empujado
    }

    #[test]
    fn desplazamientos_y_xba() {
        let (c, _) = run(&[0xA9, 0x81, 0x0A]); // ASL A
        assert_eq!(c.a & 0xFF, 0x02);
        assert_eq!(c.p & C, C);
        let (c, _) = run(&[0x38, 0xA9, 0x01, 0x6A]); // SEC LDA #1 ROR A
        assert_eq!(c.a & 0xFF, 0x80);
        assert_eq!(c.p & (C | N), C | N);
        let (c, _) = native16(&[0xA9, 0x34, 0x12, 0xEB]); // XBA
        assert_eq!(c.a, 0x3412);
        let (c, bus) = native16(&[0xA9, 0x00, 0x80, 0x8D, 0x00, 0x20, 0x0E, 0x00, 0x20]); // STA $2000; ASL $2000
        assert_eq!(&bus.mem[0x2000..0x2002], &[0, 0]);
        assert_eq!(c.p & C, C);
    }

    #[test]
    fn tsb_trb_bit() {
        let (c, bus) = run(&[0xA9, 0x0F, 0x85, 0x10, 0xA9, 0xF0, 0x04, 0x10]); // TSB $10
        assert_eq!(bus.mem[0x10], 0xFF);
        assert_eq!(c.p & Z, Z);
        let (_, bus) = run(&[0xA9, 0xFF, 0x85, 0x10, 0xA9, 0x0F, 0x14, 0x10]); // TRB $10
        assert_eq!(bus.mem[0x10], 0xF0);
        let (c, _) = run(&[0xA9, 0xC0, 0x85, 0x10, 0xA9, 0x01, 0x24, 0x10]); // BIT $10
        assert_eq!(c.p & (N | V | Z), N | V | Z);
    }

    #[test]
    fn modos_indexados() {
        // LDA $20FF,X con X=1 cruza página
        let mut bus = Flat::new();
        bus.mem[0x2100] = 0x5A;
        let (c, _) = {
            let code = [0xA2, 0x01, 0xBD, 0xFF, 0x20];
            bus.mem[0x8000..0x8005].copy_from_slice(&code);
            bus.mem[0x8005] = 0xDB;
            bus.mem[0xFFFC] = 0;
            bus.mem[0xFFFD] = 0x80;
            let mut c = Cpu::new();
            c.reset(&mut bus);
            while !c.stopped {
                c.step(&mut bus);
            }
            (c, ())
        };
        assert_eq!(c.a & 0xFF, 0x5A);

        // (dp),Y y [dp],Y
        let mut bus = Flat::new();
        bus.mem[0x30] = 0x00;
        bus.mem[0x31] = 0x40; // $4000
        bus.mem[0x40] = 0x00;
        bus.mem[0x41] = 0x50;
        bus.mem[0x42] = 0x03; // $03:5000
        bus.mem[0x4003] = 0x11;
        bus.mem[0x03_5004] = 0x22;
        let code = [0xA0, 0x03, 0xB1, 0x30, 0xAA, 0xA0, 0x04, 0xB7, 0x40, 0xDB]; // LDY#3; LDA(30),Y; TAX; LDY#4; LDA[40],Y
        bus.mem[0x8000..0x800A].copy_from_slice(&code);
        bus.mem[0xFFFC] = 0;
        bus.mem[0xFFFD] = 0x80;
        let mut c = Cpu::new();
        c.reset(&mut bus);
        while !c.stopped {
            c.step(&mut bus);
        }
        assert_eq!(c.x & 0xFF, 0x11);
        assert_eq!(c.a & 0xFF, 0x22);

        // pila relativa: LDA 1,S
        let (c, _) = run(&[0xA9, 0x77, 0x48, 0xA9, 0x00, 0xA3, 0x01]);
        assert_eq!(c.a & 0xFF, 0x77);
    }

    #[test]
    fn transferencias_con_anchos_mixtos() {
        // A de 16 bits, X/Y de 8: TAX toma solo el byte bajo
        let (c, _) = run(&[0x18, 0xFB, 0xC2, 0x20, 0xA9, 0x34, 0x12, 0xAA]); // REP #$20 solo A de 16
        assert_eq!(c.x, 0x34);
        // SEP #$10 limpia la parte alta de X
        let (c, _) = native16(&[0xA2, 0x34, 0x12, 0xE2, 0x10]);
        assert_eq!(c.x, 0x34);
        // XCE de vuelta a emulación fuerza M y X
        let (c, _) = native16(&[0x38, 0xFB]);
        assert!(c.e);
        assert_eq!(c.p & (M | X), M | X);
    }

    #[test]
    fn los_256_opcodes_se_ejecutan() {
        for e in [true, false] {
            for op in 0..=255u8 {
                let mut bus = Flat::new();
                let at = 0x8000;
                bus.mem[at] = op;
                bus.mem[at + 1] = 0x10;
                bus.mem[at + 2] = 0x20;
                bus.mem[at + 3] = 0x00;
                bus.mem[0xFFFC] = 0;
                bus.mem[0xFFFD] = 0x80;
                let mut c = Cpu::new();
                c.reset(&mut bus);
                if !e {
                    c.e = false;
                    c.p = 0;
                }
                c.x = 0x0102;
                c.y = 0x0201;
                c.step(&mut bus);
            }
        }
    }
}
