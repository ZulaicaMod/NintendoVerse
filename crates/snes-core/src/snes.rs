//! La consola completa: CPU 65816, bus (WRAM, registros, DMA/HDMA, temporizadores, joypads),
//! PPU, APU y cartucho.

use emu_core::{Button, Console, StateReader, StateWriter, Variant};

use crate::{
    apu::Apu,
    cartridge::{Cartridge, Region, RomInfo},
    cpu::{Bus, Cpu},
    ppu::{self, Ppu},
};

/// Ciclos maestros por línea y momento (dentro de la línea) en que empieza el borde horizontal.
const LINE_CYCLES: u32 = 1364;
const HBLANK_AT: u32 = 1100;
const MASTER_HZ: f64 = 21_477_272.0;
const MASTER_HZ_PAL: f64 = 21_281_370.0;

static VARIANTS: [Variant; 2] = [Variant { id: "ntsc", name: "NTSC · 60 Hz" }, Variant { id: "pal", name: "PAL · 50 Hz" }];

/// Registros B (offset respecto de $2100) que escribe cada modo de DMA.
const DMA_PATTERN: [&[u8]; 8] = [&[0], &[0, 1], &[0, 0], &[0, 0, 1, 1], &[0, 1, 2, 3], &[0, 1, 0, 1], &[0, 0], &[0, 0, 1, 1]];

#[derive(Clone, Copy, Default)]
struct Dma {
    ctrl: u8,
    b: u8,
    a_addr: u16,
    a_bank: u8,
    size: u16,
    ind_bank: u8,
    tbl: u16,
    line: u8,
    unused: u8,
    do_xfer: bool,
    done: bool,
}

pub struct SnesBus {
    pub cart: Cartridge,
    pub wram: Vec<u8>,
    pub ppu: Ppu,
    pub apu: Apu,
    region: Region,
    // registros de la CPU
    nmitimen: u8,
    wrio: u8,
    wrmpya: u8,
    wrdiv: u16,
    htime: u16,
    vtime: u16,
    memsel: u8,
    rddiv: u16,
    rdmpy: u16,
    hdmaen: u8,
    dma: [Dma; 8],
    // mandos
    pub joy: [u16; 2],
    pub joy_auto: [u16; 4],
    joy_shift: [u16; 2],
    joy_strobe: bool,
    joy_busy: u8,
    // tiempo
    pub vcount: u16,
    line_cycles: u32,
    total_lines: u16,
    hblank_done: bool,
    vblank: bool,
    nmi_flag: bool,
    nmi_edge: bool,
    irq_flag: bool,
    irq_fired: bool,
    pub frame_done: bool,
    wram_addr: u32,
    open_bus: u8,
}

impl SnesBus {
    fn new(cart: Cartridge, region: Region) -> Self {
        let mut ppu = Ppu::new();
        ppu.pal = region == Region::Pal;
        Self {
            cart,
            wram: vec![0; 0x20000],
            ppu,
            apu: Apu::new(),
            region,
            nmitimen: 0,
            wrio: 0xFF,
            wrmpya: 0xFF,
            wrdiv: 0xFFFF,
            htime: 0x1FF,
            vtime: 0x1FF,
            memsel: 0,
            rddiv: 0,
            rdmpy: 0,
            hdmaen: 0,
            dma: [Dma { ctrl: 0xFF, b: 0xFF, a_addr: 0xFFFF, a_bank: 0xFF, size: 0xFFFF, ind_bank: 0xFF, tbl: 0xFFFF, line: 0xFF, unused: 0xFF, do_xfer: false, done: true }; 8],
            joy: [0; 2],
            joy_auto: [0; 4],
            joy_shift: [0; 2],
            joy_strobe: false,
            joy_busy: 0,
            vcount: 0,
            line_cycles: 0,
            total_lines: if region == Region::Pal { 312 } else { 262 },
            hblank_done: false,
            vblank: false,
            nmi_flag: false,
            nmi_edge: false,
            irq_flag: false,
            irq_fired: false,
            frame_done: false,
            wram_addr: 0,
            open_bus: 0,
        }
    }

    // ---------------------------------------------------------------- tiempo
    fn vblank_start(&self) -> u16 {
        if self.ppu.overscan() { 240 } else { 225 }
    }

    /// Pasa tiempo sin revisar eventos (DMA, HDMA).
    fn spend(&mut self, n: u32) {
        self.apu.run(n);
        self.line_cycles += n;
    }

    fn add_cycles(&mut self, n: u32) {
        self.spend(n);
        self.check_events();
    }

    fn check_events(&mut self) {
        loop {
            if !self.hblank_done && self.line_cycles >= HBLANK_AT {
                self.hblank_done = true;
                self.on_hblank();
                continue;
            }
            if self.line_cycles >= LINE_CYCLES {
                self.line_cycles -= LINE_CYCLES;
                self.hblank_done = false;
                self.on_new_line();
                continue;
            }
            break;
        }
        self.check_irq();
    }

    fn on_new_line(&mut self) {
        self.vcount += 1;
        if self.vcount >= self.total_lines {
            self.vcount = 0;
            self.vblank = false;
            self.nmi_flag = false;
            self.ppu.start_frame();
            if self.hdmaen != 0 {
                self.hdma_init();
            }
        }
        self.irq_fired = false;
        if self.vcount == self.vblank_start() {
            self.vblank = true;
            self.nmi_flag = true;
            if self.nmitimen & 0x80 != 0 {
                self.nmi_edge = true;
            }
            if self.nmitimen & 1 != 0 {
                self.joy_auto = [self.joy[0], self.joy[1], 0, 0];
                self.joy_busy = 3;
            }
            self.frame_done = true;
        } else if self.joy_busy > 0 {
            self.joy_busy -= 1;
        }
    }

