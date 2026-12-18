//! Ventana de ajustes: ancha y baja, en dos columnas, y siempre dentro de la pantalla.
//! Izquierda: pantalla, sonido y modelo/región. Derecha: controles de teclado.

use eframe::egui::{self, vec2, Align, Align2, Layout, RichText};

use crate::{
    about,
    app::NintendoVerse,
    keys,
    settings::PAD_LABELS,
};

const SCALES: [(u8, &str); 5] = [(0, "Ajustar a la ventana"), (1, "×1"), (2, "×2"), (3, "×3"), (4, "×4")];
const VARIANTS: [(&str, &str); 4] = [
    ("auto", "Automático (según la ROM)"),
    ("ntsc", "NTSC · 60 Hz"),
    ("pal", "PAL · 50 Hz"),
    ("dendy", "Dendy · 50 Hz (solo NES)"),
];

/// Medidas de la ventana según la pantalla: ancha (hasta 760) y nunca más grande que la ventana de la app.
pub fn window_size(screen: egui::Vec2) -> (f32, f32) {
    let w = (screen.x - 40.0).clamp(380.0, 760.0);
    let h = (screen.y - 70.0).max(220.0);
    (w, h)
}

impl NintendoVerse {
    pub fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        let variant_before = self.settings.variant.clone();
        let (width, max_h) = window_size(ctx.screen_rect().size());

        egui::Window::new("Ajustes")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .min_width(width)
            .max_width(width)
            .show(ctx, |ui| {
                ui.set_width(width - 20.0);
                // Si la ventana de la app es muy baja, el contenido se desplaza en vez de salirse.
                egui::ScrollArea::vertical().max_height(max_h - 110.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.columns(2, |cols| {
                        self.settings_left(&mut cols[0]);
                        self.settings_right(&mut cols[1]);
                    });
                });

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Restablecer controles").clicked() {
                        self.settings.reset_keys();
                        self.capturing = None;
                    }
                    if ui.button("Cerrar").clicked() {
                        self.capturing = None;
                        self.settings_open = false;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(about::window_title()).size(12.0).weak());
                    });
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

    fn settings_left(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Pantalla").strong());
        let scale_text = SCALES
            .iter()
            .find(|(v, _)| *v == self.settings.scale)
            .map(|(_, l)| *l)
            .unwrap_or("Ajustar a la ventana");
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
        let variant_text = VARIANTS
            .iter()
            .find(|(v, _)| *v == self.settings.variant)
            .map(|(_, l)| *l)
            .unwrap_or("Automático (según la ROM)");
        egui::ComboBox::from_label("Consola").selected_text(variant_text).show_ui(ui, |ui| {
            for (v, label) in VARIANTS {
                ui.selectable_value(&mut self.settings.variant, v.to_string(), label);
            }
        });
        ui.label(RichText::new("Cambia el reloj, los cuadros por segundo y el audio. Con una partida abierta, se reinicia.").size(12.0).weak());
    }

    fn settings_right(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Controles de teclado").strong());
        egui::Grid::new("keys_grid").num_columns(4).spacing([12.0, 6.0]).show(ui, |ui| {
            for pair in PAD_LABELS.chunks(2) {
                for (name, label) in pair {
                    ui.label(*label);
                    let text = if self.capturing.as_deref() == Some(*name) {
                        "Presiona una tecla…".to_string()
                    } else {
                        keys::pretty(self.settings.keys.get(*name).map(String::as_str).unwrap_or("?"))
                    };
                    if ui.button(text).clicked() {
                        self.capturing = Some(name.to_string());
                    }
                }
                ui.end_row();
            }
        });
        ui.label(RichText::new("También funciona un mando conectado (cruceta o palanca, y los botones principales).").size(12.0).weak());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ancha_pero_nunca_mas_grande_que_la_pantalla() {
        for (sw, sh) in [(1280.0, 800.0), (940.0, 600.0), (700.0, 500.0), (400.0, 300.0)] {
            let (w, h) = window_size(vec2(sw, sh));
            assert!(w <= 760.0);
            assert!(w <= sw - 40.0 || w == 380.0, "{sw}x{sh}: ancho {w}");
            assert!(h <= sh - 70.0 || h == 220.0, "{sw}x{sh}: alto {h}");
        }
        let (w, _) = window_size(vec2(1280.0, 800.0));
        assert_eq!(w, 760.0); // más ancha que antes (~380)
    }
}
