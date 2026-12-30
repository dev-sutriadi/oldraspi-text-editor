//! rpad: editor teks ringan. Render CPU, ditampilkan lewat X11 (x11rb murni Rust).
mod buffer;
mod doc;
mod filedlg;
mod gfx;
mod menu;
mod rtl;
mod ruztpi;
mod single;
mod syntax;

use doc::{Doc, Finder, Kind, Opts};
use filedlg::{FileDlg, MsgDlg};
use ruztpi_dialog::{Answer, MessageBox, Outcome};
use ruztpi_ui::draw::{Canvas, Fonts, Rect};
use ruztpi_ui::{Tabs, TABS_H};
use gfx::{Fb, Font, Out};
use menu::{Cmd, Item, Menu, TEXT};
use ruztpi_text::fill;
use std::path::{Path, PathBuf};
use syntax::Tok;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::NONE;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD, UTF8_STRING, TARGETS, TEXT, INCR, RPAD_SEL, WM_PROTOCOLS, WM_DELETE_WINDOW,
        _NET_WM_NAME, TIMESTAMP, MULTIPLE,
    }
}

const BG: u32 = 0xffffff;
const FG: u32 = 0x1e1e1e;
const BAR: u32 = 0xced7c5;
const BORDER: u32 = 0x9cac94;
const DIM: u32 = 0x8a8a8a;
const GUT: u32 = 0xeef2ea;
const CURLINE: u32 = 0xf6f6ec;
const SELBG: u32 = 0xc6e0bd;
const ACCENT: u32 = 0x296931;
const MARK: u32 = 0x8ec3e8;

fn tok_color(t: Tok) -> u32 {
    match t {
        Tok::Text => FG,
        Tok::Kw => 0x1d4fa8,
        Tok::Ty => 0x00808a,
        Tok::Str => 0xa8380e,
        Tok::Com => 0x6a8a5a,
        Tok::Num => 0x8a2ca0,
        Tok::Pre => 0x8a6a00,
    }
}

#[derive(PartialEq, Clone, Copy)]
enum PK {
    Find,
    Repl1,
    Repl2,
    ReplAsk,
    Goto,
    AskClose(usize),
    AskQuit,
    AskCloseAll,
    AskReload,
}

struct Prompt {
    kind: PK,
    text: String,
    fresh: bool,
    origin: usize,
}

enum Req {
    OwnClipboard,
    OwnPrimary,
    Paste(Atom),
}

struct IncrOut {
    win: Window,
    prop: Atom,
    ty: Atom,
    data: Vec<u8>,
    off: usize,
}

struct App {
    docs: Vec<Doc>,
    act: usize,
    prompt: Option<Prompt>,
    msg: String,
    clip: Option<Vec<u8>>,
    own_primary: bool,
    last_find: String,
    last_repl: String,
    reqs: Vec<Req>,
    tabw: usize,
    spaces: bool,
    quit: bool,
    tabs: Tabs,
    ui_fonts: Fonts,
    /// Kotak pertanyaan untuk `prompt` jenis Ask*.
    msgbox: Option<MsgDlg>,
    line: Vec<u8>,
    toks: Vec<Tok>,
    dlg: Option<FileDlg>,
    menu: Menu,
    show_ln: bool,
    show_ws: bool,
    show_cur: bool,
    wrap: bool,
    opts: Opts,
    show_hidden: bool,
    recent: Vec<PathBuf>,
    font_size: f32,
}

struct Layout {
    menuh: i32,
    tabh: i32,
    stath: i32,
    gutter: i32,
    rows: usize,
    cols: usize,
}
const SB: i32 = 8;
const PAD: i32 = 4;

impl App {
    fn doc(&mut self) -> &mut Doc {
        &mut self.docs[self.act]
    }
    fn layout(&self, f: &Font, fb: &Fb) -> Layout {
        let menuh = Menu::height(f);
        let tabh = menuh + TABS_H;
        let stath = f.lh + 6;
        let n = self.docs[self.act].buf.line_count();
        let digits = (n.max(1) as f64).log10() as i32 + 1;
        let gutter = if self.show_ln { (digits.max(3) + 1) * f.cw + 6 } else { 4 };
        let rows = ((fb.h - tabh - stath) / f.lh).max(1) as usize;
        let cols = ((fb.w - gutter - PAD - SB) / f.cw).max(1) as usize;
        Layout { menuh, tabh, stath, gutter, rows, cols }
    }
    fn indent_unit(&self) -> Vec<u8> {
        if self.spaces { vec![b' '; self.tabw] } else { vec![b'\t'] }
    }

