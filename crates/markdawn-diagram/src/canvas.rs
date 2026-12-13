use std::fmt::Write as _;

use markdawn_font::{FontRole, FontSet};
use markdawn_style::Rgba;
use markdawn_svg::{
    FillRule, LineCap, LineJoin, Paint, PathCmd, PathFill, PathStroke, TextAnchor, Transform2D,
    VectorOp, VectorScene, path::rect_to_path, types::transform_path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowHead {
    None,
    Triangle,
    OpenArrow,
    Circle,
    Cross,
    FilledDiamond,
    OpenDiamond,
    OpenTriangle,
    CrowOne,
    CrowZeroOne,
    CrowMany,
    CrowZeroMany,
}

#[derive(Debug, Clone)]
pub enum SceneItem {
    Path {
        cmds: Vec<PathCmd>,
        fill: Option<Rgba>,
        stroke: Option<(Rgba, f32, Vec<f32>, LineCap, LineJoin)>,
        rule: FillRule,
    },
    Text {
        x: f32,
        baseline_y: f32,
        lines: Vec<String>,
        line_height: f32,
        anchor: TextAnchor,
        role: FontRole,
        size: f32,
        color: Rgba,
        angle_deg: f32,
    },
}

#[derive(Debug, Clone)]
pub struct DiagramScene {
    pub width: f32,
    pub height: f32,
    pub bg: Option<Rgba>,
    pub border: Option<Rgba>,
    pub title: Option<String>,
    pub items: Vec<SceneItem>,
}

impl DiagramScene {
    pub fn to_svg_string(&self, font_css: &str) -> String {
        let w = self.width.max(1.0);
        let h = self.height.max(1.0);
        let mut out = String::with_capacity(4096);
        let _ = write!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w:.1} {h:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" role=\"img\">"
        );
        if let Some(ref title) = self.title {
            let _ = write!(out, "<title>{}</title>", escape_xml(title));
        }
        if !font_css.is_empty() {
            let _ = write!(
                out,
                "<style>text{{font-family:{};}}text.m{{font-family:monospace;}}</style>",
                escape_xml(font_css)
            );
        }
        if let Some(bg) = self.bg {
            let stroke_attr = self
                .border
                .map(|b| format!(" stroke=\"{}\" stroke-width=\"1\"", b.to_css()))
                .unwrap_or_default();
            let _ = write!(
                out,
                "<rect x=\"0.5\" y=\"0.5\" width=\"{:.1}\" height=\"{:.1}\" rx=\"8\" fill=\"{}\"{stroke_attr} />",
                (w - 1.0).max(1.0),
                (h - 1.0).max(1.0),
                bg.to_css()
            );
        }

        for item in &self.items {
            match item {
                SceneItem::Path {
                    cmds,
                    fill,
                    stroke,
                    rule,
                } => {
                    let d = cmds_to_svg_d(cmds);
                    if d.is_empty() {
                        continue;
                    }
                    let fill_str = fill.map_or_else(|| "none".to_string(), |c| c.to_css());
                    let rule_attr = if *rule == FillRule::EvenOdd {
                        " fill-rule=\"evenodd\""
                    } else {
                        ""
                    };
                    let stroke_attr = if let Some((col, sw, dash, cap, join)) = stroke {
                        let mut s = format!(
                            " stroke=\"{}\" stroke-width=\"{sw:.2}\"",
                            col.to_css()
                        );
                        if !dash.is_empty() {
                            let d_str: Vec<String> =
                                dash.iter().map(|v| format!("{v:.1}")).collect();
                            let _ = write!(s, " stroke-dasharray=\"{}\"", d_str.join(" "));
                        }
                        if *cap != LineCap::Butt {
                            let cname = match cap {
                                LineCap::Round => "round",
                                LineCap::Square => "square",
                                LineCap::Butt => "butt",
                            };
                            let _ = write!(s, " stroke-linecap=\"{cname}\"");
                        }
                        if *join != LineJoin::Miter {
                            let jname = match join {
                                LineJoin::Round => "round",
                                LineJoin::Bevel => "bevel",
                                LineJoin::Miter => "miter",
                            };
                            let _ = write!(s, " stroke-linejoin=\"{jname}\"");
                        }
                        s
                    } else {
                        " stroke=\"none\"".to_string()
                    };
                    let _ = write!(
                        out,
                        "<path d=\"{d}\" fill=\"{fill_str}\"{rule_attr}{stroke_attr} />"
                    );
                }
                SceneItem::Text {
                    x,
                    baseline_y,
                    lines,
                    line_height,
                    anchor,
                    role,
                    size,
                    color,
                    angle_deg,
                } => {
                    if lines.is_empty() {
                        continue;
                    }
                    let anc = match anchor {
                        TextAnchor::Start => "start",
                        TextAnchor::Middle => "middle",
                        TextAnchor::End => "end",
                    };
                    let weight = match role {
                        FontRole::Bold | FontRole::BoldItalic | FontRole::MonoBold => {
                            " font-weight=\"700\""
                        }
                        _ => "",
                    };
                    let style = match role {
                        FontRole::Italic | FontRole::BoldItalic => " font-style=\"italic\"",
                        _ => "",
                    };
                    let mono_cls = match role {
                        FontRole::Mono | FontRole::MonoBold => " class=\"m\"",
                        _ => "",
                    };
                    let rot = if angle_deg.abs() > 0.05 {
                        format!(" transform=\"rotate({angle_deg:.2} {x:.2} {baseline_y:.2})\"")
                    } else {
                        String::new()
                    };
                    let _ = write!(
                        out,
                        "<text{mono_cls} x=\"{x:.2}\" y=\"{baseline_y:.2}\" text-anchor=\"{anc}\" font-size=\"{size:.2}\" fill=\"{}\"{weight}{style}{rot}>",
                        color.to_css()
                    );
                    if lines.len() == 1 {
                        out.push_str(&escape_xml(&lines[0]));
                    } else {
                        for (idx, line) in lines.iter().enumerate() {
                            if idx == 0 {
                                let _ = write!(out, "<tspan x=\"{x:.2}\">{}</tspan>", escape_xml(line));
                            } else {
                                let _ = write!(
                                    out,
                                    "<tspan x=\"{x:.2}\" dy=\"{line_height:.2}\">{}</tspan>",
                                    escape_xml(line)
                                );
                            }
                        }
                    }
                    out.push_str("</text>");
                }
            }
        }
        out.push_str("</svg>");
        out
    }

    pub fn to_vector_scene(
        &self,
        dst_x: f32,
        dst_y: f32,
        dst_w: f32,
        dst_h: f32,
        fonts: &FontSet,
    ) -> VectorScene {
        let w = self.width.max(1.0);
        let h = self.height.max(1.0);
        let s = (dst_w / w).min(dst_h / h);
        let ox = dst_x + (dst_w - w * s) * 0.5;
        let oy = dst_y + (dst_h - h * s) * 0.5;
        let xform = Transform2D::translate(ox, oy).concat(Transform2D::scale(s, s));

        let mut ops = Vec::with_capacity(self.items.len() + 4);
        if let Some(bg) = self.bg {
            let bg_cmds = transform_path(
                &rect_to_path(0.5, 0.5, (w - 1.0).max(1.0), (h - 1.0).max(1.0), 8.0, 8.0),
                xform,
            );
            ops.push(VectorOp::Path {
                cmds: bg_cmds,
                fill: Some(PathFill {
                    paint: Paint::Solid(bg),
                    rule: FillRule::NonZero,
                }),
                stroke: self.border.map(|b| PathStroke {
                    paint: Paint::Solid(b),
                    width: s,
                    cap: LineCap::Butt,
                    join: LineJoin::Miter,
                    miter_limit: 4.0,
                    dash_array: Vec::new(),
                    dash_offset: 0.0,
                }),
            });
        }

        for item in &self.items {
            match item {
                SceneItem::Path {
                    cmds,
                    fill,
                    stroke,
                    rule,
                } => {
                    let t_cmds = transform_path(cmds, xform);
                    ops.push(VectorOp::Path {
                        cmds: t_cmds,
                        fill: fill.map(|c| PathFill {
                            paint: Paint::Solid(c),
                            rule: *rule,
                        }),
                        stroke: stroke.as_ref().map(|(c, sw, dash, cap, join)| PathStroke {
                            paint: Paint::Solid(*c),
                            width: (*sw) * s,
                            cap: *cap,
                            join: *join,
                            miter_limit: 4.0,
                            dash_array: dash.iter().map(|d| d * s).collect(),
                            dash_offset: 0.0,
                        }),
                    });
                }
                SceneItem::Text {
                    x,
                    baseline_y,
                    lines,
                    line_height,
                    anchor,
                    role,
                    size,
                    color,
                    angle_deg,
                } => {
                    let face = fonts.face(*role);
                    let rad = angle_deg.to_radians();
                    let (sin_a, cos_a) = rad.sin_cos();
                    let linear = [cos_a, sin_a, -sin_a, cos_a];

                    for (idx, line) in lines.iter().enumerate() {
                        if line.trim().is_empty() {
                            continue;
                        }
                        let tw = face.measure_text_pt(line, *size);
                        let dx_local = match anchor {
                            TextAnchor::Start => 0.0,
                            TextAnchor::Middle => -tw * 0.5,
                            TextAnchor::End => -tw,
                        };
                        let dy_local = idx as f32 * *line_height;
                        let lx = x + cos_a * dx_local - sin_a * dy_local;
                        let ly = baseline_y + sin_a * dx_local + cos_a * dy_local;
                        let (px, py) = xform.apply_point(lx, ly);
                        ops.push(VectorOp::Text {
                            x: px,
                            baseline_y: py,
                            linear,
                            text: line.clone(),
                            role: *role,
                            size: (*size) * s,
                            color: *color,
                            underline: false,
                            line_through: false,
                        });
                    }
                }
            }
        }

        VectorScene {
            width: dst_w,
            height: dst_h,
            ops,
        }
    }
}

