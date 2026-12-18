//! S-DSP: 8 voces con muestras BRR, envolventes ADSR/GAIN, modulación de tono, ruido,
//! eco con filtro FIR y volúmenes. Genera una muestra estéreo cada 32 ciclos del SPC700 (32 kHz).
//!
//! Aproximación conocida: la interpolación usa una campana gaussiana calculada (4 puntos), no la
//! tabla exacta de 512 valores del chip, así que el timbre es muy parecido pero no idéntico.

use emu_core::{StateReader, StateWriter};

/// Muestras entre pasos de la envolvente según el índice de tasa (0 = nunca).
const RATES: [u32; 32] = [
    0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32, 24, 20, 16, 12, 10, 8, 6, 5, 4, 3,
    2, 1,
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Env {
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    env_state: Env,
    env: i32,
    env_cnt: u32,
    addr: u16,
    hdr: u8,
    block: [i16; 16],
    prev: [i16; 3],
    counter: u32,
    p1: i32,
    p2: i32,
    out: i32,
}

impl Voice {
    const fn new() -> Self {
        Self {
            active: false,
            env_state: Env::Release,
            env: 0,
            env_cnt: 0,
            addr: 0,
            hdr: 0,
            block: [0; 16],
            prev: [0; 3],
            counter: 0,
            p1: 0,
            p2: 0,
            out: 0,
        }
    }

    /// ¿Toca avanzar la envolvente en esta muestra con esa tasa?
    fn tick(&mut self, rate: usize) -> bool {
        let period = RATES[rate & 31];
        if period == 0 {
            return false;
        }
        self.env_cnt += 1;
        if self.env_cnt >= period {
            self.env_cnt = 0;
            true
        } else {
            false
        }
    }

    fn step_env(&mut self, adsr1: u8, adsr2: u8, gain: u8, key_off: bool) {
        if key_off {
            self.env_state = Env::Release;
        }
        if self.env_state == Env::Release {
            self.env -= 8;
            if self.env <= 0 {
                self.env = 0;
                self.active = false;
            }
            return;
        }
        if adsr1 & 0x80 != 0 {
            match self.env_state {
                Env::Attack => {
                    let rate = ((adsr1 & 0x0F) as usize) * 2 + 1;
                    if self.tick(rate) {
                        self.env += if rate == 31 { 1024 } else { 32 };
                        if self.env >= 0x7E0 {
                            self.env_state = Env::Decay;
                        }
                        self.env = self.env.min(0x7FF);
                    }
                }
                Env::Decay => {
                    let rate = (((adsr1 >> 4) & 7) as usize) * 2 + 16;
                    if self.tick(rate) {
                        self.env -= ((self.env - 1) >> 8) + 1;
                    }
                    if (self.env >> 8) <= (adsr2 >> 5) as i32 {
                        self.env_state = Env::Sustain;
                    }
                }
                _ => {
                    if self.tick((adsr2 & 0x1F) as usize) {
                        self.env -= ((self.env - 1) >> 8) + 1;
                    }
                }
            }
            self.env = self.env.max(0);
        } else if gain & 0x80 == 0 {
            self.env = ((gain & 0x7F) as i32) << 4;
        } else if self.tick((gain & 0x1F) as usize) {
            match (gain >> 5) & 3 {
                0 => self.env -= 32,
                1 => self.env -= ((self.env - 1) >> 8) + 1,
                2 => self.env += 32,
                _ => self.env += if self.env < 0x600 { 32 } else { 8 },
            }
            self.env = self.env.clamp(0, 0x7FF);
        }
    }
}

/// Decodifica un bloque BRR de 9 bytes en 16 muestras de 15 bits. `p1`/`p2` son las dos anteriores.
pub fn decode_block(ram: &[u8], addr: u16, p1: &mut i32, p2: &mut i32) -> [i16; 16] {
    let h = ram[addr as usize];
    let range = (h >> 4) as i32;
    let filter = (h >> 2) & 3;
    let mut out = [0i16; 16];
    for (i, o) in out.iter_mut().enumerate() {
        let b = ram[(addr as usize + 1 + i / 2) & 0xFFFF];
        let nib = if i % 2 == 0 { b >> 4 } else { b & 0x0F } as i32;
        let n = (nib << 28) >> 28; // 4 bits con signo
        let mut s = if range <= 12 { (n << range) >> 1 } else if n < 0 { -2048 } else { 0 };
        let (a, b2) = (*p1, *p2);
        match filter {
            0 => {}
            1 => s += a + ((-a) >> 4),
            2 => s += (a << 1) + ((-((a << 1) + a)) >> 5) - b2 + (b2 >> 4),
            _ => s += (a << 1) + ((-(a + (a << 2) + (a << 3))) >> 6) - b2 + (((b2 << 1) + b2) >> 4),
        }
        s = s.clamp(-32768, 32767);
        s = (((s << 1) as i16) >> 1) as i32; // se envuelve a 15 bits
        *p2 = *p1;
        *p1 = s;
        *o = s as i16;
    }
    out
}

pub struct Dsp {
    pub regs: [u8; 128],
    voices: [Voice; 8],
    noise: u16,
    noise_cnt: u32,
    echo_pos: usize,
    fir_l: [i32; 8],
    fir_r: [i32; 8],
    /// Pesos de la interpolación para cada fracción (0..255), sumando 2048.
    kernel: Vec<[i32; 4]>,
}

impl Default for Dsp {
    fn default() -> Self {
        Self::new()
    }
}

impl Dsp {
    pub fn new() -> Self {
        let mut regs = [0u8; 128];
        regs[0x6C] = 0xE0; // FLG: reset + silencio + eco apagado
        let sigma = 0.6f64;
        let kernel = (0..256)
            .map(|f| {
                let x = -1.0 + f as f64 / 256.0;
                let w: Vec<f64> = [-3.0f64, -2.0, -1.0, 0.0].iter().map(|t| (-((x - t) * (x - t)) / (2.0 * sigma * sigma)).exp()).collect();
                let sum: f64 = w.iter().sum();
                let mut k = [0i32; 4];
                let mut acc = 0;
                for i in 0..3 {
                    k[i] = (w[i] / sum * 2048.0).round() as i32;
                    acc += k[i];
                }
                k[3] = 2048 - acc;
                k
            })
            .collect();
        Self { regs, voices: [Voice::new(); 8], noise: 0x4000, noise_cnt: 0, echo_pos: 0, fir_l: [0; 8], fir_r: [0; 8], kernel }
    }

    pub fn read(&self, addr: u8) -> u8 {
        self.regs[(addr & 0x7F) as usize]
    }

    pub fn write(&mut self, addr: u8, v: u8) {
        if addr >= 0x80 {
            return;
        }
        if addr == 0x7C {
            self.regs[0x7C] = 0; // cualquier escritura borra ENDX
        } else {
            self.regs[addr as usize] = v;
        }
    }

    fn key_on(&mut self, i: usize, ram: &[u8]) {
        let dir = (self.regs[0x5D] as usize) << 8;
        let srcn = self.regs[i * 16 + 4] as usize;
        let e = (dir + srcn * 4) & 0xFFFF;
        let start = ram[e] as u16 | (ram[(e + 1) & 0xFFFF] as u16) << 8;
        let mut v = Voice::new();
        v.active = true;
        v.env_state = Env::Attack;
        v.addr = start;
        v.hdr = ram[start as usize];
        v.block = decode_block(ram, start, &mut v.p1, &mut v.p2);
        self.voices[i] = v;
        self.regs[0x7C] &= !(1 << i);
    }

    /// Una muestra estéreo (32 kHz).
    pub fn sample(&mut self, ram: &mut [u8]) -> (i16, i16) {
        let flg = self.regs[0x6C];
        if flg & 0x80 != 0 {
            for v in self.voices.iter_mut() {
                v.active = false;
                v.env = 0;
            }
        }
        let kon = std::mem::take(&mut self.regs[0x4C]);
        for i in 0..8 {
            if kon & (1 << i) != 0 {
                self.key_on(i, ram);
            }
        }
        // ruido
        let rate = (flg & 0x1F) as usize;
        if RATES[rate] != 0 {
            self.noise_cnt += 1;
            if self.noise_cnt >= RATES[rate] {
                self.noise_cnt = 0;
                let fb = (self.noise ^ (self.noise >> 1)) & 1;
                self.noise = (self.noise >> 1) | (fb << 14);
            }
        }
        let noise_val = (((self.noise << 1) as i16) >> 1) as i32;

        let (koff, non, pmon, eon) = (self.regs[0x5C], self.regs[0x3D], self.regs[0x2D], self.regs[0x4D]);
        let (mut left, mut right, mut echo_l, mut echo_r) = (0i32, 0i32, 0i32, 0i32);
        let mut prev_out = 0i32;

        for i in 0..8 {
            let x = i * 16;
            let mut v = self.voices[i];
            if !v.active {
                self.regs[x + 8] = 0;
                self.regs[x + 9] = 0;
                v.out = 0;
                self.voices[i] = v;
                prev_out = 0;
                continue;
            }
            let (adsr1, adsr2, gain) = (self.regs[x + 5], self.regs[x + 6], self.regs[x + 7]);
            v.step_env(adsr1, adsr2, gain, koff & (1 << i) != 0);
            if !v.active {
                self.voices[i] = v;
                prev_out = 0;
                continue;
            }

            let s = if non & (1 << i) != 0 {
                noise_val
            } else {
                let idx = (v.counter >> 12) as i32;
                let f = ((v.counter >> 4) & 0xFF) as usize;
                let tap = |k: i32| -> i32 {
                    if k >= 0 { v.block[k as usize] as i32 } else { v.prev[(3 + k) as usize] as i32 }
                };
                let w = &self.kernel[f];
                let sum = w[0] * tap(idx - 3) + w[1] * tap(idx - 2) + w[2] * tap(idx - 1) + w[3] * tap(idx);
                (sum >> 11).clamp(-32768, 32767)
            };
            let out = (s * v.env) >> 11;
            v.out = out;
            self.regs[x + 8] = (v.env >> 4) as u8;
            self.regs[x + 9] = (out >> 7) as u8;

            // avanzar la posición dentro de la muestra
            let mut pitch = (((self.regs[x + 3] & 0x3F) as u32) << 8) | self.regs[x + 2] as u32;
            if i > 0 && pmon & (1 << i) != 0 {
                let factor = (prev_out >> 5) + 0x400;
                pitch = ((pitch as i32 * factor) >> 10).clamp(0, 0x3FFF) as u32;
            }
            v.counter += pitch;
            while v.counter >= 16 << 12 {
                v.counter -= 16 << 12;
                v.prev = [v.block[13], v.block[14], v.block[15]];
                if v.hdr & 1 != 0 {
                    self.regs[0x7C] |= 1 << i;
                    if v.hdr & 2 != 0 {
                        let dir = (self.regs[0x5D] as usize) << 8;
                        let e = (dir + self.regs[x + 4] as usize * 4 + 2) & 0xFFFF;
                        v.addr = ram[e] as u16 | (ram[(e + 1) & 0xFFFF] as u16) << 8;
                    } else {
                        v.active = false;
                        v.env = 0;
                        break;
                    }
                } else {
                    v.addr = v.addr.wrapping_add(9);
                }
                v.hdr = ram[v.addr as usize];
                v.block = decode_block(ram, v.addr, &mut v.p1, &mut v.p2);
            }
            self.voices[i] = v;
            prev_out = out;

            let l = (out * self.regs[x] as i8 as i32) >> 7;
            let r = (out * self.regs[x + 1] as i8 as i32) >> 7;
            left += l;
            right += r;
            if eon & (1 << i) != 0 {
                echo_l += l;
                echo_r += r;
            }
        }
        let left = left.clamp(-32768, 32767);
        let right = right.clamp(-32768, 32767);

        // eco
        let esa = (self.regs[0x6D] as usize) << 8;
        let edl = (self.regs[0x7D] & 0x0F) as usize;
        let len = if edl == 0 { 4 } else { edl * 0x800 };
        if self.echo_pos >= len {
            self.echo_pos = 0;
        }
        let a = (esa + self.echo_pos) & 0xFFFF;
        let read16 = |ram: &[u8], at: usize| i16::from_le_bytes([ram[at & 0xFFFF], ram[(at + 1) & 0xFFFF]]) as i32;
        self.fir_l.rotate_left(1);
        self.fir_r.rotate_left(1);
        self.fir_l[7] = read16(ram, a) >> 1;
        self.fir_r[7] = read16(ram, a + 2) >> 1;
        let (mut fl, mut fr) = (0i32, 0i32);
        for k in 0..8 {
            let c = self.regs[0x0F + 0x10 * k] as i8 as i32;
            fl += self.fir_l[k] * c;
            fr += self.fir_r[k] * c;
        }
        let (fl, fr) = ((fl >> 6).clamp(-32768, 32767), (fr >> 6).clamp(-32768, 32767));
        if flg & 0x20 == 0 {
            let efb = self.regs[0x0D] as i8 as i32;
            let wl = (echo_l + ((fl * efb) >> 7)).clamp(-32768, 32767) as i16;
            let wr = (echo_r + ((fr * efb) >> 7)).clamp(-32768, 32767) as i16;
            for (k, b) in wl.to_le_bytes().iter().chain(wr.to_le_bytes().iter()).enumerate() {
                ram[(a + k) & 0xFFFF] = *b;
            }
        }
        self.echo_pos += 4;
        if self.echo_pos >= len {
            self.echo_pos = 0;
        }

        // mezcla final
        let vol = |r: usize| self.regs[r] as i8 as i32;
        let ol = ((left * vol(0x0C)) >> 7) + ((fl * vol(0x2C)) >> 7);
        let or = ((right * vol(0x1C)) >> 7) + ((fr * vol(0x3C)) >> 7);
        if flg & 0x40 != 0 {
            (0, 0)
        } else {
            (ol.clamp(-32768, 32767) as i16, or.clamp(-32768, 32767) as i16)
        }
    }

    // ---------------------------------------------------------------- estado guardado
    pub fn save_state(&self, w: &mut StateWriter) {
        w.bytes(&self.regs);
        for v in &self.voices {
            w.bool(v.active);
            w.u8(match v.env_state {
                Env::Attack => 0,
                Env::Decay => 1,
                Env::Sustain => 2,
                Env::Release => 3,
            });
            w.i32(v.env);
            w.u32(v.env_cnt);
            w.u16(v.addr);
            w.u8(v.hdr);
            for s in v.block.iter().chain(v.prev.iter()) {
                w.i16(*s);
            }
            w.u32(v.counter);
            w.i32(v.p1);
            w.i32(v.p2);
            w.i32(v.out);
        }
        w.u16(self.noise);
        w.u32(self.noise_cnt);
        w.u32(self.echo_pos as u32);
        for s in self.fir_l.iter().chain(self.fir_r.iter()) {
            w.i32(*s);
        }
    }

    pub fn load_state(&mut self, r: &mut StateReader) {
        r.bytes_into(&mut self.regs);
        for v in self.voices.iter_mut() {
            v.active = r.bool();
            v.env_state = match r.u8() {
                0 => Env::Attack,
                1 => Env::Decay,
                2 => Env::Sustain,
                _ => Env::Release,
            };
            v.env = r.i32().clamp(0, 0x7FF);
            v.env_cnt = r.u32();
            v.addr = r.u16();
            v.hdr = r.u8();
            for s in v.block.iter_mut().chain(v.prev.iter_mut()) {
                *s = r.i16();
            }
            v.counter = r.u32() % (16 << 12);
            v.p1 = r.i32();
            v.p2 = r.i32();
            v.out = r.i32();
        }
        self.noise = r.u16().max(1);
        self.noise_cnt = r.u32();
        self.echo_pos = (r.u32() as usize) & 0xFFFF;
        for s in self.fir_l.iter_mut().chain(self.fir_r.iter_mut()) {
            *s = r.i32();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Voz 0 con un bloque BRR de continua (todas las muestras = 14336) que se repite en bucle.
    fn con_voz_continua() -> (Dsp, Vec<u8>) {
        let mut ram = vec![0u8; 0x10000];
        ram[0x200..0x204].copy_from_slice(&[0x00, 0x03, 0x00, 0x03]); // DIR $0200: inicio y bucle en $0300
        ram[0x300] = 0xC3; // rango 12, filtro 0, bucle + fin
        for b in &mut ram[0x301..0x309] {
            *b = 0x77; // nibble +7 -> (7 << 12) >> 1 = 14336
        }
        let mut d = Dsp::new();
        for (r, v) in [(0x6C, 0x00), (0x5D, 0x02), (0x0C, 0x7F), (0x1C, 0x7F), (0x00, 0x7F), (0x01, 0x7F), (0x02, 0x00), (0x03, 0x10), (0x04, 0x00), (0x05, 0x8F), (0x06, 0xE0)] {
            d.write(r, v);
        }
        (d, ram)
    }

    #[test]
    fn decodifica_filtros_brr() {
        let mut ram = vec![0u8; 0x10000];
        ram[0x100] = 0x00; // rango 0, filtro 0
        ram[0x101] = 0x12; // nibbles 1 y 2
        ram[0x102] = 0xF8; // -1 y -8
        let (mut p1, mut p2) = (0, 0);
        let b = decode_block(&ram, 0x100, &mut p1, &mut p2);
        assert_eq!(&b[0..4], &[0, 1, -1, -4]);
        // filtro 1 con p1 = 100 y nibble 0: 100 + ((-100) >> 4) = 93
        ram[0x200] = 0x04;
        ram[0x201] = 0x00;
        let (mut p1, mut p2) = (100, 0);
        let b = decode_block(&ram, 0x200, &mut p1, &mut p2);
        assert_eq!(b[0], 93);
        // rango inválido (>12): negativo -> -2048, positivo -> 0
        ram[0x300] = 0xD0;
        ram[0x301] = 0x8F;
        let (mut p1, mut p2) = (0, 0);
        let b = decode_block(&ram, 0x300, &mut p1, &mut p2);
        assert_eq!((b[0], b[1]), (-2048, -2048));
    }

    #[test]
    fn el_kernel_conserva_la_continua() {
        let d = Dsp::new();
        for k in &d.kernel {
            assert_eq!(k.iter().sum::<i32>(), 2048);
        }
    }

    #[test]
    fn una_voz_suena_con_su_volumen() {
        let (mut d, mut ram) = con_voz_continua();
        d.write(0x4C, 0x01);
        let mut last = (0, 0);
        for _ in 0..200 {
            last = d.sample(&mut ram);
        }
        // 14336 * (env 2047/2048) * (127/128) * (127/128) ~ 14.1k
        assert!((13_800..14_300).contains(&(last.0 as i32)), "izquierda {}", last.0);
        assert_eq!(last.0, last.1);
        assert_eq!(d.read(0x08), 0x7F, "ENVX al máximo");
        assert_eq!(d.read(0x7C) & 1, 1, "ENDX marca el fin de la muestra");
        d.write(0x7C, 0xFF);
        assert_eq!(d.read(0x7C), 0);
    }

    #[test]
    fn koff_apaga_con_liberacion() {
        let (mut d, mut ram) = con_voz_continua();
        d.write(0x4C, 0x01);
        for _ in 0..50 {
            d.sample(&mut ram);
        }
        d.write(0x5C, 0x01);
        let mut peak_after = 0;
        for i in 0..400 {
            let s = d.sample(&mut ram);
            if i > 300 {
                peak_after = peak_after.max((s.0 as i32).abs());
            }
        }
        assert_eq!(peak_after, 0, "tras ~256 muestras la envolvente llega a cero");
    }

    #[test]
    fn mute_y_reset_dan_silencio() {
        let (mut d, mut ram) = con_voz_continua();
        d.write(0x4C, 0x01);
        d.write(0x6C, 0x40);
        for _ in 0..20 {
            assert_eq!(d.sample(&mut ram), (0, 0));
        }
        d.write(0x6C, 0x80);
        d.sample(&mut ram);
        d.write(0x6C, 0x00);
        assert_eq!(d.sample(&mut ram), (0, 0), "reset detuvo las voces");
    }

    #[test]
    fn decaimiento_se_detiene_en_el_nivel_de_sostenimiento() {
        let (mut d, mut ram) = con_voz_continua();
        d.write(0x05, 0xFF); // ataque rápido, decaimiento rápido
        d.write(0x06, 0x60); // nivel de sostenimiento 3, tasa 0 (se mantiene)
        d.write(0x4C, 0x01);
        for _ in 0..3000 {
            d.sample(&mut ram);
        }
        assert_eq!(d.voices[0].env >> 8, 3);
    }

    #[test]
    fn modo_gain_directo() {
        let (mut d, mut ram) = con_voz_continua();
        d.write(0x05, 0x00); // sin ADSR
        d.write(0x07, 0x20); // GAIN directo = 0x20 << 4 = 512 (1/4 del máximo)
        d.write(0x4C, 0x01);
        let mut last = 0;
        for _ in 0..50 {
            last = d.sample(&mut ram).0 as i32;
        }
        assert!((3_400..3_700).contains(&last), "con un cuarto de envolvente: {last}");
    }

    #[test]
    fn el_tono_cambia_la_velocidad() {
        // bloque con una rampa: la posición avanza el doble con tono $2000
        let (mut d, mut ram) = con_voz_continua();
        d.write(0x03, 0x20);
        d.write(0x4C, 0x01);
        for _ in 0..8 {
            d.sample(&mut ram);
        }
        // 8 muestras a 2.0 = 16 posiciones: ya dio una vuelta al bloque (ENDX)
        assert_eq!(d.read(0x7C) & 1, 1);
        let (mut d2, mut ram2) = con_voz_continua();
        d2.write(0x4C, 0x01);
        for _ in 0..8 {
            d2.sample(&mut ram2);
        }
        assert_eq!(d2.read(0x7C) & 1, 0, "a velocidad 1.0 todavía no");
    }

    #[test]
    fn el_ruido_suena_y_cambia() {
        let (mut d, mut ram) = con_voz_continua();
        d.write(0x3D, 0x01); // NON voz 0
        d.write(0x6C, 0x1F); // tasa de ruido máxima
        d.write(0x4C, 0x01);
        let v: Vec<i16> = (0..200).map(|_| d.sample(&mut ram).0).collect();
        let distintos: std::collections::HashSet<_> = v.iter().collect();
        assert!(distintos.len() > 20, "el ruido debe variar");
    }

    #[test]
    fn el_eco_escribe_su_buffer() {
        let (mut d, mut ram) = con_voz_continua();
        for (r, v) in [(0x4D, 0x01), (0x6D, 0x40), (0x7D, 0x01), (0x0D, 0x00), (0x2C, 0x40), (0x3C, 0x40), (0x6C, 0x00)] {
            d.write(r, v);
        }
        d.write(0x7F, 0x40); // FIR: última toma (la más nueva)
        d.write(0x4C, 0x01);
        for _ in 0..300 {
            d.sample(&mut ram);
        }
        assert!(ram[0x4000..0x4200].iter().any(|&b| b != 0), "debe escribir en $4000");
        // con la escritura de eco desactivada no toca la RAM
        let (mut d, mut ram) = con_voz_continua();
        for (r, v) in [(0x4D, 0x01), (0x6D, 0x40), (0x7D, 0x01), (0x6C, 0x20)] {
            d.write(r, v);
        }
        d.write(0x4C, 0x01);
        for _ in 0..300 {
            d.sample(&mut ram);
        }
        assert!(ram[0x4000..0x4200].iter().all(|&b| b == 0));
    }

    #[test]
    fn estado_ida_y_vuelta_continua_igual() {
        let (mut a, mut ram_a) = con_voz_continua();
        a.write(0x4C, 0x01);
        for _ in 0..100 {
            a.sample(&mut ram_a);
        }
        let mut w = StateWriter::new();
        a.save_state(&mut w);
        let data = w.into_inner();
        let mut b = Dsp::new();
        let mut r = StateReader::new(&data);
        b.load_state(&mut r);
        assert!(r.finish().is_ok());
        let mut ram_b = ram_a.clone();
        for _ in 0..200 {
            assert_eq!(a.sample(&mut ram_a), b.sample(&mut ram_b));
        }
    }
}
