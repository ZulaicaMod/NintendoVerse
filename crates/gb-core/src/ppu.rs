//! PPU (video) de Game Boy y Game Boy Color: líneas de 456 puntos, modos 0–3,
//! fondo, ventana y sprites. Cada línea se dibuja completa al terminar el modo 3.

use emu_core::{StateReader, StateWriter};

pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 144;

const OAM_DOTS: u32 = 80;
const LINE_DOTS: u32 = 456;

pub struct Ppu {
    pub vram: Vec<u8>, // 2 bancos de 8 KB
    pub vram_bank: usize,
    pub oam: [u8; 160],
    pub framebuffer: Vec<u32>,

    pub lcdc: u8,
    stat_en: u8,
    pub scy: u8,
    pub scx: u8,
    pub ly: u8,
    pub lyc: u8,
    pub bgp: u8,
    pub obp0: u8,
    pub obp1: u8,
    pub wy: u8,
    pub wx: u8,

    mode: u8,
    dot: u32,
    m3len: u32,
    win_line: u8,
    lyc_eq: bool,
    stat_line: bool,
    sprites: [u8; 10],
    n_sprites: usize,

    /// ¿Hay un cuadro nuevo listo? (al entrar en VBlank)
    pub frame_ready: bool,
    /// Se entró en HBlank en una línea visible (para el HDMA).
    pub hblank_event: bool,

    /// Modo a color activo (cartucho compatible y consola Color).
    pub cgb: bool,
    pub bg_pal: [u8; 64],
    pub obj_pal: [u8; 64],
    bcps: u8,
    ocps: u8,
    /// Colores de los 4 tonos en la Game Boy clásica.
    pub shades: [u32; 4],

    bg_ids: [u8; WIDTH],
    bg_prio: [bool; WIDTH],
}

pub fn rgb555(c: u16) -> u32 {
    let r = (c & 31) as u32;
    let g = ((c >> 5) & 31) as u32;
    let b = ((c >> 10) & 31) as u32;
    ((r * 255 / 31) << 16) | ((g * 255 / 31) << 8) | (b * 255 / 31)
}

impl Ppu {
    pub fn new(cgb: bool, shades: [u32; 4]) -> Self {
        let mut p = Self {
            vram: vec![0; 0x4000],
            vram_bank: 0,
            oam: [0; 160],
            framebuffer: vec![shades[0]; WIDTH * HEIGHT],
            lcdc: 0x91,
            stat_en: 0,
            scy: 0,
            scx: 0,
            ly: 0,
            lyc: 0,
            bgp: 0xFC,
            obp0: 0xFF,
            obp1: 0xFF,
            wy: 0,
            wx: 0,
            mode: 2,
            dot: 0,
            m3len: 172,
            win_line: 0,
            lyc_eq: true,
            stat_line: false,
            sprites: [0; 10],
            n_sprites: 0,
            frame_ready: false,
            hblank_event: false,
            cgb,
            bg_pal: [0xFF; 64],
            obj_pal: [0xFF; 64],
            bcps: 0,
            ocps: 0,
            shades,
            bg_ids: [0; WIDTH],
            bg_prio: [false; WIDTH],
        };
        p.lyc_eq = p.ly == p.lyc;
        p
    }

    pub fn lcd_on(&self) -> bool {
        self.lcdc & 0x80 != 0
    }

    // ---- memoria de video ----

    pub fn read_vram(&self, addr: u16) -> u8 {
        self.vram[self.vram_bank * 0x2000 + (addr as usize & 0x1FFF)]
    }
    pub fn write_vram(&mut self, addr: u16, v: u8) {
        self.vram[self.vram_bank * 0x2000 + (addr as usize & 0x1FFF)] = v;
    }
    pub fn read_oam(&self, addr: u16) -> u8 {
        self.oam.get((addr as usize).wrapping_sub(0xFE00)).copied().unwrap_or(0xFF)
    }
    pub fn write_oam(&mut self, addr: u16, v: u8) {
        if let Some(b) = self.oam.get_mut((addr as usize).wrapping_sub(0xFE00)) {
            *b = v;
        }
    }