    fn on_hblank(&mut self) {
        let v = self.vcount as usize;
        let visible = if self.ppu.overscan() { 239 } else { 224 };
        if (1..=visible).contains(&v) {
            self.ppu.render_line(v - 1);
        }
        if self.hdmaen != 0 && v < visible {
            self.hdma_run();
        }
    }

    fn irq_cond(&self) -> bool {
        let h = self.htime as u32 * 4 + 14;
        match (self.nmitimen >> 4) & 3 {
            0 => false,
            1 => self.line_cycles >= h,
            2 => self.vcount == self.vtime && self.line_cycles >= 10,
            _ => self.vcount == self.vtime && self.line_cycles >= h,
        }
    }

    fn check_irq(&mut self) {
        if !self.irq_fired && self.irq_cond() {
            self.irq_fired = true;
            self.irq_flag = true;
        }
    }

    /// Al cambiar el temporizador no se dispara por algo que ya había pasado en esta línea.
    fn rearm_irq(&mut self) {
        self.irq_fired = self.irq_cond();
    }

    fn speed(&self, a: u32) -> u32 {
        let (bank, off) = ((a >> 16) as u8, a as u16);
        let fast_rom = self.memsel & 1 != 0;
        match bank {
            0x00..=0x3F | 0x80..=0xBF => match off {
                0x0000..=0x1FFF => 8,
                0x2000..=0x3FFF => 6,
                0x4000..=0x41FF => 12,
                0x4200..=0x5FFF => 6,
                0x6000..=0x7FFF => 8,
                _ => {
                    if bank >= 0x80 && fast_rom {
                        6
                    } else {
                        8
                    }
                }
            },
            0x40..=0x7F => 8,
            _ => {
                if fast_rom {
                    6
                } else {
                    8
                }
            }
        }
    }

    // ---------------------------------------------------------------- bus B ($21xx)
    fn b_read(&mut self, reg: u8) -> u8 {
        match reg {
            0x34..=0x3F => self.ppu.read(reg, self.open_bus),
            0x40..=0x7F => self.apu.cpu_read((reg & 3) as usize),
            0x80 => {
                let v = self.wram[self.wram_addr as usize & 0x1FFFF];
                self.wram_addr = (self.wram_addr + 1) & 0x1FFFF;
                v
            }
            _ => self.open_bus,
        }
    }

    fn b_write(&mut self, reg: u8, v: u8) {
        match reg {
            0x00..=0x33 => self.ppu.write(reg, v),
            0x40..=0x7F => self.apu.cpu_write((reg & 3) as usize, v),
            0x80 => {
                self.wram[self.wram_addr as usize & 0x1FFFF] = v;
                self.wram_addr = (self.wram_addr + 1) & 0x1FFFF;
            }
            0x81 => self.wram_addr = (self.wram_addr & 0x1FF00) | v as u32,
            0x82 => self.wram_addr = (self.wram_addr & 0x100FF) | (v as u32) << 8,
            0x83 => self.wram_addr = (self.wram_addr & 0x0FFFF) | ((v as u32 & 1) << 16),
            _ => {}
        }
    }

    // ---------------------------------------------------------------- mapa de memoria
    fn read_inner(&mut self, a: u32) -> u8 {
        let (bank, off) = ((a >> 16) as u8, a as u16);
        match bank {
            0x7E => self.wram[off as usize],
            0x7F => self.wram[0x10000 + off as usize],
            0x00..=0x3F | 0x80..=0xBF => match off {
                0x0000..=0x1FFF => self.wram[off as usize],
                0x2100..=0x213F => self.b_read(off as u8),
                0x2140..=0x217F => self.apu.cpu_read((off & 3) as usize),
                0x2180 => self.b_read(0x80),
                0x4016 | 0x4017 => self.joy_read((off & 1) as usize),
                0x4210 => {
                    let v = (self.nmi_flag as u8) << 7 | (self.open_bus & 0x70) | 0x02;
                    self.nmi_flag = false;
                    v
                }
                0x4211 => {
                    let v = (self.irq_flag as u8) << 7 | (self.open_bus & 0x7F);
                    self.irq_flag = false;
                    v
                }
                0x4212 => {
                    let hblank = self.line_cycles >= HBLANK_AT || self.line_cycles < 88;
                    (self.vblank as u8) << 7 | (hblank as u8) << 6 | (self.joy_busy > 0) as u8
                }
                0x4213 => self.wrio,
                0x4214 => self.rddiv as u8,
                0x4215 => (self.rddiv >> 8) as u8,
                0x4216 => self.rdmpy as u8,
                0x4217 => (self.rdmpy >> 8) as u8,
                0x4218..=0x421F => {
                    let j = self.joy_auto[((off - 0x4218) / 2) as usize];
                    if off & 1 == 0 { j as u8 } else { (j >> 8) as u8 }
                }
                0x4300..=0x437F => self.dma_read(off),
                0x6000..=0xFFFF => self.cart.read(bank, off).unwrap_or(self.open_bus),
                _ => self.open_bus,
            },
            _ => self.cart.read(bank, a as u16).unwrap_or(self.open_bus),
        }
    }

