//! PPU 2C02 del NES, emulada punto por punto (341 puntos x 262 líneas por cuadro).
//! Fondo con registros de desplazamiento y scroll "loopy" (v, t, x, w);
//! sprites evaluados una vez por línea (hasta 8, con 8x8 y 8x16).

use crate::cartridge::{Cartridge, Mirroring};
use crate::region::Region;
use emu_core::{StateReader, StateWriter};

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 240;

/// Paleta de 64 colores del NES (0xRRGGBB).
pub const SYSTEM_PALETTE: [u32; 64] = [
    0x666666, 0x002A88, 0x1412A7, 0x3B00A4, 0x5C007E, 0x6E0040, 0x6C0600, 0x561D00,
    0x333500, 0x0B4800, 0x005200, 0x004F08, 0x00404D, 0x000000, 0x000000, 0x000000,
    0xADADAD, 0x155FD9, 0x4240FF, 0x7527FE, 0xA01ACC, 0xB71E7B, 0xB53120, 0x994E00,
    0x6B6D00, 0x388700, 0x0C9300, 0x008F32, 0x007C8D, 0x000000, 0x000000, 0x000000,
    0xFFFEFF, 0x64B0FF, 0x9290FF, 0xC676FF, 0xF36AFF, 0xFE6ECC, 0xFE8170, 0xEA9E22,
    0xBCBE00, 0x88D800, 0x5CE430, 0x45E082, 0x48CDDE, 0x4F4F4F, 0x000000, 0x000000,
    0xFFFEFF, 0xC0DFFF, 0xD3D2FF, 0xE8C8FF, 0xFBC2FF, 0xFEC4EA, 0xFECCC5, 0xF7D8A5,
    0xE4E594, 0xCFEF96, 0xBDF4AB, 0xB3F3CC, 0xB5EBF2, 0xB8B8B8, 0x000000, 0x000000,
];

#[derive(Clone, Copy, Default)]
struct Sprite {
    x: u8,
    attr: u8,
    lo: u8,
    hi: u8,
    zero: bool,
}

pub struct Ppu {
    ctrl: u8,
    mask: u8,
    status: u8,
    oam_addr: u8,
    v: u16, // dirección actual de VRAM (15 bits)
    t: u16, // dirección temporal
    fine_x: u8,
    w: bool, // latch de escritura doble
    read_buffer: u8,
    latch: u8, // "bus abierto" de los registros

    vram: [u8; 4096],
    palette: [u8; 32],
    oam: [u8; 256],

    scanline: i16, // -1 (pre-render) ..= 260
    dot: u16,      // 0 ..= 340
    odd_frame: bool,
    last_scanline: i16, // 260 (NTSC) o 310 (PAL/Dendy)
    vblank_line: i16,   // 241, o 291 en Dendy
    skip_odd: bool,
    emph_swap: bool, // en PAL/Dendy el énfasis rojo/verde va cambiado

    nt_byte: u8,
    at_byte: u8,
    pat_lo: u8,
    pat_hi: u8,
    sh_pat_lo: u16,
    sh_pat_hi: u16,
    sh_at_lo: u16,
    sh_at_hi: u16,

    sprites: [Sprite; 8],
    sprite_count: usize,

    pub nmi_triggered: bool,
    pub frame_complete: bool,
    pub framebuffer: Vec<u32>,
}

fn nt_index(addr: u16, m: Mirroring) -> usize {
    let a = (addr as usize).wrapping_sub(0x2000) & 0x0FFF;
    let table = a >> 10;
    let off = a & 0x3FF;
    let phys = match m {
        Mirroring::Horizontal => table >> 1,
        Mirroring::Vertical => table & 1,
        Mirroring::SingleLow => 0,
        Mirroring::SingleHigh => 1,
        Mirroring::FourScreen => table,
    };
    phys * 0x400 + off
}

/// $3F10/$3F14/$3F18/$3F1C son espejo de $3F00/$3F04/$3F08/$3F0C.
fn pal_index(addr: u16) -> usize {
    let i = (addr & 0x1F) as usize;
    if i & 0x13 == 0x10 { i & 0x0F } else { i }
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new(Region::Ntsc)
    }
}

