//! Biblioteca de juegos: carpeta `roms/<consola>/`, portadas `covers/<consola>/` e
//! importación de archivos nuevos (se copian y se clasifican solos).

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use crate::consoles::{self, ConsoleInfo, CONSOLES};

const IMAGE_EXTS: [&str; 4] = ["png", "webp", "jpg", "jpeg"];

#[derive(Clone)]
pub struct Game {
    pub file: String,
    pub path: PathBuf,
    pub title: String,
    pub size: u64,
    pub playable: bool,
    pub detail: String,
    pub cover: Option<PathBuf>,
}

pub fn ensure_dirs(roms: &Path, covers: &Path) -> io::Result<()> {
    for c in CONSOLES {
        fs::create_dir_all(roms.join(c.id))?;
        fs::create_dir_all(covers.join(c.id))?;
    }
    Ok(())
}

/// Busca `dir/<stem>.{png,webp,jpg,jpeg}`.
pub fn find_cover(dir: &Path, stem: &str) -> Option<PathBuf> {
    IMAGE_EXTS.iter().map(|e| dir.join(format!("{stem}.{e}"))).find(|p| p.is_file())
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

pub fn list_games(roms: &Path, covers: &Path, console: &ConsoleInfo) -> Vec<Game> {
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
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut game = Game {
            file: e.file_name().to_string_lossy().into_owned(),
            title: stem.replace('_', " "),
            size: meta.len(),
            playable: console.available() && !matches!(console.id, "nes" | "snes"),
            detail: if console.available() { "Listo para jugar".into() } else { "PRÓXIMAMENTE".into() },
            cover: find_cover(&cover_dir, &stem),
            path: path.clone(),
        };
        if console.id == "nes" {
            let mut h = [0u8; 16];
            let header = File::open(&path).ok().and_then(|mut f| f.read_exact(&mut h).ok().map(|_| h));
            match header.ok_or_else(|| "No se pudo leer".to_string()).and_then(|h| nes_core::peek_header(&h)) {
                Ok(info) => {
                    game.playable = info.supported;
                    game.detail = match (info.supported, info.mapper_name) {
                        (true, Some(n)) => format!(
                            "Mapper {} ({n}) · PRG {} KB · CHR {} KB · {}",
                            info.mapper_id, info.prg_kb, info.chr_kb, info.region.short()
                        ),
                        (_, Some(n)) => format!("Mapper {} ({n}) · ROM sin PRG", info.mapper_id),
                        _ => format!("Mapper {} aún no soportado", info.mapper_id),
                    };
                }
                Err(e) => game.detail = e,
            }
        }
        if console.id == "snes" {
            match snes_info(&path, meta.len()) {
                Ok(info) => {
                    game.playable = true;
                    let sram = if info.sram_kb > 0 { format!(" · SRAM {} KB", info.sram_kb) } else { String::new() };
                    game.detail = format!("{} · {} KB · {}{sram}", info.mapping.label(), info.rom_kb, info.region.short());
                }
                Err(e) => game.detail = e,
            }
        }
        out.push(game);
    }
    out.sort_by_key(|g| g.title.to_lowercase());
    out
}

/// Lee solo las dos posibles cabeceras de SNES (no el archivo entero).
fn snes_info(path: &Path, len: u64) -> Result<snes_core::RomInfo, String> {
    let skip = if len % 1024 == 512 { 512 } else { 0 };
    let mut f = File::open(path).map_err(|_| "No se pudo leer".to_string())?;
    let mut read_at = |at: usize| -> Vec<u8> {
        let mut buf = vec![0u8; 0x40];
        let ok = f.seek(SeekFrom::Start((skip + at) as u64)).is_ok() && f.read_exact(&mut buf).is_ok();
        if ok { buf } else { Vec::new() }
    };
    let (lo, hi) = (read_at(snes_core::HEADER_LO), read_at(snes_core::HEADER_HI));
    snes_core::peek(&lo, &hi, len as usize)
}

/// Copia un archivo a `roms/<consola>/`, detectando la consola automáticamente.
/// Devuelve (consola, nombre final del archivo).
pub fn import_file(roms: &Path, src: &Path) -> Result<(&'static ConsoleInfo, String), String> {
    let file_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.starts_with('.'))
        .ok_or("Nombre de archivo inválido")?
        .to_string();

    let console = consoles::detect(src)
        .and_then(consoles::find)
        .ok_or_else(|| format!("No reconozco el formato de «{file_name}»"))?;

    let dir = roms.join(console.id);
    if src.parent() == Some(dir.as_path()) {
        return Ok((console, file_name)); // ya está en la biblioteca
    }
    let dest = unique_path(&dir, &file_name);
    fs::copy(src, &dest).map_err(|e| format!("No se pudo copiar «{file_name}»: {e}"))?;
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