    fn write_inner(&mut self, a: u32, v: u8) {
        let (bank, off) = ((a >> 16) as u8, a as u16);
        match bank {
            0x7E => self.wram[off as usize] = v,
            0x7F => self.wram[0x10000 + off as usize] = v,
            0x00..=0x3F | 0x80..=0xBF => match off {
                0x0000..=0x1FFF => self.wram[off as usize] = v,
                0x2100..=0x213F => self.b_write(off as u8, v),
                0x2140..=0x217F => self.apu.cpu_write((off & 3) as usize, v),
                0x2180..=0x2183 => self.b_write(0x80 + (off & 3) as u8, v),
                0x4016 => {
                    self.joy_strobe = v & 1 != 0;
                    if self.joy_strobe {
                        self.joy_shift = self.joy;
                    }
                }
                0x4200 => {
                    let old = self.nmitimen;
                    self.nmitimen = v;
                    if old & 0x80 == 0 && v & 0x80 != 0 && self.nmi_flag {
                        self.nmi_edge = true;
                    }
                    if v & 0x30 == 0 {
                        self.irq_flag = false;
                    }
                    self.rearm_irq();
                }
                0x4201 => {
                    if self.wrio & 0x80 != 0 && v & 0x80 == 0 {
                        self.ppu.latch_hv((self.line_cycles / 4) as u16, self.vcount);
                    }
                    self.wrio = v;
                }
                0x4202 => self.wrmpya = v,
                0x4203 => self.rdmpy = self.wrmpya as u16 * v as u16,
                0x4204 => self.wrdiv = (self.wrdiv & 0xFF00) | v as u16,
                0x4205 => self.wrdiv = (self.wrdiv & 0x00FF) | (v as u16) << 8,
                0x4206 => {
                    if v == 0 {
                        self.rddiv = 0xFFFF;
                        self.rdmpy = self.wrdiv;
                    } else {
                        self.rddiv = self.wrdiv / v as u16;
                        self.rdmpy = self.wrdiv % v as u16;
                    }
                }
                0x4207 => {
                    self.htime = (self.htime & 0x100) | v as u16;
                    self.rearm_irq();
                }
                0x4208 => {
                    self.htime = (self.htime & 0x0FF) | (v as u16 & 1) << 8;
                    self.rearm_irq();
                }
                0x4209 => {
                    self.vtime = (self.vtime & 0x100) | v as u16;
                    self.rearm_irq();
                }
                0x420A => {
                    self.vtime = (self.vtime & 0x0FF) | (v as u16 & 1) << 8;
                    self.rearm_irq();
                }
                0x420B => self.run_dma(v),
                0x420C => self.hdmaen = v,
                0x420D => self.memsel = v,
                0x4300..=0x437F => self.dma_write(off, v),
                0x6000..=0xFFFF => self.cart.write(bank, off, v),
                _ => {}
            },
            _ => self.cart.write(bank, a as u16, v),
        }
    }

    fn joy_read(&mut self, port: usize) -> u8 {
        if self.joy_strobe {
            self.joy_shift = self.joy;
        }
        let bit = (self.joy_shift[port] >> 15) as u8 & 1;
        self.joy_shift[port] = (self.joy_shift[port] << 1) | 1;
        if port == 0 { bit | (self.open_bus & 0xFC) } else { bit | 0x1C }
    }

    // ---------------------------------------------------------------- DMA
    fn dma_read(&self, off: u16) -> u8 {
        let d = &self.dma[((off >> 4) & 7) as usize];
        match off & 0xF {
            0 => d.ctrl,
            1 => d.b,
            2 => d.a_addr as u8,
            3 => (d.a_addr >> 8) as u8,
            4 => d.a_bank,
            5 => d.size as u8,
            6 => (d.size >> 8) as u8,
            7 => d.ind_bank,
            8 => d.tbl as u8,
            9 => (d.tbl >> 8) as u8,
            0xA => d.line,
            _ => d.unused,
        }
    }

    fn dma_write(&mut self, off: u16, v: u8) {
        let d = &mut self.dma[((off >> 4) & 7) as usize];
        match off & 0xF {
            0 => d.ctrl = v,
            1 => d.b = v,
            2 => d.a_addr = (d.a_addr & 0xFF00) | v as u16,
            3 => d.a_addr = (d.a_addr & 0x00FF) | (v as u16) << 8,
            4 => d.a_bank = v,
            5 => d.size = (d.size & 0xFF00) | v as u16,
            6 => d.size = (d.size & 0x00FF) | (v as u16) << 8,
            7 => d.ind_bank = v,
            8 => d.tbl = (d.tbl & 0xFF00) | v as u16,
            9 => d.tbl = (d.tbl & 0x00FF) | (v as u16) << 8,
            0xA => d.line = v,
            _ => d.unused = v,
        }
    }

    fn abus_read(&mut self, a: u32) -> u8 {
        let (bank, off) = ((a >> 16) as u8 & 0x7F, a as u16);
        if bank < 0x40 && (0x2100..=0x21FF).contains(&off) {
            return self.open_bus;
        }
        self.read_inner(a)
    }

    fn abus_write(&mut self, a: u32, v: u8) {
        let (bank, off) = ((a >> 16) as u8 & 0x7F, a as u16);
        if bank < 0x40 && (0x2100..=0x21FF).contains(&off) {
            return;
        }
        self.write_inner(a, v);
    }

    /// DMA de propósito general ($420B): la CPU se detiene mientras dura.
    fn run_dma(&mut self, mask: u8) {
        for ch in 0..8 {
            if mask & (1 << ch) == 0 {
                continue;
            }
            let d = self.dma[ch];
            let pattern = DMA_PATTERN[(d.ctrl & 7) as usize];
            let to_a = d.ctrl & 0x80 != 0;
            let step: i32 = match (d.ctrl >> 3) & 3 {
                0 => 1,
                2 => -1,
                _ => 0,
            };
            let mut len = if d.size == 0 { 0x10000 } else { d.size as u32 };
            let mut a_addr = d.a_addr;
            let mut i = 0usize;
            self.add_cycles(8);
            while len > 0 {
                let breg = d.b.wrapping_add(pattern[i % pattern.len()]);
                let a = (d.a_bank as u32) << 16 | a_addr as u32;
                if to_a {
                    let v = self.b_read(breg);
                    self.abus_write(a, v);
                } else {
                    let v = self.abus_read(a);
                    self.b_write(breg, v);
                }
                a_addr = a_addr.wrapping_add(step as u16);
                i += 1;
                len -= 1;
                self.add_cycles(8);
            }
            self.dma[ch].a_addr = a_addr;
            self.dma[ch].size = 0;
        }
    }

