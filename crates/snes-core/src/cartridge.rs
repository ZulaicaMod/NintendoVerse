//! Cartucho de SNES: detección de la cabecera (LoROM / HiROM), cabecera de copiadora
//! de 512 bytes, región, SRAM y traducción de direcciones del bus (banco, offset).

use emu_core::{StateReader, StateWriter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapping {
    LoRom,
    HiRom,
}

impl Mapping {
    pub fn label(self) -> &'static str {
        match self {
            Mapping::LoRom => "LoROM",
            Mapping::HiRom => "HiROM",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Ntsc,
    Pal,
}

impl Region {
    pub fn id(self) -> &'static str {
        match self {
            Region::Ntsc => "ntsc",
            Region::Pal => "pal",
        }
    }
    pub fn from_id(id: &str) -> Option<Region> {
        match id {
            "ntsc" => Some(Region::Ntsc),
            "pal" => Some(Region::Pal),
            _ => None,
        }
    }
    pub fn short(self) -> &'static str {
        match self {
            Region::Ntsc => "NTSC",
            Region::Pal => "PAL",
        }
    }
}

/// Datos de la cabecera, sin cargar toda la ROM (para listar juegos).
#[derive(Clone, Debug)]
pub struct RomInfo {
    pub title: String,
    pub mapping: Mapping,
    pub region: Region,
    pub rom_kb: usize,
    pub sram_kb: usize,
    pub checksum_ok: bool,
}

pub const HEADER_LO: usize = 0x7FC0;
pub const HEADER_HI: usize = 0xFFC0;
const HEADER_LEN: usize = 0x40;

/// Bytes de copiadora (SMC) que hay que saltar al inicio del archivo.
pub fn copier_header(file_len: usize) -> usize {
    if file_len % 1024 == 512 { 512 } else { 0 }
}

fn le16(h: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([h[at], h[at + 1]])
}

/// Puntaje de una cabecera candidata: más alto = más parecida a una real.
fn score(h: &[u8], want: Mapping, rom_len: usize) -> i32 {
    if h.len() < HEADER_LEN {
        return -100;
    }
    let mut sc = 0;
    if le16(h, 0x1C) ^ le16(h, 0x1E) == 0xFFFF {
        sc += 4;
    }
    let map = h[0x15];
    if map & 0x0F == if want == Mapping::LoRom { 0 } else { 1 } {
        sc += 2;
    }
    if map & 0xE0 == 0x20 {
        sc += 1;
    }
    if le16(h, 0x3C) >= 0x8000 {
        sc += 2;
    } else {
        sc -= 4;
    }
    let printable = h[0..21].iter().filter(|&&b| (0x20..0x7F).contains(&b)).count();
    if printable >= 19 {
        sc += 1;
    }
    let size_exp = h[0x17];
    if (7..=14).contains(&size_exp) && (1usize << size_exp) * 1024 <= rom_len * 2 {
        sc += 1;
    }
    sc
}

fn parse_info(h: &[u8], mapping: Mapping, rom_len: usize) -> RomInfo {
    let title: String = h[0..21]
        .iter()
        .map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { ' ' })
        .collect::<String>()
        .trim()
        .to_string();
    let sram_exp = h[0x18];
    let sram_kb = if sram_exp == 0 || sram_exp > 7 { 0 } else { 1usize << sram_exp };
    let region = match h[0x19] {
        0x02..=0x0C | 0x11 => Region::Pal,
        _ => Region::Ntsc,
    };
    RomInfo {
        title,
        mapping,
        region,
        rom_kb: rom_len / 1024,
        sram_kb,
        checksum_ok: le16(h, 0x1C) ^ le16(h, 0x1E) == 0xFFFF,
    }
}

