use std::f32::consts::PI;

use crate::types::{PathCmd, parse_num_list};

const MAX_PATH_CMDS: usize = 100_000;

#[derive(Debug, Clone, Copy)]
pub struct MarkerVertex {
    pub x: f32,
    pub y: f32,
    pub in_angle_rad: f32,
    pub out_angle_rad: f32,
}

pub fn parse_svg_path_data(d: &str) -> (Vec<PathCmd>, Vec<MarkerVertex>) {
    let mut lexer = PathLexer {
        bytes: d.as_bytes(),
        pos: 0,
    };
    let mut cmds = Vec::new();
    let mut vertices: Vec<MarkerVertex> = Vec::new();

    let mut cur = (0.0f32, 0.0f32);
    let mut sub_start = (0.0f32, 0.0f32);
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut last_cmd = b'\0';
    let mut active_cmd = b'\0';

    while cmds.len() < MAX_PATH_CMDS {
        lexer.skip_sep();
        let Some(b) = lexer.peek() else {
            break;
        };
        let is_cmd = b.is_ascii_alphabetic();
        if is_cmd {
            active_cmd = b;
            lexer.pos += 1;
        } else if active_cmd == b'\0' {
            break;
        } else if active_cmd == b'M' {
            active_cmd = b'L';
        } else if active_cmd == b'm' {
            active_cmd = b'l';
        }

        let cmd = active_cmd;
        match cmd {
            b'Z' | b'z' => {
                if (cur.0 - sub_start.0).abs() > 1e-5 || (cur.1 - sub_start.1).abs() > 1e-5 {
                    let ang = (sub_start.1 - cur.1).atan2(sub_start.0 - cur.0);
                    update_out_angle(&mut vertices, ang);
                    push_vertex(&mut vertices, sub_start.0, sub_start.1, ang, ang);
                }
                cmds.push(PathCmd::Close);
                cur = sub_start;
                last_ctrl = None;
                last_cmd = cmd;
                active_cmd = b'\0';
            }
            b'M' | b'm' => {
                let Some(x) = lexer.next_num() else { break };
                let Some(y) = lexer.next_num() else { break };
                let nx = if cmd == b'm' { cur.0 + x } else { x };
                let ny = if cmd == b'm' { cur.1 + y } else { y };
                cmds.push(PathCmd::MoveTo(nx, ny));
                cur = (nx, ny);
                sub_start = cur;
                push_vertex(&mut vertices, nx, ny, 0.0, 0.0);
                last_ctrl = None;
                last_cmd = cmd;
                active_cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let Some(x) = lexer.next_num() else { break };
                let Some(y) = lexer.next_num() else { break };
                let nx = if cmd == b'l' { cur.0 + x } else { x };
                let ny = if cmd == b'l' { cur.1 + y } else { y };
                let ang = (ny - cur.1).atan2(nx - cur.0);
                update_out_angle(&mut vertices, ang);
                push_vertex(&mut vertices, nx, ny, ang, ang);
                cmds.push(PathCmd::LineTo(nx, ny));
                cur = (nx, ny);
                last_ctrl = None;
                last_cmd = cmd;
            }
            b'H' | b'h' => {
                let Some(x) = lexer.next_num() else { break };
                let nx = if cmd == b'h' { cur.0 + x } else { x };
                let ang = if nx >= cur.0 { 0.0 } else { PI };
                update_out_angle(&mut vertices, ang);
                push_vertex(&mut vertices, nx, cur.1, ang, ang);
                cmds.push(PathCmd::LineTo(nx, cur.1));
                cur.0 = nx;
                last_ctrl = None;
                last_cmd = cmd;
            }
            b'V' | b'v' => {
                let Some(y) = lexer.next_num() else { break };
                let ny = if cmd == b'v' { cur.1 + y } else { y };
                let ang = if ny >= cur.1 { PI * 0.5 } else { -PI * 0.5 };
                update_out_angle(&mut vertices, ang);
                push_vertex(&mut vertices, cur.0, ny, ang, ang);
                cmds.push(PathCmd::LineTo(cur.0, ny));
                cur.1 = ny;
                last_ctrl = None;
                last_cmd = cmd;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    lexer.next_num(),
                    lexer.next_num(),
                    lexer.next_num(),
                    lexer.next_num(),
                    lexer.next_num(),
                    lexer.next_num(),
                ) else {
                    break;
                };
                let (c1, c2, end) = if cmd == b'c' {
                    (
                        (cur.0 + x1, cur.1 + y1),
                        (cur.0 + x2, cur.1 + y2),
                        (cur.0 + x, cur.1 + y),
                    )
                } else {
                    ((x1, y1), (x2, y2), (x, y))
                };
                let out_ang = cubic_start_angle(cur, c1, c2, end);
                let in_ang = cubic_end_angle(cur, c1, c2, end);
                update_out_angle(&mut vertices, out_ang);
                push_vertex(&mut vertices, end.0, end.1, in_ang, in_ang);
                cmds.push(PathCmd::CubicTo(c1.0, c1.1, c2.0, c2.1, end.0, end.1));
                last_ctrl = Some(c2);
                cur = end;
                last_cmd = cmd;
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    lexer.next_num(),
                    lexer.next_num(),
                    lexer.next_num(),
                    lexer.next_num(),
                ) else {
                    break;
                };
                let c1 = if matches!(last_cmd, b'C' | b'c' | b'S' | b's') {
                    if let Some(prev) = last_ctrl {
                        (2.0 * cur.0 - prev.0, 2.0 * cur.1 - prev.1)
                    } else {
                        cur
                    }
                } else {
                    cur
                };
                let (c2, end) = if cmd == b's' {
                    ((cur.0 + x2, cur.1 + y2), (cur.0 + x, cur.1 + y))
                } else {
                    ((x2, y2), (x, y))
                };
                let out_ang = cubic_start_angle(cur, c1, c2, end);
                let in_ang = cubic_end_angle(cur, c1, c2, end);
                update_out_angle(&mut vertices, out_ang);
                push_vertex(&mut vertices, end.0, end.1, in_ang, in_ang);
                cmds.push(PathCmd::CubicTo(c1.0, c1.1, c2.0, c2.1, end.0, end.1));
                last_ctrl = Some(c2);
                cur = end;
                last_cmd = cmd;
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    lexer.next_num(),
                    lexer.next_num(),
                    lexer.next_num(),
                    lexer.next_num(),
                ) else {
                    break;
                };
                let (c, end) = if cmd == b'q' {
                    ((cur.0 + x1, cur.1 + y1), (cur.0 + x, cur.1 + y))
                } else {
                    ((x1, y1), (x, y))
                };
                let out_ang = quad_start_angle(cur, c, end);
                let in_ang = quad_end_angle(cur, c, end);
                update_out_angle(&mut vertices, out_ang);
                push_vertex(&mut vertices, end.0, end.1, in_ang, in_ang);
                cmds.push(PathCmd::QuadTo(c.0, c.1, end.0, end.1));
                last_ctrl = Some(c);
                cur = end;
                last_cmd = cmd;
            }
            b'T' | b't' => {
                let (Some(x), Some(y)) = (lexer.next_num(), lexer.next_num()) else {
                    break;
                };
                let c = if matches!(last_cmd, b'Q' | b'q' | b'T' | b't') {
                    if let Some(prev) = last_ctrl {
                        (2.0 * cur.0 - prev.0, 2.0 * cur.1 - prev.1)
                    } else {
                        cur
                    }
                } else {
                    cur
                };
                let end = if cmd == b't' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                let out_ang = quad_start_angle(cur, c, end);
                let in_ang = quad_end_angle(cur, c, end);
                update_out_angle(&mut vertices, out_ang);
                push_vertex(&mut vertices, end.0, end.1, in_ang, in_ang);
                cmds.push(PathCmd::QuadTo(c.0, c.1, end.0, end.1));
                last_ctrl = Some(c);
                cur = end;
                last_cmd = cmd;
            }
            b'A' | b'a' => {
                let (Some(rx), Some(ry), Some(x_rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    lexer.next_num(),
                    lexer.next_num(),
                    lexer.next_num(),
                    lexer.next_flag(),
                    lexer.next_flag(),
                    lexer.next_num(),
                    lexer.next_num(),
                ) else {
                    break;
                };
                let end = if cmd == b'a' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                let start_idx = cmds.len();
                arc_to_cubics(cur, end, rx, ry, x_rot, large, sweep, &mut cmds);
                let (out_ang, in_ang) = match cmds.get(start_idx) {
                    Some(&PathCmd::CubicTo(cx1, cy1, cx2, cy2, ex, ey)) => {
                        let o = cubic_start_angle(cur, (cx1, cy1), (cx2, cy2), (ex, ey));
                        let last = cmds.last().copied().unwrap();
                        let i = match last {
                            PathCmd::CubicTo(lx1, ly1, lx2, ly2, lex, ley) => {
                                cubic_end_angle(cur, (lx1, ly1), (lx2, ly2), (lex, ley))
                            }
                            _ => o,
                        };
                        (o, i)
                    }
                    _ => {
                        let a = (end.1 - cur.1).atan2(end.0 - cur.0);
                        (a, a)
                    }
                };
                update_out_angle(&mut vertices, out_ang);
                push_vertex(&mut vertices, end.0, end.1, in_ang, in_ang);
                cur = end;
                last_ctrl = None;
                last_cmd = cmd;
            }
            _ => break,
        }
    }

    (cmds, vertices)
}

