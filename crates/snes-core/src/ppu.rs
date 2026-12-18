//! PPU de SNES (dibujo por línea).
//! Hecho: VRAM/OAM/CGRAM, modos 0–4 y 7, sprites, ventanas, mathcolor (suma/resta/mitad),
//! brillo y pantalla forzada en negro.
//! Pendiente: modos 5/6 (alta resolución), offset-per-tile (modos 2/4/6), mosaico,
//! entrelazado, EXTBG del modo 7 y los límites de sprites/tiles por línea.

use emu_core::{StateReader, StateWriter};

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 239;

const OPAQUE: u32 = 1 << 31;
const MATH_OK: u32 = 1 << 18;

type Line = [u32; WIDTH];

/// (capa, prioridad) de adelante hacia atrás. Capas: 0–3 = BG1–4, 4 = sprites.
fn order(mode: u8, bg3_front: bool) -> &'static [(u8, u8)] {
    match mode {
        0 => &[(4, 3), (0, 1), (1, 1), (4, 2), (0, 0), (1, 0), (4, 1), (2, 1), (3, 1), (4, 0), (2, 0), (3, 0)],
        1 if bg3_front => &[(2, 1), (4, 3), (0, 1), (1, 1), (4, 2), (0, 0), (1, 0), (4, 1), (4, 0), (2, 0)],
        1 => &[(4, 3), (0, 1), (1, 1), (4, 2), (0, 0), (1, 0), (4, 1), (2, 1), (4, 0), (2, 0)],
        2..=5 => &[(4, 3), (0, 1), (4, 2), (1, 1), (4, 1), (0, 0), (4, 0), (1, 0)],
        6 => &[(4, 3), (0, 1), (4, 2), (4, 1), (0, 0), (4, 0)],
        _ => &[(4, 3), (4, 2), (0, 0), (4, 1), (4, 0)],
    }
}

/// Tamaños de sprite (chico, grande) según OBSEL bits 5-7.
const OBJ_SIZES: [((i32, i32), (i32, i32)); 8] = [
    ((8, 8), (16, 16)),
    ((8, 8), (32, 32)),
    ((8, 8), (64, 64)),
    ((16, 16), (32, 32)),
    ((16, 16), (64, 64)),
    ((32, 32), (64, 64)),
    ((16, 32), (32, 64)),
    ((16, 32), (32, 32)),
];

fn expand5(c: i32) -> u32 {
    ((c << 3) | (c >> 2)) as u32
}

pub struct Ppu {
    pub vram: Vec<u16>,
    pub oam: Vec<u8>,
    pub cgram: Vec<u16>,
    pub framebuffer: Vec<u32>,
    pub inidisp: u8,
    obsel: u8,
    oam_reload: u16,
    oam_addr: u16,
    oam_latch: u8,
    bgmode: u8,
    mosaic: u8,
    bg_sc: [u8; 4],
    bg_nba: [u8; 2],
    bg_hofs: [u16; 4],
    bg_vofs: [u16; 4],
    ofs_latch: u8,
    vmain: u8,
    vmaddr: u16,
    vram_pre: u16,
    m7sel: u8,
    m7: [i16; 4],
    m7x: i16,
    m7y: i16,
    m7hofs: i16,
    m7vofs: i16,
    m7_latch: u8,
    m7b_byte: i8,
    cgadd: u8,
    cg_latch: u8,
    cg_hi: bool,
    cg_read_hi: bool,
    w12sel: u8,
    w34sel: u8,
    wobjsel: u8,
    wh: [u8; 4],
    wbglog: u8,
    wobjlog: u8,
    tm: u8,
    ts: u8,
    tmw: u8,
    tsw: u8,
    cgwsel: u8,
    cgadsub: u8,
    fixed: [u8; 3],
    pub setini: u8,
    hlatch: u16,
    vlatch: u16,
    hv_toggle: [bool; 2],
    pub pal: bool,
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

impl Ppu {
    pub fn new() -> Self {
        Self {
            vram: vec![0; 0x8000],
            oam: vec![0; 544],
            cgram: vec![0; 256],
            framebuffer: vec![0; WIDTH * HEIGHT],
            inidisp: 0x80,
            obsel: 0,
            oam_reload: 0,
            oam_addr: 0,
            oam_latch: 0,
            bgmode: 0,
            mosaic: 0,
            bg_sc: [0; 4],
            bg_nba: [0; 2],
            bg_hofs: [0; 4],
            bg_vofs: [0; 4],
            ofs_latch: 0,
            vmain: 0,
            vmaddr: 0,
            vram_pre: 0,
            m7sel: 0,
            m7: [0; 4],
            m7x: 0,
            m7y: 0,
            m7hofs: 0,
            m7vofs: 0,
            m7_latch: 0,
            m7b_byte: 0,
            cgadd: 0,
            cg_latch: 0,
            cg_hi: false,
            cg_read_hi: false,
            w12sel: 0,
            w34sel: 0,
            wobjsel: 0,
            wh: [0; 4],
            wbglog: 0,
            wobjlog: 0,
            tm: 0,
            ts: 0,
            tmw: 0,
            tsw: 0,
            cgwsel: 0,
            cgadsub: 0,
            fixed: [0; 3],
            setini: 0,
            hlatch: 0,
            vlatch: 0,
            hv_toggle: [false; 2],
            pal: false,
        }
    }