impl Ppu {
    pub fn new(region: Region) -> Self {
        Self {
            last_scanline: region.last_scanline(),
            vblank_line: region.vblank_scanline(),
            skip_odd: region.skips_odd_dot(),
            emph_swap: region != Region::Ntsc,
            ctrl: 0,
            mask: 0,
            status: 0,
            oam_addr: 0,
            v: 0,
            t: 0,
            fine_x: 0,
            w: false,
            read_buffer: 0,
            latch: 0,
            vram: [0; 4096],
            palette: [0; 32],
            oam: [0; 256],
            scanline: -1,
            dot: 0,
            odd_frame: false,
            nt_byte: 0,
            at_byte: 0,
            pat_lo: 0,
            pat_hi: 0,
            sh_pat_lo: 0,
            sh_pat_hi: 0,
            sh_at_lo: 0,
            sh_at_hi: 0,
            sprites: [Sprite::default(); 8],
            sprite_count: 0,
            nmi_triggered: false,
            frame_complete: false,
            framebuffer: vec![0; WIDTH * HEIGHT],
        }
    }

    pub fn save_state(&self, w: &mut StateWriter) {
        for v in [self.ctrl, self.mask, self.status, self.oam_addr] {
            w.u8(v);
        }
        w.u16(self.v);
        w.u16(self.t);
        w.u8(self.fine_x);
        w.bool(self.w);
        w.u8(self.read_buffer);
        w.u8(self.latch);
        w.bytes(&self.vram);
        w.bytes(&self.palette);
        w.bytes(&self.oam);
        w.i16(self.scanline);
        w.u16(self.dot);
        w.bool(self.odd_frame);
        for v in [self.nt_byte, self.at_byte, self.pat_lo, self.pat_hi] {
            w.u8(v);
        }
        for v in [self.sh_pat_lo, self.sh_pat_hi, self.sh_at_lo, self.sh_at_hi] {
            w.u16(v);
        }
        for sp in &self.sprites {
            w.u8(sp.x);
            w.u8(sp.attr);
            w.u8(sp.lo);
            w.u8(sp.hi);
            w.bool(sp.zero);
        }
        w.u8(self.sprite_count as u8);
        w.bool(self.nmi_triggered);
        w.u32s(&self.framebuffer);
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        self.ctrl = r.u8();
        self.mask = r.u8();
        self.status = r.u8();
        self.oam_addr = r.u8();
        self.v = r.u16();
        self.t = r.u16();
        self.fine_x = r.u8();
        self.w = r.bool();
        self.read_buffer = r.u8();
        self.latch = r.u8();
        r.bytes_into(&mut self.vram);
        r.bytes_into(&mut self.palette);
        r.bytes_into(&mut self.oam);
        self.scanline = r.i16();
        self.dot = r.u16();
        self.odd_frame = r.bool();
        self.nt_byte = r.u8();
        self.at_byte = r.u8();
        self.pat_lo = r.u8();
        self.pat_hi = r.u8();
        self.sh_pat_lo = r.u16();
        self.sh_pat_hi = r.u16();
        self.sh_at_lo = r.u16();
        self.sh_at_hi = r.u16();
        for sp in self.sprites.iter_mut() {
            sp.x = r.u8();
            sp.attr = r.u8();
            sp.lo = r.u8();
            sp.hi = r.u8();
            sp.zero = r.bool();
        }
        self.sprite_count = (r.u8() as usize).min(8);
        self.nmi_triggered = r.bool();
        r.u32s_into(&mut self.framebuffer);
        self.frame_complete = false;
    }

    // ---------- memoria de la PPU ----------
    fn mem_read(&self, addr: u16, cart: &Cartridge) -> u8 {
        let addr = addr & 0x3FFF;
        match addr {
            0x0000..=0x1FFF => cart.ppu_read(addr),
            0x2000..=0x3EFF => self.vram[nt_index(addr, cart.mirroring())],
            _ => self.palette[pal_index(addr)],
        }
    }

