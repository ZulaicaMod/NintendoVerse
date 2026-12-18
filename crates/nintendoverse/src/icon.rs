//! Icono de la ventana: busca un archivo `.ico` y lo convierte a RGBA.
//! Orden de búsqueda: `--icon <ruta>`, luego la carpeta del ejecutable y `covers/`.
//! Nombres preferidos: nintendoverse.ico, icon.ico, app.ico, logo.ico; si no, el primer `.ico`.

use std::{
    fs,
    path::{Path, PathBuf},
};

use eframe::egui::IconData;

const MAX_SIDE: u32 = 128;
const PREFERRED: [&str; 4] = ["nintendoverse.ico", "icon.ico", "app.ico", "logo.ico"];

fn is_ico(p: &Path) -> bool {
    p.is_file() && p.extension().map(|e| e.eq_ignore_ascii_case("ico")).unwrap_or(false)
}

pub fn find(explicit: Option<&str>, dirs: &[&Path]) -> Option<PathBuf> {
    if let Some(p) = explicit.map(PathBuf::from) {
        if p.is_file() {
            return Some(p);
        }
    }
    for dir in dirs {
        let mut icos: Vec<PathBuf> = match fs::read_dir(dir) {
            Ok(rd) => rd.flatten().map(|e| e.path()).filter(|p| is_ico(p)).collect(),
            Err(_) => continue,
        };
        icos.sort();
        let lower = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        for name in PREFERRED {
            if let Some(p) = icos.iter().find(|p| lower(p) == name) {
                return Some(p.clone());
            }
        }
        if let Some(p) = icos.into_iter().next() {
            return Some(p);
        }
    }
    None
}

pub fn load(path: &Path) -> Option<IconData> {
    let bytes = fs::read(path).ok()?;
    decode(&bytes)
}

/// Un .ico guarda varios tamaños: se usa el más grande.
pub fn decode(bytes: &[u8]) -> Option<IconData> {
    let img = largest_png_entry(bytes)
        .or_else(|| image::load_from_memory_with_format(bytes, image::ImageFormat::Ico).ok())?;
    let mut rgba = img.to_rgba8();
    // Algunos sistemas (X11) descartan iconos de ventana muy grandes: se limita a 128 px.
    let (w0, h0) = rgba.dimensions();
    if w0.max(h0) > MAX_SIDE {
        let k = MAX_SIDE as f32 / w0.max(h0) as f32;
        let (nw, nh) = (((w0 as f32 * k).round() as u32).max(1), ((h0 as f32 * k).round() as u32).max(1));
        rgba = image::imageops::resize(&rgba, nw, nh, image::imageops::FilterType::Lanczos3);
    }
    let (width, height) = rgba.dimensions();
    (width > 0 && height > 0).then(|| IconData { rgba: rgba.into_raw(), width, height })
}

fn largest_png_entry(b: &[u8]) -> Option<image::DynamicImage> {
    if b.len() < 6 || b[0..4] != [0, 0, 1, 0] {
        return None;
    }
    let count = u16::from_le_bytes([b[4], b[5]]) as usize;
    let mut best: Option<(u32, usize, usize)> = None; // (área, inicio, tamaño)
    for i in 0..count {
        let e = 6 + i * 16;
        let entry = b.get(e..e + 16)?;
        let dim = |v: u8| if v == 0 { 256u32 } else { v as u32 };
        let area = dim(entry[0]) * dim(entry[1]);
        let size = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let off = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        if off.checked_add(size)? <= b.len() && best.map_or(true, |(a, _, _)| area > a) {
            best = Some((area, off, size));
        }
    }
    let (_, off, size) = best?;
    let data = &b[off..off + size];
    if data.starts_with(b"\x89PNG") {
        image::load_from_memory_with_format(data, image::ImageFormat::Png).ok()
    } else {
        None // BMP dentro del .ico: lo resuelve el decodificador general
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba(rgba));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// .ico con varias imágenes PNG: [(ancho, alto, color)]
    fn ico(parts: &[(u32, u32, [u8; 4])]) -> Vec<u8> {
        let pngs: Vec<Vec<u8>> = parts.iter().map(|&(w, h, c)| png(w, h, c)).collect();
        let mut out = vec![0, 0, 1, 0];
        out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
        let mut off = 6 + 16 * parts.len();
        for (i, p) in parts.iter().enumerate() {
            out.extend_from_slice(&[(p.0 % 256) as u8, (p.1 % 256) as u8, 0, 0, 1, 0, 32, 0]);
            out.extend_from_slice(&(pngs[i].len() as u32).to_le_bytes());
            out.extend_from_slice(&(off as u32).to_le_bytes());
            off += pngs[i].len();
        }
        for p in pngs {
            out.extend(p);
        }
        out
    }

    #[test]
    fn elige_el_tamano_mas_grande() {
        let data = ico(&[(16, 16, [255, 0, 0, 255]), (48, 48, [0, 255, 0, 255]), (32, 32, [0, 0, 255, 255])]);
        let icon = decode(&data).unwrap();
        assert_eq!((icon.width, icon.height), (48, 48));
        assert_eq!(&icon.rgba[0..4], &[0, 255, 0, 255]);
    }

    #[test]
    fn el_256_se_lee_como_256_y_se_reduce_a_128() {
        let data = ico(&[(256, 256, [9, 9, 9, 255])]);
        let icon = decode(&data).unwrap();
        assert_eq!((icon.width, icon.height), (128, 128));
        assert_eq!(icon.rgba.len(), 128 * 128 * 4);
        assert_eq!(&icon.rgba[0..4], &[9, 9, 9, 255]);
    }

    #[test]
    fn basura_no_da_icono() {
        assert!(decode(b"no soy un ico").is_none());
        assert!(decode(&[0, 0, 1, 0, 5, 0]).is_none());
    }

    #[test]
    fn busca_por_nombre_y_orden() {
        let base = std::env::temp_dir().join(format!("nv_icon_test_{}", std::process::id()));
        let covers = base.join("covers");
        fs::create_dir_all(&covers).unwrap();
        let data = ico(&[(16, 16, [1, 2, 3, 255])]);

        assert!(find(None, &[&base, &covers]).is_none());

        fs::write(covers.join("otro.ico"), &data).unwrap();
        assert_eq!(find(None, &[&base, &covers]).unwrap(), covers.join("otro.ico"));

        fs::write(base.join("Z-raro.ico"), &data).unwrap();
        fs::write(base.join("ICON.ICO"), &data).unwrap(); // mayúsculas también
        let hallado = find(None, &[&base, &covers]).unwrap();
        assert_eq!(hallado.file_name().unwrap(), "ICON.ICO");

        fs::write(base.join("nintendoverse.ico"), &data).unwrap();
        assert_eq!(find(None, &[&base, &covers]).unwrap(), base.join("nintendoverse.ico"));

        // la ruta explícita gana
        let ex = covers.join("otro.ico");
        assert_eq!(find(ex.to_str(), &[&base]).unwrap(), ex);
        let _ = fs::remove_dir_all(&base);
    }
}
