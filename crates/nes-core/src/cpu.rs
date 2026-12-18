//! CPU 6502 (Ricoh 2A03: sin modo decimal). Opcodes oficiales.
//! Los no oficiales se tratan como NOP de 2 ciclos y quedan en `last_unknown`.

use crate::bus::Bus;
use emu_core::{StateReader, StateWriter};

pub const FLAG_C: u8 = 0x01;
pub const FLAG_Z: u8 = 0x02;
pub const FLAG_I: u8 = 0x04;
pub const FLAG_D: u8 = 0x08;
pub const FLAG_B: u8 = 0x10;
pub const FLAG_U: u8 = 0x20;
pub const FLAG_V: u8 = 0x40;
pub const FLAG_N: u8 = 0x80;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode { Imp, Acc, Imm, Zp, Zpx, Zpy, Abs, Abx, Aby, Ind, Izx, Izy, Rel }

#[derive(Clone, Copy, Debug)]
enum Op {
    Adc, And, Asl, Bcc, Bcs, Beq, Bit, Bmi, Bne, Bpl, Brk, Bvc, Bvs, Clc, Cld, Cli, Clv,
    Cmp, Cpx, Cpy, Dec, Dex, Dey, Eor, Inc, Inx, Iny, Jmp, Jsr, Lda, Ldx, Ldy, Lsr, Nop,
    Ora, Pha, Php, Pla, Plp, Rol, Ror, Rti, Rts, Sbc, Sec, Sed, Sei, Sta, Stx, Sty,
    Tax, Tay, Tsx, Txa, Txs, Tya,
    // no oficiales
    Lax, Sax, Dcp, Isb, Slo, Rla, Sre, Rra,
}

