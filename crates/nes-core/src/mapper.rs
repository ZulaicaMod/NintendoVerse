//! Mappers: la lógica de cambio de bancos que viene dentro de cada cartucho.
//! Un mapper solo traduce direcciones (CPU→PRG, PPU→CHR) y atiende sus registros;
//! los datos viven en `Cartridge`.
//!
//! Soportados: 0 NROM, 1 MMC1, 2 UxROM, 3 CNROM, 4 MMC3, 7 AxROM,
//!             11 Color Dreams, 66 GxROM, 71 Camerica.

use crate::cartridge::Mirroring;
use emu_core::{StateReader, StateWriter};

pub trait Mapper: Send {
    /// Offset dentro de `prg_rom` para una dirección CPU en $8000-$FFFF.
    fn prg_rom_offset(&self, addr: u16) -> usize;
    /// Escritura de la CPU en $8000-$FFFF (registros del mapper).
    fn cpu_write(&mut self, addr: u16, val: u8);
    /// Offset dentro de `chr` para una dirección PPU en $0000-$1FFF.
    fn chr_offset(&self, addr: u16) -> usize;
    /// Espejo controlado por el mapper (None = el de la cabecera).
    fn mirroring(&self) -> Option<Mirroring> {
        None
    }
    /// La PPU lo llama una vez por línea de barrido visible (lo usa MMC3).
    fn scanline(&mut self) {}
    fn irq_pending(&self) -> bool {
        false
    }
    /// Registros internos para el estado guardado.
    fn save(&self, _w: &mut StateWriter) {}
    fn load(&mut self, _r: &mut StateReader) {}
}

fn mir_save(w: &mut StateWriter, m: Option<Mirroring>) {
    w.u8(match m {
        None => 255,
        Some(Mirroring::Horizontal) => 0,
        Some(Mirroring::Vertical) => 1,
        Some(Mirroring::FourScreen) => 2,
        Some(Mirroring::SingleLow) => 3,
        Some(Mirroring::SingleHigh) => 4,
    });
}

fn mir_load(r: &mut StateReader) -> Option<Mirroring> {
    match r.u8() {
        0 => Some(Mirroring::Horizontal),
        1 => Some(Mirroring::Vertical),
        2 => Some(Mirroring::FourScreen),
        3 => Some(Mirroring::SingleLow),
        4 => Some(Mirroring::SingleHigh),
        _ => None,
    }
}

pub fn name(id: u16) -> Option<&'static str> {
    Some(match id {
        0 => "NROM",
        1 => "MMC1",
        2 => "UxROM",
        3 => "CNROM",
        4 => "MMC3",
        7 => "AxROM",
        11 => "Color Dreams",
        66 => "GxROM",
        71 => "Camerica",
        _ => return None,
    })
}

pub fn create(id: u16, prg_len: usize, chr_len: usize, four_screen: bool) -> Result<Box<dyn Mapper>, String> {
    let m: Box<dyn Mapper> = match id {
        0 => Box::new(Nrom),
        1 => Box::new(Mmc1::new(prg_len, chr_len)),
        2 => Box::new(Uxrom { prg_len, bank: 0 }),
        3 => Box::new(Cnrom { chr_len, bank: 0 }),
        4 => Box::new(Mmc3::new(prg_len, chr_len, four_screen)),
        7 => Box::new(Axrom { prg_len, bank: 0, high: false }),
        11 | 66 => Box::new(Latch32 { prg_len, chr_len, prg: 0, chr: 0, gxrom: id == 66 }),
        71 => Box::new(Camerica { prg_len, bank: 0, mirror: None }),
        _ => return Err(format!("Mapper {id} aún no soportado")),
    };
    Ok(m)
}

// ---------- utilidades de bancos (el módulo final lo hace Cartridge) ----------
fn banks(total: usize, size: usize) -> usize {
    (total / size).max(1)
}
fn prg16(bank: usize, prg_len: usize, addr: u16) -> usize {
    (bank % banks(prg_len, 0x4000)) * 0x4000 + (addr as usize & 0x3FFF)
}
fn prg32(bank: usize, prg_len: usize, addr: u16) -> usize {
    (bank % banks(prg_len, 0x8000)) * 0x8000 + (addr as usize & 0x7FFF)
}
fn chr8(bank: usize, chr_len: usize, addr: u16) -> usize {
    (bank % banks(chr_len, 0x2000)) * 0x2000 + (addr as usize & 0x1FFF)
}

// ---------- 0: NROM ----------
pub struct Nrom;
impl Mapper for Nrom {
    fn prg_rom_offset(&self, addr: u16) -> usize {
        addr as usize & 0x7FFF // con 16 KB, Cartridge lo repite (espejo)
    }
    fn cpu_write(&mut self, _addr: u16, _val: u8) {}
    fn chr_offset(&self, addr: u16) -> usize {
        addr as usize & 0x1FFF
    }
}