    /// Samakan lebar bungkus dokumen aktif dengan jendela.
    fn sync_view(&mut self, f: &Font, fb: &Fb) -> Layout {
        let lay = self.layout(f, fb);
        let wrap = if self.wrap { lay.cols.max(2) } else { 0 };
        let d = self.doc();
        if d.wrap != wrap {
            d.wrap = wrap;
            d.clamp_top(lay.rows);
        }
        lay
    }
    /// Gulir agar kursor terlihat.
    fn reveal(&mut self, f: &Font, fb: &Fb) {
        let lay = self.sync_view(f, fb);
        self.doc().ensure_visible(lay.rows, lay.cols);
    }
    fn open_path(&mut self, p: &Path) {
        let p = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(p) };
        let canon = std::fs::canonicalize(&p).unwrap_or(p.clone());
        if let Some(i) = self.docs.iter().position(|d| d.path.as_ref().map(|q| std::fs::canonicalize(q).unwrap_or(q.clone())) == Some(canon.clone())) {
            self.act = i;
            return;
        }
        if p.is_dir() {
            self.msg = format!("{} adalah folder", p.display());
            return;
        }
        match Doc::open(&p, self.tabw) {
            Ok(d) => {
                self.msg = if d.lossy {
                    "Peringatan: berkas bukan UTF-8 valid; byte rusak diganti \u{FFFD} saat disimpan".into()
                } else if !p.exists() {
                    "Berkas baru".into()
                } else {
                    String::new()
                };
                self.add_recent(&p);
                let cur = &self.docs[self.act];
                if cur.path.is_none() && !cur.modified() && cur.buf.len() == 0 {
                    self.docs[self.act] = d;
                } else {
                    self.docs.push(d);
                    self.act = self.docs.len() - 1;
                }
            }
            Err(e) => self.msg = format!("Gagal membuka {}: {e}", p.display()),
        }
    }
    fn save(&mut self, close_after: bool) -> bool {
        if self.doc().path.is_none() {
            self.open_dlg(true, close_after);
            return false;
        }
        match self.doc().save() {
            Ok(()) => {
                self.msg = format!("Tersimpan: {}", self.doc().path.as_ref().unwrap().display());
                if close_after {
                    self.close_tab(self.act, true);
                }
                true
            }
            Err(e) => {
                self.msg = format!("Gagal menyimpan: {e}");
                false
            }
        }
    }
    fn open_dlg(&mut self, save: bool, close_after: bool) {
        let d = &self.docs[self.act];
        let dir = d.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)).or_else(|| std::env::current_dir().ok()).unwrap_or_else(|| "/".into());
        let name = if save { d.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() } else { String::new() };
        let mut dl = FileDlg::new(save, dir, name, self.show_hidden, d.path.as_deref());
        dl.close_after = close_after;
        self.prompt = None;
        self.menu.close();
        self.dlg = Some(dl);
    }
    fn add_recent(&mut self, p: &Path) {
        let p = std::fs::canonicalize(p).unwrap_or(p.to_path_buf());
        self.recent.retain(|q| q != &p);
        self.recent.insert(0, p);
        self.recent.truncate(8);
        self.save_conf();
    }
    fn conf_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("rpad").join("rpad.conf"))
    }
    fn load_conf(&mut self) {
        let Some(p) = Self::conf_path() else { return };
        let Ok(t) = std::fs::read_to_string(p) else { return };
        for line in t.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k.trim() {
                "line_numbers" => self.show_ln = v.trim() == "1",
                "whitespace" => self.show_ws = v.trim() == "1",
                "current_line" => self.show_cur = v.trim() == "1",
                "word_wrap" => self.wrap = v.trim() == "1",
                "indent_spaces" => self.spaces = v.trim() == "1",
                "tab_width" => {
                    if let Ok(n @ 1..=16) = v.trim().parse() {
                        self.tabw = n;
                    }
                }
                "hidden_files" => self.show_hidden = v.trim() == "1",
                "font_size" => {
                    if let Ok(n) = v.trim().parse() {
                        self.font_size = n;
                    }
                }
                "recent" => self.recent.push(PathBuf::from(v.trim())),
                _ => {}
            }
        }
    }
    fn save_conf(&self) {
        let Some(p) = Self::conf_path() else { return };
        let b = |x: bool| if x { 1 } else { 0 };
        let mut t = format!(
            "line_numbers={}\nwhitespace={}\ncurrent_line={}\nhidden_files={}\nfont_size={}\nword_wrap={}\nindent_spaces={}\ntab_width={}\n",
            b(self.show_ln), b(self.show_ws), b(self.show_cur), b(self.show_hidden), self.font_size, b(self.wrap), b(self.spaces), self.tabw
        );
        for r in &self.recent {
            t.push_str(&format!("recent={}\n", r.display()));
        }
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, t);
    }
    fn close_tab(&mut self, i: usize, force: bool) {
        if !force && self.docs[i].modified() {
            self.act = i;
            self.ask(PK::AskClose(i), String::new(), false);
            return;
        }
        self.docs.remove(i);
        if self.docs.is_empty() {
            self.docs.push(Doc::new(self.tabw));
        }
        if self.act >= self.docs.len() || self.act > i {
            self.act = self.act.saturating_sub(1).min(self.docs.len() - 1);
        }
    }
    fn try_quit(&mut self) {
        let n = self.docs.iter().filter(|d| d.modified()).count();
        if n == 0 {
            self.quit = true;
        } else {
            self.ask(PK::AskQuit, String::new(), false);
        }
    }
    /// Simpan semua yang berubah. Salah bila ada yang gagal atau masih perlu nama.
    fn save_all(&mut self) -> bool {
        let back = self.act;
        let mut n = 0;
        for i in 0..self.docs.len() {
            if self.docs[i].modified() {
                self.act = i;
                // Tanpa nama: dialog simpan terbuka untuk tab ini.
                if !self.save(false) {
                    return false;
                }
                n += 1;
            }
        }
        self.act = back;
        self.msg = format!("{n} berkas disimpan");
        true
    }
    fn close_all(&mut self) {
        self.docs = vec![Doc::new(self.tabw)];
        self.act = 0;
    }
    fn set_tab_width(&mut self, n: usize) {
        self.tabw = n;
        for d in &mut self.docs {
            d.tabw = n;
        }
        self.save_conf();
    }
    fn ask(&mut self, kind: PK, text: String, fresh: bool) {
        let origin = self.docs[self.act].cur;
        self.msgbox = match kind {
            PK::AskClose(i) => Some(MessageBox::save_changes(&self.docs[i].name())),
            PK::AskQuit => Some(MessageBox::ask(TEXT.t("dialog.save_changes_title"), TEXT.t("ask.quit"))),
            PK::AskCloseAll => Some(MessageBox::ask(TEXT.t("dialog.save_changes_title"), TEXT.t("ask.close_all"))),
            PK::AskReload => Some(MessageBox::confirm(TEXT.t("file.reload"), TEXT.t("ask.reload"))),
            _ => None,
        }
        .map(MsgDlg::new);
        if self.msgbox.is_some() {
            // Pertanyaan selalu paling depan.
            self.dlg = None;
            self.menu.close();
        }
        self.prompt = Some(Prompt { kind, text, fresh, origin });
    }
    fn asking(&self) -> bool {
        matches!(self.prompt.as_ref().map(|p| p.kind), Some(PK::AskClose(_) | PK::AskQuit | PK::AskCloseAll | PK::AskReload))
    }
    fn answer(&mut self, answer: Answer) {
        match answer {
            Answer::Yes | Answer::Ok => self.prompt_key(0, Some('y'), false),
            Answer::No => self.prompt_key(0, Some('n'), false),
            Answer::Cancel => self.prompt_key(0xff1b, None, false),
        }
    }
    fn copy(&mut self, cut: bool) {
        let d = &mut self.docs[self.act];
        let t = match d.sel_text() {
            Some(t) => t,
            None => {
                // Tanpa seleksi: salin/potong baris utuh (seperti SciTE/Mousepad).
                let l = d.buf.line_of(d.cur);
                let (a, b) = (d.buf.line_start(l), (d.buf.line_end(l) + 1).min(d.buf.len()));
                d.anchor = Some(a);
                d.cur = b;
                d.buf.slice(a, b)
            }
        };
        if cut {
            d.insert_text(b"", Kind::Other);
        }
        self.msg = format!("{} byte {}", t.len(), if cut { "dipotong" } else { "disalin" });
        self.clip = Some(t);
        self.reqs.push(Req::OwnClipboard);
    }
    fn paste_bytes(&mut self, mut t: Vec<u8>) {
        if let Some(p) = &mut self.prompt {
            let s = String::from_utf8_lossy(&t);
            p.text.push_str(s.lines().next().unwrap_or(""));
            p.fresh = false;
            return;
        }
        if t.contains(&b'\r') {
            t = String::from_utf8_lossy(&t).replace("\r\n", "\n").replace('\r', "\n").into_bytes();
        }
        if std::str::from_utf8(&t).is_err() {
            t = String::from_utf8_lossy(&t).into_owned().into_bytes();
        }
        self.doc().insert_text(&t, Kind::Other);
    }
    fn find_next(&mut self, back: bool) {
        if self.last_find.is_empty() {
            self.ask(PK::Find, String::new(), false);
            return;
        }
        let Ok(f) = Finder::new(&self.last_find, self.opts) else {
            self.msg = "Regex tidak valid".into();
            return;
        };
        let d = &mut self.docs[self.act];
        let from = match (d.sel(), back) {
            (Some((a, _)), true) => a,
            (Some((a, _)), false) => a + 1,
            (None, _) => d.cur,
        };
        match d.find(&f, from, back) {
            Some((a, b)) => {
                d.anchor = Some(a);
                d.cur = b;
                self.msg.clear();
            }
            None => self.msg = format!("Tidak ditemukan: {}", self.last_find),
        }
    }
    fn select_found(&mut self, q: &str, from: usize) -> bool {
        let Ok(f) = Finder::new(q, self.opts) else { return false };
        let d = &mut self.docs[self.act];
        match d.find(&f, from, false) {
            Some((a, b)) => {
                d.anchor = Some(a);
                d.cur = b;
                true
            }
            None => false,
        }
    }
    /// Cari bertahap dari posisi awal kotak cari.
    fn search_typed(&mut self) {
        let Some(p) = self.prompt.as_ref().filter(|p| p.kind == PK::Find) else { return };
        let (q, o) = (p.text.clone(), p.origin);
        if q.is_empty() || !self.select_found(&q, o) {
            self.doc().goto(o, false);
            if !q.is_empty() {
                self.msg = if Finder::new(&q, self.opts).is_err() { "Regex tidak valid".into() } else { "Tidak ditemukan".into() };
            }
        } else {
            self.msg.clear();
        }
    }
    fn toggle_opt(&mut self, c: Cmd) {
        let (on, name) = match c {
            Cmd::MatchCase => (&mut self.opts.case, "search.match_case"),
            Cmd::WholeWord => (&mut self.opts.word, "search.whole_word"),
            Cmd::Regex => (&mut self.opts.regex, "search.regex"),
            _ => return,
        };
        *on = !*on;
        let msg = format!("{}: {}", TEXT.t(name), if *on { "aktif" } else { "mati" });
        self.msg = msg;
        self.search_typed();
    }
    fn prompt_key(&mut self, ks: u32, ch: Option<char>, ctrl: bool) {
        let Some(p) = self.prompt.as_mut() else { return };
        let kind = p.kind;
        // Pertanyaan y/n
        match kind {
            PK::AskClose(i) => {
                match ch.map(|c| c.to_ascii_lowercase()) {
                    Some('y') | Some('s') => {
                        self.prompt = None;
                        self.act = i;
                        self.save(true);
                    }
                    Some('n') | Some('t') => {
                        self.prompt = None;
                        self.close_tab(i, true);
                    }
                    _ if ks == 0xff1b => self.prompt = None,
                    _ => {}
                }
                return;
            }
            PK::AskReload => {
                match ch.map(|c| c.to_ascii_lowercase()) {
                    Some('y') => {
                        self.prompt = None;
                        if let Some(p) = self.docs[self.act].path.clone() {
                            self.reload(&p);
                        }
                    }
                    Some('n') | Some('t') => self.prompt = None,
                    _ if ks == 0xff1b => self.prompt = None,
                    _ => {}
                }
                return;
            }
            PK::AskQuit => {
                match ch.map(|c| c.to_ascii_lowercase()) {
                    Some('y') | Some('s') => {
                        self.prompt = None;
                        for i in 0..self.docs.len() {
                            if self.docs[i].modified() {
                                self.act = i;
                                if !self.save(false) {
                                    return;
                                }
                            }
                        }
                        self.quit = true;
                    }
                    Some('n') | Some('t') => self.quit = true,
                    _ if ks == 0xff1b => self.prompt = None,
                    _ => {}
                }
                return;
            }
            PK::AskCloseAll => {
                match ch.map(|c| c.to_ascii_lowercase()) {
                    Some('y') | Some('s') => {
                        self.prompt = None;
                        if self.save_all() {
                            self.close_all();
                        }
                    }
                    Some('n') | Some('t') => {
                        self.prompt = None;
                        self.close_all();
                    }
                    _ if ks == 0xff1b => self.prompt = None,
                    _ => {}
                }
                return;
            }
            PK::ReplAsk => {
                let (q, r) = (self.last_find.clone(), self.last_repl.clone());
                match (ks, ch.map(|c| c.to_ascii_lowercase())) {
                    (0xff0d, _) | (_, Some('y')) => {
                        let finder = Finder::new(&q, self.opts);
                        let d = &mut self.docs[self.act];
                        if let (Some((a, b)), Ok(f)) = (d.sel(), finder) {
                            if let Some(new) = d.replacement(&f, a, b, &r) {
                                d.replace(a, b, &new, Kind::Other);
                            }
                        }
                        let c = d.cur;
                        if !self.select_found(&q, c) {
                            self.prompt = None;
                            self.msg = "Tidak ada lagi".into();
                        }
                    }
                    (_, Some('n')) => {
                        let c = self.docs[self.act].cur;
                        if !self.select_found(&q, c) {
                            self.prompt = None;
                        }
                    }
                    (_, Some('a')) => {
                        self.prompt = None;
                        let n = match Finder::new(&q, self.opts) {
                            Ok(f) => self.doc().replace_all(&f, &r),
                            Err(()) => 0,
                        };
                        self.msg = format!("{n} penggantian");
                    }
                    (0xff1b, _) => self.prompt = None,
                    _ => {}
                }
                return;
            }
            _ => {}
        }
        let mut changed = false;
        match ks {
            0xff1b => {
                if kind == PK::Find {
                    let o = p.origin;
                    self.prompt = None;
                    self.doc().goto(o, false);
                } else {
                    self.prompt = None;
                }
                return;
            }
            0xff0d | 0xff8d => {
                let text = std::mem::take(&mut p.text);
                self.prompt = None;
                self.prompt_done(kind, text);
                return;
            }
            0xff08 => {
                if p.fresh {
                    p.text.clear();
                } else if ctrl {
                    let t = p.text.trim_end_matches(|c: char| c.is_alphanumeric()).len();
                    p.text.truncate(t.min(p.text.len().saturating_sub(1)));
                } else {
                    p.text.pop();
                }
                changed = true;
            }
            0xff52 if kind == PK::Find || kind == PK::Repl1 => {
                p.text = self.last_find.clone();
                changed = true;
            }
            _ if ctrl && ch == Some('u') => {
                p.text.clear();
                changed = true;
            }
            _ if ctrl && ch == Some('v') => {
                self.reqs.push(Req::Paste(0));
                return;
            }
            _ => {
                if let (Some(c), false) = (ch, ctrl) {
                    if p.fresh {
                        p.text.clear();
                    }
                    p.text.push(c);
                    changed = true;
                }
            }
        }
        let p = self.prompt.as_mut().unwrap();
        p.fresh = false;
        if changed {
            // Pencarian bertahap.
            self.search_typed();
        }
    }
    fn prompt_done(&mut self, kind: PK, text: String) {
        match kind {
            PK::Find => {
                if !text.is_empty() {
                    self.last_find = text;
                }
            }
            PK::Repl1 => {
                if text.is_empty() {
                    return;
                }
                self.last_find = text;
                let r = self.last_repl.clone();
                self.ask(PK::Repl2, r, true);
            }
            PK::Repl2 => {
                self.last_repl = text;
                let q = self.last_find.clone();
                let c = self.docs[self.act].sel().map(|s| s.0).unwrap_or(self.docs[self.act].cur);
                if Finder::new(&q, self.opts).is_err() {
                    self.msg = "Regex tidak valid".into();
                } else if self.select_found(&q, c) {
                    self.ask(PK::ReplAsk, String::new(), false);
                } else {
                    self.msg = format!("Tidak ditemukan: {q}");
                }
            }
            PK::Goto => {
                let d = self.doc();
                let (line, col) = text.trim().split_once(':')
                    .map(|(l, c)| (l.trim().parse::<usize>().ok(), c.trim().parse::<usize>().ok()))
                    .unwrap_or((text.trim().parse::<usize>().ok(), None));
                if let Some(n) = line {
                    let l = n.max(1).min(d.buf.line_count()) - 1;
                    let p = match col {
                        Some(c) => d.pos_at(l, c.saturating_sub(1)),
                        None => d.buf.line_start(l),
                    };
                    d.goto(p, false);
                } else {
                    self.msg = "Format tujuan: baris atau baris:kolom".into();
                }
            }
            _ => {}
        }
    }

    /// Mengembalikan true bila tampilan berubah.
    fn menu_items(&self, m: usize) -> Vec<Item> {
        use Cmd::*;
        let dots = |key| format!("{}…", TEXT.t(key));
        match m {
            0 => {
                let mut v = vec![
                    Item::new(TEXT.t("file.new"), "Ctrl+N", New),
                    Item::new(&dots("file.open"), "Ctrl+O", Open),
                    Item::new(TEXT.t("file.reload"), "", Reload),
                    Item::new(TEXT.t("file.save"), "Ctrl+S", Save),
                    Item::new(&dots("file.save_as"), "Ctrl+Shift+S", SaveAs),
                    Item::new(TEXT.t("file.save_all"), "", SaveAll),
                    Item::new(TEXT.t("file.close"), "Ctrl+W", Close),
                    Item::new(TEXT.t("file.close_all"), "", CloseAll),
                ];
                if !self.recent.is_empty() {
                    v.push(Item::sep());
                    for (i, r) in self.recent.iter().enumerate() {
                        let mut s = r.to_string_lossy().into_owned();
                        if let Some(h) = std::env::var_os("HOME") {
                            let h = h.to_string_lossy().into_owned();
                            if s.starts_with(&h) {
                                s = format!("~{}", &s[h.len()..]);
                            }
                        }
                        let n = s.chars().count();
                        if n > 48 {
                            s = format!("…{}", s.chars().skip(n - 47).collect::<String>());
                        }
                        v.push(Item::new(&format!("{} {s}", i + 1), "", Recent(i)));
                    }
                }
                v.push(Item::sep());
                v.push(Item::new(TEXT.t("file.quit"), "Ctrl+Q", Quit));
                v
            }
            1 => vec![
                Item::new(TEXT.t("edit.undo"), "Ctrl+Z", Undo),
                Item::new(TEXT.t("edit.redo"), "Ctrl+Y", Redo),
                Item::sep(),
                Item::new(TEXT.t("edit.cut"), "Ctrl+X", Cut),
                Item::new(TEXT.t("edit.copy"), "Ctrl+C", Copy),
                Item::new(TEXT.t("edit.paste"), "Ctrl+V", Paste),
                Item::new(TEXT.t("edit.delete"), "Del", Delete),
                Item::new(TEXT.t("edit.select_all"), "Ctrl+A", SelectAll),
                Item::sep(),
                Item::new(TEXT.t("line.duplicate"), "Ctrl+D", DupLine),
                Item::new(TEXT.t("line.delete"), "Ctrl+K", DelLine),
                Item::new(TEXT.t("line.comment"), "Ctrl+/", Comment),
                Item::new(TEXT.t("line.indent"), "Tab", Indent),
                Item::new(TEXT.t("line.unindent"), "Shift+Tab", Unindent),
                Item::new(TEXT.t("text.upper"), "Ctrl+Shift+U", Upper),
                Item::new(TEXT.t("text.lower"), "Ctrl+U", Lower),
            ],
            2 => vec![
                Item::new(&dots("edit.find"), "Ctrl+F", Find),
                Item::new(TEXT.t("edit.find_next"), "F3", FindNext),
                Item::new(TEXT.t("edit.find_previous"), "Shift+F3", FindPrev),
                Item::new(&dots("edit.replace"), "Ctrl+H", Replace),
                Item::sep(),
                Item::check(TEXT.t("search.match_case"), "Alt+P", MatchCase, self.opts.case),
                Item::check(TEXT.t("search.whole_word"), "Alt+K", WholeWord, self.opts.word),
                Item::check(TEXT.t("search.regex"), "Alt+R", Regex, self.opts.regex),
                Item::sep(),
                Item::new(&dots("search.goto_line"), "Ctrl+G", Goto),
                Item::new(TEXT.t("search.brace"), "Ctrl+E", Brace),
                Item::sep(),
                Item::new(TEXT.t("mark.toggle"), "Ctrl+F2", Mark),
                Item::new(TEXT.t("mark.next"), "F2", NextMark),
                Item::new(TEXT.t("mark.previous"), "Shift+F2", PrevMark),
                Item::new(TEXT.t("mark.clear"), "", ClearMarks),
            ],
            3 => vec![
                Item::check(TEXT.t("view.line_numbers"), "", LineNo, self.show_ln),
                Item::check(TEXT.t("view.whitespace"), "", Whitespace, self.show_ws),
                Item::check(TEXT.t("view.current_line"), "", CurLine, self.show_cur),
                Item::check(TEXT.t("view.wrap"), "", Wrap, self.wrap),
                Item::sep(),
                Item::new(TEXT.t("view.zoom_in"), "Ctrl+=", ZoomIn),
                Item::new(TEXT.t("view.zoom_out"), "Ctrl+-", ZoomOut),
                Item::new(TEXT.t("view.actual_size"), "Ctrl+0", ZoomReset),
                Item::sep(),
                Item::new(TEXT.t("view.next_tab"), "Ctrl+Tab", NextTab),
                Item::new(TEXT.t("view.previous_tab"), "Ctrl+Shift+Tab", PrevTab),
            ],
            4 => {
                let mut v = vec![
                    Item::check(TEXT.t("indent.tabs"), "", UseTabs, !self.spaces),
                    Item::check(TEXT.t("indent.spaces"), "", UseSpaces, self.spaces),
                    Item::sep(),
                ];
                for n in [2, 4, 8] {
                    v.push(Item::check(&fill(TEXT.t("indent.width"), &[&n.to_string()]), "", TabWidth(n), self.tabw == n));
                }
                let crlf = self.docs[self.act].crlf;
                v.extend([
                    Item::new(TEXT.t("indent.convert"), "", ConvertIndent),
                    Item::sep(),
                    Item::check(TEXT.t("eol.lf"), "", Eol(false), !crlf),
                    Item::check(TEXT.t("eol.crlf"), "", Eol(true), crlf),
                ]);
                v
            }
            5 => {
                let cur = self.docs[self.act].lang.name;
                syntax::all().enumerate().map(|(i, l)| Item::check(l.name, "", Lang(i), l.name == cur)).collect()
            }
            _ => vec![Item::new(TEXT.t("help.shortcuts"), "F1", Help), Item::new(&fill(TEXT.t("help.about"), &["Ruztpi Text Editor"]), "", About)],
        }
    }
    fn open_menu(&mut self, m: usize, kbd: bool) {
        self.menu.open = Some(m);
        self.menu.items = self.menu_items(m);
        self.menu.hover = None;
        if kbd {
            self.menu.step(1);
        }
    }

    fn run(&mut self, c: Cmd, rows: usize) {
        use Cmd::*;
        self.menu.close();
        let unit = self.indent_unit();
        match c {
            New => {
                self.docs.push(Doc::new(self.tabw));
                self.act = self.docs.len() - 1;
            }
            Open => self.open_dlg(false, false),
            Save => {
                self.save(false);
            }
            SaveAs => self.open_dlg(true, false),
            Reload => {
                let d = &self.docs[self.act];
                match d.path.clone() {
                    Some(p) if d.modified() => {
                        let _ = p;
                        self.ask(PK::AskReload, String::new(), false);
                    }
                    Some(p) => self.reload(&p),
                    None => self.msg = "Berkas belum pernah disimpan".into(),
                }
            }
            SaveAll => {
                self.save_all();
            }
            Close => self.close_tab(self.act, false),
            CloseAll => {
                if self.docs.iter().any(Doc::modified) {
                    self.ask(PK::AskCloseAll, String::new(), false);
                } else {
                    self.close_all();
                }
            }
            MatchCase | WholeWord | Regex => self.toggle_opt(c),
            Mark => {
                let d = self.doc();
                let l = d.buf.line_of(d.cur);
                d.toggle_mark(l);
            }
            NextMark | PrevMark => {
                if !self.doc().next_mark(c == PrevMark) {
                    self.msg = "Tidak ada penanda".into();
                }
            }
            ClearMarks => self.doc().clear_marks(),
            Wrap => {
                self.wrap = !self.wrap;
                for d in &mut self.docs {
                    d.left = 0;
                }
                self.save_conf();
            }
            UseTabs | UseSpaces => {
                self.spaces = c == UseSpaces;
                self.save_conf();
            }
            TabWidth(n) => self.set_tab_width(n),
            ConvertIndent => {
                let spaces = self.spaces;
                let n = self.doc().convert_indent(spaces);
                self.msg = format!("{n} baris diubah ke {}", if spaces { "spasi" } else { "tab" });
            }
            Eol(crlf) => self.doc().crlf = crlf,
            Quit => self.try_quit(),
            Recent(i) => {
                if let Some(p) = self.recent.get(i).cloned() {
                    self.open_path(&p);
                }
            }
            Undo => {
                if !self.doc().undo() {
                    self.msg = "Tidak ada yang bisa dibatalkan".into();
                }
            }
            Redo => {
                self.doc().redo();
            }
            Cut => self.copy(true),
            Copy => self.copy(false),
            Paste => self.reqs.push(Req::Paste(0)),
            Delete => self.doc().delete(false),
            SelectAll => {
                let d = self.doc();
                d.anchor = Some(0);
                d.cur = d.buf.len();
                self.reqs.push(Req::OwnPrimary);
            }
            DupLine => {
                let d = self.doc();
                let l = d.buf.line_of(d.cur);
                let (a, b) = (d.buf.line_start(l), d.buf.line_end(l));
                let mut t = d.buf.slice(a, b);
                t.insert(0, b'\n');
                let keep = d.cur;
                d.replace(b, b, &t, Kind::Other);
                d.cur = keep + t.len();
            }
            DelLine => {
                let d = self.doc();
                let l = d.buf.line_of(d.cur);
                let (a, b) = (d.buf.line_start(l), (d.buf.line_end(l) + 1).min(d.buf.len()));
                d.replace(a, b, b"", Kind::Other);
            }
            Comment => match self.docs[self.act].lang.comment() {
                Some(t) => self.doc().toggle_comment(t),
                None => self.msg = "Bahasa ini tidak punya komentar baris".into(),
            },
            Upper => self.doc().change_case(true),
            Lower => self.doc().change_case(false),
            Indent => self.doc().indent(false, &unit),
            Unindent => self.doc().indent(true, &unit),
            Find => {
                let pre = self.docs[self.act].sel_text().filter(|t| t.len() < 200 && !t.contains(&b'\n')).map(|t| String::from_utf8_lossy(&t).into_owned());
                let t = pre.unwrap_or_else(|| self.last_find.clone());
                self.ask(PK::Find, t, true);
                if let Some((a, _)) = self.docs[self.act].sel() {
                    self.prompt.as_mut().unwrap().origin = a;
                }
            }
            FindNext => self.find_next(false),
            FindPrev => self.find_next(true),
            Replace => {
                let pre = self.docs[self.act].sel_text().filter(|t| t.len() < 200 && !t.contains(&b'\n')).map(|t| String::from_utf8_lossy(&t).into_owned());
                let t = pre.unwrap_or_else(|| self.last_find.clone());
                self.ask(PK::Repl1, t, true);
            }
            Goto => self.ask(PK::Goto, String::new(), false),
            Brace => {
                let d = self.doc();
                match d.brace_match() {
                    Some((_, m)) if m != usize::MAX => {
                        // Kursor ke sisi yang sama dari pasangan.
                        let p = if m > d.cur { m + 1 } else { m };
                        d.goto(p.min(d.buf.len()), false);
                    }
                    Some(_) => self.msg = "Kurung tidak berpasangan".into(),
                    None => self.msg = "Kursor tidak di samping kurung".into(),
                }
            }
            LineNo => {
                self.show_ln = !self.show_ln;
                self.save_conf();
            }
            Whitespace => {
                self.show_ws = !self.show_ws;
                self.save_conf();
            }
            CurLine => {
                self.show_cur = !self.show_cur;
                self.save_conf();
            }
            ZoomIn => self.zoom(self.font_size + 1.0),
            ZoomOut => self.zoom(self.font_size - 1.0),
            ZoomReset => self.zoom(default_font_size()),
            NextTab => self.act = (self.act + 1) % self.docs.len(),
            PrevTab => self.act = (self.act + self.docs.len() - 1) % self.docs.len(),
            Lang(i) => {
                if let Some(l) = syntax::all().nth(i) {
                    self.doc().set_lang(l);
                }
            }
            Help => {
                self.docs.push(Doc::from_text(HELP, self.tabw));
                self.act = self.docs.len() - 1;
            }
            About => {
                self.msg = format!("Ruztpi Text Editor {} — editor teks ringan untuk Raspberry Pi 1 (Rust, X11, tanpa GTK)", env!("CARGO_PKG_VERSION"));
            }
            Nop => {}
        }
        let _ = rows;
    }
    fn zoom(&mut self, s: f32) {
        self.font_size = s.clamp(7.0, 48.0);
        self.save_conf();
    }
    fn reload(&mut self, p: &Path) {
        match Doc::open(p, self.tabw) {
            Ok(mut d) => {
                let old = &self.docs[self.act];
                d.top = old.top;
                d.wrap = old.wrap;
                for l in old.mark_lines() {
                    if l < d.buf.line_count() {
                        d.toggle_mark(l);
                    }
                }
                d.cur = old.cur.min(d.buf.len());
                while d.cur > 0 && d.buf.byte(d.cur) & 0xc0 == 0x80 {
                    d.cur -= 1;
                }
                self.docs[self.act] = d;
                self.msg = "Dimuat ulang dari disk".into();
            }
            Err(e) => self.msg = format!("Gagal memuat ulang: {e}"),
        }
    }

    fn menu_key(&mut self, ks: u32, ch: Option<char>, rows: usize) {
        let Some(m) = self.menu.open else { return };
        let n = menu::TITLE_COUNT;
        match ks {
            0xff1b | 0xffc7 => self.menu.close(),
            0xff52 => self.menu.step(-1),
            0xff54 => self.menu.step(1),
            0xff51 => self.open_menu((m + n - 1) % n, true),
            0xff53 => self.open_menu((m + 1) % n, true),
            0xff0d | 0xff8d | 0x20 => {
                if let Some(c) = self.menu.hover.and_then(|h| self.menu.items.get(h)).map(|i| i.cmd) {
                    self.run(c, rows);
                }
            }
            _ => {
                // Huruf pertama item.
                if let Some(c) = ch.map(|c| c.to_lowercase().next().unwrap_or(c)) {
                    if let Some(i) = self.menu.items.iter().position(|it| it.label != "-" && it.label.to_lowercase().starts_with(c)) {
                        let cmd = self.menu.items[i].cmd;
                        self.run(cmd, rows);
                    }
                }
            }
        }
    }

    fn key(&mut self, ks: u32, ch: Option<char>, shift: bool, ctrl: bool, alt: bool, rows: usize) {
        if matches!(ks, 0xffe1..=0xffee | 0xfe01..=0xfe0f) {
            return; // tombol pengubah saja
        }
        if self.asking() {
            let reload = matches!(self.prompt.as_ref().map(|p| p.kind), Some(PK::AskReload));
            let answer = match ks {
                // Enter tidak boleh membuang perubahan.
                0xff0d | 0xff8d if reload => None,
                0x73 | 0x53 => Some(Answer::Yes),
                _ => self.msgbox.as_ref().and_then(|m| m.key(ks)),
            };
            if let Some(a) = answer {
                self.answer(a);
            }
            return;
        }
        if let Some(dl) = self.dlg.as_mut() {
            match dl.key(ks, ctrl || alt, shift) {
                Outcome::Stay => {}
                Outcome::Cancel => self.dlg = None,
                Outcome::Accept(p) => self.dlg_accept(p),
            }
            return;
        }
        if self.menu.open.is_some() {
            return self.menu_key(ks, ch, rows);
        }
        if ks == 0xffc7 {
            // F10
            self.prompt = None;
            return self.open_menu(0, true);
        }
        if alt && !ctrl {
            let opt = match ch.map(|c| c.to_ascii_lowercase()) {
                Some('p') => Some(Cmd::MatchCase),
                Some('k') => Some(Cmd::WholeWord),
                Some('r') => Some(Cmd::Regex),
                _ => None,
            };
            if let Some(c) = opt {
                return self.toggle_opt(c);
            }
            if let Some(c) = ch.map(|c| c.to_ascii_lowercase()) {
                if let Some(i) = menu::titles().position(|t| t.1 == c) {
                    self.prompt = None;
                    return self.open_menu(i, true);
                }
            }
        }
        if self.prompt.is_some() {
            self.prompt_key(ks, ch, ctrl);
            return;
        }
        self.msg.clear();
        let lower = ch.map(|c| c.to_ascii_lowercase());
        let page = rows.saturating_sub(1).max(1) as isize;
        let ks = match ks {
            0xff95 => 0xff50,
            0xff96 => 0xff51,
            0xff97 => 0xff52,
            0xff98 => 0xff53,
            0xff99 => 0xff54,
            0xff9a => 0xff55,
            0xff9b => 0xff56,
            0xff9c => 0xff57,
            0xff9f => 0xffff,
            0xff9e => 0xff63,
            0xff8d => 0xff0d,
            k => k,
        };
        // Tombol fungsi
        let fcmd = match (ks, shift) {
            (0xffbf, false) if ctrl => Some(Cmd::Mark),
            (0xffbf, false) => Some(Cmd::NextMark),
            (0xffbf, true) => Some(Cmd::PrevMark),
            (0xffbe, _) => Some(Cmd::Help),
            (0xffc0, false) => Some(Cmd::FindNext),
            (0xffc0, true) => Some(Cmd::FindPrev),
            _ => None,
        };
        if let Some(c) = fcmd {
            return self.run(c, rows);
        }
        if ctrl {
            let cmd = match (lower, ks) {
                (Some('n'), _) => Cmd::New,
                (Some('o'), _) => Cmd::Open,
                (Some('s'), _) if shift => Cmd::SaveAs,
                (Some('s'), _) => Cmd::Save,
                (Some('w'), _) => Cmd::Close,
                (Some('q'), _) => Cmd::Quit,
                (Some('z'), _) if shift => Cmd::Redo,
                (Some('z'), _) => Cmd::Undo,
                (Some('y'), _) => Cmd::Redo,
                (Some('x'), _) => Cmd::Cut,
                (Some('c'), _) | (_, 0xff63) => Cmd::Copy,
                (Some('v'), _) => Cmd::Paste,
                (Some('a'), _) => Cmd::SelectAll,
                (Some('f'), _) => Cmd::Find,
                (Some('h'), _) | (Some('r'), _) => Cmd::Replace,
                (Some('g'), _) | (Some('l'), _) => Cmd::Goto,
                (Some('e'), _) => Cmd::Brace,
                (Some('d'), _) => Cmd::DupLine,
                (Some('k'), _) => Cmd::DelLine,
                (Some('u'), _) if shift => Cmd::Upper,
                (Some('u'), _) => Cmd::Lower,
                (Some('/'), _) | (_, 0xffaf) => Cmd::Comment,
                (Some('=') | Some('+'), _) | (_, 0xffab) => Cmd::ZoomIn,
                (Some('-'), _) | (_, 0xffad) => Cmd::ZoomOut,
                (Some('0'), _) => Cmd::ZoomReset,
                (_, 0xff09) | (_, 0xff56) => Cmd::NextTab,
                (_, 0xfe20) | (_, 0xff55) => Cmd::PrevTab,
                _ => Cmd::Nop,
            };
            if cmd != Cmd::Nop {
                return self.run(cmd, rows);
            }
            match ks {
                0xff51 => self.doc().left(shift, true),
                0xff53 => self.doc().right(shift, true),
                0xff52 => return self.doc().scroll(-1, rows),
                0xff54 => return self.doc().scroll(1, rows),
                0xff50 => self.doc().goto(0, shift),
                0xff57 => {
                    let n = self.docs[self.act].buf.len();
                    self.doc().goto(n, shift);
                }
                0xff08 => self.doc().backspace(true),
                0xffff => self.doc().delete(true),
                _ => return,
            }
            if shift {
                self.reqs.push(Req::OwnPrimary);
            }
            return;
        }
        if alt {
            if let Some(c @ '1'..='9') = ch {
                let i = c as usize - '1' as usize;
                if i < self.docs.len() {
                    self.act = i;
                }
            }
            return;
        }
        let unit = self.indent_unit();
        let d = &mut self.docs[self.act];
        // In a right-to-left line the left arrow goes forward in the text.
        let line = d.buf.line_of(d.cur);
        let mut text = Vec::new();
        d.buf.slice_into(d.buf.line_start(line), d.buf.line_end(line), &mut text);
        let flip = rtl::runs_right_to_left(&text);
        match ks {
            0xff51 if flip => d.right(shift, false),
            0xff53 if flip => d.left(shift, false),
            0xff51 => d.left(shift, false),
            0xff53 => d.right(shift, false),
            0xff52 => d.vert(-1, shift),
            0xff54 => d.vert(1, shift),
            0xff55 => {
                d.vert(-page, shift);
                d.scroll(-page, rows);
            }
            0xff56 => {
                d.vert(page, shift);
                d.scroll(page, rows);
            }
            0xff50 => d.home(shift),
            0xff57 => d.end(shift),
            0xff08 => d.backspace(false),
            0xffff if shift => return self.copy(true),
            0xffff => d.delete(false),
            0xff63 if shift => return self.reqs.push(Req::Paste(0)),
            0xff0d => d.newline(),
            0xff09 | 0xfe20 => {
                let multi = d.sel().map(|(a, b)| d.buf.line_of(a) != d.buf.line_of(b)).unwrap_or(false);
                if shift || ks == 0xfe20 {
                    d.indent(true, &unit);
                } else if multi {
                    d.indent(false, &unit);
                } else if self.spaces {
                    let n = self.tabw - d.col_of(d.cur) % self.tabw;
                    d.insert_text(&vec![b' '; n], Kind::Type);
                } else {
                    d.insert_text(b"\t", Kind::Type);
                }
            }
            0xff1b => d.anchor = None,
            _ => {
                if let Some(c) = ch {
                    let mut b = [0u8; 4];
                    d.insert_text(c.encode_utf8(&mut b).as_bytes(), Kind::Type);
                }
                return;
            }
        }
        if shift && matches!(ks, 0xff50..=0xff57) {
            self.reqs.push(Req::OwnPrimary);
        }
    }
    fn dlg_accept(&mut self, p: PathBuf) {
        let Some(dl) = self.dlg.take() else { return };
        if dl.hidden() != self.show_hidden {
            self.show_hidden = dl.hidden();
            self.save_conf();
        }
        if dl.save {
            self.doc().set_path(p.clone());
            if self.save(dl.close_after) {
                self.add_recent(&p);
            }
        } else {
            self.open_path(&p);
        }
    }

    fn draw(&mut self, f: &mut Font, mf: &mut Font, fb: &mut Fb, focused: bool) {
        let lay = self.layout(f, fb);
        let (w, h) = (fb.w, fb.h);
        fb.px.fill(BG);
        let mh = lay.menuh;
        // Bilah tab
        let labels: Vec<String> = self.docs.iter().map(|d| format!("{}{}", if d.modified() { "*" } else { "" }, d.name())).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut strip = Canvas::new(w, TABS_H);
        self.tabs.draw(&mut strip, &mut self.ui_fonts, Rect::new(0, 0, w, TABS_H), &labels, self.act);
        for (row, pixels) in strip.px.chunks_exact(strip.w as usize).enumerate() {
            let line = mh + row as i32;
            if line < h {
                let start = (line * w) as usize;
                fb.px[start..start + w as usize].copy_from_slice(&pixels[..w as usize]);
            }
        }
        // Area teks
        let d = &mut self.docs[self.act];
        d.clamp_top(lay.rows);
        let (top, top_sub) = (d.top, d.top_sub);
        let sel = d.sel();
        let cur_line = d.buf.line_of(d.cur);
        let lines = d.buf.line_count();
        let tx = lay.gutter + PAD;
        if self.show_ln {
            fb.rect(0, lay.tabh, lay.gutter, h - lay.tabh - lay.stath, GUT);
        }
        let brace = if sel.is_none() { d.brace_match() } else { None };
        let mut st = d.hl_state(top);
        let mut cursor_at = None;
        let mut r = 0;
        let mut l = top;
        while l < lines && r < lay.rows {
            let rows = d.rows(l);
            let skip = if l == top { top_sub.min(rows.len() - 1) } else { 0 };
            let y = lay.tabh + r as i32 * f.lh;
            let (ls, le) = (d.buf.line_start(l), d.buf.line_end(l));
            d.buf.slice_into(ls, le, &mut self.line);
            st = d.lang.line(&self.line, st, &mut self.toks);
            let shown = (rows.len() - skip).min(lay.rows - r);
            if l == cur_line && sel.is_none() && self.show_cur {
                fb.rect(tx - PAD, y, w - tx + PAD - SB, shown as i32 * f.lh, CURLINE);
            }
            if d.marked(l) {
                let mw = if self.show_ln { lay.gutter - 2 } else { 3 };
                fb.rect(0, y, mw, f.lh, MARK);
            }
            if self.show_ln && skip == 0 {
                let num = (l + 1).to_string();
                let nx = lay.gutter - 6 - num.len() as i32 * f.cw;
                f.text(fb, nx, y, &num, if l == cur_line { FG } else { DIM }, w);
            }
            // Seleksi sampai akhir baris
            if let Some((a, b)) = sel {
                if a <= le && b > le && le >= ls && rows.len() - skip <= lay.rows - r {
                    let c = d.view_pos(le).2 as i32 - d.left as i32;
                    let sx = tx + c.max(0) * f.cw;
                    fb.rect(sx, y + (shown - 1) as i32 * f.lh, f.cw / 2, f.lh, SELBG);
                }
            }
            if rtl::applies(&self.line) {
                let cursor = (l == cur_line).then(|| d.cur - ls);
                let line = rtl::Line::new(&self.line, mf, tx, w - SB, cursor);
                let toks = &self.toks;
                line.draw(
                    fb,
                    mf,
                    y,
                    f.lh,
                    |i| tok_color(toks[i]),
                    |i| sel.filter(|&(a, b)| ls + i >= a && ls + i < b).map(|_| SELBG),
                );
                if let Some(at) = cursor {
                    cursor_at = Some((line.cursor_x(at), y));
                }
                r += 1;
                l += 1;
                continue;
            }
            for k in skip..skip + shown {
            let y = lay.tabh + r as i32 * f.lh;
            let (from, to) = (rows[k] - ls, rows.get(k + 1).map_or(le, |&p| p) - ls);
            if l == cur_line && d.cur >= ls + from && (d.cur < ls + to || k + 1 == rows.len()) {
                let c = d.view_pos(d.cur).2 as i32 - d.left as i32;
                if c >= 0 {
                    cursor_at = Some((tx + c * f.cw, y));
                }
            }
            let mut col = 0usize;
            let mut i = from;
            let s = &self.line;
            let maxcol = d.left + lay.cols + 1;
            while i < to && col < maxcol {
                let b = s[i];
                let n = syntax::utf8_len(b).min(s.len() - i);
                let (ch, wcol) = if b == b'\t' {
                    (' ', d.tabw - col % d.tabw)
                } else {
                    let c = std::str::from_utf8(&s[i..i + n]).ok().and_then(|t| t.chars().next()).unwrap_or('\u{FFFD}');
                    (if (c as u32) < 0x20 || c == '\u{7f}' { '¿' } else { c }, 1)
                };
                if col + wcol > d.left {
                    let vx = tx + (col as i32 - d.left as i32) * f.cw;
                    let p = ls + i;
                    if let Some((a, bb)) = sel {
                        if p >= a && p < bb {
                            let x0 = vx.max(tx);
                            fb.rect(x0, y, vx + wcol as i32 * f.cw - x0, f.lh, SELBG);
                        }
                    }
                    if let Some((bp, bm)) = brace {
                        if p == bp || p == bm {
                            let ok = bm != usize::MAX;
                            fb.rect(vx, y, f.cw, f.lh, if ok { 0xc8f0c8 } else { 0xf8c0c0 });
                        }
                    }
                    if ch != ' ' && col >= d.left {
                        f.draw(fb, vx, y, ch, tok_color(self.toks[i]));
                    } else if self.show_ws && col >= d.left {
                        if b == b'\t' {
                            f.draw(fb, vx, y, '→', 0xc0c0c0);
                        } else if b == b' ' {
                            f.draw(fb, vx, y, '·', 0xc0c0c0);
                        }
                    }
                }
                col += wcol;
                i += n;
            }
            r += 1;
            }
            l += 1;
        }
        // Kursor
        let cl = d.buf.line_of(d.cur);
        if let Some((cx, y)) = cursor_at {
            if focused {
                fb.rect(cx, y, 2, f.lh, 0x000000);
            } else {
                fb.rect(cx, y, 1, f.lh, DIM);
            }
        }
        // Bilah gulir
        let ah = h - lay.tabh - lay.stath;
        fb.rect(w - SB, lay.tabh, SB, ah, 0xeeeeee);
        let (at, total) = d.scroll_extent();
        if total > lay.rows {
            let th = (ah as usize * lay.rows / total).max(16) as i32;
            let ty = lay.tabh + ((ah - th) as usize * at.min(total - lay.rows) / (total - lay.rows)) as i32;
            fb.rect(w - SB + 1, ty, SB - 2, th, 0xb0b0b0);
        }
        // Bilah status
        let by = h - lay.stath;
        fb.rect(0, by, w, lay.stath, BAR);
        fb.rect(0, by, w, 1, BORDER);
        let ty = by + 3;
        let selection = sel.map(|(a, b)| {
            let bytes = b - a;
            let lines = d.buf.line_of(b.saturating_sub(1)) - d.buf.line_of(a) + 1;
            format!("  Seleksi: {bytes} byte, {lines} baris")
        }).unwrap_or_default();
        let right = format!(
            "Br {}, Kl {}  {}  {}  UTF-8{}",
            cl + 1,
            d.col_of(d.cur) + 1,
            d.lang.name,
            if d.crlf { "CRLF" } else { "LF" },
            selection
        );
        let rw = mf.text_width(&right);
        mf.text_var(fb, w - rw - 8, ty, &right, 0x404040, rw + 2);
        let asking = self.asking();
        if let Some(p) = self.prompt.as_ref().filter(|_| !asking) {
            let label = match p.kind {
                PK::Find => "Cari",
                PK::Repl1 => "Ganti, cari",
                PK::Repl2 => "Ganti dengan: ",
                PK::ReplAsk => "Ganti ini? Enter/y=ya  n=lewati  a=semua  Esc=selesai",
                PK::Goto => "Ke baris atau baris:kolom: ",
                PK::AskClose(_) | PK::AskQuit | PK::AskCloseAll | PK::AskReload => "",
            };
            let mut label = label.to_string();
            if matches!(p.kind, PK::Find | PK::Repl1) {
                let on: Vec<&str> = [(self.opts.case, "Aa"), (self.opts.word, "kata"), (self.opts.regex, "regex")]
                    .iter().filter(|o| o.0).map(|o| o.1).collect();
                if !on.is_empty() {
                    label = format!("{label} [{}]", on.join(" "));
                }
                label.push_str(": ");
            }
            let lw = mf.text_var(fb, 8, ty, &label, ACCENT, w - rw - 24);
            let maxw = w - rw - 24 - lw;
            // Tampilkan ujung kanan teks bila terlalu panjang.
            let shown = mf.tail_fit(&p.text, maxw - 4);
            let sx = 8 + lw;
            if p.fresh && !shown.is_empty() {
                fb.rect(sx, ty, mf.text_width(shown), mf.lh, SELBG);
            }
            let used = mf.text_var(fb, sx, ty, shown, FG, maxw);
            if p.kind != PK::ReplAsk {
                fb.rect(sx + used, ty, 2, mf.lh, 0x000000);
            }
        } else {
            mf.text_var(fb, 8, ty, &self.msg, FG, w - rw - 24);
        }
        // Menu dan dialog di atas segalanya.
        self.menu.draw_bar(fb, mf);
        fb.rect(0, mh - 1, w, 1, BORDER);
        if let Some(dl) = self.dlg.as_mut() {
            dl.draw(fb, mf);
        }
        self.menu.draw_drop(fb, mf);
        if asking {
            if let Some(m) = self.msgbox.as_mut() {
                m.draw(fb, mf);
            }
        }
    }
}

