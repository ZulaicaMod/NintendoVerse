//! Núcleo de Game Boy (DMG), Game Boy Pocket y Game Boy Color.
pub mod apu;
pub mod bus;
pub mod cartridge;
pub mod cpu;
pub mod gb;
pub mod ppu;

pub use cartridge::{peek_header, CgbSupport, RomInfo, HEADER_LEN};
pub use gb::{GameBoy, Model};
