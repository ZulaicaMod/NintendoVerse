//! Bus de memoria de la CPU: RAM, PPU, APU, control, DMA y cartucho.
//! También reparte el tiempo: por cada ciclo de CPU avanzan la PPU (3 puntos en NTSC,
//! 3,2 en PAL) y el APU. Los accesos a registros de PPU/APU sincronizan antes, para que
//! lean el estado del ciclo exacto dentro de la instrucción.

use crate::apu::Apu;
use crate::cartridge::Cartridge;
use crate::ppu::Ppu;
use crate::region::Region;
use emu_core::{StateReader, StateWriter};

/// Control estándar de NES: bits A,B,Select,Start,Up,Down,Left,Right (LSB primero).
#[derive(Default, Clone)]
pub struct Controller {
    pub state: u8,
    shift: u8,
    strobe: bool,
}

impl Controller {
    pub fn write(&mut self, val: u8) {
        self.strobe = val & 1 != 0;
        if self.strobe {
            self.shift = self.state;
        }
    }

    pub fn read(&mut self) -> u8 {
        if self.strobe {
            self.shift = self.state;
        }
        let bit = self.shift & 1;
        self.shift = (self.shift >> 1) | 0x80; // tras 8 lecturas devuelve 1
        bit | 0x40
    }
}

pub struct Bus {
    pub ram: [u8; 2048],
    pub cart: Cartridge,
    pub ppu: Ppu,
    pub apu: Apu,
    pub controllers: [Controller; 2],
    pub nmi_pending: bool,
    /// Ciclos que la CPU queda detenida (DMA de sprites, DMC).
    pub dma_stall: u32,
    /// Ciclos de la instrucción en curso (los fija la CPU) y cuántos ya se emularon.
    pub instr_cycles: u32,
    instr_done: u32,
    region: Region,
    ppu_num: u32,
    ppu_den: u32,
    ppu_acc: u32,
}

impl Bus {
    pub fn new(cart: Cartridge, region: Region) -> Self {
        let (ppu_num, ppu_den) = region.ppu_ratio();
        Self {
            ram: [0; 2048],
            cart,
            ppu: Ppu::new(region),
            apu: Apu::new(region),
            controllers: [Controller::default(), Controller::default()],
            nmi_pending: false,
            dma_stall: 0,
            instr_cycles: 0,
            instr_done: 0,
            region,
            ppu_num,
            ppu_den,
            ppu_acc: 0,
        }
    }

    pub fn region(&self) -> Region {
        self.region
    }

    pub fn save_state(&self, w: &mut StateWriter) {
        w.bytes(&self.ram);
        for c in &self.controllers {
            w.u8(c.state);
            w.u8(c.shift);
            w.bool(c.strobe);
        }
        w.bool(self.nmi_pending);
        w.u32(self.dma_stall);
        w.u32(self.instr_cycles);
        w.u32(self.instr_done);
        w.u32(self.ppu_acc);
        self.cart.save_state(w);
        self.ppu.save_state(w);
        self.apu.save_state(w);
    }

    /// La región ya debe estar puesta (PPU y APU se recrean con ella).
    pub fn load_state(&mut self, r: &mut StateReader) -> Result<(), String> {
        r.bytes_into(&mut self.ram);
        for c in self.controllers.iter_mut() {
            c.state = r.u8();
            c.shift = r.u8();
            c.strobe = r.bool();
        }
        self.nmi_pending = r.bool();
        self.dma_stall = r.u32();
        self.instr_cycles = r.u32();
        self.instr_done = r.u32();
        self.ppu_acc = r.u32();
        self.cart.load_state(r)?;
        self.ppu.load_state(r);
        self.apu.load_state(r);
        Ok(())
    }

    /// Cambia de modelo: recrea PPU y APU con los tiempos de la nueva región.
    pub fn set_region(&mut self, region: Region) {
        let (n, d) = region.ppu_ratio();
        self.region = region;
        self.ppu_num = n;
        self.ppu_den = d;
        self.ppu_acc = 0;
        self.ppu = Ppu::new(region);
        self.apu = Apu::new(region);
        self.nmi_pending = false;
        self.dma_stall = 0;
        self.instr_cycles = 0;
        self.instr_done = 0;
    }

    pub fn irq_pending(&self) -> bool {
        self.cart.irq_pending() || self.apu.irq_pending()
    }

    /// Avanza PPU y APU `cpu_cycles` ciclos de CPU.
    pub fn tick(&mut self, cpu_cycles: u32) {
        for _ in 0..cpu_cycles {
            let stall = self.apu.tick(&self.cart);
            self.dma_stall += stall;
        }
        self.ppu_acc += cpu_cycles * self.ppu_num;
        let dots = self.ppu_acc / self.ppu_den;
        self.ppu_acc %= self.ppu_den;
        for _ in 0..dots {
            self.ppu.tick(&mut self.cart);
            if self.ppu.nmi_triggered {
                self.ppu.nmi_triggered = false;
                self.nmi_pending = true;
            }
        }
    }

    /// Pone al día PPU/APU hasta justo antes del último ciclo de la instrucción,
    /// que es cuando ocurre el acceso a un registro.
    fn sync(&mut self) {
        let target = self.instr_cycles.saturating_sub(1);
        if target > self.instr_done {
            let n = target - self.instr_done;
            self.instr_done = target;
            self.tick(n);
        }
    }

    /// La CPU terminó una instrucción de `total` ciclos: emula lo que falte.
    pub fn finish_instruction(&mut self, total: u32) {
        let rest = total.saturating_sub(self.instr_done);
        self.instr_done = 0;
        self.instr_cycles = 0;
        self.tick(rest);
    }

    pub fn read(&mut self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x1FFF => self.ram[(addr & 0x07FF) as usize],
            0x2000..=0x3FFF => {
                self.sync();
                self.ppu.read_reg(addr, &self.cart)
            }
            0x4015 => {
                self.sync();
                self.apu.read_status()
            }
            0x4016 => self.controllers[0].read(),
            0x4017 => self.controllers[1].read(),
            0x4000..=0x401F => 0,
            0x4020..=0xFFFF => self.cart.cpu_read(addr),
        }
    }

    pub fn write(&mut self, addr: u16, val: u8) {
        match addr {
            0x0000..=0x1FFF => self.ram[(addr & 0x07FF) as usize] = val,
            0x2000..=0x3FFF => {
                self.sync();
                self.ppu.write_reg(addr, val, &mut self.cart);
            }
            0x4014 => {
                let base = (val as u16) << 8;
                let mut page = [0u8; 256];
                for i in 0..256u16 {
                    page[i as usize] = self.read(base | i);
                }
                self.ppu.oam_dma(&page);
                self.dma_stall += 513;
            }
            0x4016 => {
                self.controllers[0].write(val);
                self.controllers[1].write(val);
            }
            0x4000..=0x4013 | 0x4015 | 0x4017 => {
                self.sync();
                self.apu.write_reg(addr, val);
            }
            0x4000..=0x401F => {}
            0x4020..=0xFFFF => self.cart.cpu_write(addr, val),
        }
    }

    pub fn read16(&mut self, addr: u16) -> u16 {
        let lo = self.read(addr) as u16;
        let hi = self.read(addr.wrapping_add(1)) as u16;
        (hi << 8) | lo
    }
}
