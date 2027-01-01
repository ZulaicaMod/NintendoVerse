//! Contrato común para todas las consolas. Los frontends (web, escritorio)
//! solo conocen este trait, así que agregar SNES, GB, etc. no los modifica.

pub mod state;
pub use state::{StateReader, StateWriter};

/// Cantidad de espacios para guardar partida por juego.
pub const STATE_SLOTS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    A, B, X, Y, L, R, Z,
    Start, Select,
    Up, Down, Left, Right,
}

/// Un modelo o región de la misma consola (NTSC/PAL, Game Boy/Color, etc.).
#[derive(Clone, Copy, Debug)]
pub struct Variant {
    pub id: &'static str,
    pub name: &'static str,
}

pub trait Console: Send {
    fn name(&self) -> &'static str;
    /// (ancho, alto) del framebuffer.
    fn resolution(&self) -> (usize, usize);
    /// Cuadros por segundo nativos (dependen del modelo/región activo).
    fn fps(&self) -> f64 {
        60.0
    }
    fn reset(&mut self);
    /// Emula exactamente un cuadro de video.
    fn run_frame(&mut self);
    /// Píxeles 0x00RRGGBB, `ancho * alto` elementos.
    fn framebuffer(&self) -> &[u32];
    fn set_button(&mut self, player: usize, button: Button, pressed: bool);

    /// Pantalla táctil (coordenadas 0..255, 0..191 para NDS).
    /// Implementación por defecto: no hace nada.
    fn set_touch(&mut self, _x: u16, _y: u16, _pressed: bool) {}

    // ---- audio ----
    fn audio_rate(&self) -> u32 {
        48_000
    }
    fn audio_channels(&self) -> usize {
        1
    }
    /// Agrega al final de `out` el audio generado desde la última llamada
    /// (f32 entre -1 y 1, intercalado si hay más de un canal).
    fn drain_audio(&mut self, _out: &mut Vec<f32>) {}

    // ---- modelos / regiones ----
    fn variants(&self) -> &'static [Variant] {
        &[]
    }
    fn variant(&self) -> &'static str {
        ""
    }
    /// Cambia de modelo/región (reinicia la consola). false si no existe.
    fn set_variant(&mut self, _id: &str) -> bool {
        false
    }

    // ---- estados guardados (8 espacios por juego) ----
    /// ¿Este núcleo sabe guardar y cargar su estado?
    fn supports_state(&self) -> bool {
        false
    }
    /// Foto completa de la consola (sin la ROM).
    fn save_state(&self) -> Option<Vec<u8>> {
        None
    }
    /// Restaura una foto hecha con `save_state` del mismo juego.
    fn load_state(&mut self, _data: &[u8]) -> Result<(), String> {
        Err("Esta consola aún no admite estados guardados".into())
    }

    // ---- RAM de batería (partidas guardadas dentro del cartucho) ----
    /// Contenido que debe sobrevivir entre sesiones (None si el juego no tiene pila).
    fn battery_data(&self) -> Option<Vec<u8>> {
        None
    }
    /// Restaura la RAM de batería guardada en una sesión anterior.
    fn load_battery(&mut self, _data: &[u8]) {}

    // ---- BIOS (solo NDS) ----
    /// ¿Está la BIOS cargada en la consola?
    fn bios_loaded(&self) -> bool {
        false
    }
    /// Carga los datos de la BIOS (ARM9 y ARM7 concatenados o separados).
    /// Devuelve Ok si la BIOS se cargó correctamente.
    fn load_bios(&mut self, _arm9_data: &[u8], _arm7_data: &[u8]) -> Result<(), String> {
        Err("Esta consola no usa BIOS".into())
    }
}
