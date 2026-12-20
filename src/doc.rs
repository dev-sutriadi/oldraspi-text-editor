//! Dokumen: buffer, kursor, seleksi, undo/redo, cari/ganti, simpan/buka.
use crate::buffer::Gap;
use crate::syntax::{self, Lang};
use std::path::{Path, PathBuf};

struct Op {
    pos: usize,
    del: Vec<u8>,
    ins: Vec<u8>,
}

#[derive(PartialEq, Clone, Copy)]
pub enum Kind {
    Other,
    Type,
    Erase,
}

struct Edit {
    id: u64,
    ops: Vec<Op>,
    before: (usize, Option<usize>),
    after: usize,
    kind: Kind,
}

pub struct Doc {
    pub buf: Gap,
    pub path: Option<PathBuf>,
    pub cur: usize,
    pub anchor: Option<usize>,
    pub want_col: Option<usize>,
    pub top: usize,
    pub left: usize,
    pub crlf: bool,
    pub lossy: bool,
    pub lang: &'static Lang,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    group: Option<Edit>,
    saved_id: u64,
    next_id: u64,
    hl: Vec<u8>,
    pub tabw: usize,
}

fn prev_boundary(g: &Gap, mut p: usize) -> usize {
    if p == 0 {
        return 0;
    }
    p -= 1;
    while p > 0 && g.byte(p) & 0xc0 == 0x80 {
        p -= 1;
    }
    p
}
fn next_boundary(g: &Gap, mut p: usize) -> usize {
    let n = g.len();
    if p >= n {
        return n;
    }
    p += 1;
    while p < n && g.byte(p) & 0xc0 == 0x80 {
        p += 1;
    }
    p
}
fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

