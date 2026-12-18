use emu_core::{Button, Console, StateReader, StateWriter, Variant};

use crate::apu::SAMPLE_RATE;
use crate::bus::Bus;
use crate::cartridge::Cartridge;
use crate::cpu::Cpu;
use crate::ppu::{HEIGHT, WIDTH};
use crate::region::Region;

static VARIANTS: [Variant; 3] = [
    Variant { id: "ntsc", name: "NTSC · NES/Famicom (2A03, 60 Hz)" },
    Variant { id: "pal", name: "PAL · NES Europa (2A07, 50 Hz)" },
    Variant { id: "dendy", name: "Dendy · clon (50 Hz)" },
];

pub struct Nes {
    cpu: Cpu,
    bus: Bus,
}

impl Nes {
    /// La región se toma de la cabecera de la ROM (NTSC si no dice nada).
    pub fn new(rom: &[u8]) -> Result<Self, String> {
        let cart = Cartridge::from_ines(rom)?;
        let region = cart.region;
        let mut bus = Bus::new(cart, region);
        let mut cpu = Cpu::new();
        cpu.reset(&mut bus);
        Ok(Self { cpu, bus })
    }

    pub fn region(&self) -> Region {
        self.bus.region()
    }

    /// Cambia de modelo y reinicia la consola.
    pub fn set_region(&mut self, region: Region) {
        self.bus.set_region(region);
        self.cpu.reset(&mut self.bus);
    }

    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    pub fn cartridge(&self) -> &Cartridge {
        &self.bus.cart
    }
}

