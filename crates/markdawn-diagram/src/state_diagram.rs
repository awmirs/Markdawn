use std::collections::BTreeMap;

use markdawn_font::{FontRole, FontSet};
use markdawn_style::DiagramCurve;
use markdawn_svg::{
    FillRule, LineCap, LineJoin, path::{ellipse_to_path, rect_to_path},
};

use crate::canvas::{
    ArrowHead, DiagramScene, SceneItem, build_arrow_marker, centered_text_item,
    measure_text_block, rounded_polyline_cmds, smooth_curve_cmds, split_label_lines,
};
use crate::config::EffectiveConfig;
use crate::flowchart::{strip_mermaid_comment, strip_quotes};
use crate::sugiyama::{
    GraphClusterInput, GraphDir, GraphEdgeInput, GraphNodeInput, layout_layered_graph,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateKind {
    Normal,
    Start,
    End,
    Choice,
    Bar,
}

#[derive(Debug, Clone)]
struct StateNode {
    label: String,
    kind: StateKind,
    cluster: Option<usize>,
}

#[derive(Debug, Clone)]
struct StateCluster {
    title: String,
    parent: Option<usize>,
}

#[derive(Debug, Clone)]
struct StateTransition {
    from: usize,
    to: usize,
    label: String,
}

pub fn render_state_diagram(
    body: &str,
    cfg: &EffectiveConfig,
    fonts: &FontSet,
) -> Result<DiagramScene, String> {
    let mut dir = GraphDir::Tb;
    let mut nodes: Vec<StateNode> = Vec::new();
    let mut node_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut clusters: Vec<StateCluster> = Vec::new();
    let mut cluster_stack: Vec<usize> = Vec::new();
    let mut edges: Vec<StateTransition> = Vec::new();
    let mut pseudo_counter = 0usize;

    let mut parsed_header = false;
    let mut in_note_block = false;

    for raw_line in body.lines() {
        let line = strip_mermaid_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if !parsed_header {
            parsed_header = true;
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if in_note_block {
            if lower == "end note" {
                in_note_block = false;
            }
            continue;
        }
        if lower.starts_with("note ") {
            if !line.contains(':') {
                in_note_block = true;
            }
            continue;
        }
        if lower == "hide empty description" || line == "--" {
            continue;
        }
        if line == "}" {
            cluster_stack.pop();
            continue;
        }
        if lower.starts_with("direction ")
            && let Some(d) = line.split_whitespace().nth(1)
        {
            dir = match d.to_ascii_uppercase().as_str() {
                "LR" => GraphDir::Lr,
                "RL" => GraphDir::Rl,
                "BT" => GraphDir::Bt,
                _ => GraphDir::Tb,
            };
            continue;
        }

        if lower.starts_with("state ") {
            let rest = line["state".len()..].trim();
            if rest.ends_with('{') {
                let head = rest.trim_end_matches('{').trim();
                let title = if let Some((_, alias)) = head.split_once(" as ") {
                    strip_quotes(alias.trim())
                } else {
                    strip_quotes(head)
                };
                let ci = clusters.len();
                clusters.push(StateCluster {
                    title,
                    parent: cluster_stack.last().copied(),
                });
                cluster_stack.push(ci);
                continue;
            }
            if let Some((desc, id_raw)) = rest.split_once(" as ") {
                let id = id_raw.trim();
                let ni = ensure_state(
                    id,
                    StateKind::Normal,
                    cluster_stack.last().copied(),
                    &mut nodes,
                    &mut node_map,
                    &mut pseudo_counter,
                );
                nodes[ni].label = strip_quotes(desc.trim());
                continue;
            }
            if rest.ends_with("<<choice>>") {
                let id = rest.trim_end_matches("<<choice>>").trim();
                ensure_state(
                    id,
                    StateKind::Choice,
                    cluster_stack.last().copied(),
                    &mut nodes,
                    &mut node_map,
                    &mut pseudo_counter,
                );
                continue;
            }
            if rest.ends_with("<<fork>>") || rest.ends_with("<<join>>") {
                let id = rest
                    .trim_end_matches("<<fork>>")
                    .trim_end_matches("<<join>>")
                    .trim();
                ensure_state(
                    id,
                    StateKind::Bar,
                    cluster_stack.last().copied(),
                    &mut nodes,
                    &mut node_map,
                    &mut pseudo_counter,
                );
                continue;
            }
        }

        if let Some(pos) = line.find("-->") {
            let lhs = line[..pos].trim();
            let rhs_all = line[pos + 3..].trim();
            let (rhs, label) = if let Some((r, l)) = rhs_all.split_once(':') {
                (r.trim(), l.trim().to_string())
            } else {
                (rhs_all, String::new())
            };
            if !lhs.is_empty() && !rhs.is_empty() {
                let from = ensure_state(
                    lhs,
                    if lhs == "[*]" { StateKind::Start } else { StateKind::Normal },
                    cluster_stack.last().copied(),
                    &mut nodes,
                    &mut node_map,
                    &mut pseudo_counter,
                );
                let to = ensure_state(
                    rhs,
                    if rhs == "[*]" { StateKind::End } else { StateKind::Normal },
                    cluster_stack.last().copied(),
                    &mut nodes,
                    &mut node_map,
                    &mut pseudo_counter,
                );
                edges.push(StateTransition { from, to, label });
            }
            continue;
        }

        if let Some((id_raw, desc)) = line.split_once(':') {
            let id = id_raw.trim();
            if !id.is_empty() {
                let ni = ensure_state(
                    id,
                    StateKind::Normal,
                    cluster_stack.last().copied(),
                    &mut nodes,
                    &mut node_map,
                    &mut pseudo_counter,
                );
                nodes[ni].label = strip_quotes(desc.trim());
            }
        }
    }

    if nodes.is_empty() {
        return Err("State diagram has no states".to_string());
    }

    let fs = cfg.font_size;
    let mut node_inputs = Vec::with_capacity(nodes.len());
    let mut node_lines = Vec::with_capacity(nodes.len());
    for nd in &nodes {
        let lines = split_label_lines(&nd.label);
        let (w, h) = match nd.kind {
            StateKind::Start | StateKind::End => (22.0, 22.0),
            StateKind::Choice => (28.0, 28.0),
            StateKind::Bar => (if matches!(dir, GraphDir::Lr | GraphDir::Rl) { 8.0 } else { 72.0 },
                if matches!(dir, GraphDir::Lr | GraphDir::Rl) { 72.0 } else { 8.0 }),
            StateKind::Normal => {
                let (tw, th, _) = measure_text_block(fonts, &lines, FontRole::Regular, fs, 1.25);
                ((tw + 28.0).max(60.0), (th + 16.0).max(34.0))
            }
        };
        node_lines.push(lines);
        node_inputs.push(GraphNodeInput {
            width: w,
            height: h,
            cluster: nd.cluster,
        });
    }

    let cluster_inputs: Vec<GraphClusterInput> = clusters
        .iter()
        .map(|c| GraphClusterInput {
            parent: c.parent,
            title_w: fonts.face(FontRole::Bold).measure_text_pt(&c.title, fs * 0.95),
            title_h: fs * 1.4,
            padding: 16.0,
        })
        .collect();

    let edge_inputs: Vec<GraphEdgeInput> = edges
        .iter()
        .map(|e| {
            if e.label.is_empty() {
                GraphEdgeInput {
                    from: e.from,
                    to: e.to,
                    min_len: 1,
                    label_w: 0.0,
                    label_h: 0.0,
                }
            } else {
                let lines = split_label_lines(&e.label);
                let (lw, lh, _) = measure_text_block(fonts, &lines, FontRole::Regular, fs * 0.86, 1.2);
                GraphEdgeInput {
                    from: e.from,
                    to: e.to,
                    min_len: 1,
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
    let pal = &cfg.palette;
    let mut items = Vec::new();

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

    for (ci, cl) in clusters.iter().enumerate() {
        let cp = layout.clusters[ci];
        if cp.w <= 0.0 || cp.h <= 0.0 {
            continue;
        }
        items.push(SceneItem::Path {
            cmds: rect_to_path(ox + cp.x, oy + cp.y, cp.w, cp.h, 8.0, 8.0),
            fill: Some(pal.cluster_bg),
            stroke: Some((pal.cluster_border, 1.3, Vec::new(), LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
        items.push(centered_text_item(
            ox + cp.x + cp.w * 0.5,
            oy + cp.y + fs * 0.85,
            vec![cl.title.clone()],
            FontRole::Bold,
            fs * 0.95,
            pal.primary_text,
            fonts,
        ));
    }

    for (ei, edge) in edges.iter().enumerate() {
        let route = &layout.edges[ei];
        if route.points.len() < 2 {
            continue;
        }
        let pts: Vec<(f32, f32)> = route.points.iter().map(|&(px, py)| (ox + px, oy + py)).collect();
        let cmds = match cfg.curve {
            DiagramCurve::Smooth => smooth_curve_cmds(&pts),
            DiagramCurve::Orthogonal => rounded_polyline_cmds(&pts, 6.0),
            DiagramCurve::Straight => rounded_polyline_cmds(&pts, 0.0),
        };
        items.push(SceneItem::Path {
            cmds,
            fill: None,
            stroke: Some((pal.line, 1.5, Vec::new(), LineCap::Round, LineJoin::Round)),
            rule: FillRule::NonZero,
        });
        items.extend(build_arrow_marker(
            *pts.last().unwrap(),
            route.end_angle_rad,
            ArrowHead::Triangle,
            pal.line,
            pal.bg,
            1.5,
            1.0,
        ));
        if !edge.label.is_empty()
            && let Some((lx, ly)) = route.label_center
        {
            let lines = split_label_lines(&edge.label);
            let (lw, lh, _) = measure_text_block(fonts, &lines, FontRole::Regular, fs * 0.86, 1.2);
            items.push(SceneItem::Path {
                cmds: rect_to_path(
                    ox + lx - lw * 0.5 - 5.0,
                    oy + ly - lh * 0.5 - 2.0,
                    lw + 10.0,
                    lh + 4.0,
                    4.0,
                    4.0,
                ),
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

    for (ni, nd) in nodes.iter().enumerate() {
        let np = layout.nodes[ni];
        let x = ox + np.x;
        let y = oy + np.y;
        let w = np.w;
        let h = np.h;
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        match nd.kind {
            StateKind::Start => {
                items.push(SceneItem::Path {
                    cmds: ellipse_to_path(cx, cy, 8.5, 8.5),
                    fill: Some(pal.line),
                    stroke: None,
                    rule: FillRule::NonZero,
                });
            }
            StateKind::End => {
                items.push(SceneItem::Path {
                    cmds: ellipse_to_path(cx, cy, 10.0, 10.0),
                    fill: Some(pal.bg),
                    stroke: Some((pal.line, 1.6, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                    rule: FillRule::NonZero,
                });
                items.push(SceneItem::Path {
                    cmds: ellipse_to_path(cx, cy, 5.5, 5.5),
                    fill: Some(pal.line),
                    stroke: None,
                    rule: FillRule::NonZero,
                });
            }
            StateKind::Choice => {
                items.push(SceneItem::Path {
                    cmds: vec![
                        markdawn_svg::PathCmd::MoveTo(cx, y),
                        markdawn_svg::PathCmd::LineTo(x + w, cy),
                        markdawn_svg::PathCmd::LineTo(cx, y + h),
                        markdawn_svg::PathCmd::LineTo(x, cy),
                        markdawn_svg::PathCmd::Close,
                    ],
                    fill: Some(pal.secondary_bg),
                    stroke: Some((pal.primary_border, 1.5, Vec::new(), LineCap::Round, LineJoin::Round)),
                    rule: FillRule::NonZero,
                });
            }
            StateKind::Bar => {
                items.push(SceneItem::Path {
                    cmds: rect_to_path(x, y, w, h, 3.0, 3.0),
                    fill: Some(pal.line),
                    stroke: None,
                    rule: FillRule::NonZero,
                });
            }
            StateKind::Normal => {
                let rad = cfg.look.corner_radius().max(7.0);
                items.push(SceneItem::Path {
                    cmds: rect_to_path(x, y, w, h, rad, rad),
                    fill: Some(pal.primary_bg),
                    stroke: Some((pal.primary_border, 1.5, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                    rule: FillRule::NonZero,
                });
                items.push(centered_text_item(
                    cx,
                    cy,
                    node_lines[ni].clone(),
                    FontRole::Regular,
                    fs,
                    pal.primary_text,
                    fonts,
                ));
            }
        }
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

fn ensure_state(
    id: &str,
    kind: StateKind,
    cluster: Option<usize>,
    nodes: &mut Vec<StateNode>,
    node_map: &mut BTreeMap<String, usize>,
    pseudo_counter: &mut usize,
) -> usize {
    if id == "[*]" {
        *pseudo_counter += 1;
        let idx = nodes.len();
        nodes.push(StateNode {
            label: String::new(),
            kind,
            cluster,
        });
        return idx;
    }
    if let Some(&idx) = node_map.get(id) {
        if kind != StateKind::Normal {
            nodes[idx].kind = kind;
        }
        if nodes[idx].cluster.is_none() {
            nodes[idx].cluster = cluster;
        }
        return idx;
    }
    let idx = nodes.len();
    nodes.push(StateNode {
        label: id.to_string(),
        kind,
        cluster,
    });
    node_map.insert(id.to_string(), idx);
    idx
}
