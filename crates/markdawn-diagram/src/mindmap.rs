use markdawn_font::{FontRole, FontSet};
use markdawn_style::Rgba;
use markdawn_svg::{FillRule, LineCap, LineJoin, PathCmd, path::{ellipse_to_path, rect_to_path}};

use crate::canvas::{DiagramScene, SceneItem, centered_text_item, measure_text_block, split_label_lines};
use crate::config::EffectiveConfig;
use crate::flowchart::{strip_mermaid_comment, strip_quotes};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MmShape {
    Default,
    Circle,
    Rounded,
    Rect,
    Hexagon,
}

#[derive(Debug, Clone)]
struct MmNode {
    label: String,
    shape: MmShape,
    children: Vec<usize>,
    w: f32,
    h: f32,
    subtree_h: f32,
    x: f32,
    y: f32,
    branch_idx: usize,
}

pub fn render_mindmap(
    body: &str,
    cfg: &EffectiveConfig,
    fonts: &FontSet,
) -> Result<DiagramScene, String> {
    let mut nodes: Vec<MmNode> = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new(); // (indent, node_idx)

    let mut parsed_header = false;
    for raw in body.lines() {
        let no_cmt = strip_mermaid_comment(raw);
        let trimmed = no_cmt.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !parsed_header {
            parsed_header = true;
            continue;
        }
        if trimmed.starts_with("::icon(") || trimmed.starts_with(":::") {
            continue;
        }
        let indent = no_cmt.len() - no_cmt.trim_start().len();
        let (label, shape) = parse_mm_label(trimmed);
        let idx = nodes.len();
        nodes.push(MmNode {
            label,
            shape,
            children: Vec::new(),
            w: 0.0,
            h: 0.0,
            subtree_h: 0.0,
            x: 0.0,
            y: 0.0,
            branch_idx: 0,
        });

        while let Some(&(top_ind, _)) = stack.last() {
            if top_ind >= indent {
                stack.pop();
            } else {
                break;
            }
        }
        if let Some(&(_, parent_idx)) = stack.last() {
            nodes[parent_idx].children.push(idx);
        }
        stack.push((indent, idx));
    }

    if nodes.is_empty() {
        return Err("Mindmap has no nodes".to_string());
    }

    let fs = cfg.font_size;
    for nd in &mut nodes {
        let lines = split_label_lines(&nd.label);
        let (tw, th, _) = measure_text_block(fonts, &lines, FontRole::Bold, fs, 1.2);
        if nd.shape == MmShape::Circle {
            let d = tw.max(th) + 24.0;
            nd.w = d;
            nd.h = d;
        } else {
            nd.w = (tw + 26.0).max(60.0);
            nd.h = (th + 14.0).max(30.0);
        }
    }

    fn assign_branch(nodes: &mut [MmNode], idx: usize, b: usize) {
        nodes[idx].branch_idx = b;
        let children = nodes[idx].children.clone();
        for (ci, ch) in children.into_iter().enumerate() {
            let next_b = if idx == 0 { ci } else { b };
            assign_branch(nodes, ch, next_b);
        }
    }
    assign_branch(&mut nodes, 0, 0);

    let v_gap = 14.0;
    let h_gap = 42.0;

    fn calc_subtree_h(nodes: &mut [MmNode], idx: usize, v_gap: f32) -> f32 {
        let children = nodes[idx].children.clone();
        if children.is_empty() {
            nodes[idx].subtree_h = nodes[idx].h;
            return nodes[idx].h;
        }
        let mut sum = 0.0f32;
        for (i, ch) in children.iter().enumerate() {
            if i > 0 {
                sum += v_gap;
            }
            sum += calc_subtree_h(nodes, *ch, v_gap);
        }
        let sh = sum.max(nodes[idx].h);
        nodes[idx].subtree_h = sh;
        sh
    }
    calc_subtree_h(&mut nodes, 0, v_gap);

    fn layout_tree(nodes: &mut [MmNode], idx: usize, x: f32, y_top: f32, h_gap: f32, v_gap: f32) {
        let sh = nodes[idx].subtree_h;
        nodes[idx].x = x;
        nodes[idx].y = y_top + (sh - nodes[idx].h) * 0.5;
        let child_x = x + nodes[idx].w + h_gap;
        let children = nodes[idx].children.clone();
        let mut cy = y_top;
        for ch in children {
            layout_tree(nodes, ch, child_x, cy, h_gap, v_gap);
            cy += nodes[ch].subtree_h + v_gap;
        }
    }
    let pad = cfg.padding;
    let title_h = cfg.title.as_ref().map_or(0.0, |_| fs * 1.8);
    layout_tree(&mut nodes, 0, pad, pad + title_h, h_gap, v_gap);

    let total_w = nodes.iter().map(|n| n.x + n.w).fold(0.0f32, f32::max) + pad;
    let total_h = nodes.iter().map(|n| n.y + n.h).fold(0.0f32, f32::max) + pad;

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

    // Branches
    for p in &nodes {
        for &ch in &p.children {
            let c = &nodes[ch];
            let x1 = p.x + p.w;
            let y1 = p.y + p.h * 0.5;
            let x2 = c.x;
            let y2 = c.y + c.h * 0.5;
            let mx = (x1 + x2) * 0.5;
            let col = pal.series[c.branch_idx % pal.series.len()];
            items.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(x1, y1),
                    PathCmd::CubicTo(mx, y1, mx, y2, x2, y2),
                ],
                fill: None,
                stroke: Some((col, 2.0, Vec::new(), LineCap::Round, LineJoin::Round)),
                rule: FillRule::NonZero,
            });
        }
    }

    // Nodes
    for (idx, nd) in nodes.iter().enumerate() {
        let col = pal.series[nd.branch_idx % pal.series.len()];
        let (fill, border, txt) = if idx == 0 {
            (pal.primary_border, pal.primary_border, Rgba::rgb(255, 255, 255))
        } else {
            (pal.surface, col, pal.primary_text)
        };
        let cmds = match nd.shape {
            MmShape::Circle => ellipse_to_path(nd.x + nd.w * 0.5, nd.y + nd.h * 0.5, nd.w * 0.5, nd.h * 0.5),
            MmShape::Rect => rect_to_path(nd.x, nd.y, nd.w, nd.h, 2.0, 2.0),
            MmShape::Hexagon => {
                let dx = 10.0;
                let cy = nd.y + nd.h * 0.5;
                vec![
                    PathCmd::MoveTo(nd.x + dx, nd.y),
                    PathCmd::LineTo(nd.x + nd.w - dx, nd.y),
                    PathCmd::LineTo(nd.x + nd.w, cy),
                    PathCmd::LineTo(nd.x + nd.w - dx, nd.y + nd.h),
                    PathCmd::LineTo(nd.x + dx, nd.y + nd.h),
                    PathCmd::LineTo(nd.x, cy),
                    PathCmd::Close,
                ]
            }
            MmShape::Rounded | MmShape::Default => rect_to_path(nd.x, nd.y, nd.w, nd.h, nd.h * 0.45, nd.h * 0.45),
        };
        items.push(SceneItem::Path {
            cmds,
            fill: Some(fill),
            stroke: Some((border, 1.6, Vec::new(), LineCap::Round, LineJoin::Round)),
            rule: FillRule::NonZero,
        });
        items.push(centered_text_item(
            nd.x + nd.w * 0.5,
            nd.y + nd.h * 0.5,
            split_label_lines(&nd.label),
            if idx == 0 { FontRole::Bold } else { FontRole::Regular },
            fs,
            txt,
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

fn parse_mm_label(s: &str) -> (String, MmShape) {
    let t = s.trim();
    let patterns: &[(&str, &str, MmShape)] = &[
        ("((", "))", MmShape::Circle),
        ("{{", "}}", MmShape::Hexagon),
        ("))", "((", MmShape::Rounded),
        ("(", ")", MmShape::Rounded),
        ("[", "]", MmShape::Rect),
    ];
    for &(o, c, sh) in patterns {
        if let Some(rest) = t.strip_prefix(o)
            && let Some(inner) = rest.strip_suffix(c)
        {
            return (strip_quotes(inner.trim()), sh);
        }
        // Handle `id((label))`
        if let Some(pos) = t.find(o)
            && t.ends_with(c)
        {
            let inner = &t[pos + o.len()..t.len() - c.len()];
            return (strip_quotes(inner.trim()), sh);
        }
    }
    (strip_quotes(t), MmShape::Default)
}
