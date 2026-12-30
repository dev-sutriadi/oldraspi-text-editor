//! Bilah menu ala SciTE: judul di atas, daftar turun saat diklik atau F10/Alt+huruf.
use crate::gfx::{Fb, Font};
use ruztpi_text::{plain, Catalog};

#[derive(Clone, Copy, PartialEq)]
pub enum Cmd {
    New, Open, Save, SaveAs, SaveAll, Reload, Close, CloseAll, Quit, Recent(usize),
    Undo, Redo, Cut, Copy, Paste, Delete, SelectAll, DupLine, DelLine, Comment, Upper, Lower, Indent, Unindent,
    Find, FindNext, FindPrev, Replace, Goto, Brace,
    MatchCase, WholeWord, Regex, Mark, NextMark, PrevMark, ClearMarks,
    LineNo, Whitespace, CurLine, Wrap, UseTabs, UseSpaces, TabWidth(usize), ConvertIndent, Eol(bool), ZoomIn, ZoomOut, ZoomReset, NextTab, PrevTab,
    Lang(usize), Help, About, Nop,
}

pub struct Item {
    pub label: String,
    pub key: &'static str,
    pub cmd: Cmd,
    pub check: Option<bool>,
}

impl Item {
    pub fn new(label: &str, key: &'static str, cmd: Cmd) -> Item {
        Item { label: label.into(), key, cmd, check: None }
    }
    pub fn check(label: &str, key: &'static str, cmd: Cmd, on: bool) -> Item {
        Item { label: label.into(), key, cmd, check: Some(on) }
    }
    pub fn sep() -> Item {
        Item { label: "-".into(), key: "", cmd: Cmd::Nop, check: None }
    }
    fn is_sep(&self) -> bool {
        self.label == "-"
    }
}

/// Kunci judul menu; teksnya di `ruztpi-text`, dengan `&` sebelum huruf pintas Alt.
const TITLE_KEYS: [&str; 7] = ["menu.file", "menu.edit", "menu.search", "menu.view", "menu.document", "menu.language", "menu.help"];
pub const TITLE_COUNT: usize = TITLE_KEYS.len();

/// Teks khusus rpad di atas istilah bersama.
pub static TEXT: Catalog = Catalog::new(&[("id", include_str!("../lang/id.txt")), ("en", include_str!("../lang/en.txt"))]);

/// Judul menu dan huruf pintasnya.
pub fn titles() -> impl Iterator<Item = (String, char)> {
    TITLE_KEYS.iter().map(|&k| {
        let title = TEXT.t(k);
        let key = title.split_once('&').and_then(|(_, rest)| rest.chars().next()).unwrap_or(' ');
        (plain(title), key.to_ascii_lowercase())
    })
}

pub struct Menu {
    pub open: Option<usize>,
    pub hover: Option<usize>,
    pub items: Vec<Item>,
    titles_x: Vec<(i32, i32)>,
    drop: (i32, i32, i32, i32),
}

impl Menu {
    pub fn new() -> Menu {
        Menu { open: None, hover: None, items: vec![], titles_x: vec![], drop: (0, 0, 0, 0) }
    }
    pub fn height(f: &Font) -> i32 {
        f.lh + 6
    }
    pub fn close(&mut self) {
        self.open = None;
        self.hover = None;
        self.items = Vec::new();
    }
    pub fn title_at(&self, x: i32) -> Option<usize> {
        self.titles_x.iter().position(|&(a, b)| x >= a && x < b)
    }
    /// Indeks item di bawah titik (x, y), bila dropdown terbuka.
    pub fn item_at(&self, f: &Font, x: i32, y: i32) -> Option<usize> {
        let d = self.drop;
        if x < d.0 || x >= d.0 + d.2 || y < d.1 + 3 || y >= d.1 + d.3 {
            return None;
        }
        let i = ((y - d.1 - 3) / f.lh) as usize;
        self.items.get(i).filter(|it| !it.is_sep()).map(|_| i)
    }
    pub fn step(&mut self, d: isize) {
        let n = self.items.len() as isize;
        if n == 0 {
            return;
        }
        let mut i = self.hover.map(|h| h as isize).unwrap_or(if d > 0 { -1 } else { n });
        for _ in 0..n {
            i = (i + d).rem_euclid(n);
            if !self.items[i as usize].is_sep() {
                self.hover = Some(i as usize);
                return;
            }
        }
    }
    pub fn draw_bar(&mut self, fb: &mut Fb, f: &mut Font) {
        let h = Self::height(f);
        fb.rect(0, 0, fb.w, h, 0xf4f4f4);
        self.titles_x.clear();
        let mut x = 4;
        for (i, (t, k)) in titles().enumerate() {
            let t = t.as_str();
            let text_w = f.text_width(t);
            let tw = text_w + 16;
            if self.open == Some(i) {
                fb.rect(x, 1, tw, h - 2, 0x3070c0);
            }
            let c = if self.open == Some(i) { 0xffffff } else { 0x1e1e1e };
            f.text_var(fb, x + 8, 3, t, c, text_w + 1);
            // Garis bawah huruf pintas (huruf pertama yang cocok).
            if let Some(p) = t.to_lowercase().chars().position(|ch| ch == k) {
                let prefix: String = t.chars().take(p).collect();
                let key: String = t.chars().nth(p).into_iter().collect();
                let ux = x + 8 + f.text_width(&prefix);
                let uw = f.text_width(&key).max(1);
                fb.rect(ux, 3 + f.lh - 2, uw, 1, c);
            }
            self.titles_x.push((x, x + tw));
            x += tw;
        }
    }
    pub fn draw_drop(&mut self, fb: &mut Fb, f: &mut Font) {
        let Some(m) = self.open else { return };
        let lw = self.items.iter().map(|i| f.text_width(&i.label)).max().unwrap_or_else(|| f.text_width("Menu"));
        let kw = self.items.iter().map(|i| f.text_width(i.key)).max().unwrap_or(0);
        let check_w = f.text_width("✓").max(f.text_width(" ")) + 8;
        let w = 12 + check_w + lw + if kw > 0 { kw + 18 } else { 8 };
        let h = self.items.len() as i32 * f.lh + 6;
        let x = self.titles_x[m].0.min(fb.w - w - 2).max(0);
        let y = Self::height(f);
        self.drop = (x, y, w, h);
        fb.rect(x + 3, y + 3, w, h, 0xa0a0a0);
        fb.rect(x - 1, y - 1, w + 2, h + 2, 0x8a8a8a);
        fb.rect(x, y, w, h, 0xfbfbfb);
        for (i, it) in self.items.iter().enumerate() {
            let iy = y + 3 + i as i32 * f.lh;
            if it.is_sep() {
                fb.rect(x + 6, iy + f.lh / 2, w - 12, 1, 0xd0d0d0);
                continue;
            }
            let hov = self.hover == Some(i);
            if hov {
                fb.rect(x + 2, iy, w - 4, f.lh, 0x3070c0);
            }
            let c = if hov { 0xffffff } else { 0x1e1e1e };
            if let Some(on) = it.check {
                f.text_var(fb, x + 6, iy, if on { "✓" } else { " " }, c, check_w);
            }
            let label_x = x + 6 + check_w;
            f.text_var(fb, label_x, iy, &it.label, c, lw + 1);
            let kx = x + w - 8 - f.text_width(it.key);
            f.text_var(fb, kx, iy, it.key, if hov { 0xe0e8f8 } else { 0x707070 }, w);
        }
    }
}