pub fn split_label_lines(raw: &str) -> Vec<String> {
    let norm = raw
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("<br>", "\n")
        .replace("\\n", "\n");
    let lines: Vec<String> = norm.lines().map(|l| l.trim().to_string()).collect();
    if lines.is_empty() {
        vec![String::new()]
    } else {
        lines
    }
}

pub fn measure_text_block(
    fonts: &FontSet,
    lines: &[String],
    role: FontRole,
    size: f32,
    line_height_factor: f32,
) -> (f32, f32, f32) {
    let face = fonts.face(role);
    let lh = size * line_height_factor;
    let max_w = lines
        .iter()
        .map(|l| face.measure_text_pt(l, size))
        .fold(0.0f32, f32::max);
    let total_h = (lines.len().max(1) as f32) * lh;
    (max_w, total_h, lh)
}

pub fn centered_text_item(
    cx: f32,
    cy: f32,
    lines: Vec<String>,
    role: FontRole,
    size: f32,
    color: Rgba,
    fonts: &FontSet,
) -> SceneItem {
    let lh = size * 1.25;
    let n = lines.len().max(1) as f32;
    let asc = size * fonts.face(role).ascender_ratio();
    let block_h = (n - 1.0) * lh + size;
    let first_baseline = cy - block_h * 0.5 + asc * 0.88;
    SceneItem::Text {
        x: cx,
        baseline_y: first_baseline,
        lines,
        line_height: lh,
        anchor: TextAnchor::Middle,
        role,
        size,
        color,
        angle_deg: 0.0,
    }
}