/// (operación, modo, ciclos base, +1 ciclo si cruza página)
fn decode(opcode: u8) -> Option<(Op, Mode, u8, bool)> {
    use Mode::*;
    use Op::*;
    Some(match opcode {
        0x00 => (Brk, Imp, 7, false),
        // ORA
        0x01 => (Ora, Izx, 6, false), 0x05 => (Ora, Zp, 3, false), 0x09 => (Ora, Imm, 2, false),
        0x0D => (Ora, Abs, 4, false), 0x11 => (Ora, Izy, 5, true), 0x15 => (Ora, Zpx, 4, false),
        0x19 => (Ora, Aby, 4, true), 0x1D => (Ora, Abx, 4, true),
        // AND
        0x21 => (And, Izx, 6, false), 0x25 => (And, Zp, 3, false), 0x29 => (And, Imm, 2, false),
        0x2D => (And, Abs, 4, false), 0x31 => (And, Izy, 5, true), 0x35 => (And, Zpx, 4, false),
        0x39 => (And, Aby, 4, true), 0x3D => (And, Abx, 4, true),
        // EOR
        0x41 => (Eor, Izx, 6, false), 0x45 => (Eor, Zp, 3, false), 0x49 => (Eor, Imm, 2, false),
        0x4D => (Eor, Abs, 4, false), 0x51 => (Eor, Izy, 5, true), 0x55 => (Eor, Zpx, 4, false),
        0x59 => (Eor, Aby, 4, true), 0x5D => (Eor, Abx, 4, true),
        // ADC
        0x61 => (Adc, Izx, 6, false), 0x65 => (Adc, Zp, 3, false), 0x69 => (Adc, Imm, 2, false),
        0x6D => (Adc, Abs, 4, false), 0x71 => (Adc, Izy, 5, true), 0x75 => (Adc, Zpx, 4, false),
        0x79 => (Adc, Aby, 4, true), 0x7D => (Adc, Abx, 4, true),
        // STA
        0x81 => (Sta, Izx, 6, false), 0x85 => (Sta, Zp, 3, false), 0x8D => (Sta, Abs, 4, false),
        0x91 => (Sta, Izy, 6, false), 0x95 => (Sta, Zpx, 4, false), 0x99 => (Sta, Aby, 5, false),
        0x9D => (Sta, Abx, 5, false),
        // LDA
        0xA1 => (Lda, Izx, 6, false), 0xA5 => (Lda, Zp, 3, false), 0xA9 => (Lda, Imm, 2, false),
        0xAD => (Lda, Abs, 4, false), 0xB1 => (Lda, Izy, 5, true), 0xB5 => (Lda, Zpx, 4, false),
        0xB9 => (Lda, Aby, 4, true), 0xBD => (Lda, Abx, 4, true),
        // CMP
        0xC1 => (Cmp, Izx, 6, false), 0xC5 => (Cmp, Zp, 3, false), 0xC9 => (Cmp, Imm, 2, false),
        0xCD => (Cmp, Abs, 4, false), 0xD1 => (Cmp, Izy, 5, true), 0xD5 => (Cmp, Zpx, 4, false),
        0xD9 => (Cmp, Aby, 4, true), 0xDD => (Cmp, Abx, 4, true),
        // SBC
        0xE1 => (Sbc, Izx, 6, false), 0xE5 => (Sbc, Zp, 3, false), 0xE9 => (Sbc, Imm, 2, false),
        0xED => (Sbc, Abs, 4, false), 0xF1 => (Sbc, Izy, 5, true), 0xF5 => (Sbc, Zpx, 4, false),
        0xF9 => (Sbc, Aby, 4, true), 0xFD => (Sbc, Abx, 4, true),
        // Desplazamientos / rotaciones
        0x0A => (Asl, Acc, 2, false), 0x06 => (Asl, Zp, 5, false), 0x16 => (Asl, Zpx, 6, false),
        0x0E => (Asl, Abs, 6, false), 0x1E => (Asl, Abx, 7, false),
        0x2A => (Rol, Acc, 2, false), 0x26 => (Rol, Zp, 5, false), 0x36 => (Rol, Zpx, 6, false),
        0x2E => (Rol, Abs, 6, false), 0x3E => (Rol, Abx, 7, false),
        0x4A => (Lsr, Acc, 2, false), 0x46 => (Lsr, Zp, 5, false), 0x56 => (Lsr, Zpx, 6, false),
        0x4E => (Lsr, Abs, 6, false), 0x5E => (Lsr, Abx, 7, false),
        0x6A => (Ror, Acc, 2, false), 0x66 => (Ror, Zp, 5, false), 0x76 => (Ror, Zpx, 6, false),
        0x6E => (Ror, Abs, 6, false), 0x7E => (Ror, Abx, 7, false),
        // STX / LDX
        0x86 => (Stx, Zp, 3, false), 0x96 => (Stx, Zpy, 4, false), 0x8E => (Stx, Abs, 4, false),
        0xA2 => (Ldx, Imm, 2, false), 0xA6 => (Ldx, Zp, 3, false), 0xB6 => (Ldx, Zpy, 4, false),
        0xAE => (Ldx, Abs, 4, false), 0xBE => (Ldx, Aby, 4, true),
        // STY / LDY
        0x84 => (Sty, Zp, 3, false), 0x94 => (Sty, Zpx, 4, false), 0x8C => (Sty, Abs, 4, false),
        0xA0 => (Ldy, Imm, 2, false), 0xA4 => (Ldy, Zp, 3, false), 0xB4 => (Ldy, Zpx, 4, false),
        0xAC => (Ldy, Abs, 4, false), 0xBC => (Ldy, Abx, 4, true),
        // INC / DEC
        0xC6 => (Dec, Zp, 5, false), 0xD6 => (Dec, Zpx, 6, false), 0xCE => (Dec, Abs, 6, false),
        0xDE => (Dec, Abx, 7, false),
        0xE6 => (Inc, Zp, 5, false), 0xF6 => (Inc, Zpx, 6, false), 0xEE => (Inc, Abs, 6, false),
        0xFE => (Inc, Abx, 7, false),
        // CPX / CPY / BIT
        0xE0 => (Cpx, Imm, 2, false), 0xE4 => (Cpx, Zp, 3, false), 0xEC => (Cpx, Abs, 4, false),
        0xC0 => (Cpy, Imm, 2, false), 0xC4 => (Cpy, Zp, 3, false), 0xCC => (Cpy, Abs, 4, false),
        0x24 => (Bit, Zp, 3, false), 0x2C => (Bit, Abs, 4, false),
        // Saltos y subrutinas
        0x4C => (Jmp, Abs, 3, false), 0x6C => (Jmp, Ind, 5, false),
        0x20 => (Jsr, Abs, 6, false), 0x60 => (Rts, Imp, 6, false), 0x40 => (Rti, Imp, 6, false),
        // Ramificaciones
        0x10 => (Bpl, Rel, 2, false), 0x30 => (Bmi, Rel, 2, false),
        0x50 => (Bvc, Rel, 2, false), 0x70 => (Bvs, Rel, 2, false),
        0x90 => (Bcc, Rel, 2, false), 0xB0 => (Bcs, Rel, 2, false),
        0xD0 => (Bne, Rel, 2, false), 0xF0 => (Beq, Rel, 2, false),
        // Flags, transferencias, contadores
        0x18 => (Clc, Imp, 2, false), 0x38 => (Sec, Imp, 2, false), 0x58 => (Cli, Imp, 2, false),
        0x78 => (Sei, Imp, 2, false), 0xB8 => (Clv, Imp, 2, false), 0xD8 => (Cld, Imp, 2, false),
        0xF8 => (Sed, Imp, 2, false),
        0xAA => (Tax, Imp, 2, false), 0xA8 => (Tay, Imp, 2, false), 0x8A => (Txa, Imp, 2, false),
        0x98 => (Tya, Imp, 2, false), 0xBA => (Tsx, Imp, 2, false), 0x9A => (Txs, Imp, 2, false),
        0xCA => (Dex, Imp, 2, false), 0x88 => (Dey, Imp, 2, false),
        0xE8 => (Inx, Imp, 2, false), 0xC8 => (Iny, Imp, 2, false),
        0xEA => (Nop, Imp, 2, false),
        // Pila
        0x48 => (Pha, Imp, 3, false), 0x08 => (Php, Imp, 3, false),
        0x68 => (Pla, Imp, 4, false), 0x28 => (Plp, Imp, 4, false),
        // ---- opcodes no oficiales ----
        0x1A => (Nop, Imp, 2, false),
        0x3A => (Nop, Imp, 2, false),
        0x5A => (Nop, Imp, 2, false),
        0x7A => (Nop, Imp, 2, false),
        0xDA => (Nop, Imp, 2, false),
        0xFA => (Nop, Imp, 2, false),
        0x80 => (Nop, Imm, 2, false),
        0x82 => (Nop, Imm, 2, false),
        0x89 => (Nop, Imm, 2, false),
        0xC2 => (Nop, Imm, 2, false),
        0xE2 => (Nop, Imm, 2, false),
        0x04 => (Nop, Zp, 3, false),
        0x44 => (Nop, Zp, 3, false),
        0x64 => (Nop, Zp, 3, false),
        0x14 => (Nop, Zpx, 4, false),
        0x34 => (Nop, Zpx, 4, false),
        0x54 => (Nop, Zpx, 4, false),
        0x74 => (Nop, Zpx, 4, false),
        0xD4 => (Nop, Zpx, 4, false),
        0xF4 => (Nop, Zpx, 4, false),
        0x0C => (Nop, Abs, 4, false),
        0x1C => (Nop, Abx, 4, true),
        0x3C => (Nop, Abx, 4, true),
        0x5C => (Nop, Abx, 4, true),
        0x7C => (Nop, Abx, 4, true),
        0xDC => (Nop, Abx, 4, true),
        0xFC => (Nop, Abx, 4, true),
        0xEB => (Sbc, Imm, 2, false),
        0xA7 => (Lax, Zp, 3, false),
        0xB7 => (Lax, Zpy, 4, false),
        0xAF => (Lax, Abs, 4, false),
        0xBF => (Lax, Aby, 4, true),
        0xA3 => (Lax, Izx, 6, false),
        0xB3 => (Lax, Izy, 5, true),
        0x87 => (Sax, Zp, 3, false),
        0x97 => (Sax, Zpy, 4, false),
        0x8F => (Sax, Abs, 4, false),
        0x83 => (Sax, Izx, 6, false),
        0xC7 => (Dcp, Zp, 5, false),
        0xD7 => (Dcp, Zpx, 6, false),
        0xCF => (Dcp, Abs, 6, false),
        0xDF => (Dcp, Abx, 7, false),
        0xDB => (Dcp, Aby, 7, false),
        0xC3 => (Dcp, Izx, 8, false),
        0xD3 => (Dcp, Izy, 8, false),
        0xE7 => (Isb, Zp, 5, false),
        0xF7 => (Isb, Zpx, 6, false),
        0xEF => (Isb, Abs, 6, false),
        0xFF => (Isb, Abx, 7, false),
        0xFB => (Isb, Aby, 7, false),
        0xE3 => (Isb, Izx, 8, false),
        0xF3 => (Isb, Izy, 8, false),
        0x07 => (Slo, Zp, 5, false),
        0x17 => (Slo, Zpx, 6, false),
        0x0F => (Slo, Abs, 6, false),
        0x1F => (Slo, Abx, 7, false),
        0x1B => (Slo, Aby, 7, false),
        0x03 => (Slo, Izx, 8, false),
        0x13 => (Slo, Izy, 8, false),
        0x27 => (Rla, Zp, 5, false),
        0x37 => (Rla, Zpx, 6, false),
        0x2F => (Rla, Abs, 6, false),
        0x3F => (Rla, Abx, 7, false),
        0x3B => (Rla, Aby, 7, false),
        0x23 => (Rla, Izx, 8, false),
        0x33 => (Rla, Izy, 8, false),
        0x47 => (Sre, Zp, 5, false),
        0x57 => (Sre, Zpx, 6, false),
        0x4F => (Sre, Abs, 6, false),
        0x5F => (Sre, Abx, 7, false),
        0x5B => (Sre, Aby, 7, false),
        0x43 => (Sre, Izx, 8, false),
        0x53 => (Sre, Izy, 8, false),
        0x67 => (Rra, Zp, 5, false),
        0x77 => (Rra, Zpx, 6, false),
        0x6F => (Rra, Abs, 6, false),
        0x7F => (Rra, Abx, 7, false),
        0x7B => (Rra, Aby, 7, false),
        0x63 => (Rra, Izx, 8, false),
        0x73 => (Rra, Izy, 8, false),
        _ => return None,
    })
}

