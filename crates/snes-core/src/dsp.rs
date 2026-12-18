//! S-DSP (Sony CXD1222Q-1): 8 voces con muestras BRR, interpolación gaussiana,
//! envolventes ADSR/GAIN, ruido, eco con filtro FIR y mezcla estéreo.
//! Genera una muestra (L, R) cada 32 ciclos del SPC700 (≈32 kHz).

pub const REGISTERS: usize = 128;

/// Cada cuántos samples del DSP se dispara un evento del contador (tasas 0..31).
const COUNTER_RATE: [u16; 32] = [
    0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32, 24, 20, 16, 12, 10, 8, 6, 5, 4,
    3, 2, 1,
];

/// Desfase del contador para cada tasa (así no todas caen en el mismo sample).
const COUNTER_OFFSET: [u16; 32] = [
    0, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0,
    1040, 536, 0, 1040, 0, 0,
];

const COUNTER_PERIOD: u16 = 30720; // 2048 * 5 * 3

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EnvMode {
    Release = 0,
    Attack = 1,
    Decay = 2,
    Sustain = 3,
}

#[derive(Clone, Copy)]
struct Voice {
    // registros del DSP
    volume: [i8; 2],
    pitch: u16,
    source: u8,
    adsr0: u8,
    adsr1: u8,
    gain: u8,
    keyon: bool,
    keyoff: bool,
    modulate: bool,
    noise: bool,
    echo: bool,
    // estado interno
    buffer: [i16; 12],
    buffer_offset: u8,
    gaussian_offset: u16,
    brr_address: u16,
    brr_offset: u8,
    keyon_delay: u8,
    env_mode: EnvMode,
    envelope: i32,
    env_internal: i32,
    keylatch: bool,
    keyon_latch: bool,
    keyoff_latch: bool,
    end: bool,
    looped: bool,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            volume: [0; 2],
            pitch: 0,
            source: 0,
            adsr0: 0,
            adsr1: 0,
            gain: 0,
            keyon: false,
            keyoff: false,
            modulate: false,
            noise: false,
            echo: false,
            buffer: [0; 12],
            buffer_offset: 0,
            gaussian_offset: 0,
            brr_address: 0,
            brr_offset: 1,
            keyon_delay: 0,
            env_mode: EnvMode::Release,
            envelope: 0,
            env_internal: 0,
            keylatch: false,
            keyon_latch: false,
            keyoff_latch: false,
            end: false,
            looped: false,
        }
    }
}

pub struct Dsp {
    pub reg: [u8; REGISTERS],
    voices: [Voice; 8],
    gaussian: [i16; 512],
    counter: u16,
    clock_sample: bool,
    // volumen principal y FLG
    mvol: [i8; 2],
    mute: bool,
    reset: bool,
    // eco
    evol: [i8; 2],
    efb: i8,
    fir: [i8; 8],
    echo_page_reg: u8,
    echo_delay: u8,
    echo_readonly: bool,
    echo_page: u8,
    echo_offset: u16,
    echo_length: u16,
    echo_history: [[i16; 8]; 2],
    echo_history_offset: u8,
    echo_input: [i16; 2],
    // ruido
    noise_lfsr: u16,
    noise_freq: u8,
    // directorio de muestras
    dir: u8,
}

impl Default for Dsp {
    fn default() -> Self {
        Self::new()
    }
}

fn clamp16(v: i32) -> i32 {
    v.clamp(-32768, 32767)
}

fn read16(ram: &[u8], addr: u16) -> u16 {
    let a = addr as usize & 0xFFFF;
    let b = (addr.wrapping_add(1)) as usize & 0xFFFF;
    ram[a] as u16 | (ram[b] as u16) << 8
}

fn write16(ram: &mut [u8], addr: u16, v: u16) {
    let a = addr as usize & 0xFFFF;
    let b = (addr.wrapping_add(1)) as usize & 0xFFFF;
    ram[a] = v as u8;
    ram[b] = (v >> 8) as u8;
}

