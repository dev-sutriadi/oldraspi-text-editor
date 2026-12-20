//! Dialog buka/simpan berkas di dalam jendela (tanpa GTK).
use crate::gfx::{Fb, Font};
use std::path::{Path, PathBuf};

const FG: u32 = 0x1e1e1e;
const DIM: u32 = 0x707070;
const BORDER: u32 = 0x9a9a9a;
const ACCENT: u32 = 0x3070c0;
const SEL: u32 = 0x3070c0;
const FIELD: u32 = 0xffffff;
const PANEL: u32 = 0xf0f0f0;

pub struct Entry {
    name: String,
    dir: bool,
    size: u64,
}

pub enum Res {
    None,
    Cancel,
    Accept(PathBuf),
}

type R = (i32, i32, i32, i32);
fn inside(r: R, x: i32, y: i32) -> bool {
    x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3
}

pub struct FileDlg {
    pub save: bool,
    pub close_after: bool,
    dir: PathBuf,
    entries: Vec<Entry>,
    cur: usize,
    scroll: usize,
    name: String,
    pub hidden: bool,
    nav: bool,
    msg: String,
    confirm: Option<PathBuf>,
    rows: usize,
    list: R,
    ok: R,
    cancel: R,
    up: R,
    last: (u32, usize),
}

fn human(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{:.1} KB", n as f64 / 1024.0),
        _ => format!("{:.1} MB", n as f64 / 1048576.0),
    }
}

