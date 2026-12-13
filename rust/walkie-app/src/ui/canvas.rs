// SPDX-License-Identifier: MIT
//! Software 2D canvas for the ARGB window buffer, in *design* units.
//!
//! The whole layout is written for a 1080-pixel-wide portrait screen and the
//! canvas scales it to whatever the phone reports, so one layout fits a Galaxy
//! S25 as well as a smaller display.

use crate::ui::font_data as fd;

/// Pack a colour the way `ANativeWindow` RGBA_8888 expects on little endian:
/// bytes R,G,B,A -> `0xAABBGGRR`.
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    0xff00_0000 | ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
}

pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let f = |sh: u32| {
        let x = ((a >> sh) & 0xff) as f32;
        let y = ((b >> sh) & 0xff) as f32;
        ((x + (y - x) * t) as u32 & 0xff) << sh
    };
    f(0) | f(8) | f(16) | 0xff00_0000
}

pub fn with_alpha(c: u32, a: f32) -> u32 {
    let a = (a.clamp(0.0, 1.0) * 255.0) as u32;
    (c & 0x00ff_ffff) | (a << 24)
}

pub struct Canvas<'a> {
    pub w: i32,
    pub h: i32,
    stride: i32,
    px: &'a mut [u32],
    /// device px per design px
    pub scale: f32,
}

impl<'a> Canvas<'a> {
    pub fn new(px: &'a mut [u32], w: i32, h: i32, stride: i32, scale: f32) -> Canvas<'a> {
        Canvas {
            w,
            h,
            stride,
            px,
            scale,
        }
    }

    /// Design width available (always 1080).
    pub fn dw(&self) -> f32 {
        1080.0
    }

    /// Design height for this screen.
    pub fn dh(&self) -> f32 {
        self.h as f32 / self.scale
    }

    #[inline]
    fn d(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    #[inline]
    pub fn clip_put(&mut self, x: i32, y: i32, color: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            let i = (y * self.stride + x) as usize;
            if i < self.px.len() {
                self.px[i] = 0xff00_0000 | (color & 0x00ff_ffff);
            }
        }
    }

    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, color: u32, a: u8) {
        if a == 0 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let i = (y * self.stride + x) as usize;
        if i >= self.px.len() {
            return;
        }
        if a == 255 {
            // the window buffer is opaque: never store a stray alpha byte
            self.px[i] = 0xff00_0000 | (color & 0x00ff_ffff);
            return;
        }
        let dst = self.px[i];
        let sa = a as u32 + 1;
        let inv = 256 - sa;
        let color = color & 0x00ff_ffff;
        let r = (((color & 0xff) * sa + (dst & 0xff) * inv) >> 8) & 0xff;
        let g = ((((color >> 8) & 0xff) * sa + ((dst >> 8) & 0xff) * inv) >> 8) & 0xff;
        let b = ((((color >> 16) & 0xff) * sa + ((dst >> 16) & 0xff) * inv) >> 8) & 0xff;
        self.px[i] = 0xff00_0000 | (b << 16) | (g << 8) | r;
    }

    pub fn fill(&mut self, color: u32) {
        for y in 0..self.h {
            let row = (y * self.stride) as usize;
            let end = (row + self.w as usize).min(self.px.len());
            if row < end {
                let opaque = 0xff00_0000 | (color & 0x00ff_ffff);
                for p in &mut self.px[row..end] {
                    *p = opaque;
                }
            }
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let x0 = self.d(x).max(0);
        let y0 = self.d(y).max(0);
        let x1 = self.d(x + w).min(self.w);
        let y1 = self.d(y + h).min(self.h);
        for yy in y0..y1 {
            let row = (yy * self.stride) as usize;
            for xx in x0..x1 {
                let i = row + xx as usize;
                if i < self.px.len() {
                    self.px[i] = 0xff00_0000 | (color & 0x00ff_ffff);
                }
            }
        }
    }

    /// Rounded rectangle with light anti-aliasing on the corners.
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        let s = self.scale;
        let r = r.min(w * 0.5).min(h * 0.5);
        let x0 = self.d(x);
        let y0 = self.d(y);
        let x1 = self.d(x + w);
        let y1 = self.d(y + h);
        let rr = (r * s).max(0.0);
        for yy in y0.max(0)..y1.min(self.h) {
            for xx in x0.max(0)..x1.min(self.w) {
                let px = xx as f32 + 0.5;
                let py = yy as f32 + 0.5;
                let dx = if px < x0 as f32 + rr {
                    x0 as f32 + rr - px
                } else if px > x1 as f32 - rr {
                    px - (x1 as f32 - rr)
                } else {
                    0.0
                };
                let dy = if py < y0 as f32 + rr {
                    y0 as f32 + rr - py
                } else if py > y1 as f32 - rr {
                    py - (y1 as f32 - rr)
                } else {
                    0.0
                };
                if dx > 0.0 && dy > 0.0 {
                    let dist = (dx * dx + dy * dy).sqrt();
                    if dist > rr + 0.7 {
                        continue;
                    }
                    let a = ((rr + 0.5 - dist) * 255.0).clamp(0.0, 255.0) as u8;
                    self.blend(xx, yy, color, a);
                } else if xx >= x0 && xx < x1 && yy >= y0 && yy < y1 {
                    self.blend(xx, yy, color, 255);
                }
            }
        }
    }

