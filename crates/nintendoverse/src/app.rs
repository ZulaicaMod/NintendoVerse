//! Estado principal de NintendoVerse y bucle de la interfaz (eframe/egui).

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{channel, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32, RichText};
use emu_core::Console;

use crate::{
    about, icon,
    audio::{AudioOut, AudioSink},
    consoles::{self, CONSOLES},
    gamepad::Pads,
    images::ImageCache,
    keys, library,
    library::Game,
    session::Session,
    settings::Settings,
};

pub struct Dirs {
    pub roms: PathBuf,
    pub covers: PathBuf,
    pub saves: PathBuf,
    pub config: PathBuf,
}

/// Juego en curso (para ubicar sus espacios de guardado).
pub struct CurrentGame {
    pub console_id: &'static str,
    pub file: String,
}

/// Miniatura y fecha de un espacio ocupado.
pub struct SlotView {
    pub tex: egui::TextureHandle,
    pub timestamp: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Library,
    Player,
}

type ImportResult = Result<(String, String), String>;

pub struct NintendoVerse {
    pub dirs: Dirs,
    pub settings: Settings,
    pub screen: Screen,

    // pantalla principal
    pub idx: usize,
    pub wheel_pos: f32,
    pub drag_accum: f32,
    pub last_scroll: Instant,
    pub home_games: Vec<Game>,
    pub home_counts: Vec<usize>,
    pub logo_paths: Vec<Option<PathBuf>>,
    pub brand_logo: Option<PathBuf>,
    pub last_scan: Instant,

    // biblioteca
    pub lib_console: usize,
    pub lib_games: Vec<Game>,
    pub search: String,
    pub sel: usize,
    pub sel_changed: bool,

    // partida
    pub session: Option<Session>,
    pub sink: Option<AudioSink>,
    pub audio: Option<AudioOut>,
    pub audio_tried: bool,
    pub frame_tex: Option<egui::TextureHandle>,
    pub frame_buf: Vec<u8>,
    pub frame_size: (usize, usize),
    pub frame_seq: u64,
    pub tex_smooth: bool,
    pub paused: bool,
    pub fullscreen: bool,
    pub current: Option<CurrentGame>,

    // estados guardados (8 espacios)
    pub slots_open: bool,
    pub slot_sel: usize,
    pub slots: Vec<Option<SlotView>>,
    pub slots_dirty: bool,

    // varios
    pub images: ImageCache,
    pub pads: Pads,
    pub settings_open: bool,
    pub capturing: Option<String>,
    pub toast_msg: Option<(String, Instant)>,
    pub import_tx: Sender<ImportResult>,
    pub import_rx: Receiver<ImportResult>,
}

pub fn launch(args: &[String]) -> eframe::Result<()> {
    let base = crate::base_dir();
    let dirs = Dirs {
        roms: crate::arg_value(args, "--roms").map(PathBuf::from).unwrap_or_else(|| base.join("roms")),
        covers: crate::arg_value(args, "--covers").map(PathBuf::from).unwrap_or_else(|| base.join("covers")),
        saves: crate::arg_value(args, "--saves").map(PathBuf::from).unwrap_or_else(|| base.join("saves")),
        config: base.join("config.json"),
    };
    if let Err(e) = library::ensure_dirs(&dirs.roms, &dirs.covers) {
        eprintln!("No se pudieron crear las carpetas de juegos y portadas: {e}");
    }

    // Título "NintendoVerse 1.8-beta" e icono (.ico) si hay uno disponible.
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([940.0, 600.0])
        .with_title(about::window_title());
    let icon_file = icon::find(crate::arg_value(args, "--icon").as_deref(), &[base.as_path(), dirs.covers.as_path()]);
    match icon_file.as_deref().map(|p| (p, icon::load(p))) {
        Some((p, Some(data))) => {
            eprintln!("Icono de ventana: {} ({}×{})", p.display(), data.width, data.height);
            viewport = viewport.with_icon(data);
        }
        Some((p, None)) => eprintln!("No se pudo leer el icono {}", p.display()),
        None => {}
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(about::APP_NAME, options, Box::new(move |cc| Ok(Box::new(NintendoVerse::new(cc, dirs)))))
}

fn apply_theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::from_rgb(14, 14, 24);
    v.window_fill = Color32::from_rgb(27, 27, 43);
    v.extreme_bg_color = Color32::from_rgb(10, 10, 18);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
    });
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