const HELP: &str = "rpad — pintasan keyboard

Menu: F10 atau Alt+huruf bergaris bawah (Alt+B Berkas, Alt+S Sunting, Alt+C Cari,
Alt+T Tampilan, Alt+D Dokumen, Alt+H Bahasa, Alt+N Bantuan). Panah untuk memilih, Enter menjalankan.

Berkas
  Ctrl+N  baru              Ctrl+O  buka (dialog)       Ctrl+S  simpan
  Ctrl+Shift+S  simpan sebagai                          Ctrl+W  tutup tab
  Ctrl+Q  keluar            Ctrl+Tab / Ctrl+PgDn  tab berikut   Alt+1..9  tab ke-N
  Klik tengah pada tab = tutup tab

Dialog berkas
  Panah/PgUp/PgDn  pilih    Enter / klik ganda  buka folder atau berkas
  Backspace (nama kosong) / Alt+Atas  folder induk      Tab  lengkapi nama
  Ketik nama  langsung mencari di daftar                Ctrl+H  berkas tersembunyi

Sunting
  Ctrl+Z  batalkan          Ctrl+Y / Ctrl+Shift+Z  ulangi
  Ctrl+X/C/V  potong/salin/tempel (tanpa seleksi: seluruh baris)
  Ctrl+A  pilih semua       Ctrl+D  gandakan baris      Ctrl+K  hapus baris
  Ctrl+/  komentari baris   Tab / Shift+Tab  indentasi blok
  Ctrl+Shift+U / Ctrl+U  huruf besar / kecil
  Ctrl+Kiri/Kanan  per kata Ctrl+Backspace/Del  hapus per kata