    /// Darken an area by `a` (0..1) — used for modal overlays.
    pub fn dim(&mut self, x: f32, y: f32, w: f32, h: f32, a: f32) {
        let x0 = self.d(x).max(0);
        let y0 = self.d(y).max(0);
        let x1 = self.d(x + w).min(self.w);
        let y1 = self.d(y + h).min(self.h);
        let keep = (1.0 - a.clamp(0.0, 1.0)) as u32;
        for yy in y0..y1 {
            let row = (yy * self.stride) as usize;
            for xx in x0..x1 {
                let i = row + xx as usize;
                if i < self.px.len() {
                    let p = self.px[i];
                    let r = ((p & 0xff) * keep) >> 8;
                    let g = (((p >> 8) & 0xff) * keep) >> 8;
                    let b = (((p >> 16) & 0xff) * keep) >> 8;
                    self.px[i] = 0xff00_0000 | (b << 16) | (g << 8) | r;
                }
            }
        }
    }

    pub fn hline(&mut self, x: f32, y: f32, w: f32, t: f32, color: u32) {
        self.rect(x, y, w, t, color);
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, color: u32) {
        let s = self.scale;
        let rr = r * s;
        let ccx = cx * s;
        let ccy = cy * s;
        let x0 = (ccx - rr).floor().max(0.0) as i32;
        let x1 = (ccx + rr).ceil().min(self.w as f32) as i32;
        let y0 = (ccy - rr).floor().max(0.0) as i32;
        let y1 = (ccy + rr).ceil().min(self.h as f32) as i32;
        for yy in y0..y1 {
            for xx in x0..x1 {
                let dx = xx as f32 + 0.5 - ccx;
                let dy = yy as f32 + 0.5 - ccy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist <= rr + 0.7 {
                    let a = ((rr + 0.5 - dist) * 255.0).clamp(0.0, 255.0) as u8;
                    self.blend(xx, yy, color, a);
                }
            }
        }
    }

