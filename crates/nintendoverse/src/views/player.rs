//! Pantalla de juego: video, controles, pausa, reinicio y pantalla completa.

use eframe::egui::{self, vec2, Align, Color32, Key, Layout, Rect, RichText};

use crate::{
    app::NintendoVerse,
    settings::PAD_BITS,
    widgets::uv_full,
};

impl NintendoVerse {
    pub fn player_ui(&mut self, ctx: &egui::Context, pad_mask: u16) {
        // que ningún botón de la barra conserve el foco (Enter/Espacio son botones del juego)
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });

        let busy = self.capturing.is_some() || self.settings_open;
        let (mut leave, mut toggle_pause, mut toggle_full, mut toggle_mute, mut reset) = (false, false, false, false, false);
        let (mut quick_save, mut quick_load, mut pick_slot): (bool, bool, Option<usize>) = (false, false, None);
        self.poll_state_replies();

        // ---- atajos ----
        if self.settings_open {
            if self.capturing.is_none() && ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.settings_open = false;
            }
        } else if self.capturing.is_none() {
            ctx.input(|i| {
                if i.key_pressed(Key::Escape) {
                    leave = true;
                }
                if i.key_pressed(Key::P) && !self.settings.is_mapped(Key::P) {
                    toggle_pause = true;
                }
                if i.key_pressed(Key::F) && !self.settings.is_mapped(Key::F) {
                    toggle_full = true;
                }
                if i.key_pressed(Key::M) && !self.settings.is_mapped(Key::M) {
                    toggle_mute = true;
                }
                if i.key_pressed(Key::F5) && !self.settings.is_mapped(Key::F5) {
                    quick_save = true;
                }
                if i.key_pressed(Key::F7) && !self.settings.is_mapped(Key::F7) {
                    quick_load = true;
                }
                for (n, k) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8]
                    .into_iter()
                    .enumerate()
                {
                    if i.key_pressed(k) && !self.settings.is_mapped(k) {
                        pick_slot = Some(n);
                    }
                }
            });
        }

        // ---- botones del juego: teclado + mando ----
        let mut mask = pad_mask;
        if !busy {
            ctx.input(|i| {
                for (name, bit) in PAD_BITS {
                    if let Some(k) = self.settings.key_for(name) {
                        if i.key_down(k) {
                            mask |= bit;
                        }
                    }
                }
            });
        }
        if let Some(s) = &self.session {
            s.set_input(mask);
        }

        // ---- último cuadro → textura ----
        let mut fresh = false;
        if let Some(s) = &self.session {
            fresh = s.take_frame(&mut self.frame_seq, &mut self.frame_buf);
            self.frame_size = (s.width, s.height);
        }
        if fresh || (self.tex_smooth != self.settings.smooth && !self.frame_buf.is_empty()) {
            let (w, h) = self.frame_size;
            if self.frame_buf.len() == w * h * 4 {
                let opts = if self.settings.smooth { egui::TextureOptions::LINEAR } else { egui::TextureOptions::NEAREST };
                let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &self.frame_buf);
                if let Some(t) = self.frame_tex.as_mut() {
                    t.set(img, opts);
                } else {
                    self.frame_tex = Some(ctx.load_texture("frame", img, opts));
                }
                self.tex_smooth = self.settings.smooth;
            }
        }

        let (title, info) = match &self.session {
            Some(s) => {
                let (fps, variant) = s.live();
                (s.title.clone(), format!("{} · {} · {:.0} FPS", s.console_name, variant.to_uppercase(), fps))
            }
            None => (String::new(), String::new()),
        };

        // ---- barras (se ocultan en pantalla completa) ----
        if !self.fullscreen {
            egui::TopBottomPanel::top("player_top").show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("Biblioteca").clicked() {
                        leave = true;
                    }
                    ui.label(RichText::new(&title).size(20.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Ajustes").clicked() {
                            self.settings_open = true;
                        }
                        if ui.button("Estados").clicked() {
                            self.slots_open = !self.slots_open;
                            self.slots_dirty = true;
                        }
                        if ui.button("Pantalla completa").clicked() {
                            toggle_full = true;
                        }
                        if ui.button("Reiniciar").clicked() {
                            reset = true;
                        }
                        if ui.button(if self.paused { "Continuar" } else { "Pausa" }).clicked() {
                            toggle_pause = true;
                        }
                        if self.settings.show_fps {
                            ui.label(RichText::new(&info).monospace().color(Color32::from_rgb(120, 230, 140)));
                        }
                    });
                });
                ui.add_space(4.0);
            });
            egui::TopBottomPanel::bottom("player_help").show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Esc: salir · P: pausa · M: silencio · F: pantalla completa · F5/F7: guardar/cargar estado · 1-8: espacio")
                            .size(12.0)
                            .weak(),
                    );
                });
            });
        }

        // ---- imagen del juego ----
        egui::CentralPanel::default().frame(egui::Frame::none().fill(Color32::BLACK)).show(ctx, |ui| {
            let avail = ui.available_rect_before_wrap();
            match &self.frame_tex {
                Some(tex) => {
                    let (w, h) = (self.frame_size.0 as f32, self.frame_size.1 as f32);
                    let scale = match self.settings.scale {
                        0 => (avail.width() / w).min(avail.height() / h),
                        k => k as f32,
                    };
                    let rect = Rect::from_center_size(avail.center(), vec2(w, h) * scale);
                    ui.painter().image(tex.id(), rect, uv_full(), Color32::WHITE);
                }
                None => {
                    ui.painter().text(
                        avail.center(),
                        egui::Align2::CENTER_CENTER,
                        "Cargando…",
                        egui::FontId::proportional(22.0),
                        Color32::from_gray(160),
                    );
                }
            }
        });

        // ---- acciones ----
        if toggle_pause {
            self.paused = !self.paused;
            if let Some(s) = &self.session {
                s.set_paused(self.paused);
            }
        }
        if reset {
            if let Some(s) = &self.session {
                s.reset();
            }
            self.toast("Juego reiniciado");
        }
        if toggle_mute {
            self.settings.mute = !self.settings.mute;
            let msg = if self.settings.mute { "Silenciado" } else { "Sonido activado" };
            self.toast(msg);
        }
        if let Some(n) = pick_slot {
            self.slot_sel = n;
            self.toast(format!("Espacio {} elegido", n + 1));
        }
        if quick_save {
            self.save_slot(self.slot_sel);
        }
        if quick_load {
            self.load_slot(self.slot_sel);
        }
        if toggle_full {
            self.fullscreen = !self.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
        if leave {
            self.stop_game(ctx);
        }
    }
}
