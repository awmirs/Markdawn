use markdawn_font::FontRole;
use markdawn_style::Rgba;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform2D {
    /// Column-basis affine matrix `[a, b, c, d, e, f]`:
    /// `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
    pub m: [f32; 6],
}

impl Default for Transform2D {
    fn default() -> Self {
        Self::identity()
    }
}

impl Transform2D {
    pub const fn identity() -> Self {
        Self {
            m: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        }
    }

    pub const fn translate(tx: f32, ty: f32) -> Self {
        Self {
            m: [1.0, 0.0, 0.0, 1.0, tx, ty],
        }
    }

    pub const fn scale(sx: f32, sy: f32) -> Self {
        Self {
            m: [sx, 0.0, 0.0, sy, 0.0, 0.0],
        }
    }

    pub fn rotate_deg(deg: f32) -> Self {
        let r = deg.to_radians();
        let (s, c) = r.sin_cos();
        Self {
            m: [c, s, -s, c, 0.0, 0.0],
        }
    }

    pub fn rotate_around(deg: f32, cx: f32, cy: f32) -> Self {
        Self::translate(cx, cy)
            .concat(Self::rotate_deg(deg))
            .concat(Self::translate(-cx, -cy))
    }

    pub fn skew_x_deg(deg: f32) -> Self {
        Self {
            m: [1.0, 0.0, deg.to_radians().tan(), 1.0, 0.0, 0.0],
        }
    }

