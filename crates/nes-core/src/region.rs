//! Modelos del NES y sus tiempos. La CPU 2A03 (NTSC) y la 2A07 (PAL) son el mismo
//! núcleo 6502; cambian el reloj, el reparto CPU/PPU y las tablas del APU.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// NES/Famicom de América y Japón: 2A03 + 2C02.
    Ntsc,
    /// NES de Europa/Oceanía: 2A07 + 2C07.
    Pal,
    /// Clones rusos/asiáticos (Dendy): reloj PAL-ish, 3 puntos de PPU por ciclo.
    Dendy,
}

impl Region {
    pub fn id(self) -> &'static str {
        match self {
            Region::Ntsc => "ntsc",
            Region::Pal => "pal",
            Region::Dendy => "dendy",
        }
    }

    pub fn from_id(id: &str) -> Option<Region> {
        match id {
            "ntsc" => Some(Region::Ntsc),
            "pal" => Some(Region::Pal),
            "dendy" => Some(Region::Dendy),
            _ => None,
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Region::Ntsc => "NTSC",
            Region::Pal => "PAL",
            Region::Dendy => "Dendy",
        }
    }

    /// Frecuencia de la CPU en Hz.
    pub fn cpu_hz(self) -> f64 {
        match self {
            Region::Ntsc => 1_789_772.7,
            Region::Pal => 1_662_607.0,
            Region::Dendy => 1_773_447.5,
        }
    }

    pub fn fps(self) -> f64 {
        match self {
            Region::Ntsc => 60.0988,
            Region::Pal | Region::Dendy => 50.0070,
        }
    }

    /// Puntos de PPU por ciclo de CPU como fracción (numerador, denominador).
    pub fn ppu_ratio(self) -> (u32, u32) {
        match self {
            Region::Pal => (16, 5), // 3,2
            _ => (3, 1),
        }
    }

    /// Última línea de barrido (la primera es la -1, "pre-render").
    pub fn last_scanline(self) -> i16 {
        match self {
            Region::Ntsc => 260,
            _ => 310,
        }
    }

    /// Línea donde empieza el VBlank (y se dispara el NMI).
    pub fn vblank_scanline(self) -> i16 {
        match self {
            Region::Dendy => 291,
            _ => 241,
        }
    }

    /// Solo el NTSC acorta en un punto los cuadros impares.
    pub fn skips_odd_dot(self) -> bool {
        self == Region::Ntsc
    }
}
