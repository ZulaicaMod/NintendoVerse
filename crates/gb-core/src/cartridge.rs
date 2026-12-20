//! Cartucho: cabecera y controladores de memoria (MBC1, MBC2, MBC3 con reloj, MBC5).

use emu_core::{StateReader, StateWriter};

/// Bytes de ROM que hay que leer para analizar la cabecera (0x0000–0x014F).
pub const HEADER_LEN: usize = 0x150;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CgbSupport {
    /// Solo Game Boy clásica.
    No,
    /// Funciona en ambas (a color en Game Boy Color).
    Yes,
    /// Solo Game Boy Color.
    Only,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mbc {
    None,
    Mbc1,
    Mbc2,
    Mbc3,
    Mbc5,
}

impl Mbc {
    pub fn name(self) -> &'static str {
        match self {
            Mbc::None => "Sin MBC",
            Mbc::Mbc1 => "MBC1",
            Mbc::Mbc2 => "MBC2",
            Mbc::Mbc3 => "MBC3",
            Mbc::Mbc5 => "MBC5",
        }
    }
}

/// Datos de la cabecera (sirve también para mostrar la biblioteca sin cargar la ROM).
#[derive(Clone, Debug)]
pub struct RomInfo {
    pub title: String,
    pub cgb: CgbSupport,
    pub mbc: Option<Mbc>,
    pub mbc_name: &'static str,
    pub rom_kb: usize,
    pub ram_kb: usize,
    pub battery: bool,
    pub has_rtc: bool,
    pub checksum_ok: bool,
    pub supported: bool,
}

struct Layout {
    mbc: Option<Mbc>,
    name: &'static str,
    ram: bool,
    battery: bool,
    rtc: bool,
}

fn layout(code: u8) -> Layout {
    let l = |mbc, name, ram, battery, rtc| Layout { mbc: Some(mbc), name, ram, battery, rtc };
    match code {
        0x00 => l(Mbc::None, "ROM", false, false, false),
        0x01 => l(Mbc::Mbc1, "MBC1", false, false, false),
        0x02 => l(Mbc::Mbc1, "MBC1+RAM", true, false, false),
        0x03 => l(Mbc::Mbc1, "MBC1+RAM+PILA", true, true, false),
        0x05 => l(Mbc::Mbc2, "MBC2", true, false, false),
        0x06 => l(Mbc::Mbc2, "MBC2+PILA", true, true, false),
        0x08 => l(Mbc::None, "ROM+RAM", true, false, false),
        0x09 => l(Mbc::None, "ROM+RAM+PILA", true, true, false),
        0x0F => l(Mbc::Mbc3, "MBC3+RELOJ+PILA", false, true, true),
        0x10 => l(Mbc::Mbc3, "MBC3+RELOJ+RAM+PILA", true, true, true),
        0x11 => l(Mbc::Mbc3, "MBC3", false, false, false),
        0x12 => l(Mbc::Mbc3, "MBC3+RAM", true, false, false),
        0x13 => l(Mbc::Mbc3, "MBC3+RAM+PILA", true, true, false),
        0x19 => l(Mbc::Mbc5, "MBC5", false, false, false),
        0x1A => l(Mbc::Mbc5, "MBC5+RAM", true, false, false),
        0x1B => l(Mbc::Mbc5, "MBC5+RAM+PILA", true, true, false),
        0x1C => l(Mbc::Mbc5, "MBC5+VIBRACIÓN", false, false, false),
        0x1D => l(Mbc::Mbc5, "MBC5+VIBRACIÓN+RAM", true, false, false),
        0x1E => l(Mbc::Mbc5, "MBC5+VIBRACIÓN+RAM+PILA", true, true, false),
        0x20 => Layout { mbc: None, name: "MBC6", ram: true, battery: true, rtc: false },
        0x22 => Layout { mbc: None, name: "MBC7", ram: true, battery: true, rtc: false },
        0xFC => Layout { mbc: None, name: "Game Boy Camera", ram: true, battery: true, rtc: false },
        0xFE => Layout { mbc: None, name: "HuC3", ram: true, battery: true, rtc: false },
        0xFF => Layout { mbc: None, name: "HuC1", ram: true, battery: true, rtc: false },
        _ => Layout { mbc: None, name: "Desconocido", ram: false, battery: false, rtc: false },
    }
}

