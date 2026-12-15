//! Ventana de ajustes: pantalla, sonido, modelo/región y controles de teclado.

use eframe::egui::{self, vec2, Align2, RichText};

use crate::{
    app::NintendoVerse,
    keys,
    settings::PAD_LABELS,
};

const SCALES: [(u8, &str); 5] = [(0, "Ajustar a la ventana"), (1, "×1"), (2, "×2"), (3, "×3"), (4, "×4")];
const VARIANTS: [(&str, &str); 4] = [
    ("auto", "Automático (según la ROM)"),
    ("ntsc", "NTSC · NES/Famicom, 60 Hz"),
    ("pal", "PAL · NES de Europa, 50 Hz"),
    ("dendy", "Dendy · clon, 50 Hz"),
];

impl NintendoVerse {
    pub fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        let variant_before = self.settings.variant.clone();

        egui::Window::new("Ajustes")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(RichText::new("Pantalla").strong());
                let scale_text = SCALES.iter().find(|(v, _)| *v == self.settings.scale).map(|(_, l)| *l).unwrap_or("Ajustar a la ventana");
                egui::ComboBox::from_label("Tamaño").selected_text(scale_text).show_ui(ui, |ui| {
                    for (v, label) in SCALES {
                        ui.selectable_value(&mut self.settings.scale, v, label);
                    }
                });
                ui.checkbox(&mut self.settings.smooth, "Suavizar la imagen");
                ui.checkbox(&mut self.settings.show_fps, "Mostrar cuadros por segundo");

                ui.separator();
                ui.label(RichText::new("Sonido").strong());
                ui.add(egui::Slider::new(&mut self.settings.volume, 0.0..=1.0).text("Volumen"));
                ui.checkbox(&mut self.settings.mute, "Silenciar (M)");

                ui.separator();
                ui.label(RichText::new("Modelo / región").strong());
                let variant_text = VARIANTS.iter().find(|(v, _)| *v == self.settings.variant).map(|(_, l)| *l).unwrap_or("Automático (según la ROM)");
                egui::ComboBox::from_label("Consola").selected_text(variant_text).show_ui(ui, |ui| {
                    for (v, label) in VARIANTS {
                        ui.selectable_value(&mut self.settings.variant, v.to_string(), label);
                    }
                });
                ui.label(RichText::new("Cambia el reloj, los cuadros por segundo y el audio. Si hay una partida abierta, se reinicia.").size(12.0).weak());

                ui.separator();
                ui.label(RichText::new("Controles de teclado").strong());
                egui::Grid::new("keys_grid").num_columns(2).spacing([18.0, 6.0]).show(ui, |ui| {
                    for (name, label) in PAD_LABELS {
                        ui.label(label);
                        let text = if self.capturing.as_deref() == Some(name) {
                            "Presiona una tecla…".to_string()
                        } else {
                            keys::pretty(self.settings.keys.get(name).map(String::as_str).unwrap_or("?"))
                        };
                        if ui.button(text).clicked() {
                            self.capturing = Some(name.to_string());
                        }
                        ui.end_row();
                    }
                });
                ui.label(RichText::new("También funciona un mando conectado (cruceta o palanca, y los botones principales).").size(12.0).weak());

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Restablecer controles").clicked() {
                        self.settings.reset_keys();
                        self.capturing = None;
                    }
                    if ui.button("Cerrar").clicked() {
                        self.capturing = None;
                        self.settings_open = false;
                    }
                });
            });

        if !open {
            self.settings_open = false;
            self.capturing = None;
        }

        // un cambio de modelo/región se aplica de inmediato a la partida abierta
        if self.settings.variant != variant_before && self.settings.variant != "auto" {
            let applied = match &self.session {
                Some(s) => {
                    s.set_variant(&self.settings.variant);
                    true
                }
                None => false,
            };
            if applied {
                self.toast("Región cambiada: el juego se reinició");
            }
        }
    }
}
