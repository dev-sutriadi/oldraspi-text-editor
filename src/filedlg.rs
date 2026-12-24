//! Dialog buka/simpan bersama Ruztpi (`ruztpi-dialog`), digambar di tengah jendela editor.
use crate::gfx::{Fb, Font};
use ruztpi_dialog::{FileDialog, Outcome, HEIGHT, WIDTH};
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

    pub fn key(&mut self, ks: u32, ctrl: bool) -> Outcome {
        self.inner.key(ks, ctrl)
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
        let x = ((fb.w - WIDTH) / 2).max(0);
        let y = ((fb.h - HEIGHT - TITLE) / 2).max(0);
        self.at = (x, y + TITLE);
        // Bayangan, bingkai, dan bilah judul
        fb.rect(x + 4, y + 4, WIDTH, HEIGHT + TITLE, 0x73866b);
        fb.rect(x - 1, y - 1, WIDTH + 2, HEIGHT + TITLE + 2, 0x000000);
        fb.rect(x, y, WIDTH, TITLE, 0x296931);
        f.text_var(fb, x + 8, y + (TITLE - f.lh) / 2, self.inner.title(), 0xffffff, WIDTH - 16);
        for (row, pixels) in self.inner.render().chunks_exact(WIDTH as usize).enumerate() {
            let line = y + TITLE + row as i32;
            if line >= fb.h {
                break;
            }
            let start = (line * fb.w + x) as usize;
            let width = (fb.w - x).clamp(0, WIDTH) as usize;
            fb.px[start..start + width].copy_from_slice(&pixels[..width]);
        }
    }
}