fn ram_bytes(code: u8) -> usize {
    match code {
        1 => 2 * 1024,
        2 => 8 * 1024,
        3 => 32 * 1024,
        4 => 128 * 1024,
        5 => 64 * 1024,
        _ => 0,
    }
}

/// Analiza la cabecera. `data` debe traer al menos los primeros 0x150 bytes;
/// `total_len` es el tamaño real del archivo.
pub fn peek_header(data: &[u8], total_len: usize) -> Result<RomInfo, String> {
    if data.len() < HEADER_LEN || total_len < 0x4000 {
        return Err("Archivo demasiado pequeño para ser una ROM de Game Boy".into());
    }
    let cgb_flag = data[0x143];
    let cgb = match cgb_flag {
        0xC0 => CgbSupport::Only,
        0x80 => CgbSupport::Yes,
        _ => CgbSupport::No,
    };
    let title_end = if cgb != CgbSupport::No { 0x13F } else { 0x144 };
    let title: String = data[0x134..title_end]
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { '?' })
        .collect();
    let lay = layout(data[0x147]);
    let mut ram_len = ram_bytes(data[0x149]);
    if lay.mbc == Some(Mbc::Mbc2) {
        ram_len = 512;
    }
    if !lay.ram {
        ram_len = 0;
    }
    let sum = data[0x134..=0x14C].iter().fold(0u8, |a, &b| a.wrapping_sub(b).wrapping_sub(1));
    let ok_logo = data[0x104..0x108] == [0xCE, 0xED, 0x66, 0x66];
    Ok(RomInfo {
        title,
        cgb,
        mbc: lay.mbc,
        mbc_name: lay.name,
        rom_kb: total_len / 1024,
        ram_kb: ram_len.div_ceil(1024),
        battery: lay.battery,
        has_rtc: lay.rtc,
        checksum_ok: sum == data[0x14D] && ok_logo,
        supported: lay.mbc.is_some(),
    })
}

/// Reloj en tiempo real del MBC3 (avanza con los ciclos emulados).
#[derive(Clone, Default)]
struct Rtc {
    s: u8,
    m: u8,
    h: u8,
    dl: u8,
    dh: u8, // bit0: día 9, bit6: detenido, bit7: desbordado
    latched: [u8; 5],
    latch_prev: u8,
    sub: u32, // ciclos acumulados dentro del segundo
}

const CYCLES_PER_SECOND: u32 = 4_194_304;

impl Rtc {
    fn tick(&mut self, cycles: u32) {
        if self.dh & 0x40 != 0 {
            return;
        }
        self.sub += cycles;
        while self.sub >= CYCLES_PER_SECOND {
            self.sub -= CYCLES_PER_SECOND;
            self.add_second();
        }
    }

    fn add_second(&mut self) {
        self.s += 1;
        if self.s < 60 {
            return;
        }
        self.s = 0;
        self.m += 1;
        if self.m < 60 {
            return;
        }
        self.m = 0;
        self.h += 1;
        if self.h < 24 {
            return;
        }
        self.h = 0;
        let day = (((self.dh & 1) as u16) << 8 | self.dl as u16) + 1;
        self.dl = day as u8;
        self.dh = (self.dh & 0xFE) | ((day >> 8) & 1) as u8;
        if day > 0x1FF {
            self.dl = 0;
            self.dh = (self.dh & 0xFE) | 0x80;
        }
    }

    fn latch(&mut self) {
        self.latched = [self.s, self.m, self.h, self.dl, self.dh];
    }

    fn read(&self, reg: u8) -> u8 {
        match reg {
            0x08..=0x0C => self.latched[(reg - 8) as usize],
            _ => 0xFF,
        }
    }

    fn write(&mut self, reg: u8, v: u8) {
        match reg {
            0x08 => {
                self.s = v % 60;
                self.sub = 0;
            }
            0x09 => self.m = v % 60,
            0x0A => self.h = v % 24,
            0x0B => self.dl = v,
            0x0C => self.dh = v & 0xC1,
            _ => {}
        }
    }
}

