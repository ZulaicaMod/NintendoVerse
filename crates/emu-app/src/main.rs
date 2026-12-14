mod cli;
mod consoles;
mod library;
mod player;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    sync::Arc,
    thread,
};

use emu_core::Console;
use serde_json::json;
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

use player::{FrameStream, Player};

const INDEX_HTML: &str = include_str!("../web/index.html");

struct Dirs {
    roms: PathBuf,
    covers: PathBuf,
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("run") => cli::run(&args[1..]),
        _ => serve(&args),
    }
}

pub fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Carpeta junto al ejecutable (o la actual si se corre con `cargo run`).
fn base_dir() -> PathBuf {
    match env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        Some(dir) if !dir.components().any(|c| c.as_os_str() == "target") => dir,
        _ => PathBuf::from("."),
    }
}

fn open_browser(url: &str) {
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

fn serve(args: &[String]) {
    let port = arg_value(args, "--port").unwrap_or_else(|| "8080".into());
    let base = base_dir();
    let dirs = Dirs {
        roms: arg_value(args, "--roms").map(PathBuf::from).unwrap_or_else(|| base.join("roms")),
        covers: arg_value(args, "--covers").map(PathBuf::from).unwrap_or_else(|| base.join("covers")),
    };

    if let Err(e) = library::ensure_dirs(&dirs.roms, &dirs.covers) {
        eprintln!("No se pudieron crear las carpetas de juegos/portadas: {e}");
        process::exit(1);
    }
    let server = Server::http(format!("0.0.0.0:{port}")).unwrap_or_else(|e| {
        eprintln!("No se pudo abrir el puerto {port}: {e}");
        process::exit(1);
    });

    let url = format!("http://localhost:{port}");
    println!("NintendoVerse listo → {url}");
    println!("Juegos:   {} (una subcarpeta por consola)", dirs.roms.display());
    println!("Portadas: {} (logos como nes.png; portadas en <consola>/<nombre de la ROM>.png)", dirs.covers.display());
    let ready: Vec<_> = consoles::CONSOLES.iter().filter(|c| c.available()).map(|c| c.short).collect();
    println!("Emuladores disponibles: {}", ready.join(", "));
    if !args.iter().any(|a| a == "--no-browser") && env::var_os("CODESPACES").is_none() {
        open_browser(&url);
    }

    let dirs = Arc::new(dirs);
    let player = Arc::new(Player::default());
    for request in server.incoming_requests() {
        let dirs = Arc::clone(&dirs);
        let player = Arc::clone(&player);
        thread::spawn(move || handle(request, &dirs, &player));
    }
}

/// Muchas ROMs europeas no marcan PAL en la cabecera pero sí en el nombre.
fn variant_hint(name: &str) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    let pal: &[&str] = &[
        "(e)", "(europe)", "(pal)", "(germany)", "(france)", "(spain)", "(italy)", "(sweden)",
        "(australia)", "(uk)", "(netherlands)",
    ];
    pal.iter().any(|t| n.contains(t)).then_some("pal")
}

fn start_game(dirs: &Dirs, player: &Player, id: &str, file: &str, variant: &str) -> Result<serde_json::Value, String> {
    let console = consoles::find(id).ok_or("Consola desconocida")?;
    let factory = console
        .factory
        .ok_or_else(|| format!("{}: PRÓXIMAMENTE, aún no hay emulador", console.short))?;
    if file.is_empty() || file.contains(['/', '\\']) || file.starts_with('.') {
        return Err("Nombre de archivo inválido".into());
    }
    let data = fs::read(dirs.roms.join(console.id).join(file)).map_err(|e| format!("No se pudo leer {file}: {e}"))?;

    let mut emu: Box<dyn Console> = factory(&data)?;
    // "auto": el modelo de la ROM (o el del nombre si la cabecera dice NTSC).
    let forced = (!variant.is_empty() && variant != "auto").then(|| variant.to_string());
    let chosen = forced.or_else(|| if emu.variant() == "ntsc" { variant_hint(file).map(String::from) } else { None });
    if let Some(v) = chosen {
        emu.set_variant(&v);
    }

    let info = player.start(emu);
    let variants: Vec<_> = info.variants.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
    let variant_name = info.variants.iter().find(|(id, _)| *id == info.variant).map(|(_, n)| *n).unwrap_or("");
    Ok(json!({
        "console": info.name, "width": info.width, "height": info.height,
        "stride": info.stride, "fps": info.fps,
        "audio_rate": info.audio_rate, "audio_channels": info.audio_channels,
        "variants": variants, "variant": info.variant, "variant_name": variant_name,
    }))
}

