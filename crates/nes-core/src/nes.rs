use emu_core::{Button, Console, Variant};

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
}