impl NintendoVerse {
    pub fn new(cc: &eframe::CreationContext<'_>, dirs: Dirs) -> Self {
        apply_theme(&cc.egui_ctx);
        let (import_tx, import_rx) = channel();
        let settings = Settings::load(&dirs.config);
        let mut app = Self {
            dirs,
            settings,
            screen: Screen::Home,
            idx: 0,
            wheel_pos: 0.0,
            drag_accum: 0.0,
            last_scroll: Instant::now(),
            home_games: Vec::new(),
            home_counts: Vec::new(),
            logo_paths: Vec::new(),
            brand_logo: None,
            last_scan: Instant::now(),
            lib_console: 0,
            lib_games: Vec::new(),
            search: String::new(),
            sel: 0,
            sel_changed: false,
            session: None,
            sink: None,
            audio: None,
            audio_tried: false,
            frame_tex: None,
            frame_buf: Vec::new(),
            frame_size: (0, 0),
            frame_seq: 0,
            tex_smooth: false,
            paused: false,
            fullscreen: false,
            current: None,
            slots_open: false,
            slot_sel: 0,
            slots: (0..emu_core::STATE_SLOTS).map(|_| None).collect(),
            slots_dirty: false,
            images: ImageCache::new(),
            pads: Pads::new(),
            settings_open: false,
            capturing: None,
            toast_msg: None,
            import_tx,
            import_rx,
        };
        app.rescan();
        app
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast_msg = Some((msg.into(), Instant::now()));
    }

    /// Textura (id y tamaño) de una imagen del disco; empieza a cargarla si hace falta.
    pub fn tex(&mut self, ctx: &egui::Context, path: &Path, max_px: u32) -> Option<(egui::TextureId, egui::Vec2)> {
        self.images.get(ctx, path, max_px).map(|t| (t.id(), t.size_vec2()))
    }

    /// Vuelve a leer las carpetas de juegos y portadas.
    pub fn rescan(&mut self) {
        self.last_scan = Instant::now();
        let (roms, covers) = (self.dirs.roms.clone(), self.dirs.covers.clone());
        self.home_counts = CONSOLES.iter().map(|c| library::count_games(&roms, c)).collect();
        self.home_games = library::list_games(&roms, &covers, &CONSOLES[self.idx]);
        self.logo_paths = CONSOLES.iter().map(|c| library::find_cover(&covers, c.id)).collect();
        self.brand_logo = library::find_cover(&covers, "nintendoverse");
        if self.screen == Screen::Library {
            self.lib_games = library::list_games(&roms, &covers, &CONSOLES[self.lib_console]);
        }
    }

    // ---------- ruleta ----------
    pub fn set_idx(&mut self, i: usize) {
        self.idx = i % CONSOLES.len();
        self.home_games = library::list_games(&self.dirs.roms, &self.dirs.covers, &CONSOLES[self.idx]);
    }

    pub fn rotate(&mut self, step: i32) {
        let n = CONSOLES.len() as i32;
        let i = (self.idx as i32 + step).rem_euclid(n);
        self.set_idx(i as usize);
    }

    pub fn enter_selected(&mut self) {
        let c = &CONSOLES[self.idx];
        if c.available() {
            self.open_library(self.idx, None);
        } else {
            self.toast(format!("{}: PRÓXIMAMENTE. Aún no hay emulador, pero ya puedes guardar sus juegos.", c.name));
        }
    }

    pub fn open_library(&mut self, console_idx: usize, select_file: Option<String>) {
        let c = &CONSOLES[console_idx];
        if !c.available() {
            self.toast(format!("{}: PRÓXIMAMENTE", c.name));
            return;
        }
        self.lib_console = console_idx;
        self.lib_games = library::list_games(&self.dirs.roms, &self.dirs.covers, c);
        self.search.clear();
        self.sel = select_file
            .and_then(|f| self.lib_games.iter().position(|g| g.file == f))
            .unwrap_or(0);
        self.sel_changed = true;
        self.screen = Screen::Library;
    }

    // ---------- partida ----------
    fn ensure_audio(&mut self) {
        if self.audio.is_none() && !self.audio_tried {
            self.audio_tried = true;
            self.audio = AudioOut::new();
        }
    }

    pub fn play_game(&mut self, console_idx: usize, game: &Game) {
        let c = &CONSOLES[console_idx];
        let Some(factory) = c.factory else {
            self.toast(format!("{}: PRÓXIMAMENTE, aún no hay emulador", c.name));
            return;
        };
        if !game.playable {
            self.toast(game.detail.clone());
            return;
        }
        let data = match std::fs::read(&game.path) {
            Ok(d) => d,
            Err(e) => {
                self.toast(format!("No se pudo leer {}: {e}", game.file));
                return;
            }
        };
        let mut emu: Box<dyn Console> = match factory(&data) {
            Ok(e) => e,
            Err(e) => {
                self.toast(e);
                return;
            }
        };

        // "auto": el modelo de la ROM (o el del nombre si la cabecera dice NTSC).
        let forced = (self.settings.variant != "auto").then(|| self.settings.variant.clone());
        let chosen = forced.or_else(|| {
            if emu.variant() == "ntsc" { variant_hint(&game.file).map(String::from) } else { None }
        });
        if let Some(v) = chosen {
            emu.set_variant(&v);
        }

        self.ensure_audio();
        let sink = self.audio.as_ref().and_then(|a| a.open_sink(emu.audio_rate(), emu.audio_channels()));
        if let Some(s) = &sink {
            s.set_volume(self.settings.volume, self.settings.mute);
        }

        self.session = Some(Session::start(game.title.clone(), emu, sink.clone()));
        self.current = Some(CurrentGame { console_id: c.id, file: game.file.clone() });
        self.slots_open = false;
        self.slots_dirty = true;
        self.sink = sink;
        self.frame_tex = None;
        self.frame_buf.clear();
        self.frame_seq = 0;
        self.paused = false;
        self.screen = Screen::Player;
    }

