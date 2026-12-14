//! Biblioteca de juegos: carpeta `roms/<consola>/`, portadas `covers/<consola>/` e
//! incorporación de archivos nuevos.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use serde_json::{json, Value};

use crate::consoles::{self, ConsoleInfo, CONSOLES};

const IMAGE_EXTS: [&str; 5] = ["png", "webp", "jpg", "jpeg", "svg"];

pub fn ensure_dirs(roms: &Path, covers: &Path) -> io::Result<()> {
    for c in CONSOLES {
        fs::create_dir_all(roms.join(c.id))?;
        fs::create_dir_all(covers.join(c.id))?;
    }
    fs::create_dir_all(roms.join(".incoming"))
}

/// Busca `dir/<stem>.{png,webp,jpg,jpeg,svg}` y devuelve el nombre del archivo.
pub fn find_cover(dir: &Path, stem: &str) -> Option<String> {
    IMAGE_EXTS.iter().map(|e| format!("{stem}.{e}")).find(|name| dir.join(name).is_file())
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn is_game_file(console: &ConsoleInfo, path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|x| x.to_str())
            .map(|x| consoles::accepts(console, &x.to_ascii_lowercase()))
            .unwrap_or(false)
}

pub fn count_games(roms: &Path, console: &ConsoleInfo) -> usize {
    fs::read_dir(roms.join(console.id))
        .map(|rd| rd.flatten().filter(|e| is_game_file(console, &e.path())).count())
        .unwrap_or(0)
}

pub fn list_games(roms: &Path, covers: &Path, console: &ConsoleInfo) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(roms.join(console.id)) else {
        return out;
    };
    let cover_dir = covers.join(console.id);
    for e in entries.flatten() {
        let path = e.path();
        if !is_game_file(console, &path) {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut item = json!({
            "file": e.file_name().to_string_lossy(),
            "title": stem.replace('_', " "),
            "size": meta.len(),
            "ext": ext,
            "playable": false,
            "detail": "PRÓXIMAMENTE: aún no hay emulador para esta consola",
        });
        if let Some(f) = find_cover(&cover_dir, &stem) {
            item["cover"] = json!(format!("/covers/{}/{}", console.id, url_encode(&f)));
        }
        if console.id == "nes" {
            let mut h = [0u8; 16];
            let header = File::open(&path).ok().and_then(|mut f| f.read_exact(&mut h).ok().map(|_| h));
            match header.ok_or_else(|| "No se pudo leer".to_string()).and_then(|h| nes_core::peek_header(&h)) {
                Ok(info) => {
                    item["playable"] = json!(info.supported);
                    item["detail"] = json!(match (info.supported, info.mapper_name) {
                        (true, Some(n)) => format!(
                            "Mapper {} ({n}) · PRG {} KB · CHR {} KB · {}",
                            info.mapper_id, info.prg_kb, info.chr_kb, info.region.short()
                        ),
                        (_, Some(n)) => format!("Mapper {} ({n}) · ROM sin PRG", info.mapper_id),
                        _ => format!("Mapper {} aún no soportado", info.mapper_id),
                    });
                }
                Err(e) => item["detail"] = json!(e),
            }
        }
        out.push(item);
    }
    out.sort_by_key(|g| g["title"].as_str().unwrap_or("").to_lowercase());
    out
}

/// Guarda un archivo recibido, detecta su consola y lo mueve a `roms/<consola>/`.
/// Devuelve (consola, nombre final del archivo).
pub fn add_game(
    root: &Path,
    name: &str,
    body: &mut dyn Read,
) -> Result<(&'static ConsoleInfo, String), String> {
    let file_name = name.rsplit(['/', '\\']).next().unwrap_or("").trim().to_string();
    if file_name.is_empty() || file_name.starts_with('.') {
        return Err("Nombre de archivo inválido".into());
    }

    // Se guarda en streaming (las ISO pesan GB) en una carpeta temporal.
    let tmp = root.join(".incoming").join(&file_name);
    {
        let mut f = File::create(&tmp).map_err(|e| format!("No se pudo crear el archivo: {e}"))?;
        io::copy(body, &mut f).map_err(|e| format!("Error al recibir el archivo: {e}"))?;
    }

    let Some(console) = consoles::detect(&tmp).and_then(consoles::find) else {
        let _ = fs::remove_file(&tmp);
        return Err(format!("No reconozco el formato de «{file_name}»"));
    };

    let dest = unique_path(&root.join(console.id), &file_name);
    fs::rename(&tmp, &dest).map_err(|e| format!("No se pudo mover el archivo: {e}"))?;
    let final_name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(file_name);
    Ok((console, final_name))
}

/// Si ya existe "Juego.nes", usa "Juego (2).nes", etc.
fn unique_path(dir: &Path, file_name: &str) -> PathBuf {
    let candidate = dir.join(file_name);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(file_name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|c| !c.exists())
        .unwrap()
}
