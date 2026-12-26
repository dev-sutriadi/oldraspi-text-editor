//! Framebuffer CPU, glif monospace (ab_glyph, parsing malas), dan pengiriman ke X11 (16/24/32 bpp).
use ab_glyph::{Font as _, FontVec, PxScale, ScaleFont};
use std::collections::HashMap;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

pub struct Fb {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    hashes: Vec<u64>,
}

impl Fb {
    pub fn new(w: i32, h: i32) -> Fb {
        Fb { w, h, px: vec![0xffffff; (w * h) as usize], hashes: vec![0; h as usize] }
    }
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let (x0, x1) = (x.max(0), (x + w).min(self.w));
        let (y0, y1) = (y.max(0), (y + h).min(self.h));
        if x1 <= x0 {
            return;
        }
        for yy in y0..y1 {
            let r = (yy * self.w) as usize;
            self.px[r + x0 as usize..r + x1 as usize].fill(c);
        }
    }
    /// Paksa pengiriman ulang seluruh layar (setelah Expose).
    pub fn invalidate(&mut self) {
        self.hashes.fill(0);
    }
}

pub struct Glyph {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    cov: Vec<u8>,
}

pub struct Font {
    font: FontVec,
    pub size: f32,
    pub cw: i32,
    pub lh: i32,
    asc: f32,
    cache: HashMap<char, Glyph>,
}

impl Font {
    pub fn load(size: f32) -> Font {
        let mut paths: Vec<String> = std::env::var("RPAD_FONT").ok().into_iter().collect();
        paths.extend(
            [
                "/usr/share/fonts/dejavu/DejaVuSansMono.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
                "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
                "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
                "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
            ]
            .map(String::from),
        );
        for p in &paths {
            if let Ok(b) = std::fs::read(p) {
                if let Ok(f) = FontVec::try_from_vec(b) {
                    let mut f = Font { font: f, size, cw: 8, lh: 16, asc: 12.0, cache: HashMap::new() };
                    f.resize(size);
                    return f;
                }
            }
        }
        eprintln!("rpad: font monospace tidak ditemukan (pasang font-dejavu, atau set RPAD_FONT=/jalur/font.ttf)");
        std::process::exit(1);
    }
    pub fn load_menu(size: f32) -> Font {
        let paths = [
            // Alpine Linux font-dejavu package path.
            "/usr/share/fonts/ttf-dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ];
        for p in paths {
            if let Ok(b) = std::fs::read(p) {
                if let Ok(font) = FontVec::try_from_vec(b) {
                    let mut f = Font { font, size, cw: 8, lh: 16, asc: 12.0, cache: HashMap::new() };
                    f.resize(size);
                    return f;
                }
            }
        }
        eprintln!("rpad: font proporsional DejaVu Sans tidak ditemukan (pasang font-dejavu)");
        std::process::exit(1);
    }
    pub fn resize(&mut self, size: f32) {
        self.size = size.clamp(7.0, 48.0);
        let s = self.font.as_scaled(PxScale::from(self.size));
        self.cw = s.h_advance(self.font.glyph_id('M')).round().max(1.0) as i32;
        self.asc = s.ascent();
        self.lh = (s.ascent() - s.descent() + s.line_gap()).ceil().max(self.size + 2.0) as i32;
        self.cache.clear();
        self.cache.shrink_to_fit();
    }
    fn glyph(&mut self, ch: char) -> &Glyph {
        let (font, size, asc) = (&self.font, self.size, self.asc);
        self.cache.entry(ch).or_insert_with(|| {
            let g = font.glyph_id(ch).with_scale_and_position(PxScale::from(size), ab_glyph::point(0.0, asc.round()));
            match font.outline_glyph(g) {
                Some(o) => {
                    let b = o.px_bounds();
                    let (w, h) = (b.width() as i32, b.height() as i32);
                    let mut cov = vec![0u8; (w * h).max(0) as usize];
                    o.draw(|x, y, c| {
                        let i = (y as i32 * w + x as i32) as usize;
                        if i < cov.len() {
                            cov[i] = (c.min(1.0) * 255.0) as u8;
                        }
                    });
                    Glyph { x: b.min.x as i32, y: b.min.y as i32, w, h, cov }
                }
                None => Glyph { x: 0, y: 0, w: 0, h: 0, cov: vec![] },
            }
        })
    }
    /// Gambar satu karakter di sel dengan pojok kiri-atas (x, y).
    pub fn draw(&mut self, fb: &mut Fb, x: i32, y: i32, ch: char, c: u32) {
        let g = self.glyph(ch);
        let (cr, cg, cb) = (c >> 16 & 255, c >> 8 & 255, c & 255);
        for row in 0..g.h {
            let py = y + g.y + row;
            if py < 0 || py >= fb.h {
                continue;
            }
            for col in 0..g.w {
                let px = x + g.x + col;
                if px < 0 || px >= fb.w {
                    continue;
                }
                let a = g.cov[(row * g.w + col) as usize] as u32;
                if a == 0 {
                    continue;
                }
                let d = &mut fb.px[(py * fb.w + px) as usize];
                if a == 255 {
                    *d = c;
                    continue;
                }
                let mix = |s: u32, t: u32| (s * a + t * (255 - a)) / 255;
                *d = mix(cr, *d >> 16 & 255) << 16 | mix(cg, *d >> 8 & 255) << 8 | mix(cb, *d & 255);
            }
        }
    }
    /// Lebar teks berdasarkan metrik glyph font proporsional.
    /// Draw a mark centred over the letter that starts at `x` and is `w` wide.
    pub fn draw_over(&mut self, fb: &mut Fb, x: i32, w: i32, y: i32, ch: char, c: u32) {
        let g = self.glyph(ch);
        let (gx, gw) = (g.x, g.w);
        self.draw(fb, x + (w - gw) / 2 - gx, y, ch, c);
    }
    pub fn advance(&self, ch: char) -> i32 {
        self.char_advance(ch)
    }
    fn char_advance(&self, ch: char) -> i32 {
        let scaled = self.font.as_scaled(PxScale::from(self.size));
        scaled.h_advance(self.font.glyph_id(ch)).ceil().max(1.0) as i32
    }
    pub fn text_width(&self, s: &str) -> i32 {
        s.chars().map(|ch| self.char_advance(ch)).sum()
    }
    /// Akhiran terpanjang dari `s` yang muat dalam lebar `maxw`.
    pub fn tail_fit<'a>(&self, s: &'a str, maxw: i32) -> &'a str {
        let mut w = 0;
        let mut start = s.len();
        for (i, ch) in s.char_indices().rev() {
            let cw = self.char_advance(ch);
            if w + cw > maxw {
                break;
            }
            w += cw;
            start = i;
        }
        &s[start..]
    }
    /// Teks proporsional satu baris, dipotong pada lebar maxw.
    pub fn text_var(&mut self, fb: &mut Fb, x: i32, y: i32, s: &str, c: u32, maxw: i32) -> i32 {
        let mut pen = 0;
        for ch in s.chars() {
            let advance = self.char_advance(ch);
            if pen + advance > maxw { break; }
            self.draw(fb, x + pen, y, ch, c);
            pen += advance;
        }
        pen
    }
    /// Teks satu baris (tanpa tab), dipotong pada lebar maxw. Mengembalikan lebar terpakai.
    pub fn text(&mut self, fb: &mut Fb, x: i32, y: i32, s: &str, c: u32, maxw: i32) -> i32 {
        let mut pen = 0;
        for ch in s.chars() {
            if pen + self.cw > maxw {
                break;
            }
            self.draw(fb, x + pen, y, ch, c);
            pen += self.cw;
        }
        pen
    }
}