    // ---------------------------------------------------------------- HDMA
    fn hdma_init(&mut self) {
        for ch in 0..8 {
            if self.hdmaen & (1 << ch) == 0 {
                self.dma[ch].done = true;
                continue;
            }
            let mut d = self.dma[ch];
            d.tbl = d.a_addr;
            d.done = false;
            let first = self.abus_read((d.a_bank as u32) << 16 | d.tbl as u32);
            d.tbl = d.tbl.wrapping_add(1);
            d.line = first;
            if first == 0 {
                d.done = true;
            } else {
                if d.ctrl & 0x40 != 0 {
                    let lo = self.abus_read((d.a_bank as u32) << 16 | d.tbl as u32) as u16;
                    let hi = self.abus_read((d.a_bank as u32) << 16 | d.tbl.wrapping_add(1) as u32) as u16;
                    d.tbl = d.tbl.wrapping_add(2);
                    d.size = lo | hi << 8;
                }
                d.do_xfer = true;
            }
            self.dma[ch] = d;
            self.spend(8);
        }
    }

    fn hdma_run(&mut self) {
        for ch in 0..8 {
            if self.hdmaen & (1 << ch) == 0 || self.dma[ch].done {
                continue;
            }
            let mut d = self.dma[ch];
            if d.do_xfer {
                let mode = (d.ctrl & 7) as usize;
                let pattern = DMA_PATTERN[mode];
                let len = [1usize, 2, 2, 4, 4, 4, 2, 4][mode];
                for i in 0..len {
                    let src = if d.ctrl & 0x40 != 0 {
                        let a = (d.ind_bank as u32) << 16 | d.size as u32;
                        d.size = d.size.wrapping_add(1);
                        a
                    } else {
                        let a = (d.a_bank as u32) << 16 | d.tbl as u32;
                        d.tbl = d.tbl.wrapping_add(1);
                        a
                    };
                    let v = self.abus_read(src);
                    self.b_write(d.b.wrapping_add(pattern[i % pattern.len()]), v);
                    self.spend(8);
                }
            }
            let repeat = d.line & 0x80 != 0;
            let count = (d.line & 0x7F).wrapping_sub(1) & 0x7F;
            d.line = (d.line & 0x80) | count;
            d.do_xfer = repeat;
            if count == 0 {
                let next = self.abus_read((d.a_bank as u32) << 16 | d.tbl as u32);
                d.tbl = d.tbl.wrapping_add(1);
                d.line = next;
                if next == 0 {
                    d.done = true;
                } else {
                    if d.ctrl & 0x40 != 0 {
                        let lo = self.abus_read((d.a_bank as u32) << 16 | d.tbl as u32) as u16;
                        let hi = self.abus_read((d.a_bank as u32) << 16 | d.tbl.wrapping_add(1) as u32) as u16;
                        d.tbl = d.tbl.wrapping_add(2);
                        d.size = lo | hi << 8;
                    }
                    d.do_xfer = true;
                }
            }
            self.dma[ch] = d;
            self.spend(8);
        }
    }

    // ---------------------------------------------------------------- estado
    fn save_state(&self, w: &mut StateWriter) {
        w.bytes(&self.wram);
        self.cart.save_state(w);
        self.ppu.save_state(w);
        self.apu.save_state(w);
        for v in [self.nmitimen, self.wrio, self.wrmpya, self.memsel, self.hdmaen, self.joy_busy] {
            w.u8(v);
        }
        for v in [self.wrdiv, self.htime, self.vtime, self.rddiv, self.rdmpy, self.vcount, self.total_lines] {
            w.u16(v);
        }
        for d in &self.dma {
            for v in [d.ctrl, d.b, d.a_bank, d.ind_bank, d.line, d.unused] {
                w.u8(v);
            }
            for v in [d.a_addr, d.size, d.tbl] {
                w.u16(v);
            }
            w.bool(d.do_xfer);
            w.bool(d.done);
        }
        for v in self.joy.iter().chain(self.joy_auto.iter()).chain(self.joy_shift.iter()) {
            w.u16(*v);
        }
        w.u32(self.line_cycles);
        w.u32(self.wram_addr);
        for v in [self.joy_strobe, self.hblank_done, self.vblank, self.nmi_flag, self.nmi_edge, self.irq_flag, self.irq_fired] {
            w.bool(v);
        }
        w.u8(self.open_bus);
    }

    fn load_state(&mut self, r: &mut StateReader) -> Result<(), String> {
        r.bytes_into(&mut self.wram);
        self.cart.load_state(r)?;
        self.ppu.load_state(r);
        self.apu.load_state(r);
        self.nmitimen = r.u8();
        self.wrio = r.u8();
        self.wrmpya = r.u8();
        self.memsel = r.u8();
        self.hdmaen = r.u8();
        self.joy_busy = r.u8();
        self.wrdiv = r.u16();
        self.htime = r.u16();
        self.vtime = r.u16();
        self.rddiv = r.u16();
        self.rdmpy = r.u16();
        self.vcount = r.u16();
        self.total_lines = r.u16().clamp(262, 312);
        for d in self.dma.iter_mut() {
            d.ctrl = r.u8();
            d.b = r.u8();
            d.a_bank = r.u8();
            d.ind_bank = r.u8();
            d.line = r.u8();
            d.unused = r.u8();
            d.a_addr = r.u16();
            d.size = r.u16();
            d.tbl = r.u16();
            d.do_xfer = r.bool();
            d.done = r.bool();
        }
        for v in self.joy.iter_mut().chain(self.joy_auto.iter_mut()).chain(self.joy_shift.iter_mut()) {
            *v = r.u16();
        }
        self.line_cycles = r.u32();
        self.wram_addr = r.u32() & 0x1FFFF;
        self.joy_strobe = r.bool();
        self.hblank_done = r.bool();
        self.vblank = r.bool();
        self.nmi_flag = r.bool();
        self.nmi_edge = r.bool();
        self.irq_flag = r.bool();
        self.irq_fired = r.bool();
        self.open_bus = r.u8();
        self.frame_done = false;
        Ok(())
    }
}

