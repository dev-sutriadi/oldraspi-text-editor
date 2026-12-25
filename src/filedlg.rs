//! Dialog bersama Ruztpi (`ruztpi-dialog`) - buka/simpan dan pertanyaan - digambar di tengah
//! jendela editor.
use crate::gfx::{Fb, Font};
use ruztpi_dialog::{Answer, FileDialog, MessageBox, Outcome, HEIGHT, WIDTH};
use std::path::{Path, PathBuf};

/// Tinggi bilah judul di atas dialog.
const TITLE: i32 = 20;

pub struct FileDlg {
    pub save: bool,
    pub close_after: bool,
    inner: FileDialog,
    /// Pojok kiri atas isi dialog di jendela, diatur saat digambar.
    at: (i32, i32),
    /// Klik terakhir (waktu, x, y) untuk mengenali klik ganda.
    last: (u32, i32, i32),
}

impl FileDlg {
    pub fn new(save: bool, dir: PathBuf, name: String, hidden: bool, current: Option<&Path>) -> FileDlg {
        let inner = if save { FileDialog::save(dir, &name) } else { FileDialog::open(dir) };
        FileDlg {
            save,
            close_after: false,
            inner: inner.show_hidden(hidden).current(current),
            at: (0, 0),
            last: (0, -100, -100),
        }
    }

    pub fn hidden(&self) -> bool {
        self.inner.hidden_shown()
    }

    pub fn key(&mut self, ks: u32, ctrl: bool, shift: bool) -> Outcome {
        self.inner.key_with(ks, ctrl, shift)
    }

    pub fn press(&mut self, x: i32, y: i32, button: u8, time: u32) -> Outcome {
        match button {
            1 => {
                let double = time.wrapping_sub(self.last.0) < 400 && (x - self.last.1).abs() < 4 && (y - self.last.2).abs() < 4;
                self.last = if double { (0, -100, -100) } else { (time, x, y) };
                return self.inner.press(x - self.at.0, y - self.at.1, double);
            }
            4 | 5 => self.inner.wheel(button == 5),
            _ => {}
        }
        Outcome::Stay
    }

    pub fn motion(&mut self, x: i32, y: i32) {
        self.inner.motion(x - self.at.0, y - self.at.1);
    }

    pub fn release(&mut self, x: i32, y: i32) -> Outcome {
        self.inner.release(x - self.at.0, y - self.at.1)
    }

    pub fn draw(&mut self, fb: &mut Fb, f: &mut Font) {
        let title = self.inner.title().to_string();
        self.at = frame(fb, f, &title, (WIDTH, HEIGHT), self.inner.render());
    }
}

/// Bingkai, bayangan, dan bilah judul di tengah jendela. Mengembalikan pojok kiri atas isinya.
fn frame(fb: &mut Fb, f: &mut Font, title: &str, (w, h): (i32, i32), pixels: &[u32]) -> (i32, i32) {
    let x = ((fb.w - w) / 2).max(0);
    let y = ((fb.h - h - TITLE) / 2).max(0);
    fb.rect(x + 4, y + 4, w, h + TITLE, 0x73866b);
    fb.rect(x - 1, y - 1, w + 2, h + TITLE + 2, 0x000000);
    fb.rect(x, y, w, TITLE, 0x296931);
    f.text_var(fb, x + 8, y + (TITLE - f.lh) / 2, title, 0xffffff, w - 16);
    for (row, pixels) in pixels.chunks_exact(w as usize).enumerate() {
        let line = y + TITLE + row as i32;
        if line >= fb.h {
            break;
        }
        let start = (line * fb.w + x) as usize;
        let width = (fb.w - x).clamp(0, w) as usize;
        fb.px[start..start + width].copy_from_slice(&pixels[..width]);
    }
    (x, y + TITLE)
}

/// Pertanyaan modal dengan tombol.
pub struct MsgDlg {
    inner: MessageBox,
    at: (i32, i32),
}

impl MsgDlg {
    pub fn new(inner: MessageBox) -> MsgDlg {
        MsgDlg { inner, at: (0, 0) }
    }

    pub fn key(&self, ks: u32) -> Option<Answer> {
        self.inner.key(ks)
    }

    pub fn press(&mut self, x: i32, y: i32) {
        self.inner.press(x - self.at.0, y - self.at.1);
    }

    pub fn release(&mut self, x: i32, y: i32) -> Option<Answer> {
        self.inner.release(x - self.at.0, y - self.at.1)
    }

    pub fn draw(&mut self, fb: &mut Fb, f: &mut Font) {
        let size = self.inner.size();
        // Judul disalin dulu karena render meminjam kotaknya.
        let title = self.inner.title().to_string();
        self.at = frame(fb, f, &title, size, self.inner.render());
    }
}