// ---------- 1: MMC1 ----------
pub struct Mmc1 {
    prg_len: usize,
    chr_len: usize,
    shift: u8,
    count: u8,
    control: u8,
    chr0: u8,
    chr1: u8,
    prg: u8,
}

impl Mmc1 {
    pub fn new(prg_len: usize, chr_len: usize) -> Self {
        Self { prg_len, chr_len, shift: 0, count: 0, control: 0x0C, chr0: 0, chr1: 0, prg: 0 }
    }
}

impl Mapper for Mmc1 {
    fn save(&self, w: &mut StateWriter) {
        for v in [self.shift, self.count, self.control, self.chr0, self.chr1, self.prg] {
            w.u8(v);
        }
    }
    fn load(&mut self, r: &mut StateReader) {
        self.shift = r.u8();
        self.count = r.u8();
        self.control = r.u8();
        self.chr0 = r.u8();
        self.chr1 = r.u8();
        self.prg = r.u8();
    }
    fn prg_rom_offset(&self, addr: u16) -> usize {
        let nb = banks(self.prg_len, 0x4000);
        let bank = (self.prg & 0x0F) as usize;
        let upper = addr >= 0xC000;
        let b = match (self.control >> 2) & 3 {
            0 | 1 => (bank & !1) + upper as usize, // 32 KB
            2 => if upper { bank } else { 0 },     // primer banco fijo
            _ => if upper { nb - 1 } else { bank }, // último banco fijo
        };
        prg16(b, self.prg_len, addr)
    }

    fn cpu_write(&mut self, addr: u16, val: u8) {
        if val & 0x80 != 0 {
            self.shift = 0;
            self.count = 0;
            self.control |= 0x0C;
            return;
        }
        self.shift |= (val & 1) << self.count;
        self.count += 1;
        if self.count == 5 {
            let v = self.shift;
            match (addr >> 13) & 3 {
                0 => self.control = v,
                1 => self.chr0 = v,
                2 => self.chr1 = v,
                _ => self.prg = v,
            }
            self.shift = 0;
            self.count = 0;
        }
    }

    fn chr_offset(&self, addr: u16) -> usize {
        let a = addr as usize & 0x1FFF;
        let off = if self.control & 0x10 == 0 {
            ((self.chr0 as usize & 0x1E) << 12) + a // 8 KB
        } else if a < 0x1000 {
            ((self.chr0 as usize) << 12) + a // 4 KB + 4 KB
        } else {
            ((self.chr1 as usize) << 12) + (a & 0xFFF)
        };
        off % self.chr_len.max(1)
    }

    fn mirroring(&self) -> Option<Mirroring> {
        Some(match self.control & 3 {
            0 => Mirroring::SingleLow,
            1 => Mirroring::SingleHigh,
            2 => Mirroring::Vertical,
            _ => Mirroring::Horizontal,
        })
    }
}

// ---------- 2: UxROM ----------
pub struct Uxrom {
    prg_len: usize,
    bank: usize,
}
impl Mapper for Uxrom {
    fn save(&self, w: &mut StateWriter) {
        w.u32(self.bank as u32);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.bank = r.u32() as usize;
    }
    fn prg_rom_offset(&self, addr: u16) -> usize {
        if addr < 0xC000 {
            prg16(self.bank, self.prg_len, addr)
        } else {
            prg16(banks(self.prg_len, 0x4000) - 1, self.prg_len, addr)
        }
    }
    fn cpu_write(&mut self, _addr: u16, val: u8) {
        self.bank = val as usize;
    }
    fn chr_offset(&self, addr: u16) -> usize {
        addr as usize & 0x1FFF
    }
}

// ---------- 3: CNROM ----------
pub struct Cnrom {
    chr_len: usize,
    bank: usize,
}
impl Mapper for Cnrom {
    fn save(&self, w: &mut StateWriter) {
        w.u32(self.bank as u32);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.bank = r.u32() as usize;
    }
    fn prg_rom_offset(&self, addr: u16) -> usize {
        addr as usize & 0x7FFF
    }
    fn cpu_write(&mut self, _addr: u16, val: u8) {
        self.bank = val as usize;
    }
    fn chr_offset(&self, addr: u16) -> usize {
        chr8(self.bank, self.chr_len, addr)
    }
}

// ---------- 4: MMC3 ----------
pub struct Mmc3 {
    prg_len: usize,
    chr_len: usize,
    four_screen: bool,
    bank_select: u8,
    regs: [u8; 8],
    mirror: Option<Mirroring>,
    irq_latch: u8,
    irq_counter: u8,
    irq_reload: bool,
    irq_enabled: bool,
    irq_flag: bool,
}

