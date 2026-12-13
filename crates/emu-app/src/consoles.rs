//! Registro de consolas. Para agregar una nueva: una entrada aquí + su crate núcleo.

use std::{fs::File, io::Read, path::Path};

pub struct ConsoleInfo {
    pub id: &'static str,
    pub short: &'static str,
    pub name: &'static str,
    pub tagline: &'static str,
    pub extensions: &'static [&'static str],
    pub available: bool,
}

pub const CONSOLES: &[ConsoleInfo] = &[
    ConsoleInfo { id: "nes", short: "NES", name: "Nintendo Entertainment System", tagline: "1983 · 8 bits", extensions: &["nes"], available: true },
    ConsoleInfo { id: "gb", short: "GB", name: "Game Boy / Game Boy Color", tagline: "1989 · portátil", extensions: &["gb", "gbc"], available: false },
    ConsoleInfo { id: "snes", short: "SNES", name: "Super Nintendo", tagline: "1990 · 16 bits", extensions: &["sfc", "smc"], available: false },
    ConsoleInfo { id: "n64", short: "N64", name: "Nintendo 64", tagline: "1996 · 64 bits", extensions: &["z64", "n64", "v64"], available: false },
    ConsoleInfo { id: "gba", short: "GBA", name: "Game Boy Advance", tagline: "2001 · portátil", extensions: &["gba"], available: false },
    ConsoleInfo { id: "gamecube", short: "GC", name: "Nintendo GameCube", tagline: "2001 · discos", extensions: &["gcm"], available: false },
    ConsoleInfo { id: "nds", short: "NDS", name: "Nintendo DS", tagline: "2004 · doble pantalla", extensions: &["nds"], available: false },
    ConsoleInfo { id: "wii", short: "Wii", name: "Nintendo Wii", tagline: "2006 · discos", extensions: &["wbfs"], available: false },
];

pub fn find(id: &str) -> Option<&'static ConsoleInfo> {
    CONSOLES.iter().find(|c| c.id == id)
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