    // ---- registros ----

    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0xFF40 => self.lcdc,
            0xFF41 => {
                let mode = if self.lcd_on() { self.mode } else { 0 };
                0x80 | self.stat_en | if self.lyc_eq && self.lcd_on() { 4 } else { 0 } | mode
            }
            0xFF42 => self.scy,
            0xFF43 => self.scx,
            0xFF44 => self.ly,
            0xFF45 => self.lyc,
            0xFF47 => self.bgp,
            0xFF48 => self.obp0,
            0xFF49 => self.obp1,
            0xFF4A => self.wy,
            0xFF4B => self.wx,
            0xFF4F if self.cgb => 0xFE | self.vram_bank as u8,
            0xFF68 if self.cgb => self.bcps | 0x40,
            0xFF69 if self.cgb => self.bg_pal[(self.bcps & 0x3F) as usize],
            0xFF6A if self.cgb => self.ocps | 0x40,
            0xFF6B if self.cgb => self.obj_pal[(self.ocps & 0x3F) as usize],
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, addr: u16, v: u8, iflag: &mut u8) {
        match addr {
            0xFF40 => {
                let was_on = self.lcd_on();
                self.lcdc = v;
                if was_on && !self.lcd_on() {
                    self.ly = 0;
                    self.dot = 0;
                    self.mode = 0;
                    self.win_line = 0;
                    self.stat_line = false;
                    let white = self.blank_color();
                    self.framebuffer.iter_mut().for_each(|p| *p = white);
                } else if !was_on && self.lcd_on() {
                    self.dot = 0;
                    self.ly = 0;
                    self.mode = 2;
                    self.win_line = 0;
                    self.lyc_eq = self.ly == self.lyc;
                }
                self.update_stat(iflag);
            }
            0xFF41 => {
                self.stat_en = v & 0x78;
                self.update_stat(iflag);
            }
            0xFF42 => self.scy = v,
            0xFF43 => self.scx = v,
            0xFF44 => {}
            0xFF45 => {
                self.lyc = v;
                self.lyc_eq = self.ly == self.lyc;
                self.update_stat(iflag);
            }
            0xFF47 => self.bgp = v,
            0xFF48 => self.obp0 = v,
            0xFF49 => self.obp1 = v,
            0xFF4A => self.wy = v,
            0xFF4B => self.wx = v,
            0xFF4F if self.cgb => self.vram_bank = (v & 1) as usize,
            0xFF68 if self.cgb => self.bcps = v & 0xBF,
            0xFF69 if self.cgb => {
                let i = (self.bcps & 0x3F) as usize;
                self.bg_pal[i] = v;
                if self.bcps & 0x80 != 0 {
                    self.bcps = 0x80 | ((self.bcps + 1) & 0x3F);
                }
            }
            0xFF6A if self.cgb => self.ocps = v & 0xBF,
            0xFF6B if self.cgb => {
                let i = (self.ocps & 0x3F) as usize;
                self.obj_pal[i] = v;
                if self.ocps & 0x80 != 0 {
                    self.ocps = 0x80 | ((self.ocps + 1) & 0x3F);
                }
            }
            _ => {}
        }
    }

    fn blank_color(&self) -> u32 {
        if self.cgb {
            0xFFFFFF
        } else {
            self.shades[0]
        }
    }

    fn update_stat(&mut self, iflag: &mut u8) {
        if !self.lcd_on() {
            self.stat_line = false;
            return;
        }
        let en = self.stat_en;
        let line = (self.lyc_eq && en & 0x40 != 0)
            || (self.mode == 0 && en & 0x08 != 0)
            || (self.mode == 1 && en & 0x10 != 0)
            || (self.mode == 2 && en & 0x20 != 0);
        if line && !self.stat_line {
            *iflag |= 0x02;
        }
        self.stat_line = line;
    }

    // ---- temporización ----

    /// Avanza `dots` puntos de reloj de video (4,19 MHz).
    pub fn tick(&mut self, mut dots: u32, iflag: &mut u8) {
        if !self.lcd_on() {
            return;
        }
        while dots > 0 {
            let boundary = match self.mode {
                2 => OAM_DOTS,
                3 => OAM_DOTS + self.m3len,
                _ => LINE_DOTS,
            };
            let step = dots.min(boundary - self.dot);
            self.dot += step;
            dots -= step;
            if self.dot < boundary {
                break;
            }
            match self.mode {
                2 => {
                    self.scan_oam();
                    self.m3len = (172 + (self.scx & 7) as u32 + 6 * self.n_sprites as u32).min(289);
                    self.mode = 3;
                }
                3 => {
                    self.render_line();
                    self.mode = 0;
                    self.hblank_event = true;
                }
                0 => {
                    self.dot = 0;
                    self.ly += 1;
                    self.lyc_eq = self.ly == self.lyc;
                    if self.ly == 144 {
                        self.mode = 1;
                        *iflag |= 0x01;
                        self.frame_ready = true;
                    } else {
                        self.mode = 2;
                    }
                }
                _ => {
                    self.dot = 0;
                    self.ly += 1;
                    if self.ly == 154 {
                        self.ly = 0;
                        self.win_line = 0;
                        self.mode = 2;
                    }
                    self.lyc_eq = self.ly == self.lyc;
                }
            }
            self.update_stat(iflag);
        }
    }

    fn scan_oam(&mut self) {
        self.n_sprites = 0;
        let h = if self.lcdc & 4 != 0 { 16 } else { 8 };
        let ly = self.ly as i32;
        for i in 0..40 {
            let y = self.oam[i * 4] as i32 - 16;
            if ly >= y && ly < y + h {
                self.sprites[self.n_sprites] = i as u8;
                self.n_sprites += 1;
                if self.n_sprites == 10 {
                    break;
                }
            }
        }
    }

    // ---- dibujo de una línea ----

    fn dmg_color(&self, pal: u8, id: u8) -> u32 {
        self.shades[((pal >> (id * 2)) & 3) as usize]
    }

    fn render_line(&mut self) {
        let ly = self.ly as usize;
        if ly >= HEIGHT {
            return;
        }
        let lcdc = self.lcdc;
        let cgb = self.cgb;
        let bg_on = lcdc & 1 != 0;
        let win_on = lcdc & 0x20 != 0 && self.wy <= self.ly && self.wx <= 166 && (bg_on || cgb);
        let wx7 = self.wx as i32 - 7;
        let mut used_window = false;
        let row = ly * WIDTH;

        for x in 0..WIDTH {
            let (id, color, prio);
            if !bg_on && !cgb {
                id = 0;
                color = self.dmg_color(self.bgp, 0);
                prio = false;
            } else {
                let in_win = win_on && x as i32 >= wx7;
                let (map_base, px, py) = if in_win {
                    used_window = true;
                    (if lcdc & 0x40 != 0 { 0x1C00 } else { 0x1800 }, (x as i32 - wx7) as usize, self.win_line as usize)
                } else {
                    (
                        if lcdc & 0x08 != 0 { 0x1C00 } else { 0x1800 },
                        (x + self.scx as usize) & 0xFF,
                        (ly + self.scy as usize) & 0xFF,
                    )
                };
                let map_idx = map_base + (py / 8) * 32 + (px / 8);
                let tile = self.vram[map_idx];
                let attr = if cgb { self.vram[0x2000 + map_idx] } else { 0 };
                let fy = if attr & 0x40 != 0 { 7 - (py & 7) } else { py & 7 };
                let fx = if attr & 0x20 != 0 { 7 - (px & 7) } else { px & 7 };
                let tile_addr = if lcdc & 0x10 != 0 {
                    tile as usize * 16
                } else {
                    (0x1000i32 + (tile as i8 as i32) * 16) as usize
                };
                let base = (if attr & 8 != 0 { 0x2000 } else { 0 }) + tile_addr + fy * 2;
                let (lo, hi) = (self.vram[base], self.vram[base + 1]);
                let bit = 7 - fx;
                id = ((hi >> bit) & 1) << 1 | ((lo >> bit) & 1);
                color = if cgb {
                    let i = ((attr & 7) * 8 + id * 2) as usize;
                    rgb555(self.bg_pal[i] as u16 | (self.bg_pal[i + 1] as u16) << 8)
                } else {
                    self.dmg_color(self.bgp, id)
                };
                prio = cgb && attr & 0x80 != 0;
            }
            self.bg_ids[x] = id;
            self.bg_prio[x] = prio;
            self.framebuffer[row + x] = color;
        }
        if used_window {
            self.win_line += 1;
        }

        if lcdc & 2 != 0 && self.n_sprites > 0 {
            self.render_sprites(ly);
        }
    }

    fn render_sprites(&mut self, ly: usize) {
        let h = if self.lcdc & 4 != 0 { 16 } else { 8 };
        let cgb = self.cgb;
        let mut order: Vec<u8> = self.sprites[..self.n_sprites].to_vec();
        if !cgb {
            order.sort_by_key(|&i| (self.oam[i as usize * 4 + 1], i));
        }
        let mut done = [false; WIDTH];
        for &i in &order {
            let o = i as usize * 4;
            let (sy, sx, mut tile, attr) = (self.oam[o] as i32 - 16, self.oam[o + 1] as i32 - 8, self.oam[o + 2], self.oam[o + 3]);
            let mut row = ly as i32 - sy;
            if attr & 0x40 != 0 {
                row = h - 1 - row;
            }
            if h == 16 {
                tile = (tile & 0xFE) | ((row >> 3) as u8 & 1);
            }
            let base = (if cgb && attr & 8 != 0 { 0x2000 } else { 0 }) + tile as usize * 16 + (row as usize & 7) * 2;
            let (lo, hi) = (self.vram[base], self.vram[base + 1]);
            for px in 0..8i32 {
                let x = sx + px;
                if !(0..WIDTH as i32).contains(&x) || done[x as usize] {
                    continue;
                }
                let bit = if attr & 0x20 != 0 { px } else { 7 - px } as u8;
                let id = ((hi >> bit) & 1) << 1 | ((lo >> bit) & 1);
                if id == 0 {
                    continue;
                }
                let xu = x as usize;
                done[xu] = true;
                let bg_wins = if cgb && self.lcdc & 1 == 0 {
                    false
                } else {
                    self.bg_ids[xu] != 0 && (attr & 0x80 != 0 || self.bg_prio[xu])
                };
                if bg_wins {
                    continue;
                }
                self.framebuffer[ly * WIDTH + xu] = if cgb {
                    let k = ((attr & 7) * 8 + id * 2) as usize;
                    rgb555(self.obj_pal[k] as u16 | (self.obj_pal[k + 1] as u16) << 8)
                } else {
                    self.dmg_color(if attr & 0x10 != 0 { self.obp1 } else { self.obp0 }, id)
                };
            }
        }
    }

    // ---- estados guardados ----

    pub fn save_state(&self, w: &mut StateWriter) {
        w.bytes(&self.vram);
        w.bytes(&self.oam);
        w.u8(self.vram_bank as u8);
        for b in [self.lcdc, self.stat_en, self.scy, self.scx, self.ly, self.lyc, self.bgp, self.obp0, self.obp1, self.wy, self.wx] {
            w.u8(b);
        }
        w.u8(self.mode);
        w.u32(self.dot);
        w.u32(self.m3len);
        w.u8(self.win_line);
        w.bool(self.lyc_eq);
        w.bool(self.stat_line);
        w.bytes(&self.sprites);
        w.u8(self.n_sprites as u8);
        w.bool(self.frame_ready);
        w.bool(self.hblank_event);
        w.bytes(&self.bg_pal);
        w.bytes(&self.obj_pal);
        w.u8(self.bcps);
        w.u8(self.ocps);
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        r.bytes_into(&mut self.vram);
        r.bytes_into(&mut self.oam);
        self.vram_bank = (r.u8() & 1) as usize;
        self.lcdc = r.u8();
        self.stat_en = r.u8();
        self.scy = r.u8();
        self.scx = r.u8();
        self.ly = r.u8();
        self.lyc = r.u8();
        self.bgp = r.u8();
        self.obp0 = r.u8();
        self.obp1 = r.u8();
        self.wy = r.u8();
        self.wx = r.u8();
        self.mode = r.u8() & 3;
        self.dot = r.u32();
        self.m3len = r.u32().clamp(172, 289);
        self.win_line = r.u8();
        self.lyc_eq = r.bool();
        self.stat_line = r.bool();
        r.bytes_into(&mut self.sprites);
        self.n_sprites = (r.u8() as usize).min(10);
        self.frame_ready = r.bool();
        self.hblank_event = r.bool();
        r.bytes_into(&mut self.bg_pal);
        r.bytes_into(&mut self.obj_pal);
        self.bcps = r.u8();
        self.ocps = r.u8();
    }
}
