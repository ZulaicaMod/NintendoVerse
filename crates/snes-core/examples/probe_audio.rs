use emu_core::Console;
use snes_core::Snes;
use std::{env, fs};

fn main() {
    let args: Vec<String> = env::args().collect();
    let rom_path = &args[1];
    let frames: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(600);
    let wav_path = &args[3];
    let data = fs::read(rom_path).unwrap();
    let mut s = Snes::new(&data).unwrap();
    let rate = s.audio_rate();
    let channels = s.audio_channels();
    let mut all: Vec<f32> = Vec::new();
    let mut peak = 0f32;
    let mut frame_peaks: Vec<f32> = Vec::new();
    for _ in 0..frames {
        s.run_frame();
        let mut buf = Vec::new();
        s.drain_audio(&mut buf);
        let fp = buf.iter().fold(0f32, |m, v| m.max(v.abs()));
        frame_peaks.push(fp);
        for &v in &buf {
            peak = peak.max(v.abs());
        }
        all.extend_from_slice(&buf);
    }
    let n = all.len() / channels;
    let mut sumsq = 0f64;
    let mut clipped = 0usize;
    let mut diff = 0f64;
    for f in 0..n {
        let l = all[f * channels] as f64;
        let r = if channels > 1 { all[f * channels + 1] as f64 } else { l };
        sumsq += (l * l + r * r) * 0.5;
        if l.abs() >= 0.999 || r.abs() >= 0.999 {
            clipped += 1;
        }
        diff += (l - r).abs() / 2.0;
    }
    let rms = (sumsq / n.max(1) as f64).sqrt();
    println!(
        "ROM {} | {} frames | rate {} ch {} | samples {} ({:.2}s) | peak {:.4} | rms {:.4} | clipped {} | L/R diff mean {:.4}",
        s.info().title,
        frames,
        rate,
        channels,
        all.len(),
        n as f64 / rate as f64,
        peak,
        rms,
        clipped,
        diff / n.max(1) as f64
    );
    print!("picos cada 30 cuadros:");
    for (i, p) in frame_peaks.iter().enumerate() {
        if i % 30 == 0 {
            print!(" {:.3}", p);
        }
    }
    println!();
    // primeros 20 valores no nulos
    let first_nonzero = all.iter().position(|v| v.abs() > 0.0001);
    println!("primer sonido en muestra {:?} (~{:.2}s)", first_nonzero, first_nonzero.unwrap_or(0) as f64 / (rate as f64 * channels as f64));
    // wav
    let mut b = Vec::with_capacity(44 + all.len() * 2);
    let ch = channels as u16;
    let data_len = (all.len() * 2) as u32;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&ch.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * ch as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(ch * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for &v in &all {
        b.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    fs::write(wav_path, b).unwrap();
    println!("WAV: {}", wav_path);
}
