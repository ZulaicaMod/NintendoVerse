//! Escritor y lector binario simple para estados guardados.
//! El lector no falla a mitad: si falta data devuelve 0 y marca error (`finish`).

#[derive(Default)]
pub struct StateWriter {
    buf: Vec<u8>,
}

impl StateWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }
    pub fn into_inner(self) -> Vec<u8> {
        self.buf
    }
    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    pub fn bool(&mut self, v: bool) {
        self.buf.push(v as u8);
    }
    pub fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn i16(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub fn f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    /// Bytes con largo delante.
    pub fn bytes(&mut self, v: &[u8]) {
        self.u32(v.len() as u32);
        self.buf.extend_from_slice(v);
    }
    pub fn u16s(&mut self, v: &[u16]) {
        self.u32(v.len() as u32);
        for &x in v {
            self.u16(x);
        }
    }
    pub fn u32s(&mut self, v: &[u32]) {
        self.u32(v.len() as u32);
        for &x in v {
            self.u32(x);
        }
    }
}

pub struct StateReader<'a> {
    data: &'a [u8],
    pos: usize,
    bad: bool,
}

impl<'a> StateReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, bad: false }
    }

    fn take(&mut self, n: usize) -> &'a [u8] {
        if self.bad || self.pos + n > self.data.len() {
            self.bad = true;
            return &[];
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        s
    }

    pub fn u8(&mut self) -> u8 {
        self.take(1).first().copied().unwrap_or(0)
    }
    pub fn bool(&mut self) -> bool {
        self.u8() != 0
    }
    pub fn u16(&mut self) -> u16 {
        self.take(2).try_into().map(u16::from_le_bytes).unwrap_or(0)
    }
    pub fn i16(&mut self) -> i16 {
        self.u16() as i16
    }
    pub fn u32(&mut self) -> u32 {
        self.take(4).try_into().map(u32::from_le_bytes).unwrap_or(0)
    }
    pub fn i32(&mut self) -> i32 {
        self.u32() as i32
    }
    pub fn u64(&mut self) -> u64 {
        self.take(8).try_into().map(u64::from_le_bytes).unwrap_or(0)
    }
    pub fn f32(&mut self) -> f32 {
        f32::from_bits(self.u32())
    }
    pub fn f64(&mut self) -> f64 {
        f64::from_bits(self.u64())
    }

    /// Lee bytes con largo y los copia en `out`. El largo debe coincidir.
    pub fn bytes_into(&mut self, out: &mut [u8]) {
        let n = self.u32() as usize;
        if n != out.len() {
            self.bad = true;
            return;
        }
        let s = self.take(n);
        if s.len() == n {
            out.copy_from_slice(s);
        }
    }

    /// Lee bytes con largo y los devuelve como Vec (máx `limit`).
    pub fn bytes_vec(&mut self, limit: usize) -> Vec<u8> {
        let n = self.u32() as usize;
        if n > limit {
            self.bad = true;
            return Vec::new();
        }
        self.take(n).to_vec()
    }

    pub fn u16s_into(&mut self, out: &mut [u16]) {
        let n = self.u32() as usize;
        if n != out.len() {
            self.bad = true;
            return;
        }
        for x in out.iter_mut() {
            *x = self.u16();
        }
    }

    pub fn u32s_into(&mut self, out: &mut [u32]) {
        let n = self.u32() as usize;
        if n != out.len() {
            self.bad = true;
            return;
        }
        for x in out.iter_mut() {
            *x = self.u32();
        }
    }

    pub fn finish(&self) -> Result<(), String> {
        if self.bad {
            Err("El estado guardado está dañado o es de otra versión".into())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        let mut w = StateWriter::new();
        w.u8(7);
        w.u16(0xBEEF);
        w.u32(123456);
        w.u64(1 << 40);
        w.f32(1.5);
        w.bool(true);
        w.bytes(&[1, 2, 3]);
        w.u32s(&[9, 8]);
        let d = w.into_inner();
        let mut r = StateReader::new(&d);
        assert_eq!(r.u8(), 7);
        assert_eq!(r.u16(), 0xBEEF);
        assert_eq!(r.u32(), 123456);
        assert_eq!(r.u64(), 1 << 40);
        assert_eq!(r.f32(), 1.5);
        assert!(r.bool());
        let mut b = [0u8; 3];
        r.bytes_into(&mut b);
        assert_eq!(b, [1, 2, 3]);
        let mut u = [0u32; 2];
        r.u32s_into(&mut u);
        assert_eq!(u, [9, 8]);
        assert!(r.finish().is_ok());
    }

    #[test]
    fn datos_cortos_dan_error() {
        let mut r = StateReader::new(&[1, 2]);
        r.u32();
        assert!(r.finish().is_err());
    }
}
