//! Modo sin ventana (sirve para probar en Codespaces o en CI):
//!   nintendoverse run juego.nes --frames 300 --screenshot captura.ppm --wav audio.wav --region pal
//!   nintendoverse run juego.sfc --frames 120 --screenshot captura.ppm
//!   nintendoverse run juego.sfc --frames 60 --save-state estado.bin   (y después --load-state estado.bin)

use std::{fs, path::Path, process};

use emu_core::Console;
use nes_core::Nes;
use snes_core::Snes;

use crate::arg_value;

pub fn run(args: &[String]) {
    let Some(path) = args.first() else {
        eprintln!("Uso: nintendoverse run <juego.nes|.sfc|.smc> [--frames N] [--region ntsc|pal|dendy] [--screenshot salida.ppm] [--wav salida.wav] [--save-state f] [--load-state f]");
        process::exit(1);
    };
    let data = fs::read(path).unwrap_or_else(|e| {
        eprintln!("No se pudo leer {path}: {e}");
        process::exit(1);
    });
    let opts = Opts {
        frames: arg_value(args, "--frames").and_then(|v| v.parse().ok()).unwrap_or(60),
        region: arg_value(args, "--region"),
        shot: arg_value(args, "--screenshot"),
        wav: arg_value(args, "--wav"),
        save_state: arg_value(args, "--save-state"),
        load_state: arg_value(args, "--load-state"),
    };
    let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let result = match ext.as_str() {
        "sfc" | "smc" => Snes::new(&data).map(|s| {
            let i = s.info();
            println!(
                "ROM: \"{}\" | {} | {} KB | SRAM {} KB | {} | suma de control {}",
                i.title, i.mapping.label(), i.rom_kb, i.sram_kb, i.region.short(), if i.checksum_ok { "ok" } else { "no coincide" }
            );
            Box::new(s) as Box<dyn Console>
        }),
        _ => Nes::new(&data).map(|n| {
            let cart = n.cartridge();
            println!(
                "ROM: PRG {} KB | CHR {} KB | mapper {} ({}) | espejo {:?} | {}",
                cart.prg_rom.len() / 1024, cart.chr.len() / 1024, cart.mapper_id, cart.mapper_name(), cart.mirroring(), n.region().short()
            );
            Box::new(n) as Box<dyn Console>
        }),
    };
    if let Err(e) = result.and_then(|emu| run_console(emu, &opts)) {
        eprintln!("Error: {e}");
        process::exit(1);
    }
}

struct Opts {
    frames: u32,
    region: Option<String>,
    shot: Option<String>,
    wav: Option<String>,
    save_state: Option<String>,
    load_state: Option<String>,
}

fn run_console(mut emu: Box<dyn Console>, o: &Opts) -> Result<(), String> {
    if let Some(r) = &o.region {
        if !emu.set_variant(r) {
            return Err(format!("Región desconocida para {}: {r}", emu.name()));
        }
    }
    if let Some(f) = &o.load_state {
        let data = fs::read(f).map_err(|e| format!("No se pudo leer {f}: {e}"))?;
        emu.load_state(&data)?;
        println!("Estado cargado desde {f}");
    }

    let mut audio: Vec<f32> = Vec::new();
    for _ in 0..o.frames {
        emu.run_frame();
        if o.wav.is_some() {
            emu.drain_audio(&mut audio);
        } else {
            let mut sink = Vec::new();
            emu.drain_audio(&mut sink); // evita que el búfer crezca
        }
    }
    println!("{}: {} cuadros emulados ({:.2} cuadros/s nativos)", emu.name(), o.frames, emu.fps());

    if let Some(f) = &o.save_state {
        let data = emu.save_state().ok_or("Esta consola aún no admite estados guardados")?;
        fs::write(f, &data).map_err(|e| format!("No se pudo guardar {f}: {e}"))?;
        println!("Estado guardado en {f} ({} KB)", data.len() / 1024);
    }
    if let Some(out) = &o.shot {
        let (w, h) = emu.resolution();
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for &p in emu.framebuffer() {
            ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        fs::write(out, ppm).map_err(|e| format!("No se pudo guardar {out}: {e}"))?;
        println!("Captura guardada en {out}");
    }
    if let Some(out) = &o.wav {
        write_wav(out, emu.audio_rate(), emu.audio_channels(), &audio).map_err(|e| format!("No se pudo guardar {out}: {e}"))?;
        println!("Audio guardado en {out} ({} muestras)", audio.len());
    }
    Ok(())
}

/// WAV PCM de 16 bits (mono o estéreo intercalado según `channels`).
fn write_wav(path: &str, rate: u32, channels: usize, samples: &[f32]) -> std::io::Result<()> {
    let ch = channels.max(1) as u16;
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + samples.len() * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&ch.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * ch as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(ch * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    fs::write(path, b)
}