impl Dsp {
    pub fn new() -> Self {
        let mut dsp = Self {
            reg: [0; REGISTERS],
            voices: std::array::from_fn(|_| Voice::default()),
            gaussian: [0; 512],
            counter: 0,
            clock_sample: true,
            mvol: [0; 2],
            mute: true,
            reset: true,
            evol: [0; 2],
            efb: 0,
            fir: [0; 8],
            echo_page_reg: 0,
            echo_delay: 0,
            echo_readonly: true,
            echo_page: 0,
            echo_offset: 0,
            echo_length: 0,
            echo_history: [[0; 8]; 2],
            echo_history_offset: 0,
            echo_input: [0; 2],
            noise_lfsr: 0x4000,
            noise_freq: 0,
            dir: 0,
        };
        dsp.build_gaussian_table();
        dsp
    }

    /// Tabla gaussiana de 512 coeficientes (misma construcción que el hardware documentado).
    fn build_gaussian_table(&mut self) {
        let mut table = [0f64; 512];
        for n in 0..512 {
            let k = 0.5 + n as f64;
            let s = (std::f64::consts::PI * k * 1.280 / 1024.0).sin();
            let t = ((std::f64::consts::PI * k * 2.000 / 1023.0).cos() - 1.0) * 0.50;
            let u = ((std::f64::consts::PI * k * 4.000 / 1023.0).cos() - 1.0) * 0.08;
            let r = s * (t + u + 1.0) / k;
            table[511 - n] = r;
        }
        for phase in 0..128 {
            let sum = table[phase] + table[phase + 256] + table[511 - phase] + table[255 - phase];
            let scale = 2048.0 / sum;
            self.gaussian[phase] = (table[phase] * scale + 0.5) as i16;
            self.gaussian[phase + 256] = (table[phase + 256] * scale + 0.5) as i16;
            self.gaussian[511 - phase] = (table[511 - phase] * scale + 0.5) as i16;
            self.gaussian[255 - phase] = (table[255 - phase] * scale + 0.5) as i16;
        }
    }

    // ---------------------------------------------------------------- registros
    pub fn read(&self, address: u8) -> u8 {
        self.reg[(address & 0x7F) as usize]
    }

    pub fn write(&mut self, address: u8, data: u8) {
        let address = address & 0x7F;
        self.reg[address as usize] = data;
        match address {
            0x0C => self.mvol[0] = data as i8, // MVOLL
            0x1C => self.mvol[1] = data as i8, // MVOLR
            0x2C => self.evol[0] = data as i8, // EVOLL
            0x3C => self.evol[1] = data as i8, // EVOLR
            0x4C => {
                // KON
                for (n, v) in self.voices.iter_mut().enumerate() {
                    let on = data & (1 << n) != 0;
                    v.keyon = on;
                    v.keylatch = on;
                }
            }
            0x5C => {
                // KOFF
                for (n, v) in self.voices.iter_mut().enumerate() {
                    v.keyoff = data & (1 << n) != 0;
                }
            }
            0x6C => {
                // FLG: frecuencia de ruido, eco desactivado, silencio, reset
                self.noise_freq = data & 0x1F;
                self.echo_readonly = data & 0x20 != 0;
                self.mute = data & 0x40 != 0;
                self.reset = data & 0x80 != 0;
            }
            0x7C => {
                // ENDX: se limpia siempre al escribir
                for v in self.voices.iter_mut() {
                    v.end = false;
                }
                self.reg[0x7C] = 0;
            }
            0x0D => self.efb = data as i8, // EFB
            0x2D => {
                // PMON (la voz 0 no puede modularse)
                for (n, v) in self.voices.iter_mut().enumerate() {
                    v.modulate = data & (1 << n) != 0;
                }
                self.voices[0].modulate = false;
            }
            0x3D => {
                // NON
                for (n, v) in self.voices.iter_mut().enumerate() {
                    v.noise = data & (1 << n) != 0;
                }
            }
            0x4D => {
                // EON
                for (n, v) in self.voices.iter_mut().enumerate() {
                    v.echo = data & (1 << n) != 0;
                }
            }
            0x5D => self.dir = data,          // DIR
            0x6D => self.echo_page_reg = data, // ESA
            0x7D => self.echo_delay = data & 0x0F, // EDL
            _ => {}
        }
        let n = ((address >> 4) & 7) as usize;
        match address & 0x0F {
            0x00 => self.voices[n].volume[0] = data as i8, // VxVOLL
            0x01 => self.voices[n].volume[1] = data as i8, // VxVOLR
            0x02 => self.voices[n].pitch = (self.voices[n].pitch & 0x3F00) | data as u16, // VxPITCHL
            0x03 => self.voices[n].pitch = (self.voices[n].pitch & 0x00FF) | ((data as u16 & 0x3F) << 8), // VxPITCHH
            0x04 => self.voices[n].source = data, // VxSRCN
            0x05 => self.voices[n].adsr0 = data,  // VxADSR1
            0x06 => self.voices[n].adsr1 = data,  // VxADSR2
            0x07 => self.voices[n].gain = data,   // VxGAIN
            0x0F => self.fir[n] = data as i8,     // FIRx
            _ => {}
        }
    }

