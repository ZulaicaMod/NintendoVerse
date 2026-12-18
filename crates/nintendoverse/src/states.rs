//! Espacios de guardado (8 por juego): `saves/<consola>/<juego>/slot1.nvs` … `slot8.nvs`.
//! Cada archivo lleva la consola, la fecha, una miniatura y la foto del núcleo (`Console::save_state`).

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use emu_core::{StateReader, StateWriter};

const MAGIC: &[u8] = b"NVS1";
const THUMB_MAX_W: usize = 128;

pub struct SlotInfo {
    pub timestamp: u64,
    pub thumb_w: usize,
    pub thumb_h: usize,
    /// RGBA listo para egui.
    pub thumb_rgba: Vec<u8>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Nombre de carpeta seguro a partir del archivo de la ROM (sin extensión).
pub fn game_key(file: &str) -> String {
    let stem = Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let clean: String = stem
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '(' | ')' | '[' | ']' | '.' | ',') { c } else { '_' })
        .collect();
    let clean = clean.trim().trim_matches('.').to_string();
    if clean.is_empty() { "juego".into() } else { clean }
}

pub fn slot_path(saves: &Path, console_id: &str, game_file: &str, slot: usize) -> PathBuf {
    saves.join(console_id).join(game_key(game_file)).join(format!("slot{}.nvs", slot + 1))
}

pub fn encode(console_id: &str, payload: &[u8], rgba: &[u8], w: usize, h: usize, timestamp: u64) -> Vec<u8> {
    let f = (w / THUMB_MAX_W).max(1);
    let (tw, th) = ((w / f).max(1), (h / f).max(1));
    let mut rgb = Vec::with_capacity(tw * th * 3);
    for y in 0..th {
        for x in 0..tw {
            let i = ((y * f) * w + x * f) * 4;
            match rgba.get(i..i + 3) {
                Some(px) => rgb.extend_from_slice(px),
                None => rgb.extend_from_slice(&[0, 0, 0]),
            }
        }
    }
    let mut out = StateWriter::new();
    out.bytes(MAGIC);
    out.bytes(console_id.as_bytes());
    out.u64(timestamp);
    out.u16(tw as u16);
    out.u16(th as u16);
    out.bytes(&rgb);
    out.bytes(payload);
    out.into_inner()
}

/// Devuelve la info del espacio y la foto del núcleo. Falla si es de otra consola o está dañado.
pub fn decode(data: &[u8], console_id: &str) -> Result<(SlotInfo, Vec<u8>), String> {
    const LIMIT: usize = 64 * 1024 * 1024;
    let mut r = StateReader::new(data);
    if r.bytes_vec(8) != MAGIC {
        return Err("Archivo de estado no válido".into());
    }
    if r.bytes_vec(32) != console_id.as_bytes() {
        return Err("Ese estado guardado es de otra consola".into());
    }
    let timestamp = r.u64();
    let (tw, th) = (r.u16() as usize, r.u16() as usize);
    let rgb = r.bytes_vec(LIMIT);
    let payload = r.bytes_vec(LIMIT);
    r.finish()?;
    if rgb.len() != tw * th * 3 {
        return Err("Miniatura dañada".into());
    }
    let mut thumb_rgba = Vec::with_capacity(tw * th * 4);
    for px in rgb.chunks_exact(3) {
        thumb_rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    Ok((SlotInfo { timestamp, thumb_w: tw, thumb_h: th, thumb_rgba }, payload))
}

pub fn read(path: &Path, console_id: &str) -> Result<(SlotInfo, Vec<u8>), String> {
    let data = fs::read(path).map_err(|e| format!("No se pudo leer el estado: {e}"))?;
    decode(&data, console_id)
}

/// Escribe en un archivo temporal y lo renombra: un corte a mitad no deja un estado roto.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("nvs.tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

pub fn age_text(timestamp: u64, now: u64) -> String {
    let s = now.saturating_sub(timestamp);
    match s {
        0..=59 => "hace un momento".into(),
        60..=3599 => format!("hace {} min", s / 60),
        3600..=86_399 => format!("hace {} h", s / 3600),
        _ => format!("hace {} d", s / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta_con_miniatura() {
        let (w, h) = (256, 240);
        let mut rgba = vec![0u8; w * h * 4];
        for px in rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&[10, 20, 30, 255]);
        }
        let file = encode("nes", &[1, 2, 3, 4], &rgba, w, h, 1234);
        let (info, payload) = decode(&file, "nes").unwrap();
        assert_eq!(payload, [1, 2, 3, 4]);
        assert_eq!(info.timestamp, 1234);
        assert_eq!((info.thumb_w, info.thumb_h), (128, 120));
        assert_eq!(&info.thumb_rgba[0..4], &[10, 20, 30, 255]);
    }

    #[test]
    fn rechaza_otra_consola_y_basura() {
        let file = encode("nes", &[9], &vec![0; 16 * 16 * 4], 16, 16, 1);
        assert!(decode(&file, "snes").is_err());
        assert!(decode(b"xxxx", "nes").is_err());
        assert!(decode(&file[..file.len() - 3], "nes").is_err());
    }

    #[test]
    fn ruta_de_espacios() {
        let p = slot_path(Path::new("saves"), "nes", "Super Mario Bros.nes", 0);
        assert_eq!(p, Path::new("saves/nes/Super Mario Bros/slot1.nvs"));
        let p = slot_path(Path::new("saves"), "snes", "../../evil/x.sfc", 7);
        assert_eq!(p, Path::new("saves/snes/x/slot8.nvs"));
        assert_eq!(game_key("a/b\\c:d*.nes"), "b_c_d_");
    }

    #[test]
    fn escritura_atomica_y_edades() {
        let dir = std::env::temp_dir().join(format!("nv_states_test_{}", std::process::id()));
        let path = dir.join("sub").join("slot1.nvs");
        write(&path, b"hola").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"hola");
        assert!(!path.with_extension("nvs.tmp").exists());
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(age_text(100, 130), "hace un momento");
        assert_eq!(age_text(0, 300), "hace 5 min");
        assert_eq!(age_text(0, 7300), "hace 2 h");
        assert_eq!(age_text(0, 200_000), "hace 2 d");
    }
}