pub struct Cpu {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub p: u8,
    pub cycles: u64,
    pub last_unknown: Option<(u16, u8)>,
}

impl Cpu {
    pub fn new() -> Self {
        Self { a: 0, x: 0, y: 0, sp: 0xFD, pc: 0, p: 0x24, cycles: 0, last_unknown: None }
    }

    pub fn save_state(&self, w: &mut StateWriter) {
        for v in [self.a, self.x, self.y, self.sp, self.p] {
            w.u8(v);
        }
        w.u16(self.pc);
        w.u64(self.cycles);
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        self.a = r.u8();
        self.x = r.u8();
        self.y = r.u8();
        self.sp = r.u8();
        self.p = r.u8();
        self.pc = r.u16();
        self.cycles = r.u64();
        self.last_unknown = None;
    }

    pub fn reset(&mut self, bus: &mut Bus) {
        self.sp = 0xFD;
        self.p = FLAG_I | FLAG_U;
        self.pc = bus.read16(0xFFFC);
        self.cycles = 7;
    }

    // ---------- utilidades ----------
    fn flag(&self, f: u8) -> bool {
        self.p & f != 0
    }

    fn set_flag(&mut self, f: u8, on: bool) {
        if on { self.p |= f } else { self.p &= !f }
    }

    fn set_zn(&mut self, v: u8) {
        self.set_flag(FLAG_Z, v == 0);
        self.set_flag(FLAG_N, v & 0x80 != 0);
    }