    pub fn overscan(&self) -> bool {
        self.setini & 0x04 != 0
    }

    pub fn latch_hv(&mut self, h: u16, v: u16) {
        self.hlatch = h;
        self.vlatch = v;
    }

    // ---------------------------------------------------------------- registros
    fn vram_index(&self) -> usize {
        let a = self.vmaddr;
        let r = match (self.vmain >> 2) & 3 {
            0 => a,
            1 => (a & 0xFF00) | ((a & 0x1F) << 3) | ((a >> 5) & 7),
            2 => (a & 0xFE00) | ((a & 0x3F) << 3) | ((a >> 6) & 7),
            _ => (a & 0xFC00) | ((a & 0x7F) << 3) | ((a >> 7) & 7),
        };
        (r & 0x7FFF) as usize
    }

    fn vram_step(&mut self) {
        let inc = match self.vmain & 3 {
            0 => 1,
            1 => 32,
            _ => 128,
        };
        self.vmaddr = self.vmaddr.wrapping_add(inc) & 0x7FFF;
    }

    pub fn write(&mut self, reg: u8, v: u8) {
        match reg {
            0x00 => self.inidisp = v,
            0x01 => self.obsel = v,
            0x02 => {
                self.oam_reload = (self.oam_reload & 0x100) | v as u16;
                self.oam_addr = self.oam_reload << 1;
            }
            0x03 => {
                self.oam_reload = (self.oam_reload & 0xFF) | ((v as u16 & 1) << 8);
                self.oam_addr = self.oam_reload << 1;
            }
            0x04 => {
                let a = self.oam_addr as usize & 0x3FF;
                if a >= 0x200 {
                    self.oam[0x200 + (a & 0x1F)] = v;
                } else if a & 1 == 0 {
                    self.oam_latch = v;
                } else {
                    self.oam[a - 1] = self.oam_latch;
                    self.oam[a] = v;
                }
                self.oam_addr = (self.oam_addr + 1) & 0x3FF;
            }
            0x05 => self.bgmode = v,
            0x06 => self.mosaic = v,
            0x07..=0x0A => self.bg_sc[(reg - 7) as usize] = v,
            0x0B => self.bg_nba[0] = v,
            0x0C => self.bg_nba[1] = v,
            0x0D..=0x14 => {
                let n = ((reg - 0x0D) / 2) as usize;
                if (reg - 0x0D) % 2 == 0 {
                    self.bg_hofs[n] = ((v as u16) << 8) | (self.ofs_latch as u16 & 0xF8) | ((self.bg_hofs[n] >> 8) & 7);
                    if n == 0 {
                        self.m7hofs = Self::s13((v as u16) << 8 | self.m7_latch as u16);
                    }
                } else {
                    self.bg_vofs[n] = ((v as u16) << 8) | self.ofs_latch as u16;
                    if n == 0 {
                        self.m7vofs = Self::s13((v as u16) << 8 | self.m7_latch as u16);
                    }
                }
                self.ofs_latch = v;
                if n == 0 {
                    self.m7_latch = v;
                }
            }
            0x15 => self.vmain = v,
            0x16 => {
                self.vmaddr = (self.vmaddr & 0x7F00) | v as u16;
                self.vram_pre = self.vram[self.vram_index()];
            }
            0x17 => {
                self.vmaddr = (self.vmaddr & 0x00FF) | ((v as u16 & 0x7F) << 8);
                self.vram_pre = self.vram[self.vram_index()];
            }
            0x18 => {
                let i = self.vram_index();
                self.vram[i] = (self.vram[i] & 0xFF00) | v as u16;
                if self.vmain & 0x80 == 0 {
                    self.vram_step();
                }
            }
            0x19 => {
                let i = self.vram_index();
                self.vram[i] = (self.vram[i] & 0x00FF) | (v as u16) << 8;
                if self.vmain & 0x80 != 0 {
                    self.vram_step();
                }
            }
            0x1A => self.m7sel = v,
            0x1B..=0x1E => {
                self.m7[(reg - 0x1B) as usize] = ((v as u16) << 8 | self.m7_latch as u16) as i16;
                if reg == 0x1C {
                    self.m7b_byte = v as i8;
                }
                self.m7_latch = v;
            }
            0x1F => {
                self.m7x = Self::s13((v as u16) << 8 | self.m7_latch as u16);
                self.m7_latch = v;
            }
            0x20 => {
                self.m7y = Self::s13((v as u16) << 8 | self.m7_latch as u16);
                self.m7_latch = v;
            }
            0x21 => {
                self.cgadd = v;
                self.cg_hi = false;
                self.cg_read_hi = false;
            }
            0x22 => {
                if !self.cg_hi {
                    self.cg_latch = v;
                } else {
                    self.cgram[self.cgadd as usize] = ((v as u16 & 0x7F) << 8) | self.cg_latch as u16;
                    self.cgadd = self.cgadd.wrapping_add(1);
                }
                self.cg_hi = !self.cg_hi;
            }
            0x23 => self.w12sel = v,
            0x24 => self.w34sel = v,
            0x25 => self.wobjsel = v,
            0x26..=0x29 => self.wh[(reg - 0x26) as usize] = v,
            0x2A => self.wbglog = v,
            0x2B => self.wobjlog = v,
            0x2C => self.tm = v,
            0x2D => self.ts = v,
            0x2E => self.tmw = v,
            0x2F => self.tsw = v,
            0x30 => self.cgwsel = v,
            0x31 => self.cgadsub = v,
            0x32 => {
                let c = v & 0x1F;
                for i in 0..3 {
                    if v & (0x20 << i) != 0 {
                        self.fixed[i] = c;
                    }
                }
            }
            0x33 => self.setini = v,
            _ => {}
        }
    }