    /// Reinicia el estado interno (voces, eco, contador) conservando los 128 registros.
    pub fn restore_registers(&mut self, regs: &[u8; REGISTERS]) {
        let gaussian = self.gaussian;
        *self = Self::new();
        self.gaussian = gaussian;
        for (addr, &v) in regs.iter().enumerate() {
            self.write(addr as u8, v);
        }
        for v in self.voices.iter_mut() {
            v.keyon = false;
            v.keyoff = false;
            v.keylatch = false;
            v.keyon_latch = false;
            v.keyoff_latch = false;
            v.keyon_delay = 0;
            v.end = false;
        }
        self.reg[0x7C] = 0;
    }

    // ---------------------------------------------------------------- contadores
    fn counter_poll(&self, rate: u32) -> bool {
        if rate == 0 {
            return false;
        }
        let i = rate as usize & 0x1F;
        (self.counter as u32 + COUNTER_OFFSET[i] as u32) % COUNTER_RATE[i] as u32 == 0
    }

    // ---------------------------------------------------------------- envolvente
    fn envelope_run(&self, v: &mut Voice, adsr0: u8) {
        let mut envelope = v.envelope;

        if v.env_mode == EnvMode::Release {
            envelope -= 0x8;
            if envelope < 0 {
                envelope = 0;
            }
            v.envelope = envelope;
            return;
        }

        let mut rate: u32;
        let mut env_data: u8 = v.adsr1;
        if adsr0 & 0x80 != 0 {
            // modo ADSR
            if v.env_mode >= EnvMode::Decay {
                envelope -= 1;
                envelope -= envelope >> 8;
                rate = (env_data & 0x1F) as u32;
                if v.env_mode == EnvMode::Decay {
                    rate = ((adsr0 >> 4) & 7) as u32 * 2 + 16;
                }
            } else {
                // ataque
                rate = ((adsr0 & 0x0F) as u32) * 2 + 1;
                envelope += if rate < 31 { 0x20 } else { 0x400 };
            }
        } else {
            // modo GAIN
            env_data = v.gain;
            let mode = env_data >> 5;
            if mode < 4 {
                envelope = (env_data as i32) << 4;
                rate = 31;
            } else {
                rate = (env_data & 0x1F) as u32;
                if mode == 4 {
                    envelope -= 0x20; // bajada lineal
                } else if mode < 6 {
                    envelope -= 1; // bajada exponencial
                    envelope -= envelope >> 8;
                } else {
                    envelope += 0x20; // subida lineal
                    if mode > 6 && v.env_internal >= 0x600 {
                        envelope += 0x8 - 0x20; // subida de dos tramos
                    }
                }
            }
        }

        if (envelope >> 8) == (env_data >> 5) as i32 && v.env_mode == EnvMode::Decay {
            v.env_mode = EnvMode::Sustain;
        }
        v.env_internal = envelope;

        if envelope as u32 > 0x7FF {
            envelope = if envelope < 0 { 0 } else { 0x7FF };
            if v.env_mode == EnvMode::Attack {
                v.env_mode = EnvMode::Decay;
            }
        }

        if self.counter_poll(rate) {
            v.envelope = envelope;
        }
    }