    fn fetch(&mut self, bus: &mut Bus) -> u8 {
        let v = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch16(&mut self, bus: &mut Bus) -> u16 {
        let lo = self.fetch(bus) as u16;
        let hi = self.fetch(bus) as u16;
        (hi << 8) | lo
    }

    fn push(&mut self, bus: &mut Bus, v: u8) {
        bus.write(0x0100 | self.sp as u16, v);
        self.sp = self.sp.wrapping_sub(1);
    }

    fn pull(&mut self, bus: &mut Bus) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        bus.read(0x0100 | self.sp as u16)
    }

    fn push16(&mut self, bus: &mut Bus, v: u16) {
        self.push(bus, (v >> 8) as u8);
        self.push(bus, v as u8);
    }

    fn pull16(&mut self, bus: &mut Bus) -> u16 {
        let lo = self.pull(bus) as u16;
        let hi = self.pull(bus) as u16;
        (hi << 8) | lo
    }

    fn interrupt(&mut self, bus: &mut Bus, vector: u16, brk: bool) {
        let pc = self.pc;
        self.push16(bus, pc);
        let mut p = self.p | FLAG_U;
        if brk { p |= FLAG_B } else { p &= !FLAG_B }
        self.push(bus, p);
        self.set_flag(FLAG_I, true);
        self.pc = bus.read16(vector);
    }