pub struct Cartridge {
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub info: RomInfo,
    mbc: Mbc,
    rom_banks: usize,
    ram_banks: usize,
    ram_enabled: bool,
    // MBC1
    bank1: u8,
    bank2: u8,
    mode1: bool,
    // MBC3 / MBC5
    rom_bank: u16,
    ram_bank: u8,
    rtc: Rtc,
}

impl Cartridge {
    pub fn new(rom: &[u8]) -> Result<Self, String> {
        let info = peek_header(rom.get(..HEADER_LEN).unwrap_or(rom), rom.len())?;
        let Some(mbc) = info.mbc else {
            return Err(format!("Este cartucho usa un controlador no soportado ({})", info.mbc_name));
        };
        let rom_banks = rom.len().div_ceil(0x4000).max(2).next_power_of_two();
        let mut data = rom.to_vec();
        data.resize(rom_banks * 0x4000, 0xFF);
        let ram_len = if mbc == Mbc::Mbc2 { 512 } else { ram_bytes(rom[0x149]) };
        let ram_len = if info.ram_kb == 0 && mbc != Mbc::Mbc2 { 0 } else { ram_len };
        Ok(Self {
            rom: data,
            ram: vec![0; ram_len],
            info,
            mbc,
            rom_banks,
            ram_banks: (ram_len / 0x2000).max(1),
            ram_enabled: false,
            bank1: 1,
            bank2: 0,
            mode1: false,
            rom_bank: 1,
            ram_bank: 0,
            rtc: Rtc::default(),
        })
    }

    pub fn reset(&mut self) {
        self.ram_enabled = false;
        self.bank1 = 1;
        self.bank2 = 0;
        self.mode1 = false;
        self.rom_bank = 1;
        self.ram_bank = 0;
    }

    /// Avanza el reloj del MBC3 (ciclos de CPU a velocidad normal).
    pub fn tick(&mut self, cycles: u32) {
        if self.info.has_rtc {
            self.rtc.tick(cycles);
        }
    }

    fn rom_at(&self, bank: usize, addr: u16) -> u8 {
        self.rom[(bank & (self.rom_banks - 1)) * 0x4000 + (addr as usize & 0x3FFF)]
    }

    pub fn read_rom(&self, addr: u16) -> u8 {
        match self.mbc {
            Mbc::None => self.rom.get(addr as usize).copied().unwrap_or(0xFF),
            Mbc::Mbc1 => {
                if addr < 0x4000 {
                    let bank = if self.mode1 { (self.bank2 as usize) << 5 } else { 0 };
                    self.rom_at(bank, addr)
                } else {
                    self.rom_at(((self.bank2 as usize) << 5) | self.bank1 as usize, addr)
                }
            }
            Mbc::Mbc2 => {
                if addr < 0x4000 {
                    self.rom_at(0, addr)
                } else {
                    self.rom_at(self.rom_bank as usize, addr)
                }
            }
            Mbc::Mbc3 | Mbc::Mbc5 => {
                if addr < 0x4000 {
                    self.rom_at(0, addr)
                } else {
                    self.rom_at(self.rom_bank as usize, addr)
                }
            }
        }
    }

    pub fn write_rom(&mut self, addr: u16, v: u8) {
        match self.mbc {
            Mbc::None => {}
            Mbc::Mbc1 => match addr {
                0x0000..=0x1FFF => self.ram_enabled = v & 0x0F == 0x0A,
                0x2000..=0x3FFF => self.bank1 = if v & 0x1F == 0 { 1 } else { v & 0x1F },
                0x4000..=0x5FFF => self.bank2 = v & 3,
                _ => self.mode1 = v & 1 != 0,
            },
            Mbc::Mbc2 => {
                if addr < 0x4000 {
                    if addr & 0x100 == 0 {
                        self.ram_enabled = v & 0x0F == 0x0A;
                    } else {
                        let b = (v & 0x0F) as u16;
                        self.rom_bank = if b == 0 { 1 } else { b };
                    }
                }
            }
            Mbc::Mbc3 => match addr {
                0x0000..=0x1FFF => self.ram_enabled = v & 0x0F == 0x0A,
                0x2000..=0x3FFF => self.rom_bank = if v & 0x7F == 0 { 1 } else { (v & 0x7F) as u16 },
                0x4000..=0x5FFF => self.ram_bank = v,
                _ => {
                    if self.rtc.latch_prev == 0 && v == 1 {
                        self.rtc.latch();
                    }
                    self.rtc.latch_prev = v;
                }
            },
            Mbc::Mbc5 => match addr {
                0x0000..=0x1FFF => self.ram_enabled = v & 0x0F == 0x0A,
                0x2000..=0x2FFF => self.rom_bank = (self.rom_bank & 0x100) | v as u16,
                0x3000..=0x3FFF => self.rom_bank = (self.rom_bank & 0xFF) | ((v as u16 & 1) << 8),
                0x4000..=0x5FFF => self.ram_bank = v & 0x0F,
                _ => {}
            },
        }
    }

