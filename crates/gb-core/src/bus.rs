//! Bus de memoria y periféricos: temporizador, mando, puerto serie, DMA y,
//! en Game Boy Color, HDMA, bancos de WRAM y doble velocidad.

use emu_core::{StateReader, StateWriter};

use crate::apu::Apu;
use crate::cartridge::Cartridge;
use crate::ppu::Ppu;

pub struct Bus {
    pub cart: Cartridge,
    pub ppu: Ppu,
    pub apu: Apu,
    wram: Vec<u8>,
    wram_bank: usize,
    hram: [u8; 0x7F],
    pub ie: u8,
    pub iflag: u8,

    // temporizador
    div: u16,
    tima: u8,
    tma: u8,
    tac: u8,
    tima_reload: bool,

    // mando: bit0 Derecha, 1 Izquierda, 2 Arriba, 3 Abajo, 4 A, 5 B, 6 Select, 7 Start
    pub pad: u8,
    joyp_sel: u8,

    // puerto serie (sin cable: el otro lado responde 0xFF)
    sb: u8,
    sc: u8,
    serial_timer: i32,
    /// Todo lo que el juego envió por el puerto serie (útil para ROMs de prueba).
    pub serial_out: Vec<u8>,

    dma_reg: u8,

    // Game Boy Color
    pub cgb: bool,
    pub double_speed: bool,
    key1_armed: bool,
    hdma_src: u16,
    hdma_dst: u16,
    hdma_blocks: u8,
    hdma_active: bool,
}

impl Bus {
    pub fn new(cart: Cartridge, cgb: bool, shades: [u32; 4]) -> Self {
        Self {
            cart,
            ppu: Ppu::new(cgb, shades),
            apu: Apu::new(),
            wram: vec![0; 0x8000],
            wram_bank: 1,
            hram: [0; 0x7F],
            ie: 0,
            iflag: 0x01,
            div: 0xABCC,
            tima: 0,
            tma: 0,
            tac: 0,
            tima_reload: false,
            pad: 0,
            joyp_sel: 0x30,
            sb: 0,
            sc: 0x7E,
            serial_timer: 0,
            serial_out: Vec::new(),
            dma_reg: 0xFF,
            cgb,
            double_speed: false,
            key1_armed: false,
            hdma_src: 0,
            hdma_dst: 0x8000,
            hdma_blocks: 0,
            hdma_active: false,
        }
    }

