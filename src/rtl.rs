//! Lines with Arabic (or other right-to-left) text. The rest of rpad is a grid of equal cells; such
//! a line is drawn with the proportional font, joined and in reading order, and a line that starts
//! in a right-to-left letter stands against the right edge.

use crate::gfx::{Fb, Font};
use ruztpi_bidi::{is_mark, is_needed, layout, Base};

struct Placed {
    ch: char,
    at: usize,
    rtl: bool,
    x: i32,
    w: i32,
}

pub struct Line {
    cells: Vec<Placed>,
    left: i32,
    width: i32,
    end: usize,
    /// The line runs right to left as a whole.
    pub right_to_left: bool,
}

/// Whether a line must be drawn this way.
pub fn applies(line: &[u8]) -> bool {
    std::str::from_utf8(line).is_ok_and(is_needed)
}

/// Whether the line runs right to left as a whole.
pub fn runs_right_to_left(line: &[u8]) -> bool {
    std::str::from_utf8(line).is_ok_and(starts_right_to_left)
}

fn starts_right_to_left(s: &str) -> bool {
    s.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}'))
}

impl Line {
    /// Place a line between `left` and `right`. `cursor` is the byte to keep in view, if it is on
    /// this line.
    pub fn new(line: &[u8], font: &Font, left: i32, right: i32, cursor: Option<usize>) -> Line {
        let s = std::str::from_utf8(line).unwrap_or("");
        let right_to_left = starts_right_to_left(s);
        let mut x = 0;
        let cells: Vec<Placed> = layout(s, Base::Auto)
            .into_iter()
            .map(|c| {
                let w = match c.ch {
                    '\t' => font.advance(' ') * 4,
                    ch if is_mark(ch) => 0,
                    ch => font.advance(ch),
                };
                x += w;
                Placed { ch: c.ch, at: c.at, rtl: c.rtl, x: x - w, w }
            })
            .collect();
        let mut l = Line { cells, left: 0, width: x, end: s.len(), right_to_left };
        l.left = if right_to_left { right - 2 - x } else { left };
        // A line wider than the window moves so that the cursor stays in view.
        if let Some(at) = cursor {
            let cx = l.cursor_x(at);
            if cx < left {
                l.left += left - cx;
            } else if cx > right - 2 {
                l.left -= cx - (right - 2);
            }
        }
        l
    }

    /// Where the cursor stands for byte `at`: before that letter in its own direction.
    pub fn cursor_x(&self, at: usize) -> i32 {
        if at < self.end {
            if let Some(c) = self.cells.iter().find(|c| c.at == at && c.w > 0) {
                return self.left + c.x + if c.rtl { c.w } else { 0 };
            }
        }
        // After the last letter, or inside a lam-alef shape: after the nearest letter before it.
        match self.cells.iter().filter(|c| c.at < at && c.w > 0).max_by_key(|c| c.at) {
            Some(c) => self.left + c.x + if c.rtl { 0 } else { c.w },
            None => self.left + if self.right_to_left { self.width } else { 0 },
        }
    }

    /// The byte a click at `x` points to.
    pub fn hit(&self, x: i32) -> usize {
        let mut best = (i32::MAX, self.end);
        let ends = self.cells.iter().filter(|c| c.w > 0).map(|c| c.at).chain([self.end]);
        for at in ends {
            let d = (self.cursor_x(at) - x).abs();
            if d < best.0 {
                best = (d, at);
            }
        }
        best.1
    }

    /// Draw the line at height `y`; `color` and `selected` take the byte of a letter.
    pub fn draw(&self, fb: &mut Fb, font: &mut Font, y: i32, lh: i32, color: impl Fn(usize) -> u32, selected: impl Fn(usize) -> Option<u32>) {
        let mut under = 0;
        for c in &self.cells {
            let x = self.left + c.x;
            if let Some(bg) = selected(c.at) {
                if c.w > 0 {
                    fb.rect(x, y, c.w, lh, bg);
                }
            }
            if is_mark(c.ch) {
                // Marks are centred on the letter before them.
                font.draw_over(fb, x - under, under, y, c.ch, color(c.at));
                continue;
            }
            under = c.w;
            if c.ch != '\t' && c.ch != ' ' {
                font.draw(fb, x, y, c.ch, color(c.at));
            }
        }
    }
}