    fn ram_index(&self, addr: u16) -> Option<usize> {
        if self.ram.is_empty() {
            return None;
        }
        let off = addr as usize & 0x1FFF;
        let bank = match self.mbc {
            Mbc::Mbc1 => {
                if self.mode1 {
                    self.bank2 as usize
                } else {
                    0
                }
            }
            Mbc::Mbc3 | Mbc::Mbc5 => self.ram_bank as usize,
            _ => 0,
        };
        Some(((bank % self.ram_banks) * 0x2000 + off) % self.ram.len())
    }

    pub fn read_ram(&self, addr: u16) -> u8 {
        if !self.ram_enabled {
            return 0xFF;
        }
        match self.mbc {
            Mbc::Mbc2 => 0xF0 | self.ram[addr as usize & 0x1FF],
            Mbc::Mbc3 if (0x08..=0x0C).contains(&self.ram_bank) => self.rtc.read(self.ram_bank),
            _ => self.ram_index(addr).map(|i| self.ram[i]).unwrap_or(0xFF),
        }
    }

    pub fn write_ram(&mut self, addr: u16, v: u8) {
        if !self.ram_enabled {
            return;
        }
        match self.mbc {
            Mbc::Mbc2 => self.ram[addr as usize & 0x1FF] = v & 0x0F,
            Mbc::Mbc3 if (0x08..=0x0C).contains(&self.ram_bank) => self.rtc.write(self.ram_bank, v),
            _ => {
                if let Some(i) = self.ram_index(addr) {
                    self.ram[i] = v;
                }
            }
        }
    }

    // ---- batería (archivo .sav) ----

    pub fn has_battery(&self) -> bool {
        self.info.battery && (!self.ram.is_empty() || self.info.has_rtc)
    }

    /// RAM de batería (y, si hay reloj, sus registros al final).
    pub fn battery_data(&self) -> Vec<u8> {
        let mut v = self.ram.clone();
        if self.info.has_rtc {
            let r = &self.rtc;
            v.extend_from_slice(&[r.s, r.m, r.h, r.dl, r.dh]);
            v.extend_from_slice(&r.latched);
        }
        v
    }

    pub fn load_battery(&mut self, data: &[u8]) {
        let n = self.ram.len().min(data.len());
        self.ram[..n].copy_from_slice(&data[..n]);
        if self.info.has_rtc && data.len() >= self.ram.len() + 10 {
            let t = &data[self.ram.len()..];
            self.rtc.s = t[0] % 60;
            self.rtc.m = t[1] % 60;
            self.rtc.h = t[2] % 24;
            self.rtc.dl = t[3];
            self.rtc.dh = t[4] & 0xC1;
            self.rtc.latched.copy_from_slice(&t[5..10]);
        }
    }

    // ---- estados guardados (sin la ROM) ----