impl FileDlg {
    pub fn new(save: bool, dir: PathBuf, name: String, hidden: bool) -> FileDlg {
        let mut d = FileDlg {
            save, close_after: false, dir, entries: vec![], cur: 0, scroll: 0, name, hidden, nav: false,
            msg: String::new(), confirm: None, rows: 10, list: (0, 0, 0, 0), ok: (0, 0, 0, 0), cancel: (0, 0, 0, 0),
            up: (0, 0, 0, 0), last: (0, usize::MAX),
        };
        d.load(None);
        d
    }
    fn load(&mut self, select: Option<&str>) {
        self.entries.clear();
        if self.dir.parent().is_some() {
            self.entries.push(Entry { name: "..".into(), dir: true, size: 0 });
        }
        match std::fs::read_dir(&self.dir) {
            Ok(rd) => {
                let mut v: Vec<Entry> = rd
                    .filter_map(|e| e.ok())
                    .filter_map(|e| {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if !self.hidden && name.starts_with('.') {
                            return None;
                        }
                        let md = std::fs::metadata(e.path()).ok();
                        let dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                        Some(Entry { name, dir, size: md.map(|m| m.len()).unwrap_or(0) })
                    })
                    .collect();
                v.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
                self.entries.extend(v);
                self.msg.clear();
            }
            Err(e) => self.msg = format!("Tidak bisa membaca folder: {e}"),
        }
        self.entries.shrink_to_fit();
        self.cur = select.and_then(|s| self.entries.iter().position(|e| e.name == s)).unwrap_or(0);
        if self.cur == 0 && self.entries.len() > 1 && self.entries[0].name == ".." && select.is_none() {
            self.cur = 1;
        }
        self.scroll = 0;
        self.ensure();
    }
    fn enter(&mut self, p: PathBuf) {
        let p = std::fs::canonicalize(&p).unwrap_or(p);
        if std::fs::read_dir(&p).is_err() {
            self.msg = "Folder tidak bisa dibuka".into();
            return;
        }
        let from = if p.parent() == Some(self.dir.as_path()) { None } else { self.dir.file_name().map(|n| n.to_string_lossy().into_owned()) };
        let back = self.dir.starts_with(&p);
        self.dir = p;
        self.confirm = None;
        self.load(if back { from.as_deref() } else { None });
        self.nav = true;
    }
    fn parent(&mut self) {
        if let Some(p) = self.dir.parent() {
            let p = p.to_path_buf();
            self.enter(p);
        }
    }
    fn ensure(&mut self) {
        let n = self.rows.max(1);
        if self.cur < self.scroll {
            self.scroll = self.cur;
        } else if self.cur >= self.scroll + n {
            self.scroll = self.cur + 1 - n;
        }
    }
    fn select(&mut self, i: usize) {
        if self.entries.is_empty() {
            return;
        }
        self.cur = i.min(self.entries.len() - 1);
        self.ensure();
        self.nav = true;
        self.confirm = None;
        let e = &self.entries[self.cur];
        if !e.dir {
            self.name = e.name.clone();
        } else if !self.save {
            self.name.clear();
        }
    }
    fn activate_selected(&mut self) -> Res {
        let Some(e) = self.entries.get(self.cur) else { return Res::None };
        if e.dir {
            let p = if e.name == ".." { self.dir.parent().map(Path::to_path_buf).unwrap_or_default() } else { self.dir.join(&e.name) };
            self.enter(p);
            Res::None
        } else {
            self.name = e.name.clone();
            self.accept()
        }
    }
    fn accept(&mut self) -> Res {
        let n = self.name.trim().to_string();
        if n.is_empty() || (self.nav && self.entries.get(self.cur).map(|e| e.dir).unwrap_or(false)) {
            if self.entries.get(self.cur).map(|e| e.dir).unwrap_or(false) {
                return self.activate_selected();
            }
            if n.is_empty() {
                self.msg = "Ketik nama berkas".into();
                return Res::None;
            }
        }
        let p = if let Some(r) = n.strip_prefix("~/") {
            std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(r)
        } else {
            self.dir.join(&n)
        };
        if p.is_dir() {
            self.name.clear();
            self.enter(p);
            return Res::None;
        }
        if !self.save && !p.exists() {
            // Ketik sebagian nama: pakai entri yang cocok di daftar.
            let low = n.to_lowercase();
            if let Some(e) = self.entries.get(self.cur).filter(|e| e.name != ".." && e.name.to_lowercase().starts_with(&low)) {
                if e.dir {
                    let q = self.dir.join(&e.name);
                    self.name.clear();
                    self.enter(q);
                    return Res::None;
                }
                return Res::Accept(self.dir.join(&e.name));
            }
            self.msg = "Berkas tidak ditemukan".into();
            return Res::None;
        }
        if self.save {
            if !p.parent().map(|q| q.is_dir()).unwrap_or(false) {
                self.msg = "Folder tujuan tidak ada".into();
                return Res::None;
            }
            if p.exists() && self.confirm.as_ref() != Some(&p) {
                self.msg = "Berkas sudah ada. Tekan Simpan/Enter sekali lagi untuk menimpa.".into();
                self.confirm = Some(p);
                return Res::None;
            }
        }
        Res::Accept(p)
    }

    pub fn key(&mut self, ks: u32, ch: Option<char>, ctrl: bool, alt: bool) -> Res {
        let page = self.rows.saturating_sub(1).max(1);
        match ks {
            0xff1b => return Res::Cancel,
            0xff0d | 0xff8d => return self.accept(),
            0xff52 if alt => self.parent(),
            0xff52 => self.select(self.cur.saturating_sub(1)),
            0xff54 => self.select(self.cur + 1),
            0xff55 => self.select(self.cur.saturating_sub(page)),
            0xff56 => self.select(self.cur + page),
            0xff50 if self.nav => self.select(0),
            0xff57 if self.nav => self.select(usize::MAX),
            0xff08 => {
                if self.name.is_empty() {
                    self.parent();
                } else if ctrl {
                    self.name.clear();
                } else {
                    self.name.pop();
                    self.nav = false;
                }
            }
            0xff09 => {
                // Lengkapi nama dengan entri terpilih.
                if let Some(e) = self.entries.get(self.cur) {
                    if e.dir && e.name != ".." {
                        let p = self.dir.join(&e.name);
                        self.name.clear();
                        self.enter(p);
                    } else if !e.dir {
                        self.name = e.name.clone();
                    }
                }
            }
            _ if ctrl && ch == Some('h') => {
                self.hidden = !self.hidden;
                let sel = self.entries.get(self.cur).map(|e| e.name.clone());
                self.load(sel.as_deref());
            }
            _ if ctrl && ch == Some('u') => self.name.clear(),
            _ => {
                if let (Some(c), false, false) = (ch, ctrl, alt) {
                    if self.confirm.is_some() {
                        self.confirm = None;
                        self.msg.clear();
                    }
                    self.name.push(c);
                    self.nav = false;
                    // Cari-sambil-ketik di daftar.
                    let low = self.name.to_lowercase();
                    if let Some(i) = self.entries.iter().position(|e| e.name.to_lowercase().starts_with(&low)) {
                        self.cur = i;
                        self.ensure();
                    }
                }
            }
        }
        Res::None
    }

