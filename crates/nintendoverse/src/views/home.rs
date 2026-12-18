//! Pantalla principal: ruleta 2D horizontal (abajo), mosaico de juegos (izquierda)
//! e información de la consola (derecha).

use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Align, Color32, CursorIcon, FontId, Key, Layout, Rect, RichText, Sense, Shape, Stroke};

use crate::{
    app::NintendoVerse,
    consoles::{ConsoleInfo, CONSOLES},
    gamepad::Nav,
    widgets::{centered_text, cover_uv, desaturate, fit_rect, hsl, hue_of, left_text, mix, pack, pill, rgb, uv_full},
};

const MOSAIC_MAX: usize = 30;
const SHAPES: [(usize, usize); 10] = [(2, 2), (1, 1), (1, 1), (2, 1), (1, 1), (1, 2), (1, 1), (1, 1), (2, 1), (1, 1)];
const RED: Color32 = Color32::from_rgb(230, 0, 18);

impl NintendoVerse {
    pub fn home_ui(&mut self, ctx: &egui::Context, nav: &[Nav]) {
        // ---- teclado y mando ----
        let mut step = 0i32;
        let mut enter = false;
        if !ctx.wants_keyboard_input() && !self.settings_open {
            ctx.input(|i| {
                if i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::A) {
                    step -= 1;
                }
                if i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::D) {
                    step += 1;
                }
                if i.key_pressed(Key::Enter) {
                    enter = true;
                }
            });
        }
        for n in nav {
            match n {
                Nav::Left => step -= 1,
                Nav::Right => step += 1,
                Nav::Accept => enter = true,
                _ => {}
            }
        }
        if step != 0 {
            self.rotate(step);
        }
        if enter {
            self.enter_selected();
        }

        // ---- diseño ----
        let c: &'static ConsoleInfo = &CONSOLES[self.idx];
        let info_w = (ctx.screen_rect().width() * 0.36).clamp(330.0, 520.0);
        let tint = mix(rgb(c.colors.0), Color32::from_rgb(20, 20, 32), 0.62);
        let info_frame = egui::Frame::none()
            .fill(tint)
            .rounding(18.0)
            .inner_margin(egui::Margin::same(20.0))
            .outer_margin(egui::Margin::same(8.0));

        egui::TopBottomPanel::top("home_top").show(ctx, |ui| self.draw_topbar(ui, ctx));

        egui::TopBottomPanel::bottom("home_wheel")
            .exact_height(268.0)
            .frame(egui::Frame::none().fill(Color32::from_rgb(10, 10, 18)))
            .show(ctx, |ui| {
                self.draw_wheel(ui, ctx);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Flechas o A / D para girar · Enter para entrar · arrastra ROMs o ISOs a la ventana para agregarlas")
                            .size(12.0)
                            .weak(),
                    );
                });
            });

        egui::SidePanel::right("home_info")
            .exact_width(info_w)
            .resizable(false)
            .frame(info_frame)
            .show(ctx, |ui| self.draw_info(ui, ctx));

        egui::CentralPanel::default().show(ctx, |ui| self.draw_mosaic(ui, ctx));
    }

    fn draw_topbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let logo = self.brand_logo.clone().and_then(|p| self.tex(ctx, &p, 256));
            if let Some((id, size)) = logo {
                let h = 40.0;
                ui.image((id, vec2(size.x / size.y * h, h)));
            } else {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("Nintendo").size(30.0).strong());
                ui.label(RichText::new("Verse").size(30.0).strong().color(RED));
            }
            ui.add_space(6.0);
            ui.label(RichText::new(crate::about::APP_VERSION).size(13.0).weak());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Ajustes").clicked() {
                    self.settings_open = true;
                }
                if ui.button("Agregar ROM / ISO").clicked() {
                    self.pick_files(ctx);
                }
            });
        });
        ui.add_space(4.0);
    }

    // ------------------------------------------------------------------
    // Ruleta 2D horizontal: los paneles se salen por los bordes de la ventana
    // ------------------------------------------------------------------
    fn draw_wheel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let n = CONSOLES.len();
        let nf = n as f32;
        let (resp, painter) = ui.allocate_painter(vec2(ui.available_width(), 220.0), Sense::click_and_drag());
        let rect = resp.rect;

        let cw = (rect.width() * 0.26).clamp(250.0, 390.0);
        let ch = cw * 0.58;
        let spacing = cw + 28.0;

        // animación suave hacia la consola elegida (por el camino más corto)
        let mut delta = self.idx as f32 - self.wheel_pos;
        delta = (delta + nf / 2.0).rem_euclid(nf) - nf / 2.0;
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        self.wheel_pos = (self.wheel_pos + delta * (1.0 - (-12.0 * dt).exp())).rem_euclid(nf);
        if delta.abs() > 0.002 {
            ctx.request_repaint();
        }
        let pos = self.wheel_pos;

        let offset = move |i: usize| -> f32 { (i as f32 - pos + nf / 2.0).rem_euclid(nf) - nf / 2.0 };
        let center_y = rect.center().y;
        let center_x = rect.center().x;
        let card_rect = move |o: f32| -> Rect {
            let scale = 1.0 - 0.14 * o.abs().min(1.0);
            Rect::from_center_size(pos2(center_x + o * spacing, center_y), vec2(cw, ch) * scale)
        };

        // logos (si hay imagen en covers/<id>.png)
        let logo_paths = self.logo_paths.clone();
        let logos: Vec<Option<(egui::TextureId, egui::Vec2)>> = (0..n)
            .map(|i| logo_paths.get(i).cloned().flatten().and_then(|p| self.tex(ctx, &p, 512)))
            .collect();

        // se dibujan de lejos a cerca, para que la elegida quede arriba
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|a, b| offset(*b).abs().partial_cmp(&offset(*a).abs()).unwrap_or(std::cmp::Ordering::Equal));

        for &i in &order {
            let o = offset(i);
            let a = o.abs();
            let card = card_rect(o);
            if card.max.x < rect.min.x - 4.0 || card.min.x > rect.max.x + 4.0 {
                continue; // fuera de la pantalla
            }
            let scale = 1.0 - 0.14 * a.min(1.0);
            let alpha = (1.0 - 0.38 * a.min(1.0)).clamp(0.3, 1.0);
            let c = &CONSOLES[i];

            let mut base = mix(rgb(c.colors.0), rgb(c.colors.1), 0.2);
            if !c.available() {
                base = desaturate(base, 0.55);
            }
            if a < 0.5 {
                painter.rect_filled(card.expand(3.0), 24.0, Color32::WHITE);
            }
            painter.rect_filled(card, 22.0, base.gamma_multiply(alpha));

            // nombre completo en una franja inferior
            let band = Rect::from_min_max(
                pos2(card.min.x + 8.0 * scale, card.max.y - ch * 0.30 * scale),
                pos2(card.max.x - 8.0 * scale, card.max.y - 8.0 * scale),
            );
            painter.rect_filled(band, 14.0 * scale, Color32::from_black_alpha((120.0 * alpha) as u8));
            centered_text(&painter, band.shrink(4.0), c.name, 15.0 * scale, Color32::WHITE.gamma_multiply(alpha));

            // logo (imagen) o nombre corto
            let area = Rect::from_min_max(
                pos2(card.min.x + 14.0, card.min.y + 34.0 * scale),
                pos2(card.max.x - 14.0, band.min.y - 6.0),
            );
            match logos[i] {
                Some((id, size)) => {
                    painter.image(id, fit_rect(size, area), uv_full(), Color32::WHITE.gamma_multiply(alpha));
                }
                None => {
                    painter.text(
                        area.center(),
                        egui::Align2::CENTER_CENTER,
                        c.short,
                        FontId::proportional(54.0 * scale),
                        Color32::WHITE.gamma_multiply(alpha),
                    );
                }
            }

            // estado
            let (label, bg, fg) = if c.available() {
                ("DISPONIBLE", Color32::from_rgb(31, 163, 91), Color32::WHITE)
            } else {
                ("PRÓXIMAMENTE", Color32::from_rgb(245, 166, 35), Color32::from_rgb(32, 20, 0))
            };
            let galley = painter.layout_no_wrap(label.to_string(), FontId::proportional(11.0), fg);
            let gs = galley.size();
            let pill_rect = Rect::from_min_size(
                pos2(card.max.x - gs.x - 28.0 * scale, card.min.y + 10.0 * scale),
                gs + vec2(18.0, 7.0),
            );
            painter.rect_filled(pill_rect, pill_rect.height() / 2.0, bg.gamma_multiply(alpha));
            painter.galley(pill_rect.center() - gs / 2.0, galley, fg);
        }

        // ---- flechas ----
        let mut arrow = 0i32;
        for dir in [-1i32, 1] {
            let x = if dir < 0 { rect.min.x + 36.0 } else { rect.max.x - 36.0 };
            let r = Rect::from_center_size(pos2(x, center_y), vec2(48.0, 48.0));
            let rr = ui.interact(r, ui.id().with(("wheel_arrow", dir)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let bg = if rr.hovered() { Color32::from_black_alpha(230) } else { Color32::from_black_alpha(170) };
            painter.circle_filled(r.center(), 24.0, bg);
            let s = dir as f32;
            let pts = vec![
                pos2(x - 5.0 * s, center_y - 10.0),
                pos2(x - 5.0 * s, center_y + 10.0),
                pos2(x + 8.0 * s, center_y),
            ];
            painter.add(Shape::convex_polygon(pts, Color32::WHITE, Stroke::NONE));
            if rr.clicked() {
                arrow = dir;
            }
        }

        // ---- clic, arrastre y rueda ----
        if resp.hovered() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
            let sc = ctx.input(|i| i.smooth_scroll_delta);
            let d = if sc.x.abs() > sc.y.abs() { sc.x } else { sc.y };
            if d.abs() > 4.0 && self.last_scroll.elapsed() > Duration::from_millis(220) {
                arrow = if d < 0.0 { 1 } else { -1 };
                self.last_scroll = Instant::now();
            }
        }
        if resp.dragged() {
            self.drag_accum += resp.drag_delta().x;
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
        if resp.drag_stopped() {
            if self.drag_accum.abs() > 60.0 {
                arrow = if self.drag_accum < 0.0 { 1 } else { -1 };
            }
            self.drag_accum = 0.0;
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                let hit = order.iter().rev().copied().find(|&i| card_rect(offset(i)).contains(p));
                match hit {
                    Some(i) if i == self.idx => self.enter_selected(),
                    Some(i) => {
                        let step = (i as i32 - self.idx as i32 + n as i32 / 2).rem_euclid(n as i32) - n as i32 / 2;
                        self.rotate(step);
                    }
                    None => {}
                }
            }
        }
        if arrow != 0 {
            self.rotate(arrow);
        }
    }

    // ------------------------------------------------------------------
    // Información de la consola (derecha)
    // ------------------------------------------------------------------
    fn draw_info(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let c: &'static ConsoleInfo = &CONSOLES[self.idx];
        let logo = self.logo_paths.get(self.idx).cloned().flatten().and_then(|p| self.tex(ctx, &p, 256));
        let count = self.home_counts.get(self.idx).copied().unwrap_or(0);
        let mut enter = false;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.label(RichText::new("INFORMACIÓN DE LA CONSOLA").size(11.0).weak());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                match logo {
                    Some((id, size)) => {
                        let k = (92.0 / size.x).min(60.0 / size.y);
                        ui.image((id, size * k));
                    }
                    None => {
                        ui.label(RichText::new(c.short).size(34.0).strong());
                    }
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(c.name).size(22.0).strong());
                    ui.label(RichText::new(format!("{} · {} · {}", c.maker, c.year, c.tagline)).size(13.0).weak());
                });
            });

            ui.add_space(8.0);
            if c.available() {
                pill(ui, "DISPONIBLE", Color32::from_rgb(31, 163, 91), Color32::WHITE);
            } else {
                pill(ui, "PRÓXIMAMENTE", Color32::from_rgb(245, 166, 35), Color32::from_rgb(32, 20, 0));
            }
            ui.add_space(8.0);
            ui.label(c.description);
            if !c.available() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Todavía no hay emulador para esta consola. Ve guardando sus juegos en la carpeta indicada y aparecerán aquí cuando esté listo.")
                        .color(Color32::from_rgb(245, 190, 90)),
                );
            }

            ui.add_space(10.0);
            egui::Grid::new("specs").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
                let mut row = |k: &str, v: String| {
                    ui.label(RichText::new(k).weak());
                    ui.label(v);
                    ui.end_row();
                };
                row("CPU", c.cpu.to_string());
                row("Video", c.video.to_string());
                row(
                    "Núcleo",
                    match c.core_name {
                        Some(n) => format!("{n} · detectado"),
                        None => "No instalado (en desarrollo)".to_string(),
                    },
                );
                row("Formatos", c.formats().iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join("  "));
                if !c.models.is_empty() {
                    row("Modelos", c.models.join(" · "));
                }
                row("Juegos guardados", count.to_string());
                row("Carpeta", format!("roms/{}", c.id));
            });

            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                let feats: Vec<&str> = if c.features.is_empty() { vec!["En desarrollo"] } else { c.features.to_vec() };
                for f in feats {
                    egui::Frame::none()
                        .fill(Color32::from_white_alpha(24))
                        .rounding(10.0)
                        .inner_margin(egui::Margin::symmetric(9.0, 3.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(f).size(12.0));
                        });
                }
            });

            ui.add_space(16.0);
            let label = if c.available() { "Entrar" } else { "PRÓXIMAMENTE" };
            let button = egui::Button::new(RichText::new(label).size(18.0).strong())
                .fill(if c.available() { RED } else { Color32::from_gray(60) })
                .min_size(vec2(200.0, 44.0));
            if ui.add_enabled(c.available(), button).clicked() {
                enter = true;
            }
        });

        if enter {
            self.enter_selected();
        }
    }

    // ------------------------------------------------------------------
    // Mosaico de juegos (izquierda)
    // ------------------------------------------------------------------
    fn draw_mosaic(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let c: &'static ConsoleInfo = &CONSOLES[self.idx];
        let games = std::mem::take(&mut self.home_games);
        ui.label(RichText::new(format!("JUEGOS DE {} · {}", c.short.to_uppercase(), games.len())).size(11.0).weak());
        ui.add_space(4.0);

        let mut open_file: Option<String> = None;
        let mut soon_clicked = false;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let avail_w = ui.available_width();
            let gap = 8.0;
            let cols = (((avail_w + gap) / (112.0 + gap)).floor() as usize).max(1);
            let ts = (avail_w - gap * (cols as f32 - 1.0)) / cols as f32;

            let spans: Vec<(usize, usize)> = if games.is_empty() {
                vec![(2, 2), (1, 1), (1, 1), (1, 1), (1, 1), (1, 1)]
            } else {
                (0..games.len().min(MOSAIC_MAX)).map(|i| SHAPES[i % SHAPES.len()]).collect()
            };
            let (positions, rows) = pack(cols, &spans);
            let total_h = (rows as f32 * (ts + gap) - gap).max(1.0);
            let (area, _) = ui.allocate_exact_size(vec2(avail_w, total_h), Sense::hover());
            let painter = ui.painter().clone();

            for (k, (&(col, row), &(w, h))) in positions.iter().zip(spans.iter()).enumerate() {
                let r = Rect::from_min_size(
                    area.min + vec2(col as f32 * (ts + gap), row as f32 * (ts + gap)),
                    vec2(w as f32 * ts + (w as f32 - 1.0) * gap, h as f32 * ts + (h as f32 - 1.0) * gap),
                );
                if !ui.clip_rect().intersects(r) {
                    continue;
                }

                if games.is_empty() {
                    painter.rect_filled(r, 8.0, Color32::from_white_alpha(10));
                    painter.rect_stroke(r, 8.0, Stroke::new(1.5_f32, Color32::from_white_alpha(46)));
                    if k == 0 {
                        if c.available() {
                            centered_text(
                                &painter,
                                r.shrink(14.0),
                                "Aún no hay juegos.\nArrastra tus ROMs aquí o usa «Agregar ROM / ISO».",
                                15.0,
                                Color32::from_white_alpha(170),
                            );
                        } else {
                            centered_text(&painter, r.shrink(10.0), "PRÓXIMAMENTE", 22.0, Color32::from_rgb(245, 166, 35));
                        }
                    } else {
                        centered_text(&painter, r, "+", 26.0, Color32::from_white_alpha(60));
                    }
                    continue;
                }

                let g = &games[k];
                let resp = ui
                    .interact(r, ui.id().with(("tile", k)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let hovered = resp.hovered();
                let rr = if hovered { r.expand(2.0) } else { r };

                let cover = g.cover.clone().and_then(|p| self.tex(ctx, &p, 384));
                match cover {
                    Some((id, size)) => {
                        painter.image(id, rr, cover_uv(size, rr.size()), Color32::WHITE);
                        let cap = Rect::from_min_max(pos2(rr.min.x, rr.max.y - 28.0), rr.max);
                        painter.rect_filled(cap, 0.0, Color32::from_black_alpha(170));
                        left_text(&painter, cap.shrink2(vec2(6.0, 4.0)), &g.title, 11.5, Color32::WHITE);
                    }
                    None => {
                        let hue = hue_of(&g.title);
                        painter.rect_filled(rr, 8.0, hsl(hue, 0.5, 0.30));
                        centered_text(&painter, rr.shrink(8.0), &g.title, 13.0, Color32::WHITE);
                    }
                }
                if hovered {
                    painter.rect_stroke(rr, 8.0, Stroke::new(2.0_f32, Color32::WHITE));
                }
                if resp.clicked() {
                    if c.available() {
                        open_file = Some(g.file.clone());
                    } else {
                        soon_clicked = true;
                    }
                }
            }

            if games.len() > MOSAIC_MAX {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("+{} juegos más en la biblioteca", games.len() - MOSAIC_MAX)).weak());
            }
        });

        self.home_games = games;
        if let Some(f) = open_file {
            self.open_library(self.idx, Some(f));
        } else if soon_clicked {
            self.toast(format!("{}: PRÓXIMAMENTE", c.short));
        }
    }
}