/// `lo` y `hi` son los 64 bytes de cabecera leídos en $7FC0 y $FFC0 (sin contar la cabecera de copiadora).
pub fn peek(lo: &[u8], hi: &[u8], file_len: usize) -> Result<RomInfo, String> {
    let rom_len = file_len - copier_header(file_len).min(file_len);
    if rom_len < 0x8000 {
        return Err("ROM demasiado pequeña para ser de SNES".into());
    }
    let (sl, sh) = (score(lo, Mapping::LoRom, rom_len), score(hi, Mapping::HiRom, rom_len));
    if sl.max(sh) < 3 {
        return Err("No se reconoce la cabecera de SNES".into());
    }
    Ok(if sh > sl { parse_info(hi, Mapping::HiRom, rom_len) } else { parse_info(lo, Mapping::LoRom, rom_len) })
}

pub struct Cartridge {
    pub rom: Vec<u8>,
    pub sram: Vec<u8>,
    pub info: RomInfo,
}

impl Cartridge {
    pub fn new(data: &[u8]) -> Result<Self, String> {
        let rom = data[copier_header(data.len()).min(data.len())..].to_vec();
        if rom.len() < 0x8000 {
            return Err("ROM demasiado pequeña para ser de SNES".into());
        }
        let window = |at: usize| rom.get(at..at + HEADER_LEN).unwrap_or(&[]).to_vec();
        let info = peek(&window(HEADER_LO), &window(HEADER_HI), data.len())?;
        let sram = vec![0; info.sram_kb * 1024];
        Ok(Self { rom, sram, info })
    }

    pub fn mapping(&self) -> Mapping {
        self.info.mapping
    }

    /// Lectura en el bus de la cartucho. `None` = nada conectado (bus abierto).
    pub fn read(&self, bank: u8, addr: u16) -> Option<u8> {
        match self.info.mapping {
            Mapping::LoRom => match bank {
                0x70..=0x7D | 0xF0..=0xFF if addr < 0x8000 && !self.sram.is_empty() => {
                    Some(self.sram[((bank as usize & 0x0F) * 0x8000 + addr as usize) % self.sram.len()])
                }
                0x00..=0x3F | 0x80..=0xBF if addr < 0x8000 => None,
                0x70..=0x7D | 0xF0..=0xFF if addr < 0x8000 => None,
                _ => Some(self.rom[((bank as usize & 0x7F) * 0x8000 + (addr as usize & 0x7FFF)) % self.rom.len()]),
            },
            Mapping::HiRom => match bank {
                0x20..=0x3F | 0xA0..=0xBF if (0x6000..0x8000).contains(&addr) => {
                    if self.sram.is_empty() {
                        None
                    } else {
                        Some(self.sram[((bank as usize & 0x1F) * 0x2000 + (addr as usize - 0x6000)) % self.sram.len()])
                    }
                }
                0x00..=0x3F | 0x80..=0xBF if addr < 0x8000 => None,
                _ => Some(self.rom[((bank as usize & 0x3F) << 16 | addr as usize) % self.rom.len()]),
            },
        }
    }

    pub fn write(&mut self, bank: u8, addr: u16, val: u8) {
        if self.sram.is_empty() {
            return;
        }
        let len = self.sram.len();
        match self.info.mapping {
            Mapping::LoRom => {
                if matches!(bank, 0x70..=0x7D | 0xF0..=0xFF) && addr < 0x8000 {
                    self.sram[((bank as usize & 0x0F) * 0x8000 + addr as usize) % len] = val;
                }
            }
            Mapping::HiRom => {
                if matches!(bank, 0x20..=0x3F | 0xA0..=0xBF) && (0x6000..0x8000).contains(&addr) {
                    self.sram[((bank as usize & 0x1F) * 0x2000 + (addr as usize - 0x6000)) % len] = val;
                }
            }
        }
    }

    pub fn save_state(&self, w: &mut StateWriter) {
        w.u32(self.rom.len() as u32);
        w.bytes(&self.sram);
    }

    pub fn load_state(&mut self, r: &mut StateReader) -> Result<(), String> {
        if r.u32() as usize != self.rom.len() {
            return Err("Este estado guardado es de otro juego".into());
        }
        r.bytes_into(&mut self.sram);
        Ok(())
    }
}