impl Bus for SnesBus {
    fn read(&mut self, a: u32) -> u8 {
        let v = self.read_inner(a);
        self.open_bus = v;
        let n = self.speed(a);
        self.add_cycles(n);
        v
    }

    fn write(&mut self, a: u32, v: u8) {
        self.open_bus = v;
        self.write_inner(a, v);
        let n = self.speed(a);
        self.add_cycles(n);
    }

    fn idle(&mut self) {
        self.add_cycles(6);
    }

    fn take_nmi(&mut self) -> bool {
        std::mem::take(&mut self.nmi_edge)
    }

    fn irq_line(&mut self) -> bool {
        self.irq_flag
    }
}

pub struct Snes {
    pub cpu: Cpu,
    pub bus: SnesBus,
}

impl Snes {
    pub fn new(rom: &[u8]) -> Result<Self, String> {
        let cart = Cartridge::new(rom)?;
        let region = cart.info.region;
        let mut s = Self { cpu: Cpu::new(), bus: SnesBus::new(cart, region) };
        s.cpu.reset(&mut s.bus);
        Ok(s)
    }

    pub fn info(&self) -> &RomInfo {
        &self.bus.cart.info
    }

    pub fn region(&self) -> Region {
        self.bus.region
    }

    fn power_on(&mut self, region: Region) {
        let sram = std::mem::take(&mut self.bus.cart.sram);
        let cart = Cartridge { rom: std::mem::take(&mut self.bus.cart.rom), sram, info: self.bus.cart.info.clone() };
        let joy = self.bus.joy;
        self.bus = SnesBus::new(cart, region);
        self.bus.joy = joy;
        self.cpu = Cpu::new();
        self.cpu.reset(&mut self.bus);
    }
}

