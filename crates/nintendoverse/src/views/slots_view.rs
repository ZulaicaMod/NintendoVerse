//! Estados guardados: 8 espacios por juego (miniatura, fecha, Guardar / Cargar / Borrar).

use std::{fs, path::PathBuf};

use eframe::egui::{self, vec2, Align2, Color32, RichText, Sense, Stroke};
use emu_core::STATE_SLOTS;

use crate::{
    app::{NintendoVerse, SlotView},
    session::StateReply,
    states,
    widgets::{fit_rect, uv_full},
};

enum Action {
    Save(usize),
    Load(usize),
    Delete(usize),
    Select(usize),
}

impl NintendoVerse {
    fn slot_file(&self, slot: usize) -> Option<PathBuf> {
        let c = self.current.as_ref()?;
        Some(states::slot_path(&self.dirs.saves, c.console_id, &c.file, slot))
    }

    /// Vuelve a leer los 8 espacios del disco.
    pub fn refresh_slots(&mut self, ctx: &egui::Context) {
        self.slots_dirty = false;
        let Some(console_id) = self.current.as_ref().map(|c| c.console_id) else { return };
        for i in 0..STATE_SLOTS {
            self.slots[i] = None;
            let Some(path) = self.slot_file(i) else { continue };
            if !path.is_file() {
                continue;
            }
            if let Ok((info, _)) = states::read(&path, console_id) {
                let img = egui::ColorImage::from_rgba_unmultiplied([info.thumb_w, info.thumb_h], &info.thumb_rgba);
                let tex = ctx.load_texture(format!("slot{i}"), img, egui::TextureOptions::NEAREST);
                self.slots[i] = Some(SlotView { tex, timestamp: info.timestamp });
            }
        }
    }

    pub fn save_slot(&mut self, slot: usize) {
        match &self.session {
            Some(s) if s.can_state => {
                s.request_save(slot);
                self.slot_sel = slot;
            }
            Some(_) => self.toast("Esta consola aún no admite estados guardados"),
            None => {}
        }
    }

    pub fn load_slot(&mut self, slot: usize) {
        let (Some(console_id), Some(path)) = (self.current.as_ref().map(|c| c.console_id), self.slot_file(slot)) else {
            return;
        };
        if !path.is_file() {
            self.toast(format!("El espacio {} está vacío", slot + 1));
            return;
        }
        match states::read(&path, console_id) {
            Ok((_, payload)) => {
                if let Some(s) = &self.session {
                    s.request_load(slot, payload);
                    self.slot_sel = slot;
                }
            }
            Err(e) => self.toast(e),
        }
    }

    fn delete_slot(&mut self, slot: usize) {
        if let Some(path) = self.slot_file(slot) {
            let _ = fs::remove_file(path);
            self.slots_dirty = true;
            self.toast(format!("Espacio {} borrado", slot + 1));
        }
    }

    /// Recoge las respuestas del hilo de emulación (guardado hecho, carga hecha, error).
    pub fn poll_state_replies(&mut self) {
        let mut replies = Vec::new();
        if let Some(s) = &self.session {
            while let Some(r) = s.poll_reply() {
                replies.push(r);
            }
        }
        for r in replies {
            match r {
                StateReply::Saved { slot, payload, rgba, w, h } => {
                    let (Some(c), Some(path)) = (self.current.as_ref(), self.slot_file(slot)) else { continue };
                    let bytes = states::encode(c.console_id, &payload, &rgba, w, h, states::now());
                    match states::write(&path, &bytes) {
                        Ok(()) => {
                            self.slots_dirty = true;
                            self.toast(format!("Estado guardado en el espacio {}", slot + 1));
                        }
                        Err(e) => self.toast(format!("No se pudo guardar el estado: {e}")),
                    }
                }
                StateReply::Loaded(slot) => self.toast(format!("Estado {} cargado", slot + 1)),
                StateReply::Failed(e) => self.toast(e),
            }
        }
    }

    pub fn slots_window(&mut self, ctx: &egui::Context) {
        if !self.slots_open || self.current.is_none() {
            return;
        }
        if self.slots_dirty {
            self.refresh_slots(ctx);
        }
        let can_state = self.session.as_ref().is_some_and(|s| s.can_state);
        let now = states::now();
        let mut open = true;
        let mut action: Option<Action> = None;

        egui::Window::new("Estados guardados")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                if !can_state {
                    ui.label("Esta consola aún no admite estados guardados.");
                    return;
                }
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                egui::Grid::new("slots_grid").num_columns(4).spacing([8.0, 8.0]).show(ui, |ui| {
                    for i in 0..STATE_SLOTS {
                        let selected = i == self.slot_sel;
                        let stroke = if selected {
                            Stroke::new(2.0_f32, Color32::from_rgb(230, 0, 18))
                        } else {
                            Stroke::new(1.0_f32, Color32::from_gray(60))
                        };
                        egui::Frame::none().stroke(stroke).rounding(6.0).inner_margin(6.0).show(ui, |ui| {
                            ui.set_width(160.0);
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new(format!("Espacio {}", i + 1)).strong());
                                let (rect, resp) = ui.allocate_exact_size(vec2(160.0, 90.0), Sense::click());
                                ui.painter().rect_filled(rect, 3.0, Color32::BLACK);
                                match &self.slots[i] {
                                    Some(v) => {
                                        let r = fit_rect(v.tex.size_vec2(), rect);
                                        ui.painter().image(v.tex.id(), r, uv_full(), Color32::WHITE);
                                    }
                                    None => {
                                        ui.painter().text(
                                            rect.center(),
                                            Align2::CENTER_CENTER,
                                            "Vacío",
                                            egui::FontId::proportional(14.0),
                                            Color32::from_gray(120),
                                        );
                                    }
                                }
                                if resp.clicked() {
                                    action = Some(Action::Select(i));
                                }
                                let when = self.slots[i].as_ref().map(|v| states::age_text(v.timestamp, now));
                                ui.label(RichText::new(when.as_deref().unwrap_or("—")).size(12.0).weak());
                                let busy = self.slots[i].is_some();
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    ui.spacing_mut().button_padding = vec2(5.0, 2.0);
                                    if ui.add(egui::Button::new(RichText::new("Guardar").size(12.0))).clicked() {
                                        action = Some(Action::Save(i));
                                    }
                                    if ui.add_enabled(busy, egui::Button::new(RichText::new("Cargar").size(12.0))).clicked() {
                                        action = Some(Action::Load(i));
                                    }
                                    if ui.add_enabled(busy, egui::Button::new(RichText::new("Borrar").size(12.0))).clicked() {
                                        action = Some(Action::Delete(i));
                                    }
                                });
                            });
                        });
                        if i % 4 == 3 {
                            ui.end_row();
                        }
                    }
                });
                ui.label(RichText::new("Teclas: 1–8 eligen el espacio · F5 guarda · F7 carga").size(12.0).weak());
            });

        match action {
            Some(Action::Save(i)) => self.save_slot(i),
            Some(Action::Load(i)) => self.load_slot(i),
            Some(Action::Delete(i)) => self.delete_slot(i),
            Some(Action::Select(i)) => self.slot_sel = i,
            None => {}
        }
        if !open {
            self.slots_open = false;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(30)); // refresca "hace X min"
    }
}