    fn s13(v: u16) -> i16 {
        ((v << 3) as i16) >> 3
    }

    pub fn read(&mut self, reg: u8, open: u8) -> u8 {
        match reg {
            0x34..=0x36 => {
                let p = (self.m7[0] as i32) * (self.m7b_byte as i32);
                (p >> (8 * (reg - 0x34))) as u8
            }
            0x37 => open,
            0x38 => {
                let a = self.oam_addr as usize & 0x3FF;
                let v = if a >= 0x200 { self.oam[0x200 + (a & 0x1F)] } else { self.oam[a] };
                self.oam_addr = (self.oam_addr + 1) & 0x3FF;
                v
            }
            0x39 => {
                let v = self.vram_pre as u8;
                if self.vmain & 0x80 == 0 {
                    self.vram_step();
                    self.vram_pre = self.vram[self.vram_index()];
                }
                v
            }
            0x3A => {
                let v = (self.vram_pre >> 8) as u8;
                if self.vmain & 0x80 != 0 {
                    self.vram_step();
                    self.vram_pre = self.vram[self.vram_index()];
                }
                v
            }
            0x3B => {
                let c = self.cgram[self.cgadd as usize];
                if !self.cg_read_hi {
                    self.cg_read_hi = true;
                    c as u8
                } else {
                    self.cg_read_hi = false;
                    self.cgadd = self.cgadd.wrapping_add(1);
                    (c >> 8) as u8 & 0x7F
                }
            }
            0x3C | 0x3D => {
                let i = (reg - 0x3C) as usize;
                let v = if i == 0 { self.hlatch } else { self.vlatch };
                let out = if !self.hv_toggle[i] { v as u8 } else { (v >> 8) as u8 & 1 };
                self.hv_toggle[i] = !self.hv_toggle[i];
                out
            }
            0x3E => 0x01,
            0x3F => {
                self.hv_toggle = [false; 2];
                0x03 | if self.pal { 0x10 } else { 0 }
            }
            _ => open,
        }
    }

    // ---------------------------------------------------------------- dibujo
    fn bg_layer(&self, n: usize, bpp: u32, y: usize, out: &mut Line) {
        let tile16 = self.bgmode >> (4 + n) & 1 != 0;
        let tile_px = if tile16 { 16 } else { 8 };
        let sc = self.bg_sc[n];
        let map_base = ((sc & 0xFC) as usize) << 8;
        let size = sc & 3;
        let nba = if n < 2 { self.bg_nba[0] } else { self.bg_nba[1] };
        let chr_base = (if n % 2 == 0 { nba & 0xF } else { nba >> 4 } as usize) << 12;
        let hofs = (self.bg_hofs[n] & 0x3FF) as usize;
        let vy = y + 1 + (self.bg_vofs[n] & 0x3FF) as usize;
        let direct = self.cgwsel & 1 != 0 && bpp == 8;
        let words = (bpp * 4) as usize;

        let mut cached_key = usize::MAX;
        let mut planes = [0u16; 4];
        let mut cached_entry = 0u16;
        for x in 0..WIDTH {
            let hx = x + hofs;
            let tx = (hx / tile_px) & if size & 1 != 0 { 63 } else { 31 };
            let ty = (vy / tile_px) & if size & 2 != 0 { 63 } else { 31 };
            let mut a = map_base + (ty & 31) * 32 + (tx & 31);
            if tx >= 32 {
                a += 0x400;
            }
            if ty >= 32 {
                a += if size & 1 != 0 { 0x800 } else { 0x400 };
            }
            let entry = self.vram[a & 0x7FFF];
            let (mut px, mut py) = (hx % tile_px, vy % tile_px);
            let (hflip, vflip) = (entry & 0x4000 != 0, entry & 0x8000 != 0);
            let mut tile = (entry & 0x3FF) as usize;
            if tile16 {
                let (mut sx, mut sy) = (px / 8, py / 8);
                if hflip {
                    sx = 1 - sx;
                }
                if vflip {
                    sy = 1 - sy;
                }
                tile += sx + sy * 16;
                px %= 8;
                py %= 8;
            }
            let fx = if hflip { 7 - px } else { px };
            let fy = if vflip { 7 - py } else { py };
            let key = (tile << 3) | fy;
            if key != cached_key || entry != cached_entry {
                cached_key = key;
                cached_entry = entry;
                let base = chr_base + tile * words + fy;
                planes[0] = self.vram[base & 0x7FFF];
                if bpp >= 4 {
                    planes[1] = self.vram[(base + 8) & 0x7FFF];
                }
                if bpp == 8 {
                    planes[2] = self.vram[(base + 16) & 0x7FFF];
                    planes[3] = self.vram[(base + 24) & 0x7FFF];
                }
            }
            let bit = 7 - fx;
            let mut c = ((planes[0] >> bit) & 1) | (((planes[0] >> (8 + bit)) & 1) << 1);
            if bpp >= 4 {
                c |= (((planes[1] >> bit) & 1) << 2) | (((planes[1] >> (8 + bit)) & 1) << 3);
            }
            if bpp == 8 {
                c |= (((planes[2] >> bit) & 1) << 4) | (((planes[2] >> (8 + bit)) & 1) << 5);
                c |= (((planes[3] >> bit) & 1) << 6) | (((planes[3] >> (8 + bit)) & 1) << 7);
            }
            if c == 0 {
                continue;
            }
            let pal = ((entry >> 10) & 7) as usize;
            let prio = ((entry >> 13) & 1) as u32;
            let color = if direct {
                Self::direct_color(c as u8, pal as u8)
            } else {
                let idx = match bpp {
                    2 if self.bgmode & 7 == 0 => n * 32 + pal * 4 + c as usize,
                    2 => pal * 4 + c as usize,
                    4 => pal * 16 + c as usize,
                    _ => c as usize,
                };
                self.cgram[idx & 0xFF]
            };
            out[x] = OPAQUE | prio << 16 | MATH_OK | color as u32;
        }
    }

