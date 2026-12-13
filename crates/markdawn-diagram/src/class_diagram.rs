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
use crate::sugiyama::{
    GraphClusterInput, GraphDir, GraphEdgeInput, GraphNodeInput, layout_layered_graph,
};

#[derive(Debug, Clone)]
struct ClassDef {
    display_name: String,
    stereotype: Option<String>,
    attrs: Vec<String>,
    methods: Vec<String>,
    cluster: Option<usize>,
}

#[derive(Debug, Clone)]
struct ClassNamespace {
    title: String,
}

#[derive(Debug, Clone)]
struct ClassRel {
    from: usize,
    to: usize,
    dashed: bool,
    start_head: ArrowHead,
    end_head: ArrowHead,
    label: String,
    card_from: String,
    card_to: String,
}

pub fn render_class_diagram(
    body: &str,
    cfg: &EffectiveConfig,
    fonts: &FontSet,
) -> Result<DiagramScene, String> {
    let mut dir = GraphDir::Tb;
    let mut classes: Vec<ClassDef> = Vec::new();
    let mut class_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut namespaces: Vec<ClassNamespace> = Vec::new();
    let mut cur_ns: Option<usize> = None;
    let mut rels: Vec<ClassRel> = Vec::new();
    let mut cur_class_block: Option<usize> = None;

    let ensure_class = |id_raw: &str,
                        classes: &mut Vec<ClassDef>,
                        class_map: &mut BTreeMap<String, usize>,
                        ns: Option<usize>|
     -> usize {
        let id = strip_quotes(id_raw.trim());
        if let Some(&idx) = class_map.get(&id) {
            if classes[idx].cluster.is_none() {
                classes[idx].cluster = ns;
            }
            return idx;
        }
        let idx = classes.len();
        classes.push(ClassDef {
            display_name: id.clone(),
            stereotype: None,
            attrs: Vec::new(),
            methods: Vec::new(),
            cluster: ns,
        });
        class_map.insert(id, idx);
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

        if let Some(ci) = cur_class_block {
            if line == "}" {
                cur_class_block = None;
                continue;
            }
            if line.starts_with("<<") && line.ends_with(">>") {
                classes[ci].stereotype = Some(line.to_string());
            } else {
                push_member(&mut classes[ci], line);
            }
            continue;
        }

        let lower = line.to_ascii_lowercase();
        if line == "}" {
            cur_ns = None;
            continue;
        }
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
        if lower.starts_with("namespace ") {
            let title = line["namespace".len()..]
                .trim()
                .trim_end_matches('{')
                .trim();
            let idx = namespaces.len();
            namespaces.push(ClassNamespace {
                title: strip_quotes(title),
            });
            cur_ns = Some(idx);
            continue;
        }
        if lower.starts_with("class ") {
            let rest = line["class".len()..].trim();
            let has_open = rest.ends_with('{');
            let head = rest.trim_end_matches('{').trim();
            let (id_part, label_part) = if let Some((l, r)) = head.split_once("[\"") {
                (l.trim(), Some(r.trim_end_matches("\"]").trim().to_string()))
            } else if let Some((l, r)) = head.split_once('~') {
                let generic = r.trim_end_matches('~');
                (l.trim(), Some(format!("{}<{}>", l.trim(), generic)))
            } else {
                (head, None)
            };
            let ci = ensure_class(id_part, &mut classes, &mut class_map, cur_ns);
            if let Some(lbl) = label_part {
                classes[ci].display_name = lbl;
            }
            if has_open {
                cur_class_block = Some(ci);
            }
            continue;
        }
        if line.starts_with("<<")
            && let Some(end_st) = line.find(">>")
        {
            let stereo = line[..end_st + 2].trim().to_string();
            let cname = line[end_st + 2..].trim();
            if !cname.is_empty() {
                let ci = ensure_class(cname, &mut classes, &mut class_map, cur_ns);
                classes[ci].stereotype = Some(stereo);
            }
            continue;
        }
        if lower.starts_with("note ") || lower.starts_with("link ") || lower.starts_with("style ") {
            continue;
        }

        if let Some(rel) = parse_class_relation(line, &mut classes, &mut class_map, cur_ns) {
            rels.push(rel);
            continue;
        }

        if let Some((cname, member)) = line.split_once(':') {
            let c_trim = cname.trim();
            let m_trim = member.trim();
            if !c_trim.is_empty() && !m_trim.is_empty() {
                let ci = ensure_class(c_trim, &mut classes, &mut class_map, cur_ns);
                if m_trim.starts_with("<<") && m_trim.ends_with(">>") {
                    classes[ci].stereotype = Some(m_trim.to_string());
                } else {
                    push_member(&mut classes[ci], m_trim);
                }
            }
        }
    }

    if classes.is_empty() {
        return Err("Class diagram has no classes".to_string());
    }

    let fs = cfg.font_size;
    let mem_fs = (fs * 0.88).max(7.5);
    let mem_lh = mem_fs * 1.32;

    struct BoxLayoutMeta {
        header_h: f32,
        attr_h: f32,
        method_h: f32,
        w: f32,
        h: f32,
    }

    let mut metas = Vec::with_capacity(classes.len());
    let mut node_inputs = Vec::with_capacity(classes.len());
    for c in &classes {
        let mut max_w = fonts.face(FontRole::Bold).measure_text_pt(&c.display_name, fs * 1.02);
        let mut header_h = fs * 1.7;
        if let Some(ref st) = c.stereotype {
            max_w = max_w.max(fonts.face(FontRole::Italic).measure_text_pt(st, mem_fs));
            header_h += mem_fs * 1.2;
        }
        for a in &c.attrs {
            max_w = max_w.max(fonts.face(FontRole::Mono).measure_text_pt(a, mem_fs));
        }
        for m in &c.methods {
            max_w = max_w.max(fonts.face(FontRole::Mono).measure_text_pt(m, mem_fs));
        }
        let empty_members = c.attrs.is_empty() && c.methods.is_empty();
        let attr_h = if empty_members {
            0.0
        } else if c.attrs.is_empty() {
            6.0
        } else {
            c.attrs.len() as f32 * mem_lh + 10.0
        };
        let method_h = if empty_members || c.methods.is_empty() {
            0.0
        } else {
            c.methods.len() as f32 * mem_lh + 10.0
        };
        let w = (max_w + 26.0).max(110.0);
        let h = header_h + attr_h + method_h;
        metas.push(BoxLayoutMeta {
            header_h,
            attr_h,
            method_h,
            w,
            h,
        });
        node_inputs.push(GraphNodeInput {
            width: w,
            height: h,
            cluster: c.cluster,
        });
    }

    let cluster_inputs: Vec<GraphClusterInput> = namespaces
        .iter()
        .map(|ns| GraphClusterInput {
            parent: None,
            title_w: fonts.face(FontRole::Bold).measure_text_pt(&ns.title, fs * 0.95),
            title_h: fs * 1.4,
            padding: 16.0,
        })
        .collect();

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
                let (lw, lh, _) = measure_text_block(fonts, &lines, FontRole::Regular, mem_fs, 1.2);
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
        &cluster_inputs,
        &edge_inputs,
        cfg.node_spacing + 12.0,
        cfg.rank_spacing + 10.0,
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

    for (ci, ns) in namespaces.iter().enumerate() {
        let cp = layout.clusters[ci];
        if cp.w <= 0.0 || cp.h <= 0.0 {
            continue;
        }
        items.push(SceneItem::Path {
            cmds: rect_to_path(ox + cp.x, oy + cp.y, cp.w, cp.h, 6.0, 6.0),
            fill: Some(pal.cluster_bg),
            stroke: Some((pal.cluster_border, 1.2, vec![5.0, 4.0], LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
        items.push(centered_text_item(
            ox + cp.x + cp.w * 0.5,
            oy + cp.y + fs * 0.85,
            vec![ns.title.clone()],
            FontRole::Bold,
            fs * 0.95,
            pal.primary_text,
            fonts,
        ));
    }

    // Relations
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
            stroke: Some((pal.line, 1.5, dash, LineCap::Round, LineJoin::Round)),
            rule: FillRule::NonZero,
        });
        items.extend(build_arrow_marker(
            pts[0],
            route.start_angle_rad,
            rel.start_head,
            pal.line,
            pal.bg,
            1.5,
            1.0,
        ));
        items.extend(build_arrow_marker(
            *pts.last().unwrap(),
            route.end_angle_rad,
            rel.end_head,
            pal.line,
            pal.bg,
            1.5,
            1.0,
        ));

        if !rel.label.is_empty()
            && let Some((lx, ly)) = route.label_center
        {
            let lines = split_label_lines(&rel.label);
            let (lw, lh, _) = measure_text_block(fonts, &lines, FontRole::Regular, mem_fs, 1.2);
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
                mem_fs,
                pal.primary_text,
                fonts,
            ));
        }

        if !rel.card_from.is_empty() {
            let p0 = pts[0];
            let p1 = pts[1];
            let cx = p0.0 + (p1.0 - p0.0).signum() * 14.0;
            let cy = p0.1 + (p1.1 - p0.1).signum() * 12.0;
            items.push(centered_text_item(
                cx,
                cy,
                vec![rel.card_from.clone()],
                FontRole::Bold,
                mem_fs * 0.9,
                pal.primary_text,
                fonts,
            ));
        }
        if !rel.card_to.is_empty() {
            let pn = *pts.last().unwrap();
            let pn1 = pts[pts.len() - 2];
            let cx = pn.0 + (pn1.0 - pn.0).signum() * 16.0;
            let cy = pn.1 + (pn1.1 - pn.1).signum() * 14.0;
            items.push(centered_text_item(
                cx,
                cy,
                vec![rel.card_to.clone()],
                FontRole::Bold,
                mem_fs * 0.9,
                pal.primary_text,
                fonts,
            ));
        }
    }

    // Class cards
    let rad = cfg.look.corner_radius().min(6.0);
    for (ci, c) in classes.iter().enumerate() {
        let np = layout.nodes[ci];
        let meta = &metas[ci];
        let x = ox + np.x;
        let y = oy + np.y;
        let w = meta.w;
        let h = meta.h;

        items.push(SceneItem::Path {
            cmds: rect_to_path(x, y, w, h, rad, rad),
            fill: Some(pal.primary_bg),
            stroke: Some((pal.primary_border, 1.5, Vec::new(), LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });

        let div1 = y + meta.header_h;
        let div2 = div1 + meta.attr_h;
        let mut div_cmds = Vec::new();
        if meta.attr_h > 0.0 || meta.method_h > 0.0 {
            div_cmds.push(PathCmd::MoveTo(x, div1));
            div_cmds.push(PathCmd::LineTo(x + w, div1));
        }
        if meta.method_h > 0.0 {
            div_cmds.push(PathCmd::MoveTo(x, div2));
            div_cmds.push(PathCmd::LineTo(x + w, div2));
        }
        if !div_cmds.is_empty() {
            items.push(SceneItem::Path {
                cmds: div_cmds,
                fill: None,
                stroke: Some((pal.primary_border, 1.1, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
        }

        if let Some(ref st) = c.stereotype {
            items.push(centered_text_item(
                x + w * 0.5,
                y + mem_fs * 0.9,
                vec![st.clone()],
                FontRole::Italic,
                mem_fs * 0.92,
                pal.primary_text,
                fonts,
            ));
            items.push(centered_text_item(
                x + w * 0.5,
                y + mem_fs * 1.2 + fs * 0.85,
                vec![c.display_name.clone()],
                FontRole::Bold,
                fs * 1.02,
                pal.primary_text,
                fonts,
            ));
        } else {
            items.push(centered_text_item(
                x + w * 0.5,
                y + meta.header_h * 0.5,
                vec![c.display_name.clone()],
                FontRole::Bold,
                fs * 1.02,
                pal.primary_text,
                fonts,
            ));
        }

        let asc = mem_fs * fonts.face(FontRole::Mono).ascender_ratio();
        for (ai, attr) in c.attrs.iter().enumerate() {
            items.push(SceneItem::Text {
                x: x + 10.0,
                baseline_y: div1 + 5.0 + ai as f32 * mem_lh + asc * 0.9,
                lines: vec![attr.clone()],
                line_height: mem_lh,
                anchor: TextAnchor::Start,
                role: FontRole::Mono,
                size: mem_fs,
                color: pal.primary_text,
                angle_deg: 0.0,
            });
        }
        for (mi, meth) in c.methods.iter().enumerate() {
            items.push(SceneItem::Text {
                x: x + 10.0,
                baseline_y: div2 + 5.0 + mi as f32 * mem_lh + asc * 0.9,
                lines: vec![meth.clone()],
                line_height: mem_lh,
                anchor: TextAnchor::Start,
                role: FontRole::Mono,
                size: mem_fs,
                color: pal.primary_text,
                angle_deg: 0.0,
            });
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

fn push_member(c: &mut ClassDef, raw: &str) {
    let t = raw.trim();
    if t.contains('(') && t.contains(')') {
        c.methods.push(t.to_string());
    } else {
        c.attrs.push(t.to_string());
    }
}

fn parse_class_relation(
    line: &str,
    classes: &mut Vec<ClassDef>,
    class_map: &mut BTreeMap<String, usize>,
    ns: Option<usize>,
) -> Option<ClassRel> {
    let (lhs_rhs, label) = if let Some((lr, lbl)) = line.split_once(':') {
        (lr.trim(), lbl.trim().to_string())
    } else {
        (line.trim(), String::new())
    };

    let ops: &[(&str, bool, ArrowHead, ArrowHead)] = &[
        ("<|--", false, ArrowHead::OpenTriangle, ArrowHead::None),
        ("--|>", false, ArrowHead::None, ArrowHead::OpenTriangle),
        ("<|..", true, ArrowHead::OpenTriangle, ArrowHead::None),
        ("..|>", true, ArrowHead::None, ArrowHead::OpenTriangle),
        ("*--", false, ArrowHead::FilledDiamond, ArrowHead::None),
        ("--*", false, ArrowHead::None, ArrowHead::FilledDiamond),
        ("o--", false, ArrowHead::OpenDiamond, ArrowHead::None),
        ("--o", false, ArrowHead::None, ArrowHead::OpenDiamond),
        ("<--", false, ArrowHead::OpenArrow, ArrowHead::None),
        ("-->", false, ArrowHead::None, ArrowHead::OpenArrow),
        ("<..", true, ArrowHead::OpenArrow, ArrowHead::None),
        ("..>", true, ArrowHead::None, ArrowHead::OpenArrow),
        ("..", true, ArrowHead::None, ArrowHead::None),
        ("--", false, ArrowHead::None, ArrowHead::None),
    ];

    for &(op, dashed, sh, eh) in ops {
        if let Some(pos) = lhs_rhs.find(op) {
            let left = lhs_rhs[..pos].trim();
            let right = lhs_rhs[pos + op.len()..].trim();
            if left.is_empty() || right.is_empty() {
                return None;
            }
            let (from_name, card_from) = split_trailing_card(left);
            let (card_to, to_name) = split_leading_card(right);
            if from_name.is_empty() || to_name.is_empty() {
                return None;
            }

            let mut ensure = |n: &str| -> usize {
                let id = strip_quotes(n);
                if let Some(&idx) = class_map.get(&id) {
                    idx
                } else {
                    let idx = classes.len();
                    classes.push(ClassDef {
                        display_name: id.clone(),
                        stereotype: None,
                        attrs: Vec::new(),
                        methods: Vec::new(),
                        cluster: ns,
                    });
                    class_map.insert(id, idx);
                    idx
                }
            };
            let from = ensure(from_name);
            let to = ensure(to_name);
            return Some(ClassRel {
                from,
                to,
                dashed,
                start_head: sh,
                end_head: eh,
                label,
                card_from,
                card_to,
            });
        }
    }
    None
}

fn split_trailing_card(s: &str) -> (&str, String) {
    let t = s.trim();
    if let Some(without) = t.strip_suffix('"')
        && let Some(q) = without.rfind('"')
    {
        return (without[..q].trim(), without[q + 1..].to_string());
    }
    (t, String::new())
}

fn split_leading_card(s: &str) -> (String, &str) {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix('"')
        && let Some(q) = rest.find('"')
    {
        return (rest[..q].to_string(), rest[q + 1..].trim());
    }
    (String::new(), t)
}