pub fn rounded_polyline_cmds(pts: &[(f32, f32)], radius: f32) -> Vec<PathCmd> {
    if pts.len() < 2 {
        return Vec::new();
    }
    if pts.len() == 2 || radius <= 0.5 {
        let mut cmds = vec![PathCmd::MoveTo(pts[0].0, pts[0].1)];
        for &p in &pts[1..] {
            cmds.push(PathCmd::LineTo(p.0, p.1));
        }
        return cmds;
    }

    let mut cmds = vec![PathCmd::MoveTo(pts[0].0, pts[0].1)];
    for i in 1..pts.len() - 1 {
        let prev = pts[i - 1];
        let cur = pts[i];
        let next = pts[i + 1];
        let d1 = (cur.0 - prev.0).hypot(cur.1 - prev.1);
        let d2 = (next.0 - cur.0).hypot(next.1 - cur.1);
        let r = radius.min(d1 * 0.45).min(d2 * 0.45);
        if r <= 0.5 {
            cmds.push(PathCmd::LineTo(cur.0, cur.1));
            continue;
        }
        let u1 = ((cur.0 - prev.0) / d1, (cur.1 - prev.1) / d1);
        let u2 = ((next.0 - cur.0) / d2, (next.1 - cur.1) / d2);
        let p_in = (cur.0 - u1.0 * r, cur.1 - u1.1 * r);
        let p_out = (cur.0 + u2.0 * r, cur.1 + u2.1 * r);
        cmds.push(PathCmd::LineTo(p_in.0, p_in.1));
        cmds.push(PathCmd::QuadTo(cur.0, cur.1, p_out.0, p_out.1));
    }
    let last = *pts.last().unwrap();
    cmds.push(PathCmd::LineTo(last.0, last.1));
    cmds
}