    fn direct_color(c: u8, pal: u8) -> u16 {
        let r = ((c & 7) << 2 | (pal & 1) << 1) as u16;
        let g = (((c >> 3) & 7) << 2 | (pal & 2)) as u16;
        let b = (((c >> 6) & 3) << 3 | (pal & 4)) as u16;
        r | g << 5 | b << 10
    }

    fn mode7_layer(&self, y: usize, out: &mut Line) {
        let (a, b, c, d) = (self.m7[0] as i32, self.m7[1] as i32, self.m7[2] as i32, self.m7[3] as i32);
        let (cx, cy) = (self.m7x as i32, self.m7y as i32);
        let clip = |v: i32| if v & 0x2000 != 0 { v | !0x3FF } else { v & 0x3FF };
        let sy = if self.m7sel & 2 != 0 { 255 - y as i32 } else { y as i32 };
        let hoff = self.m7hofs as i32 - cx;
        let voff = self.m7vofs as i32 - cy;
        let ox = ((a * clip(hoff)) & !63) + ((b * clip(voff)) & !63) + ((b * sy) & !63) + (cx << 8);
        let oy = ((c * clip(hoff)) & !63) + ((d * clip(voff)) & !63) + ((d * sy) & !63) + (cy << 8);
        let outside = self.m7sel >> 6;
        let direct = self.cgwsel & 1 != 0;
        for x in 0..WIDTH {
            let sx = if self.m7sel & 1 != 0 { 255 - x as i32 } else { x as i32 };
            let px = (ox + a * sx) >> 8;
            let py = (oy + c * sx) >> 8;
            let off = (px & !0x3FF != 0) || (py & !0x3FF != 0);
            let (tile, fx, fy) = if off && outside == 2 {
                continue;
            } else if off && outside == 3 {
                (0usize, (px & 7) as usize, (py & 7) as usize)
            } else {
                let (px, py) = ((px & 0x3FF) as usize, (py & 0x3FF) as usize);
                (self.vram[((py >> 3) & 127) * 128 + ((px >> 3) & 127)] as usize & 0xFF, px & 7, py & 7)
            };
            let c = (self.vram[(tile * 64 + fy * 8 + fx) & 0x7FFF] >> 8) as u8;
            if c == 0 {
                continue;
            }
            let color = if direct { Self::direct_color(c, 0) } else { self.cgram[c as usize] };
            out[x] = OPAQUE | MATH_OK | color as u32;
        }
    }