    pub fn click(&mut self, x: i32, y: i32, button: u8, time: u32, lh: i32) -> Res {
        match button {
            4 => {
                self.scroll = self.scroll.saturating_sub(3);
                return Res::None;
            }
            5 => {
                self.scroll = (self.scroll + 3).min(self.entries.len().saturating_sub(self.rows));
                return Res::None;
            }
            1 => {}
            _ => return Res::None,
        }
        if inside(self.cancel, x, y) {
            return Res::Cancel;
        }
        if inside(self.ok, x, y) {
            return self.accept();
        }
        if inside(self.up, x, y) {
            self.parent();
            return Res::None;
        }
        if inside(self.list, x, y) {
            let i = self.scroll + ((y - self.list.1) / lh) as usize;
            if i < self.entries.len() {
                let dbl = self.last.1 == i && time.wrapping_sub(self.last.0) < 400;
                self.select(i);
                self.last = (time, i);
                if dbl {
                    self.last = (0, usize::MAX);
                    return self.activate_selected();
                }
            }
        }
        Res::None
    }

    pub fn draw(&mut self, fb: &mut Fb, f: &mut Font) {
        let lh = f.lh;
        let w = (fb.w - 24).min(90 * f.cw).max(40 * f.cw.min(fb.w / 40));
        let h = (fb.h - 24).min(30 * lh).max(8 * lh);
        let (x0, y0) = ((fb.w - w) / 2, (fb.h - h) / 2);
        // Bayangan + bingkai
        fb.rect(x0 + 4, y0 + 4, w, h, 0x9a9a9a);
        fb.rect(x0 - 1, y0 - 1, w + 2, h + 2, BORDER);
        fb.rect(x0, y0, w, h, PANEL);
        let th = lh + 8;
        fb.rect(x0, y0, w, th, ACCENT);
        f.text(fb, x0 + 10, y0 + 4, if self.save { "Simpan sebagai" } else { "Buka berkas" }, 0xffffff, w - 20);
        // Baris jalur + tombol naik
        let py = y0 + th + 6;
        let bw = 8 * f.cw;
        self.up = (x0 + 8, py, bw, lh + 6);
        button(fb, f, self.up, "↑ Naik", false);
        let path = self.dir.to_string_lossy().into_owned();
        let maxc = ((w - bw - 30) / f.cw).max(4) as usize;
        let n = path.chars().count();
        let shown: String = if n > maxc { format!("…{}", path.chars().skip(n - maxc + 1).collect::<String>()) } else { path };
        f.text(fb, x0 + 16 + bw, py + 3, &shown, FG, w - bw - 30);
        // Daftar
        let ly = py + lh + 14;
        let bottom = y0 + h - (lh + 6) * 2 - 26;
        let lhgt = (bottom - ly).max(lh);
        self.rows = (lhgt / lh).max(1) as usize;
        self.list = (x0 + 8, ly, w - 16, self.rows as i32 * lh);
        fb.rect(x0 + 7, ly - 1, w - 14, self.list.3 + 2, BORDER);
        fb.rect(x0 + 8, ly, w - 16, self.list.3, FIELD);
        self.ensure();
        for r in 0..self.rows {
            let i = self.scroll + r;
            let Some(e) = self.entries.get(i) else { break };
            let y = ly + r as i32 * lh;
            let sel = i == self.cur;
            if sel {
                fb.rect(x0 + 8, y, w - 16, lh, SEL);
            }
            icon(fb, x0 + 12, y + (lh - 14) / 2, e.dir);
            let c = if sel { 0xffffff } else { FG };
            let sz = if e.dir { String::new() } else { human(e.size) };
            let sw = sz.chars().count() as i32 * f.cw;
            f.text(fb, x0 + 34, y, &e.name, c, w - 60 - sw);
            f.text(fb, x0 + w - 14 - sw, y, &sz, if sel { 0xffffff } else { DIM }, sw + 2);
        }
        if self.entries.len() > self.rows {
            let th = (self.list.3 as usize * self.rows / self.entries.len()).max(10) as i32;
            let ty = ly + ((self.list.3 - th) as usize * self.scroll / (self.entries.len() - self.rows).max(1)) as i32;
            fb.rect(x0 + w - 13, ty, 4, th, 0xb0b0b0);
        }
        // Nama berkas
        let ny = ly + self.list.3 + 10;
        let lab = "Nama: ";
        let lw = f.text(fb, x0 + 10, ny + 3, lab, FG, w);
        let fx = x0 + 10 + lw;
        let fw = w - 20 - lw;
        fb.rect(fx - 1, ny - 1, fw + 2, lh + 8, BORDER);
        fb.rect(fx, ny, fw, lh + 6, FIELD);
        let maxc = ((fw - 10) / f.cw).max(2) as usize;
        let n = self.name.chars().count();
        let shown: String = self.name.chars().skip(n.saturating_sub(maxc)).collect();
        let used = f.text(fb, fx + 4, ny + 3, &shown, FG, fw - 8);
        if !self.nav {
            fb.rect(fx + 4 + used, ny + 3, 2, lh, 0x000000);
        }
        // Pesan + tombol
        let by = ny + lh + 14;
        let bw = 10 * f.cw;
        self.cancel = (x0 + w - 2 * bw - 18, by, bw, lh + 8);
        self.ok = (x0 + w - bw - 10, by, bw, lh + 8);
        button(fb, f, self.cancel, "Batal", false);
        button(fb, f, self.ok, if self.save { "Simpan" } else { "Buka" }, true);
        let hint = if self.msg.is_empty() { "Enter=pilih  Backspace=naik  Tab=lengkapi  Ctrl+H=tersembunyi" } else { &self.msg };
        f.text(fb, x0 + 10, by + 4, hint, if self.msg.is_empty() { DIM } else { 0xb02020 }, w - 2 * bw - 40);
    }
}

