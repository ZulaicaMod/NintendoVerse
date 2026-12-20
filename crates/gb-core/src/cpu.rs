//! CPU Sharp LR35902 (Z80 modificado). Se ejecuta instrucción por instrucción y
//! devuelve los ciclos de reloj (T-cycles) que gastó.

use emu_core::{StateReader, StateWriter};

use crate::bus::Bus;

const FZ: u8 = 0x80;
const FN: u8 = 0x40;
const FH: u8 = 0x20;
const FC: u8 = 0x10;

#[derive(Clone)]
pub struct Cpu {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
    pub ime: bool,
    /// EI activa las interrupciones después de la instrucción siguiente.
    ime_delay: u8,
    pub halted: bool,
    halt_bug: bool,
    /// Opcode inválido: la CPU se congela.
    pub locked: bool,
    pub cycles: u64,
}

impl Cpu {
    pub fn new(cgb: bool) -> Self {
        let mut c = Self {
            a: 0x01,
            f: 0xB0,
            b: 0x00,
            c: 0x13,
            d: 0x00,
            e: 0xD8,
            h: 0x01,
            l: 0x4D,
            sp: 0xFFFE,
            pc: 0x0100,
            ime: false,
            ime_delay: 0,
            halted: false,
            halt_bug: false,
            locked: false,
            cycles: 0,
        };
        if cgb {
            c.a = 0x11;
            c.f = 0x80;
            c.b = 0x00;
            c.c = 0x00;
            c.d = 0xFF;
            c.e = 0x56;
            c.h = 0x00;
            c.l = 0x0D;
        }
        c
    }

    fn bc(&self) -> u16 {
        (self.b as u16) << 8 | self.c as u16
    }
    fn de(&self) -> u16 {
        (self.d as u16) << 8 | self.e as u16
    }
    pub fn hl(&self) -> u16 {
        (self.h as u16) << 8 | self.l as u16
    }
    fn af(&self) -> u16 {
        (self.a as u16) << 8 | (self.f & 0xF0) as u16
    }
    fn set_bc(&mut self, v: u16) {
        self.b = (v >> 8) as u8;
        self.c = v as u8;
    }
    fn set_de(&mut self, v: u16) {
        self.d = (v >> 8) as u8;
        self.e = v as u8;
    }
    fn set_hl(&mut self, v: u16) {
        self.h = (v >> 8) as u8;
        self.l = v as u8;
    }
    fn set_af(&mut self, v: u16) {
        self.a = (v >> 8) as u8;
        self.f = v as u8 & 0xF0;
    }

    fn flag(&self, m: u8) -> bool {
        self.f & m != 0
    }
    fn set_flag(&mut self, m: u8, on: bool) {
        if on {
            self.f |= m;
        } else {
            self.f &= !m;
        }
    }