impl Console for Nes {
    fn name(&self) -> &'static str {
        "NES"
    }

    fn resolution(&self) -> (usize, usize) {
        (WIDTH, HEIGHT)
    }

    fn fps(&self) -> f64 {
        self.bus.region().fps()
    }

    fn reset(&mut self) {
        let region = self.bus.region();
        self.bus.set_region(region);
        self.cpu.reset(&mut self.bus);
    }

    fn run_frame(&mut self) {
        self.bus.ppu.frame_complete = false;
        while !self.bus.ppu.frame_complete {
            let mut cycles = self.cpu.step(&mut self.bus);
            let stall = std::mem::take(&mut self.bus.dma_stall);
            if stall > 0 {
                self.cpu.cycles += stall as u64;
                cycles += stall;
            }
            self.bus.finish_instruction(cycles);
        }
    }

    fn framebuffer(&self) -> &[u32] {
        &self.bus.ppu.framebuffer
    }

    fn set_button(&mut self, player: usize, button: Button, pressed: bool) {
        let bit = match button {
            Button::A => 0x01,
            Button::B => 0x02,
            Button::Select => 0x04,
            Button::Start => 0x08,
            Button::Up => 0x10,
            Button::Down => 0x20,
            Button::Left => 0x40,
            Button::Right => 0x80,
            _ => return,
        };
        if let Some(pad) = self.bus.controllers.get_mut(player) {
            if pressed {
                pad.state |= bit;
            } else {
                pad.state &= !bit;
            }
        }
    }

    fn audio_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn drain_audio(&mut self, out: &mut Vec<f32>) {
        out.extend(self.bus.apu.samples.drain(..));
    }

    fn variants(&self) -> &'static [Variant] {
        &VARIANTS
    }

    fn variant(&self) -> &'static str {
        self.bus.region().id()
    }

    fn set_variant(&mut self, id: &str) -> bool {
        match Region::from_id(id) {
            Some(r) => {
                self.set_region(r);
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
        w.bytes(b"NES1");
        w.u8(match self.bus.region() {
            Region::Ntsc => 0,
            Region::Pal => 1,
            Region::Dendy => 2,
        });
        self.cpu.save_state(&mut w);
        self.bus.save_state(&mut w);
        Some(w.into_inner())
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let mut r = StateReader::new(data);
        if r.bytes_vec(8) != b"NES1" {
            return Err("Este estado guardado no es de NES".into());
        }
        let region = match r.u8() {
            0 => Region::Ntsc,
            1 => Region::Pal,
            2 => Region::Dendy,
            _ => return Err("Estado guardado dañado".into()),
        };
        // Se prueba sobre una copia de la RAM de PPU/APU: si falla, no se toca la consola.
        let backup = self.save_state();
        self.bus.set_region(region);
        self.cpu.load_state(&mut r);
        let res = self.bus.load_state(&mut r).and_then(|_| r.finish());
        if res.is_err() {
            if let Some(b) = backup {
                let _ = self.restore_raw(&b);
            }
        }
        res
    }
}

impl Nes {
    fn restore_raw(&mut self, data: &[u8]) -> Result<(), String> {
        let mut r = StateReader::new(data);
        let _ = r.bytes_vec(8);
        let region = match r.u8() {
            1 => Region::Pal,
            2 => Region::Dendy,
            _ => Region::Ntsc,
        };
        self.bus.set_region(region);
        self.cpu.load_state(&mut r);
        self.bus.load_state(&mut r)?;
        r.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ROM mínima: activa NMI y render, cuenta en $00 (bucle) y en $01 (NMI).
    fn rom_contador() -> Vec<u8> {
        let mut rom = vec![0u8; 16 + 32 * 1024 + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 2;
        rom[5] = 1;
        let code: [u8; 18] = [
            0x78, 0xA9, 0x80, 0x8D, 0x00, 0x20, 0xA9, 0x1E, 0x8D, 0x01, 0x20, 0xE6, 0x00, 0x4C, 0x0B, 0x80,
            0xE6, 0x01,
        ];
        rom[16..16 + code.len()].copy_from_slice(&code);
        rom[16 + 0x10] = 0xE6; // NMI en $8010
        rom[16 + 0x11] = 0x01;
        rom[16 + 0x12] = 0x40; // RTI
        let v = 16 + 0x7FFA;
        rom[v..v + 6].copy_from_slice(&[0x10, 0x80, 0x00, 0x80, 0x10, 0x80]);
        rom
    }

    fn frames(n: &mut Nes, k: u32) -> Vec<f32> {
        let mut audio = Vec::new();
        for _ in 0..k {
            n.run_frame();
            n.drain_audio(&mut audio);
        }
        audio
    }

    #[test]
    fn estado_guardado_es_exacto() {
        let rom = rom_contador();
        let mut a = Nes::new(&rom).unwrap();
        frames(&mut a, 5);
        let snap = a.save_state().unwrap();

        frames(&mut a, 7);
        let (pc, cycles, fb, ram) = (a.cpu.pc, a.cpu.cycles, a.framebuffer().to_vec(), a.bus.ram);
        assert!(ram[1] > 5, "el NMI debe contar");

        // Otra consola, cargar y repetir los mismos 7 cuadros.
        let mut b = Nes::new(&rom).unwrap();
        b.load_state(&snap).unwrap();
        frames(&mut b, 7);
        assert_eq!(b.cpu.pc, pc);
        assert_eq!(b.cpu.cycles, cycles);
        assert_eq!(b.framebuffer(), &fb[..]);
        assert_eq!(b.bus.ram, ram);
    }

    #[test]
    fn estado_roto_se_rechaza_y_no_daña() {
        let rom = rom_contador();
        let mut a = Nes::new(&rom).unwrap();
        frames(&mut a, 3);
        let snap = a.save_state().unwrap();
        let before = a.cpu.cycles;
        assert!(a.load_state(&snap[..snap.len() / 2]).is_err());
        assert!(a.load_state(b"basura").is_err());
        assert_eq!(a.cpu.cycles, before);
        frames(&mut a, 2); // sigue funcionando
    }

    #[test]
    fn estado_de_otro_juego_se_rechaza() {
        let rom = rom_contador();
        let mut a = Nes::new(&rom).unwrap();
        let snap = a.save_state().unwrap();
        let mut rom2 = rom.clone();
        rom2[4] = 1; // 16 KB de PRG
        rom2.truncate(16 + 16 * 1024 + 8 * 1024);
        let mut b = Nes::new(&rom2).unwrap();
        assert!(b.load_state(&snap).is_err());
        assert!(a.load_state(&snap).is_ok());
    }
}
