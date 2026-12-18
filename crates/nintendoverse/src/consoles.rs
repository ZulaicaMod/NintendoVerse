//! Registro de consolas. Un emulador está DISPONIBLE solo si tiene un núcleo
//! (`factory`); si no, la interfaz lo marca como PRÓXIMAMENTE.
//! Para activar una consola nueva: escribir su núcleo y completar `core_name` + `factory`.

use std::{fs::File, io::Read, path::Path};

use emu_core::Console;
use nes_core::Nes;
use snes_core::Snes;

/// Crea una consola lista para jugar a partir de los bytes de la ROM.
pub type CoreFactory = fn(&[u8]) -> Result<Box<dyn Console>, String>;

type Rgb = (u8, u8, u8);

pub struct ConsoleInfo {
    pub id: &'static str,
    pub short: &'static str,
    pub name: &'static str,
    pub maker: &'static str,
    pub tagline: &'static str,
    pub year: &'static str,
    pub cpu: &'static str,
    pub video: &'static str,
    pub description: &'static str,
    pub extensions: &'static [&'static str],
    pub models: &'static [&'static str],
    pub features: &'static [&'static str],
    pub colors: (Rgb, Rgb),
    pub core_name: Option<&'static str>,
    pub factory: Option<CoreFactory>,
}

impl ConsoleInfo {
    pub fn available(&self) -> bool {
        self.factory.is_some()
    }

    /// Extensiones que acepta (los .iso de GameCube/Wii se distinguen por su cabecera).
    pub fn formats(&self) -> Vec<&'static str> {
        let mut v = self.extensions.to_vec();
        if matches!(self.id, "gamecube" | "wii") {
            v.push("iso");
        }
        v
    }
}

fn nes_factory(data: &[u8]) -> Result<Box<dyn Console>, String> {
    Ok(Box::new(Nes::new(data)?))
}

fn snes_factory(data: &[u8]) -> Result<Box<dyn Console>, String> {
    Ok(Box::new(Snes::new(data)?))
}