    // ---------------------------------------------------------------- BRR
    fn brr_decode(&self, v: &mut Voice, ram: &[u8], header: u8) {
        let base = v.brr_address;
        let b0 = ram[base.wrapping_add(v.brr_offset as u16) as usize] as u32;
        let b1 = ram[base.wrapping_add(v.brr_offset as u16).wrapping_add(1) as usize] as u32;
        let mut nybbles = (b0 << 8) | b1;

        let filter = (header >> 2) & 3;
        let scale = (header >> 4) as u32;

        for _ in 0..4 {
            let mut s = ((nybbles as u16 as i16) >> 12) as i32;
            nybbles = (nybbles << 4) & 0xFFFF;

            if scale <= 12 {
                s = (s << scale) >> 1;
            } else {
                s &= !0x7FF;
            }

            let mut off = v.buffer_offset as i32 - 1;
            if off < 0 {
                off = 11;
            }
            let p1 = v.buffer[off as usize] as i32;
            off -= 1;
            if off < 0 {
                off = 11;
            }
            let p2 = (v.buffer[off as usize] as i32) >> 1;

            match filter {
                0 => {}
                1 => {
                    s += p1 >> 1;
                    s += (-p1) >> 5;
                }
                2 => {
                    s += p1;
                    s -= p2;
                    s += p2 >> 4;
                    s += (p1 * -3) >> 6;
                }
                _ => {
                    s += p1;
                    s -= p2;
                    s += (p1 * -13) >> 7;
                    s += (p2 * 3) >> 4;
                }
            }

            let s = clamp16(s);
            let doubled = (s * 2) as i16;
            v.buffer[v.buffer_offset as usize] = doubled;
            v.buffer_offset += 1;
            if v.buffer_offset >= 12 {
                v.buffer_offset = 0;
            }
        }
    }

    // ---------------------------------------------------------------- interpolación
    fn gaussian_interpolate(&self, v: &Voice) -> i32 {
        let offset = ((v.gaussian_offset >> 4) & 0xFF) as usize;
        let forward = 255 - offset;
        let reverse = offset;
        let mut o = (v.buffer_offset as usize + (v.gaussian_offset >> 12) as usize) % 12;

        let mut out = (self.gaussian[forward] as i32 * v.buffer[o] as i32) >> 11;
        o = (o + 1) % 12;
        out += (self.gaussian[forward + 256] as i32 * v.buffer[o] as i32) >> 11;
        o = (o + 1) % 12;
        out += (self.gaussian[reverse + 256] as i32 * v.buffer[o] as i32) >> 11;
        out = (out as i16) as i32;
        o = (o + 1) % 12;
        out += (self.gaussian[reverse] as i32 * v.buffer[o] as i32) >> 11;

        clamp16(out) & !1
    }