impl Doc {
    pub fn new(tabw: usize) -> Doc {
        Doc {
            buf: Gap::new(Vec::new()), path: None, cur: 0, anchor: None, want_col: None, top: 0, left: 0,
            crlf: false, lossy: false, lang: &syntax::PLAIN, undo: vec![], redo: vec![], group: None,
            saved_id: 0, next_id: 1, hl: vec![0], tabw,
        }
    }
    pub fn open(path: &Path, tabw: usize) -> std::io::Result<Doc> {
        let mut d = Doc::new(tabw);
        match std::fs::read(path) {
            Ok(mut data) => {
                if std::str::from_utf8(&data).is_err() {
                    data = String::from_utf8_lossy(&data).into_owned().into_bytes();
                    d.lossy = true;
                }
                if data.windows(2).any(|w| w == b"\r\n") {
                    d.crlf = true;
                    let mut o = Vec::with_capacity(data.len());
                    let mut i = 0;
                    while i < data.len() {
                        if !(data[i] == b'\r' && data.get(i + 1) == Some(&b'\n')) {
                            o.push(data[i]);
                        }
                        i += 1;
                    }
                    data = o;
                }
                d.buf = Gap::new(data);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        d.set_path(path.to_path_buf());
        Ok(d)
    }
    pub fn set_path(&mut self, p: PathBuf) {
        let name = p.to_string_lossy().into_owned();
        self.lang = syntax::detect(&name);
        if self.lang.plain() {
            let first = self.buf.slice(0, self.buf.line_end(0).min(200));
            if let Some(l) = syntax::detect_shebang(&first) {
                self.lang = l;
            }
        }
        self.path = Some(p);
        self.hl.truncate(1);
    }
    pub fn set_lang(&mut self, l: &'static Lang) {
        self.lang = l;
        self.hl.truncate(1);
    }
    /// Dokumen dari teks, tanpa riwayat (tidak dianggap berubah).
    pub fn from_text(t: &str, tabw: usize) -> Doc {
        let mut d = Doc::new(tabw);
        d.buf = Gap::new(t.as_bytes().to_vec());
        d
    }
    pub fn name(&self) -> String {
        match &self.path {
            Some(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned()),
            None => "Tanpa judul".into(),
        }
    }
    pub fn modified(&self) -> bool {
        self.undo.last().map(|e| e.id).unwrap_or(0) != self.saved_id || self.group.is_some()
    }
    pub fn save(&mut self) -> std::io::Result<()> {
        let path = self.path.clone().ok_or_else(|| std::io::Error::other("belum ada nama berkas"))?;
        let real = std::fs::canonicalize(&path).unwrap_or(path.clone());
        let crlf = self.crlf;
        let data = self.buf.contiguous();
        let tmp = {
            let mut t = real.clone().into_os_string();
            t.push(".rpad~");
            PathBuf::from(t)
        };
        let write = |p: &Path| -> std::io::Result<()> {
            use std::io::Write;
            let mut f = std::io::BufWriter::new(std::fs::File::create(p)?);
            if crlf {
                for (i, line) in data.split(|&b| b == b'\n').enumerate() {
                    if i > 0 {
                        f.write_all(b"\r\n")?;
                    }
                    f.write_all(line)?;
                }
            } else {
                f.write_all(data)?;
            }
            f.into_inner().map_err(|e| e.into_error())?.sync_all()
        };
        let perms = std::fs::metadata(&real).ok().map(|m| m.permissions());
        match write(&tmp) {
            Ok(()) => {
                if let Some(p) = perms {
                    let _ = std::fs::set_permissions(&tmp, p);
                }
                std::fs::rename(&tmp, &real)?;
            }
            Err(_) => {
                let _ = std::fs::remove_file(&tmp);
                write(&real)?;
            }
        }
        self.close_group();
        self.saved_id = self.undo.last().map(|e| e.id).unwrap_or(0);
        self.lossy = false;
        self.buf.shrink();
        Ok(())
    }

    // ---------- seleksi ----------
    pub fn sel(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        if a == self.cur { None } else { Some((a.min(self.cur), a.max(self.cur))) }
    }
    pub fn sel_text(&self) -> Option<Vec<u8>> {
        self.sel().map(|(a, b)| self.buf.slice(a, b))
    }
    /// Pindah kursor; `extend` memperluas seleksi.
    pub fn goto(&mut self, p: usize, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cur);
            }
        } else {
            self.anchor = None;
        }
        self.cur = p.min(self.buf.len());
        self.close_typing();
    }

    // ---------- kolom visual ----------
    pub fn col_of(&self, p: usize) -> usize {
        let l = self.buf.line_of(p);
        let mut col = 0;
        let mut i = self.buf.line_start(l);
        while i < p {
            let b = self.buf.byte(i);
            if b == b'\t' {
                col = (col / self.tabw + 1) * self.tabw;
            } else if b & 0xc0 != 0x80 {
                col += 1;
            }
            i += 1;
        }
        col
    }
    pub fn pos_at(&self, line: usize, col: usize) -> usize {
        let line = line.min(self.buf.line_count() - 1);
        let (mut i, end) = (self.buf.line_start(line), self.buf.line_end(line));
        let mut c = 0;
        while i < end {
            let b = self.buf.byte(i);
            let w = if b == b'\t' { (c / self.tabw + 1) * self.tabw - c } else { 1 };
            if c + w > col {
                // Klik di separuh kanan tab tetap sebelum tab: cukup sederhana.
                break;
            }
            c += w;
            i = next_boundary(&self.buf, i);
        }
        i
    }

    // ---------- gerakan ----------
    pub fn left(&mut self, ext: bool, word: bool) {
        if !ext && !word {
            if let Some((a, _)) = self.sel() {
                return self.goto(a, false);
            }
        }
        let p = if word { self.word_left(self.cur) } else { prev_boundary(&self.buf, self.cur) };
        self.goto(p, ext);
        self.want_col = None;
    }
    pub fn right(&mut self, ext: bool, word: bool) {
        if !ext && !word {
            if let Some((_, b)) = self.sel() {
                return self.goto(b, false);
            }
        }
        let p = if word { self.word_right(self.cur) } else { next_boundary(&self.buf, self.cur) };
        self.goto(p, ext);
        self.want_col = None;
    }
    fn word_left(&self, mut p: usize) -> usize {
        while p > 0 && !is_word(self.buf.byte(p - 1)) {
            p -= 1;
        }
        while p > 0 && is_word(self.buf.byte(p - 1)) {
            p -= 1;
        }
        p
    }
    fn word_right(&self, mut p: usize) -> usize {
        let n = self.buf.len();
        while p < n && !is_word(self.buf.byte(p)) {
            p += 1;
        }
        while p < n && is_word(self.buf.byte(p)) {
            p += 1;
        }
        p
    }
    pub fn vert(&mut self, d: isize, ext: bool) {
        let col = self.want_col.unwrap_or_else(|| self.col_of(self.cur));
        let l = self.buf.line_of(self.cur) as isize + d;
        let p = if l < 0 { 0 } else if l as usize >= self.buf.line_count() { self.buf.len() } else { self.pos_at(l as usize, col) };
        self.goto(p, ext);
        self.want_col = Some(col);
    }
    pub fn home(&mut self, ext: bool) {
        let l = self.buf.line_of(self.cur);
        let s = self.buf.line_start(l);
        let mut f = s;
        while f < self.buf.line_end(l) && matches!(self.buf.byte(f), b' ' | b'\t') {
            f += 1;
        }
        self.goto(if self.cur == f { s } else { f }, ext);
        self.want_col = None;
    }
    pub fn end(&mut self, ext: bool) {
        let e = self.buf.line_end(self.buf.line_of(self.cur));
        self.goto(e, ext);
        self.want_col = None;
    }
    pub fn word_at(&self, p: usize) -> (usize, usize) {
        let (mut a, mut b) = (p, p);
        while a > 0 && is_word(self.buf.byte(a - 1)) {
            a -= 1;
        }
        while b < self.buf.len() && is_word(self.buf.byte(b)) {
            b += 1;
        }
        if a == b {
            b = next_boundary(&self.buf, p);
        }
        (a, b)
    }

    // ---------- penyuntingan dan undo ----------
    fn raw(&mut self, pos: usize, n: usize, ins: &[u8]) -> Vec<u8> {
        let l = self.buf.line_of(pos);
        self.hl.truncate(l + 1);
        let del = self.buf.delete(pos, n);
        self.buf.insert(pos, ins);
        del
    }
    fn close_typing(&mut self) {
        if let Some(g) = &self.group {
            if g.kind != Kind::Other {
                self.close_group();
            }
        }
    }
    pub fn close_group(&mut self) {
        if let Some(g) = self.group.take() {
            if !g.ops.is_empty() {
                self.undo.push(g);
                if self.undo.len() > 2000 {
                    self.undo.remove(0);
                }
            }
        }
    }
    pub fn begin(&mut self) {
        self.close_group();
        self.group = Some(self.mk_group(Kind::Other));
    }
    fn mk_group(&mut self, kind: Kind) -> Edit {
        self.next_id += 1;
        Edit { id: self.next_id, ops: vec![], before: (self.cur, self.anchor), after: self.cur, kind }
    }
    /// Ganti rentang [a,b) dengan `ins`, kursor ke akhir sisipan.
    pub fn replace(&mut self, a: usize, b: usize, ins: &[u8], kind: Kind) {
        let open_other = matches!(&self.group, Some(g) if g.kind == Kind::Other && kind == Kind::Other);
        if !open_other {
            let can_merge = match (&self.group, self.redo.is_empty()) {
                (Some(g), _) if g.kind == kind && kind != Kind::Other => {
                    let last = g.ops.last().unwrap();
                    match kind {
                        Kind::Type => last.pos + last.ins.len() == a && a == b && ins != b"\n" && !(ins == b" " && last.ins.last() != Some(&b' ')),
                        Kind::Erase => ins.is_empty() && (b == last.pos || a == last.pos),
                        _ => false,
                    }
                }
                _ => false,
            };
            if !can_merge {
                self.close_group();
                let g = self.mk_group(kind);
                self.group = Some(g);
            }
        }
        self.redo.clear();
        let del = self.raw(a, b - a, ins);
        let g = self.group.as_mut().unwrap();
        // Gabungkan op berurutan agar undo hemat memori.
        let merged = match g.ops.last_mut() {
            Some(last) if kind == Kind::Type && del.is_empty() && last.del.is_empty() && last.pos + last.ins.len() == a => {
                last.ins.extend_from_slice(ins);
                true
            }
            Some(last) if kind == Kind::Erase && ins.is_empty() && last.ins.is_empty() && b == last.pos => {
                let mut d = del.clone();
                d.extend_from_slice(&last.del);
                last.del = d;
                last.pos = a;
                true
            }
            Some(last) if kind == Kind::Erase && ins.is_empty() && last.ins.is_empty() && a == last.pos => {
                last.del.extend_from_slice(&del);
                true
            }
            _ => false,
        };
        if !merged {
            g.ops.push(Op { pos: a, del, ins: ins.to_vec() });
        }
        self.cur = a + ins.len();
        self.anchor = None;
        g.after = self.cur;
        if kind == Kind::Other && !open_other {
            self.close_group();
        }
    }
    pub fn end_group(&mut self) {
        self.close_group();
    }
    pub fn undo(&mut self) -> bool {
        self.close_group();
        let Some(e) = self.undo.pop() else { return false };
        for op in e.ops.iter().rev() {
            self.raw(op.pos, op.ins.len(), &op.del);
        }
        self.cur = e.before.0.min(self.buf.len());
        self.anchor = e.before.1.map(|a| a.min(self.buf.len()));
        self.redo.push(e);
        true
    }
    pub fn redo(&mut self) -> bool {
        self.close_group();
        let Some(e) = self.redo.pop() else { return false };
        for op in &e.ops {
            self.raw(op.pos, op.del.len(), &op.ins);
        }
        self.cur = e.after.min(self.buf.len());
        self.anchor = None;
        self.undo.push(e);
        true
    }
    pub fn insert_text(&mut self, s: &[u8], kind: Kind) {
        let (a, b) = self.sel().unwrap_or((self.cur, self.cur));
        let k = if a != b { Kind::Other } else { kind };
        self.replace(a, b, s, k);
        self.want_col = None;
    }
    pub fn newline(&mut self) {
        let l = self.buf.line_of(self.cur);
        let mut s = vec![b'\n'];
        let mut i = self.buf.line_start(l);
        while i < self.cur && matches!(self.buf.byte(i), b' ' | b'\t') {
            s.push(self.buf.byte(i));
            i += 1;
        }
        self.insert_text(&s, Kind::Other);
    }
    pub fn backspace(&mut self, word: bool) {
        if let Some((a, b)) = self.sel() {
            return self.replace(a, b, b"", Kind::Other);
        }
        let a = if word { self.word_left(self.cur) } else { prev_boundary(&self.buf, self.cur) };
        if a < self.cur {
            self.replace(a, self.cur, b"", Kind::Erase);
        }
        self.want_col = None;
    }
    pub fn delete(&mut self, word: bool) {
        if let Some((a, b)) = self.sel() {
            return self.replace(a, b, b"", Kind::Other);
        }
        let b = if word { self.word_right(self.cur) } else { next_boundary(&self.buf, self.cur) };
        if b > self.cur {
            let c = self.cur;
            self.replace(c, b, b"", Kind::Erase);
        }
        self.want_col = None;
    }
    /// Indentasi (atau buang indentasi) baris-baris yang terseleksi.
    pub fn indent(&mut self, out: bool, unit: &[u8]) {
        let (a, b) = self.sel().unwrap_or((self.cur, self.cur));
        let (l0, mut l1) = (self.buf.line_of(a), self.buf.line_of(b));
        if l1 > l0 && self.buf.line_start(l1) == b {
            l1 -= 1;
        }
        let keep_anchor = self.anchor.is_some();
        self.begin();
        for l in l0..=l1 {
            let s = self.buf.line_start(l);
            if out {
                let mut n = 0;
                while n < self.tabw && s + n < self.buf.line_end(l) {
                    match self.buf.byte(s + n) {
                        b'\t' => {
                            n += 1;
                            break;
                        }
                        b' ' => n += 1,
                        _ => break,
                    }
                }
                if n > 0 {
                    self.replace(s, s + n, b"", Kind::Other);
                }
            } else if s < self.buf.line_end(l) {
                self.replace(s, s, unit, Kind::Other);
            }
        }
        self.end_group();
        if keep_anchor || l1 > l0 {
            self.anchor = Some(self.buf.line_start(l0));
            self.cur = self.buf.line_end(l1);
        }
    }

    /// Pasangan kurung di kursor (atau tepat sebelum kursor): (posisi kurung, posisi pasangannya).
    pub fn brace_match(&self) -> Option<(usize, usize)> {
        let n = self.buf.len();
        let cand = [Some(self.cur).filter(|&p| p < n), self.cur.checked_sub(1)];
        for p in cand.into_iter().flatten() {
            let b = self.buf.byte(p);
            let (open, close, fwd) = match b {
                b'(' => (b'(', b')', true),
                b'[' => (b'[', b']', true),
                b'{' => (b'{', b'}', true),
                b')' => (b'(', b')', false),
                b']' => (b'[', b']', false),
                b'}' => (b'{', b'}', false),
                _ => continue,
            };
            let mut depth = 0i32;
            let mut i = p;
            let mut steps = 0;
            loop {
                let c = self.buf.byte(i);
                if c == open {
                    depth += if fwd { 1 } else { -1 };
                } else if c == close {
                    depth += if fwd { -1 } else { 1 };
                }
                if depth == 0 {
                    return Some((p, i));
                }
                steps += 1;
                if steps > 200_000 {
                    break;
                }
                if fwd {
                    i += 1;
                    if i >= n {
                        break;
                    }
                } else {
                    if i == 0 {
                        break;
                    }
                    i -= 1;
                }
            }
            return Some((p, usize::MAX));
        }
        None
    }
    fn sel_lines(&self) -> (usize, usize) {
        let (a, b) = self.sel().unwrap_or((self.cur, self.cur));
        let (l0, mut l1) = (self.buf.line_of(a), self.buf.line_of(b));
        if l1 > l0 && self.buf.line_start(l1) == b {
            l1 -= 1;
        }
        (l0, l1)
    }
    /// Komentari / buka komentar baris-baris terpilih (seperti Ctrl+Q di SciTE).
    pub fn toggle_comment(&mut self, tok: &str) {
        let tok = tok.as_bytes();
        let (l0, l1) = self.sel_lines();
        let indent_end = |d: &Doc, l: usize| {
            let mut i = d.buf.line_start(l);
            while i < d.buf.line_end(l) && matches!(d.buf.byte(i), b' ' | b'\t') {
                i += 1;
            }
            i
        };
        let all = (l0..=l1).all(|l| {
            let i = indent_end(self, l);
            i == self.buf.line_end(l) || self.buf.slice(i, (i + tok.len()).min(self.buf.line_end(l))) == tok
        });
        let had_sel = self.anchor.is_some();
        self.begin();
        for l in l0..=l1 {
            let i = indent_end(self, l);
            let e = self.buf.line_end(l);
            if i == e {
                continue;
            }
            if all {
                let mut n = tok.len();
                if i + n < e && self.buf.byte(i + n) == b' ' {
                    n += 1;
                }
                self.replace(i, i + n, b"", Kind::Other);
            } else {
                let mut t = tok.to_vec();
                t.push(b' ');
                self.replace(i, i, &t, Kind::Other);
            }
        }
        self.end_group();
        if had_sel || l1 > l0 {
            self.anchor = Some(self.buf.line_start(l0));
            self.cur = self.buf.line_end(l1);
        }
    }
    /// Ubah huruf seleksi (atau kata di kursor) menjadi besar/kecil.
    pub fn change_case(&mut self, up: bool) {
        let (a, b) = self.sel().unwrap_or_else(|| self.word_at(self.cur));
        let t = String::from_utf8_lossy(&self.buf.slice(a, b)).into_owned();
        let n = if up { t.to_uppercase() } else { t.to_lowercase() };
        if n != t {
            self.replace(a, b, n.as_bytes(), Kind::Other);
        }
        self.anchor = Some(a);
        self.cur = a + n.len();
    }

    // ---------- cari ----------
    fn matcher(q: &[u8]) -> (Vec<u8>, bool) {
        // "Smart case": huruf kecil semua = tidak peka huruf besar.
        let ci = !q.iter().any(|b| b.is_ascii_uppercase());
        (if ci { q.to_ascii_lowercase() } else { q.to_vec() }, ci)
    }
    pub fn find(&mut self, q: &[u8], from: usize, back: bool) -> Option<usize> {
        if q.is_empty() {
            return None;
        }
        let (q, ci) = Self::matcher(q);
        let hay = self.buf.contiguous();
        let eq = |i: usize| -> bool {
            if ci { hay[i..i + q.len()].iter().zip(&q).all(|(a, b)| a.to_ascii_lowercase() == *b) } else { &hay[i..i + q.len()] == q.as_slice() }
        };
        if hay.len() < q.len() {
            return None;
        }
        let last = hay.len() - q.len();
        let first = q[0];
        let hit = |b: u8| if ci { b.to_ascii_lowercase() == first } else { b == first };
        if !back {
            let scan = |lo: usize, hi: usize| (lo..=hi).find(|&i| hit(hay[i]) && eq(i));
            let from = from.min(last + 1);
            if from <= last {
                if let Some(i) = scan(from, last) {
                    return Some(i);
                }
            }
            if from > 0 { scan(0, (from - 1).min(last)) } else { None }
        } else {
            let scan = |lo: usize, hi: usize| (lo..=hi).rev().find(|&i| hit(hay[i]) && eq(i));
            if from > 0 {
                if let Some(i) = scan(0, (from - 1).min(last)) {
                    return Some(i);
                }
            }
            scan(from.min(last), last)
        }
    }
    pub fn replace_all(&mut self, q: &[u8], with: &[u8]) -> usize {
        if q.is_empty() {
            return 0;
        }
        let (ql, ci) = Self::matcher(q);
        let mut hits = vec![];
        {
            let hay = self.buf.contiguous();
            let mut i = 0;
            while i + ql.len() <= hay.len() {
                let m = if ci { hay[i..i + ql.len()].iter().zip(&ql).all(|(a, b)| a.to_ascii_lowercase() == *b) } else { hay[i..i + ql.len()] == ql[..] };
                if m {
                    hits.push(i);
                    i += ql.len();
                } else {
                    i += 1;
                }
            }
        }
        if hits.is_empty() {
            return 0;
        }
        let keep = self.cur;
        self.begin();
        for &h in hits.iter().rev() {
            self.replace(h, h + ql.len(), with, Kind::Other);
        }
        self.end_group();
        self.cur = keep.min(self.buf.len());
        hits.len()
    }

    // ---------- sorotan ----------
    /// Status komentar blok di awal baris `l` (dihitung malas, disimpan 1 byte/baris).
    pub fn hl_state(&mut self, l: usize) -> u8 {
        if !self.lang.has_block() {
            return 0;
        }
        let mut tmp = Vec::new();
        let mut line = Vec::new();
        while self.hl.len() <= l {
            let k = self.hl.len() - 1;
            self.buf.slice_into(self.buf.line_start(k), self.buf.line_end(k), &mut line);
            let st = self.lang.line(&line, self.hl[k], &mut tmp);
            self.hl.push(st);
        }
        self.hl[l]
    }

    pub fn ensure_visible(&mut self, rows: usize, cols: usize) {
        let l = self.buf.line_of(self.cur);
        if l < self.top {
            self.top = l;
        } else if l >= self.top + rows {
            self.top = l + 1 - rows;
        }
        let c = self.col_of(self.cur);
        if c < self.left {
            self.left = c.saturating_sub(cols / 4);
        } else if c >= self.left + cols {
            self.left = c + 1 - cols + cols / 4;
        }
    }
    pub fn clamp_top(&mut self, rows: usize) {
        self.top = self.top.min(self.buf.line_count().saturating_sub(rows.max(1)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn text(d: &Doc) -> String {
        String::from_utf8(d.buf.slice(0, d.buf.len())).unwrap()
    }
    #[test]
    fn typing_undo() {
        let mut d = Doc::new(4);
        for c in "halo dunia".bytes() {
            d.insert_text(&[c], Kind::Type);
        }
        d.newline();
        d.insert_text("é".as_bytes(), Kind::Type);
        assert_eq!(text(&d), "halo dunia\né");
        d.backspace(false);
        assert_eq!(text(&d), "halo dunia\n");
        assert!(d.undo());
        assert_eq!(text(&d), "halo dunia\né");
        d.undo();
        d.undo();
        assert_eq!(text(&d), "halo dunia");
        d.undo();
        assert_eq!(text(&d), "halo");
        d.undo();
        assert_eq!(text(&d), "");
        assert!(!d.modified());
        d.redo();
        d.redo();
        assert_eq!(text(&d), "halo dunia");
        assert!(d.modified());
    }
    #[test]
    fn find_replace() {
        let mut d = Doc::new(4);
        d.insert_text(b"Foo foo FOO bar", Kind::Other);
        assert_eq!(d.find(b"foo", 1, false), Some(4));
        assert_eq!(d.find(b"FOO", 0, false), Some(8));
        assert_eq!(d.find(b"foo", 0, true), Some(8));
        assert_eq!(d.replace_all(b"foo", b"x"), 3);
        assert_eq!(text(&d), "x x x bar");
        d.undo();
        assert_eq!(text(&d), "Foo foo FOO bar");
    }
    #[test]
    fn cols_and_indent() {
        let mut d = Doc::new(4);
        d.insert_text(b"\tab\nxy", Kind::Other);
        assert_eq!(d.col_of(2), 5);
        assert_eq!(d.pos_at(0, 5), 2);
        d.anchor = Some(0);
        d.cur = d.buf.len();
        d.indent(false, b"  ");
        assert_eq!(text(&d), "  \tab\n  xy");
        d.indent(true, b"  ");
        d.indent(true, b"  ");
        assert_eq!(text(&d), "ab\nxy");
    }
}