Cari
  Ctrl+F  cari bertahap (huruf kecil semua = tidak peka huruf besar)
  F3 / Shift+F3  berikut / sebelumnya                   Ctrl+H  ganti
  Alt+P  peka huruf besar   Alt+K  kata utuh            Alt+R  ekspresi reguler
  Regex: pengganti boleh memakai $1, \\n, \\t
  Ctrl+G  ke baris atau baris:kolom  Ctrl+E  ke pasangan kurung
  Ctrl+F2  pasang/lepas penanda      F2 / Shift+F2  penanda berikut / sebelumnya

Dokumen
  Menu Dokumen: indentasi tab atau spasi, lebar 2/4/8, konversi indentasi, akhir baris LF/CRLF

Tampilan
  Ctrl+= / Ctrl+- / Ctrl+0  ukuran font                 menu Tampilan: nomor baris,
  spasi dan tab, sorot baris aktif, bungkus baris (tersimpan di ~/.config/rpad/rpad.conf)

Mouse
  Klik ganda / tiga kali  pilih kata / baris            Klik tengah  tempel PRIMARY
  Roda  gulir (Shift+roda: mendatar)                    Bilah kanan  seret untuk gulir
";

fn default_font_size() -> f32 {
    std::env::var("RPAD_FONT_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(13.0)
}

struct Keys {
    min: u8,
    per: usize,
    syms: Vec<u32>,
}
impl Keys {
    fn load(conn: &impl Connection) -> Result<Keys, Box<dyn std::error::Error>> {
        let (kmin, kmax) = (conn.setup().min_keycode, conn.setup().max_keycode);
        let km = conn.get_keyboard_mapping(kmin, kmax - kmin + 1)?.reply()?;
        Ok(Keys { min: kmin, per: km.keysyms_per_keycode as usize, syms: km.keysyms })
    }
    fn get(&self, code: u8, col: usize) -> u32 {
        if col >= self.per {
            return 0;
        }
        self.syms.get((code - self.min) as usize * self.per + col).copied().unwrap_or(0)
    }
    fn keysym(&self, code: u8, st: u16) -> u32 {
        let shift = st & 1 != 0;
        let lock = st & 2 != 0;
        let num = st & 0x10 != 0;
        let l3 = st & 0x80 != 0;
        let k1 = self.get(code, 1);
        if num && (0xff80..=0xffbd).contains(&k1) {
            return if shift { self.get(code, 0) } else { k1 };
        }
        // The second layout sits in columns 2 and 3. Shortcuts keep the letters of the first.
        let second = ruztpi_bidi::keys::group(st) > 0 && st & 0x0c == 0 && self.get(code, 2) != 0;
        let base = if second {
            2
        } else if l3 && self.get(code, 4) != 0 {
            4
        } else {
            0
        };
        let lo = self.get(code, base);
        let hi = self.get(code, base + 1);
        let mut ks = if shift && hi != 0 { hi } else { lo };
        if (shift && hi == 0) || (lock && !shift) {
            ks = upper(ks);
        }
        ks
    }
}
fn upper(ks: u32) -> u32 {
    match ks {
        0x61..=0x7a => ks - 32,
        0xe0..=0xfe if ks != 0xf7 => ks - 32,
        _ => ks,
    }
}
/// The byte that the pointer is on, `row` display rows below the top of the window.
fn point(d: &doc::Doc, row: isize, col: usize, font: &Font, x: i32, left: i32, right: i32) -> usize {
    let top = (d.top, d.top_sub);
    let (l, sub) = d.step(top, row);
    // Below the last row of the text.
    if row > 0 && d.step(top, row - 1) == (l, sub) {
        return d.buf.len();
    }
    let (start, mut line) = (d.buf.line_start(l), Vec::new());
    d.buf.slice_into(start, d.buf.line_end(l), &mut line);
    if !rtl::applies(&line) {
        return d.pos_in_row(l, sub, col);
    }
    let cursor = (d.buf.line_of(d.cur) == l).then(|| d.cur - start);
    start + rtl::Line::new(&line, font, left, right, cursor).hit(x)
}
fn ks_char(ks: u32) -> Option<char> {
    match ks {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(ks),
        0x0100_0000..=0x0110_ffff => char::from_u32(ks - 0x0100_0000),
        0xffb0..=0xffb9 => char::from_u32(ks - 0xffb0 + 0x30),
        0xffaa => Some('*'),
        0xffab => Some('+'),
        0xffad => Some('-'),
        0xffae => Some('.'),
        0xffaf => Some('/'),
        0xffbd => Some('='),
        0xff80 => Some(' '),
        0x20ac => Some('€'),
        _ => None,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("rpad {} — editor teks ringan\nPakai: rpad [-n] [BERKAS...]\nBerkas dibuka sebagai tab di jendela yang sudah ada; -n / --new-window memaksa jendela baru.\nVariabel: RPAD_FONT, RPAD_FONT_SIZE (13), RPAD_TAB (4), RPAD_SPACES=1", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("rpad {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let tabw = std::env::var("RPAD_TAB").ok().and_then(|s| s.parse().ok()).filter(|&n| (1..=16).contains(&n)).unwrap_or(4);
    let spaces = std::env::var("RPAD_SPACES").map(|v| v == "1").unwrap_or(false);
    let mut new_window = false;
    let mut files: Vec<PathBuf> = vec![];
    let mut options = true;
    for a in std::env::args_os().skip(1) {
        match a.to_str() {
            Some("-n" | "--new-window") if options => new_window = true,
            Some("--") if options => options = false,
            _ => files.push(a.into()),
        }
    }

    let (conn, sn) = x11rb::connect(None)?;

    // Without this the server leaves the number of the keyboard layout out of key events.

    let _ = x11rb::protocol::xkb::ConnectionExt::xkb_use_extension(&conn, 1, 0)?.reply();
    let screen = conn.setup().roots[sn].clone();
    let atoms = Atoms::new(&conn)?.reply()?;
    let depth = screen.root_depth;
    let mut out = Out::new(&conn, depth);
    let (win, gc) = (conn.generate_id()?, conn.generate_id()?);
    let (w0, h0) = (720u16, 480u16);
    conn.create_window(
        depth, win, screen.root, 0, 0, w0, h0, 0, WindowClass::INPUT_OUTPUT, 0,
        &CreateWindowAux::new().background_pixel(screen.white_pixel).bit_gravity(Gravity::NORTH_WEST).event_mask(
            EventMask::EXPOSURE | EventMask::KEY_PRESS | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE
                | EventMask::POINTER_MOTION | EventMask::STRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE | EventMask::FOCUS_CHANGE,
        ),
    )?;
    conn.create_gc(gc, win, &CreateGCAux::new())?;
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"rpad\0Rpad\0")?;
    conn.change_property32(PropMode::REPLACE, win, atoms.WM_PROTOCOLS, AtomEnum::ATOM, &[atoms.WM_DELETE_WINDOW])?;
    let net_wm_icon = conn.intern_atom(false, b"_NET_WM_ICON")?.reply()?.atom;
    conn.change_property32(PropMode::REPLACE, win, net_wm_icon, AtomEnum::CARDINAL, &ruztpi::net_wm_icon())?;
    let instance = single::Instance::new(&conn)?;
    if instance.hand_off(&conn, win, if new_window { &[] } else { &files })? {
        return Ok(());
    }
    conn.map_window(win)?;
    conn.flush()?;

    let mut keys = Keys::load(&conn)?;
    let mut fb = Fb::new(w0 as i32, h0 as i32);
    let mut app = App {
        docs: vec![Doc::new(tabw)], act: 0, prompt: None, msg: String::new(), clip: None, own_primary: false,
        last_find: String::new(), last_repl: String::new(), reqs: vec![], tabw, spaces, quit: false,
        tabs: Tabs::new(), ui_fonts: Fonts::load(), msgbox: None, line: vec![], toks: vec![], dlg: None, menu: Menu::new(), show_ln: true, show_ws: false,
        show_cur: true, wrap: false, opts: Opts::default(), show_hidden: false, recent: vec![], font_size: default_font_size(),
    };
    app.load_conf();
    if std::env::var_os("RPAD_TAB").is_some() {
        app.tabw = tabw;
    }
    if std::env::var_os("RPAD_SPACES").is_some() {
        app.spaces = spaces;
    }
    app.docs[0].tabw = app.tabw;
    if std::env::var_os("RPAD_FONT_SIZE").is_some() {
        app.font_size = default_font_size();
    }
    let mut font = Font::load(app.font_size);
    let mut menu_font = Font::load_menu(app.font_size);
    for f in &files {
        app.open_path(f);
    }
    if !files.is_empty() {
        app.act = 0;
    }
    let mut incoming: Vec<PathBuf> = vec![];

    let mut last_time = 0u32;
    let mut clicks: (u32, i32, i32, u8) = (0, 0, 0, 0);
    let mut drag_sb = false;
    let mut focused = true;
    let mut pending: Option<(Atom, Atom)> = None; // (seleksi, target)
    let mut incr_in: Option<Vec<u8>> = None;
    let mut incr_out: Vec<IncrOut> = vec![];
    let mut title = String::new();
    let timing = std::env::var_os("RPAD_TIMING").is_some();
    let mut stash: Option<Event> = None;
    macro_rules! handle_reqs {
        () => {
            // Permintaan ke X dari aksi aplikasi.
            for r in std::mem::take(&mut app.reqs) {
                match r {
                    Req::OwnClipboard => {
                        conn.set_selection_owner(win, atoms.CLIPBOARD, last_time)?;
                    }
                    Req::OwnPrimary => {
                        if app.docs[app.act].sel().is_some() {
                            conn.set_selection_owner(win, AtomEnum::PRIMARY.into(), last_time)?;
                            app.own_primary = true;
                        }
                    }
                    Req::Paste(a) => {
                        let sel = if a == 0 { atoms.CLIPBOARD } else { a };
                        let internal = if sel == atoms.CLIPBOARD { app.clip.clone() } else if app.own_primary { app.docs[app.act].sel_text() } else { None };
                        if let Some(t) = internal {
                            app.paste_bytes(t);
                            app.reveal(&font, &fb);
                        } else {
                            let _ = conn.delete_property(win, atoms.RPAD_SEL);
                            conn.convert_selection(win, sel, atoms.UTF8_STRING, atoms.RPAD_SEL, last_time)?;
                            pending = Some((sel, atoms.UTF8_STRING));
                        }
                    }
                }
            }
        };
    }

    loop {
        let mut redraw = false;
        let mut ev = Some(match stash.take() {
            Some(e) => e,
            None => conn.wait_for_event()?,
        });
        while let Some(e) = ev.take() {
            let lay = app.sync_view(&font, &fb);
            match e {
                Event::Expose(x) => {
                    if x.count == 0 {
                        fb.invalidate();
                        redraw = true;
                    }
                }
                Event::ConfigureNotify(c) => {
                    if (c.width as i32, c.height as i32) != (fb.w, fb.h) {
                        fb = Fb::new(c.width as i32, c.height as i32);
                        redraw = true;
                    }
                }
                Event::FocusIn(_) | Event::FocusOut(_) => {
                    focused = matches!(e, Event::FocusIn(_));
                    if focused {
                        instance.claim(&conn, win)?;
                    }
                    redraw = true;
                }
                Event::MappingNotify(_) => keys = Keys::load(&conn)?,
                Event::ClientMessage(m) if m.type_ == atoms.WM_PROTOCOLS && m.data.as_data32()[0] == atoms.WM_DELETE_WINDOW => {
                    app.try_quit();
                    redraw = true;
                }
                Event::KeyPress(k) => {
                    last_time = k.time;
                    let st = u16::from(k.state);
                    let ks = keys.keysym(k.detail, st);
                    let (shift, ctrl, alt) = (st & 1 != 0, st & 4 != 0, st & 8 != 0);
                    // Arabic, Cyrillic and Greek keys; a lam-alef key types two letters.
                    match ruztpi_bidi::keys::text(ks) {
                        Some(typed) => typed.chars().for_each(|c| app.key(ks, Some(c), shift, ctrl, alt, lay.rows)),
                        None => app.key(ks, ks_char(ks), shift, ctrl, alt, lay.rows),
                    }
                    // Ctrl+Atas/Bawah hanya menggulir, kursor tidak diikuti.
                    if app.prompt.is_some() || !(ctrl && matches!(ks, 0xff52 | 0xff54)) {
                        app.reveal(&font, &fb);
                    }
                    redraw = true;
                }
                Event::ButtonPress(b) => {
                    last_time = b.time;
                    let (x, y) = (b.event_x as i32, b.event_y as i32);
                    let shift = u16::from(b.state) & 1 != 0;
                    redraw = true;
                    if app.asking() {
                        if let (1, Some(m)) = (b.detail, app.msgbox.as_mut()) {
                            m.press(x, y);
                        }
                        continue;
                    }
                    if app.menu.open.is_some() {
                        if let Some(i) = app.menu.item_at(&font, x, y) {
                            let c = app.menu.items[i].cmd;
                            app.run(c, lay.rows);
                        } else if let (true, Some(t)) = (y < lay.menuh, app.menu.title_at(x)) {
                            if app.menu.open == Some(t) {
                                app.menu.close();
                            } else {
                                app.open_menu(t, false);
                            }
                        } else {
                            app.menu.close();
                        }
                        continue;
                    }
                    if let Some(dl) = app.dlg.as_mut() {
                        match dl.press(x, y, b.detail, b.time) {
                            Outcome::Stay => {}
                            Outcome::Cancel => app.dlg = None,
                            Outcome::Accept(p) => app.dlg_accept(p),
                        }
                        continue;
                    }
                    if y < lay.menuh {
                        if let (1, Some(t)) = (b.detail, app.menu.title_at(x)) {
                            app.prompt = None;
                            app.open_menu(t, false);
                        }
                        continue;
                    }
                    if y < lay.tabh {
                        if let Some(i) = app.tabs.at(x, y - lay.menuh) {
                            match b.detail {
                                1 => app.act = i,
                                2 => app.close_tab(i, false),
                                _ => {}
                            }
                        }
                        match b.detail {
                            4 => app.act = (app.act + app.docs.len() - 1) % app.docs.len(),
                            5 => app.act = (app.act + 1) % app.docs.len(),
                            _ => {}
                        }
                        continue;
                    }
                    if y >= fb.h - lay.stath {
                        continue;
                    }
                    // Tab aktif bisa baru saja berganti lewat klik.
                    app.sync_view(&font, &fb);
                    let d = &mut app.docs[app.act];
                    let hscroll = shift || matches!(b.detail, 6 | 7);
                    match b.detail {
                        4 | 6 if hscroll => d.left = d.left.saturating_sub(6),
                        5 | 7 if hscroll => d.left += 6,
                        4 => d.scroll(-3, lay.rows),
                        5 => d.scroll(3, lay.rows),
                        1 | 2 | 3 => {
                            if b.detail == 1 && x >= fb.w - SB {
                                drag_sb = true;
                                let ah = fb.h - lay.tabh - lay.stath;
                                let at = ((y - lay.tabh).max(0) as usize * d.scroll_extent().1) / ah.max(1) as usize;
                                d.seek(at.saturating_sub(lay.rows / 2), lay.rows);
                                continue;
                            }
                            let row = ((y - lay.tabh).max(0) / font.lh) as isize;
                            let col = d.left as i32 + (x - lay.gutter - PAD + font.cw / 2).max(0) / font.cw;
                            let p = point(d, row, col as usize, &menu_font, x, lay.gutter + PAD, fb.w - SB);
                            match b.detail {
                                1 => {
                                    let n = if b.time.wrapping_sub(clicks.0) < 400 && (x - clicks.1).abs() < 4 && (y - clicks.2).abs() < 4 { clicks.3 % 3 + 1 } else { 1 };
                                    clicks = (b.time, x, y, n);
                                    match n {
                                        2 => {
                                            let (a, z) = d.word_at(p);
                                            d.anchor = Some(a);
                                            d.cur = z;
                                        }
                                        3 => {
                                            let l = d.buf.line_of(p);
                                            d.anchor = Some(d.buf.line_start(l));
                                            d.cur = (d.buf.line_end(l) + 1).min(d.buf.len());
                                        }
                                        _ => d.goto(p, shift),
                                    }
                                    d.want_col = None;
                                }
                                2 => {
                                    app.prompt = None;
                                    let own = if app.own_primary { d.sel_text() } else { None };
                                    d.goto(p, false);
                                    match own {
                                        Some(t) => app.paste_bytes(t),
                                        None => app.reqs.push(Req::Paste(AtomEnum::PRIMARY.into())),
                                    }
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
                Event::MotionNotify(m) => {
                    // Ambil hanya gerakan terakhir.
                    let mut m = m;
                    while let Some(n) = conn.poll_for_event()? {
                        match n {
                            Event::MotionNotify(n) => m = n,
                            other => {
                                stash = Some(other);
                                break;
                            }
                        }
                    }
                    let (x, y) = (m.event_x as i32, m.event_y as i32);
                    if app.asking() {
                        continue;
                    }
                    if app.menu.open.is_some() {
                        let h = app.menu.item_at(&font, x, y);
                        if y < lay.menuh {
                            if let Some(t) = app.menu.title_at(x) {
                                if app.menu.open != Some(t) {
                                    app.open_menu(t, false);
                                    redraw = true;
                                }
                            }
                        } else if h != app.menu.hover {
                            app.menu.hover = h;
                            redraw = true;
                        }
                        continue;
                    }
                    if let Some(dl) = app.dlg.as_mut() {
                        dl.motion(x, y);
                        redraw = true;
                        continue;
                    }
                    if u16::from(m.state) & 0x100 == 0 {
                        continue;
                    }
                    let d = &mut app.docs[app.act];
                    if drag_sb {
                        let ah = fb.h - lay.tabh - lay.stath;
                        let at = ((y - lay.tabh).max(0) as usize * d.scroll_extent().1) / ah.max(1) as usize;
                        d.seek(at.saturating_sub(lay.rows / 2), lay.rows);
                        redraw = true;
                        continue;
                    }
                    if y < lay.tabh {
                        d.scroll(-1, lay.rows);
                    } else if y >= fb.h - lay.stath {
                        d.scroll(1, lay.rows);
                    }
                    let row = ((y - lay.tabh).max(0) / font.lh).min(lay.rows as i32 - 1) as isize;
                    if x < lay.gutter && d.left > 0 {
                        d.left -= 1;
                    }
                    let col = d.left as i32 + (x - lay.gutter - PAD + font.cw / 2).max(0) / font.cw;
                    let p = point(d, row, col as usize, &menu_font, x, lay.gutter + PAD, fb.w - SB);
                    if d.anchor.is_none() {
                        d.anchor = Some(d.cur);
                    }
                    d.cur = p;
                    redraw = true;
                }
                Event::ButtonRelease(b) => {
                    last_time = b.time;
                    drag_sb = false;
                    if app.asking() {
                        if b.detail == 1 {
                            let a = app.msgbox.as_mut().and_then(|m| m.release(b.event_x.into(), b.event_y.into()));
                            if let Some(a) = a {
                                app.answer(a);
                            }
                            redraw = true;
                        }
                        continue;
                    }
                    if let (1, Some(dl)) = (b.detail, app.dlg.as_mut()) {
                        match dl.release(b.event_x.into(), b.event_y.into()) {
                            Outcome::Stay => {}
                            Outcome::Cancel => app.dlg = None,
                            Outcome::Accept(p) => app.dlg_accept(p),
                        }
                        redraw = true;
                        continue;
                    }
                    if b.detail == 1 && app.docs[app.act].sel().is_some() {
                        app.reqs.push(Req::OwnPrimary);
                    }
                }
                Event::SelectionClear(c) => {
                    if c.selection == atoms.CLIPBOARD {
                        app.clip = None;
                    } else if c.selection == u32::from(AtomEnum::PRIMARY) {
                        app.own_primary = false;
                    }
                }
                Event::SelectionRequest(r) => {
                    let data: Option<Vec<u8>> = if r.selection == atoms.CLIPBOARD {
                        app.clip.clone()
                    } else if r.selection == u32::from(AtomEnum::PRIMARY) {
                        app.docs[app.act].sel_text()
                    } else {
                        None
                    };
                    let prop = if r.property == NONE { r.target } else { r.property };
                    let mut ok = false;
                    if let Some(data) = data {
                        if r.target == atoms.TARGETS {
                            let t = [atoms.TARGETS, atoms.UTF8_STRING, atoms.TEXT, AtomEnum::STRING.into(), atoms.TIMESTAMP];
                            conn.change_property32(PropMode::REPLACE, r.requestor, prop, AtomEnum::ATOM, &t)?;
                            ok = true;
                        } else if r.target == atoms.TIMESTAMP {
                            conn.change_property32(PropMode::REPLACE, r.requestor, prop, AtomEnum::INTEGER, &[last_time])?;
                            ok = true;
                        } else if r.target == atoms.UTF8_STRING || r.target == atoms.TEXT || r.target == u32::from(AtomEnum::STRING) {
                            let ty = if r.target == atoms.TEXT { atoms.UTF8_STRING } else { r.target };
                            let data = if r.target == u32::from(AtomEnum::STRING) {
                                // STRING = Latin-1.
                                String::from_utf8_lossy(&data).chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect()
                            } else {
                                data
                            };
                            if data.len() + 1024 > out.maxreq.min(256 * 1024) {
                                conn.change_window_attributes(r.requestor, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE))?;
                                conn.change_property32(PropMode::REPLACE, r.requestor, prop, atoms.INCR, &[data.len() as u32])?;
                                incr_out.retain(|t| !(t.win == r.requestor && t.prop == prop));
                                incr_out.push(IncrOut { win: r.requestor, prop, ty, data, off: 0 });
                            } else {
                                conn.change_property8(PropMode::REPLACE, r.requestor, prop, ty, &data)?;
                            }
                            ok = true;
                        }
                    }
                    let ev = SelectionNotifyEvent {
                        response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: r.time, requestor: r.requestor,
                        selection: r.selection, target: r.target, property: if ok { prop } else { NONE },
                    };
                    conn.send_event(false, r.requestor, EventMask::NO_EVENT, ev)?;
                    conn.flush()?;
                }
                Event::PropertyNotify(p) if p.window == win && p.atom == instance.prop => {
                    if p.state == Property::NEW_VALUE {
                        incoming.extend(instance.take(&conn, win)?);
                        single::raise(&conn, screen.root, win)?;
                    }
                }
                Event::PropertyNotify(p) => {
                    if p.window == win && p.atom == atoms.RPAD_SEL && p.state == Property::NEW_VALUE {
                        if let Some(buf) = incr_in.as_mut() {
                            let r = conn.get_property(true, win, atoms.RPAD_SEL, AtomEnum::ANY, 0, u32::MAX / 4)?.reply()?;
                            if r.value.is_empty() {
                                let data = incr_in.take().unwrap();
                                app.paste_bytes(data);
                                app.reveal(&font, &fb);
                                redraw = true;
                            } else {
                                buf.extend_from_slice(&r.value);
                            }
                        }
                    } else if p.state == Property::DELETE {
                        if let Some(i) = incr_out.iter().position(|t| t.win == p.window && t.prop == p.atom) {
                            let t = &mut incr_out[i];
                            let n = (t.data.len() - t.off).min(64 * 1024);
                            conn.change_property8(PropMode::REPLACE, t.win, t.prop, t.ty, &t.data[t.off..t.off + n])?;
                            t.off += n;
                            if n == 0 {
                                incr_out.remove(i);
                            }
                            conn.flush()?;
                        }
                    }
                }
                Event::SelectionNotify(s) if s.requestor == win => {
                    let Some((sel, target)) = pending.take() else { continue };
                    if s.property == NONE {
                        if target == atoms.UTF8_STRING {
                            conn.convert_selection(win, sel, AtomEnum::STRING.into(), atoms.RPAD_SEL, last_time)?;
                            conn.flush()?;
                            pending = Some((sel, AtomEnum::STRING.into()));
                        } else {
                            app.msg = "Papan klip kosong".into();
                            redraw = true;
                        }
                        continue;
                    }
                    let r = conn.get_property(true, win, atoms.RPAD_SEL, AtomEnum::ANY, 0, u32::MAX / 4)?.reply()?;
                    if r.type_ == atoms.INCR {
                        incr_in = Some(Vec::new());
                    } else {
                        let v = if r.type_ == u32::from(AtomEnum::STRING) { r.value.iter().map(|&b| b as char).collect::<String>().into_bytes() } else { r.value };
                        app.paste_bytes(v);
                        app.reveal(&font, &fb);
                        redraw = true;
                    }
                }
                _ => {}
            }
            handle_reqs!();
            if app.quit {
                return Ok(());
            }
            ev = match stash.take() {
                Some(e) => Some(e),
                None => conn.poll_for_event()?,
            };
        }
        // Berkas titipan ditunda selagi dialog, menu, atau pertanyaan ya/tidak terbuka,
        // supaya "Simpan" tidak berpindah ke berkas yang baru masuk.
        let asking = app.asking();
        if !incoming.is_empty() && app.dlg.is_none() && app.menu.open.is_none() && !asking {
            app.prompt = None;
            for f in std::mem::take(&mut incoming) {
                app.open_path(&f);
            }
            app.reveal(&font, &fb);
            redraw = true;
        }
        handle_reqs!();
        if app.quit {
            return Ok(());
        }
        if font.size != app.font_size {
            font.resize(app.font_size);
            menu_font.resize(app.font_size);
            redraw = true;
        }
        if redraw {
            let t0 = timing.then(std::time::Instant::now);
            app.draw(&mut font, &mut menu_font, &mut fb, focused);
            let d = &app.docs[app.act];
            let t = format!("{}{} - Ruztpi Text Editor", if d.modified() { "*" } else { "" }, d.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| d.name()));
            if t != title {
                conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, t.as_bytes())?;
                conn.change_property8(PropMode::REPLACE, win, atoms._NET_WM_NAME, atoms.UTF8_STRING, t.as_bytes())?;
                title = t;
            }
            out.present(&conn, win, gc, &mut fb)?;
            if let Some(t0) = t0 {
                eprintln!("rpad: bingkai {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }
}