impl Mmc3 {
    pub fn new(prg_len: usize, chr_len: usize, four_screen: bool) -> Self {
        Self {
            prg_len,
            chr_len,
            four_screen,
            bank_select: 0,
            regs: [0, 2, 4, 5, 6, 7, 0, 1],
            mirror: None,
            irq_latch: 0,
            irq_counter: 0,
            irq_reload: false,
            irq_enabled: false,
            irq_flag: false,
        }
    }
}

impl Mapper for Mmc3 {
    fn save(&self, w: &mut StateWriter) {
        w.u8(self.bank_select);
        for v in self.regs {
            w.u8(v);
        }
        mir_save(w, self.mirror);
        w.u8(self.irq_latch);
        w.u8(self.irq_counter);
        w.bool(self.irq_reload);
        w.bool(self.irq_enabled);
        w.bool(self.irq_flag);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.bank_select = r.u8();
        for v in self.regs.iter_mut() {
            *v = r.u8();
        }
        self.mirror = mir_load(r);
        self.irq_latch = r.u8();
        self.irq_counter = r.u8();
        self.irq_reload = r.bool();
        self.irq_enabled = r.bool();
        self.irq_flag = r.bool();
    }
    fn prg_rom_offset(&self, addr: u16) -> usize {
        let nb = banks(self.prg_len, 0x2000);
        let slot = ((addr - 0x8000) >> 13) as usize;
        let r6 = (self.regs[6] & 0x3F) as usize;
        let r7 = (self.regs[7] & 0x3F) as usize;
        let swap = self.bank_select & 0x40 != 0;
        let bank = match (slot, swap) {
            (0, false) => r6,
            (0, true) => nb.saturating_sub(2),
            (1, _) => r7,
            (2, false) => nb.saturating_sub(2),
            (2, true) => r6,
            _ => nb - 1,
        };
        (bank % nb) * 0x2000 + (addr as usize & 0x1FFF)
    }

    fn cpu_write(&mut self, addr: u16, val: u8) {
        match addr & 0xE001 {
            0x8000 => self.bank_select = val,
            0x8001 => self.regs[(self.bank_select & 7) as usize] = val,
            0xA000 => {
                if !self.four_screen {
                    self.mirror = Some(if val & 1 == 0 { Mirroring::Vertical } else { Mirroring::Horizontal });
                }
            }
            0xC000 => self.irq_latch = val,
            0xC001 => {
                self.irq_counter = 0;
                self.irq_reload = true;
            }
            0xE000 => {
                self.irq_enabled = false;
                self.irq_flag = false;
            }
            0xE001 => self.irq_enabled = true,
            _ => {} // $A001: protección de PRG-RAM (se ignora)
        }
    }

    fn chr_offset(&self, addr: u16) -> usize {
        let a = addr as usize & 0x1FFF;
        let mut slot = a >> 10;
        if self.bank_select & 0x80 != 0 {
            slot ^= 4; // inversión de CHR
        }
        let r = &self.regs;
        let bank = match slot {
            0 => (r[0] & 0xFE) as usize,
            1 => (r[0] | 1) as usize,
            2 => (r[1] & 0xFE) as usize,
            3 => (r[1] | 1) as usize,
            4 => r[2] as usize,
            5 => r[3] as usize,
            6 => r[4] as usize,
            _ => r[5] as usize,
        };
        (bank % banks(self.chr_len, 0x400)) * 0x400 + (a & 0x3FF)
    }

    fn mirroring(&self) -> Option<Mirroring> {
        self.mirror
    }

    fn scanline(&mut self) {
        if self.irq_counter == 0 || self.irq_reload {
            self.irq_counter = self.irq_latch;
            self.irq_reload = false;
        } else {
            self.irq_counter -= 1;
        }
        if self.irq_counter == 0 && self.irq_enabled {
            self.irq_flag = true;
        }
    }

    fn irq_pending(&self) -> bool {
        self.irq_flag
    }
}

// ---------- 7: AxROM ----------
pub struct Axrom {
    prg_len: usize,
    bank: usize,
    high: bool,
}
impl Mapper for Axrom {
    fn save(&self, w: &mut StateWriter) {
        w.u32(self.bank as u32);
        w.bool(self.high);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.bank = r.u32() as usize;
        self.high = r.bool();
    }
    fn prg_rom_offset(&self, addr: u16) -> usize {
        prg32(self.bank, self.prg_len, addr)
    }
    fn cpu_write(&mut self, _addr: u16, val: u8) {
        self.bank = (val & 7) as usize;
        self.high = val & 0x10 != 0;
    }
    fn chr_offset(&self, addr: u16) -> usize {
        addr as usize & 0x1FFF
    }
    fn mirroring(&self) -> Option<Mirroring> {
        Some(if self.high { Mirroring::SingleHigh } else { Mirroring::SingleLow })
    }
}

