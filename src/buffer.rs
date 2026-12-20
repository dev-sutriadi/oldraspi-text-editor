//! Gap buffer berbasis byte (UTF-8) dengan indeks awal baris.
//! Memori: ukuran berkas + celah kecil + 1 usize per baris.

pub struct Gap {
    buf: Vec<u8>,
    gs: usize,
    ge: usize,
    lines: Vec<usize>,
}

impl Gap {
    pub fn new(mut data: Vec<u8>) -> Self {
        let mut lines = vec![0];
        lines.extend(data.iter().enumerate().filter(|(_, &b)| b == b'\n').map(|(i, _)| i + 1));
        let gs = data.len();
        let extra = 1024;
        data.reserve_exact(extra);
        data.resize(gs + extra, 0);
        let ge = data.len();
        lines.shrink_to_fit();
        Gap { buf: data, gs, ge, lines }
    }
    pub fn len(&self) -> usize {
        self.buf.len() - (self.ge - self.gs)
    }
    pub fn byte(&self, i: usize) -> u8 {
        if i < self.gs { self.buf[i] } else { self.buf[i + self.ge - self.gs] }
    }
    fn move_gap(&mut self, pos: usize) {
        if pos < self.gs {
            let n = self.gs - pos;
            self.buf.copy_within(pos..self.gs, self.ge - n);
            self.gs = pos;
            self.ge -= n;
        } else if pos > self.gs {
            let n = pos - self.gs;
            self.buf.copy_within(self.ge..self.ge + n, self.gs);
            self.gs += n;
            self.ge += n;
        }
    }
    fn reserve(&mut self, n: usize) {
        if self.ge - self.gs >= n {
            return;
        }
        let len = self.len();
        let grow = n + (len / 16).clamp(4096, 1 << 20);
        let tail = self.buf.len() - self.ge;
        let old = self.buf.len();
        self.buf.reserve_exact(grow);
        self.buf.resize(old + grow, 0);
        self.buf.copy_within(self.ge..old, self.ge + grow);
        self.ge += grow;
        debug_assert_eq!(self.buf.len() - self.ge, tail);
    }
    pub fn insert(&mut self, pos: usize, s: &[u8]) {
        if s.is_empty() {
            return;
        }
        self.reserve(s.len());
        self.move_gap(pos);
        self.buf[self.gs..self.gs + s.len()].copy_from_slice(s);
        self.gs += s.len();
        let l = self.line_of(pos);
        for v in &mut self.lines[l + 1..] {
            *v += s.len();
        }
        let new: Vec<usize> = s.iter().enumerate().filter(|(_, &b)| b == b'\n').map(|(i, _)| pos + i + 1).collect();
        if !new.is_empty() {
            self.lines.splice(l + 1..l + 1, new);
        }
    }
    pub fn delete(&mut self, pos: usize, n: usize) -> Vec<u8> {
        let n = n.min(self.len() - pos);
        if n == 0 {
            return Vec::new();
        }
        self.move_gap(pos);
        let out = self.buf[self.ge..self.ge + n].to_vec();
        self.ge += n;
        let a = self.lines.partition_point(|&s| s <= pos);
        let b = self.lines.partition_point(|&s| s <= pos + n);
        self.lines.drain(a..b);
        for v in &mut self.lines[a..] {
            *v -= n;
        }
        out
    }
    pub fn slice_into(&self, a: usize, b: usize, out: &mut Vec<u8>) {
        out.clear();
        if a < self.gs {
            out.extend_from_slice(&self.buf[a..b.min(self.gs)]);
        }
        if b > self.gs {
            let off = self.ge - self.gs;
            out.extend_from_slice(&self.buf[a.max(self.gs) + off..b + off]);
        }
    }
    pub fn slice(&self, a: usize, b: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(b - a);
        self.slice_into(a, b, &mut v);
        v
    }
    /// Seluruh isi sebagai irisan kontigu (menggeser celah ke akhir).
    pub fn contiguous(&mut self) -> &[u8] {
        let l = self.len();
        self.move_gap(l);
        &self.buf[..l]
    }
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
    pub fn line_start(&self, l: usize) -> usize {
        self.lines[l]
    }
    /// Akhir baris, tanpa '\n'.
    pub fn line_end(&self, l: usize) -> usize {
        if l + 1 < self.lines.len() { self.lines[l + 1] - 1 } else { self.len() }
    }
    pub fn line_of(&self, pos: usize) -> usize {
        self.lines.partition_point(|&s| s <= pos) - 1
    }
    /// Lepas celah besar setelah penyimpanan/penyuntingan besar agar RAM kembali.
    pub fn shrink(&mut self) {
        if self.ge - self.gs > 64 * 1024 {
            let l = self.len();
            self.move_gap(l);
            self.buf.truncate(l + 4096);
            self.ge = self.buf.len();
            self.buf.shrink_to_fit();
            self.lines.shrink_to_fit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(g: &Gap, s: &str) {
        assert_eq!(g.slice(0, g.len()), s.as_bytes());
        let mut want = vec![0];
        want.extend(s.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
        assert_eq!(g.lines, want);
    }
    #[test]
    fn edits() {
        let mut g = Gap::new(b"ab\ncd".to_vec());
        check(&g, "ab\ncd");
        g.insert(1, b"X\nY");
        check(&g, "aX\nYb\ncd");
        let d = g.delete(2, 4);
        assert_eq!(d, b"\nYb\n");
        check(&g, "aXcd");
        g.insert(4, &vec![b'\n'; 10000]);
        check(&g, &format!("aXcd{}", "\n".repeat(10000)));
        g.delete(0, g.len());
        check(&g, "");
        g.insert(0, "é\nü".as_bytes());
        check(&g, "é\nü");
        assert_eq!(g.line_of(3), 1);
        assert_eq!(g.line_end(0), 2);
    }
}