    fn mem_write(&mut self, addr: u16, val: u8, cart: &mut Cartridge) {
        let addr = addr & 0x3FFF;
        match addr {
            0x0000..=0x1FFF => cart.ppu_write(addr, val),
            0x2000..=0x3EFF => {
                let i = nt_index(addr, cart.mirroring());
                self.vram[i] = val;
            }
            _ => self.palette[pal_index(addr)] = val & 0x3F,
        }
    }

    fn vram_increment(&self) -> u16 {
        if self.ctrl & 0x04 != 0 { 32 } else { 1 }
    }

    // ---------- registros ($2000-$2007) ----------
    pub fn read_reg(&mut self, reg: u16, cart: &Cartridge) -> u8 {
        match reg & 7 {
            2 => {
                let v = (self.status & 0xE0) | (self.latch & 0x1F);
                self.status &= !0x80;
                self.w = false;
                self.latch = v;
                v
            }
            4 => {
                let v = self.oam[self.oam_addr as usize];
                self.latch = v;
                v
            }
            7 => {
                let addr = self.v & 0x3FFF;
                let v = if addr >= 0x3F00 {
                    // La paleta se lee directo; el buffer recibe el nametable "debajo".
                    self.read_buffer = self.mem_read(addr - 0x1000, cart);
                    self.mem_read(addr, cart)
                } else {
                    let old = self.read_buffer;
                    self.read_buffer = self.mem_read(addr, cart);
                    old
                };
                self.v = self.v.wrapping_add(self.vram_increment()) & 0x7FFF;
                self.latch = v;
                v
            }
            _ => self.latch,
        }
    }

    pub fn write_reg(&mut self, reg: u16, val: u8, cart: &mut Cartridge) {
        self.latch = val;
        match reg & 7 {
            0 => {
                let was_enabled = self.ctrl & 0x80 != 0;
                self.ctrl = val;
                self.t = (self.t & 0xF3FF) | (((val & 3) as u16) << 10);
                if !was_enabled && val & 0x80 != 0 && self.status & 0x80 != 0 {
                    self.nmi_triggered = true;
                }
            }
            1 => self.mask = val,
            3 => self.oam_addr = val,
            4 => {
                self.oam[self.oam_addr as usize] = val;
                self.oam_addr = self.oam_addr.wrapping_add(1);
            }
            5 => {
                if !self.w {
                    self.t = (self.t & 0xFFE0) | ((val as u16) >> 3);
                    self.fine_x = val & 7;
                } else {
                    self.t = (self.t & 0x8C1F) | (((val & 7) as u16) << 12) | (((val as u16) >> 3) << 5);
                }
                self.w = !self.w;
            }
            6 => {
                if !self.w {
                    self.t = (self.t & 0x00FF) | (((val & 0x3F) as u16) << 8);
                } else {
                    self.t = (self.t & 0xFF00) | val as u16;
                    self.v = self.t;
                }
                self.w = !self.w;
            }
            7 => {
                let addr = self.v;
                self.mem_write(addr, val, cart);
                self.v = self.v.wrapping_add(self.vram_increment()) & 0x7FFF;
            }
            _ => {}
        }
    }

    /// Copia 256 bytes a la OAM ($4014).
    pub fn oam_dma(&mut self, data: &[u8; 256]) {
        for (i, &b) in data.iter().enumerate() {
            let idx = self.oam_addr.wrapping_add(i as u8) as usize;
            self.oam[idx] = b;
        }
    }

    // ---------- scroll ----------
    fn increment_x(&mut self) {
        if self.v & 0x001F == 31 {
            self.v &= !0x001F;
            self.v ^= 0x0400;
        } else {
            self.v += 1;
        }
    }

    fn increment_y(&mut self) {
        if self.v & 0x7000 != 0x7000 {
            self.v += 0x1000;
        } else {
            self.v &= !0x7000;
            let mut y = (self.v & 0x03E0) >> 5;
            if y == 29 {
                y = 0;
                self.v ^= 0x0800;
            } else if y == 31 {
                y = 0;
            } else {
                y += 1;
            }
            self.v = (self.v & !0x03E0) | (y << 5);
        }
    }

    fn transfer_x(&mut self) {
        self.v = (self.v & !0x041F) | (self.t & 0x041F);
    }