// ---------- 11: Color Dreams / 66: GxROM ----------
pub struct Latch32 {
    prg_len: usize,
    chr_len: usize,
    prg: usize,
    chr: usize,
    gxrom: bool,
}
impl Mapper for Latch32 {
    fn save(&self, w: &mut StateWriter) {
        w.u32(self.prg as u32);
        w.u32(self.chr as u32);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.prg = r.u32() as usize;
        self.chr = r.u32() as usize;
    }
    fn prg_rom_offset(&self, addr: u16) -> usize {
        prg32(self.prg, self.prg_len, addr)
    }
    fn cpu_write(&mut self, _addr: u16, val: u8) {
        if self.gxrom {
            self.chr = (val & 3) as usize;
            self.prg = ((val >> 4) & 3) as usize;
        } else {
            self.prg = (val & 3) as usize;
            self.chr = (val >> 4) as usize;
        }
    }
    fn chr_offset(&self, addr: u16) -> usize {
        chr8(self.chr, self.chr_len, addr)
    }
}

// ---------- 71: Camerica ----------
pub struct Camerica {
    prg_len: usize,
    bank: usize,
    mirror: Option<Mirroring>,
}
impl Mapper for Camerica {
    fn save(&self, w: &mut StateWriter) {
        w.u32(self.bank as u32);
        mir_save(w, self.mirror);
    }
    fn load(&mut self, r: &mut StateReader) {
        self.bank = r.u32() as usize;
        self.mirror = mir_load(r);
    }
    fn prg_rom_offset(&self, addr: u16) -> usize {
        if addr < 0xC000 {
            prg16(self.bank, self.prg_len, addr)
        } else {
            prg16(banks(self.prg_len, 0x4000) - 1, self.prg_len, addr)
        }
    }
    fn cpu_write(&mut self, addr: u16, val: u8) {
        if addr >= 0xC000 {
            self.bank = (val & 0x0F) as usize;
        } else if (0x9000..=0x9FFF).contains(&addr) {
            self.mirror = Some(if val & 0x10 != 0 { Mirroring::SingleHigh } else { Mirroring::SingleLow });
        }
    }
    fn chr_offset(&self, addr: u16) -> usize {
        addr as usize & 0x1FFF
    }
    fn mirroring(&self) -> Option<Mirroring> {
        self.mirror
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mmc1_cambia_banco_en_serie() {
        let mut m = Mmc1::new(128 * 1024, 8 * 1024); // 8 bancos de 16 KB
        for i in 0..5 {
            m.cpu_write(0xE000, (3 >> i) & 1); // PRG = 3, bit a bit
        }
        assert_eq!(m.prg_rom_offset(0x8000), 3 * 0x4000);
        assert_eq!(m.prg_rom_offset(0xC000), 7 * 0x4000); // último fijo
    }

    #[test]
    fn mmc3_bancos_prg_y_chr() {
        let mut m = Mmc3::new(128 * 1024, 128 * 1024, false); // 16 bancos PRG de 8 KB
        m.cpu_write(0x8000, 6);
        m.cpu_write(0x8001, 5); // R6 = 5
        assert_eq!(m.prg_rom_offset(0x8000), 5 * 0x2000);
        assert_eq!(m.prg_rom_offset(0xC000), 14 * 0x2000); // penúltimo
        assert_eq!(m.prg_rom_offset(0xE000), 15 * 0x2000); // último
        m.cpu_write(0x8000, 2);
        m.cpu_write(0x8001, 9); // R2 = 9 (1 KB en $1000)
        assert_eq!(m.chr_offset(0x1000), 9 * 0x400);
    }

    #[test]
    fn mmc3_irq_de_scanline() {
        let mut m = Mmc3::new(128 * 1024, 128 * 1024, false);
        m.cpu_write(0xC000, 2); // latch
        m.cpu_write(0xC001, 0); // recargar
        m.cpu_write(0xE001, 0); // habilitar
        m.scanline();
        m.scanline();
        assert!(!m.irq_pending());
        m.scanline();
        assert!(m.irq_pending());
        m.cpu_write(0xE000, 0); // reconocer
        assert!(!m.irq_pending());
    }

    #[test]
    fn uxrom_ultimo_banco_fijo() {
        let mut m = Uxrom { prg_len: 64 * 1024, bank: 0 };
        m.cpu_write(0x8000, 2);
        assert_eq!(m.prg_rom_offset(0x8000), 2 * 0x4000);
        assert_eq!(m.prg_rom_offset(0xC000), 3 * 0x4000);
    }

    #[test]
    fn mapper_desconocido() {
        assert!(create(5, 32768, 8192, false).is_err());
        assert!(create(4, 32768, 8192, false).is_ok());
    }
}