    // ---------------------------------------------------------------- una muestra estéreo
    pub fn sample(&mut self, ram: &mut [u8]) -> (i16, i16) {
        let mut main_sum = [0i32; 2];
        let mut echo_sum = [0i32; 2];
        let mut last_out = [0i16; 8];

        for n in 0..8 {
            let mut v = self.voices[n];

            // dirección de la muestra en el directorio (inicio si KON, bucle si no)
            let dir_addr = ((self.dir as u16) << 8).wrapping_add((v.source as u16) << 2);
            let next_address = if v.keyon_delay != 0 {
                read16(ram, dir_addr)
            } else {
                read16(ram, dir_addr.wrapping_add(2))
            };

            // pitch (con modulación de la voz anterior si PMON lo pide)
            let mut pitch = v.pitch & 0x3FFF;
            if v.modulate && n > 0 {
                let prev = last_out[n - 1] as i32;
                pitch = (pitch as i32).wrapping_add(((prev >> 5) * pitch as i32) >> 10) as u16 & 0x7FFF;
            }

            let adsr0 = v.adsr0;
            let header = if v.keyon_delay == 5 { 0 } else { ram[v.brr_address as usize] };

            if v.keyon_delay != 0 {
                if v.keyon_delay == 5 {
                    v.brr_address = next_address;
                    v.brr_offset = 1;
                    v.buffer_offset = 0;
                }
                v.envelope = 0;
                v.env_internal = 0;
                v.gaussian_offset = 0;
                v.keyon_delay -= 1;
                if v.keyon_delay & 3 != 0 {
                    v.gaussian_offset = 0x4000;
                }
                pitch = 0;
            }

            // interpolación gaussiana
            let mut raw = self.gaussian_interpolate(&v);
            if v.noise {
                raw = ((self.noise_lfsr << 1) as i16) as i32;
            }

            // envolvente
            let out = (((raw * v.envelope) >> 11) as i16) & !1i16;
            self.reg[(n as usize) * 0x10 + 8] = (v.envelope >> 4) as u8; // ENVX
            self.reg[(n as usize) * 0x10 + 9] = (out >> 8) as u8; // OUTX

            // silencio inmediato por fin de muestra sin bucle o reset
            if self.reset || (header & 3) == 1 {
                v.env_mode = EnvMode::Release;
                v.envelope = 0;
            }

            if v.keyoff_latch {
                v.env_mode = EnvMode::Release;
            }
            let keyon_now = v.keyon_latch;
            if keyon_now {
                v.keyon_latch = false;
                v.keyon_delay = 5;
                v.env_mode = EnvMode::Attack;
            }

            if v.keyon_delay == 0 {
                self.envelope_run(&mut v, adsr0);
            }

            // decodificación BRR
            v.looped = false;
            if v.gaussian_offset >= 0x4000 {
                self.brr_decode(&mut v, ram, header);
                v.brr_offset += 2;
                if v.brr_offset >= 9 {
                    v.brr_address = v.brr_address.wrapping_add(9);
                    if header & 1 != 0 {
                        v.brr_address = next_address;
                        v.looped = true;
                    }
                    v.brr_offset = 1;
                }
            }

            let g = (v.gaussian_offset & 0x3FFF).wrapping_add(pitch);
            v.gaussian_offset = if g > 0x7FFF { 0x7FFF } else { g };

            // mezcla
            for ch in 0..2 {
                let amp = ((out as i32) * (v.volume[ch] as i32)) >> 7;
                main_sum[ch] = clamp16(main_sum[ch] + amp);
                if v.echo {
                    echo_sum[ch] = clamp16(echo_sum[ch] + amp);
                }
            }

            v.end |= v.looped;
            if keyon_now {
                v.end = false;
            }

            last_out[n] = out;
            self.voices[n] = v;
        }

        // ENDX
        let mut endx = 0u8;
        for (n, v) in self.voices.iter().enumerate() {
            if v.end {
                endx |= 1 << n;
            }
        }
        self.reg[0x7C] = endx;

        // ---- eco ----
        self.echo_history_offset = (self.echo_history_offset + 1) & 7;
        let h_off = self.echo_history_offset as usize;
        let addr = ((self.echo_page as u16) << 8).wrapping_add(self.echo_offset);

        let s0 = (read16(ram, addr) as i16) >> 1;
        let s1 = (read16(ram, addr.wrapping_add(2)) as i16) >> 1;
        self.echo_history[0][h_off] = s0;
        self.echo_history[1][h_off] = s1;

        let mut input = [0i16; 2];
        for ch in 0..2 {
            let mut sum = 0i32;
            for i in 0..8 {
                let h = self.echo_history[ch][(h_off + i + 1) & 7] as i32;
                sum += (h * (self.fir[i] as i32)) >> 6;
            }
            input[ch] = (clamp16(sum) as i16) & !1i16;
        }
        self.echo_input = input;

        // ---- salida final ----
        let mut out = [0i16; 2];
        for ch in 0..2 {
            let m = clamp16((main_sum[ch] * self.mvol[ch] as i32) >> 7);
            let e = clamp16((self.echo_input[ch] as i32 * self.evol[ch] as i32) >> 7);
            out[ch] = clamp16(m + e) as i16;
            if self.mute {
                out[ch] = 0;
            }
        }

        // realimentación y escritura del eco: salida de las voces con EON + eco realimentado
        let mut eout = [0i16; 2];
        for ch in 0..2 {
            let fb = (((self.echo_input[ch] as i32 * self.efb as i32) >> 7) as i16) as i32;
            eout[ch] = (clamp16(echo_sum[ch] + fb) as i16) & !1i16;
        }
        if !self.echo_readonly {
            write16(ram, addr, eout[0] as u16);
            write16(ram, addr.wrapping_add(2), eout[1] as u16);
        }

        self.echo_page = self.echo_page_reg;
        if self.echo_offset == 0 {
            self.echo_length = (self.echo_delay as u16) << 11;
        }
        self.echo_offset = self.echo_offset.wrapping_add(4);
        if self.echo_offset >= self.echo_length {
            self.echo_offset = 0;
        }

        // ---- relojes de fin de muestra ----
        self.clock_sample = !self.clock_sample;
        if self.clock_sample {
            for v in self.voices.iter_mut() {
                v.keyon_latch = v.keylatch;
                v.keylatch = false;
                v.keyoff_latch = v.keyoff;
            }
        }

        self.counter = if self.counter == 0 { COUNTER_PERIOD } else { self.counter - 1 };

        if self.counter_poll(self.noise_freq as u32) {
            let feedback = ((self.noise_lfsr << 13) ^ (self.noise_lfsr << 14)) as u16;
            self.noise_lfsr = ((feedback & 0x4000) | (self.noise_lfsr >> 1)) & 0x7FFF;
        }

        (out[0], out[1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prepara una muestra BRR de un solo bloque en bucle (tono constante) y activa la voz 0.
    fn dsp_sonando() -> (Dsp, Vec<u8>) {
        let mut ram = vec![0u8; 0x10000];
        let mut dsp = Dsp::new();
        dsp.write(0x6C, 0x00); // FLG: sin reset, sin silencio, eco activo
        dsp.write(0x5D, 0x02); // DIR = $0200
        dsp.write(0x0C, 0x7F); // MVOLL
        dsp.write(0x1C, 0x7F); // MVOLR
        // directorio: voz 0 -> inicio $0400, bucle $0400
        ram[0x200] = 0x00;
        ram[0x201] = 0x04;
        ram[0x202] = 0x00;
        ram[0x203] = 0x04;
        // bloque BRR en $0400: cabecera range=8, filter=0, loop+end = 3
        ram[0x400] = (8 << 4) | 3;
        for b in &mut ram[0x401..0x409] {
            *b = 0x77; // nibble +7 todo el bloque
        }
        dsp.write(0x00, 0x7F); // V0VOLL
        dsp.write(0x01, 0x7F); // V0VOLR
        dsp.write(0x02, 0x00); // pitch = $1000 (1.0x)
        dsp.write(0x03, 0x10);
        dsp.write(0x04, 0x00); // SRCN 0
        dsp.write(0x05, 0xFF); // ADSR1: modo ADSR, ataque rápido
        dsp.write(0x06, 0xE0); // ADSR2: sustain máximo
        dsp.write(0x4C, 0x01); // KON voz 0
        (dsp, ram)
    }

    #[test]
    fn voz_brr_produce_audio() {
        let (mut dsp, mut ram) = dsp_sonando();
        let mut max = 0i16;
        let mut nonzero = 0;
        for _ in 0..8000 {
            let (l, r) = dsp.sample(&mut ram);
            assert_eq!(l, r);
            if l != 0 {
                nonzero += 1;
            }
            max = max.max(l.abs());
        }
        assert!(max > 1000, "debe sonar fuerte, máx={max}");
        assert!(nonzero > 4000, "debe sonar de forma sostenida, muestras={nonzero}");
    }

    #[test]
    fn eco_retarda_y_repite_la_senal() {
        let (mut dsp, mut ram) = dsp_sonando();
        ram[0x400] = (8 << 4) | 1; // bloque único con fin (sin bucle): la voz dura pocas muestras
        dsp.write(0x6D, 0x03); // ESA = $0300
        dsp.write(0x7D, 0x01); // EDL = 1 -> 512 muestras de retardo
        dsp.write(0x2C, 0x7F); // EVOLL
        dsp.write(0x3C, 0x7F); // EVOLR
        dsp.write(0x4D, 0x01); // EON: voz 0 al eco
        for n in 0..7u8 {
            dsp.write(0x0F + n * 0x10, 0); // FIR0..FIR6 = 0
        }
        dsp.write(0x7F, 0x40); // FIR7 = 1.0
        dsp.write(0x0D, 0x40); // EFB = 0.5
        let mut direct = 0i32;
        let mut tail = 0i32;
        let mut buffer_used = false;
        for i in 0..4000 {
            let (l, _) = dsp.sample(&mut ram);
            if i < 100 {
                direct = direct.max(l.abs() as i32);
            }
            if (500..1500).contains(&i) {
                tail = tail.max(l.abs() as i32);
            }
            if ram[0x300..0xB00].iter().any(|&b| b != 0) {
                buffer_used = true;
            }
        }
        assert!(direct > 500, "la voz directa debe sonar (máx={direct})");
        assert!(tail > 100, "el eco debe oírse tras la voz (máx={tail})");
        assert!(buffer_used, "el búfer de eco en RAM debe recibir datos");
    }

    #[test]
    fn silencio_con_flg_mute_o_reset() {
        let (mut dsp, mut ram) = dsp_sonando();
        dsp.write(0x6C, 0x40); // mute
        for _ in 0..2000 {
            assert_eq!(dsp.sample(&mut ram), (0, 0));
        }
        // reset: además apaga las voces
        dsp.write(0x6C, 0x80);
        for _ in 0..500 {
            dsp.sample(&mut ram);
        }
        dsp.write(0x6C, 0x00);
        let mut max = 0i16;
        for _ in 0..2000 {
            max = max.max(dsp.sample(&mut ram).0.abs());
        }
        assert_eq!(max, 0, "tras reset las voces quedan en Release");
    }

    #[test]
    fn keyon_enciende_endx_al_terminar_sin_bucle() {
        let (mut dsp, mut ram) = dsp_sonando();
        // fin sin bucle: cabecera con END=1 y LOOP=0 (bit 0)
        ram[0x400] = (8 << 4) | 1;
        let mut end = false;
        for _ in 0..8000 {
            dsp.sample(&mut ram);
            if dsp.read(0x7C) & 1 != 0 {
                end = true;
                break;
            }
        }
        assert!(end, "ENDX debe marcar el fin de la muestra");
        assert_eq!(dsp.read(0x7C) & 1, 1);
    }

    #[test]
    fn registros_de_voz_se_leen_y_escriben() {
        let mut dsp = Dsp::new();
        dsp.write(0x12, 0x34);
        dsp.write(0x13, 0x12);
        assert_eq!(dsp.read(0x12), 0x34);
        dsp.write(0x10, 0xF0);
        assert_eq!(dsp.read(0x10), 0xF0);
        // PITCH de la voz 1 = $1234
        dsp.write(0x12, 0x34);
        dsp.write(0x13, 0x12);
        // ENDX se limpia al escribir
        dsp.write(0x7C, 0xFF);
        assert_eq!(dsp.read(0x7C), 0);
    }
}
