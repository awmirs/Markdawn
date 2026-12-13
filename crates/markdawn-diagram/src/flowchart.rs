use std::collections::BTreeMap;

use markdawn_font::{FontRole, FontSet};
use markdawn_style::{DiagramCurve, Rgba};
use markdawn_svg::{
    FillRule, LineCap, LineJoin, PathCmd,
    path::{ellipse_to_path, rect_to_path},
};

use crate::canvas::{
    ArrowHead, DiagramScene, SceneItem, build_arrow_marker, centered_text_item,
    measure_text_block, rounded_polyline_cmds, smooth_curve_cmds, split_label_lines,
};
use crate::config::{EffectiveConfig, parse_any_color};
use crate::sugiyama::{
    GraphClusterInput, GraphDir, GraphEdgeInput, GraphNodeInput, layout_layered_graph,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum NodeShape {
    #[default]
    Rect,
    Rounded,
    Stadium,
    Subroutine,
    Cylinder,
    Circle,
    DoubleCircle,
    Diamond,
    Hexagon,
    Parallelogram,
    AltParallelogram,
    Trapezoid,
    InvTrapezoid,
    Flag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkLine {
    Solid,
    Dotted,
    Thick,
    Invisible,
}

#[derive(Debug, Clone, Default)]
struct StyleProps {
    fill: Option<Rgba>,
    stroke: Option<Rgba>,
    stroke_width: Option<f32>,
    text_color: Option<Rgba>,
    dashed: bool,
}

#[derive(Debug, Clone)]
struct FlowNode {
    label: String,
    shape: NodeShape,
    cluster: Option<usize>,
    classes: Vec<String>,
    inline_style: StyleProps,
}

#[derive(Debug, Clone)]
struct FlowCluster {
    title: String,
    parent: Option<usize>,
    style: StyleProps,
}

#[derive(Debug, Clone)]
struct FlowEdge {
    from: usize,
    to: usize,
    line: LinkLine,
    start_arrow: ArrowHead,
    end_arrow: ArrowHead,
    min_len: usize,
    label: String,
    override_style: Option<StyleProps>,
}

pub fn render_flowchart(
    body: &str,
    cfg: &EffectiveConfig,
    fonts: &FontSet,
) -> Result<DiagramScene, String> {
    let mut dir = GraphDir::Tb;
    let mut nodes: Vec<FlowNode> = Vec::new();
    let mut node_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut clusters: Vec<FlowCluster> = Vec::new();
    let mut cluster_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut cluster_stack: Vec<usize> = Vec::new();
    let mut edges: Vec<FlowEdge> = Vec::new();
    let mut class_defs: BTreeMap<String, StyleProps> = BTreeMap::new();
    let mut link_styles: BTreeMap<usize, StyleProps> = BTreeMap::new();
    let mut default_link_style: Option<StyleProps> = None;

    let mut parsed_header = false;

    for raw_line in body.lines() {
        let no_comment = strip_mermaid_comment(raw_line).trim();
        if no_comment.is_empty() {
            continue;
        }
        if !parsed_header {
            parsed_header = true;
            let tokens: Vec<&str> = no_comment.split_whitespace().collect();
            if let Some(d_tok) = tokens.get(1) {
                dir = parse_dir(d_tok).unwrap_or(GraphDir::Tb);
            }
            continue;
        }

        for stmt in split_statements(no_comment) {
            let s = stmt.trim();
            if s.is_empty() {
                continue;
            }
            let lower = s.to_ascii_lowercase();
            if lower.starts_with("direction ") {
                if let Some(d_tok) = s.split_whitespace().nth(1)
                    && cluster_stack.is_empty()
                    && let Some(d) = parse_dir(d_tok)
                {
                    dir = d;
                }
                continue;
            }
            if lower == "end" {
                cluster_stack.pop();
                continue;
            }
            if lower.starts_with("subgraph ") || lower == "subgraph" {
                let rest = s["subgraph".len()..].trim();
                let (cid, title) = parse_subgraph_header(rest);
                let parent = cluster_stack.last().copied();
                let idx = clusters.len();
                clusters.push(FlowCluster {
                    title,
                    parent,
                    style: StyleProps::default(),
                });
                cluster_map.insert(cid, idx);
                cluster_stack.push(idx);
                continue;
            }
            if lower.starts_with("classdef ") {
                let rest = s["classdef".len()..].trim();
                if let Some((cname, style_raw)) = rest.split_once(char::is_whitespace) {
                    class_defs.insert(cname.trim().to_string(), parse_style_props(style_raw));
                }
                continue;
            }
            if lower.starts_with("class ") {
                let rest = s["class".len()..].trim();
                if let Some((targets, cname)) = rest.rsplit_once(char::is_whitespace) {
                    let cls = cname.trim().to_string();
                    for tid in targets.split(',') {
                        let id = tid.trim();
                        if let Some(&ni) = node_map.get(id) {
                            nodes[ni].classes.push(cls.clone());
                        }
                    }
                }
                continue;
            }
            if lower.starts_with("style ") {
                let rest = s["style".len()..].trim();
                if let Some((target, style_raw)) = rest.split_once(char::is_whitespace) {
                    let st = parse_style_props(style_raw);
                    let tid = target.trim();
                    if let Some(&ni) = node_map.get(tid) {
                        nodes[ni].inline_style = st;
                    } else if let Some(&ci) = cluster_map.get(tid) {
                        clusters[ci].style = st;
                    }
                }
                continue;
            }
            if lower.starts_with("linkstyle ") {
                let rest = s["linkstyle".len()..].trim();
                if let Some((idx_raw, style_raw)) = rest.split_once(char::is_whitespace) {
                    let st = parse_style_props(style_raw);
                    if idx_raw.eq_ignore_ascii_case("default") {
                        default_link_style = Some(st);
                    } else {
                        for part in idx_raw.split(',') {
                            if let Ok(li) = part.trim().parse::<usize>() {
                                link_styles.insert(li, st.clone());
                            }
                        }
                    }
                }
                continue;
            }
            if lower.starts_with("click ") || lower.starts_with("acc") {
                continue;
            }

            // Parse node/edge chain statement
            parse_flow_statement(
                s,
                cluster_stack.last().copied(),
                &mut nodes,
                &mut node_map,
                &mut edges,
            );
        }
    }

    if nodes.is_empty() {
        return Err("Flowchart has no nodes".to_string());
    }

    // Apply linkStyle overrides
    for (ei, edge) in edges.iter_mut().enumerate() {
        if let Some(st) = link_styles.get(&ei) {
            edge.override_style = Some(st.clone());
        } else if let Some(ref def) = default_link_style {
            edge.override_style = Some(def.clone());
        }
    }

    // Measure nodes
    let mut node_inputs = Vec::with_capacity(nodes.len());
    let mut node_lines: Vec<Vec<String>> = Vec::with_capacity(nodes.len());
    let fs = cfg.font_size;
    for node in &nodes {
        let lines = split_label_lines(&node.label);
        let (tw, th, _) = measure_text_block(fonts, &lines, FontRole::Regular, fs, 1.25);
        let (pad_x, pad_y) = match node.shape {
            NodeShape::Diamond => (tw * 0.45 + 26.0, th * 0.45 + 22.0),
            NodeShape::Circle | NodeShape::DoubleCircle => {
                let d = tw.max(th) + 22.0;
                (d - tw, d - th)
            }
            NodeShape::Hexagon | NodeShape::Parallelogram | NodeShape::AltParallelogram
            | NodeShape::Trapezoid | NodeShape::InvTrapezoid => (34.0, 18.0),
            NodeShape::Cylinder => (26.0, 26.0),
            NodeShape::Subroutine => (32.0, 18.0),
            _ => (26.0, 16.0),
        };
        let mut w = (tw + pad_x).max(44.0);
        let mut h = (th + pad_y).max(32.0);
        if matches!(node.shape, NodeShape::Circle | NodeShape::DoubleCircle) {
            let d = w.max(h);
            w = d;
            h = d;
        }
        node_lines.push(lines);
        node_inputs.push(GraphNodeInput {
            width: w,
            height: h,
            cluster: node.cluster,
        });
    }

    let cluster_inputs: Vec<GraphClusterInput> = clusters
        .iter()
        .map(|c| {
            let tw = if c.title.is_empty() {
                0.0
            } else {
                fonts.face(FontRole::Bold).measure_text_pt(&c.title, fs * 0.95)
            };
            GraphClusterInput {
                parent: c.parent,
                title_w: tw,
                title_h: if c.title.is_empty() { 0.0 } else { fs * 1.4 },
                padding: 16.0,
            }
        })
        .collect();

    let edge_inputs: Vec<GraphEdgeInput> = edges
        .iter()
        .map(|e| {
            if e.label.is_empty() {
                GraphEdgeInput {
                    from: e.from,
                    to: e.to,
                    min_len: e.min_len,
                    label_w: 0.0,
                    label_h: 0.0,
                }
            } else {
                let lines = split_label_lines(&e.label);
                let (lw, lh, _) =
                    measure_text_block(fonts, &lines, FontRole::Regular, fs * 0.88, 1.2);
                GraphEdgeInput {
                    from: e.from,
                    to: e.to,
                    min_len: e.min_len,
                    label_w: lw + 12.0,
                    label_h: lh + 6.0,
                }
            }
        })
        .collect();

    let layout = layout_layered_graph(
        dir,
        &node_inputs,
        &cluster_inputs,
        &edge_inputs,
        cfg.node_spacing,
        cfg.rank_spacing,
        cfg.curve,
    );

    let pad = cfg.padding;
    let title_h = cfg.title.as_ref().map_or(0.0, |_| fs * 1.8);
    let total_w = layout.width + pad * 2.0;
    let total_h = layout.height + pad * 2.0 + title_h;
    let ox = pad;
    let oy = pad + title_h;

    let mut items = Vec::new();
    let pal = &cfg.palette;

    if let Some(ref title) = cfg.title {
        items.push(centered_text_item(
            total_w * 0.5,
            pad + fs * 0.7,
            vec![title.clone()],
            FontRole::Bold,
            fs * 1.15,
            pal.primary_text,
            fonts,
        ));
    }

    // 1. Subgraph / cluster containers
    for (ci, cl) in clusters.iter().enumerate() {
        let cp = layout.clusters[ci];
        if cp.w <= 0.0 || cp.h <= 0.0 {
            continue;
        }
        let fill = cl.style.fill.unwrap_or(pal.cluster_bg);
        let stroke = cl.style.stroke.unwrap_or(pal.cluster_border);
        let sw = cl.style.stroke_width.unwrap_or(1.2);
        let dash = if cl.style.dashed { vec![5.0, 4.0] } else { Vec::new() };
        let rad = cfg.look.corner_radius();
        items.push(SceneItem::Path {
            cmds: rect_to_path(ox + cp.x, oy + cp.y, cp.w, cp.h, rad, rad),
            fill: Some(fill),
            stroke: Some((stroke, sw, dash, LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
        if !cl.title.is_empty() {
            items.push(centered_text_item(
                ox + cp.x + cp.w * 0.5,
                oy + cp.y + fs * 0.85,
                vec![cl.title.clone()],
                FontRole::Bold,
                fs * 0.95,
                cl.style.text_color.unwrap_or(pal.primary_text),
                fonts,
            ));
        }
    }

    // 2. Edges & labels
    for (ei, edge) in edges.iter().enumerate() {
        if edge.line == LinkLine::Invisible {
            continue;
        }
        let route = &layout.edges[ei];
        if route.points.len() < 2 {
            continue;
        }
        let pts: Vec<(f32, f32)> = route.points.iter().map(|&(px, py)| (ox + px, oy + py)).collect();
        let st_col = edge
            .override_style
            .as_ref()
            .and_then(|s| s.stroke)
            .unwrap_or(pal.line);
        let base_w = match edge.line {
            LinkLine::Thick => 2.6,
            _ => 1.5,
        };
        let sw = edge
            .override_style
            .as_ref()
            .and_then(|s| s.stroke_width)
            .unwrap_or(base_w);
        let dash = if edge.line == LinkLine::Dotted
            || edge.override_style.as_ref().is_some_and(|s| s.dashed)
        {
            vec![5.0, 4.0]
        } else {
            Vec::new()
        };

        let cmds = match cfg.curve {
            DiagramCurve::Smooth => smooth_curve_cmds(&pts),
            DiagramCurve::Orthogonal => rounded_polyline_cmds(&pts, 6.0),
            DiagramCurve::Straight => rounded_polyline_cmds(&pts, 0.0),
        };
        items.push(SceneItem::Path {
            cmds,
            fill: None,
            stroke: Some((st_col, sw, dash, LineCap::Round, LineJoin::Round)),
            rule: FillRule::NonZero,
        });

        let tip_start = pts[0];
        let tip_end = *pts.last().unwrap();
        items.extend(build_arrow_marker(
            tip_start,
            route.start_angle_rad,
            edge.start_arrow,
            st_col,
            pal.bg,
            sw,
            1.0,
        ));
        items.extend(build_arrow_marker(
            tip_end,
            route.end_angle_rad,
            edge.end_arrow,
            st_col,
            pal.bg,
            sw,
            1.0,
        ));

        if !edge.label.is_empty()
            && let Some((lx, ly)) = route.label_center
        {
            let lines = split_label_lines(&edge.label);
            let (lw, lh, _) =
                measure_text_block(fonts, &lines, FontRole::Regular, fs * 0.86, 1.2);
            let pw = lw + 10.0;
            let ph = lh + 4.0;
            items.push(SceneItem::Path {
                cmds: rect_to_path(ox + lx - pw * 0.5, oy + ly - ph * 0.5, pw, ph, 4.0, 4.0),
                fill: Some(pal.label_bg),
                stroke: None,
                rule: FillRule::NonZero,
            });
            items.push(centered_text_item(
                ox + lx,
                oy + ly,
                lines,
                FontRole::Regular,
                fs * 0.86,
                pal.primary_text,
                fonts,
            ));
        }
    }

    // 3. Nodes
    for (ni, node) in nodes.iter().enumerate() {
        let np = layout.nodes[ni];
        let x = ox + np.x;
        let y = oy + np.y;
        let w = np.w;
        let h = np.h;

        let mut merged = StyleProps::default();
        for cls in &node.classes {
            if let Some(cd) = class_defs.get(cls) {
                merge_style(&mut merged, cd);
            }
        }
        merge_style(&mut merged, &node.inline_style);

        let fill = merged.fill.unwrap_or(pal.primary_bg);
        let stroke = merged.stroke.unwrap_or(pal.primary_border);
        let sw = merged.stroke_width.unwrap_or(1.5);
        let text_col = merged.text_color.unwrap_or(pal.primary_text);
        let dash = if merged.dashed { vec![4.0, 3.0] } else { Vec::new() };
        let r_base = cfg.look.corner_radius();

        emit_node_shape(
            &mut items,
            node.shape,
            x,
            y,
            w,
            h,
            r_base,
            fill,
            stroke,
            sw,
            dash,
        );
        items.push(centered_text_item(
            x + w * 0.5,
            y + h * 0.5 + if node.shape == NodeShape::Cylinder { 3.0 } else { 0.0 },
            node_lines[ni].clone(),
            FontRole::Regular,
            fs,
            text_col,
            fonts,
        ));
    }

    Ok(DiagramScene {
        width: total_w,
        height: total_h,
        bg: if cfg.transparent_bg { None } else { Some(pal.bg) },
        border: None,
        title: cfg.title.clone(),
        items,
    })
}

#[allow(clippy::too_many_arguments)]
fn emit_node_shape(
    items: &mut Vec<SceneItem>,
    shape: NodeShape,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r_base: f32,
    fill: Rgba,
    stroke: Rgba,
    sw: f32,
    dash: Vec<f32>,
) {
    let st = Some((stroke, sw, dash, LineCap::Round, LineJoin::Round));
    match shape {
        NodeShape::Rect => {
            let r = (r_base * 0.5).min(3.0);
            items.push(SceneItem::Path {
                cmds: rect_to_path(x, y, w, h, r, r),
                fill: Some(fill),
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::Rounded => {
            let r = r_base.max(6.0);
            items.push(SceneItem::Path {
                cmds: rect_to_path(x, y, w, h, r, r),
                fill: Some(fill),
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::Stadium => {
            let r = h * 0.5;
            items.push(SceneItem::Path {
                cmds: rect_to_path(x, y, w, h, r, r),
                fill: Some(fill),
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::Subroutine => {
            items.push(SceneItem::Path {
                cmds: rect_to_path(x, y, w, h, 2.0, 2.0),
                fill: Some(fill),
                stroke: st.clone(),
                rule: FillRule::NonZero,
            });
            items.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(x + 7.0, y),
                    PathCmd::LineTo(x + 7.0, y + h),
                    PathCmd::MoveTo(x + w - 7.0, y),
                    PathCmd::LineTo(x + w - 7.0, y + h),
                ],
                fill: None,
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::Cylinder => {
            let ry = (h * 0.16).clamp(5.0, 10.0);
            let rx = w * 0.5;
            let cx = x + rx;
            const K: f32 = 0.552_284_8;
            let kx = rx * K;
            let ky = ry * K;
            let body = vec![
                PathCmd::MoveTo(x, y + ry),
                PathCmd::CubicTo(x, y + ry - ky, cx - kx, y, cx, y),
                PathCmd::CubicTo(cx + kx, y, x + w, y + ry - ky, x + w, y + ry),
                PathCmd::LineTo(x + w, y + h - ry),
                PathCmd::CubicTo(x + w, y + h - ry + ky, cx + kx, y + h, cx, y + h),
                PathCmd::CubicTo(cx - kx, y + h, x, y + h - ry + ky, x, y + h - ry),
                PathCmd::Close,
            ];
            items.push(SceneItem::Path {
                cmds: body,
                fill: Some(fill),
                stroke: st.clone(),
                rule: FillRule::NonZero,
            });
            let rim = vec![
                PathCmd::MoveTo(x, y + ry),
                PathCmd::CubicTo(x, y + ry + ky, cx - kx, y + ry * 2.0, cx, y + ry * 2.0),
                PathCmd::CubicTo(cx + kx, y + ry * 2.0, x + w, y + ry + ky, x + w, y + ry),
            ];
            items.push(SceneItem::Path {
                cmds: rim,
                fill: None,
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::Circle => {
            let r = w.min(h) * 0.5;
            items.push(SceneItem::Path {
                cmds: ellipse_to_path(x + w * 0.5, y + h * 0.5, r, r),
                fill: Some(fill),
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::DoubleCircle => {
            let r = w.min(h) * 0.5;
            items.push(SceneItem::Path {
                cmds: ellipse_to_path(x + w * 0.5, y + h * 0.5, r, r),
                fill: Some(fill),
                stroke: st.clone(),
                rule: FillRule::NonZero,
            });
            items.push(SceneItem::Path {
                cmds: ellipse_to_path(x + w * 0.5, y + h * 0.5, (r - 4.0).max(2.0), (r - 4.0).max(2.0)),
                fill: None,
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::Diamond => {
            let cx = x + w * 0.5;
            let cy = y + h * 0.5;
            items.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(cx, y),
                    PathCmd::LineTo(x + w, cy),
                    PathCmd::LineTo(cx, y + h),
                    PathCmd::LineTo(x, cy),
                    PathCmd::Close,
                ],
                fill: Some(fill),
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::Hexagon => {
            let dx = (h * 0.35).min(w * 0.2);
            let cy = y + h * 0.5;
            items.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(x + dx, y),
                    PathCmd::LineTo(x + w - dx, y),
                    PathCmd::LineTo(x + w, cy),
                    PathCmd::LineTo(x + w - dx, y + h),
                    PathCmd::LineTo(x + dx, y + h),
                    PathCmd::LineTo(x, cy),
                    PathCmd::Close,
                ],
                fill: Some(fill),
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::Parallelogram | NodeShape::AltParallelogram => {
            let skew = (h * 0.32).min(w * 0.18);
            let (dx_top, dx_bot) = if shape == NodeShape::Parallelogram {
                (skew, 0.0)
            } else {
                (0.0, skew)
            };
            items.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(x + dx_top, y),
                    PathCmd::LineTo(x + w - dx_bot, y),
                    PathCmd::LineTo(x + w - dx_top, y + h),
                    PathCmd::LineTo(x + dx_bot, y + h),
                    PathCmd::Close,
                ],
                fill: Some(fill),
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::Trapezoid => {
            let dx = (h * 0.3).min(w * 0.18);
            items.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(x + dx, y),
                    PathCmd::LineTo(x + w - dx, y),
                    PathCmd::LineTo(x + w, y + h),
                    PathCmd::LineTo(x, y + h),
                    PathCmd::Close,
                ],
                fill: Some(fill),
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::InvTrapezoid => {
            let dx = (h * 0.3).min(w * 0.18);
            items.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(x, y),
                    PathCmd::LineTo(x + w, y),
                    PathCmd::LineTo(x + w - dx, y + h),
                    PathCmd::LineTo(x + dx, y + h),
                    PathCmd::Close,
                ],
                fill: Some(fill),
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
        NodeShape::Flag => {
            let notch = (h * 0.35).min(w * 0.18);
            items.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(x, y),
                    PathCmd::LineTo(x + w, y),
                    PathCmd::LineTo(x + w, y + h),
                    PathCmd::LineTo(x, y + h),
                    PathCmd::LineTo(x + notch, y + h * 0.5),
                    PathCmd::Close,
                ],
                fill: Some(fill),
                stroke: st,
                rule: FillRule::NonZero,
            });
        }
    }
}

fn parse_dir(tok: &str) -> Option<GraphDir> {
    match tok.trim().trim_end_matches(';').to_ascii_uppercase().as_str() {
        "TB" | "TD" => Some(GraphDir::Tb),
        "BT" => Some(GraphDir::Bt),
        "LR" => Some(GraphDir::Lr),
        "RL" => Some(GraphDir::Rl),
        _ => None,
    }
}

fn parse_subgraph_header(rest: &str) -> (String, String) {
    let t = rest.trim();
    if let Some(open) = t.find('[')
        && t.ends_with(']')
    {
        let id = t[..open].trim().to_string();
        let title = strip_quotes(t[open + 1..t.len() - 1].trim());
        return (if id.is_empty() { title.clone() } else { id }, title);
    }
    let clean = strip_quotes(t);
    (clean.clone(), clean)
}

fn parse_flow_statement(
    stmt: &str,
    cur_cluster: Option<usize>,
    nodes: &mut Vec<FlowNode>,
    node_map: &mut BTreeMap<String, usize>,
    edges: &mut Vec<FlowEdge>,
) {
    let tokens = tokenize_flow_chain(stmt);
    if tokens.is_empty() {
        return;
    }

    let mut i = 0usize;
    let Some(mut left_group) = parse_node_group(tokens[0], cur_cluster, nodes, node_map) else {
        return;
    };
    i += 1;

    while i + 1 < tokens.len() {
        let Some(link_spec) = parse_link_spec(tokens[i]) else {
            break;
        };
        let Some(right_group) = parse_node_group(tokens[i + 1], cur_cluster, nodes, node_map) else {
            break;
        };
        for &u in &left_group {
            for &v in &right_group {
                edges.push(FlowEdge {
                    from: u,
                    to: v,
                    line: link_spec.line,
                    start_arrow: link_spec.start_arrow,
                    end_arrow: link_spec.end_arrow,
                    min_len: link_spec.min_len,
                    label: link_spec.label.clone(),
                    override_style: None,
                });
            }
        }
        left_group = right_group;
        i += 2;
    }
}

struct LinkSpec {
    line: LinkLine,
    start_arrow: ArrowHead,
    end_arrow: ArrowHead,
    min_len: usize,
    label: String,
}

fn parse_node_group(
    raw: &str,
    cur_cluster: Option<usize>,
    nodes: &mut Vec<FlowNode>,
    node_map: &mut BTreeMap<String, usize>,
) -> Option<Vec<usize>> {
    let mut ids = Vec::new();
    for part in split_outside_brackets(raw, '&') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some(id) = upsert_node(p, cur_cluster, nodes, node_map) {
            ids.push(id);
        }
    }
    (!ids.is_empty()).then_some(ids)
}

fn upsert_node(
    raw: &str,
    cur_cluster: Option<usize>,
    nodes: &mut Vec<FlowNode>,
    node_map: &mut BTreeMap<String, usize>,
) -> Option<usize> {
    let (core, inline_cls) = if let Some((c, cls)) = split_outside_brackets_once(raw, ":::") {
        (c.trim(), Some(cls.trim().to_string()))
    } else {
        (raw.trim(), None)
    };
    if core.is_empty() {
        return None;
    }
    let (id, shape_opt, label_opt) = parse_node_decl(core);
    if id.is_empty() {
        return None;
    }
    if let Some(&existing) = node_map.get(&id) {
        if let Some(sh) = shape_opt {
            nodes[existing].shape = sh;
        }
        if let Some(lb) = label_opt {
            nodes[existing].label = lb;
        }
        if let Some(c) = inline_cls {
            nodes[existing].classes.push(c);
        }
        if nodes[existing].cluster.is_none() {
            nodes[existing].cluster = cur_cluster;
        }
        return Some(existing);
    }
    let idx = nodes.len();
    let mut classes = Vec::new();
    if let Some(c) = inline_cls {
        classes.push(c);
    }
    nodes.push(FlowNode {
        label: label_opt.unwrap_or_else(|| id.clone()),
        shape: shape_opt.unwrap_or(NodeShape::Rect),
        cluster: cur_cluster,
        classes,
        inline_style: StyleProps::default(),
    });
    node_map.insert(id, idx);
    Some(idx)
}

fn parse_node_decl(core: &str) -> (String, Option<NodeShape>, Option<String>) {
    let delim_pos = core.find(['[', '(', '{', '>']);
    let Some(pos) = delim_pos else {
        return (core.to_string(), None, None);
    };
    let id = core[..pos].trim().to_string();
    let tail = core[pos..].trim();

    let patterns: &[(&str, &str, NodeShape)] = &[
        ("(((", ")))", NodeShape::DoubleCircle),
        ("([", "])", NodeShape::Stadium),
        ("[[", "]]", NodeShape::Subroutine),
        ("[(", ")]", NodeShape::Cylinder),
        ("((", "))", NodeShape::Circle),
        ("{{", "}}", NodeShape::Hexagon),
        ("[/", "/]", NodeShape::Parallelogram),
        ("[\\", "\\]", NodeShape::AltParallelogram),
        ("[/", "\\]", NodeShape::Trapezoid),
        ("[\\", "/]", NodeShape::InvTrapezoid),
        ("[", "]", NodeShape::Rect),
        ("(", ")", NodeShape::Rounded),
        ("{", "}", NodeShape::Diamond),
        (">", "]", NodeShape::Flag),
    ];
    for &(open, close, shape) in patterns {
        if let Some(rest) = tail.strip_prefix(open)
            && let Some(inner) = rest.strip_suffix(close)
        {
            return (id, Some(shape), Some(strip_quotes(inner.trim())));
        }
    }
    (core.to_string(), None, None)
}

/// Splits a statement into `[node_group, link, node_group, link, ...]` tokens.
fn tokenize_flow_chain(stmt: &str) -> Vec<&str> {
    let bytes = stmt.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    let mut tok_start = 0usize;
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    let mut quote: Option<u8> = None;
    let mut pipe = false;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if pipe {
            if b == b'|' {
                pipe = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
                continue;
            }
            b'|' => {
                pipe = true;
                i += 1;
                continue;
            }
            b'(' => {
                paren += 1;
                i += 1;
                continue;
            }
            b')' => {
                paren = (paren - 1).max(0);
                i += 1;
                continue;
            }
            b'[' => {
                bracket += 1;
                i += 1;
                continue;
            }
            b']' => {
                bracket = (bracket - 1).max(0);
                i += 1;
                continue;
            }
            b'{' => {
                brace += 1;
                i += 1;
                continue;
            }
            b'}' => {
                brace = (brace - 1).max(0);
                i += 1;
                continue;
            }
            _ => {}
        }

        if paren == 0
            && bracket == 0
            && brace == 0
            && let Some(link_len) = match_link_at(stmt, i)
        {
            let left = stmt[tok_start..i].trim();
            if !left.is_empty() {
                tokens.push(left);
            }
            tokens.push(stmt[i..i + link_len].trim());
            i += link_len;
            tok_start = i;
            continue;
        }
        let ch_len = stmt[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    let tail = stmt[tok_start..].trim();
    if !tail.is_empty() {
        tokens.push(tail);
    }
    tokens
}

fn match_link_at(s: &str, start: usize) -> Option<usize> {
    let sub = &s[start..];
    // Reject `-->` if preceded by alphanumeric without space only? Actually Mermaid allows `A-->B`!
    // Check `-- text -->`, `-. text .->`, `== text ==>`, and standard arrows (`-->`, `-.->`, `==>`, `~~~`, `---`, etc.)
    let starts_link = sub.starts_with("--")
        || sub.starts_with("-.")
        || sub.starts_with("==")
        || sub.starts_with("~~")
        || sub.starts_with("<--")
        || sub.starts_with("<-.")
        || sub.starts_with("<==")
        || sub.starts_with("o--")
        || sub.starts_with("x--");
    if !starts_link {
        return None;
    }

    // Check inline text form: `-- label -->` / `-. label .->` / `== label ==>`
    for (open, close_pats) in [
        ("-- ", &["-->", "---"][..]),
        ("-. ", &[".->", "-.-"][..]),
        ("== ", &["==>", "==="][..]),
    ] {
        if let Some(after) = sub.strip_prefix(open) {
            let mut best: Option<usize> = None;
            for pat in close_pats {
                if let Some(pos) = after.find(pat) {
                    let end = open.len() + pos + pat.len();
                    if best.is_none_or(|b| end < b) {
                        best = Some(end);
                    }
                }
            }
            if let Some(mut end) = best {
                // Consume trailing extra `-` or `=` if `--->`
                while s.as_bytes().get(start + end).copied() == Some(b'>') {
                    end += 1;
                }
                if let Some(p_len) = match_trailing_pipe(&s[start + end..]) {
                    end += p_len;
                }
                return Some(end);
            }
        }
    }

    // Standard arrow operator characters
    let bytes = sub.as_bytes();
    let mut len = 0usize;
    if matches!(bytes[0], b'<' | b'o' | b'x') {
        len += 1;
    }
    while len < bytes.len() && matches!(bytes[len], b'-' | b'=' | b'.' | b'~') {
        len += 1;
    }
    if len < 2 {
        return None;
    }
    if len < bytes.len() && matches!(bytes[len], b'>' | b'o' | b'x') {
        len += 1;
    }
    if let Some(p_len) = match_trailing_pipe(&sub[len..]) {
        len += p_len;
    }
    Some(len)
}

fn match_trailing_pipe(after: &str) -> Option<usize> {
    let trimmed = after.trim_start();
    let ws = after.len() - trimmed.len();
    if let Some(rest) = trimmed.strip_prefix('|')
        && let Some(end_p) = rest.find('|')
    {
        return Some(ws + 1 + end_p + 1);
    }
    None
}

fn parse_link_spec(raw: &str) -> Option<LinkSpec> {
    let mut s = raw.trim();
    let mut label = String::new();
    if let Some(pipe_idx) = s.find('|')
        && let Some(end_p) = s[pipe_idx + 1..].find('|')
    {
        label = strip_quotes(s[pipe_idx + 1..pipe_idx + 1 + end_p].trim());
        s = s[..pipe_idx].trim();
    }

    // Inline text variants
    for (open, close_pats, line) in [
        ("-- ", &["-->", "---"][..], LinkLine::Solid),
        ("-. ", &[".->", "-.-"][..], LinkLine::Dotted),
        ("== ", &["==>", "==="][..], LinkLine::Thick),
    ] {
        if let Some(after) = s.strip_prefix(open) {
            for pat in close_pats {
                if let Some(inner) = after.strip_suffix(pat) {
                    let end_arrow = if pat.ends_with('>') {
                        ArrowHead::Triangle
                    } else {
                        ArrowHead::None
                    };
                    return Some(LinkSpec {
                        line,
                        start_arrow: ArrowHead::None,
                        end_arrow,
                        min_len: 1,
                        label: strip_quotes(inner.trim()),
                    });
                }
            }
        }
    }

    let line = if s.contains('~') {
        LinkLine::Invisible
    } else if s.contains('.') {
        LinkLine::Dotted
    } else if s.contains('=') {
        LinkLine::Thick
    } else if s.contains('-') {
        LinkLine::Solid
    } else {
        return None;
    };

    let start_arrow = match s.as_bytes().first().copied() {
        Some(b'<') => ArrowHead::Triangle,
        Some(b'o') => ArrowHead::Circle,
        Some(b'x') => ArrowHead::Cross,
        _ => ArrowHead::None,
    };
    let end_arrow = match s.as_bytes().last().copied() {
        Some(b'>') => ArrowHead::Triangle,
        Some(b'o') => ArrowHead::Circle,
        Some(b'x') => ArrowHead::Cross,
        _ => ArrowHead::None,
    };
    let dash_count = s.bytes().filter(|&b| matches!(b, b'-' | b'=')).count();
    let min_len = if dash_count >= 4 { 2 } else { 1 };

    Some(LinkSpec {
        line,
        start_arrow,
        end_arrow,
        min_len,
        label,
    })
}

fn parse_style_props(raw: &str) -> StyleProps {
    let mut sp = StyleProps::default();
    for item in raw.split(',') {
        let Some((k, v)) = item.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "fill" => sp.fill = parse_any_color(val),
            "stroke" => sp.stroke = parse_any_color(val),
            "stroke-width" => {
                sp.stroke_width = val.trim_end_matches("px").parse::<f32>().ok();
            }
            "color" => sp.text_color = parse_any_color(val),
            "stroke-dasharray" => sp.dashed = !val.is_empty() && val != "0" && val != "none",
            _ => {}
        }
    }
    sp
}

fn merge_style(dst: &mut StyleProps, src: &StyleProps) {
    if src.fill.is_some() {
        dst.fill = src.fill;
    }
    if src.stroke.is_some() {
        dst.stroke = src.stroke;
    }
    if src.stroke_width.is_some() {
        dst.stroke_width = src.stroke_width;
    }
    if src.text_color.is_some() {
        dst.text_color = src.text_color;
    }
    if src.dashed {
        dst.dashed = true;
    }
}

pub fn strip_mermaid_comment(line: &str) -> &str {
    let mut quote: Option<u8> = None;
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        if let Some(q) = quote {
            if bytes[i] == q {
                quote = None;
            }
        } else if bytes[i] == b'"' || bytes[i] == b'\'' {
            quote = Some(bytes[i]);
        } else if bytes[i] == b'%' && bytes[i + 1] == b'%' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn split_statements(line: &str) -> Vec<&str> {
    split_outside_brackets(line, ';')
}

fn split_outside_brackets(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (idx, ch) in s.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            c if c == sep && depth == 0 => {
                out.push(&s[start..idx]);
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

fn split_outside_brackets_once<'a>(s: &'a str, pat: &str) -> Option<(&'a str, &'a str)> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (idx, ch) in s.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            _ if depth == 0 && s[idx..].starts_with(pat) => {
                return Some((&s[..idx], &s[idx + pat.len()..]));
            }
            _ => {}
        }
    }
    None
}

pub fn strip_quotes(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}