    fn transfer_y(&mut self) {
        self.v = (self.v & !0x7BE0) | (self.t & 0x7BE0);
    }

    // ---------- fondo ----------
    fn update_shifters(&mut self) {
        if self.mask & 0x08 != 0 {
            self.sh_pat_lo <<= 1;
            self.sh_pat_hi <<= 1;
            self.sh_at_lo <<= 1;
            self.sh_at_hi <<= 1;
        }
    }

    fn load_shifters(&mut self) {
        self.sh_pat_lo = (self.sh_pat_lo & 0xFF00) | self.pat_lo as u16;
        self.sh_pat_hi = (self.sh_pat_hi & 0xFF00) | self.pat_hi as u16;
        self.sh_at_lo = (self.sh_at_lo & 0xFF00) | if self.at_byte & 1 != 0 { 0xFF } else { 0 };
        self.sh_at_hi = (self.sh_at_hi & 0xFF00) | if self.at_byte & 2 != 0 { 0xFF } else { 0 };
    }

    fn bg_pattern_base(&self) -> u16 {
        ((self.ctrl & 0x10) as u16) << 8
    }

    // ---------- sprites ----------
    /// Busca los sprites de la línea siguiente (se llama en el punto 257).
    fn evaluate_sprites(&mut self, cart: &Cartridge) {
        self.sprite_count = 0;
        let height: i16 = if self.ctrl & 0x20 != 0 { 16 } else { 8 };
        for i in 0..64usize {
            let y = self.oam[i * 4] as i16;
            let diff = self.scanline - y;
            if diff < 0 || diff >= height {
                continue;
            }
            let tile = self.oam[i * 4 + 1];
            let attr = self.oam[i * 4 + 2];
            let x = self.oam[i * 4 + 3];
            let flip_v = attr & 0x80 != 0;
            let mut row = diff as u16;
            let addr = if height == 8 {
                if flip_v {
                    row = 7 - row;
                }
                (((self.ctrl & 0x08) as u16) << 9) + (tile as u16) * 16 + row
            } else {
                if flip_v {
                    row = 15 - row;
                }
                let mut t = (tile & 0xFE) as u16;
                if row >= 8 {
                    t += 1;
                    row -= 8;
                }
                (((tile & 1) as u16) << 12) + t * 16 + row
            };
            let mut lo = cart.ppu_read(addr);
            let mut hi = cart.ppu_read(addr + 8);
            if attr & 0x40 != 0 {
                lo = lo.reverse_bits();
                hi = hi.reverse_bits();
            }
            self.sprites[self.sprite_count] = Sprite { x, attr, lo, hi, zero: i == 0 };
            self.sprite_count += 1;
            if self.sprite_count == 8 {
                self.check_overflow(i + 1);
                break;
            }
        }
    }

    /// Con 8 sprites ya encontrados, la PPU real sigue buscando con un error de
    /// hardware: avanza también el byte dentro del sprite (diagonal por la OAM).
    fn check_overflow(&mut self, start: usize) {
        let height: i16 = if self.ctrl & 0x20 != 0 { 16 } else { 8 };
        let mut m = 0usize;
        for n in start..64 {
            let diff = self.scanline - self.oam[n * 4 + m] as i16;
            if diff >= 0 && diff < height {
                self.status |= 0x20;
                return;
            }
            m = (m + 1) & 3;
        }
    }

