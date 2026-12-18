//! Lectura de archivos .nes (iNES y NES 2.0 básico) y acceso a memoria del cartucho.

use crate::mapper::{self, Mapper};
use crate::region::Region;
use emu_core::{StateReader, StateWriter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirroring {
    Horizontal,
    Vertical,
    FourScreen,
    SingleLow,
    SingleHigh,
}

struct Header {
    prg_banks: usize,
    chr_banks: usize,
    mapper_id: u16,
    mirroring: Mirroring,
    trainer: bool,
    region: Region,
}

fn parse_header(h: &[u8]) -> Result<Header, String> {
    if h.len() < 16 || &h[0..4] != b"NES\x1A" {
        return Err("El archivo no es una ROM iNES válida".into());
    }
    let nes2 = h[7] & 0x0C == 0x08;
    let mut prg_banks = h[4] as usize;
    let mut chr_banks = h[5] as usize;

    let mapper_id: u16 = if nes2 {
        let (p, c) = (h[9] & 0x0F, h[9] >> 4);
        if p == 0x0F || c == 0x0F {
            return Err("Tamaños NES 2.0 en notación exponencial no soportados".into());
        }
        prg_banks |= (p as usize) << 8;
        chr_banks |= (c as usize) << 8;
        ((h[8] & 0x0F) as u16) << 8 | (h[7] & 0xF0) as u16 | (h[6] >> 4) as u16
    } else if h[12..16].iter().any(|&b| b != 0) {
        // Dumps viejos con basura en el encabezado ("DiskDude!"): solo vale el nibble bajo.
        (h[6] >> 4) as u16
    } else {
        ((h[7] & 0xF0) | (h[6] >> 4)) as u16
    };

    let region = if nes2 {
        match h[12] & 3 {
            1 => Region::Pal,
            3 => Region::Dendy,
            _ => Region::Ntsc,
        }
    } else if h[12..16].iter().all(|&b| b == 0) && h[9] & 1 != 0 {
        Region::Pal
    } else {
        Region::Ntsc
    };

    let mirroring = if h[6] & 0x08 != 0 {
        Mirroring::FourScreen
    } else if h[6] & 0x01 != 0 {
        Mirroring::Vertical
    } else {
        Mirroring::Horizontal
    };

    Ok(Header { prg_banks, chr_banks, mapper_id, mirroring, trainer: h[6] & 0x04 != 0, region })
}

/// Datos básicos de una ROM leídos solo del encabezado de 16 bytes.
pub struct RomInfo {
    pub prg_kb: usize,
    pub chr_kb: usize,
    pub mapper_id: u16,
    pub mapper_name: Option<&'static str>,
    pub supported: bool,
    pub region: Region,
}

pub fn peek_header(h: &[u8]) -> Result<RomInfo, String> {
    let hd = parse_header(h)?;
    let mapper_name = mapper::name(hd.mapper_id);
    Ok(RomInfo {
        prg_kb: hd.prg_banks * 16,
        chr_kb: hd.chr_banks * 8,
        mapper_id: hd.mapper_id,
        mapper_name,
        supported: mapper_name.is_some() && hd.prg_banks > 0,
        region: hd.region,
    })
}

pub struct Cartridge {
    pub prg_rom: Vec<u8>,
    pub chr: Vec<u8>,
    pub chr_is_ram: bool,
    pub prg_ram: Vec<u8>,
    pub mapper_id: u16,
    pub region: Region,
    header_mirroring: Mirroring,
    mapper: Box<dyn Mapper>,
}

impl Cartridge {
    pub fn from_ines(data: &[u8]) -> Result<Self, String> {
        let h = parse_header(data)?;
        if h.prg_banks == 0 {
            return Err("La ROM no tiene PRG".into());
        }

        let mut offset = 16 + if h.trainer { 512 } else { 0 };
        let prg_size = h.prg_banks * 16 * 1024;
        let chr_size = h.chr_banks * 8 * 1024;
        if data.len() < offset + prg_size + chr_size {
            return Err("ROM truncada".into());
        }

        let prg_rom = data[offset..offset + prg_size].to_vec();
        offset += prg_size;
        let (chr, chr_is_ram) = if h.chr_banks == 0 {
            (vec![0; 8 * 1024], true)
        } else {
            (data[offset..offset + chr_size].to_vec(), false)
        };

        let mapper = mapper::create(h.mapper_id, prg_rom.len(), chr.len(), h.mirroring == Mirroring::FourScreen)?;

        Ok(Self {
            prg_rom,
            chr,
            chr_is_ram,
            prg_ram: vec![0; 8 * 1024],
            mapper_id: h.mapper_id,
            region: h.region,
            header_mirroring: h.mirroring,
            mapper,
        })
    }

    pub fn save_state(&self, w: &mut StateWriter) {
        w.u16(self.mapper_id);
        w.u32(self.prg_rom.len() as u32);
        w.bytes(&self.prg_ram);
        if self.chr_is_ram {
            w.bytes(&self.chr);
        }
        self.mapper.save(w);
    }

    pub fn load_state(&mut self, r: &mut StateReader) -> Result<(), String> {
        if r.u16() != self.mapper_id || r.u32() as usize != self.prg_rom.len() {
            return Err("Este estado guardado es de otro juego".into());
        }
        r.bytes_into(&mut self.prg_ram);
        if self.chr_is_ram {
            r.bytes_into(&mut self.chr);
        }
        self.mapper.load(r);
        Ok(())
    }

    pub fn mirroring(&self) -> Mirroring {
        self.mapper.mirroring().unwrap_or(self.header_mirroring)
    }

    pub fn mapper_name(&self) -> &'static str {
        mapper::name(self.mapper_id).unwrap_or("?")
    }

    pub fn cpu_read(&self, addr: u16) -> u8 {
        match addr {
            0x6000..=0x7FFF => self.prg_ram[(addr - 0x6000) as usize],
            0x8000..=0xFFFF => {
                let off = self.mapper.prg_rom_offset(addr);
                self.prg_rom[off % self.prg_rom.len()]
            }
            _ => 0,
        }
    }

    pub fn cpu_write(&mut self, addr: u16, val: u8) {
        match addr {
            0x6000..=0x7FFF => self.prg_ram[(addr - 0x6000) as usize] = val,
            0x8000..=0xFFFF => self.mapper.cpu_write(addr, val),
            _ => {}
        }
    }

    pub fn ppu_read(&self, addr: u16) -> u8 {
        let off = self.mapper.chr_offset(addr);
        self.chr[off % self.chr.len()]
    }

    pub fn ppu_write(&mut self, addr: u16, val: u8) {
        if self.chr_is_ram {
            let off = self.mapper.chr_offset(addr);
            let len = self.chr.len();
            self.chr[off % len] = val;
        }
    }

    /// La PPU llamará esto una vez por línea visible (reloj del IRQ de MMC3).
    pub fn clock_scanline(&mut self) {
        self.mapper.scanline();
    }

    pub fn irq_pending(&self) -> bool {
        self.mapper.irq_pending()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom_con_mapper(mapper: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 16 + 32 * 1024 + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1A");
        rom[4] = 2;
        rom[5] = 1;
        rom[6] = mapper << 4;
        rom
    }

    #[test]
    fn rechaza_archivo_invalido() {
        assert!(Cartridge::from_ines(b"hola mundo, no soy una rom").is_err());
    }

    #[test]
    fn acepta_mapper_4_y_rechaza_desconocidos() {
        assert!(Cartridge::from_ines(&rom_con_mapper(4)).is_ok());
        assert!(Cartridge::from_ines(&rom_con_mapper(1)).is_ok());
        assert!(Cartridge::from_ines(&rom_con_mapper(5)).is_err());
    }

    #[test]
    fn ignora_basura_en_encabezado_viejo() {
        let mut rom = rom_con_mapper(1);
        rom[7] = 0x44; // "DiskDude!"
        rom[8..16].copy_from_slice(b"iskDude!");
        assert_eq!(peek_header(&rom).unwrap().mapper_id, 1);
    }
}
