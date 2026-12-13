use std::collections::BTreeMap;

use markdawn_font::{FontRole, FontSet};
use markdawn_style::DiagramCurve;
use markdawn_svg::{
    FillRule, LineCap, LineJoin, PathCmd, TextAnchor, path::rect_to_path,
};

use crate::canvas::{
    ArrowHead, DiagramScene, SceneItem, build_arrow_marker, centered_text_item,
    measure_text_block, rounded_polyline_cmds, smooth_curve_cmds, split_label_lines,
};
use crate::config::EffectiveConfig;
use crate::flowchart::{strip_mermaid_comment, strip_quotes};
use crate::sugiyama::{GraphDir, GraphEdgeInput, GraphNodeInput, layout_layered_graph};

#[derive(Debug, Clone)]
struct ErAttr {
    ty: String,
    name: String,
    key: String,
}

#[derive(Debug, Clone)]
struct ErEntity {
    name: String,
    attrs: Vec<ErAttr>,
}

#[derive(Debug, Clone)]
struct ErRel {
    from: usize,
    to: usize,
    dashed: bool,
    left_card: ArrowHead,
    right_card: ArrowHead,
    label: String,
}

pub fn render_er_diagram(
    body: &str,
    cfg: &EffectiveConfig,
    fonts: &FontSet,
) -> Result<DiagramScene, String> {
    let mut dir = GraphDir::Tb;
    let mut entities: Vec<ErEntity> = Vec::new();
    let mut ent_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut rels: Vec<ErRel> = Vec::new();
    let mut cur_ent: Option<usize> = None;

    let ensure_ent = |raw: &str,
                      entities: &mut Vec<ErEntity>,
                      ent_map: &mut BTreeMap<String, usize>|
     -> usize {
        let name = strip_quotes(raw.trim());
        if let Some(&idx) = ent_map.get(&name) {
            return idx;
        }
        let idx = entities.len();
        entities.push(ErEntity {
            name: name.clone(),
            attrs: Vec::new(),
        });
        ent_map.insert(name, idx);
        idx
    };

    let mut parsed_header = false;
    for raw_line in body.lines() {
        let line = strip_mermaid_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if !parsed_header {
            parsed_header = true;
            continue;
        }

        if let Some(ei) = cur_ent {
            if line == "}" {
                cur_ent = None;
                continue;
            }
            let toks: Vec<&str> = line.split_whitespace().collect();
            if toks.len() >= 2 {
                let key = toks
                    .get(2)
                    .filter(|t| !t.starts_with('"'))
                    .map_or(String::new(), |t| (*t).to_string());
                entities[ei].attrs.push(ErAttr {
                    ty: toks[0].to_string(),
                    name: toks[1].to_string(),
                    key,
                });
            }
            continue;
        }

        let lower = line.to_ascii_lowercase();
        if lower.starts_with("direction ") {
            if let Some(d) = line.split_whitespace().nth(1) {
                dir = match d.to_ascii_uppercase().as_str() {
                    "LR" => GraphDir::Lr,
                    "RL" => GraphDir::Rl,
                    "BT" => GraphDir::Bt,
                    _ => GraphDir::Tb,
                };
            }
            continue;
        }

        if line.ends_with('{') {
            let name = line.trim_end_matches('{').trim();
            if !name.is_empty() {
                let ei = ensure_ent(name, &mut entities, &mut ent_map);
                cur_ent = Some(ei);
            }
            continue;
        }

        if let Some(rel) = parse_er_rel(line, &mut entities, &mut ent_map) {
            rels.push(rel);
        }
    }

    if entities.is_empty() {
        return Err("ER diagram has no entities".to_string());
    }

    let fs = cfg.font_size;
    let row_fs = (fs * 0.86).max(7.5);
    let row_h = row_fs * 1.55;
    let header_h = fs * 1.85;

    let mut node_inputs = Vec::with_capacity(entities.len());
    let mut col_widths = Vec::with_capacity(entities.len());
    for ent in &entities {
        let title_w = fonts.face(FontRole::Bold).measure_text_pt(&ent.name, fs);
        let mut max_ty = 0.0f32;
        let mut max_nm = 0.0f32;
        let mut max_key = 0.0f32;
        for a in &ent.attrs {
            max_ty = max_ty.max(fonts.face(FontRole::Mono).measure_text_pt(&a.ty, row_fs));
            max_nm = max_nm.max(fonts.face(FontRole::Regular).measure_text_pt(&a.name, row_fs));
            if !a.key.is_empty() {
                max_key = max_key.max(fonts.face(FontRole::Bold).measure_text_pt(&a.key, row_fs * 0.9));
            }
        }
        let attr_row_w = if ent.attrs.is_empty() {
            0.0
        } else {
            max_ty + max_nm + (if max_key > 0.0 { max_key + 14.0 } else { 0.0 }) + 32.0
        };
        let w = title_w.plus_pad(28.0).max(attr_row_w).max(98.0);
        let h = header_h + if ent.attrs.is_empty() { 0.0 } else { ent.attrs.len() as f32 * row_h + 4.0 };
        col_widths.push((w, h, max_ty, max_nm));
        node_inputs.push(GraphNodeInput {
            width: w,
            height: h,
            cluster: None,
        });
    }

    let edge_inputs: Vec<GraphEdgeInput> = rels
        .iter()
        .map(|r| {
            if r.label.is_empty() {
                GraphEdgeInput {
                    from: r.from,
                    to: r.to,
                    min_len: 1,
                    label_w: 0.0,
                    label_h: 0.0,
                }
            } else {
                let lines = split_label_lines(&r.label);
                let (lw, lh, _) = measure_text_block(fonts, &lines, FontRole::Regular, row_fs, 1.2);
                GraphEdgeInput {
                    from: r.from,
                    to: r.to,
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
        &[],
        &edge_inputs,
        cfg.node_spacing + 14.0,
        cfg.rank_spacing + 14.0,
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

    for (ei, rel) in rels.iter().enumerate() {
        let route = &layout.edges[ei];
        if route.points.len() < 2 {
            continue;
        }
        let pts: Vec<(f32, f32)> = route.points.iter().map(|&(px, py)| (ox + px, oy + py)).collect();
        let dash = if rel.dashed { vec![5.0, 4.0] } else { Vec::new() };
        let cmds = match cfg.curve {
            DiagramCurve::Smooth => smooth_curve_cmds(&pts),
            DiagramCurve::Orthogonal => rounded_polyline_cmds(&pts, 6.0),
            DiagramCurve::Straight => rounded_polyline_cmds(&pts, 0.0),
        };
        items.push(SceneItem::Path {
            cmds,
            fill: None,
            stroke: Some((pal.line, 1.4, dash, LineCap::Round, LineJoin::Round)),
            rule: FillRule::NonZero,
        });
        items.extend(build_arrow_marker(
            pts[0],
            route.start_angle_rad,
            rel.left_card,
            pal.line,
            pal.bg,
            1.4,
            1.0,
        ));
        items.extend(build_arrow_marker(
            *pts.last().unwrap(),
            route.end_angle_rad,
            rel.right_card,
            pal.line,
            pal.bg,
            1.4,
            1.0,
        ));

        if !rel.label.is_empty()
            && let Some((lx, ly)) = route.label_center
        {
            let lines = split_label_lines(&rel.label);
            let (lw, lh, _) = measure_text_block(fonts, &lines, FontRole::Regular, row_fs, 1.2);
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
                row_fs,
                pal.primary_text,
                fonts,
            ));
        }
    }

    let rad = cfg.look.corner_radius().min(6.0);
    for (i, ent) in entities.iter().enumerate() {
        let np = layout.nodes[i];
        let (w, h, max_ty, _) = col_widths[i];
        let x = ox + np.x;
        let y = oy + np.y;

        if !ent.attrs.is_empty() {
            items.push(SceneItem::Path {
                cmds: rect_to_path(x, y, w, h, rad, rad),
                fill: Some(pal.surface),
                stroke: Some((pal.primary_border, 1.4, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
        }
        items.push(SceneItem::Path {
            cmds: rect_to_path(x, y, w, header_h, rad, rad),
            fill: Some(pal.primary_bg),
            stroke: Some((pal.primary_border, 1.4, Vec::new(), LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
        items.push(centered_text_item(
            x + w * 0.5,
            y + header_h * 0.5,
            vec![ent.name.clone()],
            FontRole::Bold,
            fs,
            pal.primary_text,
            fonts,
        ));

        let asc = row_fs * fonts.face(FontRole::Regular).ascender_ratio();
        for (ri, attr) in ent.attrs.iter().enumerate() {
            let ry = y + header_h + ri as f32 * row_h;
            if !ri.is_multiple_of(2) {
                items.push(SceneItem::Path {
                    cmds: rect_to_path(x + 1.0, ry, w - 2.0, row_h, 0.0, 0.0),
                    fill: Some(pal.tertiary_bg),
                    stroke: None,
                    rule: FillRule::NonZero,
                });
            }
            let by = ry + (row_h - row_fs) * 0.5 + asc * 0.9;
            items.push(SceneItem::Text {
                x: x + 9.0,
                baseline_y: by,
                lines: vec![attr.ty.clone()],
                line_height: row_h,
                anchor: TextAnchor::Start,
                role: FontRole::Mono,
                size: row_fs,
                color: pal.primary_border,
                angle_deg: 0.0,
            });
            items.push(SceneItem::Text {
                x: x + 18.0 + max_ty,
                baseline_y: by,
                lines: vec![attr.name.clone()],
                line_height: row_h,
                anchor: TextAnchor::Start,
                role: FontRole::Regular,
                size: row_fs,
                color: pal.primary_text,
                angle_deg: 0.0,
            });
            if !attr.key.is_empty() {
                items.push(SceneItem::Text {
                    x: x + w - 9.0,
                    baseline_y: by,
                    lines: vec![attr.key.clone()],
                    line_height: row_h,
                    anchor: TextAnchor::End,
                    role: FontRole::Bold,
                    size: row_fs * 0.88,
                    color: pal.crit,
                    angle_deg: 0.0,
                });
            }
        }
        let _ = &PathCmd::Close;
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

trait PlusPad {
    fn plus_pad(self, pad: f32) -> f32;
}

impl PlusPad for f32 {
    fn plus_pad(self, pad: f32) -> f32 {
        self + pad
    }
}

fn parse_er_rel(
    line: &str,
    entities: &mut Vec<ErEntity>,
    ent_map: &mut BTreeMap<String, usize>,
) -> Option<ErRel> {
    let (lr, label) = line.split_once(':')?;
    let mut toks = lr.split_whitespace();
    let left = toks.next()?;
    let op = toks.next()?;
    let right = toks.next()?;

    let (sep_pos, dashed) = if let Some(p) = op.find("--") {
        (p, false)
    } else {
        let p = op.find("..")?;
        (p, true)
    };

    let l_sym = &op[..sep_pos];
    let r_sym = &op[sep_pos + 2..];
    let left_card = parse_crow_sym(l_sym)?;
    let right_card = parse_crow_sym(r_sym)?;

    let mut ensure = |raw: &str| -> usize {
        let n = strip_quotes(raw.trim());
        if let Some(&i) = ent_map.get(&n) {
            i
        } else {
            let idx = entities.len();
            entities.push(ErEntity {
                name: n.clone(),
                attrs: Vec::new(),
            });
            ent_map.insert(n, idx);
            idx
        }
    };

    Some(ErRel {
        from: ensure(left),
        to: ensure(right),
        dashed,
        left_card,
        right_card,
        label: strip_quotes(label.trim()),
    })
}

fn parse_crow_sym(sym: &str) -> Option<ArrowHead> {
    match sym {
        "||" => Some(ArrowHead::CrowOne),
        "|o" | "o|" => Some(ArrowHead::CrowZeroOne),
        "}|" | "|{" => Some(ArrowHead::CrowMany),
        "}o" | "o{" => Some(ArrowHead::CrowZeroMany),
        _ => None,
    }
}