    pub fn skew_y_deg(deg: f32) -> Self {
        Self {
            m: [1.0, deg.to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
        }
    }

    /// Computes `self * inner`, i.e., `inner` applied first, then `self`.
    pub fn concat(self, inner: Self) -> Self {
        let [a1, b1, c1, d1, e1, f1] = self.m;
        let [a2, b2, c2, d2, e2, f2] = inner.m;
        Self {
            m: [
                a1 * a2 + c1 * b2,
                b1 * a2 + d1 * b2,
                a1 * c2 + c1 * d2,
                b1 * c2 + d1 * d2,
                a1 * e2 + c1 * f2 + e1,
                b1 * e2 + d1 * f2 + f1,
            ],
        }
    }

    pub fn apply_point(self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.m;
        (a * x + c * y + e, b * x + d * y + f)
    }

    pub fn linear_part(self) -> [f32; 4] {
        [self.m[0], self.m[1], self.m[2], self.m[3]]
    }

    pub fn approx_scale(self) -> f32 {
        let sx = self.m[0].hypot(self.m[1]);
        let sy = self.m[2].hypot(self.m[3]);
        ((sx + sy) * 0.5).max(1e-4)
    }

    pub fn is_identity(self) -> bool {
        (self.m[0] - 1.0).abs() < 1e-5
            && self.m[1].abs() < 1e-5
            && self.m[2].abs() < 1e-5
            && (self.m[3] - 1.0).abs() < 1e-5
            && self.m[4].abs() < 1e-5
            && self.m[5].abs() < 1e-5
    }
}

pub fn parse_transform_list(raw: &str) -> Transform2D {
    let mut cur = Transform2D::identity();
    let mut s = raw.trim();
    while !s.is_empty() {
        let Some(open) = s.find('(') else {
            break;
        };
        let fn_name = s[..open].trim().trim_start_matches(',').trim();
        let after = &s[open + 1..];
        let Some(close) = after.find(')') else {
            break;
        };
        let args = parse_num_list(&after[..close]);
        let next = match fn_name {
            "matrix" if args.len() >= 6 => Transform2D {
                m: [args[0], args[1], args[2], args[3], args[4], args[5]],
            },
            "translate" if !args.is_empty() => {
                Transform2D::translate(args[0], args.get(1).copied().unwrap_or(0.0))
            }
            "scale" if !args.is_empty() => {
                let sx = args[0];
                let sy = args.get(1).copied().unwrap_or(sx);
                Transform2D::scale(sx, sy)
            }
            "rotate" if args.len() >= 3 => Transform2D::rotate_around(args[0], args[1], args[2]),
            "rotate" if !args.is_empty() => Transform2D::rotate_deg(args[0]),
            "skewX" if !args.is_empty() => Transform2D::skew_x_deg(args[0]),
            "skewY" if !args.is_empty() => Transform2D::skew_y_deg(args[0]),
            _ => Transform2D::identity(),
        };
        cur = cur.concat(next);
        s = after[close + 1..].trim_start_matches([',', ' ', '\t', '\n', '\r']);
    }
    cur
}

pub fn parse_num_list(raw: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit()
            || b == b'.'
            || ((b == b'+' || b == b'-')
                && (buf.is_empty() || buf.ends_with('e') || buf.ends_with('E')))
            || ((b == b'e' || b == b'E') && !buf.is_empty())
        {
            buf.push(b as char);
        } else if !buf.is_empty() {
            if let Ok(v) = buf.parse::<f32>()
                && v.is_finite()
            {
                out.push(v);
            }
            buf.clear();
            if b == b'-' || b == b'+' {
                buf.push(b as char);
            }
        }
        i += 1;
    }
    if !buf.is_empty()
        && let Ok(v) = buf.parse::<f32>()
        && v.is_finite()
    {
        out.push(v);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathCmd {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    QuadTo(f32, f32, f32, f32),
    CubicTo(f32, f32, f32, f32, f32, f32),
    Close,
}

pub fn transform_path(cmds: &[PathCmd], t: Transform2D) -> Vec<PathCmd> {
    if t.is_identity() {
        return cmds.to_vec();
    }
    cmds.iter()
        .map(|&cmd| match cmd {
            PathCmd::MoveTo(x, y) => {
                let (nx, ny) = t.apply_point(x, y);
                PathCmd::MoveTo(nx, ny)
            }
            PathCmd::LineTo(x, y) => {
                let (nx, ny) = t.apply_point(x, y);
                PathCmd::LineTo(nx, ny)
            }
            PathCmd::QuadTo(cx, cy, x, y) => {
                let (ncx, ncy) = t.apply_point(cx, cy);
                let (nx, ny) = t.apply_point(x, y);
                PathCmd::QuadTo(ncx, ncy, nx, ny)
            }
            PathCmd::CubicTo(cx1, cy1, cx2, cy2, x, y) => {
                let (ncx1, ncy1) = t.apply_point(cx1, cy1);
                let (ncx2, ncy2) = t.apply_point(cx2, cy2);
                let (nx, ny) = t.apply_point(x, y);
                PathCmd::CubicTo(ncx1, ncy1, ncx2, ncy2, nx, ny)
            }
            PathCmd::Close => PathCmd::Close,
        })
        .collect()
}

pub fn path_bounds(cmds: &[PathCmd]) -> Option<[f32; 4]> {
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    let mut any = false;
    let mut push = |x: f32, y: f32| {
        if x.is_finite() && y.is_finite() {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            any = true;
        }
    };
    for &cmd in cmds {
        match cmd {
            PathCmd::MoveTo(x, y) | PathCmd::LineTo(x, y) => push(x, y),
            PathCmd::QuadTo(cx, cy, x, y) => {
                push(cx, cy);
                push(x, y);
            }
            PathCmd::CubicTo(cx1, cy1, cx2, cy2, x, y) => {
                push(cx1, cy1);
                push(cx2, cy2);
                push(x, y);
            }
            PathCmd::Close => {}
        }
    }
    any.then_some([min_x, min_y, max_x, max_y])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineCap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub offset: f32,
    pub color: Rgba,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid(Rgba),
    LinearGradient {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        stops: Vec<GradientStop>,
    },
    RadialGradient {
        cx: f32,
        cy: f32,
        r: f32,
        stops: Vec<GradientStop>,
    },
}

impl Paint {
    pub fn primary_rgba(&self) -> Rgba {
        match self {
            Self::Solid(c) => *c,
            Self::LinearGradient { stops, .. } | Self::RadialGradient { stops, .. } => stops
                .first()
                .map(|s| s.color)
                .unwrap_or_else(|| Rgba::rgb(0, 0, 0)),
        }
    }

    pub fn with_alpha_mul(self, alpha_mul: f32) -> Self {
        if (alpha_mul - 1.0).abs() < 1e-4 {
            return self;
        }
        let scale_c = |c: Rgba| -> Rgba {
            Rgba::rgba(
                c.r,
                c.g,
                c.b,
                (f32::from(c.a) * alpha_mul.clamp(0.0, 1.0))
                    .round()
                    .clamp(0.0, 255.0) as u8,
            )
        };
        match self {
            Self::Solid(c) => Self::Solid(scale_c(c)),
            Self::LinearGradient {
                x1,
                y1,
                x2,
                y2,
                stops,
            } => Self::LinearGradient {
                x1,
                y1,
                x2,
                y2,
                stops: stops
                    .into_iter()
                    .map(|s| GradientStop {
                        offset: s.offset,
                        color: scale_c(s.color),
                    })
                    .collect(),
            },
            Self::RadialGradient { cx, cy, r, stops } => Self::RadialGradient {
                cx,
                cy,
                r,
                stops: stops
                    .into_iter()
                    .map(|s| GradientStop {
                        offset: s.offset,
                        color: scale_c(s.color),
                    })
                    .collect(),
            },
        }
    }

    pub fn sample_at(&self, px: f32, py: f32) -> Rgba {
        match self {
            Self::Solid(c) => *c,
            Self::LinearGradient {
                x1,
                y1,
                x2,
                y2,
                stops,
            } => {
                let dx = x2 - x1;
                let dy = y2 - y1;
                let len_sq = dx * dx + dy * dy;
                let t = if len_sq <= 1e-6 {
                    0.0
                } else {
                    (((px - x1) * dx + (py - y1) * dy) / len_sq).clamp(0.0, 1.0)
                };
                sample_stops(stops, t)
            }
            Self::RadialGradient { cx, cy, r, stops } => {
                let t = if *r <= 1e-6 {
                    1.0
                } else {
                    ((px - cx).hypot(py - cy) / *r).clamp(0.0, 1.0)
                };
                sample_stops(stops, t)
            }
        }
    }
}

pub fn sample_stops(stops: &[GradientStop], t: f32) -> Rgba {
    if stops.is_empty() {
        return Rgba::rgb(0, 0, 0);
    }
    if t <= stops[0].offset || stops.len() == 1 {
        return stops[0].color;
    }
    for w in stops.windows(2) {
        if t <= w[1].offset {
            let span = (w[1].offset - w[0].offset).max(1e-6);
            let f = ((t - w[0].offset) / span).clamp(0.0, 1.0);
            let lerp = |a: u8, b: u8| -> u8 {
                (f32::from(a) * (1.0 - f) + f32::from(b) * f)
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            return Rgba::rgba(
                lerp(w[0].color.r, w[1].color.r),
                lerp(w[0].color.g, w[1].color.g),
                lerp(w[0].color.b, w[1].color.b),
                lerp(w[0].color.a, w[1].color.a),
            );
        }
    }
    stops.last().map(|s| s.color).unwrap_or_else(|| Rgba::rgb(0, 0, 0))
}

#[derive(Debug, Clone, PartialEq)]
pub struct PathFill {
    pub paint: Paint,
    pub rule: FillRule,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PathStroke {
    pub paint: Paint,
    pub width: f32,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter_limit: f32,
    pub dash_array: Vec<f32>,
    pub dash_offset: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAnchor {
    #[default]
    Start,
    Middle,
    End,
}

#[derive(Debug, Clone)]
pub enum VectorOp {
    Path {
        cmds: Vec<PathCmd>,
        fill: Option<PathFill>,
        stroke: Option<PathStroke>,
    },
    Text {
        x: f32,
        baseline_y: f32,
        linear: [f32; 4],
        text: String,
        role: FontRole,
        size: f32,
        color: Rgba,
        underline: bool,
        line_through: bool,
    },
    PushClip {
        cmds: Vec<PathCmd>,
        rule: FillRule,
    },
    PopClip,
    RasterImage {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        bytes: Vec<u8>,
    },
}

#[derive(Debug, Clone)]
pub struct VectorScene {
    pub width: f32,
    pub height: f32,
    pub ops: Vec<VectorOp>,
}