pub fn rect_to_path(x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) -> Vec<PathCmd> {
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let rx = rx.min(w * 0.5).max(0.0);
    let ry = ry.min(h * 0.5).max(0.0);
    if rx <= 1e-4 || ry <= 1e-4 {
        return vec![
            PathCmd::MoveTo(x, y),
            PathCmd::LineTo(x + w, y),
            PathCmd::LineTo(x + w, y + h),
            PathCmd::LineTo(x, y + h),
            PathCmd::Close,
        ];
    }
    const K: f32 = 0.552_284_8;
    let kx = rx * K;
    let ky = ry * K;
    vec![
        PathCmd::MoveTo(x + rx, y),
        PathCmd::LineTo(x + w - rx, y),
        PathCmd::CubicTo(x + w - rx + kx, y, x + w, y + ry - ky, x + w, y + ry),
        PathCmd::LineTo(x + w, y + h - ry),
        PathCmd::CubicTo(
            x + w,
            y + h - ry + ky,
            x + w - rx + kx,
            y + h,
            x + w - rx,
            y + h,
        ),
        PathCmd::LineTo(x + rx, y + h),
        PathCmd::CubicTo(x + rx - kx, y + h, x, y + h - ry + ky, x, y + h - ry),
        PathCmd::LineTo(x, y + ry),
        PathCmd::CubicTo(x, y + ry - ky, x + rx - kx, y, x + rx, y),
        PathCmd::Close,
    ]
}

