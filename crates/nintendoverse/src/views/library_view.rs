//! Biblioteca de juegos de una consola: búsqueda, selección y arranque.

use eframe::egui::{self, pos2, vec2, Align, Color32, CursorIcon, FontId, Key, Layout, Rect, RichText, Sense};

use crate::{
    app::{NintendoVerse, Screen},
    consoles::{ConsoleInfo, CONSOLES},
    gamepad::Nav,
    library::Game,
    widgets::{centered_text, cover_uv, hsl, hue_of, left_text},
};

fn fmt_size(b: u64) -> String {
    if b >= 1_000_000_000 {
        format!("{:.2} GB", b as f64 / 1e9)
    } else if b >= 1_000_000 {
        format!("{:.1} MB", b as f64 / 1e6)
    } else {
        format!("{} KB", (b + 999) / 1000)
    }
}

fn initials(title: &str) -> String {
    title.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase()
}

impl NintendoVerse {
    pub fn library_ui(&mut self, ctx: &egui::Context, nav: &[Nav]) {
        let c: &'static ConsoleInfo = &CONSOLES[self.lib_console];
        let query = self.search.trim().to_lowercase();
        let view: Vec<Game> = self
            .lib_games
            .iter()
            .filter(|g| query.is_empty() || g.title.to_lowercase().contains(&query))
            .cloned()
            .collect();
        if self.sel >= view.len() {
            self.sel = view.len().saturating_sub(1);
        }

        // ---- teclado y mando ----
        let (mut d, mut play, mut back) = (0i32, false, false);
        if !ctx.wants_keyboard_input() && !self.settings_open {
            ctx.input(|i| {
                if i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowRight) {
                    d += 1;
                }
                if i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::ArrowLeft) {
                    d -= 1;
                }
                if i.key_pressed(Key::Enter) {
                    play = true;
                }
                if i.key_pressed(Key::Escape) {
                    back = true;
                }
            });
        }
        for n in nav {
            match n {
                Nav::Up | Nav::Left => d -= 1,
                Nav::Down | Nav::Right => d += 1,
                Nav::Accept => play = true,
                Nav::Back => back = true,
            }
        }
        if d != 0 && !view.is_empty() {
            self.sel = (self.sel as i32 + d).clamp(0, view.len() as i32 - 1) as usize;
            self.sel_changed = true;
        }
        if back {
            self.screen = Screen::Home;
            self.rescan();
            return;
        }
        if play {
            if let Some(g) = view.get(self.sel) {
                self.play_game(self.lib_console, g);
                return;
            }
        }

        // ---- barra superior ----
        let (mut go_back, mut do_add, mut do_refresh) = (false, false, false);
        egui::TopBottomPanel::top("lib_top").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Consolas").clicked() {
                    go_back = true;
                }
                ui.label(RichText::new(c.name).size(24.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Agregar ROM / ISO").clicked() {
                        do_add = true;
                    }
                    if ui.button("Actualizar").clicked() {
                        do_refresh = true;
                    }
                    if ui.button("Ajustes").clicked() {
                        self.settings_open = true;
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Buscar juego…").desired_width(220.0));
                });
            });
            ui.add_space(4.0);
        });

        // ---- lista de juegos ----
        let mut clicked: Option<usize> = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.label(
                RichText::new(format!(
                    "Carpeta de juegos: {}   ·   {} juegos",
                    self.dirs.roms.join(c.id).display(),
                    self.lib_games.len()
                ))
                .size(12.0)
                .weak(),
            );
            ui.add_space(6.0);
            if view.is_empty() {
                ui.add_space(30.0);
                let msg = if self.lib_games.is_empty() {
                    "No hay juegos todavía. Copia tus ROMs a la carpeta indicada arriba (se detectan solas), arrástralas a la ventana o usa «Agregar ROM / ISO»."
                } else {
                    "Sin resultados."
                };
                ui.label(RichText::new(msg).size(16.0).weak());
                return;
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, g) in view.iter().enumerate() {
                        let resp = self.game_card(ui, ctx, g, i == self.sel);
                        if i == self.sel && self.sel_changed {
                            resp.scroll_to_me(None);
                        }
                        if resp.clicked() {
                            clicked = Some(i);
                        }
                    }
                    self.sel_changed = false;
                });
            });
        });

        if go_back {
            self.screen = Screen::Home;
            self.rescan();
        } else if do_add {
            self.pick_files(ctx);
        } else if do_refresh {
            self.rescan();
            self.toast("Biblioteca actualizada");
        } else if let Some(i) = clicked {
            self.sel = i;
            self.play_game(self.lib_console, &view[i]);
        }
    }

    fn game_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, g: &Game, selected: bool) -> egui::Response {
        let (rect, resp) = ui.allocate_exact_size(vec2(336.0, 96.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let p = ui.painter().clone();

        if selected {
            p.rect_filled(rect.expand(2.0), 14.0, Color32::WHITE);
        }
        let bg = if selected {
            Color32::from_rgb(44, 44, 66)
        } else if resp.hovered() {
            Color32::from_rgb(36, 36, 56)
        } else {
            Color32::from_rgb(26, 26, 42)
        };
        p.rect_filled(rect, 12.0, bg);

        // portada
        let thumb = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(60.0, 76.0));
        let cover = g.cover.clone().and_then(|path| self.tex(ctx, &path, 256));
        match cover {
            Some((id, size)) => {
                p.image(id, thumb, cover_uv(size, thumb.size()), Color32::WHITE);
            }
            None => {
                p.rect_filled(thumb, 6.0, hsl(hue_of(&g.title), 0.5, 0.32));
                centered_text(&p, thumb.shrink(3.0), &initials(&g.title), 22.0, Color32::WHITE);
            }
        }

        // textos
        let tx = thumb.max.x + 12.0;
        let tw = rect.max.x - tx - 10.0;
        left_text(&p, Rect::from_min_size(pos2(tx, rect.min.y + 9.0), vec2(tw, 22.0)), &g.title, 16.0, Color32::WHITE);
        left_text(
            &p,
            Rect::from_min_size(pos2(tx, rect.min.y + 33.0), vec2(tw, 30.0)),
            &format!("{} · {}", g.detail, fmt_size(g.size)),
            11.5,
            Color32::from_white_alpha(140),
        );

        // etiqueta de compatibilidad
        let (label, bg_tag) = if g.playable {
            ("Compatible", Color32::from_rgb(31, 120, 75))
        } else {
            ("No compatible aún", Color32::from_rgb(150, 40, 50))
        };
        let galley = p.layout_no_wrap(label.to_string(), FontId::proportional(11.0), Color32::WHITE);
        let gs = galley.size();
        let tag = Rect::from_min_size(pos2(tx, rect.max.y - 26.0), gs + vec2(16.0, 6.0));
        p.rect_filled(tag, tag.height() / 2.0, bg_tag);
        p.galley(tag.center() - gs / 2.0, galley, Color32::WHITE);

        resp
    }
}