fn handle(mut request: Request, dirs: &Dirs, player: &Player) {
    let url = request.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((url.as_str(), ""));
    let method = request.method().clone();

    match (method, path) {
        (Method::Get, "/") => respond(request, 200, "text/html; charset=utf-8", INDEX_HTML.as_bytes().to_vec()),

        (Method::Get, "/api/consoles") => {
            let list: Vec<_> = consoles::CONSOLES
                .iter()
                .map(|c| {
                    let logo = library::find_cover(&dirs.covers, c.id).map(|f| format!("/covers/{}", library::url_encode(&f)));
                    json!({
                        "id": c.id, "short": c.short, "name": c.name, "maker": c.maker, "tagline": c.tagline,
                        "year": c.year, "cpu": c.cpu, "video": c.video, "description": c.description,
                        "extensions": c.extensions, "formats": c.formats(), "models": c.models,
                        "features": c.features, "available": c.available(), "core": c.core_name,
                        "game_count": library::count_games(&dirs.roms, c),
                        "folder": dirs.roms.join(c.id).display().to_string(),
                        "logo": logo,
                    })
                })
                .collect();
            respond_json(request, 200, json!(list));
        }

        (Method::Get, "/api/games") => {
            let id = query_param(query, "console").unwrap_or_default();
            match consoles::find(&id) {
                Some(c) => {
                    let games = library::list_games(&dirs.roms, &dirs.covers, c);
                    let folder = dirs.roms.join(c.id).display().to_string();
                    respond_json(request, 200, json!({ "console": c.id, "folder": folder, "games": games }));
                }
                None => respond_json(request, 404, json!({ "error": "Consola desconocida" })),
            }
        }

        (Method::Post, "/api/add") => {
            let name = query_param(query, "name").unwrap_or_default();
            let result = library::add_game(&dirs.roms, &name, request.as_reader());
            match result {
                Ok((c, file)) => respond_json(
                    request,
                    200,
                    json!({ "ok": true, "console": c.id, "console_name": c.name, "available": c.available(), "file": file }),
                ),
                Err(e) => respond_json(request, 400, json!({ "error": e })),
            }
        }

        (Method::Post, "/api/start") => {
            let id = query_param(query, "console").unwrap_or_default();
            let file = query_param(query, "file").unwrap_or_default();
            let variant = query_param(query, "variant").unwrap_or_default();
            match start_game(dirs, player, &id, &file, &variant) {
                Ok(info) => respond_json(request, 200, info),
                Err(e) => respond_json(request, 400, json!({ "error": e })),
            }
        }

        (Method::Get, "/api/stream") => match player.stream() {
            Some(stream) => stream_response(request, stream),
            None => respond_json(request, 409, json!({ "error": "No hay una partida activa" })),
        },

        (Method::Post, "/api/input") => {
            let state = query_param(query, "state").and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);
            player.set_input(state);
            respond_json(request, 200, json!({ "ok": true }));
        }

        (Method::Post, "/api/control") => {
            let cmd = query_param(query, "cmd").unwrap_or_default();
            let ok = if cmd == "variant" {
                player.set_variant(&query_param(query, "id").unwrap_or_default());
                true
            } else {
                player.control(&cmd)
            };
            respond_json(request, if ok { 200 } else { 400 }, json!({ "ok": ok }));
        }

        // Logos (covers/nes.png) y portadas (covers/nes/Nombre de la ROM.png).
        (Method::Get, p) if p.starts_with("/covers/") => {
            let decoded = url_decode(&p["/covers/".len()..]);
            let parts: Vec<&str> = decoded.split('/').collect();
            let safe = (1..=2).contains(&parts.len())
                && parts.iter().all(|s| !s.is_empty() && !s.starts_with('.') && !s.contains('\\'));
            let file = safe
                .then(|| fs::read(parts.iter().fold(dirs.covers.clone(), |acc, s| acc.join(s))).ok())
                .flatten();
            match file {
                Some(data) => respond(request, 200, mime_for(parts[parts.len() - 1]), data),
                None => respond(request, 404, "text/plain", b"no encontrado".to_vec()),
            }
        }

        _ => respond(request, 404, "text/plain", b"no encontrado".to_vec()),
    }
}

fn mime_for(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

fn respond(request: Request, status: u16, content_type: &str, body: Vec<u8>) {
    let header = Header::from_bytes("Content-Type", content_type).unwrap();
    let _ = request.respond(Response::from_data(body).with_status_code(status).with_header(header));
}

fn respond_json(request: Request, status: u16, value: serde_json::Value) {
    respond(request, status, "application/json; charset=utf-8", value.to_string().into_bytes());
}

/// Respuesta sin longitud fija (chunked): el video sigue llegando mientras el navegador lo lea.
fn stream_response(request: Request, stream: FrameStream) {
    let headers = vec![
        Header::from_bytes("Content-Type", "application/octet-stream").unwrap(),
        Header::from_bytes("Cache-Control", "no-store").unwrap(),
    ];
    let response = Response::new(StatusCode(200), headers, stream, None, None);
    let _ = request.respond(response);
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == key).then(|| url_decode(v))
    })
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = hex {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if c == b'+' { b' ' } else { c });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