pub fn ellipse_to_path(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<PathCmd> {
    if rx <= 0.0 || ry <= 0.0 {
        return Vec::new();
    }
    const K: f32 = 0.552_284_8;
    let kx = rx * K;
    let ky = ry * K;
    vec![
        PathCmd::MoveTo(cx + rx, cy),
        PathCmd::CubicTo(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry),
        PathCmd::CubicTo(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy),
        PathCmd::CubicTo(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry),
        PathCmd::CubicTo(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy),
        PathCmd::Close,
    ]
}

pub fn points_to_path(raw: &str, close: bool) -> (Vec<PathCmd>, Vec<MarkerVertex>) {
    let nums = parse_num_list(raw);
    let mut cmds = Vec::new();
    let mut vertices = Vec::new();
    let mut prev: Option<(f32, f32)> = None;
    for pair in nums.as_chunks::<2>().0 {
        let p = (pair[0], pair[1]);
        if let Some(pr) = prev {
            let ang = (p.1 - pr.1).atan2(p.0 - pr.0);
            update_out_angle(&mut vertices, ang);
            push_vertex(&mut vertices, p.0, p.1, ang, ang);
            cmds.push(PathCmd::LineTo(p.0, p.1));
        } else {
            cmds.push(PathCmd::MoveTo(p.0, p.1));
            push_vertex(&mut vertices, p.0, p.1, 0.0, 0.0);
        }
        prev = Some(p);
    }
    if close && cmds.len() >= 2 {
        if let (Some(first), Some(last)) = (vertices.first().copied(), prev) {
            let ang = (first.y - last.1).atan2(first.x - last.0);
            update_out_angle(&mut vertices, ang);
            if let Some(v0) = vertices.first_mut() {
                v0.in_angle_rad = ang;
            }
        }
        cmds.push(PathCmd::Close);
    }
    (cmds, vertices)
}

/// Converts an SVG elliptical arc `(x1,y1) -> (x2,y2)` into cubic Bézier commands (W3C F.6.5/F.6.6).
#[allow(clippy::too_many_arguments)]
fn arc_to_cubics(
    start: (f32, f32),
    end: (f32, f32),
    mut rx: f32,
    mut ry: f32,
    x_axis_rot_deg: f32,
    large_arc: bool,
    sweep: bool,
    out: &mut Vec<PathCmd>,
) {
    let (x1, y1) = start;
    let (x2, y2) = end;
    if (x1 - x2).abs() < 1e-5 && (y1 - y2).abs() < 1e-5 {
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    if rx < 1e-5 || ry < 1e-5 {
        out.push(PathCmd::LineTo(x2, y2));
        return;
    }

    let phi = x_axis_rot_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx2 = (x1 - x2) * 0.5;
    let dy2 = (y1 - y2) * 0.5;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    let mut rx_sq = rx * rx;
    let mut ry_sq = ry * ry;
    let x1p_sq = x1p * x1p;
    let y1p_sq = y1p * y1p;

    let lambda = x1p_sq / rx_sq + y1p_sq / ry_sq;
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
        rx_sq = rx * rx;
        ry_sq = ry * ry;
    }

    let num = (rx_sq * ry_sq - rx_sq * y1p_sq - ry_sq * x1p_sq).max(0.0);
    let den = rx_sq * y1p_sq + ry_sq * x1p_sq;
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let coef = if den <= 1e-12 {
        0.0
    } else {
        sign * (num / den).sqrt()
    };
    let cxp = coef * (rx * y1p / ry);
    let cyp = coef * (-ry * x1p / rx);

    let cx = cos_phi * cxp - sin_phi * cyp + (x1 + x2) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (y1 + y2) * 0.5;

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;

    let theta1 = vec_angle(1.0, 0.0, ux, uy);
    let mut dtheta = vec_angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= 2.0 * PI;
    } else if sweep && dtheta < 0.0 {
        dtheta += 2.0 * PI;
    }

    let segs = ((dtheta.abs() / (PI * 0.5)).ceil() as usize).clamp(1, 32);
    let delta = dtheta / segs as f32;
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();

    let map_pt = |px: f32, py: f32| -> (f32, f32) {
        (
            cos_phi * (rx * px) - sin_phi * (ry * py) + cx,
            sin_phi * (rx * px) + cos_phi * (ry * py) + cy,
        )
    };

    for i in 0..segs {
        let t1 = theta1 + i as f32 * delta;
        let t2 = t1 + delta;
        let (s1, c1v) = t1.sin_cos();
        let (s2, c2v) = t2.sin_cos();
        let cp1 = map_pt(c1v - alpha * s1, s1 + alpha * c1v);
        let cp2 = map_pt(c2v + alpha * s2, s2 - alpha * c2v);
        let ep = if i + 1 == segs {
            end
        } else {
            map_pt(c2v, s2)
        };
        out.push(PathCmd::CubicTo(cp1.0, cp1.1, cp2.0, cp2.1, ep.0, ep.1));
    }
}