pub fn button(fb: &mut Fb, f: &mut Font, r: R, label: &str, primary: bool) {
    fb.rect(r.0 - 1, r.1 - 1, r.2 + 2, r.3 + 2, if primary { ACCENT } else { BORDER });
    fb.rect(r.0, r.1, r.2, r.3, if primary { 0xdce8f8 } else { 0xfafafa });
    let tw = label.chars().count() as i32 * f.cw;
    f.text(fb, r.0 + (r.2 - tw) / 2, r.1 + (r.3 - f.lh) / 2, label, FG, r.2);
}

fn icon(fb: &mut Fb, x: i32, y: i32, dir: bool) {
    if dir {
        fb.rect(x, y, 7, 3, 0xd8a020);
        fb.rect(x, y + 3, 16, 11, 0xf0c040);
        fb.rect(x, y + 5, 16, 1, 0xd8a020);
    } else {
        fb.rect(x + 2, y, 11, 14, 0x808080);
        fb.rect(x + 3, y + 1, 9, 12, 0xffffff);
        fb.rect(x + 5, y + 4, 5, 1, 0xb0b0b0);
        fb.rect(x + 5, y + 7, 5, 1, 0xb0b0b0);
        fb.rect(x + 5, y + 10, 5, 1, 0xb0b0b0);
    }
}
