use markdawn_font::{FontFace, OutlineCmd};
use markdawn_style::Rgba;

use crate::vector_font::glyph_strokes;

pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u32, height: u32, bg: Rgba) -> Result<Self, String> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| "canvas size overflow".to_string())?;
        let mut pixels = vec![0u8; len];
        for px in pixels.chunks_exact_mut(4) {
            px[0] = bg.r;
            px[1] = bg.g;
            px[2] = bg.b;
            px[3] = 255;
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    #[inline]
    fn blend(&mut self, x: i32, y: i32, color: Rgba, cov: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let alpha = (f32::from(color.a) / 255.0) * cov.clamp(0.0, 1.0);
        if alpha <= 0.002 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let inv = 1.0 - alpha;
        self.pixels[idx] = (f32::from(color.r) * alpha + f32::from(self.pixels[idx]) * inv) as u8;
        self.pixels[idx + 1] =
            (f32::from(color.g) * alpha + f32::from(self.pixels[idx + 1]) * inv) as u8;
        self.pixels[idx + 2] =
            (f32::from(color.b) * alpha + f32::from(self.pixels[idx + 2]) * inv) as u8;
        self.pixels[idx + 3] = 255;
    }

    pub fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Rgba) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let radius = r.min(w * 0.5).min(h * 0.5).max(0.0);
        let x0 = ((x - 1.0).floor() as i32).max(0);
        let y0 = ((y - 1.0).floor() as i32).max(0);
        let x1 = ((x + w + 1.0).ceil() as i32).min(self.width as i32 - 1);
        let y1 = ((y + h + 1.0).ceil() as i32).min(self.height as i32 - 1);

        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let hw = w * 0.5 - radius;
        let hh = h * 0.5 - radius;

        for py in y0..=y1 {
            let dy = (py as f32 + 0.5 - cy).abs() - hh;
            for px in x0..=x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - hw;
                let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px, py, color, cov);
                }
            }
        }
    }

    pub fn stroke_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        stroke_w: f32,
        color: Rgba,
    ) {
        if w <= 0.0 || h <= 0.0 || stroke_w <= 0.0 {
            return;
        }
        let radius = r.min(w * 0.5).min(h * 0.5).max(0.0);
        let half = stroke_w * 0.5;
        let x0 = ((x - half - 1.0).floor() as i32).max(0);
        let y0 = ((y - half - 1.0).floor() as i32).max(0);
        let x1 = ((x + w + half + 1.0).ceil() as i32).min(self.width as i32 - 1);
        let y1 = ((y + h + half + 1.0).ceil() as i32).min(self.height as i32 - 1);

        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let hw = w * 0.5 - radius;
        let hh = h * 0.5 - radius;

        for py in y0..=y1 {
            let dy = (py as f32 + 0.5 - cy).abs() - hh;
            for px in x0..=x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - hw;
                let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
                let cov = (half + 0.5 - dist.abs()).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px, py, color, cov);
                }
            }
        }
    }

    pub fn draw_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: Rgba) {
        let half = (width * 0.5).max(0.5);
        let min_x = ((x1.min(x2) - half - 1.0).floor() as i32).max(0);
        let max_x = ((x1.max(x2) + half + 1.0).ceil() as i32).min(self.width as i32 - 1);
        let min_y = ((y1.min(y2) - half - 1.0).floor() as i32).max(0);
        let max_y = ((y1.max(y2) + half + 1.0).ceil() as i32).min(self.height as i32 - 1);

        let vx = x2 - x1;
        let vy = y2 - y1;
        let len_sq = vx * vx + vy * vy;

        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let pxf = px as f32 + 0.5;
                let pyf = py as f32 + 0.5;
                let dist = if len_sq <= 1e-6 {
                    (pxf - x1).hypot(pyf - y1)
                } else {
                    let t = (((pxf - x1) * vx + (pyf - y1) * vy) / len_sq).clamp(0.0, 1.0);
                    (pxf - (x1 + t * vx)).hypot(pyf - (y1 + t * vy))
                };
                let cov = (half + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px, py, color, cov);
                }
            }
        }
    }

    pub fn blit_rgba_bilinear(
        &mut self,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
        src: &[u8],
        sw: u32,
        sh: u32,
    ) {
        if dw <= 0.0 || dh <= 0.0 || sw == 0 || sh == 0 {
            return;
        }
        let x0 = (dx.floor() as i32).max(0);
        let y0 = (dy.floor() as i32).max(0);
        let x1 = ((dx + dw).ceil() as i32).min(self.width as i32 - 1);
        let y1 = ((dy + dh).ceil() as i32).min(self.height as i32 - 1);

        for py in y0..=y1 {
            let v = ((py as f32 + 0.5 - dy) / dh) * (sh as f32) - 0.5;
            let sy0 = (v.floor() as i32).clamp(0, sh as i32 - 1) as usize;
            let sy1 = (sy0 + 1).min(sh as usize - 1);
            let fy = (v - sy0 as f32).clamp(0.0, 1.0);

            for px in x0..=x1 {
                let u = ((px as f32 + 0.5 - dx) / dw) * (sw as f32) - 0.5;
                let sx0 = (u.floor() as i32).clamp(0, sw as i32 - 1) as usize;
                let sx1 = (sx0 + 1).min(sw as usize - 1);
                let fx = (u - sx0 as f32).clamp(0.0, 1.0);

                let i00 = (sy0 * sw as usize + sx0) * 4;
                let i10 = (sy0 * sw as usize + sx1) * 4;
                let i01 = (sy1 * sw as usize + sx0) * 4;
                let i11 = (sy1 * sw as usize + sx1) * 4;

                let sample = |ch: usize| -> u8 {
                    let a = f32::from(src[i00 + ch]) * (1.0 - fx) + f32::from(src[i10 + ch]) * fx;
                    let b = f32::from(src[i01 + ch]) * (1.0 - fx) + f32::from(src[i11 + ch]) * fx;
                    (a * (1.0 - fy) + b * fy).round().clamp(0.0, 255.0) as u8
                };

                let col = Rgba::rgba(sample(0), sample(1), sample(2), sample(3));
                self.blend(px, py, col, 1.0);
            }
        }
    }

    pub fn draw_text(
        &mut self,
        x: f32,
        baseline_y: f32,
        text: &str,
        face: &FontFace,
        size_px: f32,
        bold_fallback: bool,
        color: Rgba,
    ) {
        let mut cx = x;
        match face {
            FontFace::TrueType(ttf) => {
                let scale = size_px / f32::from(ttf.units_per_em);
                let mut prev_gid: Option<u16> = None;
                for ch in text.chars() {
                    let gid = ttf.glyph_index(ch);
                    if let Some(pg) = prev_gid {
                        cx += f32::from(ttf.kerning_units(pg, gid)) * scale;
                    }
                    let outline = ttf.glyph_outline(gid);
                    if !outline.is_empty() {
                        self.fill_ttf_outline(cx, baseline_y, scale, &outline, color);
                    } else if !ch.is_whitespace() {
                        let adv = f32::from(ttf.advance_units(gid)) * scale;
                        self.draw_stroke_glyph(cx, baseline_y, size_px, adv, ch, bold_fallback, color);
                    }
                    cx += f32::from(ttf.advance_units(gid)) * scale;
                    prev_gid = Some(gid);
                }
            }
            FontFace::Standard(_) => {
                for ch in text.chars() {
                    let adv = face.char_width_pt(ch, size_px);
                    if !ch.is_whitespace() {
                        self.draw_stroke_glyph(cx, baseline_y, size_px, adv, ch, bold_fallback, color);
                    }
                    cx += adv;
                }
            }
        }
    }

    fn draw_stroke_glyph(
        &mut self,
        x: f32,
        baseline_y: f32,
        size_px: f32,
        adv_px: f32,
        ch: char,
        bold: bool,
        color: Rgba,
    ) {
        let cmds = glyph_strokes(ch);
        if cmds.is_empty() {
            return;
        }
        let s = std::str::from_utf8(cmds).unwrap_or("");
        let gw = (adv_px * 0.85).max(size_px * 0.42);
        let gh = size_px * 0.88;
        let ox = x + (adv_px - gw) * 0.5;
        let oy = baseline_y - gh * 0.86;
        let sx = gw / 6.0;
        let sy = gh / 9.0;
        let stroke_w = (size_px * if bold { 0.115 } else { 0.085 }).max(0.85);

        for subpath in s.split('M').filter(|p| !p.trim().is_empty()) {
            let mut prev: Option<(f32, f32)> = None;
            for pt_str in subpath.split('L').map(str::trim) {
                let clean = pt_str.trim();
                let Some((xs, ys)) = clean.split_once(',') else {
                    continue;
                };
                let Ok(gx) = xs.trim().parse::<f32>() else {
                    continue;
                };
                let Ok(gy) = ys.trim().parse::<f32>() else {
                    continue;
                };
                let cur = (ox + gx * sx, oy + gy * sy);
                if let Some(p) = prev {
                    self.draw_line(p.0, p.1, cur.0, cur.1, stroke_w, color);
                }
                prev = Some(cur);
            }
        }
    }

    /// 4x vertical supersampled non-zero winding scanline rasterizer for TrueType outlines.
    fn fill_ttf_outline(
        &mut self,
        ox: f32,
        baseline_y: f32,
        scale: f32,
        cmds: &[OutlineCmd],
        color: Rgba,
    ) {
        let mut edges: Vec<(f32, f32, f32, f32, i32)> = Vec::new();
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        let mut cur = (0.0f32, 0.0f32);
        let mut start = (0.0f32, 0.0f32);

        let to_px = |gx: f32, gy: f32| -> (f32, f32) { (ox + gx * scale, baseline_y - gy * scale) };
        let mut push_edge = |p0: (f32, f32), p1: (f32, f32)| {
            if (p0.1 - p1.1).abs() < 1e-4 {
                return;
            }
            min_y = min_y.min(p0.1).min(p1.1);
            max_y = max_y.max(p0.1).max(p1.1);
            if p0.1 < p1.1 {
                edges.push((p0.0, p0.1, p1.0, p1.1, 1));
            } else {
                edges.push((p1.0, p1.1, p0.0, p0.1, -1));
            }
        };

        for &cmd in cmds {
            match cmd {
                OutlineCmd::MoveTo(x, y) => {
                    let p = to_px(x, y);
                    cur = p;
                    start = p;
                }
                OutlineCmd::LineTo(x, y) => {
                    let p = to_px(x, y);
                    push_edge(cur, p);
                    cur = p;
                }
                OutlineCmd::QuadTo(cx, cy, x, y) => {
                    let c = to_px(cx, cy);
                    let p = to_px(x, y);
                    let steps = 6usize;
                    let mut prev = cur;
                    for s in 1..=steps {
                        let t = s as f32 / steps as f32;
                        let u = 1.0 - t;
                        let qx = u * u * cur.0 + 2.0 * u * t * c.0 + t * t * p.0;
                        let qy = u * u * cur.1 + 2.0 * u * t * c.1 + t * t * p.1;
                        push_edge(prev, (qx, qy));
                        prev = (qx, qy);
                    }
                    cur = p;
                }
                OutlineCmd::Close => {
                    push_edge(cur, start);
                    cur = start;
                }
            }
        }
        if edges.is_empty() {
            return;
        }

        let y0 = (min_y.floor() as i32).max(0);
        let y1 = (max_y.ceil() as i32).min(self.height as i32 - 1);
        let mut crossings: Vec<(f32, i32)> = Vec::new();
        let mut row_cov: Vec<(i32, f32)> = Vec::new();

        for py in y0..=y1 {
            row_cov.clear();
            for sub in 0..4 {
                let sy = py as f32 + (sub as f32 + 0.5) * 0.25;
                crossings.clear();
                for &(ex0, ey0, ex1, ey1, dir) in &edges {
                    if sy >= ey0 && sy < ey1 {
                        let t = (sy - ey0) / (ey1 - ey0);
                        crossings.push((ex0 + t * (ex1 - ex0), dir));
                    }
                }
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));

                let mut winding = 0i32;
                let mut prev_x = 0.0f32;
                for &(cx, dir) in &crossings {
                    if winding != 0 && cx > prev_x {
                        let px_start = (prev_x.floor() as i32).max(0);
                        let px_end = (cx.ceil() as i32).min(self.width as i32 - 1);
                        for px in px_start..=px_end {
                            let overlap = ((px as f32 + 1.0).min(cx) - (px as f32).max(prev_x))
                                .clamp(0.0, 1.0)
                                * 0.25;
                            if overlap > 0.0 {
                                if let Some(entry) = row_cov.iter_mut().find(|(x, _)| *x == px) {
                                    entry.1 += overlap;
                                } else {
                                    row_cov.push((px, overlap));
                                }
                            }
                        }
                    }
                    winding += dir;
                    prev_x = cx;
                }
            }
            for &(px, cov) in &row_cov {
                self.blend(px, py, color, cov);
            }
        }
    }
}
