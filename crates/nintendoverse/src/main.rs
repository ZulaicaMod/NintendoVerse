// En Windows (versión final) no abre una ventana de consola.
#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod about;
mod app;
mod audio;
mod cli;
mod consoles;
mod gamepad;
mod icon;
mod images;
mod keys;
mod library;
mod session;
mod settings;
mod states;
mod views;
mod widgets;

use std::{
    env,
    path::{Path, PathBuf},
};

fn main() -> eframe::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--version" | "-V" | "version")) {
        println!("{}", about::window_title());
        return Ok(());
    }
    // Modo sin ventana, útil para pruebas: nintendoverse run juego.nes --frames 300 ...
    if args.first().map(String::as_str) == Some("run") {
        cli::run(&args[1..]);
        return Ok(());
    }
    app::launch(&args)
}

pub fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Carpeta junto al ejecutable (o la actual si se corre con `cargo run`).
pub fn base_dir() -> PathBuf {
    match env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        Some(dir) if !dir.components().any(|c| c.as_os_str() == "target") => dir,
        _ => PathBuf::from("."),
    }
}