#[cfg(test)]
pub fn test_rom(mapping: Mapping, size: usize, title: &str) -> Vec<u8> {
    let mut rom = vec![0u8; size];
    let base = if mapping == Mapping::LoRom { HEADER_LO } else { HEADER_HI };
    let h = &mut rom[base..base + HEADER_LEN];
    for (i, b) in format!("{title:<21}").bytes().take(21).enumerate() {
        h[i] = b;
    }
    h[0x15] = if mapping == Mapping::LoRom { 0x20 } else { 0x21 };
    h[0x17] = 9; // 512 KB
    h[0x18] = 3; // 8 KB de SRAM
    h[0x19] = 1;
    h[0x1C..0x1E].copy_from_slice(&0x0000u16.to_le_bytes());
    h[0x1E..0x20].copy_from_slice(&0xFFFFu16.to_le_bytes());
    h[0x3C..0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
    rom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecta_lorom_y_hirom() {
        let lo = Cartridge::new(&test_rom(Mapping::LoRom, 0x80000, "PRUEBA LO")).unwrap();
        assert_eq!(lo.mapping(), Mapping::LoRom);
        assert_eq!(lo.info.title, "PRUEBA LO");
        assert_eq!(lo.info.sram_kb, 8);
        assert!(lo.info.checksum_ok);
        let hi = Cartridge::new(&test_rom(Mapping::HiRom, 0x80000, "PRUEBA HI")).unwrap();
        assert_eq!(hi.mapping(), Mapping::HiRom);
    }

    #[test]
    fn cabecera_de_copiadora_se_salta() {
        let mut data = vec![0u8; 512];
        data.extend(test_rom(Mapping::LoRom, 0x80000, "CON SMC"));
        let c = Cartridge::new(&data).unwrap();
        assert_eq!(c.info.title, "CON SMC");
        assert_eq!(c.rom.len(), 0x80000);
    }

    #[test]
    fn region_pal_por_pais() {
        let mut rom = test_rom(Mapping::LoRom, 0x80000, "EURO");
        rom[HEADER_LO + 0x19] = 2;
        assert_eq!(Cartridge::new(&rom).unwrap().info.region, Region::Pal);
    }

    #[test]
    fn rechaza_basura() {
        assert!(Cartridge::new(&vec![0xAB; 100]).is_err());
        assert!(Cartridge::new(&vec![0u8; 0x10000]).is_err());
    }

    #[test]
    fn mapa_lorom() {
        let mut rom = test_rom(Mapping::LoRom, 0x80000, "MAPA");
        rom[0x0000] = 0x11; // banco 00 $8000
        rom[0x8000] = 0x22; // banco 01 $8000
        let mut c = Cartridge::new(&rom).unwrap();
        assert_eq!(c.read(0x00, 0x8000), Some(0x11));
        assert_eq!(c.read(0x80, 0x8000), Some(0x11));
        assert_eq!(c.read(0x01, 0x8000), Some(0x22));
        assert_eq!(c.read(0x00, 0x1234), None);
        c.write(0x70, 0x0010, 0x5A);
        assert_eq!(c.read(0x70, 0x0010), Some(0x5A));
        assert_eq!(c.read(0xF0, 0x0010), Some(0x5A));
    }

    #[test]
    fn mapa_hirom() {
        let mut rom = test_rom(Mapping::HiRom, 0x80000, "MAPA");
        rom[0x0000] = 0x33; // banco C0 $0000
        rom[0x1_0005] = 0x44; // banco C1 $0005
        rom[0x1_8005] = 0x55; // banco 01 $8005 (HiROM: offset $18005)
        let mut c = Cartridge::new(&rom).unwrap();
        assert_eq!(c.read(0xC0, 0x0000), Some(0x33));
        assert_eq!(c.read(0x40, 0x0000), Some(0x33));
        assert_eq!(c.read(0xC1, 0x0005), Some(0x44));
        assert_eq!(c.read(0x01, 0x8005), Some(0x55));
        assert_eq!(c.read(0xC1, 0x8005), Some(0x55));
        c.write(0x20, 0x6001, 0x77);
        assert_eq!(c.read(0x20, 0x6001), Some(0x77));
    }
}