    pub fn stop_game(&mut self, ctx: &egui::Context) {
        self.session = None; // al soltarla se detiene el hilo de emulación
        self.current = None;
        self.slots_open = false;
        if let Some(s) = self.sink.take() {
            s.close();
        }
        self.frame_tex = None;
        if self.fullscreen {
            self.fullscreen = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        self.screen = Screen::Library;
        self.rescan();
    }

    // ---------- importar archivos ----------
    pub fn import_paths(&self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let (tx, roms, ctx) = (self.import_tx.clone(), self.dirs.roms.clone(), ctx.clone());
        thread::spawn(move || {
            for p in paths {
                let r = library::import_file(&roms, &p).map(|(c, name)| (c.name.to_string(), name));
                let _ = tx.send(r);
                ctx.request_repaint();
            }
        });
    }

    /// Abre el selector de archivos del sistema (en otro hilo, para no congelar la ventana).
    pub fn pick_files(&self, ctx: &egui::Context) {
        let (tx, roms, ctx) = (self.import_tx.clone(), self.dirs.roms.clone(), ctx.clone());
        let formats = consoles::all_formats();
        thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Agregar ROM / ISO")
                .add_filter("ROMs e ISOs", formats.as_slice())
                .pick_files();
            if let Some(files) = picked {
                for p in files {
                    let r = library::import_file(&roms, &p).map(|(c, name)| (c.name.to_string(), name));
                    let _ = tx.send(r);
                    ctx.request_repaint();
                }
            }
        });
    }

    fn poll_imports(&mut self) {
        let mut got = false;
        while let Ok(r) = self.import_rx.try_recv() {
            got = true;
            match r {
                Ok((console, name)) => self.toast(format!("«{name}» agregado a {console}")),
                Err(e) => self.toast(e),
            }
        }
        if got {
            self.rescan();
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let files: Vec<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !files.is_empty() {
            self.import_paths(ctx, files);
        }
    }

    /// Mientras se reasigna un botón, la próxima tecla pulsada queda asignada.
    fn handle_capture(&mut self, ctx: &egui::Context) {
        let Some(button) = self.capturing.clone() else { return };
        let key = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, .. } => Some(*key),
                _ => None,
            })
        });
        if let Some(k) = key {
            if k != egui::Key::Escape {
                match keys::name(k) {
                    Some(n) => {
                        self.settings.keys.insert(button, n.to_string());
                    }
                    None => self.toast("Esa tecla no se puede asignar"),
                }
            }
            self.capturing = None;
        }
    }

    fn draw_overlays(&mut self, ctx: &egui::Context) {
        let expired = self.toast_msg.as_ref().map(|(_, t)| t.elapsed() > Duration::from_millis(3800)).unwrap_or(false);
        if expired {
            self.toast_msg = None;
        }
        if let Some((msg, _)) = &self.toast_msg {
            egui::Area::new(egui::Id::new("toast"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -24.0))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(RichText::new(msg.as_str()).size(15.0));
                    });
                });
            ctx.request_repaint_after(Duration::from_millis(200));
        }

        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop")));
            let r = ctx.screen_rect();
            painter.rect_filled(r, 0.0, Color32::from_black_alpha(210));
            painter.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "Suelta aquí tus ROMs o ISOs",
                egui::FontId::proportional(30.0),
                Color32::WHITE,
            );
        }
    }
}

impl eframe::App for NintendoVerse {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let before = self.settings.clone();

        self.images.poll(ctx);
        self.poll_imports();
        self.handle_drops(ctx);
        self.handle_capture(ctx);
        if self.screen != Screen::Player && self.last_scan.elapsed() > Duration::from_secs(3) {
            self.rescan();
        }

        let snes_layout = self.screen == Screen::Player && self.current.as_ref().is_some_and(|c| c.console_id == "snes");
        let (pad_mask, nav) = self.pads.poll(snes_layout);
        match self.screen {
            Screen::Home => self.home_ui(ctx, &nav),
            Screen::Library => self.library_ui(ctx, &nav),
            Screen::Player => self.player_ui(ctx, pad_mask),
        }
        self.settings_window(ctx);
        self.slots_window(ctx);
        self.draw_overlays(ctx);

        if let Some(sink) = &self.sink {
            sink.set_volume(self.settings.volume, self.settings.mute);
        }
        if self.settings != before {
            self.settings.save(&self.dirs.config);
        }

        if self.screen == Screen::Player {
            ctx.request_repaint(); // sigue el ritmo de la pantalla
        } else {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}