    fn sprites(&self, y: usize, out: &mut Line) {
        let (small, large) = OBJ_SIZES[(self.obsel >> 5) as usize];
        let base = ((self.obsel & 7) as usize) << 13;
        let gap = ((((self.obsel >> 3) & 3) as usize) + 1) << 12;
        let mut found: Vec<usize> = Vec::with_capacity(32);
        for i in 0..128 {
            let hi = self.oam[0x200 + i / 4] >> ((i % 4) * 2);
            let (w, h) = if hi & 2 != 0 { large } else { small };
            let sy = self.oam[i * 4 + 1] as i32;
            let row = (y as i32 - sy) & 0xFF;
            if row >= h {
                continue;
            }
            let mut sx = self.oam[i * 4] as i32 | (hi as i32 & 1) << 8;
            if sx >= 256 {
                sx -= 512;
            }
            if sx <= -w || sx >= 256 {
                continue;
            }
            found.push(i);
            if found.len() == 32 {
                break;
            }
        }
        for &i in found.iter().rev() {
            let hi = self.oam[0x200 + i / 4] >> ((i % 4) * 2);
            let (w, h) = if hi & 2 != 0 { large } else { small };
            let mut sx = self.oam[i * 4] as i32 | (hi as i32 & 1) << 8;
            if sx >= 256 {
                sx -= 512;
            }
            let sy = self.oam[i * 4 + 1] as i32;
            let tile = self.oam[i * 4 + 2] as usize;
            let attr = self.oam[i * 4 + 3];
            let (hflip, vflip) = (attr & 0x40 != 0, attr & 0x80 != 0);
            let row = (y as i32 - sy) & 0xFF;
            let r = if vflip { h - 1 - row } else { row } as usize;
            let cols = (w / 8) as usize;
            let pal = ((attr >> 1) & 7) as usize;
            let prio = ((attr >> 4) & 3) as u32;
            let table = base + if attr & 1 != 0 { gap } else { 0 };
            for tc in 0..cols {
                let col = if hflip { cols - 1 - tc } else { tc };
                let tile_num = (((tile & 0xF0) + (r / 8) * 16) & 0xF0) | ((tile + col) & 0x0F);
                let a = (table + tile_num * 16 + (r & 7)) & 0x7FFF;
                let (w0, w1) = (self.vram[a], self.vram[(a + 8) & 0x7FFF]);
                for p in 0..8 {
                    let dx = sx + (tc * 8 + p) as i32;
                    if !(0..256).contains(&dx) {
                        continue;
                    }
                    let bit = if hflip { p } else { 7 - p };
                    let c = ((w0 >> bit) & 1)
                        | (((w0 >> (8 + bit)) & 1) << 1)
                        | (((w1 >> bit) & 1) << 2)
                        | (((w1 >> (8 + bit)) & 1) << 3);
                    if c == 0 {
                        continue;
                    }
                    let color = self.cgram[128 + pal * 16 + c as usize];
                    out[dx as usize] = OPAQUE | prio << 16 | if pal >= 4 { MATH_OK } else { 0 } | color as u32;
                }
            }
        }
    }

    /// `true` donde el pixel cae dentro de la ventana de esa capa (0–3 BG, 4 sprites, 5 color).
    fn window(&self, layer: usize, out: &mut [bool; WIDTH]) {
        let nib = match layer {
            0 => self.w12sel & 0xF,
            1 => self.w12sel >> 4,
            2 => self.w34sel & 0xF,
            3 => self.w34sel >> 4,
            4 => self.wobjsel & 0xF,
            _ => self.wobjsel >> 4,
        };
        let logic = match layer {
            0..=3 => (self.wbglog >> (layer * 2)) & 3,
            4 => self.wobjlog & 3,
            _ => (self.wobjlog >> 2) & 3,
        };
        let (e1, i1, e2, i2) = (nib & 2 != 0, nib & 1 != 0, nib & 8 != 0, nib & 4 != 0);
        for (x, o) in out.iter_mut().enumerate() {
            let x = x as u8;
            let in1 = (x >= self.wh[0] && x <= self.wh[1]) != i1;
            let in2 = (x >= self.wh[2] && x <= self.wh[3]) != i2;
            *o = match (e1, e2) {
                (false, false) => false,
                (true, false) => in1,
                (false, true) => in2,
                _ => match logic {
                    0 => in1 || in2,
                    1 => in1 && in2,
                    2 => in1 != in2,
                    _ => in1 == in2,
                },
            };
        }
    }

    /// Elige el pixel de adelante para `mask` (capas activas). Devuelve (color, capa, ¿admite math?).
    fn pick(order: &[(u8, u8)], bgs: &[Line; 4], obj: &Line, mask: u8, hidden: &[[bool; WIDTH]; 5], back: u16, x: usize) -> (u16, u8, bool) {
        for &(layer, prio) in order {
            let l = layer as usize;
            if mask & (1 << l) == 0 || hidden[l][x] {
                continue;
            }
            let p = if layer == 4 { obj[x] } else { bgs[l][x] };
            if p & OPAQUE != 0 && ((p >> 16) & 3) as u8 == prio {
                return ((p & 0x7FFF) as u16, layer, p & MATH_OK != 0);
            }
        }
        (back, 5, true)
    }

