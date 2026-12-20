//! cargo run --release -p gb-core --example shot -- juego.gb 120 captura.ppm [dmg|pocket|gbc]
use emu_core::Console;
use gb_core::{GameBoy, Model};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).expect("ROM");
    let frames: u32 = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(60);
    let mut gb = match a.get(4).and_then(|m| Model::from_id(m)) {
        Some(m) => GameBoy::with_model(&rom, m).unwrap(),
        None => GameBoy::new(&rom).unwrap(),
    };
    for _ in 0..frames {
        gb.run_frame();
    }
    let (w, h) = gb.resolution();
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for &p in gb.framebuffer() {
        out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
    }
    std::fs::write(&a[3], out).unwrap();
    println!("{} | color: {} | serial: {:?}", gb.info().title, gb.is_color(), String::from_utf8_lossy(gb.serial_output()));
}
