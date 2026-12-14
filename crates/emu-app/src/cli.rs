//! Modo sin interfaz:
//!   nintendoverse run juego.nes --frames 300 --screenshot captura.ppm --wav audio.wav --region pal

use std::{fs, process};

use emu_core::Console;
use nes_core::Nes;

use crate::arg_value;

pub fn run(args: &[String]) {
    let Some(path) = args.first() else {
        eprintln!("Uso: nintendoverse run <juego.nes> [--frames N] [--region ntsc|pal|dendy] [--screenshot salida.ppm] [--wav salida.wav]");
        process::exit(1);
    };
    let frames: u32 = arg_value(args, "--frames").and_then(|v| v.parse().ok()).unwrap_or(60);
    let data = fs::read(path).unwrap_or_else(|e| {
        eprintln!("No se pudo leer {path}: {e}");
        process::exit(1);
    });

    let opts = Opts {
        frames,
        region: arg_value(args, "--region"),
        shot: arg_value(args, "--screenshot"),
        wav: arg_value(args, "--wav"),
    };
    if let Err(e) = run_nes(&data, &opts) {
        eprintln!("Error: {e}");
        process::exit(1);
    }
}

struct Opts {
    frames: u32,
    region: Option<String>,
    shot: Option<String>,
    wav: Option<String>,
}

fn run_nes(data: &[u8], o: &Opts) -> Result<(), String> {
    let mut nes = Nes::new(data)?;
    if let Some(r) = &o.region {
        if !nes.set_variant(r) {
            return Err(format!("Región desconocida: {r} (usa ntsc, pal o dendy)"));
        }
    }
    let cart = nes.cartridge();
    println!(
        "ROM: PRG {} KB | CHR {} KB | mapper {} ({}) | espejo {:?} | {}",
        cart.prg_rom.len() / 1024,
        cart.chr.len() / 1024,
        cart.mapper_id,
        cart.mapper_name(),
        cart.mirroring(),
        nes.region().short()
    );

    let mut audio: Vec<f32> = Vec::new();
    for _ in 0..o.frames {
        nes.run_frame();
        if o.wav.is_some() {
            nes.drain_audio(&mut audio);
        } else {
            let mut sink = Vec::new();
            nes.drain_audio(&mut sink); // evita que el búfer crezca
        }
    }
    let cpu = nes.cpu();
    println!(
        "Tras {} cuadros: PC=${:04X} A=${:02X} X=${:02X} Y=${:02X} SP=${:02X} P=${:02X} ciclos={}",
        o.frames, cpu.pc, cpu.a, cpu.x, cpu.y, cpu.sp, cpu.p, cpu.cycles
    );
    if let Some((pc, op)) = cpu.last_unknown {
        println!("Aviso: opcode no soportado ${op:02X} en ${pc:04X}");
    }

    if let Some(out) = &o.shot {
        let (w, h) = nes.resolution();
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for &p in nes.framebuffer() {
            ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        fs::write(out, ppm).map_err(|e| format!("No se pudo guardar {out}: {e}"))?;
        println!("Captura guardada en {out}");
    }
    if let Some(out) = &o.wav {
        write_wav(out, nes.audio_rate(), &audio).map_err(|e| format!("No se pudo guardar {out}: {e}"))?;
        println!("Audio guardado en {out} ({} muestras)", audio.len());
    }
    Ok(())
}

/// WAV mono de 16 bits.
fn write_wav(path: &str, rate: u32, samples: &[f32]) -> std::io::Result<()> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + samples.len() * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    fs::write(path, b)
}