    pub fn render_line(&mut self, y: usize) {
        let row = if self.overscan() { y } else { y + 7 };
        if row >= HEIGHT || y >= if self.overscan() { 239 } else { 224 } {
            return;
        }
        let dst = row * WIDTH;
        if self.inidisp & 0x80 != 0 {
            self.framebuffer[dst..dst + WIDTH].fill(0);
            return;
        }
        let mode = self.bgmode & 7;
        let want = self.tm | self.ts;
        let mut bgs: [Line; 4] = [[0; WIDTH]; 4];
        let mut obj: Line = [0; WIDTH];
        if mode == 7 {
            if want & 1 != 0 {
                self.mode7_layer(y, &mut bgs[0]);
            }
        } else {
            let bpp: [u32; 4] = match mode {
                0 => [2, 2, 2, 2],
                1 => [4, 4, 2, 0],
                2 => [4, 4, 0, 0],
                3 => [8, 4, 0, 0],
                4 => [8, 2, 0, 0],
                _ => [0; 4], // modos 5 y 6: pendientes
            };
            for n in 0..4 {
                if bpp[n] != 0 && want & (1 << n) != 0 {
                    self.bg_layer(n, bpp[n], y, &mut bgs[n]);
                }
            }
        }
        if want & 0x10 != 0 {
            self.sprites(y, &mut obj);
        }

        let ord = order(mode, self.bgmode & 8 != 0);
        let mut hid_main = [[false; WIDTH]; 5];
        let mut hid_sub = [[false; WIDTH]; 5];
        for l in 0..5 {
            if self.tmw & (1 << l) != 0 {
                self.window(l, &mut hid_main[l]);
            }
            if self.tsw & (1 << l) != 0 {
                self.window(l, &mut hid_sub[l]);
            }
        }
        let mut color_win = [false; WIDTH];
        let math_active = self.cgadsub & 0x3F != 0 || self.cgwsel & 0xC0 != 0;
        if math_active {
            self.window(5, &mut color_win);
        }
        let back = self.cgram[0];
        let fixed = (self.fixed[0] as i32, self.fixed[1] as i32, self.fixed[2] as i32);
        let bright = (self.inidisp & 0x0F) as u32;
        let region = |sel: u8, inside: bool| match sel {
            0 => false,
            1 => !inside,
            2 => inside,
            _ => true,
        };

        for x in 0..WIDTH {
            let (mut c, layer, ok) = Self::pick(ord, &bgs, &obj, self.tm, &hid_main, back, x);
            let inside = color_win[x];
            if region((self.cgwsel >> 6) & 3, inside) {
                c = 0;
            }
            let layer_bit = 1u8 << layer;
            if math_active && ok && self.cgadsub & layer_bit != 0 && !region((self.cgwsel >> 4) & 3, inside) {
                let use_sub = self.cgwsel & 2 != 0;
                let (sub, sub_is_back) = if use_sub {
                    let (sc, sl, _) = Self::pick(ord, &bgs, &obj, self.ts, &hid_sub, back, x);
                    if sl == 5 {
                        ((fixed.0, fixed.1, fixed.2), true)
                    } else {
                        (((sc & 31) as i32, ((sc >> 5) & 31) as i32, ((sc >> 10) & 31) as i32), false)
                    }
                } else {
                    (fixed, false)
                };
                let half = self.cgadsub & 0x40 != 0 && !(use_sub && sub_is_back);
                let m = ((c & 31) as i32, ((c >> 5) & 31) as i32, ((c >> 10) & 31) as i32);
                let f = |a: i32, b: i32| {
                    let mut r = if self.cgadsub & 0x80 != 0 { a - b } else { a + b };
                    if half {
                        r >>= 1;
                    }
                    r.clamp(0, 31)
                };
                let (r, g, b) = (f(m.0, sub.0), f(m.1, sub.1), f(m.2, sub.2));
                c = (r | g << 5 | b << 10) as u16;
            }
            let ch = |v: u16| expand5(v as i32) * bright / 15;
            self.framebuffer[dst + x] = ch(c & 31) << 16 | ch((c >> 5) & 31) << 8 | ch((c >> 10) & 31);
        }
    }

    /// Borra la imagen anterior antes de un cuadro nuevo (las líneas no dibujadas quedan negras).
    pub fn start_frame(&mut self) {
        self.framebuffer.fill(0);
    }