impl Console for Snes {
    fn name(&self) -> &'static str {
        "SNES"
    }

    fn resolution(&self) -> (usize, usize) {
        (ppu::WIDTH, ppu::HEIGHT)
    }

    fn fps(&self) -> f64 {
        match self.bus.region {
            Region::Ntsc => MASTER_HZ / (LINE_CYCLES as f64 * 262.0),
            Region::Pal => MASTER_HZ_PAL / (LINE_CYCLES as f64 * 312.0),
        }
    }

    fn reset(&mut self) {
        let region = self.bus.region;
        self.power_on(region);
    }

    fn run_frame(&mut self) {
        self.bus.frame_done = false;
        while !self.bus.frame_done {
            self.cpu.step(&mut self.bus);
        }
    }

    fn framebuffer(&self) -> &[u32] {
        &self.bus.ppu.framebuffer
    }

    fn audio_rate(&self) -> u32 {
        32_000
    }

    fn audio_channels(&self) -> usize {
        2
    }

    fn drain_audio(&mut self, out: &mut Vec<f32>) {
        out.extend(self.bus.apu.samples.drain(..).map(|s| s as f32 / 32768.0));
    }

    fn set_button(&mut self, player: usize, button: Button, pressed: bool) {
        let bit: u16 = match button {
            Button::B => 0x8000,
            Button::Y => 0x4000,
            Button::Select => 0x2000,
            Button::Start => 0x1000,
            Button::Up => 0x0800,
            Button::Down => 0x0400,
            Button::Left => 0x0200,
            Button::Right => 0x0100,
            Button::A => 0x0080,
            Button::X => 0x0040,
            Button::L => 0x0020,
            Button::R => 0x0010,
            Button::Z => return,
        };
        if let Some(j) = self.bus.joy.get_mut(player) {
            if pressed {
                *j |= bit;
            } else {
                *j &= !bit;
            }
        }
    }

    fn variants(&self) -> &'static [Variant] {
        &VARIANTS
    }

    fn variant(&self) -> &'static str {
        self.bus.region.id()
    }

    fn set_variant(&mut self, id: &str) -> bool {
        match Region::from_id(id) {
            Some(r) => {
                self.power_on(r);
                true
            }
            None => false,
        }
    }

    fn supports_state(&self) -> bool {
        true
    }

    fn save_state(&self) -> Option<Vec<u8>> {
        let mut w = StateWriter::new();
        w.bytes(b"SNS2");
        w.u8(if self.bus.region == Region::Pal { 1 } else { 0 });
        self.cpu.save_state(&mut w);
        self.bus.save_state(&mut w);
        Some(w.into_inner())
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let mut r = StateReader::new(data);
        match r.bytes_vec(8).as_slice() {
            b"SNS2" => {}
            b"SNS1" => return Err("Este estado se guardó antes de agregar el sonido del SNES; guarda uno nuevo".into()),
            _ => return Err("Este estado guardado no es de SNES".into()),
        }
        let region = if r.u8() == 1 { Region::Pal } else { Region::Ntsc };
        // Se carga sobre una copia: si el archivo está dañado, la consola queda como estaba.
        let backup = self.save_state();
        self.bus.region = region;
        self.bus.ppu.pal = region == Region::Pal;
        self.cpu.load_state(&mut r);
        let res = self.bus.load_state(&mut r).and_then(|_| r.finish());
        if res.is_err() {
            if let Some(b) = backup {
                let mut r = StateReader::new(&b);
                let _ = r.bytes_vec(8);
                let reg = if r.u8() == 1 { Region::Pal } else { Region::Ntsc };
                self.bus.region = reg;
                self.cpu.load_state(&mut r);
                let _ = self.bus.load_state(&mut r);
            }
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::{test_rom, Mapping};

    /// Mini ensamblador: cada `st` hace LDA #v ; STA reg (modo emulación, A de 8 bits).
    #[derive(Default)]
    struct Asm(Vec<u8>);

    impl Asm {
        fn st(&mut self, reg: u16, v: u8) -> &mut Self {
            self.0.extend([0xA9, v, 0x8D, reg as u8, (reg >> 8) as u8]);
            self
        }
        fn raw(&mut self, b: &[u8]) -> &mut Self {
            self.0.extend_from_slice(b);
            self
        }
        fn spin(&mut self) -> &mut Self {
            self.0.extend([0x80, 0xFE]);
            self
        }
    }

    /// ROM LoROM de 512 KB: código en $8000, datos sueltos en (offset, bytes), vectores NMI/IRQ opcionales.
    fn rom(code: &Asm, data: &[(usize, &[u8])], nmi: Option<u16>, irq: Option<u16>) -> Vec<u8> {
        let mut r = test_rom(Mapping::LoRom, 0x80000, "TEST SNES");
        r[..code.0.len()].copy_from_slice(&code.0);
        for (off, d) in data {
            r[*off..*off + d.len()].copy_from_slice(d);
        }
        if let Some(v) = nmi {
            r[0x7FFA..0x7FFC].copy_from_slice(&v.to_le_bytes());
        }
        if let Some(v) = irq {
            r[0x7FFE..0x8000].copy_from_slice(&v.to_le_bytes());
        }
        r
    }

    fn frames(s: &mut Snes, n: usize) {
        for _ in 0..n {
            s.run_frame();
        }
    }

    fn px(s: &Snes, x: usize, y: usize) -> u32 {
        s.framebuffer()[(y + 7) * ppu::WIDTH + x]
    }

    /// Programa que sube por DMA un tile, un mapa y un color, y muestra BG1.
    fn rom_con_fondo() -> Vec<u8> {
        let mut a = Asm::default();
        a.st(0x2100, 0x80).st(0x2115, 0x80).st(0x2116, 0).st(0x2117, 0);
        a.st(0x4300, 0x01).st(0x4301, 0x18).st(0x4302, 0x00).st(0x4303, 0x90).st(0x4304, 0).st(0x4305, 32).st(0x4306, 0).st(0x420B, 1);
        a.st(0x2116, 0).st(0x2117, 0x04);
        a.st(0x4302, 0x20).st(0x4303, 0x90).st(0x4305, 2).st(0x4306, 0).st(0x420B, 1);
        a.st(0x2121, 1).st(0x4300, 0x00).st(0x4301, 0x22).st(0x4302, 0x30).st(0x4303, 0x90).st(0x4305, 2).st(0x4306, 0).st(0x420B, 1);
        a.st(0x2105, 0).st(0x2107, 0x04).st(0x210B, 0).st(0x212C, 1).st(0x210E, 0xFF).st(0x210E, 0xFF);
        a.st(0x2100, 0x0F).spin();
        let mut tiles = vec![0u8; 32];
        tiles[16] = 0x80;
        rom(&a, &[(0x1000, &tiles), (0x1020, &[1, 0]), (0x1030, &[0xE0, 0x03])], None, None)
    }

    #[test]
    fn dma_a_vram_y_cgram_dibujan_un_fondo() {
        let mut s = Snes::new(&rom_con_fondo()).unwrap();
        frames(&mut s, 2);
        assert_eq!(px(&s, 0, 0), 0x00FF00, "pixel verde del tile");
        assert_eq!(px(&s, 1, 0), 0);
        assert_eq!(px(&s, 0, 1), 0);
        assert_eq!(s.bus.vcount, 225, "el cuadro termina al empezar el borde vertical");
    }

    #[test]
    fn nmi_una_vez_por_cuadro() {
        let mut a = Asm::default();
        a.st(0x4200, 0x80).spin();
        // handler en $8100: INC $0010 ; RTI
        let mut r = rom(&a, &[(0x100, &[0xE6, 0x10, 0x40])], Some(0x8100), None);
        r[0] = r[0]; // el código ya está
        let mut s = Snes::new(&r).unwrap();
        frames(&mut s, 6);
        let n = s.bus.wram[0x10];
        assert!((5..=6).contains(&n), "NMI contados: {n}");
    }

    #[test]
    fn irq_vertical_en_la_linea_pedida() {
        let mut a = Asm::default();
        a.st(0x4209, 100).st(0x420A, 0).st(0x4200, 0x20).raw(&[0x58]).spin(); // CLI
        // handler $8200: LDA $4211 ; INC $11 ; RTI
        let r = rom(&a, &[(0x200, &[0xAD, 0x11, 0x42, 0xE6, 0x11, 0x40])], None, Some(0x8200));
        let mut s = Snes::new(&r).unwrap();
        frames(&mut s, 6);
        let n = s.bus.wram[0x11];
        assert!((5..=6).contains(&n), "IRQ contadas: {n}");
    }

    fn hdma_wram(table: &[u8]) -> Snes {
        let mut a = Asm::default();
        a.st(0x2181, 0x00).st(0x2182, 0x01).st(0x2183, 0);
        a.st(0x4310, 0x00).st(0x4311, 0x80).st(0x4312, 0x00).st(0x4313, 0x91).st(0x4314, 0);
        a.st(0x420C, 0x02).spin();
        Snes::new(&rom(&a, &[(0x1100, table)], None, None)).unwrap()
    }

    #[test]
    fn hdma_modo_directo_sin_repeticion() {
        // 3 líneas (un solo dato), luego 1 línea (otro dato), fin
        let mut s = hdma_wram(&[0x03, 0xAA, 0x01, 0xBB, 0x00]);
        frames(&mut s, 3);
        assert_eq!(&s.bus.wram[0x100..0x102], &[0xAA, 0xBB]);
    }

    #[test]
    fn hdma_con_repeticion_manda_un_dato_por_linea() {
        let mut s = hdma_wram(&[0x83, 0x11, 0x22, 0x33, 0x00]);
        frames(&mut s, 3);
        assert_eq!(&s.bus.wram[0x100..0x103], &[0x11, 0x22, 0x33]);
    }

    #[test]
    fn multiplicacion_y_division_por_hardware() {
        let mut a = Asm::default();
        a.st(0x4202, 7).st(0x4203, 9).raw(&[0xAD, 0x16, 0x42, 0x85, 0x20]);
        a.st(0x4204, 0xE8).st(0x4205, 0x03).st(0x4206, 7);
        a.raw(&[0xAD, 0x14, 0x42, 0x85, 0x21, 0xAD, 0x16, 0x42, 0x85, 0x22]).spin();
        let mut s = Snes::new(&rom(&a, &[], None, None)).unwrap();
        frames(&mut s, 1);
        assert_eq!(&s.bus.wram[0x20..0x23], &[63, 142, 6]);
    }

    #[test]
    fn lectura_automatica_del_mando() {
        let mut a = Asm::default();
        a.st(0x4200, 0x01).spin();
        let mut s = Snes::new(&rom(&a, &[], None, None)).unwrap();
        s.set_button(0, Button::A, true);
        s.set_button(0, Button::Start, true);
        s.set_button(1, Button::L, true);
        frames(&mut s, 2);
        assert_eq!(s.bus.joy_auto[0], 0x0080 | 0x1000);
        assert_eq!(s.bus.joy_auto[1], 0x0020);
        s.set_button(0, Button::A, false);
        frames(&mut s, 1);
        assert_eq!(s.bus.joy_auto[0], 0x1000);
    }

    #[test]
    fn la_cpu_ve_el_aviso_aa_bb_del_apu() {
        let mut a = Asm::default();
        a.raw(&[0xAD, 0x40, 0x21, 0xC9, 0xAA, 0xD0, 0xF9, 0xAD, 0x41, 0x21, 0xC9, 0xBB, 0xD0, 0xF2, 0xA9, 0x01, 0x85, 0x30]).spin();
        let mut s = Snes::new(&rom(&a, &[], None, None)).unwrap();
        frames(&mut s, 2);
        assert_eq!(s.bus.wram[0x30], 1, "la CPU debe ver $AA/$BB de la IPL");
    }

    #[test]
    fn pal_tiene_mas_lineas_y_menos_fps() {
        let mut s = Snes::new(&rom_con_fondo()).unwrap();
        let ntsc = s.fps();
        assert!(s.set_variant("pal"));
        assert_eq!(s.variant(), "pal");
        assert!(s.fps() < 50.1 && ntsc > 60.0);
        assert_eq!(s.bus.total_lines, 312);
        frames(&mut s, 2);
        assert_eq!(px(&s, 0, 0), 0x00FF00);
        assert!(!s.set_variant("dendy"));
    }

    #[test]
    fn estado_guardado_es_exacto() {
        let r = rom_con_fondo();
        let mut a = Snes::new(&r).unwrap();
        frames(&mut a, 3);
        let snap = a.save_state().unwrap();
        frames(&mut a, 4);

        let mut b = Snes::new(&r).unwrap();
        b.load_state(&snap).unwrap();
        frames(&mut b, 4);
        assert_eq!(b.framebuffer(), a.framebuffer());
        assert_eq!(b.cpu.pc, a.cpu.pc);
        assert_eq!(b.bus.wram, a.bus.wram);
        assert_eq!(b.bus.apu.pc, a.bus.apu.pc);
    }

    #[test]
    fn estado_roto_o_ajeno_se_rechaza_sin_dañar() {
        let r = rom_con_fondo();
        let mut a = Snes::new(&r).unwrap();
        frames(&mut a, 2);
        let snap = a.save_state().unwrap();
        let pc = a.cpu.pc;
        let fb = a.framebuffer().to_vec();
        assert!(a.load_state(&snap[..snap.len() / 2]).is_err());
        assert!(a.load_state(b"basura").is_err());
        assert_eq!((a.cpu.pc, a.framebuffer()), (pc, &fb[..]));
        frames(&mut a, 1);

        // un estado de otro juego (ROM de otro tamaño) no se acepta
        let mut otra = Snes::new(&test_rom(Mapping::LoRom, 0x100000, "OTRO JUEGO")).unwrap();
        assert!(otra.load_state(&snap).is_err());
        assert!(a.load_state(&snap).is_ok());
    }

    #[test]
    fn reiniciar_vuelve_al_principio() {
        let mut s = Snes::new(&rom_con_fondo()).unwrap();
        frames(&mut s, 2);
        s.reset();
        assert_eq!(s.cpu.pc, 0x8000);
        frames(&mut s, 2);
        assert_eq!(px(&s, 0, 0), 0x00FF00);
    }

    // ---------------------------------------------------------------- audio
    /// Sube `data` a la RAM del SPC700 con el protocolo de la ROM de arranque (como un juego real).
    fn spc_upload(s: &mut Snes, addr: u16, data: &[u8]) {
        let apu = &mut s.bus.apu;
        apu.cpu_write(2, addr as u8);
        apu.cpu_write(3, (addr >> 8) as u8);
        apu.cpu_write(1, 1);
        apu.cpu_write(0, 0xCC);
        apu.run(21 * 300);
        assert_eq!(apu.cpu_read(0), 0xCC);
        for (i, &b) in data.iter().enumerate() {
            apu.cpu_write(1, b);
            apu.cpu_write(0, i as u8);
            apu.run(21 * 300);
            assert_eq!(apu.cpu_read(0), i as u8, "byte {i} sin confirmar");
        }
    }

    fn spc_execute(s: &mut Snes, addr: u16, last_index: u8) {
        let apu = &mut s.bus.apu;
        apu.cpu_write(2, addr as u8);
        apu.cpu_write(3, (addr >> 8) as u8);
        apu.cpu_write(1, 0);
        apu.cpu_write(0, last_index.wrapping_add(2));
        apu.run(21 * 400);
    }

    #[test]
    fn un_programa_del_spc700_hace_sonar_el_dsp() {
        let mut a = Asm::default();
        a.spin();
        let mut s = Snes::new(&rom(&a, &[], None, None)).unwrap();
        frames(&mut s, 1); // la ROM de arranque del SPC700 avisa $AA/$BB
        assert_eq!((s.bus.apu.cpu_read(0), s.bus.apu.cpu_read(1)), (0xAA, 0xBB));

        // programa del SPC700: escribe la muestra BRR en RAM, configura el DSP y toca la voz 0
        let mut code: Vec<u8> = Vec::new();
        let ram_byte = |code: &mut Vec<u8>, addr: u16, v: u8| {
            code.extend([0xE8, v, 0xC5, addr as u8, (addr >> 8) as u8]); // MOV A,#v ; MOV !addr,A
        };
        for (i, v) in [0x00u8, 0x03, 0x00, 0x03].iter().enumerate() {
            ram_byte(&mut code, 0x0200 + i as u16, *v); // tabla DIR
        }
        ram_byte(&mut code, 0x0300, 0xC3); // rango 12, filtro 0, bucle + fin
        for i in 0..4 {
            ram_byte(&mut code, 0x0301 + i, 0x77); // 8 muestras positivas
            ram_byte(&mut code, 0x0305 + i, 0x88); // 8 muestras negativas -> onda cuadrada
        }
        for (reg, v) in [(0x6C, 0x00), (0x5D, 0x02), (0x0C, 0x7F), (0x1C, 0x7F), (0x00, 0x60), (0x01, 0x30), (0x02, 0x00), (0x03, 0x10), (0x04, 0x00), (0x05, 0x8F), (0x06, 0xE0), (0x4C, 0x01)] {
            code.extend([0xE8, reg, 0xC4, 0xF2, 0xE8, v, 0xC4, 0xF3]); // MOV $F2,reg ; MOV $F3,v
        }
        code.extend([0x2F, 0xFE]); // BRA -2
        spc_upload(&mut s, 0x0400, &code);
        spc_execute(&mut s, 0x0400, code.len() as u8 - 1);

        let mut sink = Vec::new();
        frames(&mut s, 1);
        s.drain_audio(&mut sink); // descarta lo anterior
        sink.clear();
        frames(&mut s, 3);
        s.drain_audio(&mut sink);

        assert_eq!(s.audio_channels(), 2);
        assert_eq!(s.audio_rate(), 32_000);
        let per_frame = sink.len() as f64 / 2.0 / 3.0;
        assert!((520.0..545.0).contains(&per_frame), "muestras por cuadro: {per_frame}");
        let (l, r): (Vec<f32>, Vec<f32>) = (sink.iter().step_by(2).copied().collect(), sink.iter().skip(1).step_by(2).copied().collect());
        let (max, min) = (l.iter().cloned().fold(f32::MIN, f32::max), l.iter().cloned().fold(f32::MAX, f32::min));
        assert!(max > 0.2 && min < -0.2, "debe ser una onda con picos: {min}..{max}");
        let cruces = l.windows(2).filter(|w| (w[0] > 0.0) != (w[1] > 0.0)).count();
        assert!((190..=210).contains(&cruces), "2 kHz cruza cero 4000 veces/s: {cruces} en 0,05 s");
        // volumen izquierdo $60 y derecho $30: la derecha es la mitad
        let (pl, pr) = (max.max(-min), r.iter().fold(0f32, |m, x| m.max(x.abs())));
        assert!((pr / pl - 0.5).abs() < 0.05, "relación D/I = {}", pr / pl);
    }

    #[test]
    fn el_estado_guarda_el_sonido_y_sigue_igual() {
        let mut a = Asm::default();
        a.spin();
        let r = rom(&a, &[], None, None);
        let mut s = Snes::new(&r).unwrap();
        frames(&mut s, 1);
        let mut sink = Vec::new();
        frames(&mut s, 2);
        s.drain_audio(&mut sink);
        let snap = s.save_state().unwrap();
        frames(&mut s, 2);
        let mut a_audio = Vec::new();
        s.drain_audio(&mut a_audio);
        let mut b = Snes::new(&r).unwrap();
        b.load_state(&snap).unwrap();
        frames(&mut b, 2);
        let mut b_audio = Vec::new();
        b.drain_audio(&mut b_audio);
        assert_eq!(a_audio, b_audio);
        // los estados de la versión sin sonido dan un mensaje claro
        let mut viejo = StateWriter::new();
        viejo.bytes(b"SNS1");
        let e = b.load_state(&viejo.into_inner()).unwrap_err();
        assert!(e.contains("antes de agregar el sonido"), "{e}");
    }
}
