//! Utilidades de dibujo y color.

use eframe::egui::{self, pos2, vec2, Color32, FontId, Painter, Rect, Sense, Vec2};

pub fn rgb(c: (u8, u8, u8)) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Acerca el color al gris (para las consolas que aún no están listas).
pub fn desaturate(c: Color32, amount: f32) -> Color32 {
    let gray = ((c.r() as f32 + c.g() as f32 + c.b() as f32) / 3.0) as u8;
    mix(c, Color32::from_rgb(gray, gray, gray), amount)
}

pub fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h % 360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let u = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(u(r), u(g), u(b))
}

pub fn hue_of(s: &str) -> f32 {
    let mut h: u32 = 0;
    for ch in s.chars() {
        h = h.wrapping_mul(31).wrapping_add(ch as u32) % 360;
    }
    h as f32
}

pub fn uv_full() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

/// Zona de la textura que cubre `target` sin deformarse (recorta los bordes).
pub fn cover_uv(tex: Vec2, target: Vec2) -> Rect {
    let ta = tex.x / tex.y;
    let ra = target.x / target.y;
    if ta > ra {
        let w = ra / ta;
        Rect::from_min_max(pos2((1.0 - w) / 2.0, 0.0), pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = ta / ra;
        Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
    }
}

/// Rectángulo más grande con la proporción de `size` que cabe en `area`.
pub fn fit_rect(size: Vec2, area: Rect) -> Rect {
    let s = (area.width() / size.x).min(area.height() / size.y);
    Rect::from_center_size(area.center(), size * s)
}

/// Texto centrado y partido en líneas dentro de `rect`.
pub fn centered_text(painter: &Painter, rect: Rect, text: &str, size: f32, color: Color32) {
    let galley = painter.layout(text.to_owned(), FontId::proportional(size), color, rect.width());
    let pos = rect.center() - galley.size() / 2.0;
    painter.with_clip_rect(rect).galley(pos, galley, color);
}

/// Texto alineado a la izquierda y partido en líneas dentro de `rect`.
pub fn left_text(painter: &Painter, rect: Rect, text: &str, size: f32, color: Color32) {
    let galley = painter.layout(text.to_owned(), FontId::proportional(size), color, rect.width());
    painter.with_clip_rect(rect).galley(rect.min, galley, color);
}

/// Etiqueta redondeada (por ejemplo DISPONIBLE / PRÓXIMAMENTE).
pub fn pill(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(12.0), fg);
    let gs = galley.size();
    let (rect, _) = ui.allocate_exact_size(gs + vec2(22.0, 10.0), Sense::hover());
    ui.painter().rect_filled(rect, rect.height() / 2.0, bg);
    ui.painter().galley(rect.center() - gs / 2.0, galley, fg);
}

/// Acomoda piezas de varios tamaños (ancho, alto) en una cuadrícula de `cols` columnas,
/// rellenando huecos. Devuelve la posición (columna, fila) de cada pieza y las filas usadas.
pub fn pack(cols: usize, spans: &[(usize, usize)]) -> (Vec<(usize, usize)>, usize) {
    let cols = cols.max(1);
    let mut occupied: Vec<Vec<bool>> = Vec::new();
    let mut out = Vec::with_capacity(spans.len());
    let mut rows = 0;
    for &(w, h) in spans {
        let w = w.clamp(1, cols);
        let h = h.max(1);
        'search: for r in 0.. {
            while occupied.len() < r + h {
                occupied.push(vec![false; cols]);
            }
            for c in 0..=(cols - w) {
                let free = (0..h).all(|dr| (0..w).all(|dc| !occupied[r + dr][c + dc]));
                if free {
                    for dr in 0..h {
                        for dc in 0..w {
                            occupied[r + dr][c + dc] = true;
                        }
                    }
                    out.push((c, r));
                    rows = rows.max(r + h);
                    break 'search;
                }
            }
        }
    }
    (out, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_mosaico_rellena_huecos_sin_solaparse() {
        let spans = [(2, 2), (1, 1), (1, 1), (2, 1), (1, 2), (1, 1)];
        let (pos, rows) = pack(4, &spans);
        let mut used = std::collections::HashSet::new();
        for (&(c, r), &(w, h)) in pos.iter().zip(spans.iter()) {
            assert!(c + w <= 4 && r + h <= rows);
            for dr in 0..h {
                for dc in 0..w {
                    assert!(used.insert((c + dc, r + dr)), "celda repetida");
                }
            }
        }
    }
}
