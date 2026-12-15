//! Teclas que se pueden asignar a los botones (nombre estable para guardarlas en config.json).

use eframe::egui::Key;

static KEYS: &[(Key, &str)] = &[
    (Key::ArrowUp, "ArrowUp"), (Key::ArrowDown, "ArrowDown"), (Key::ArrowLeft, "ArrowLeft"), (Key::ArrowRight, "ArrowRight"),
    (Key::Enter, "Enter"), (Key::Space, "Space"), (Key::Backspace, "Backspace"), (Key::Tab, "Tab"),
    (Key::Insert, "Insert"), (Key::Delete, "Delete"), (Key::Home, "Home"), (Key::End, "End"),
    (Key::PageUp, "PageUp"), (Key::PageDown, "PageDown"),
    (Key::Comma, "Comma"), (Key::Period, "Period"), (Key::Semicolon, "Semicolon"), (Key::Slash, "Slash"), (Key::Minus, "Minus"),
    (Key::Num0, "0"), (Key::Num1, "1"), (Key::Num2, "2"), (Key::Num3, "3"), (Key::Num4, "4"),
    (Key::Num5, "5"), (Key::Num6, "6"), (Key::Num7, "7"), (Key::Num8, "8"), (Key::Num9, "9"),
    (Key::A, "A"), (Key::B, "B"), (Key::C, "C"), (Key::D, "D"), (Key::E, "E"), (Key::F, "F"), (Key::G, "G"),
    (Key::H, "H"), (Key::I, "I"), (Key::J, "J"), (Key::K, "K"), (Key::L, "L"), (Key::M, "M"), (Key::N, "N"),
    (Key::O, "O"), (Key::P, "P"), (Key::Q, "Q"), (Key::R, "R"), (Key::S, "S"), (Key::T, "T"), (Key::U, "U"),
    (Key::V, "V"), (Key::W, "W"), (Key::X, "X"), (Key::Y, "Y"), (Key::Z, "Z"),
    (Key::F1, "F1"), (Key::F2, "F2"), (Key::F3, "F3"), (Key::F4, "F4"), (Key::F5, "F5"), (Key::F6, "F6"),
    (Key::F7, "F7"), (Key::F8, "F8"), (Key::F9, "F9"), (Key::F10, "F10"), (Key::F11, "F11"), (Key::F12, "F12"),
];

pub fn name(key: Key) -> Option<&'static str> {
    KEYS.iter().find(|(k, _)| *k == key).map(|(_, n)| *n)
}

pub fn from_name(name: &str) -> Option<Key> {
    KEYS.iter().find(|(_, n)| *n == name).map(|(k, _)| *k)
}

/// Texto legible para mostrar en los ajustes.
pub fn pretty(name: &str) -> String {
    match name {
        "ArrowUp" => "Flecha arriba",
        "ArrowDown" => "Flecha abajo",
        "ArrowLeft" => "Flecha izquierda",
        "ArrowRight" => "Flecha derecha",
        "Space" => "Espacio",
        "Backspace" => "Retroceso",
        "Comma" => "Coma",
        "Period" => "Punto",
        "Semicolon" => "Punto y coma",
        "Slash" => "Barra",
        "Minus" => "Guion",
        other => other,
    }
    .to_string()
}