    // ---------------------------------------------------------------- estado guardado
    pub fn save_state(&self, w: &mut StateWriter) {
        w.u16s(&self.vram);
        w.bytes(&self.oam);
        w.u16s(&self.cgram);
        w.u32s(&self.framebuffer);
        for v in [self.inidisp, self.obsel, self.oam_latch, self.bgmode, self.mosaic, self.ofs_latch, self.vmain, self.m7sel, self.m7_latch, self.m7b_byte as u8, self.cgadd, self.cg_latch, self.w12sel, self.w34sel, self.wobjsel, self.wbglog, self.wobjlog, self.tm, self.ts, self.tmw, self.tsw, self.cgwsel, self.cgadsub, self.setini] {
            w.u8(v);
        }
        w.bytes(&self.bg_sc);
        w.bytes(&self.bg_nba);
        w.bytes(&self.wh);
        w.bytes(&self.fixed);
        for v in [self.oam_reload, self.oam_addr, self.vmaddr, self.vram_pre, self.hlatch, self.vlatch] {
            w.u16(v);
        }
        for v in self.bg_hofs.iter().chain(self.bg_vofs.iter()) {
            w.u16(*v);
        }
        for v in self.m7 {
            w.i16(v);
        }
        for v in [self.m7x, self.m7y, self.m7hofs, self.m7vofs] {
            w.i16(v);
        }
        for v in [self.cg_hi, self.cg_read_hi, self.hv_toggle[0], self.hv_toggle[1], self.pal] {
            w.bool(v);
        }
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        r.u16s_into(&mut self.vram);
        r.bytes_into(&mut self.oam);
        r.u16s_into(&mut self.cgram);
        r.u32s_into(&mut self.framebuffer);
        self.inidisp = r.u8();
        self.obsel = r.u8();
        self.oam_latch = r.u8();
        self.bgmode = r.u8();
        self.mosaic = r.u8();
        self.ofs_latch = r.u8();
        self.vmain = r.u8();
        self.m7sel = r.u8();
        self.m7_latch = r.u8();
        self.m7b_byte = r.u8() as i8;
        self.cgadd = r.u8();
        self.cg_latch = r.u8();
        self.w12sel = r.u8();
        self.w34sel = r.u8();
        self.wobjsel = r.u8();
        self.wbglog = r.u8();
        self.wobjlog = r.u8();
        self.tm = r.u8();
        self.ts = r.u8();
        self.tmw = r.u8();
        self.tsw = r.u8();
        self.cgwsel = r.u8();
        self.cgadsub = r.u8();
        self.setini = r.u8();
        r.bytes_into(&mut self.bg_sc);
        r.bytes_into(&mut self.bg_nba);
        r.bytes_into(&mut self.wh);
        r.bytes_into(&mut self.fixed);
        self.oam_reload = r.u16();
        self.oam_addr = r.u16() & 0x3FF;
        self.vmaddr = r.u16() & 0x7FFF;
        self.vram_pre = r.u16();
        self.hlatch = r.u16();
        self.vlatch = r.u16();
        for v in self.bg_hofs.iter_mut().chain(self.bg_vofs.iter_mut()) {
            *v = r.u16();
        }
        for v in self.m7.iter_mut() {
            *v = r.i16();
        }
        self.m7x = r.i16();
        self.m7y = r.i16();
        self.m7hofs = r.i16();
        self.m7vofs = r.i16();
        self.cg_hi = r.bool();
        self.cg_read_hi = r.bool();
        self.hv_toggle = [r.bool(), r.bool()];
        self.pal = r.bool();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(c15: u16) -> u32 {
        let e = |v: u16| expand5((v & 31) as i32);
        e(c15) << 16 | e(c15 >> 5) << 8 | e(c15 >> 10)
    }

    fn px(p: &Ppu, x: usize, y: usize) -> u32 {
        p.framebuffer[(y + 7) * WIDTH + x]
    }

    fn set_color(p: &mut Ppu, idx: u8, c: u16) {
        p.write(0x21, idx);
        p.write(0x22, c as u8);
        p.write(0x22, (c >> 8) as u8);
    }

    fn vram_write(p: &mut Ppu, addr: u16, words: &[u16]) {
        p.write(0x15, 0x80);
        p.write(0x16, addr as u8);
        p.write(0x17, (addr >> 8) as u8);
        for &w in words {
            p.write(0x18, w as u8);
            p.write(0x19, (w >> 8) as u8);
        }
    }

    #[test]
    fn vram_cgram_y_lectura_con_prefetch() {
        let mut p = Ppu::new();
        vram_write(&mut p, 0x100, &[0x1234, 0x5678]);
        p.write(0x15, 0x80);
        p.write(0x16, 0x00);
        p.write(0x17, 0x01);
        assert_eq!(p.read(0x39, 0), 0x34);
        assert_eq!(p.read(0x3A, 0), 0x12);
        assert_eq!(p.read(0x39, 0), 0x78);
        set_color(&mut p, 5, 0x7FFF);
        assert_eq!(p.cgram[5], 0x7FFF);
        p.write(0x21, 5);
        assert_eq!((p.read(0x3B, 0), p.read(0x3B, 0)), (0xFF, 0x7F));
    }

    #[test]
    fn pantalla_forzada_y_fondo_con_brillo() {
        let mut p = Ppu::new();
        set_color(&mut p, 0, 0x001F); // rojo
        p.render_line(10);
        assert_eq!(px(&p, 0, 10), 0, "forzada en negro por defecto");
        p.write(0x00, 0x0F);
        p.render_line(10);
        assert_eq!(px(&p, 100, 10), 0xFF0000);
        p.write(0x00, 0x08); // brillo ~ la mitad
        p.render_line(10);
        let r = (px(&p, 100, 10) >> 16) & 0xFF;
        assert_eq!(r, 0xFF * 8 / 15);
    }

    #[test]
    fn fondo_bg1_2bpp_modo0_con_scroll_y_giros() {
        let mut p = Ppu::new();
        p.write(0x00, 0x0F);
        p.write(0x05, 0x00); // modo 0
        p.write(0x07, 0x04); // BG1 mapa en palabra $0400
        p.write(0x0B, 0x01); // BG1 caracteres en $1000
        p.write(0x2C, 0x01); // BG1 en la pantalla principal
        set_color(&mut p, 1, 0x03E0); // verde
        // tile 1: solo el pixel de la izquierda de la fila 0 con color 1
        vram_write(&mut p, 0x1000 + 8, &[0x0080]);
        vram_write(&mut p, 0x0400, &[1]);
        // la fila de pantalla 0 = fila de tile (0 + 1 + vofs)
        p.write(0x0E, 0xFF);
        p.write(0x0E, 0xFF); // BG1VOFS = -1 -> fila 0 del tile en la línea 0
        p.render_line(0);
        assert_eq!(px(&p, 0, 0), rgb(0x03E0));
        assert_eq!(px(&p, 1, 0), 0, "el resto es transparente (fondo negro)");
        // volteo horizontal: el pixel pasa al borde derecho del tile
        vram_write(&mut p, 0x0400, &[1 | 0x4000]);
        p.render_line(0);
        assert_eq!(px(&p, 7, 0), rgb(0x03E0));
        assert_eq!(px(&p, 0, 0), 0);
        // scroll horizontal de 3 pixeles
        vram_write(&mut p, 0x0400, &[1]);
        p.write(0x0D, 3);
        p.write(0x0D, 0);
        p.render_line(0);
        assert_eq!(px(&p, 0, 0), 0);
        assert_eq!(px(&p, 253, 0), rgb(0x03E0), "el tile 0 se movió 3 a la izquierda; la copia del siguiente queda a la derecha");
    }

    #[test]
    fn sprite_8x8_con_prioridad_sobre_el_fondo() {
        let mut p = Ppu::new();
        p.write(0x00, 0x0F);
        p.write(0x2C, 0x10); // solo sprites
        p.write(0x01, 0x00); // 8x8/16x16, tablas en $0000
        set_color(&mut p, 128 + 1, 0x7C00); // sprite: paleta 0 color 1 = azul
        // tile 0: pixel (0,0) con color 1 (plano 0)
        vram_write(&mut p, 0, &[0x0080]);
        // sprite 0 en x=20, y=30, tile 0
        p.write(0x02, 0);
        p.write(0x03, 0);
        for b in [20u8, 30, 0, 0x20] {
            p.write(0x04, b);
        }
        p.render_line(30);
        assert_eq!(px(&p, 20, 30), rgb(0x7C00));
        assert_eq!(px(&p, 21, 30), 0);
        p.render_line(31); // segunda fila del tile vacía
        assert_eq!(px(&p, 20, 31), 0);
    }

    #[test]
    fn mathcolor_suma_color_fijo() {
        let mut p = Ppu::new();
        p.write(0x00, 0x0F);
        set_color(&mut p, 0, 0x0004); // fondo rojo bajo
        p.write(0x31, 0x20); // sumar al fondo
        p.write(0x32, 0x20 | 10); // rojo fijo = 10
        p.render_line(5);
        assert_eq!(px(&p, 3, 5), rgb(14));
        p.write(0x31, 0x20 | 0x80); // restar
        p.render_line(5);
        assert_eq!(px(&p, 3, 5), rgb(0));
        p.write(0x31, 0x20 | 0x40); // sumar y mitad
        p.render_line(5);
        assert_eq!(px(&p, 3, 5), rgb(7));
    }

    #[test]
    fn ventana_oculta_una_capa() {
        let mut p = Ppu::new();
        p.write(0x00, 0x0F);
        p.write(0x2C, 0x10);
        set_color(&mut p, 128 + 1, 0x03E0);
        vram_write(&mut p, 0, &[0x00FF, 0x00FF, 0x00FF, 0x00FF, 0, 0, 0, 0]);
        p.write(0x02, 0);
        p.write(0x03, 0);
        for b in [8u8, 0, 0, 0x20] {
            p.write(0x04, b);
        }
        p.render_line(0);
        assert_eq!(px(&p, 10, 0), rgb(0x03E0));
        // ventana 1 cubre x 9..12 y oculta sprites en la pantalla principal
        p.write(0x25, 0x02);
        p.write(0x26, 9);
        p.write(0x27, 12);
        p.write(0x2E, 0x10);
        p.render_line(0);
        assert_eq!(px(&p, 10, 0), 0);
        assert_eq!(px(&p, 8, 0), rgb(0x03E0));
        assert_eq!(px(&p, 13, 0), rgb(0x03E0), "fuera de la ventana el sprite se ve");
        assert_eq!(px(&p, 16, 0), 0, "el sprite 8x8 termina en x=15");
    }

    #[test]
    fn modo7_pixel_central() {
        let mut p = Ppu::new();
        p.write(0x00, 0x0F);
        p.write(0x05, 0x07);
        p.write(0x2C, 0x01);
        set_color(&mut p, 9, 0x001F);
        // matriz identidad (A = D = $0100), centro (0,0)
        for (reg, lo, hi) in [(0x1B, 0x00, 0x01), (0x1C, 0, 0), (0x1D, 0, 0), (0x1E, 0x00, 0x01)] {
            p.write(reg, lo);
            p.write(reg, hi);
        }
        // mapa: celda (0,0) = tile 1; tile 1: pixel (0,0) = color 9 (byte alto de la palabra)
        vram_write(&mut p, 0, &[1]);
        vram_write(&mut p, 64, &[0x0900]);
        p.render_line(0);
        assert_eq!(px(&p, 0, 0), rgb(0x001F));
        assert_eq!(px(&p, 1, 0), 0);
    }

    #[test]
    fn estado_ida_y_vuelta() {
        let mut p = Ppu::new();
        set_color(&mut p, 3, 0x1234);
        vram_write(&mut p, 0x10, &[0xABCD]);
        p.write(0x2C, 0x15);
        let mut w = StateWriter::new();
        p.save_state(&mut w);
        let d = w.into_inner();
        let mut q = Ppu::new();
        let mut r = StateReader::new(&d);
        q.load_state(&mut r);
        assert!(r.finish().is_ok());
        assert_eq!((q.cgram[3], q.vram[0x10], q.tm), (0x1234, 0xABCD, 0x15));
    }
}