    pub fn save_state(&self, w: &mut StateWriter) {
        w.bool(self.ram_enabled);
        w.u8(self.bank1);
        w.u8(self.bank2);
        w.bool(self.mode1);
        w.u16(self.rom_bank);
        w.u8(self.ram_bank);
        w.bytes(&self.ram);
        let r = &self.rtc;
        for b in [r.s, r.m, r.h, r.dl, r.dh, r.latch_prev] {
            w.u8(b);
        }
        for b in r.latched {
            w.u8(b);
        }
        w.u32(r.sub);
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        self.ram_enabled = r.bool();
        self.bank1 = r.u8();
        self.bank2 = r.u8();
        self.mode1 = r.bool();
        self.rom_bank = r.u16();
        self.ram_bank = r.u8();
        r.bytes_into(&mut self.ram);
        let t = &mut self.rtc;
        t.s = r.u8();
        t.m = r.u8();
        t.h = r.u8();
        t.dl = r.u8();
        t.dh = r.u8();
        t.latch_prev = r.u8();
        for b in t.latched.iter_mut() {
            *b = r.u8();
        }
        t.sub = r.u32();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom(banks: usize, code: u8) -> Vec<u8> {
        let mut r = vec![0u8; banks * 0x4000];
        for b in 0..banks {
            r[b * 0x4000 + 0x3FFF] = b as u8; // marca al final de cada banco
        }
        r[0x147] = code;
        r[0x148] = banks.trailing_zeros().saturating_sub(1) as u8;
        r[0x149] = 0x03;
        r
    }

    #[test]
    fn cabecera() {
        let mut r = rom(2, 0x00);
        r[0x134..0x138].copy_from_slice(b"TEST");
        r[0x143] = 0x80;
        let i = peek_header(&r[..HEADER_LEN], r.len()).unwrap();
        assert_eq!(i.title, "TEST");
        assert_eq!(i.cgb, CgbSupport::Yes);
        assert_eq!(i.rom_kb, 32);
        assert!(i.supported);
        assert!(peek_header(&r[..10], 10).is_err());
        let mut raro = r.clone();
        raro[0x147] = 0xFC; // cámara
        assert!(!peek_header(&raro[..HEADER_LEN], raro.len()).unwrap().supported);
        assert!(Cartridge::new(&raro).is_err());
    }

    #[test]
    fn mbc1_cambia_de_banco_y_nunca_elige_el_cero() {
        let mut c = Cartridge::new(&rom(8, 0x01)).unwrap();
        assert_eq!(c.read_rom(0x7FFF), 1);
        c.write_rom(0x2000, 5);
        assert_eq!(c.read_rom(0x7FFF), 5);
        c.write_rom(0x2000, 0);
        assert_eq!(c.read_rom(0x7FFF), 1);
        assert_eq!(c.read_rom(0x3FFF), 0);
    }

    #[test]
    fn mbc5_usa_nueve_bits_de_banco() {
        let mut r = vec![0u8; 512 * 0x4000];
        r[0x147] = 0x19;
        r[0x148] = 8;
        r[0x100 * 0x4000 + 0x3FFF] = 0xAB; // banco 256
        let mut c = Cartridge::new(&r).unwrap();
        c.write_rom(0x2000, 0x00);
        c.write_rom(0x3000, 0x01);
        assert_eq!(c.read_rom(0x7FFF), 0xAB);
    }

    #[test]
    fn mbc2_guarda_solo_cuatro_bits() {
        let mut c = Cartridge::new(&rom(2, 0x06)).unwrap();
        c.write_rom(0x0000, 0x0A);
        c.write_ram(0xA005, 0xFF);
        assert_eq!(c.read_ram(0xA005), 0xFF);
        assert_eq!(c.read_ram(0xA205), 0xFF); // espejo cada 512 bytes
        assert_eq!(c.ram[5], 0x0F);
    }

    #[test]
    fn mbc3_reloj_avanza_con_los_ciclos() {
        let mut c = Cartridge::new(&rom(4, 0x10)).unwrap();
        c.write_rom(0x0000, 0x0A);
        c.tick(CYCLES_PER_SECOND * 3 + 10);
        c.write_rom(0x6000, 0);
        c.write_rom(0x6000, 1); // congela la hora
        c.write_rom(0x4000, 0x08);
        assert_eq!(c.read_ram(0xA000), 3);
        let sav = c.battery_data();
        let mut d = Cartridge::new(&rom(4, 0x10)).unwrap();
        d.load_battery(&sav);
        d.write_rom(0x0000, 0x0A);
        d.write_rom(0x4000, 0x08);
        assert_eq!(d.read_ram(0xA000), 3);
    }
}