fn vec_angle(ux: f32, uy: f32, vx: f32, vy: f32) -> f32 {
    (ux * vy - uy * vx).atan2(ux * vx + uy * vy)
}

fn push_vertex(
    vertices: &mut Vec<MarkerVertex>,
    x: f32,
    y: f32,
    in_angle_rad: f32,
    out_angle_rad: f32,
) {
    vertices.push(MarkerVertex {
        x,
        y,
        in_angle_rad,
        out_angle_rad,
    });
}

fn update_out_angle(vertices: &mut [MarkerVertex], ang: f32) {
    if let Some(last) = vertices.last_mut() {
        last.out_angle_rad = ang;
    }
}

fn cubic_start_angle(p0: (f32, f32), c1: (f32, f32), c2: (f32, f32), p3: (f32, f32)) -> f32 {
    if (c1.0 - p0.0).hypot(c1.1 - p0.1) > 1e-4 {
        (c1.1 - p0.1).atan2(c1.0 - p0.0)
    } else if (c2.0 - p0.0).hypot(c2.1 - p0.1) > 1e-4 {
        (c2.1 - p0.1).atan2(c2.0 - p0.0)
    } else {
        (p3.1 - p0.1).atan2(p3.0 - p0.0)
    }
}

fn cubic_end_angle(p0: (f32, f32), c1: (f32, f32), c2: (f32, f32), p3: (f32, f32)) -> f32 {
    if (p3.0 - c2.0).hypot(p3.1 - c2.1) > 1e-4 {
        (p3.1 - c2.1).atan2(p3.0 - c2.0)
    } else if (p3.0 - c1.0).hypot(p3.1 - c1.1) > 1e-4 {
        (p3.1 - c1.1).atan2(p3.0 - c1.0)
    } else {
        (p3.1 - p0.1).atan2(p3.0 - p0.0)
    }
}