    // ---------- composición de un píxel ----------
    fn draw_pixel(&mut self) {
        let x = self.dot as usize - 1;
        let y = self.scanline as usize;

        let mut bg_pix = 0u8;
        let mut bg_pal = 0u8;
        if self.mask & 0x08 != 0 && (x >= 8 || self.mask & 0x02 != 0) {
            let bit = 0x8000u16 >> self.fine_x;
            bg_pix = (((self.sh_pat_hi & bit != 0) as u8) << 1) | ((self.sh_pat_lo & bit != 0) as u8);
            bg_pal = (((self.sh_at_hi & bit != 0) as u8) << 1) | ((self.sh_at_lo & bit != 0) as u8);
        }

        let mut fg_pix = 0u8;
        let mut fg_pal = 0u8;
        let mut fg_behind = false;
        let mut fg_zero = false;
        if self.mask & 0x10 != 0 && (x >= 8 || self.mask & 0x04 != 0) {
            for s in &self.sprites[..self.sprite_count] {
                let off = x as i16 - s.x as i16;
                if (0..8).contains(&off) {
                    let bit = 7 - off as u32;
                    let p = (((s.hi >> bit) & 1) << 1) | ((s.lo >> bit) & 1);
                    if p != 0 {
                        fg_pix = p;
                        fg_pal = (s.attr & 3) + 4;
                        fg_behind = s.attr & 0x20 != 0;
                        fg_zero = s.zero;
                        break;
                    }
                }
            }
        }

        let (pix, pal) = match (bg_pix, fg_pix) {
            (0, 0) => (0, 0),
            (0, f) => (f, fg_pal),
            (b, 0) => (b, bg_pal),
            (b, f) => {
                if fg_zero && x != 255 {
                    self.status |= 0x40; // sprite 0 hit
                }
                if fg_behind { (b, bg_pal) } else { (f, fg_pal) }
            }
        };

        let idx: u16 = if pix == 0 { 0 } else { ((pal << 2) | pix) as u16 };
        let mut color = (self.palette[pal_index(idx)] & 0x3F) as usize;
        if self.mask & 0x01 != 0 {
            color &= 0x30; // escala de grises
        }
        let mut rgb = SYSTEM_PALETTE[color];
        let emph = self.mask >> 5; // bits de énfasis de color
        if emph != 0 {
            let mut red = emph & 1 != 0;
            let mut green = emph & 2 != 0;
            let blue = emph & 4 != 0;
            if self.emph_swap {
                std::mem::swap(&mut red, &mut green);
            }
            let (mut r, mut g, mut b) = ((rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF);
            let att = |v: u32| v * 3 / 4;
            if red {
                g = att(g);
                b = att(b);
            }
            if green {
                r = att(r);
                b = att(b);
            }
            if blue {
                r = att(r);
                g = att(g);
            }
            rgb = (r << 16) | (g << 8) | b;
        }
        self.framebuffer[y * WIDTH + x] = rgb;
    }

    // ---------- un punto de reloj ----------
    pub fn tick(&mut self, cart: &mut Cartridge) {
        let rendering = self.mask & 0x18 != 0;
        let d = self.dot;

        if self.scanline < 240 {
            // pre-render (-1) y líneas visibles (0..=239)
            if self.scanline == -1 && d == 1 {
                self.status &= !0xE0; // fin de VBlank, sprite 0 y desbordamiento
            }

            if rendering {
                if (2..=257).contains(&d) || (321..=337).contains(&d) {
                    self.update_shifters();
                    match (d - 1) % 8 {
                        0 => {
                            self.load_shifters();
                            self.nt_byte = self.mem_read(0x2000 | (self.v & 0x0FFF), cart);
                        }
                        2 => {
                            let addr = 0x23C0 | (self.v & 0x0C00) | ((self.v >> 4) & 0x38) | ((self.v >> 2) & 0x07);
                            let mut a = self.mem_read(addr, cart);
                            if self.v & 0x0040 != 0 {
                                a >>= 4;
                            }
                            if self.v & 0x0002 != 0 {
                                a >>= 2;
                            }
                            self.at_byte = a & 3;
                        }
                        4 => {
                            let addr = self.bg_pattern_base() + (self.nt_byte as u16) * 16 + ((self.v >> 12) & 7);
                            self.pat_lo = self.mem_read(addr, cart);
                        }
                        6 => {
                            let addr = self.bg_pattern_base() + (self.nt_byte as u16) * 16 + ((self.v >> 12) & 7) + 8;
                            self.pat_hi = self.mem_read(addr, cart);
                        }
                        7 => self.increment_x(),
                        _ => {}
                    }
                }
                if d == 256 {
                    self.increment_y();
                }
                if d == 257 {
                    self.load_shifters();
                    self.transfer_x();
                    if self.scanline >= 0 {
                        self.evaluate_sprites(cart);
                    } else {
                        self.sprite_count = 0;
                    }
                }
                if self.scanline == -1 && (280..=304).contains(&d) {
                    self.transfer_y();
                }
                if d == 260 {
                    cart.clock_scanline(); // reloj del IRQ de MMC3
                }
                if (257..=320).contains(&d) {
                    self.oam_addr = 0; // la PPU reinicia OAMADDR en cada línea
                }
            }

            if self.scanline >= 0 && (1..=256).contains(&d) {
                self.draw_pixel();
            }
        }

        if self.scanline == self.vblank_line && d == 1 {
            self.status |= 0x80; // inicia VBlank
            if self.ctrl & 0x80 != 0 {
                self.nmi_triggered = true;
            }
            self.frame_complete = true;
        }

        // avanzar
        self.dot += 1;
        if self.scanline == -1 && self.dot == 340 && self.odd_frame && self.skip_odd && rendering {
            self.dot = 341; // los cuadros impares son un punto más cortos
        }
        if self.dot >= 341 {
            self.dot = 0;
            self.scanline += 1;
            if self.scanline > self.last_scanline {
                self.scanline = -1;
                self.odd_frame = !self.odd_frame;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cartucho() -> Cartridge {
        let mut rom = vec![0u8; 16 + 16 * 1024 + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1;
        rom[5] = 1;
        let chr = 16 + 16 * 1024;
        for i in 0..8 {
            rom[chr + 16 + i] = 0xFF; // tile 1: plano 0 lleno => color 1
        }
        Cartridge::from_ines(&rom).unwrap()
    }

    fn set_addr(ppu: &mut Ppu, cart: &mut Cartridge, addr: u16) {
        ppu.write_reg(6, (addr >> 8) as u8, cart);
        ppu.write_reg(6, addr as u8, cart);
    }

    fn run_frame(ppu: &mut Ppu, cart: &mut Cartridge) {
        ppu.frame_complete = false;
        while !ppu.frame_complete {
            ppu.tick(cart);
        }
    }

    #[test]
    fn dibuja_un_tile_de_fondo() {
        let mut cart = cartucho();
        let mut ppu = Ppu::new(Region::Ntsc);
        set_addr(&mut ppu, &mut cart, 0x3F00);
        ppu.write_reg(7, 0x21, &mut cart); // fondo universal
        ppu.write_reg(7, 0x16, &mut cart); // color 1 de la paleta 0
        set_addr(&mut ppu, &mut cart, 0x2000);
        ppu.write_reg(7, 1, &mut cart); // tile 1 en la esquina
        set_addr(&mut ppu, &mut cart, 0x0000);
        ppu.write_reg(5, 0, &mut cart);
        ppu.write_reg(5, 0, &mut cart);
        ppu.write_reg(1, 0x0A, &mut cart); // fondo visible, también en los 8 px de la izquierda
        run_frame(&mut ppu, &mut cart);
        assert_eq!(ppu.framebuffer[0], SYSTEM_PALETTE[0x16]);
        assert_eq!(ppu.framebuffer[7], SYSTEM_PALETTE[0x16]);
        assert_eq!(ppu.framebuffer[8], SYSTEM_PALETTE[0x21]);
    }

    #[test]
    fn vblank_y_nmi() {
        let mut cart = cartucho();
        let mut ppu = Ppu::new(Region::Ntsc);
        ppu.write_reg(0, 0x80, &mut cart); // NMI activado
        run_frame(&mut ppu, &mut cart);
        assert!(ppu.nmi_triggered);
        assert!(ppu.read_reg(2, &cart) & 0x80 != 0);
        assert!(ppu.read_reg(2, &cart) & 0x80 == 0); // leer $2002 lo limpia
    }

    #[test]
    fn espejo_horizontal_de_nametables() {
        let mut cart = cartucho(); // cabecera: horizontal
        let mut ppu = Ppu::new(Region::Ntsc);
        set_addr(&mut ppu, &mut cart, 0x2000);
        ppu.write_reg(7, 0x42, &mut cart);
        set_addr(&mut ppu, &mut cart, 0x2400);
        ppu.read_reg(7, &cart); // lectura de relleno
        assert_eq!(ppu.read_reg(7, &cart), 0x42);
    }
}