    // ---- lectura / escritura ----

    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x7FFF => self.cart.read_rom(addr),
            0x8000..=0x9FFF => self.ppu.read_vram(addr),
            0xA000..=0xBFFF => self.cart.read_ram(addr),
            0xC000..=0xCFFF => self.wram[addr as usize - 0xC000],
            0xD000..=0xDFFF => self.wram[self.wram_bank * 0x1000 + (addr as usize - 0xD000)],
            0xE000..=0xEFFF => self.wram[addr as usize - 0xE000],
            0xF000..=0xFDFF => self.wram[self.wram_bank * 0x1000 + (addr as usize - 0xF000)],
            0xFE00..=0xFE9F => self.ppu.read_oam(addr),
            0xFEA0..=0xFEFF => 0xFF,
            0xFF00 => self.joypad(),
            0xFF01 => self.sb,
            0xFF02 => self.sc | if self.cgb { 0x7C } else { 0x7E },
            0xFF04 => (self.div >> 8) as u8,
            0xFF05 => self.tima,
            0xFF06 => self.tma,
            0xFF07 => self.tac | 0xF8,
            0xFF0F => self.iflag | 0xE0,
            0xFF10..=0xFF3F => self.apu.read(addr),
            0xFF46 => self.dma_reg,
            0xFF40..=0xFF4B => self.ppu.read(addr),
            0xFF4D if self.cgb => 0x7E | (self.double_speed as u8) << 7 | self.key1_armed as u8,
            0xFF4F | 0xFF68..=0xFF6B => self.ppu.read(addr),
            0xFF55 if self.cgb => {
                if self.hdma_active {
                    self.hdma_blocks.wrapping_sub(1) & 0x7F
                } else {
                    0xFF
                }
            }
            0xFF70 if self.cgb => 0xF8 | self.wram_bank as u8,
            0xFF80..=0xFFFE => self.hram[addr as usize - 0xFF80],
            0xFFFF => self.ie,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, addr: u16, v: u8) {
        match addr {
            0x0000..=0x7FFF => self.cart.write_rom(addr, v),
            0x8000..=0x9FFF => self.ppu.write_vram(addr, v),
            0xA000..=0xBFFF => self.cart.write_ram(addr, v),
            0xC000..=0xCFFF => self.wram[addr as usize - 0xC000] = v,
            0xD000..=0xDFFF => self.wram[self.wram_bank * 0x1000 + (addr as usize - 0xD000)] = v,
            0xE000..=0xEFFF => self.wram[addr as usize - 0xE000] = v,
            0xF000..=0xFDFF => self.wram[self.wram_bank * 0x1000 + (addr as usize - 0xF000)] = v,
            0xFE00..=0xFE9F => self.ppu.write_oam(addr, v),
            0xFF00 => {
                let before = self.joypad() & 0x0F;
                self.joyp_sel = v & 0x30;
                self.joypad_irq(before);
            }
            0xFF01 => self.sb = v,
            0xFF02 => {
                self.sc = v;
                if v & 0x81 == 0x81 {
                    self.serial_timer = 4096;
                }
            }
            0xFF04 => {
                let old = self.timer_signal();
                self.div = 0;
                if old && !self.timer_signal() {
                    self.inc_tima();
                }
            }
            0xFF05 => {
                self.tima = v;
                self.tima_reload = false;
            }
            0xFF06 => self.tma = v,
            0xFF07 => {
                let old = self.timer_signal();
                self.tac = v & 7;
                if old && !self.timer_signal() {
                    self.inc_tima();
                }
            }
            0xFF0F => self.iflag = v & 0x1F,
            0xFF10..=0xFF3F => self.apu.write(addr, v),
            0xFF46 => {
                self.dma_reg = v;
                let src = (v as u16) << 8;
                let src = if src >= 0xE000 { src - 0x2000 } else { src };
                for i in 0..160u16 {
                    let b = self.read(src + i);
                    self.ppu.oam[i as usize] = b;
                }
            }
            0xFF40..=0xFF4B => self.ppu.write(addr, v, &mut self.iflag),
            0xFF4D if self.cgb => self.key1_armed = v & 1 != 0,
            0xFF4F | 0xFF68..=0xFF6B => self.ppu.write(addr, v, &mut self.iflag),
            0xFF51 if self.cgb => self.hdma_src = (self.hdma_src & 0x00FF) | (v as u16) << 8,
            0xFF52 if self.cgb => self.hdma_src = (self.hdma_src & 0xFF00) | (v & 0xF0) as u16,
            0xFF53 if self.cgb => self.hdma_dst = 0x8000 | (self.hdma_dst & 0x00FF) | ((v & 0x1F) as u16) << 8,
            0xFF54 if self.cgb => self.hdma_dst = (self.hdma_dst & 0xFF00) | (v & 0xF0) as u16,
            0xFF55 if self.cgb => self.hdma_write(v),
            0xFF70 if self.cgb => {
                let b = (v & 7) as usize;
                self.wram_bank = if b == 0 { 1 } else { b };
            }
            0xFF80..=0xFFFE => self.hram[addr as usize - 0xFF80] = v,
            0xFFFF => self.ie = v,
            _ => {}
        }
    }

    // ---- mando ----

    fn joypad(&self) -> u8 {
        let mut v = 0xC0 | self.joyp_sel | 0x0F;
        if self.joyp_sel & 0x10 == 0 {
            v &= !(self.pad & 0x0F);
        }
        if self.joyp_sel & 0x20 == 0 {
            v &= !(self.pad >> 4);
        }
        v
    }

    fn joypad_irq(&mut self, before: u8) {
        let after = self.joypad() & 0x0F;
        if before & !after != 0 {
            self.iflag |= 0x10;
        }
    }

    pub fn set_pad_bit(&mut self, bit: u8, pressed: bool) {
        let before = self.joypad() & 0x0F;
        if pressed {
            self.pad |= bit;
        } else {
            self.pad &= !bit;
        }
        self.joypad_irq(before);
    }

    // ---- temporizador ----

    fn timer_signal(&self) -> bool {
        const BITS: [u16; 4] = [9, 3, 5, 7];
        self.tac & 4 != 0 && (self.div >> BITS[(self.tac & 3) as usize]) & 1 != 0
    }

    fn inc_tima(&mut self) {
        let (v, over) = self.tima.overflowing_add(1);
        self.tima = v;
        if over {
            self.tima_reload = true;
        }
    }

    fn timer_step(&mut self, n: u32) {
        if self.tima_reload {
            self.tima_reload = false;
            self.tima = self.tma;
            self.iflag |= 0x04;
        }
        let old = self.timer_signal();
        self.div = self.div.wrapping_add(n as u16);
        if old && !self.timer_signal() {
            self.inc_tima();
        }
    }

    // ---- Game Boy Color ----

    /// Instrucción STOP: con KEY1 armado cambia entre velocidad normal y doble.
    pub fn speed_switch(&mut self) {
        if self.cgb && self.key1_armed {
            self.double_speed = !self.double_speed;
            self.key1_armed = false;
            self.div = 0;
        }
    }

    fn hdma_write(&mut self, v: u8) {
        if self.hdma_active && v & 0x80 == 0 {
            self.hdma_active = false; // se cancela la transferencia en HBlank
            return;
        }
        self.hdma_blocks = (v & 0x7F) + 1;
        if v & 0x80 != 0 {
            self.hdma_active = true;
        } else {
            while self.hdma_blocks > 0 {
                self.hdma_block();
            }
        }
    }

    fn hdma_block(&mut self) {
        for i in 0..16u16 {
            let b = self.read(self.hdma_src.wrapping_add(i));
            self.ppu.write_vram(0x8000 | (self.hdma_dst.wrapping_add(i) & 0x1FFF), b);
        }
        self.hdma_src = self.hdma_src.wrapping_add(16);
        self.hdma_dst = 0x8000 | (self.hdma_dst.wrapping_add(16) & 0x1FFF);
        self.hdma_blocks -= 1;
        if self.hdma_blocks == 0 {
            self.hdma_active = false;
        }
    }

    /// Avanza `t` ciclos de reloj de CPU.
    pub fn tick(&mut self, t: u32) {
        let mut left = t;
        while left > 0 {
            let n = left.min(4);
            self.timer_step(n);
            left -= n;
        }
        if self.serial_timer > 0 {
            self.serial_timer -= t as i32;
            if self.serial_timer <= 0 {
                self.serial_out.push(self.sb);
                if self.serial_out.len() > 1 << 20 {
                    self.serial_out.drain(..1 << 19);
                }
                self.sb = 0xFF;
                self.sc &= 0x7F;
                self.iflag |= 0x08;
            }
        }
        let dots = if self.double_speed { t / 2 } else { t };
        self.ppu.tick(dots, &mut self.iflag);
        if self.ppu.hblank_event {
            self.ppu.hblank_event = false;
            if self.hdma_active {
                self.hdma_block();
            }
        }
        self.apu.tick(dots);
        self.cart.tick(dots);
    }

    // ---- estados guardados ----

    pub fn save_state(&self, w: &mut StateWriter) {
        w.bytes(&self.wram);
        w.u8(self.wram_bank as u8);
        w.bytes(&self.hram);
        w.u8(self.ie);
        w.u8(self.iflag);
        w.u16(self.div);
        w.u8(self.tima);
        w.u8(self.tma);
        w.u8(self.tac);
        w.bool(self.tima_reload);
        w.u8(self.joyp_sel);
        w.u8(self.sb);
        w.u8(self.sc);
        w.i32(self.serial_timer);
        w.u8(self.dma_reg);
        w.bool(self.double_speed);
        w.bool(self.key1_armed);
        w.u16(self.hdma_src);
        w.u16(self.hdma_dst);
        w.u8(self.hdma_blocks);
        w.bool(self.hdma_active);
        self.ppu.save_state(w);
        self.apu.save_state(w);
        self.cart.save_state(w);
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        r.bytes_into(&mut self.wram);
        self.wram_bank = ((r.u8() & 7) as usize).max(1);
        r.bytes_into(&mut self.hram);
        self.ie = r.u8();
        self.iflag = r.u8() & 0x1F;
        self.div = r.u16();
        self.tima = r.u8();
        self.tma = r.u8();
        self.tac = r.u8() & 7;
        self.tima_reload = r.bool();
        self.joyp_sel = r.u8() & 0x30;
        self.sb = r.u8();
        self.sc = r.u8();
        self.serial_timer = r.i32();
        self.dma_reg = r.u8();
        self.double_speed = r.bool() && self.cgb;
        self.key1_armed = r.bool();
        self.hdma_src = r.u16();
        self.hdma_dst = 0x8000 | (r.u16() & 0x1FFF);
        self.hdma_blocks = r.u8().min(128);
        self.hdma_active = r.bool() && self.hdma_blocks > 0;
        self.ppu.load_state(r);
        self.apu.load_state(r);
        self.cart.load_state(r);
    }
}