    // ---------- direccionamiento ----------
    /// Devuelve (dirección efectiva, ¿cruzó página?).
    fn operand_addr(&mut self, bus: &mut Bus, mode: Mode) -> (u16, bool) {
        match mode {
            Mode::Imp | Mode::Acc => (0, false),
            Mode::Imm => {
                let a = self.pc;
                self.pc = self.pc.wrapping_add(1);
                (a, false)
            }
            Mode::Zp => (self.fetch(bus) as u16, false),
            Mode::Zpx => (self.fetch(bus).wrapping_add(self.x) as u16, false),
            Mode::Zpy => (self.fetch(bus).wrapping_add(self.y) as u16, false),
            Mode::Abs => (self.fetch16(bus), false),
            Mode::Abx => {
                let base = self.fetch16(bus);
                let a = base.wrapping_add(self.x as u16);
                (a, (base & 0xFF00) != (a & 0xFF00))
            }
            Mode::Aby => {
                let base = self.fetch16(bus);
                let a = base.wrapping_add(self.y as u16);
                (a, (base & 0xFF00) != (a & 0xFF00))
            }
            Mode::Ind => {
                let ptr = self.fetch16(bus);
                // Bug real del 6502: el byte alto no cruza de página.
                let lo = bus.read(ptr) as u16;
                let hi = bus.read((ptr & 0xFF00) | (ptr.wrapping_add(1) & 0x00FF)) as u16;
                ((hi << 8) | lo, false)
            }
            Mode::Izx => {
                let z = self.fetch(bus).wrapping_add(self.x);
                let lo = bus.read(z as u16) as u16;
                let hi = bus.read(z.wrapping_add(1) as u16) as u16;
                ((hi << 8) | lo, false)
            }
            Mode::Izy => {
                let z = self.fetch(bus);
                let lo = bus.read(z as u16) as u16;
                let hi = bus.read(z.wrapping_add(1) as u16) as u16;
                let base = (hi << 8) | lo;
                let a = base.wrapping_add(self.y as u16);
                (a, (base & 0xFF00) != (a & 0xFF00))
            }
            Mode::Rel => {
                let off = self.fetch(bus) as i8;
                let a = self.pc.wrapping_add(off as u16);
                (a, (self.pc & 0xFF00) != (a & 0xFF00))
            }
        }
    }

