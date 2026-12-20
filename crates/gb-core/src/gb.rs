//! La consola completa: CPU + bus, y la implementación de `emu_core::Console`.

use emu_core::{Button, Console, StateReader, StateWriter, Variant};

use crate::apu::SAMPLE_RATE;
use crate::bus::Bus;
use crate::cartridge::{Cartridge, CgbSupport, RomInfo};
use crate::cpu::Cpu;
use crate::ppu::{HEIGHT, WIDTH};

const DOTS_PER_FRAME: u32 = 70_224;
const CPU_HZ: f64 = 4_194_304.0;

static VARIANTS: [Variant; 3] = [
    Variant { id: "gbc", name: "Game Boy Color · a color (juegos GB y GBC)" },
    Variant { id: "dmg", name: "Game Boy · clásica (pantalla verde)" },
    Variant { id: "pocket", name: "Game Boy Pocket · gris" },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// Game Boy original: pantalla verdosa.
    Dmg,
    /// Game Boy Pocket: tonos grises.
    Pocket,
    /// Game Boy Color: color real en los juegos que lo usan.
    Color,
}

impl Model {
    pub fn id(self) -> &'static str {
        match self {
            Model::Dmg => "dmg",
            Model::Pocket => "pocket",
            Model::Color => "gbc",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "dmg" => Some(Model::Dmg),
            "pocket" => Some(Model::Pocket),
            "gbc" => Some(Model::Color),
            _ => None,
        }
    }

    fn shades(self) -> [u32; 4] {
        match self {
            Model::Dmg => [0xE0F8D0, 0x88C070, 0x346856, 0x081820],
            Model::Pocket => [0xC4CFA1, 0x8B956D, 0x4D533C, 0x1F1F1F],
            // GBC ejecutando un juego monocromo: grises neutros
            Model::Color => [0xFFFFFF, 0xAAAAAA, 0x555555, 0x000000],
        }
    }
}

pub struct GameBoy {
    cpu: Cpu,
    bus: Bus,
    model: Model,
}

impl GameBoy {
    /// El modelo se elige solo: a color si el cartucho lo soporta, clásica si no.
    pub fn new(rom: &[u8]) -> Result<Self, String> {
        let cart = Cartridge::new(rom)?;
        let model = if cart.info.cgb == CgbSupport::No { Model::Dmg } else { Model::Color };
        Ok(Self::build(cart, model))
    }

    pub fn with_model(rom: &[u8], model: Model) -> Result<Self, String> {
        Ok(Self::build(Cartridge::new(rom)?, model))
    }

    fn build(cart: Cartridge, model: Model) -> Self {
        let color = model == Model::Color && cart.info.cgb != CgbSupport::No;
        let cpu = Cpu::new(model == Model::Color);
        let bus = Bus::new(cart, color, model.shades());
        Self { cpu, bus, model }
    }

    pub fn model(&self) -> Model {
        self.model
    }

    pub fn info(&self) -> &RomInfo {
        &self.bus.cart.info
    }

    /// ¿Se está dibujando a color?
    pub fn is_color(&self) -> bool {
        self.bus.cgb
    }

    /// Bytes enviados por el puerto serie (las ROMs de prueba escriben ahí su resultado).
    pub fn serial_output(&self) -> &[u8] {
        &self.bus.serial_out
    }

    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    /// Reconstruye la consola conservando la RAM de batería.
    fn rebuild(&mut self, model: Model) {
        let battery = self.bus.cart.battery_data();
        let mut cart = Cartridge::new(&self.bus.cart.rom).expect("la ROM ya era válida");
        cart.load_battery(&battery);
        *self = Self::build(cart, model);
    }

    fn header_id(&self) -> (u8, u16) {
        let rom = &self.bus.cart.rom;
        (rom[0x14D], (rom[0x14E] as u16) << 8 | rom[0x14F] as u16)
    }
}

