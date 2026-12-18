//! Ajustes del usuario, guardados en `config.json` junto al ejecutable.

use std::{collections::HashMap, fs, path::Path};

use eframe::egui::Key;
use serde::{Deserialize, Serialize};

use crate::keys;

/// Botón del control → bit de la máscara de entrada que entiende el reproductor.
pub const PAD_BITS: [(&str, u16); 12] = [
    ("Up", 16), ("Down", 32), ("Left", 64), ("Right", 128),
    ("A", 1), ("B", 2), ("Select", 4), ("Start", 8),
    ("X", 256), ("Y", 512), ("L", 1024), ("R", 2048),
];

pub const PAD_LABELS: [(&str, &str); 12] = [
    ("Up", "Arriba"), ("Down", "Abajo"), ("Left", "Izquierda"), ("Right", "Derecha"),
    ("A", "Botón A"), ("B", "Botón B"), ("Select", "Select"), ("Start", "Start"),
    ("X", "Botón X (SNES)"), ("Y", "Botón Y (SNES)"), ("L", "Gatillo L (SNES)"), ("R", "Gatillo R (SNES)"),
];

fn default_keys() -> HashMap<String, String> {
    [
        ("Up", "ArrowUp"), ("Down", "ArrowDown"), ("Left", "ArrowLeft"), ("Right", "ArrowRight"),
        ("A", "X"), ("B", "Z"), ("Select", "Backspace"), ("Start", "Enter"),
        ("X", "S"), ("Y", "A"), ("L", "D"), ("R", "C"),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect()
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// 0 = ajustar a la ventana, 1..=4 = escala entera.
    pub scale: u8,
    pub smooth: bool,
    pub show_fps: bool,
    pub volume: f32,
    pub mute: bool,
    /// "auto" o el id del modelo/región (ntsc, pal, dendy).
    pub variant: String,
    pub keys: HashMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scale: 0,
            smooth: false,
            show_fps: true,
            volume: 0.8,
            mute: false,
            variant: "auto".into(),
            keys: default_keys(),
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        let mut s: Settings = fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        for (k, v) in default_keys() {
            s.keys.entry(k).or_insert(v); // completa los botones que falten
        }
        s
    }

    pub fn save(&self, path: &Path) {
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, text);
        }
    }

    pub fn reset_keys(&mut self) {
        self.keys = default_keys();
    }

    pub fn key_for(&self, button: &str) -> Option<Key> {
        self.keys.get(button).and_then(|n| keys::from_name(n))
    }

    /// ¿Esta tecla está asignada a algún botón del juego?
    pub fn is_mapped(&self, key: Key) -> bool {
        PAD_BITS.iter().any(|(name, _)| self.key_for(name) == Some(key))
    }
}