fn quad_start_angle(p0: (f32, f32), c: (f32, f32), p2: (f32, f32)) -> f32 {
    if (c.0 - p0.0).hypot(c.1 - p0.1) > 1e-4 {
        (c.1 - p0.1).atan2(c.0 - p0.0)
    } else {
        (p2.1 - p0.1).atan2(p2.0 - p0.0)
    }
}

fn quad_end_angle(p0: (f32, f32), c: (f32, f32), p2: (f32, f32)) -> f32 {
    if (p2.0 - c.0).hypot(p2.1 - c.1) > 1e-4 {
        (p2.1 - c.1).atan2(p2.0 - c.0)
    } else {
        (p2.1 - p0.1).atan2(p2.0 - p0.0)
    }
}

struct PathLexer<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PathLexer<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_sep(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() || b == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn next_flag(&mut self) -> Option<bool> {
        self.skip_sep();
        let b = self.peek()?;
        if b == b'0' {
            self.pos += 1;
            Some(false)
        } else if b == b'1' {
            self.pos += 1;
            Some(true)
        } else {
            None
        }
    }

    fn next_num(&mut self) -> Option<f32> {
        self.skip_sep();
        let start = self.pos;
        if let Some(b'+' | b'-') = self.peek() {
            self.pos += 1;
        }
        let mut has_digits = false;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                has_digits = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() {
                    has_digits = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }
        if !has_digits {
            self.pos = start;
            return None;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let exp_save = self.pos;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let mut exp_digits = false;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() {
                    exp_digits = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if !exp_digits {
                self.pos = exp_save;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
        let val = s.parse::<f32>().ok()?;
        val.is_finite().then_some(val)
    }
}