    // ---------- aritmética ----------
    fn adc(&mut self, v: u8) {
        let c = self.flag(FLAG_C) as u16;
        let sum = self.a as u16 + v as u16 + c;
        let r = sum as u8;
        self.set_flag(FLAG_C, sum > 0xFF);
        self.set_flag(FLAG_V, (!(self.a ^ v) & (self.a ^ r) & 0x80) != 0);
        self.a = r;
        self.set_zn(r);
    }

    fn compare(&mut self, reg: u8, v: u8) {
        self.set_flag(FLAG_C, reg >= v);
        self.set_zn(reg.wrapping_sub(v));
    }

    fn asl(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_C, v & 0x80 != 0);
        let r = v << 1;
        self.set_zn(r);
        r
    }

    fn lsr(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_C, v & 1 != 0);
        let r = v >> 1;
        self.set_zn(r);
        r
    }

    fn rol(&mut self, v: u8) -> u8 {
        let c = self.flag(FLAG_C) as u8;
        self.set_flag(FLAG_C, v & 0x80 != 0);
        let r = (v << 1) | c;
        self.set_zn(r);
        r
    }

    fn ror(&mut self, v: u8) -> u8 {
        let c = (self.flag(FLAG_C) as u8) << 7;
        self.set_flag(FLAG_C, v & 1 != 0);
        let r = (v >> 1) | c;
        self.set_zn(r);
        r
    }

    fn branch(&mut self, cond: bool, addr: u16, crossed: bool, cycles: &mut u32) {
        if cond {
            *cycles += 1;
            if crossed {
                *cycles += 1;
            }
            self.pc = addr;
        }
    }

    // ---------- ejecución ----------
    /// Ejecuta una instrucción (o una NMI pendiente). Devuelve los ciclos usados.
    pub fn step(&mut self, bus: &mut Bus) -> u32 {
        if bus.nmi_pending {
            bus.nmi_pending = false;
            self.interrupt(bus, 0xFFFA, false);
            self.cycles += 7;
            return 7;
        }

        // IRQ de mapper (MMC3). Se atiende solo si el flag I está libre.
        if !self.flag(FLAG_I) && bus.irq_pending() {
            self.interrupt(bus, 0xFFFE, false);
            self.cycles += 7;
            return 7;
        }

        let pc0 = self.pc;
        let opcode = self.fetch(bus);
        let (op, mode, base, penalty) = match decode(opcode) {
            Some(d) => d,
            None => {
                self.last_unknown = Some((pc0, opcode));
                (Op::Nop, Mode::Imp, 2, false)
            }
        };

        let (addr, crossed) = self.operand_addr(bus, mode);
        let mut cycles = base as u32;
        if penalty && crossed {
            cycles += 1;
        }
        bus.instr_cycles = cycles; // el bus sincroniza PPU/APU con este dato

        match op {
            Op::Lda => { let v = bus.read(addr); self.a = v; self.set_zn(v); }
            Op::Ldx => { let v = bus.read(addr); self.x = v; self.set_zn(v); }
            Op::Ldy => { let v = bus.read(addr); self.y = v; self.set_zn(v); }
            Op::Sta => bus.write(addr, self.a),
            Op::Stx => bus.write(addr, self.x),
            Op::Sty => bus.write(addr, self.y),

            Op::Tax => { self.x = self.a; self.set_zn(self.x); }
            Op::Tay => { self.y = self.a; self.set_zn(self.y); }
            Op::Txa => { self.a = self.x; self.set_zn(self.a); }
            Op::Tya => { self.a = self.y; self.set_zn(self.a); }
            Op::Tsx => { self.x = self.sp; self.set_zn(self.x); }
            Op::Txs => self.sp = self.x,

            Op::Pha => { let a = self.a; self.push(bus, a); }
            Op::Php => { let p = self.p | FLAG_B | FLAG_U; self.push(bus, p); }
            Op::Pla => { let v = self.pull(bus); self.a = v; self.set_zn(v); }
            Op::Plp => { let v = self.pull(bus); self.p = (v & !FLAG_B) | FLAG_U; }

            Op::And => { let v = bus.read(addr); self.a &= v; self.set_zn(self.a); }
            Op::Ora => { let v = bus.read(addr); self.a |= v; self.set_zn(self.a); }
            Op::Eor => { let v = bus.read(addr); self.a ^= v; self.set_zn(self.a); }
            Op::Bit => {
                let v = bus.read(addr);
                self.set_flag(FLAG_Z, self.a & v == 0);
                self.set_flag(FLAG_V, v & 0x40 != 0);
                self.set_flag(FLAG_N, v & 0x80 != 0);
            }

            Op::Adc => { let v = bus.read(addr); self.adc(v); }
            Op::Sbc => { let v = bus.read(addr); self.adc(!v); }
            Op::Cmp => { let v = bus.read(addr); self.compare(self.a, v); }
            Op::Cpx => { let v = bus.read(addr); self.compare(self.x, v); }
            Op::Cpy => { let v = bus.read(addr); self.compare(self.y, v); }

            Op::Inc => { let v = bus.read(addr).wrapping_add(1); bus.write(addr, v); self.set_zn(v); }
            Op::Dec => { let v = bus.read(addr).wrapping_sub(1); bus.write(addr, v); self.set_zn(v); }
            Op::Inx => { self.x = self.x.wrapping_add(1); self.set_zn(self.x); }
            Op::Iny => { self.y = self.y.wrapping_add(1); self.set_zn(self.y); }
            Op::Dex => { self.x = self.x.wrapping_sub(1); self.set_zn(self.x); }
            Op::Dey => { self.y = self.y.wrapping_sub(1); self.set_zn(self.y); }

            Op::Asl | Op::Lsr | Op::Rol | Op::Ror => {
                let v = if mode == Mode::Acc { self.a } else { bus.read(addr) };
                let r = match op {
                    Op::Asl => self.asl(v),
                    Op::Lsr => self.lsr(v),
                    Op::Rol => self.rol(v),
                    _ => self.ror(v),
                };
                if mode == Mode::Acc { self.a = r } else { bus.write(addr, r) }
            }

            Op::Lax => { let v = bus.read(addr); self.a = v; self.x = v; self.set_zn(v); }
            Op::Sax => bus.write(addr, self.a & self.x),
            Op::Dcp => { let v = bus.read(addr).wrapping_sub(1); bus.write(addr, v); self.compare(self.a, v); }
            Op::Isb => { let v = bus.read(addr).wrapping_add(1); bus.write(addr, v); self.adc(!v); }
            Op::Slo => { let v = bus.read(addr); let r = self.asl(v); bus.write(addr, r); self.a |= r; self.set_zn(self.a); }
            Op::Rla => { let v = bus.read(addr); let r = self.rol(v); bus.write(addr, r); self.a &= r; self.set_zn(self.a); }
            Op::Sre => { let v = bus.read(addr); let r = self.lsr(v); bus.write(addr, r); self.a ^= r; self.set_zn(self.a); }
            Op::Rra => { let v = bus.read(addr); let r = self.ror(v); bus.write(addr, r); self.adc(r); }

            Op::Jmp => self.pc = addr,
            Op::Jsr => {
                let ret = self.pc.wrapping_sub(1);
                self.push16(bus, ret);
                self.pc = addr;
            }
            Op::Rts => self.pc = self.pull16(bus).wrapping_add(1),
            Op::Rti => {
                let v = self.pull(bus);
                self.p = (v & !FLAG_B) | FLAG_U;
                self.pc = self.pull16(bus);
            }
            Op::Brk => {
                self.pc = self.pc.wrapping_add(1); // byte de relleno
                self.interrupt(bus, 0xFFFE, true);
            }

            Op::Bcc => self.branch(!self.flag(FLAG_C), addr, crossed, &mut cycles),
            Op::Bcs => self.branch(self.flag(FLAG_C), addr, crossed, &mut cycles),
            Op::Beq => self.branch(self.flag(FLAG_Z), addr, crossed, &mut cycles),
            Op::Bne => self.branch(!self.flag(FLAG_Z), addr, crossed, &mut cycles),
            Op::Bmi => self.branch(self.flag(FLAG_N), addr, crossed, &mut cycles),
            Op::Bpl => self.branch(!self.flag(FLAG_N), addr, crossed, &mut cycles),
            Op::Bvs => self.branch(self.flag(FLAG_V), addr, crossed, &mut cycles),
            Op::Bvc => self.branch(!self.flag(FLAG_V), addr, crossed, &mut cycles),

            Op::Clc => self.set_flag(FLAG_C, false),
            Op::Sec => self.set_flag(FLAG_C, true),
            Op::Cli => self.set_flag(FLAG_I, false),
            Op::Sei => self.set_flag(FLAG_I, true),
            Op::Clv => self.set_flag(FLAG_V, false),
            Op::Cld => self.set_flag(FLAG_D, false),
            Op::Sed => self.set_flag(FLAG_D, true),
            Op::Nop => {}
        }

        self.cycles += cycles as u64;
        cycles
    }
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::Cartridge;
    use crate::region::Region;

    fn setup(program: &[u8]) -> (Cpu, Bus) {
        let mut rom = vec![0u8; 16 + 16 * 1024 + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1;
        rom[5] = 1;
        rom[16..16 + program.len()].copy_from_slice(program);
        rom[16 + 0x3FFC] = 0x00; // vector RESET -> $8000
        rom[16 + 0x3FFD] = 0x80;
        let mut bus = Bus::new(Cartridge::from_ines(&rom).unwrap(), Region::Ntsc);
        let mut cpu = Cpu::new();
        cpu.reset(&mut bus);
        (cpu, bus)
    }

    #[test]
    fn suma_y_guarda() {
        // LDA #$05 ; ADC #$03 ; STA $00
        let (mut cpu, mut bus) = setup(&[0xA9, 0x05, 0x69, 0x03, 0x85, 0x00]);
        for _ in 0..3 { cpu.step(&mut bus); }
        assert_eq!(bus.ram[0], 8);
    }

    #[test]
    fn overflow_en_adc() {
        // LDA #$50 ; ADC #$50  => $A0, V=1, N=1, C=0
        let (mut cpu, mut bus) = setup(&[0xA9, 0x50, 0x69, 0x50]);
        for _ in 0..2 { cpu.step(&mut bus); }
        assert_eq!(cpu.a, 0xA0);
        assert!(cpu.flag(FLAG_V) && cpu.flag(FLAG_N) && !cpu.flag(FLAG_C));
    }

    #[test]
    fn bucle_con_bne() {
        // LDX #$03 ; DEX ; BNE -3
        let (mut cpu, mut bus) = setup(&[0xA2, 0x03, 0xCA, 0xD0, 0xFD]);
        for _ in 0..7 { cpu.step(&mut bus); }
        assert_eq!(cpu.x, 0);
        assert_eq!(cpu.pc, 0x8005);
    }

    #[test]
    fn jsr_y_rts() {
        // $8000 JSR $8006 ; $8003 LDX #$07 ; $8005 NOP ; $8006 LDA #$42 ; $8008 RTS
        let (mut cpu, mut bus) =
            setup(&[0x20, 0x06, 0x80, 0xA2, 0x07, 0xEA, 0xA9, 0x42, 0x60]);
        for _ in 0..4 { cpu.step(&mut bus); }
        assert_eq!(cpu.a, 0x42);
        assert_eq!(cpu.x, 0x07);
        assert_eq!(cpu.pc, 0x8005);
    }

    #[test]
    fn lee_el_control() {
        let (_cpu, mut bus) = setup(&[]);
        bus.controllers[0].state = 0b0000_1001; // A + Start
        bus.write(0x4016, 1);
        bus.write(0x4016, 0);
        let bits: Vec<u8> = (0..8).map(|_| bus.read(0x4016) & 1).collect();
        assert_eq!(bits, vec![1, 0, 0, 1, 0, 0, 0, 0]);
    }
}
