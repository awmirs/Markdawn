use markdawn_font::{FontFace, OutlineCmd};
use markdawn_layout::{FillRule, LineCap, LineJoin, Paint, PathCmd};
use markdawn_style::Rgba;

use crate::vector_font::glyph_strokes;

#[derive(Clone)]
enum ClipRegion {
    Rect { x0: i32, y0: i32, x1: i32, y1: i32 },
    Mask { x0: i32, y0: i32, w: i32, h: i32, alpha: Vec<u8> },
}

impl ClipRegion {
    fn cov_at(&self, x: i32, y: i32) -> f32 {
        match self {
            Self::Rect { x0, y0, x1, y1 } => {
                if x >= *x0 && x <= *x1 && y >= *y0 && y <= *y1 {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Mask { x0, y0, w, h, alpha } => {
                if x < *x0 || y < *y0 || x >= *x0 + *w || y >= *y0 + *h {
                    return 0.0;
                }
                let idx = ((y - *y0) * *w + (x - *x0)) as usize;
                f32::from(alpha[idx]) / 255.0
            }
        }
    }
}

pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    clip_stack: Vec<ClipRegion>,
}

impl Canvas {
    pub fn new(width: u32, height: u32, bg: Rgba) -> Result<Self, String> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| "canvas size overflow".to_string())?;
        let mut pixels = vec![0u8; len];
        for px in pixels.as_chunks_mut::<4>().0 {
            px[0] = bg.r;
            px[1] = bg.g;
            px[2] = bg.b;
            px[3] = 255;
        }
        Ok(Self {
            width,
            height,
            pixels,
            clip_stack: Vec::new(),
        })
    }

    #[inline]
    fn blend(&mut self, x: i32, y: i32, color: Rgba, cov: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let mut clip_cov = 1.0f32;
        if let Some(clip) = self.clip_stack.last() {
            clip_cov = clip.cov_at(x, y);
            if clip_cov <= 0.002 {
                return;
            }
        }
        let alpha = (f32::from(color.a) / 255.0) * cov.clamp(0.0, 1.0) * clip_cov;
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
        self.draw_transformed_text(
            x,
            baseline_y,
            [1.0, 0.0, 0.0, 1.0],
            text,
            face,
            size_px,
            bold_fallback,
            color,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_transformed_text(
        &mut self,
        x: f32,
        baseline_y: f32,
        linear: [f32; 4],
        text: &str,
        face: &FontFace,
        size_px: f32,
        bold_fallback: bool,
        color: Rgba,
    ) {
        let mut advance_x = 0.0f32;
        match face {
            FontFace::TrueType(ttf) => {
                let scale = size_px / f32::from(ttf.units_per_em);
                let mut prev_gid: Option<u16> = None;
                for ch in text.chars() {
                    let gid = ttf.glyph_index(ch);
                    if let Some(pg) = prev_gid {
                        advance_x += f32::from(ttf.kerning_units(pg, gid)) * scale;
                    }
                    let gx = x + linear[0] * advance_x;
                    let gy = baseline_y + linear[1] * advance_x;
                    let outline = ttf.glyph_outline(gid);
                    if !outline.is_empty() {
                        self.fill_ttf_outline(gx, gy, linear, scale, &outline, color);
                    } else if !ch.is_whitespace() {
                        let adv = f32::from(ttf.advance_units(gid)) * scale;
                        self.draw_stroke_glyph(gx, gy, size_px, adv, ch, bold_fallback, color);
                    }
                    advance_x += f32::from(ttf.advance_units(gid)) * scale;
                    prev_gid = Some(gid);
                }
            }
            FontFace::Standard(_) => {
                for ch in text.chars() {
                    let adv = face.char_width_pt(ch, size_px);
                    let gx = x + linear[0] * advance_x;
                    let gy = baseline_y + linear[1] * advance_x;
                    if !ch.is_whitespace() {
                        self.draw_stroke_glyph(gx, gy, size_px, adv, ch, bold_fallback, color);
                    }
                    advance_x += adv;
                }
            }
        }
    }

    pub fn push_clip(&mut self, cmds: &[PathCmd], rule: FillRule) {
        if let Some((x0, y0, x1, y1)) = detect_axis_rect(cmds) {
            let rx0 = (x0.floor() as i32).max(0);
            let ry0 = (y0.floor() as i32).max(0);
            let rx1 = (x1.ceil() as i32 - 1).min(self.width as i32 - 1);
            let ry1 = (y1.ceil() as i32 - 1).min(self.height as i32 - 1);
            if let Some(parent) = self.clip_stack.last() {
                match parent {
                    ClipRegion::Rect {
                        x0: px0,
                        y0: py0,
                        x1: px1,
                        y1: py1,
                    } => {
                        self.clip_stack.push(ClipRegion::Rect {
                            x0: rx0.max(*px0),
                            y0: ry0.max(*py0),
                            x1: rx1.min(*px1),
                            y1: ry1.min(*py1),
                        });
                        return;
                    }
                    ClipRegion::Mask { .. } => {}
                }
            } else {
                self.clip_stack.push(ClipRegion::Rect {
                    x0: rx0,
                    y0: ry0,
                    x1: rx1,
                    y1: ry1,
                });
                return;
            }
        }

        let (edges, min_x, min_y, max_x, max_y) = build_edges_from_cmds(cmds);
        if edges.is_empty() {
            self.clip_stack.push(ClipRegion::Rect {
                x0: 1,
                y0: 1,
                x1: 0,
                y1: 0,
            });
            return;
        }
        let x0 = (min_x.floor() as i32).max(0);
        let y0 = (min_y.floor() as i32).max(0);
        let x1 = (max_x.ceil() as i32).min(self.width as i32 - 1);
        let y1 = (max_y.ceil() as i32).min(self.height as i32 - 1);
        let w = (x1 - x0 + 1).max(0);
        let h = (y1 - y0 + 1).max(0);
        if w == 0 || h == 0 {
            self.clip_stack.push(ClipRegion::Rect {
                x0: 1,
                y0: 1,
                x1: 0,
                y1: 0,
            });
            return;
        }
        let mut alpha = vec![0u8; (w as usize) * (h as usize)];
        rasterize_edges_mask(&edges, rule, x0, y0, w, h, &mut alpha);
        if let Some(parent) = self.clip_stack.last() {
            for dy in 0..h {
                for dx in 0..w {
                    let idx = (dy * w + dx) as usize;
                    let pc = parent.cov_at(x0 + dx, y0 + dy);
                    alpha[idx] = (f32::from(alpha[idx]) * pc).round() as u8;
                }
            }
        }
        self.clip_stack.push(ClipRegion::Mask { x0, y0, w, h, alpha });
    }

    pub fn pop_clip(&mut self) {
        self.clip_stack.pop();
    }

    pub fn fill_path(&mut self, cmds: &[PathCmd], rule: FillRule, paint: &Paint) {
        let (edges, min_x, min_y, max_x, max_y) = build_edges_from_cmds(cmds);
        if edges.is_empty() {
            return;
        }
        let x0 = (min_x.floor() as i32).max(0);
        let y0 = (min_y.floor() as i32).max(0);
        let x1 = (max_x.ceil() as i32).min(self.width as i32 - 1);
        let y1 = (max_y.ceil() as i32).min(self.height as i32 - 1);
        if x1 < x0 || y1 < y0 {
            return;
        }
        let rw = (x1 - x0 + 1) as usize;
        let mut row_cov = vec![0.0f32; rw];
        let mut crossings: Vec<(f32, i32)> = Vec::new();

        for py in y0..=y1 {
            row_cov.fill(0.0);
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
                    let inside = match rule {
                        FillRule::NonZero => winding != 0,
                        FillRule::EvenOdd => (winding & 1) != 0,
                    };
                    if inside && cx > prev_x {
                        let px_start = (prev_x.floor() as i32).max(x0);
                        let px_end = (cx.ceil() as i32).min(x1);
                        for px in px_start..=px_end {
                            let overlap = ((px as f32 + 1.0).min(cx) - (px as f32).max(prev_x))
                                .clamp(0.0, 1.0)
                                * 0.25;
                            if overlap > 0.0 {
                                row_cov[(px - x0) as usize] += overlap;
                            }
                        }
                    }
                    winding += dir;
                    prev_x = cx;
                }
            }
            for (dx, &cov) in row_cov.iter().enumerate() {
                if cov > 0.002 {
                    let px = x0 + dx as i32;
                    let col = paint.sample_at(px as f32 + 0.5, py as f32 + 0.5);
                    self.blend(px, py, col, cov);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stroke_path(
        &mut self,
        cmds: &[PathCmd],
        paint: &Paint,
        width: f32,
        cap: LineCap,
        join: LineJoin,
        miter_limit: f32,
        dash_array: &[f32],
        dash_offset: f32,
    ) {
        if width <= 0.0 || cmds.is_empty() {
            return;
        }
        let polylines = flatten_polylines(cmds);
        if polylines.is_empty() {
            return;
        }

        let stroked_polylines: Vec<(Vec<(f32, f32)>, bool)> = if dash_array.is_empty() {
            polylines
        } else {
            let mut out = Vec::new();
            for (pts, closed) in polylines {
                out.extend(dash_polyline(&pts, closed, dash_array, dash_offset));
            }
            out
        };
        if stroked_polylines.is_empty() {
            return;
        }

        let half = (width * 0.5).max(0.35);
        let pad = half * miter_limit.clamp(1.0, 4.0) + 2.0;
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        for (pts, _) in &stroked_polylines {
            for &(px, py) in pts {
                min_x = min_x.min(px - pad);
                min_y = min_y.min(py - pad);
                max_x = max_x.max(px + pad);
                max_y = max_y.max(py + pad);
            }
        }
        let bx0 = (min_x.floor() as i32).max(0);
        let by0 = (min_y.floor() as i32).max(0);
        let bx1 = (max_x.ceil() as i32).min(self.width as i32 - 1);
        let by1 = (max_y.ceil() as i32).min(self.height as i32 - 1);
        if bx1 < bx0 || by1 < by0 {
            return;
        }
        let bw = (bx1 - bx0 + 1) as usize;
        let bh = (by1 - by0 + 1) as usize;
        let mut cov_buf = vec![0.0f32; bw * bh];

        for (pts, closed) in &stroked_polylines {
            if pts.len() < 2 {
                if pts.len() == 1 && matches!(cap, LineCap::Round | LineCap::Square) {
                    stamp_disc_cov(&mut cov_buf, bx0, by0, bw, bh, pts[0], half);
                }
                continue;
            }
            let seg_count = if *closed { pts.len() } else { pts.len() - 1 };
            for i in 0..seg_count {
                let p0 = pts[i];
                let p1 = pts[(i + 1) % pts.len()];
                let ext0 = if !*closed && i == 0 && cap == LineCap::Square {
                    half
                } else {
                    0.0
                };
                let ext1 = if !*closed && i + 1 == seg_count && cap == LineCap::Square {
                    half
                } else {
                    0.0
                };
                stamp_oriented_seg_cov(&mut cov_buf, bx0, by0, bw, bh, p0, p1, half, ext0, ext1);
            }
            if !*closed && cap == LineCap::Round {
                stamp_disc_cov(&mut cov_buf, bx0, by0, bw, bh, pts[0], half);
                stamp_disc_cov(&mut cov_buf, bx0, by0, bw, bh, *pts.last().unwrap(), half);
            }
            let join_start = if *closed { 0 } else { 1 };
            let join_end = if *closed { pts.len() } else { pts.len() - 1 };
            for j in join_start..join_end {
                let p_prev = pts[(j + pts.len() - 1) % pts.len()];
                let p_cur = pts[j];
                let p_next = pts[(j + 1) % pts.len()];
                stamp_join_cov(
                    &mut cov_buf,
                    bx0,
                    by0,
                    bw,
                    bh,
                    p_prev,
                    p_cur,
                    p_next,
                    half,
                    join,
                    miter_limit,
                );
            }
        }

        for dy in 0..bh {
            let py = by0 + dy as i32;
            for dx in 0..bw {
                let c = cov_buf[dy * bw + dx];
                if c > 0.002 {
                    let px = bx0 + dx as i32;
                    let col = paint.sample_at(px as f32 + 0.5, py as f32 + 0.5);
                    self.blend(px, py, col, c);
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
        linear: [f32; 4],
        scale: f32,
        cmds: &[OutlineCmd],
        color: Rgba,
    ) {
        let mut edges: Vec<(f32, f32, f32, f32, i32)> = Vec::new();
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        let mut cur = (0.0f32, 0.0f32);
        let mut start = (0.0f32, 0.0f32);

        let to_px = |gx: f32, gy: f32| -> (f32, f32) {
            let lx = gx * scale;
            let ly = -gy * scale;
            (
                ox + linear[0] * lx + linear[2] * ly,
                baseline_y + linear[1] * lx + linear[3] * ly,
            )
        };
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

fn detect_axis_rect(cmds: &[PathCmd]) -> Option<(f32, f32, f32, f32)> {
    let pts: Vec<(f32, f32)> = match cmds {
        [
            PathCmd::MoveTo(x0, y0),
            PathCmd::LineTo(x1, y1),
            PathCmd::LineTo(x2, y2),
            PathCmd::LineTo(x3, y3),
            PathCmd::Close,
        ] => vec![(*x0, *y0), (*x1, *y1), (*x2, *y2), (*x3, *y3)],
        [
            PathCmd::MoveTo(x0, y0),
            PathCmd::LineTo(x1, y1),
            PathCmd::LineTo(x2, y2),
            PathCmd::LineTo(x3, y3),
            PathCmd::LineTo(x4, y4),
            PathCmd::Close,
        ] if (x0 - x4).abs() < 1e-3 && (y0 - y4).abs() < 1e-3 => {
            vec![(*x0, *y0), (*x1, *y1), (*x2, *y2), (*x3, *y3)]
        }
        _ => return None,
    };
    let mut xs = [pts[0].0, pts[1].0, pts[2].0, pts[3].0];
    let mut ys = [pts[0].1, pts[1].1, pts[2].1, pts[3].1];
    xs.sort_by(f32::total_cmp);
    ys.sort_by(f32::total_cmp);
    let aligned = (xs[0] - xs[1]).abs() < 1e-3
        && (xs[2] - xs[3]).abs() < 1e-3
        && (ys[0] - ys[1]).abs() < 1e-3
        && (ys[2] - ys[3]).abs() < 1e-3;
    aligned.then_some((xs[0], ys[0], xs[3], ys[3]))
}

fn build_edges_from_cmds(cmds: &[PathCmd]) -> (Vec<(f32, f32, f32, f32, i32)>, f32, f32, f32, f32) {
    let mut edges = Vec::new();
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    let mut cur = (0.0f32, 0.0f32);
    let mut start = (0.0f32, 0.0f32);

    let mut push_edge = |p0: (f32, f32), p1: (f32, f32)| {
        if (p0.1 - p1.1).abs() < 1e-4 {
            return;
        }
        min_x = min_x.min(p0.0).min(p1.0);
        max_x = max_x.max(p0.0).max(p1.0);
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
            PathCmd::MoveTo(x, y) => {
                cur = (x, y);
                start = cur;
            }
            PathCmd::LineTo(x, y) => {
                let p = (x, y);
                push_edge(cur, p);
                cur = p;
            }
            PathCmd::QuadTo(cx, cy, x, y) => {
                let c = (cx, cy);
                let p = (x, y);
                let approx = (c.0 - cur.0).hypot(c.1 - cur.1) + (p.0 - c.0).hypot(p.1 - c.1);
                let steps = ((approx / 1.5).ceil() as usize).clamp(4, 32);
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
            PathCmd::CubicTo(cx1, cy1, cx2, cy2, x, y) => {
                let c1 = (cx1, cy1);
                let c2 = (cx2, cy2);
                let p = (x, y);
                let approx = (c1.0 - cur.0).hypot(c1.1 - cur.1)
                    + (c2.0 - c1.0).hypot(c2.1 - c1.1)
                    + (p.0 - c2.0).hypot(p.1 - c2.1);
                let steps = ((approx / 1.5).ceil() as usize).clamp(4, 48);
                let mut prev = cur;
                for s in 1..=steps {
                    let t = s as f32 / steps as f32;
                    let u = 1.0 - t;
                    let u2 = u * u;
                    let t2 = t * t;
                    let bx = u2 * u * cur.0
                        + 3.0 * u2 * t * c1.0
                        + 3.0 * u * t2 * c2.0
                        + t2 * t * p.0;
                    let by = u2 * u * cur.1
                        + 3.0 * u2 * t * c1.1
                        + 3.0 * u * t2 * c2.1
                        + t2 * t * p.1;
                    push_edge(prev, (bx, by));
                    prev = (bx, by);
                }
                cur = p;
            }
            PathCmd::Close => {
                push_edge(cur, start);
                cur = start;
            }
        }
    }
    (edges, min_x, min_y, max_x, max_y)
}

fn rasterize_edges_mask(
    edges: &[(f32, f32, f32, f32, i32)],
    rule: FillRule,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    out_alpha: &mut [u8],
) {
    let mut row_cov = vec![0.0f32; w as usize];
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    let x1 = x0 + w - 1;
    for dy in 0..h {
        let py = y0 + dy;
        row_cov.fill(0.0);
        for sub in 0..4 {
            let sy = py as f32 + (sub as f32 + 0.5) * 0.25;
            crossings.clear();
            for &(ex0, ey0, ex1, ey1, dir) in edges {
                if sy >= ey0 && sy < ey1 {
                    let t = (sy - ey0) / (ey1 - ey0);
                    crossings.push((ex0 + t * (ex1 - ex0), dir));
                }
            }
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0i32;
            let mut prev_x = 0.0f32;
            for &(cx, dir) in &crossings {
                let inside = match rule {
                    FillRule::NonZero => winding != 0,
                    FillRule::EvenOdd => (winding & 1) != 0,
                };
                if inside && cx > prev_x {
                    let px_start = (prev_x.floor() as i32).max(x0);
                    let px_end = (cx.ceil() as i32).min(x1);
                    for px in px_start..=px_end {
                        let overlap = ((px as f32 + 1.0).min(cx) - (px as f32).max(prev_x))
                            .clamp(0.0, 1.0)
                            * 0.25;
                        if overlap > 0.0 {
                            row_cov[(px - x0) as usize] += overlap;
                        }
                    }
                }
                winding += dir;
                prev_x = cx;
            }
        }
        for (dx, &cov) in row_cov.iter().enumerate() {
            out_alpha[(dy as usize) * (w as usize) + dx] =
                (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
}

fn flatten_polylines(cmds: &[PathCmd]) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut out = Vec::new();
    let mut cur_pts: Vec<(f32, f32)> = Vec::new();
    let mut cur = (0.0f32, 0.0f32);
    let mut start = (0.0f32, 0.0f32);

    for &cmd in cmds {
        match cmd {
            PathCmd::MoveTo(x, y) => {
                if !cur_pts.is_empty() {
                    out.push((std::mem::take(&mut cur_pts), false));
                }
                cur = (x, y);
                start = cur;
                cur_pts.push(cur);
            }
            PathCmd::LineTo(x, y) => {
                cur = (x, y);
                cur_pts.push(cur);
            }
            PathCmd::QuadTo(cx, cy, x, y) => {
                let c = (cx, cy);
                let p = (x, y);
                let approx = (c.0 - cur.0).hypot(c.1 - cur.1) + (p.0 - c.0).hypot(p.1 - c.1);
                let steps = ((approx / 1.5).ceil() as usize).clamp(4, 32);
                for s in 1..=steps {
                    let t = s as f32 / steps as f32;
                    let u = 1.0 - t;
                    cur_pts.push((
                        u * u * cur.0 + 2.0 * u * t * c.0 + t * t * p.0,
                        u * u * cur.1 + 2.0 * u * t * c.1 + t * t * p.1,
                    ));
                }
                cur = p;
            }
            PathCmd::CubicTo(cx1, cy1, cx2, cy2, x, y) => {
                let c1 = (cx1, cy1);
                let c2 = (cx2, cy2);
                let p = (x, y);
                let approx = (c1.0 - cur.0).hypot(c1.1 - cur.1)
                    + (c2.0 - c1.0).hypot(c2.1 - c1.1)
                    + (p.0 - c2.0).hypot(p.1 - c2.1);
                let steps = ((approx / 1.5).ceil() as usize).clamp(4, 48);
                for s in 1..=steps {
                    let t = s as f32 / steps as f32;
                    let u = 1.0 - t;
                    let u2 = u * u;
                    let t2 = t * t;
                    cur_pts.push((
                        u2 * u * cur.0
                            + 3.0 * u2 * t * c1.0
                            + 3.0 * u * t2 * c2.0
                            + t2 * t * p.0,
                        u2 * u * cur.1
                            + 3.0 * u2 * t * c1.1
                            + 3.0 * u * t2 * c2.1
                            + t2 * t * p.1,
                    ));
                }
                cur = p;
            }
            PathCmd::Close => {
                if cur_pts.len() >= 2 {
                    if let Some(&last) = cur_pts.last()
                        && (last.0 - start.0).hypot(last.1 - start.1) < 1e-3
                    {
                        cur_pts.pop();
                    }
                    out.push((std::mem::take(&mut cur_pts), true));
                } else if !cur_pts.is_empty() {
                    out.push((std::mem::take(&mut cur_pts), false));
                }
                cur = start;
            }
        }
    }
    if !cur_pts.is_empty() {
        out.push((cur_pts, false));
    }
    out
}

fn dash_polyline(
    pts: &[(f32, f32)],
    closed: bool,
    dash_array: &[f32],
    dash_offset: f32,
) -> Vec<(Vec<(f32, f32)>, bool)> {
    let total_pat: f32 = dash_array.iter().sum();
    if total_pat <= 1e-4 || pts.len() < 2 {
        return vec![(pts.to_vec(), closed)];
    }
    let mut pat_idx = 0usize;
    let mut off = dash_offset.rem_euclid(total_pat);
    while off >= dash_array[pat_idx] {
        off -= dash_array[pat_idx];
        pat_idx = (pat_idx + 1) % dash_array.len();
    }
    let mut rem_in_phase = dash_array[pat_idx] - off;
    let mut draw = pat_idx.is_multiple_of(2);

    let mut out = Vec::new();
    let mut cur_dash: Vec<(f32, f32)> = Vec::new();
    let seg_count = if closed { pts.len() } else { pts.len() - 1 };

    for i in 0..seg_count {
        let p0 = pts[i];
        let p1 = pts[(i + 1) % pts.len()];
        let seg_len = (p1.0 - p0.0).hypot(p1.1 - p0.1);
        if seg_len <= 1e-5 {
            continue;
        }
        let mut walked = 0.0f32;
        while walked < seg_len - 1e-5 {
            let take = rem_in_phase.min(seg_len - walked);
            let t0 = walked / seg_len;
            let t1 = (walked + take) / seg_len;
            let sp0 = (p0.0 + (p1.0 - p0.0) * t0, p0.1 + (p1.1 - p0.1) * t0);
            let sp1 = (p0.0 + (p1.0 - p0.0) * t1, p0.1 + (p1.1 - p0.1) * t1);
            if draw {
                if cur_dash.is_empty() {
                    cur_dash.push(sp0);
                }
                cur_dash.push(sp1);
            } else if !cur_dash.is_empty() {
                out.push((std::mem::take(&mut cur_dash), false));
            }
            walked += take;
            rem_in_phase -= take;
            if rem_in_phase <= 1e-5 {
                if draw && !cur_dash.is_empty() {
                    out.push((std::mem::take(&mut cur_dash), false));
                }
                pat_idx = (pat_idx + 1) % dash_array.len();
                rem_in_phase = dash_array[pat_idx];
                draw = pat_idx.is_multiple_of(2);
            }
        }
    }
    if !cur_dash.is_empty() {
        out.push((cur_dash, false));
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn stamp_oriented_seg_cov(
    cov: &mut [f32],
    bx0: i32,
    by0: i32,
    bw: usize,
    bh: usize,
    p0: (f32, f32),
    p1: (f32, f32),
    half: f32,
    ext0: f32,
    ext1: f32,
) {
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let len = dx.hypot(dy);
    if len <= 1e-5 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;
    let sp0 = (p0.0 - ux * ext0, p0.1 - uy * ext0);
    let sp1 = (p1.0 + ux * ext1, p1.1 + uy * ext1);
    let full_len = len + ext0 + ext1;
    let mid_x = (sp0.0 + sp1.0) * 0.5;
    let mid_y = (sp0.1 + sp1.1) * 0.5;
    let half_len = full_len * 0.5;

    let pad = half + 1.5;
    let min_x = ((sp0.0.min(sp1.0) - pad).floor() as i32).max(bx0);
    let max_x = ((sp0.0.max(sp1.0) + pad).ceil() as i32).min(bx0 + bw as i32 - 1);
    let min_y = ((sp0.1.min(sp1.1) - pad).floor() as i32).max(by0);
    let max_y = ((sp0.1.max(sp1.1) + pad).ceil() as i32).min(by0 + bh as i32 - 1);

    for py in min_y..=max_y {
        let ry = py as f32 + 0.5 - mid_y;
        let row_off = ((py - by0) as usize) * bw;
        for px in min_x..=max_x {
            let rx = px as f32 + 0.5 - mid_x;
            let along = (rx * ux + ry * uy).abs() - half_len;
            let perp = (rx * nx + ry * ny).abs() - half;
            let dist = along.max(0.0).hypot(perp.max(0.0)) + along.max(perp).min(0.0);
            let c = (0.5 - dist).clamp(0.0, 1.0);
            if c > 0.0 {
                let idx = row_off + (px - bx0) as usize;
                if c > cov[idx] {
                    cov[idx] = c;
                }
            }
        }
    }
}

fn stamp_disc_cov(
    cov: &mut [f32],
    bx0: i32,
    by0: i32,
    bw: usize,
    bh: usize,
    center: (f32, f32),
    half: f32,
) {
    let min_x = ((center.0 - half - 1.5).floor() as i32).max(bx0);
    let max_x = ((center.0 + half + 1.5).ceil() as i32).min(bx0 + bw as i32 - 1);
    let min_y = ((center.1 - half - 1.5).floor() as i32).max(by0);
    let max_y = ((center.1 + half + 1.5).ceil() as i32).min(by0 + bh as i32 - 1);
    for py in min_y..=max_y {
        let dy = py as f32 + 0.5 - center.1;
        let row_off = ((py - by0) as usize) * bw;
        for px in min_x..=max_x {
            let dx = px as f32 + 0.5 - center.0;
            let dist = dx.hypot(dy) - half;
            let c = (0.5 - dist).clamp(0.0, 1.0);
            if c > 0.0 {
                let idx = row_off + (px - bx0) as usize;
                if c > cov[idx] {
                    cov[idx] = c;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stamp_join_cov(
    cov: &mut [f32],
    bx0: i32,
    by0: i32,
    bw: usize,
    bh: usize,
    p_prev: (f32, f32),
    p_cur: (f32, f32),
    p_next: (f32, f32),
    half: f32,
    join: LineJoin,
    miter_limit: f32,
) {
    if join == LineJoin::Round {
        stamp_disc_cov(cov, bx0, by0, bw, bh, p_cur, half);
        return;
    }
    let d1x = p_cur.0 - p_prev.0;
    let d1y = p_cur.1 - p_prev.1;
    let l1 = d1x.hypot(d1y);
    let d2x = p_next.0 - p_cur.0;
    let d2y = p_next.1 - p_cur.1;
    let l2 = d2x.hypot(d2y);
    if l1 <= 1e-4 || l2 <= 1e-4 {
        return;
    }
    let u1 = (d1x / l1, d1y / l1);
    let u2 = (d2x / l2, d2y / l2);
    let cross = u1.0 * u2.1 - u1.1 * u2.0;
    if cross.abs() < 1e-3 {
        return;
    }
    let sign = if cross > 0.0 { -1.0 } else { 1.0 };
    let n1 = (-u1.1 * sign, u1.0 * sign);
    let n2 = (-u2.1 * sign, u2.0 * sign);
    let a = (p_cur.0 + n1.0 * half, p_cur.1 + n1.1 * half);
    let b = (p_cur.0 + n2.0 * half, p_cur.1 + n2.1 * half);
    stamp_triangle_cov(cov, bx0, by0, bw, bh, p_cur, a, b);

    if join == LineJoin::Miter {
        let denom = 1.0 + u1.0 * u2.0 + u1.1 * u2.1;
        if denom > 1e-4 {
            let mx = n1.0 + n2.0;
            let my = n1.1 + n2.1;
            let m_len_sq = mx * mx + my * my;
            if m_len_sq > 1e-5 {
                let miter_scale = 2.0 / m_len_sq;
                let tip = (p_cur.0 + mx * half * miter_scale, p_cur.1 + my * half * miter_scale);
                let ratio = (tip.0 - p_cur.0).hypot(tip.1 - p_cur.1) / half;
                if ratio <= miter_limit.max(1.0) {
                    stamp_triangle_cov(cov, bx0, by0, bw, bh, a, b, tip);
                }
            }
        }
    }
}

fn stamp_triangle_cov(
    cov: &mut [f32],
    bx0: i32,
    by0: i32,
    bw: usize,
    bh: usize,
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
) {
    let min_x = ((a.0.min(b.0).min(c.0) - 1.5).floor() as i32).max(bx0);
    let max_x = ((a.0.max(b.0).max(c.0) + 1.5).ceil() as i32).min(bx0 + bw as i32 - 1);
    let min_y = ((a.1.min(b.1).min(c.1) - 1.5).floor() as i32).max(by0);
    let max_y = ((a.1.max(b.1).max(c.1) + 1.5).ceil() as i32).min(by0 + bh as i32 - 1);
    for py in min_y..=max_y {
        let pyf = py as f32 + 0.5;
        let row_off = ((py - by0) as usize) * bw;
        for px in min_x..=max_x {
            let pxf = px as f32 + 0.5;
            let dist = sd_triangle((pxf, pyf), a, b, c);
            let cv = (0.5 - dist).clamp(0.0, 1.0);
            if cv > 0.0 {
                let idx = row_off + (px - bx0) as usize;
                if cv > cov[idx] {
                    cov[idx] = cv;
                }
            }
        }
    }
}

fn sd_triangle(p: (f32, f32), p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)) -> f32 {
    let e0 = (p1.0 - p0.0, p1.1 - p0.1);
    let e1 = (p2.0 - p1.0, p2.1 - p1.1);
    let e2 = (p0.0 - p2.0, p0.1 - p2.1);
    let v0 = (p.0 - p0.0, p.1 - p0.1);
    let v1 = (p.0 - p1.0, p.1 - p1.1);
    let v2 = (p.0 - p2.0, p.1 - p2.1);

    let proj = |v: (f32, f32), e: (f32, f32)| -> (f32, f32) {
        let len_sq = e.0 * e.0 + e.1 * e.1;
        let t = if len_sq <= 1e-6 {
            0.0
        } else {
            ((v.0 * e.0 + v.1 * e.1) / len_sq).clamp(0.0, 1.0)
        };
        (v.0 - e.0 * t, v.1 - e.1 * t)
    };
    let pq0 = proj(v0, e0);
    let pq1 = proj(v1, e1);
    let pq2 = proj(v2, e2);
    let s = (e0.0 * e2.1 - e0.1 * e2.0).signum();

    let d0 = (pq0.0 * pq0.0 + pq0.1 * pq0.1, s * (v0.0 * e0.1 - v0.1 * e0.0));
    let d1 = (pq1.0 * pq1.0 + pq1.1 * pq1.1, s * (v1.0 * e1.1 - v1.1 * e1.0));
    let d2 = (pq2.0 * pq2.0 + pq2.1 * pq2.1, s * (v2.0 * e2.1 - v2.1 * e2.0));
    let min_sq = d0.0.min(d1.0).min(d2.0);
    let min_side = d0.1.min(d1.1).min(d2.1);
    -min_sq.sqrt() * min_side.signum()
}