    /// Circular arc, angles in radians measured from 12 o'clock, clockwise.
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, t: f32, a0: f32, a1: f32, color: u32) {
        let s = self.scale;
        let ccx = cx * s;
        let ccy = cy * s;
        let rr = (r * s).max(0.5);
        let th = (t * s).max(1.0);
        let lo = (rr - th * 0.5 - 1.0).max(0.0);
        let hi = rr + th * 0.5 + 1.0;
        let x0 = (ccx - hi).floor().max(0.0) as i32;
        let x1 = (ccx + hi).ceil().min(self.w as f32) as i32;
        let y0 = (ccy - hi).floor().max(0.0) as i32;
        let y1 = (ccy + hi).ceil().min(self.h as f32) as i32;
        let mut a0 = a0;
        let mut a1 = a1;
        while a0 < 0.0 {
            a0 += std::f32::consts::TAU;
            a1 += std::f32::consts::TAU;
        }
        for yy in y0..y1 {
            for xx in x0..x1 {
                let dx = xx as f32 + 0.5 - ccx;
                let dy = yy as f32 + 0.5 - ccy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < lo || dist > hi {
                    continue;
                }
                let mut ang = dx.atan2(-dy);
                if ang < 0.0 {
                    ang += std::f32::consts::TAU;
                }
                let mut a = ang;
                while a < a0 {
                    a += std::f32::consts::TAU;
                }
                if a > a1 {
                    continue;
                }
                let radial = (th * 0.5 + 0.7 - (dist - rr).abs()).clamp(0.0, 1.0);
                self.blend(xx, yy, color, (radial * 255.0) as u8);
            }
        }
    }

    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, t: f32, color: u32) {
        self.arc(cx, cy, r, t, 0.0, std::f32::consts::TAU, color);
    }

    pub fn measure(&self, size: f32, text: &str) -> f32 {
        text.chars().count() as f32 * fd::ADV * (size / fd::FONT_SIZE)
    }

    pub fn line_height(&self, size: f32) -> f32 {
        fd::LINE_H * (size / fd::FONT_SIZE)
    }

    /// Draw a string with the top-left of the line box at (x, y).
    pub fn text(&mut self, x: f32, y: f32, size: f32, color: u32, text: &str) -> f32 {
        let size_dev = size * self.scale;
        if size_dev < 5.0 {
            return 0.0;
        }
        let sc = size_dev / fd::FONT_SIZE;
        let adv = fd::ADV * sc;
        let mut pen = x * self.scale;
        let top = y * self.scale;
        let data = fd::ALPHA;
        for ch in text.chars() {
            let code = ch as u32;
            let g = if (32..127).contains(&code) {
                fd::GLYPHS[(code - fd::FIRST as u32) as usize]
            } else {
                fd::GLYPHS[(b'-' - fd::FIRST) as usize]
            };
            if g.w > 0 && g.h > 0 {
                let ox = pen + g.x as f32 * sc;
                let oy = top + g.y as f32 * sc;
                let dw = (g.w as f32 * sc).round().max(1.0) as i32;
                let dh = (g.h as f32 * sc).round().max(1.0) as i32;
                self.blit_glyph(
                    ox.round() as i32,
                    oy.round() as i32,
                    dw,
                    dh,
                    g.w as usize,
                    g.h as usize,
                    &data[g.off as usize..g.off as usize + g.w as usize * g.h as usize],
                    color,
                    sc,
                );
            }
            pen += adv;
        }
        (pen - x * self.scale) / self.scale
    }

    pub fn text_center(&mut self, cx: f32, y: f32, size: f32, color: u32, text: &str) {
        let w = self.measure(size, text);
        self.text(cx - w * 0.5, y, size, color, text);
    }

    pub fn text_right(&mut self, right: f32, y: f32, size: f32, color: u32, text: &str) {
        let w = self.measure(size, text);
        self.text(right - w, y, size, color, text);
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_glyph(
        &mut self,
        x: i32,
        y: i32,
        dw: i32,
        dh: i32,
        sw: usize,
        sh: usize,
        src: &[u8],
        color: u32,
        sc: f32,
    ) {
        let sx = sw as f32 / dw as f32;
        let sy = sh as f32 / dh as f32;
        let ss = if sc < 0.95 { 2 } else { 1 };
        let steps = (ss * ss) as f32;
        for j in 0..dh {
            let py = y + j;
            if py < 0 || py >= self.h {
                continue;
            }
            for i in 0..dw {
                let px = x + i;
                if px < 0 || px >= self.w {
                    continue;
                }
                let mut acc = 0.0;
                for oy in 0..ss {
                    for ox in 0..ss {
                        let u = (i as f32 + (ox as f32 + 0.5) / ss as f32) * sx - 0.5;
                        let v = (j as f32 + (oy as f32 + 0.5) / ss as f32) * sy - 0.5;
                        acc += sample(src, sw, sh, u, v);
                    }
                }
                let a = (acc / steps * 255.0).clamp(0.0, 255.0) as u8;
                if a > 2 {
                    self.blend(px, py, color, a);
                }
            }
        }
    }
}

#[inline]
fn sample(src: &[u8], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let p00 = src[y0 * w + x0] as f32;
    let p10 = src[y0 * w + x1] as f32;
    let p01 = src[y1 * w + x0] as f32;
    let p11 = src[y1 * w + x1] as f32;
    let a = p00 + (p10 - p00) * fx;
    let b = p01 + (p11 - p01) * fx;
    (a + (b - a) * fy) / 255.0
}

/// Blit a solid colour with per-pixel alpha (icons drawn in code).
pub fn vertical_meter(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, level: f32, color: u32) {
    c.round_rect(x, y, w, h, h * 0.5, rgb(30, 40, 50));
    let lvl = level.clamp(0.0, 1.0);
    if lvl > 0.01 {
        c.round_rect(x, y, (w * lvl).max(h), h, h * 0.5, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_packing_matches_rgba8888_memory() {
        // memory bytes: R G B A  ->  little endian u32 0xAABBGGRR
        assert_eq!(rgb(0xff, 0x00, 0x00), 0xff00_00ff);
        assert_eq!(rgb(0x00, 0xff, 0x00), 0xff00_ff00);
        assert_eq!(rgb(0x00, 0x00, 0xff), 0xffff_0000);
    }

    #[test]
    fn text_advances_and_stays_in_bounds() {
        let mut px = vec![0u32; 200 * 100];
        let mut c = Canvas::new(&mut px, 200, 100, 200, 1.0);
        c.fill(rgb(0, 0, 0));
        let w = c.text(0.0, 0.0, 40.0, rgb(255, 255, 255), "IP 1.2.3.4");
        assert!(w > 100.0, "width {w}");
        assert!(px.iter().any(|&p| p != rgb(0, 0, 0)), "nothing drawn");
    }

    #[test]
    fn rect_clips_at_edges() {
        let mut px = vec![0u32; 50 * 50];
        let mut c = Canvas::new(&mut px, 50, 50, 50, 1.0);
        c.rect(-20.0, -20.0, 40.0, 40.0, rgb(1, 2, 3));
        c.rect(45.0, 45.0, 100.0, 100.0, rgb(4, 5, 6));
        assert_eq!(px[0], rgb(1, 2, 3));
        assert_eq!(px[49 * 50 + 49], rgb(4, 5, 6));
    }
}