pub const CONSOLES: &[ConsoleInfo] = &[
    ConsoleInfo {
        id: "nes", short: "NES", name: "Nintendo Entertainment System", maker: "Nintendo",
        tagline: "8 bits", year: "1983 (Japón) · 1985 (América)",
        cpu: "Ricoh 2A03 (6502 a 1,79 MHz)", video: "PPU 2C02 · 256×240",
        description: "La consola que devolvió los videojuegos a la sala de estar. Emulación de CPU, PPU y APU con los modelos NTSC, PAL y Dendy.",
        extensions: &["nes"],
        models: &["NTSC", "PAL", "Dendy"],
        features: &["Audio completo (APU)", "NTSC · PAL · Dendy", "Mappers 0, 1, 2, 3, 4, 7, 11, 66, 71", "Teclado y gamepad"],
        colors: ((0xE6, 0x00, 0x12), (0x6B, 0x00, 0x09)),
        core_name: Some("nes-core"), factory: Some(nes_factory),
    },
    ConsoleInfo {
        id: "gb", short: "GB", name: "Game Boy / Game Boy Color", maker: "Nintendo",
        tagline: "Portátil", year: "1989 · 1998",
        cpu: "Sharp LR35902 (4,19 MHz)", video: "LCD 160×144",
        description: "La portátil más vendida de su época, con su versión a color.",
        extensions: &["gb", "gbc"], models: &[], features: &[],
        colors: ((0x8B, 0xAC, 0x0F), (0x30, 0x62, 0x30)),
        core_name: None, factory: None,
    },
    ConsoleInfo {
        id: "snes", short: "SNES", name: "Super Nintendo", maker: "Nintendo",
        tagline: "16 bits", year: "1990 (Japón) · 1991 (América)",
        cpu: "Ricoh 5A22 (65816)", video: "PPU1 + PPU2 · 256×224 (NTSC) / 239 (PAL)",
        description: "Modo 7, sonido de 8 canales y una de las mejores bibliotecas de la historia. Emulador en BETA: ya corren la CPU, el video, el sonido y los controles; aún faltan chips especiales y algunos modos de video.",
        extensions: &["sfc", "smc"],
        models: &["NTSC", "PAL"],
        features: &["CPU 65816 completa · DMA y HDMA", "Video: modos 0–4 y 7, sprites, ventanas, mathcolor", "Audio: SPC700 + DSP de 8 voces (BRR, ADSR, eco), estéreo 32 kHz", "8 estados guardados por juego"],
        colors: ((0x8D, 0x6E, 0xC9), (0x3B, 0x2A, 0x6B)),
        core_name: Some("snes-core"), factory: Some(snes_factory),
    },
    ConsoleInfo {
        id: "n64", short: "N64", name: "Nintendo 64", maker: "Nintendo",
        tagline: "64 bits", year: "1996",
        cpu: "NEC VR4300 (MIPS, 93,75 MHz)", video: "RCP: RSP + RDP",
        description: "El salto a las 3D con cartuchos y cuatro puertos de control.",
        extensions: &["z64", "n64", "v64"], models: &[], features: &[],
        colors: ((0x1F, 0xA3, 0x5B), (0x0B, 0x4A, 0x2A)),
        core_name: None, factory: None,
    },
    ConsoleInfo {
        id: "gba", short: "GBA", name: "Game Boy Advance", maker: "Nintendo",
        tagline: "Portátil de 32 bits", year: "2001",
        cpu: "ARM7TDMI (16,8 MHz)", video: "LCD 240×160",
        description: "Una portátil de 32 bits con juegos de SNES y títulos propios.",
        extensions: &["gba"], models: &[], features: &[],
        colors: ((0x5B, 0x4B, 0xD6), (0x23, 0x1B, 0x73)),
        core_name: None, factory: None,
    },
    ConsoleInfo {
        id: "gamecube", short: "GC", name: "Nintendo GameCube", maker: "Nintendo",
        tagline: "Discos de 8 cm", year: "2001",
        cpu: "IBM Gekko (PowerPC, 485 MHz)", video: "ATI Flipper",
        description: "La consola cúbica con discos miniDVD y control de cuatro puertos.",
        extensions: &["gcm"], models: &[], features: &[],
        colors: ((0x6A, 0x5A, 0xCD), (0x2A, 0x20, 0x60)),
        core_name: None, factory: None,
    },
    ConsoleInfo {
        id: "nds", short: "NDS", name: "Nintendo DS", maker: "Nintendo",
        tagline: "Doble pantalla", year: "2004",
        cpu: "ARM946E-S + ARM7TDMI", video: "Dos pantallas 256×192",
        description: "Doble pantalla, una táctil, y una biblioteca enorme.",
        extensions: &["nds"], models: &[], features: &[],
        colors: ((0x9A, 0xA0, 0xA6), (0x40, 0x44, 0x4A)),
        core_name: None, factory: None,
    },
    ConsoleInfo {
        id: "wii", short: "Wii", name: "Nintendo Wii", maker: "Nintendo",
        tagline: "Control por movimiento", year: "2006",
        cpu: "IBM Broadway (PowerPC, 729 MHz)", video: "ATI Hollywood",
        description: "El control por movimiento llevó los videojuegos a toda la familia.",
        extensions: &["wbfs"], models: &[], features: &[],
        colors: ((0x35, 0xB8, 0xE8), (0x0D, 0x55, 0x75)),
        core_name: None, factory: None,
    },
];

pub fn find(id: &str) -> Option<&'static ConsoleInfo> {
    CONSOLES.iter().find(|c| c.id == id)
}

/// Todas las extensiones que la aplicación sabe clasificar (para el selector de archivos).
pub fn all_formats() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = CONSOLES.iter().flat_map(|c| c.extensions.iter().copied()).collect();
    v.push("iso");
    v.sort_unstable();
    v.dedup();
    v
}

/// ¿Esta consola acepta archivos con esta extensión?
pub fn accepts(console: &ConsoleInfo, ext: &str) -> bool {
    console.extensions.contains(&ext) || (ext == "iso" && matches!(console.id, "gamecube" | "wii"))
}

/// Detecta la consola de un archivo por extensión (y por cabecera si es .iso).
pub fn detect(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext == "iso" {
        return sniff_iso(path);
    }
    CONSOLES.iter().find(|c| c.extensions.contains(&ext.as_str())).map(|c| c.id)
}

/// Los discos de GameCube y Wii llevan un número mágico en su cabecera.
fn sniff_iso(path: &Path) -> Option<&'static str> {
    let mut hdr = [0u8; 0x20];
    File::open(path).ok()?.read_exact(&mut hdr).ok()?;
    if hdr[0x1C..0x20] == [0xC2, 0x33, 0x9F, 0x3D] {
        Some("gamecube")
    } else if hdr[0x18..0x1C] == [0x5D, 0x1C, 0x9E, 0xA3] {
        Some("wii")
    } else {
        None
    }
}