impl Console for GameBoy {
    fn name(&self) -> &'static str {
        "Game Boy"
    }

    fn resolution(&self) -> (usize, usize) {
        (WIDTH, HEIGHT)
    }

    fn fps(&self) -> f64 {
        CPU_HZ / DOTS_PER_FRAME as f64
    }

    fn reset(&mut self) {
        let m = self.model;
        self.rebuild(m);
    }

    fn run_frame(&mut self) {
        let budget = if self.bus.double_speed { DOTS_PER_FRAME * 2 } else { DOTS_PER_FRAME };
        let mut elapsed = 0u32;
        loop {
            let t = self.cpu.step(&mut self.bus);
            self.bus.tick(t);
            elapsed += t;
            if self.bus.ppu.frame_ready {
                self.bus.ppu.frame_ready = false;
                break;
            }
            // Con la pantalla apagada no hay VBlank: se entrega un cuadro cada 70 224 puntos.
            if elapsed >= budget && !self.bus.ppu.lcd_on() {
                break;
            }
            if elapsed >= budget * 2 {
                break;
            }
        }
    }

    fn framebuffer(&self) -> &[u32] {
        &self.bus.ppu.framebuffer
    }

    fn set_button(&mut self, player: usize, button: Button, pressed: bool) {
        if player != 0 {
            return;
        }
        let bit = match button {
            Button::Right => 0x01,
            Button::Left => 0x02,
            Button::Up => 0x04,
            Button::Down => 0x08,
            Button::A => 0x10,
            Button::B => 0x20,
            Button::Select => 0x40,
            Button::Start => 0x80,
            _ => return,
        };
        self.bus.set_pad_bit(bit, pressed);
    }

    fn audio_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn audio_channels(&self) -> usize {
        2
    }

    fn drain_audio(&mut self, out: &mut Vec<f32>) {
        out.extend(self.bus.apu.samples.drain(..));
    }

    fn variants(&self) -> &'static [Variant] {
        &VARIANTS
    }

    fn variant(&self) -> &'static str {
        self.model.id()
    }

    fn set_variant(&mut self, id: &str) -> bool {
        match Model::from_id(id) {
            Some(m) => {
                self.rebuild(m);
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
        w.bytes(b"GB01");
        let (hc, gc) = self.header_id();
        w.u8(hc);
        w.u16(gc);
        w.u8(match self.model {
            Model::Dmg => 0,
            Model::Pocket => 1,
            Model::Color => 2,
        });
        self.cpu.save_state(&mut w);
        self.bus.save_state(&mut w);
        Some(w.into_inner())
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let mut r = StateReader::new(data);
        if r.bytes_vec(8) != b"GB01" {
            return Err("Este estado guardado no es de Game Boy".into());
        }
        let (hc, gc) = (r.u8(), r.u16());
        if (hc, gc) != self.header_id() {
            return Err("Este estado guardado es de otro juego".into());
        }
        let model = match r.u8() {
            0 => Model::Dmg,
            1 => Model::Pocket,
            2 => Model::Color,
            _ => return Err("Estado guardado dañado".into()),
        };
        // Se prueba sobre una copia: si falla, la consola actual queda intacta.
        let mut trial = Self::build(
            {
                let mut c = Cartridge::new(&self.bus.cart.rom).map_err(|e| e.to_string())?;
                c.load_battery(&self.bus.cart.battery_data());
                c
            },
            model,
        );
        trial.cpu.load_state(&mut r);
        trial.bus.load_state(&mut r);
        r.finish()?;
        *self = trial;
        Ok(())
    }

    fn battery_data(&self) -> Option<Vec<u8>> {
        self.bus.cart.has_battery().then(|| self.bus.cart.battery_data())
    }

    fn load_battery(&mut self, data: &[u8]) {
        self.bus.cart.load_battery(data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ROM mínima de 32 KB: cuenta sin parar en $C000 (WRAM).
    fn rom_contador() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x100..0x103].copy_from_slice(&[0xC3, 0x50, 0x01]); // JP $0150
        rom[0x104..0x108].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66]);
        rom[0x134..0x13A].copy_from_slice(b"CUENTA");
        let code = [0x21, 0x00, 0xC0, 0x34, 0x18, 0xFD]; // LD HL,$C000 · INC (HL) · JR -3
        rom[0x150..0x150 + code.len()].copy_from_slice(&code);
        rom[0x14D] = rom[0x134..=0x14C].iter().fold(0u8, |a, &b| a.wrapping_sub(b).wrapping_sub(1));
        rom
    }

    fn frames(g: &mut GameBoy, n: u32) -> usize {
        let mut audio = Vec::new();
        for _ in 0..n {
            g.run_frame();
            g.drain_audio(&mut audio);
        }
        audio.len()
    }

    #[test]
    fn corre_y_genera_audio_estereo_a_ritmo_real() {
        let mut g = GameBoy::new(&rom_contador()).unwrap();
        assert!(g.info().checksum_ok);
        let n = frames(&mut g, 60);
        // 48 000 muestras/s × 2 canales durante 60 cuadros (≈ 1,005 s)
        let esperado = (60.0 / g.fps() * 48_000.0 * 2.0) as usize;
        // el primer cuadro es más corto (la PPU arranca en la línea 0): ~104 valores de diferencia
        assert!(n.abs_diff(esperado) < 300, "{n} vs {esperado}");
        assert!(g.bus.read(0xC000) != 0 || g.cpu.cycles > 1_000_000);
    }

    #[test]
    fn cuadros_de_70224_ciclos() {
        let mut g = GameBoy::new(&rom_contador()).unwrap();
        frames(&mut g, 2);
        let c0 = g.cpu.cycles;
        frames(&mut g, 10);
        let por_cuadro = (g.cpu.cycles - c0) as f64 / 10.0;
        assert!((por_cuadro - 70224.0).abs() < 30.0, "{por_cuadro}");
    }

    #[test]
    fn estado_guardado_es_exacto() {
        let rom = rom_contador();
        let mut a = GameBoy::new(&rom).unwrap();
        frames(&mut a, 5);
        let snap = a.save_state().unwrap();
        frames(&mut a, 7);
        let (pc, cycles, fb, wram) = (a.cpu.pc, a.cpu.cycles, a.framebuffer().to_vec(), a.bus.read(0xC000));

        let mut b = GameBoy::new(&rom).unwrap();
        b.load_state(&snap).unwrap();
        frames(&mut b, 7);
        assert_eq!(b.cpu.pc, pc);
        assert_eq!(b.cpu.cycles, cycles);
        assert_eq!(b.bus.read(0xC000), wram);
        assert_eq!(b.framebuffer(), &fb[..]);
    }

    #[test]
    fn estado_roto_o_de_otro_juego_se_rechaza() {
        let rom = rom_contador();
        let mut a = GameBoy::new(&rom).unwrap();
        frames(&mut a, 3);
        let snap = a.save_state().unwrap();
        let before = a.cpu.cycles;
        assert!(a.load_state(&snap[..snap.len() / 2]).is_err());
        assert!(a.load_state(b"basura").is_err());
        assert_eq!(a.cpu.cycles, before, "un estado roto no debe tocar la consola");
        frames(&mut a, 2);

        let mut otra = rom.clone();
        otra[0x14F] ^= 0xFF; // otra suma de control global = otro juego
        let mut b = GameBoy::new(&otra).unwrap();
        assert!(b.load_state(&snap).is_err());
        assert!(a.load_state(&snap).is_ok());
    }

    #[test]
    fn cambiar_de_modelo_conserva_la_pila() {
        let mut rom = rom_contador();
        rom[0x147] = 0x03; // MBC1 + RAM + pila
        rom[0x149] = 0x02; // 8 KB
        rom[0x14D] = rom[0x134..=0x14C].iter().fold(0u8, |a, &b| a.wrapping_sub(b).wrapping_sub(1));
        let mut g = GameBoy::new(&rom).unwrap();
        g.bus.write(0x0000, 0x0A);
        g.bus.write(0xA000, 0x42);
        assert!(g.set_variant("pocket"));
        assert_eq!(g.variant(), "pocket");
        assert_eq!(g.bus.cart.read_ram(0xA000), 0xFF); // RAM desactivada tras reiniciar: lee 0xFF
        g.bus.write(0x0000, 0x0A);
        assert_eq!(g.bus.read(0xA000), 0x42);
        let sav = g.battery_data().unwrap();
        let mut h = GameBoy::new(&rom).unwrap();
        h.load_battery(&sav);
        h.bus.write(0x0000, 0x0A);
        assert_eq!(h.bus.read(0xA000), 0x42);
        assert!(!g.set_variant("inexistente"));
    }

    #[test]
    fn el_modelo_se_elige_por_el_cartucho() {
        let mut rom = rom_contador();
        assert_eq!(GameBoy::new(&rom).unwrap().model(), Model::Dmg);
        rom[0x143] = 0x80;
        let g = GameBoy::new(&rom).unwrap();
        assert_eq!(g.model(), Model::Color);
        assert!(g.is_color());
        let g = GameBoy::with_model(&rom, Model::Dmg).unwrap();
        assert!(!g.is_color());
    }

    #[test]
    fn botones_y_registro_del_mando() {
        let mut g = GameBoy::new(&rom_contador()).unwrap();
        g.bus.write(0xFF00, 0x20); // selecciona la cruceta
        assert_eq!(g.bus.read(0xFF00) & 0x0F, 0x0F);
        g.set_button(0, Button::Right, true);
        g.set_button(0, Button::Down, true);
        assert_eq!(g.bus.read(0xFF00) & 0x0F, 0b0110);
        g.bus.write(0xFF00, 0x10); // selecciona A/B/Select/Start
        g.set_button(0, Button::Start, true);
        assert_eq!(g.bus.read(0xFF00) & 0x0F, 0b0111);
        assert!(g.bus.iflag & 0x10 != 0, "debe pedir la interrupción del mando");
    }
}