pub fn smooth_curve_cmds(pts: &[(f32, f32)]) -> Vec<PathCmd> {
    if pts.len() < 2 {
        return Vec::new();
    }
    if pts.len() == 2 {
        return vec![
            PathCmd::MoveTo(pts[0].0, pts[0].1),
            PathCmd::LineTo(pts[1].0, pts[1].1),
        ];
    }
    let mut cmds = vec![PathCmd::MoveTo(pts[0].0, pts[0].1)];
    for i in 0..pts.len() - 1 {
        let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = if i + 2 < pts.len() { pts[i + 2] } else { p2 };
        let c1 = (
            p1.0 + (p2.0 - p0.0) / 6.0,
            p1.1 + (p2.1 - p0.1) / 6.0,
        );
        let c2 = (
            p2.0 - (p3.0 - p1.0) / 6.0,
            p2.1 - (p3.1 - p1.1) / 6.0,
        );
        cmds.push(PathCmd::CubicTo(c1.0, c1.1, c2.0, c2.1, p2.0, p2.1));
    }
    cmds
}

pub fn build_arrow_marker(
    tip: (f32, f32),
    dir_angle_rad: f32,
    kind: ArrowHead,
    stroke_color: Rgba,
    bg_color: Rgba,
    stroke_w: f32,
    scale: f32,
) -> Vec<SceneItem> {
    if kind == ArrowHead::None {
        return Vec::new();
    }
    let (s, c) = dir_angle_rad.sin_cos();
    let map = |lx: f32, ly: f32| -> (f32, f32) {
        (
            tip.0 + (lx * c - ly * s) * scale,
            tip.1 + (lx * s + ly * c) * scale,
        )
    };
    let mut out = Vec::new();
    match kind {
        ArrowHead::None => {}
        ArrowHead::Triangle => {
            let p0 = map(0.0, 0.0);
            let p1 = map(-9.5, -4.0);
            let p2 = map(-7.5, 0.0);
            let p3 = map(-9.5, 4.0);
            out.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(p0.0, p0.1),
                    PathCmd::LineTo(p1.0, p1.1),
                    PathCmd::LineTo(p2.0, p2.1),
                    PathCmd::LineTo(p3.0, p3.1),
                    PathCmd::Close,
                ],
                fill: Some(stroke_color),
                stroke: None,
                rule: FillRule::NonZero,
            });
        }
        ArrowHead::OpenTriangle => {
            let p0 = map(0.0, 0.0);
            let p1 = map(-10.0, -4.8);
            let p2 = map(-10.0, 4.8);
            out.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(p0.0, p0.1),
                    PathCmd::LineTo(p1.0, p1.1),
                    PathCmd::LineTo(p2.0, p2.1),
                    PathCmd::Close,
                ],
                fill: Some(bg_color),
                stroke: Some((stroke_color, stroke_w, Vec::new(), LineCap::Round, LineJoin::Round)),
                rule: FillRule::NonZero,
            });
        }
        ArrowHead::OpenArrow => {
            let p1 = map(-8.5, -4.2);
            let p0 = map(0.0, 0.0);
            let p2 = map(-8.5, 4.2);
            out.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(p1.0, p1.1),
                    PathCmd::LineTo(p0.0, p0.1),
                    PathCmd::LineTo(p2.0, p2.1),
                ],
                fill: None,
                stroke: Some((stroke_color, stroke_w.max(1.4), Vec::new(), LineCap::Round, LineJoin::Round)),
                rule: FillRule::NonZero,
            });
        }
        ArrowHead::Circle => {
            let center = map(-4.0, 0.0);
            let r = 3.8 * scale;
            out.push(SceneItem::Path {
                cmds: markdawn_svg::path::ellipse_to_path(center.0, center.1, r, r),
                fill: Some(bg_color),
                stroke: Some((stroke_color, stroke_w.max(1.3), Vec::new(), LineCap::Butt, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
        }
        ArrowHead::Cross => {
            let a1 = map(-8.0, -4.0);
            let a2 = map(-1.0, 4.0);
            let b1 = map(-8.0, 4.0);
            let b2 = map(-1.0, -4.0);
            out.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(a1.0, a1.1),
                    PathCmd::LineTo(a2.0, a2.1),
                    PathCmd::MoveTo(b1.0, b1.1),
                    PathCmd::LineTo(b2.0, b2.1),
                ],
                fill: None,
                stroke: Some((stroke_color, stroke_w.max(1.6), Vec::new(), LineCap::Round, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
        }
        ArrowHead::FilledDiamond | ArrowHead::OpenDiamond => {
            let p0 = map(0.0, 0.0);
            let p1 = map(-6.0, -4.2);
            let p2 = map(-12.0, 0.0);
            let p3 = map(-6.0, 4.2);
            out.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(p0.0, p0.1),
                    PathCmd::LineTo(p1.0, p1.1),
                    PathCmd::LineTo(p2.0, p2.1),
                    PathCmd::LineTo(p3.0, p3.1),
                    PathCmd::Close,
                ],
                fill: Some(if kind == ArrowHead::FilledDiamond { stroke_color } else { bg_color }),
                stroke: Some((stroke_color, stroke_w, Vec::new(), LineCap::Round, LineJoin::Round)),
                rule: FillRule::NonZero,
            });
        }
        ArrowHead::CrowOne => {
            let a1 = map(-5.0, -5.0);
            let a2 = map(-5.0, 5.0);
            let b1 = map(-9.0, -5.0);
            let b2 = map(-9.0, 5.0);
            out.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(a1.0, a1.1),
                    PathCmd::LineTo(a2.0, a2.1),
                    PathCmd::MoveTo(b1.0, b1.1),
                    PathCmd::LineTo(b2.0, b2.1),
                ],
                fill: None,
                stroke: Some((stroke_color, stroke_w.max(1.3), Vec::new(), LineCap::Round, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
        }
        ArrowHead::CrowZeroOne => {
            let b1 = map(-5.0, -5.0);
            let b2 = map(-5.0, 5.0);
            out.push(SceneItem::Path {
                cmds: vec![PathCmd::MoveTo(b1.0, b1.1), PathCmd::LineTo(b2.0, b2.1)],
                fill: None,
                stroke: Some((stroke_color, stroke_w.max(1.3), Vec::new(), LineCap::Round, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
            let c = map(-10.5, 0.0);
            out.push(SceneItem::Path {
                cmds: markdawn_svg::path::ellipse_to_path(c.0, c.1, 3.4 * scale, 3.4 * scale),
                fill: Some(bg_color),
                stroke: Some((stroke_color, stroke_w.max(1.3), Vec::new(), LineCap::Butt, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
        }
        ArrowHead::CrowMany => {
            let root = map(-9.0, 0.0);
            let t = map(0.0, -5.5);
            let m = map(0.0, 0.0);
            let b = map(0.0, 5.5);
            let bar1 = map(-9.0, -5.0);
            let bar2 = map(-9.0, 5.0);
            out.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(root.0, root.1),
                    PathCmd::LineTo(t.0, t.1),
                    PathCmd::MoveTo(root.0, root.1),
                    PathCmd::LineTo(m.0, m.1),
                    PathCmd::MoveTo(root.0, root.1),
                    PathCmd::LineTo(b.0, b.1),
                    PathCmd::MoveTo(bar1.0, bar1.1),
                    PathCmd::LineTo(bar2.0, bar2.1),
                ],
                fill: None,
                stroke: Some((stroke_color, stroke_w.max(1.3), Vec::new(), LineCap::Round, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
        }
        ArrowHead::CrowZeroMany => {
            let root = map(-9.0, 0.0);
            let t = map(0.0, -5.5);
            let m = map(0.0, 0.0);
            let b = map(0.0, 5.5);
            out.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(root.0, root.1),
                    PathCmd::LineTo(t.0, t.1),
                    PathCmd::MoveTo(root.0, root.1),
                    PathCmd::LineTo(m.0, m.1),
                    PathCmd::MoveTo(root.0, root.1),
                    PathCmd::LineTo(b.0, b.1),
                ],
                fill: None,
                stroke: Some((stroke_color, stroke_w.max(1.3), Vec::new(), LineCap::Round, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
            let c = map(-12.5, 0.0);
            out.push(SceneItem::Path {
                cmds: markdawn_svg::path::ellipse_to_path(c.0, c.1, 3.4 * scale, 3.4 * scale),
                fill: Some(bg_color),
                stroke: Some((stroke_color, stroke_w.max(1.3), Vec::new(), LineCap::Butt, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
        }
    }
    out
}

fn cmds_to_svg_d(cmds: &[PathCmd]) -> String {
    let mut d = String::new();
    for &c in cmds {
        if !d.is_empty() {
            d.push(' ');
        }
        match c {
            PathCmd::MoveTo(x, y) => {
                let _ = write!(d, "M{x:.2} {y:.2}");
            }
            PathCmd::LineTo(x, y) => {
                let _ = write!(d, "L{x:.2} {y:.2}");
            }
            PathCmd::QuadTo(cx, cy, x, y) => {
                let _ = write!(d, "Q{cx:.2} {cy:.2} {x:.2} {y:.2}");
            }
            PathCmd::CubicTo(cx1, cy1, cx2, cy2, x, y) => {
                let _ = write!(d, "C{cx1:.2} {cy1:.2} {cx2:.2} {cy2:.2} {x:.2} {y:.2}");
            }
            PathCmd::Close => d.push('Z'),
        }
    }
    d
}

pub fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}