pub struct Out {
    pub depth: u8,
    pub bpp: u8,
    pub maxreq: usize,
    msb: bool,
    buf: Vec<u8>,
}

impl Out {
    pub fn new(conn: &impl Connection, depth: u8) -> Out {
        let setup = conn.setup();
        let bpp = setup.pixmap_formats.iter().find(|f| f.depth == depth).map(|f| f.bits_per_pixel).unwrap_or(32);
        let msb = setup.image_byte_order == ImageOrder::MSB_FIRST;
        Out { depth, bpp, maxreq: conn.maximum_request_bytes(), msb, buf: Vec::new() }
    }
    /// Kirim hanya baris yang berubah sejak bingkai sebelumnya.
    pub fn present(&mut self, conn: &impl Connection, win: u32, gc: u32, fb: &mut Fb) -> Result<(), Box<dyn std::error::Error>> {
        let w = fb.w as usize;
        let bpp = if self.bpp == 16 { 2 } else { 4 };
        let rowb = w * bpp;
        let max_rows = (self.maxreq.saturating_sub(64) / rowb).max(1);
        let mut dirty = vec![false; fb.h as usize];
        for (y, d) in dirty.iter_mut().enumerate() {
            let mut h: u64 = 0xcbf29ce484222325;
            for &p in &fb.px[y * w..(y + 1) * w] {
                h = (h ^ p as u64).wrapping_mul(0x100000001b3);
            }
            h |= 1;
            if fb.hashes[y] != h {
                fb.hashes[y] = h;
                *d = true;
            }
        }
        let mut y = 0;
        let hgt = fb.h as usize;
        while y < hgt {
            if !dirty[y] {
                y += 1;
                continue;
            }
            let mut e = y;
            while e < hgt && dirty[e] && e - y < max_rows {
                e += 1;
            }
            self.buf.clear();
            self.buf.reserve((e - y) * rowb);
            for &p in &fb.px[y * w..e * w] {
                if bpp == 2 {
                    let v = ((p >> 8 & 0xf800) | (p >> 5 & 0x07e0) | (p >> 3 & 0x001f)) as u16;
                    self.buf.extend_from_slice(&if self.msb { v.to_be_bytes() } else { v.to_le_bytes() });
                } else {
                    self.buf.extend_from_slice(&if self.msb { p.to_be_bytes() } else { p.to_le_bytes() });
                }
            }
            conn.put_image(ImageFormat::Z_PIXMAP, win, gc, fb.w as u16, (e - y) as u16, 0, y as i16, 0, self.depth, &self.buf)?;
            y = e;
        }
        if self.buf.capacity() > 256 * 1024 {
            self.buf = Vec::new();
        }
        conn.flush()?;
        Ok(())
    }
}