    fn fetch(&mut self, bus: &mut Bus) -> u8 {
        let v = bus.read(self.pc);
        if self.halt_bug {
            self.halt_bug = false;
        } else {
            self.pc = self.pc.wrapping_add(1);
        }
        v
    }
    fn fetch16(&mut self, bus: &mut Bus) -> u16 {
        let lo = self.fetch(bus) as u16;
        let hi = self.fetch(bus) as u16;
        hi << 8 | lo
    }
    fn push(&mut self, bus: &mut Bus, v: u16) {
        self.sp = self.sp.wrapping_sub(1);
        bus.write(self.sp, (v >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        bus.write(self.sp, v as u8);
    }
    fn pop(&mut self, bus: &mut Bus) -> u16 {
        let lo = bus.read(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        let hi = bus.read(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        hi << 8 | lo
    }

    /// Registro de 8 bits por índice: B, C, D, E, H, L, (HL), A.
    fn r8(&self, bus: &mut Bus, i: u8) -> u8 {
        match i {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => self.h,
            5 => self.l,
            6 => bus.read(self.hl()),
            _ => self.a,
        }
    }
    fn set_r8(&mut self, bus: &mut Bus, i: u8, v: u8) {
        match i {
            0 => self.b = v,
            1 => self.c = v,
            2 => self.d = v,
            3 => self.e = v,
            4 => self.h = v,
            5 => self.l = v,
            6 => bus.write(self.hl(), v),
            _ => self.a = v,
        }
    }

    fn rp(&self, p: u8) -> u16 {
        match p {
            0 => self.bc(),
            1 => self.de(),
            2 => self.hl(),
            _ => self.sp,
        }
    }
    fn set_rp(&mut self, p: u8, v: u16) {
        match p {
            0 => self.set_bc(v),
            1 => self.set_de(v),
            2 => self.set_hl(v),
            _ => self.sp = v,
        }
    }

    fn cond(&self, y: u8) -> bool {
        match y & 3 {
            0 => !self.flag(FZ),
            1 => self.flag(FZ),
            2 => !self.flag(FC),
            _ => self.flag(FC),
        }
    }

    fn alu(&mut self, op: u8, v: u8) {
        let a = self.a;
        match op {
            0 | 1 => {
                let c = if op == 1 && self.flag(FC) { 1u16 } else { 0 };
                let r = a as u16 + v as u16 + c;
                self.f = 0;
                self.set_flag(FZ, r as u8 == 0);
                self.set_flag(FH, (a & 0xF) as u16 + (v & 0xF) as u16 + c > 0xF);
                self.set_flag(FC, r > 0xFF);
                self.a = r as u8;
            }
            2 | 3 | 7 => {
                let c = if op == 3 && self.flag(FC) { 1u16 } else { 0 };
                let r = (a as u16).wrapping_sub(v as u16).wrapping_sub(c);
                self.f = FN;
                self.set_flag(FZ, r as u8 == 0);
                self.set_flag(FH, ((a & 0xF) as u16) < (v & 0xF) as u16 + c);
                self.set_flag(FC, (a as u16) < v as u16 + c);
                if op != 7 {
                    self.a = r as u8;
                }
            }
            4 => {
                self.a &= v;
                self.f = FH | if self.a == 0 { FZ } else { 0 };
            }
            5 => {
                self.a ^= v;
                self.f = if self.a == 0 { FZ } else { 0 };
            }
            _ => {
                self.a |= v;
                self.f = if self.a == 0 { FZ } else { 0 };
            }
        }
    }

    fn inc8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        self.set_flag(FZ, r == 0);
        self.set_flag(FN, false);
        self.set_flag(FH, v & 0xF == 0xF);
        r
    }
    fn dec8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        self.set_flag(FZ, r == 0);
        self.set_flag(FN, true);
        self.set_flag(FH, v & 0xF == 0);
        r
    }

    fn daa(&mut self) {
        let mut a = self.a;
        let mut carry = self.flag(FC);
        if !self.flag(FN) {
            if carry || a > 0x99 {
                a = a.wrapping_add(0x60);
                carry = true;
            }
            if self.flag(FH) || (a & 0x0F) > 0x09 {
                a = a.wrapping_add(0x06);
            }
        } else {
            if carry {
                a = a.wrapping_sub(0x60);
            }
            if self.flag(FH) {
                a = a.wrapping_sub(0x06);
            }
        }
        self.a = a;
        self.set_flag(FZ, a == 0);
        self.set_flag(FH, false);
        self.set_flag(FC, carry);
    }

    /// SP + e8 con las banderas de ADD SP / LD HL,SP+e.
    fn sp_plus(&mut self, e: u8) -> u16 {
        let sp = self.sp;
        let r = sp.wrapping_add(e as i8 as u16);
        self.f = 0;
        self.set_flag(FH, (sp & 0xF) + (e as u16 & 0xF) > 0xF);
        self.set_flag(FC, (sp & 0xFF) + e as u16 > 0xFF);
        r
    }

    fn cb(&mut self, bus: &mut Bus) -> u32 {
        let op = self.fetch(bus);
        let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let v = self.r8(bus, z);
        let mem = z == 6;
        match x {
            0 => {
                let (r, c) = match y {
                    0 => (v.rotate_left(1), v >> 7),
                    1 => (v.rotate_right(1), v & 1),
                    2 => ((v << 1) | self.flag(FC) as u8, v >> 7),
                    3 => ((v >> 1) | ((self.flag(FC) as u8) << 7), v & 1),
                    4 => (v << 1, v >> 7),
                    5 => ((v >> 1) | (v & 0x80), v & 1),
                    6 => (v.rotate_left(4), 0),
                    _ => (v >> 1, v & 1),
                };
                self.f = 0;
                self.set_flag(FZ, r == 0);
                self.set_flag(FC, c != 0);
                self.set_r8(bus, z, r);
                if mem { 16 } else { 8 }
            }
            1 => {
                self.set_flag(FZ, v & (1 << y) == 0);
                self.set_flag(FN, false);
                self.set_flag(FH, true);
                if mem { 12 } else { 8 }
            }
            2 => {
                self.set_r8(bus, z, v & !(1 << y));
                if mem { 16 } else { 8 }
            }
            _ => {
                self.set_r8(bus, z, v | (1 << y));
                if mem { 16 } else { 8 }
            }
        }
    }

    /// Atiende una interrupción pendiente; devuelve los ciclos que gastó (0 si no hubo).
    fn interrupt(&mut self, bus: &mut Bus) -> u32 {
        let pending = bus.ie & bus.iflag & 0x1F;
        if pending == 0 {
            return 0;
        }
        self.halted = false;
        if !self.ime {
            return 0;
        }
        self.ime = false;
        let bit = pending.trailing_zeros() as u16;
        bus.iflag &= !(1 << bit);
        let pc = self.pc;
        self.push(bus, pc);
        self.pc = 0x40 + bit * 8;
        20
    }

    /// Ejecuta una instrucción (o una interrupción). Devuelve ciclos de reloj.
    pub fn step(&mut self, bus: &mut Bus) -> u32 {
        if self.locked {
            self.cycles += 4;
            return 4;
        }
        if self.ime_delay > 0 {
            self.ime_delay -= 1;
            if self.ime_delay == 0 {
                self.ime = true;
            }
        }
        let irq = self.interrupt(bus);
        if irq > 0 {
            self.cycles += irq as u64;
            return irq;
        }
        if self.halted {
            self.cycles += 4;
            return 4;
        }
        let t = self.exec(bus);
        self.cycles += t as u64;
        t
    }

    fn exec(&mut self, bus: &mut Bus) -> u32 {
        let op = self.fetch(bus);
        let (x, y, z) = (op >> 6, (op >> 3) & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        match x {
            0 => match z {
                0 => match y {
                    0 => 4,
                    1 => {
                        let a = self.fetch16(bus);
                        bus.write(a, self.sp as u8);
                        bus.write(a.wrapping_add(1), (self.sp >> 8) as u8);
                        20
                    }
                    2 => {
                        // STOP: en Game Boy Color con KEY1 armado cambia de velocidad.
                        self.fetch(bus);
                        bus.speed_switch();
                        4
                    }
                    3 => {
                        let e = self.fetch(bus) as i8;
                        self.pc = self.pc.wrapping_add(e as u16);
                        12
                    }
                    _ => {
                        let e = self.fetch(bus) as i8;
                        if self.cond(y - 4) {
                            self.pc = self.pc.wrapping_add(e as u16);
                            12
                        } else {
                            8
                        }
                    }
                },
                1 => {
                    if q == 0 {
                        let v = self.fetch16(bus);
                        self.set_rp(p, v);
                        12
                    } else {
                        let (hl, v) = (self.hl(), self.rp(p));
                        let r = hl as u32 + v as u32;
                        self.set_flag(FN, false);
                        self.set_flag(FH, (hl & 0xFFF) + (v & 0xFFF) > 0xFFF);
                        self.set_flag(FC, r > 0xFFFF);
                        self.set_hl(r as u16);
                        8
                    }
                }
                2 => {
                    let addr = match p {
                        0 => self.bc(),
                        1 => self.de(),
                        _ => self.hl(),
                    };
                    if q == 0 {
                        bus.write(addr, self.a);
                    } else {
                        self.a = bus.read(addr);
                    }
                    match p {
                        2 => self.set_hl(addr.wrapping_add(1)),
                        3 => self.set_hl(self.hl().wrapping_sub(1)),
                        _ => {}
                    }
                    8
                }
                3 => {
                    let v = self.rp(p);
                    self.set_rp(p, if q == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) });
                    8
                }
                4 => {
                    let v = self.r8(bus, y);
                    let r = self.inc8(v);
                    self.set_r8(bus, y, r);
                    if y == 6 { 12 } else { 4 }
                }
                5 => {
                    let v = self.r8(bus, y);
                    let r = self.dec8(v);
                    self.set_r8(bus, y, r);
                    if y == 6 { 12 } else { 4 }
                }
                6 => {
                    let v = self.fetch(bus);
                    self.set_r8(bus, y, v);
                    if y == 6 { 12 } else { 8 }
                }
                _ => {
                    match y {
                        0 => {
                            let c = self.a >> 7;
                            self.a = self.a.rotate_left(1);
                            self.f = if c != 0 { FC } else { 0 };
                        }
                        1 => {
                            let c = self.a & 1;
                            self.a = self.a.rotate_right(1);
                            self.f = if c != 0 { FC } else { 0 };
                        }
                        2 => {
                            let c = self.a >> 7;
                            self.a = (self.a << 1) | self.flag(FC) as u8;
                            self.f = if c != 0 { FC } else { 0 };
                        }
                        3 => {
                            let c = self.a & 1;
                            self.a = (self.a >> 1) | ((self.flag(FC) as u8) << 7);
                            self.f = if c != 0 { FC } else { 0 };
                        }
                        4 => self.daa(),
                        5 => {
                            self.a = !self.a;
                            self.set_flag(FN, true);
                            self.set_flag(FH, true);
                        }
                        6 => {
                            self.set_flag(FN, false);
                            self.set_flag(FH, false);
                            self.set_flag(FC, true);
                        }
                        _ => {
                            let c = self.flag(FC);
                            self.set_flag(FN, false);
                            self.set_flag(FH, false);
                            self.set_flag(FC, !c);
                        }
                    }
                    4
                }
            },
            1 => {
                if y == 6 && z == 6 {
                    // HALT
                    if !self.ime && bus.ie & bus.iflag & 0x1F != 0 {
                        self.halt_bug = true;
                    } else {
                        self.halted = true;
                    }
                    4
                } else {
                    let v = self.r8(bus, z);
                    self.set_r8(bus, y, v);
                    if y == 6 || z == 6 { 8 } else { 4 }
                }
            }
            2 => {
                let v = self.r8(bus, z);
                self.alu(y, v);
                if z == 6 { 8 } else { 4 }
            }
            _ => match z {
                0 => match y {
                    0..=3 => {
                        if self.cond(y) {
                            self.pc = self.pop(bus);
                            20
                        } else {
                            8
                        }
                    }
                    4 => {
                        let n = self.fetch(bus);
                        bus.write(0xFF00 | n as u16, self.a);
                        12
                    }
                    5 => {
                        let e = self.fetch(bus);
                        self.sp = self.sp_plus(e);
                        16
                    }
                    6 => {
                        let n = self.fetch(bus);
                        self.a = bus.read(0xFF00 | n as u16);
                        12
                    }
                    _ => {
                        let e = self.fetch(bus);
                        let v = self.sp_plus(e);
                        self.set_hl(v);
                        12
                    }
                },
                1 => {
                    if q == 0 {
                        let v = self.pop(bus);
                        if p == 3 {
                            self.set_af(v);
                        } else {
                            self.set_rp(p, v);
                        }
                        12
                    } else {
                        match p {
                            0 => {
                                self.pc = self.pop(bus);
                                16
                            }
                            1 => {
                                self.pc = self.pop(bus);
                                self.ime = true;
                                16
                            }
                            2 => {
                                self.pc = self.hl();
                                4
                            }
                            _ => {
                                self.sp = self.hl();
                                8
                            }
                        }
                    }
                }
                2 => match y {
                    0..=3 => {
                        let a = self.fetch16(bus);
                        if self.cond(y) {
                            self.pc = a;
                            16
                        } else {
                            12
                        }
                    }
                    4 => {
                        bus.write(0xFF00 | self.c as u16, self.a);
                        8
                    }
                    5 => {
                        let a = self.fetch16(bus);
                        bus.write(a, self.a);
                        16
                    }
                    6 => {
                        self.a = bus.read(0xFF00 | self.c as u16);
                        8
                    }
                    _ => {
                        let a = self.fetch16(bus);
                        self.a = bus.read(a);
                        16
                    }
                },
                3 => match y {
                    0 => {
                        self.pc = self.fetch16(bus);
                        16
                    }
                    1 => self.cb(bus),
                    6 => {
                        self.ime = false;
                        self.ime_delay = 0;
                        4
                    }
                    7 => {
                        if !self.ime && self.ime_delay == 0 {
                            self.ime_delay = 2;
                        }
                        4
                    }
                    _ => self.lock(),
                },
                4 => match y {
                    0..=3 => {
                        let a = self.fetch16(bus);
                        if self.cond(y) {
                            let pc = self.pc;
                            self.push(bus, pc);
                            self.pc = a;
                            24
                        } else {
                            12
                        }
                    }
                    _ => self.lock(),
                },
                5 => {
                    if q == 0 {
                        let v = if p == 3 { self.af() } else { self.rp(p) };
                        self.push(bus, v);
                        16
                    } else if p == 0 {
                        let a = self.fetch16(bus);
                        let pc = self.pc;
                        self.push(bus, pc);
                        self.pc = a;
                        24
                    } else {
                        self.lock()
                    }
                }
                6 => {
                    let v = self.fetch(bus);
                    self.alu(y, v);
                    8
                }
                _ => {
                    let pc = self.pc;
                    self.push(bus, pc);
                    self.pc = y as u16 * 8;
                    16
                }
            },
        }
    }

    fn lock(&mut self) -> u32 {
        self.locked = true;
        self.pc = self.pc.wrapping_sub(1);
        4
    }

    pub fn save_state(&self, w: &mut StateWriter) {
        for b in [self.a, self.f, self.b, self.c, self.d, self.e, self.h, self.l] {
            w.u8(b);
        }
        w.u16(self.sp);
        w.u16(self.pc);
        w.bool(self.ime);
        w.u8(self.ime_delay);
        w.bool(self.halted);
        w.bool(self.halt_bug);
        w.bool(self.locked);
        w.u64(self.cycles);
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        self.a = r.u8();
        self.f = r.u8() & 0xF0;
        self.b = r.u8();
        self.c = r.u8();
        self.d = r.u8();
        self.e = r.u8();
        self.h = r.u8();
        self.l = r.u8();
        self.sp = r.u16();
        self.pc = r.u16();
        self.ime = r.bool();
        self.ime_delay = r.u8();
        self.halted = r.bool();
        self.halt_bug = r.bool();
        self.locked = r.bool();
        self.cycles = r.u64();
    }
}
