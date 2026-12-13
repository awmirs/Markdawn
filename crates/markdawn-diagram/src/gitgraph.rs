use std::collections::BTreeMap;

use markdawn_font::{FontRole, FontSet};
use markdawn_style::Rgba;
use markdawn_svg::{
    FillRule, LineCap, LineJoin, PathCmd, TextAnchor, path::{ellipse_to_path, rect_to_path},
};

use crate::canvas::{DiagramScene, SceneItem, centered_text_item};
use crate::config::EffectiveConfig;
use crate::flowchart::{strip_mermaid_comment, strip_quotes};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommitType {
    Normal,
    Reverse,
    Highlight,
}

#[derive(Debug, Clone)]
struct GitCommit {
    col: usize,
    lane: usize,
    id: String,
    tag: Option<String>,
    ty: CommitType,
    parents: Vec<usize>,
}

pub fn render_gitgraph(
    body: &str,
    cfg: &EffectiveConfig,
    fonts: &FontSet,
) -> Result<DiagramScene, String> {
    let mut branches: Vec<String> = vec!["main".to_string()];
    let mut branch_map: BTreeMap<String, usize> = BTreeMap::from([("main".to_string(), 0usize)]);
    let mut branch_head: Vec<Option<usize>> = vec![None];
    let mut cur_branch = 0usize;
    let mut commits: Vec<GitCommit> = Vec::new();
    let mut commit_by_id: BTreeMap<String, usize> = BTreeMap::new();
    let mut seq = 0usize;

    let mut parsed_header = false;
    for raw in body.lines() {
        let line = strip_mermaid_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if !parsed_header {
            parsed_header = true;
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("branch ") {
            let name = strip_quotes(line[7..].trim());
            if let std::collections::btree_map::Entry::Vacant(e) = branch_map.entry(name.clone()) {
                let bi = branches.len();
                branches.push(name);
                e.insert(bi);
                branch_head.push(branch_head[cur_branch]);
                cur_branch = bi;
            }
            continue;
        }
        if lower.starts_with("checkout ") || lower.starts_with("switch ") {
            let name = strip_quotes(line.split_whitespace().nth(1).unwrap_or("main"));
            if let Some(&bi) = branch_map.get(&name) {
                cur_branch = bi;
            }
            continue;
        }
        if lower.starts_with("commit") {
            seq += 1;
            let id = extract_prop(line, "id:").unwrap_or_else(|| format!("c{seq}"));
            let tag = extract_prop(line, "tag:");
            let ty = match extract_prop(line, "type:")
                .unwrap_or_default()
                .to_ascii_uppercase()
                .as_str()
            {
                "REVERSE" => CommitType::Reverse,
                "HIGHLIGHT" => CommitType::Highlight,
                _ => CommitType::Normal,
            };
            let parents = branch_head[cur_branch].into_iter().collect();
            let idx = commits.len();
            commits.push(GitCommit {
                col: idx,
                lane: cur_branch,
                id: id.clone(),
                tag,
                ty,
                parents,
            });
            commit_by_id.insert(id, idx);
            branch_head[cur_branch] = Some(idx);
            continue;
        }
        if lower.starts_with("merge ") {
            let src_name = strip_quotes(line.split_whitespace().nth(1).unwrap_or(""));
            if let Some(&src_bi) = branch_map.get(&src_name) {
                seq += 1;
                let id = extract_prop(line, "id:").unwrap_or_else(|| format!("m{seq}"));
                let tag = extract_prop(line, "tag:");
                let mut parents = Vec::new();
                if let Some(p1) = branch_head[cur_branch] {
                    parents.push(p1);
                }
                if let Some(p2) = branch_head[src_bi]
                    && !parents.contains(&p2)
                {
                    parents.push(p2);
                }
                let idx = commits.len();
                commits.push(GitCommit {
                    col: idx,
                    lane: cur_branch,
                    id: id.clone(),
                    tag,
                    ty: CommitType::Normal,
                    parents,
                });
                commit_by_id.insert(id, idx);
                branch_head[cur_branch] = Some(idx);
            }
            continue;
        }
        if lower.starts_with("cherry-pick")
            && let Some(src_id) = extract_prop(line, "id:")
            && let Some(&src_idx) = commit_by_id.get(&src_id)
        {
            seq += 1;
            let mut parents = Vec::new();
            if let Some(p1) = branch_head[cur_branch] {
                parents.push(p1);
            }
            parents.push(src_idx);
            let idx = commits.len();
            let id = format!("cp{seq}");
            commits.push(GitCommit {
                col: idx,
                lane: cur_branch,
                id: id.clone(),
                tag: None,
                ty: CommitType::Highlight,
                parents,
            });
            commit_by_id.insert(id, idx);
            branch_head[cur_branch] = Some(idx);
        }
    }

    if commits.is_empty() {
        return Err("Git graph has no commits".to_string());
    }

    let fs = cfg.font_size;
    let pad = cfg.padding;
    let title_h = cfg.title.as_ref().map_or(0.0, |_| fs * 1.8);
    let label_w = branches
        .iter()
        .map(|b| fonts.face(FontRole::Bold).measure_text_pt(b, fs * 0.92))
        .fold(54.0f32, f32::max)
        + 24.0;
    let lane_h = 46.0f32;
    let start_x = pad + label_w + 22.0;
    let start_y = pad + title_h + 24.0;
    let mut col_x = Vec::with_capacity(commits.len());
    let mut cur_cx = start_x;
    let mut prev_half = 0.0f32;
    for (idx, c) in commits.iter().enumerate() {
        let id_w = fonts.face(FontRole::Mono).measure_text_pt(&c.id, fs * 0.78);
        let tag_w = c.tag.as_ref().map_or(0.0, |t| {
            fonts.face(FontRole::Bold).measure_text_pt(t, fs * 0.76) + 12.0
        });
        let half = (id_w.max(tag_w) * 0.5).max(20.0);
        if idx == 0 {
            cur_cx += (half - 20.0).max(0.0);
        } else {
            cur_cx += (prev_half + half + 14.0).max(54.0);
        }
        col_x.push(cur_cx);
        prev_half = half;
    }
    let total_w = col_x.last().copied().unwrap_or(start_x) + prev_half + pad + 16.0;
    let total_h = start_y + branches.len() as f32 * lane_h + 18.0 + pad;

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

    // Branch swimlanes & pills
    for (bi, bname) in branches.iter().enumerate() {
        let ly = start_y + bi as f32 * lane_h;
        let col = pal.series[bi % pal.series.len()];
        items.push(SceneItem::Path {
            cmds: vec![
                PathCmd::MoveTo(start_x - 10.0, ly),
                PathCmd::LineTo(total_w - pad, ly),
            ],
            fill: None,
            stroke: Some((pal.cluster_border, 0.9, vec![3.0, 3.0], LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
        items.push(SceneItem::Path {
            cmds: rect_to_path(pad, ly - 11.0, label_w - 8.0, 22.0, 5.0, 5.0),
            fill: Some(col),
            stroke: None,
            rule: FillRule::NonZero,
        });
        items.push(centered_text_item(
            pad + (label_w - 8.0) * 0.5,
            ly,
            vec![bname.clone()],
            FontRole::Bold,
            fs * 0.86,
            Rgba::rgb(255, 255, 255),
            fonts,
        ));
    }

    // Commit links
    for c in &commits {
        let cx = col_x[c.col];
        let cy = start_y + c.lane as f32 * lane_h;
        for &pi in &c.parents {
            let p = &commits[pi];
            let px = col_x[p.col];
            let py = start_y + p.lane as f32 * lane_h;
            let line_col = if p.lane == c.lane {
                pal.series[c.lane % pal.series.len()]
            } else {
                pal.series[p.lane.max(c.lane) % pal.series.len()]
            };
            let cmds = if (py - cy).abs() < 0.5 {
                vec![PathCmd::MoveTo(px, py), PathCmd::LineTo(cx, cy)]
            } else {
                let mx = (px + cx) * 0.5;
                vec![
                    PathCmd::MoveTo(px, py),
                    PathCmd::CubicTo(mx, py, mx, cy, cx, cy),
                ]
            };
            items.push(SceneItem::Path {
                cmds,
                fill: None,
                stroke: Some((line_col, 2.4, Vec::new(), LineCap::Round, LineJoin::Round)),
                rule: FillRule::NonZero,
            });
        }
    }

    // Commit dots, IDs & tag badges
    for c in &commits {
        let cx = col_x[c.col];
        let cy = start_y + c.lane as f32 * lane_h;
        let col = pal.series[c.lane % pal.series.len()];
        match c.ty {
            CommitType::Normal => {
                items.push(SceneItem::Path {
                    cmds: ellipse_to_path(cx, cy, 8.0, 8.0),
                    fill: Some(col),
                    stroke: Some((pal.bg, 2.0, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                    rule: FillRule::NonZero,
                });
            }
            CommitType::Highlight => {
                items.push(SceneItem::Path {
                    cmds: rect_to_path(cx - 8.5, cy - 8.5, 17.0, 17.0, 3.0, 3.0),
                    fill: Some(col),
                    stroke: Some((pal.primary_text, 2.0, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                    rule: FillRule::NonZero,
                });
            }
            CommitType::Reverse => {
                items.push(SceneItem::Path {
                    cmds: ellipse_to_path(cx, cy, 8.5, 8.5),
                    fill: Some(pal.bg),
                    stroke: Some((col, 2.0, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                    rule: FillRule::NonZero,
                });
                items.push(SceneItem::Path {
                    cmds: vec![
                        PathCmd::MoveTo(cx - 4.0, cy - 4.0),
                        PathCmd::LineTo(cx + 4.0, cy + 4.0),
                        PathCmd::MoveTo(cx - 4.0, cy + 4.0),
                        PathCmd::LineTo(cx + 4.0, cy - 4.0),
                    ],
                    fill: None,
                    stroke: Some((col, 1.6, Vec::new(), LineCap::Round, LineJoin::Miter)),
                    rule: FillRule::NonZero,
                });
            }
        }
        items.push(SceneItem::Text {
            x: cx,
            baseline_y: cy + 20.0,
            lines: vec![c.id.clone()],
            line_height: fs,
            anchor: TextAnchor::Middle,
            role: FontRole::Mono,
            size: fs * 0.78,
            color: pal.primary_text,
            angle_deg: 0.0,
        });
        if let Some(ref tag) = c.tag {
            let tw = fonts.face(FontRole::Bold).measure_text_pt(tag, fs * 0.76) + 10.0;
            items.push(SceneItem::Path {
                cmds: rect_to_path(cx - tw * 0.5, cy - 26.0, tw, 15.0, 4.0, 4.0),
                fill: Some(pal.note_bg),
                stroke: Some((pal.note_border, 1.0, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
            items.push(centered_text_item(
                cx,
                cy - 18.5,
                vec![tag.clone()],
                FontRole::Bold,
                fs * 0.76,
                pal.note_text,
                fonts,
            ));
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

fn extract_prop(line: &str, key: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let idx = lower.find(key)?;
    let rest = line[idx + key.len()..].trim_start();
    if let Some(q) = rest.strip_prefix('"')
        && let Some(end) = q.find('"')
    {
        return Some(q[..end].to_string());
    }
    if let Some(q) = rest.strip_prefix('\'')
        && let Some(end) = q.find('\'')
    {
        return Some(q[..end].to_string());
    }
    rest.split_whitespace().next().map(|s| s.trim_matches(',').to_string())
}
