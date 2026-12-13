use std::f32::consts::PI;

use markdawn_font::{FontRole, FontSet};
use markdawn_style::Rgba;
use markdawn_svg::{FillRule, LineCap, LineJoin, PathCmd, TextAnchor, path::rect_to_path};

use crate::canvas::{DiagramScene, SceneItem, centered_text_item};
use crate::config::EffectiveConfig;
use crate::flowchart::{strip_mermaid_comment, strip_quotes};

pub fn render_pie(
    body: &str,
    cfg: &EffectiveConfig,
    fonts: &FontSet,
) -> Result<DiagramScene, String> {
    let mut title = cfg.title.clone();
    let mut show_data = false;
    let mut slices: Vec<(String, f32)> = Vec::new();

    let mut parsed_header = false;
    for raw in body.lines() {
        let line = strip_mermaid_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if !parsed_header {
            parsed_header = true;
            if line.to_ascii_lowercase().contains("showdata") {
                show_data = true;
            }
            continue;
        }
        if let Some(t) = line.strip_prefix("title ") {
            title = Some(strip_quotes(t.trim()));
            continue;
        }
        if line.eq_ignore_ascii_case("showData") {
            show_data = true;
            continue;
        }
        if let Some((lbl_raw, val_raw)) = line.split_once(':') {
            let lbl = strip_quotes(lbl_raw.trim());
            if let Ok(v) = val_raw.trim().parse::<f32>()
                && v > 0.0
            {
                slices.push((lbl, v));
            }
        }
    }

    if slices.is_empty() {
        return Err("Pie chart has no positive slices".to_string());
    }

    let sum: f32 = slices.iter().map(|s| s.1).sum();
    let fs = cfg.font_size;
    let pal = &cfg.palette;
    let pad = cfg.padding;
    let title_h = title.as_ref().map_or(0.0, |_| fs * 2.0);
    let radius = 92.0f32;
    let cx = pad + radius + 6.0;
    let cy = pad + title_h + radius + 6.0;

    let mut max_legend_w = 0.0f32;
    let legend_rows: Vec<String> = slices
        .iter()
        .map(|(lbl, val)| {
            let pct = (*val / sum) * 100.0;
            let row = if show_data {
                format!("{lbl} ({val} / {pct:.1}%)")
            } else {
                format!("{lbl} ({pct:.1}%)")
            };
            max_legend_w = max_legend_w.max(fonts.face(FontRole::Regular).measure_text_pt(&row, fs * 0.92));
            row
        })
        .collect();

    let legend_x = cx + radius + 28.0;
    let total_w = legend_x + 20.0 + max_legend_w + pad;
    let legend_h = slices.len() as f32 * (fs * 1.75);
    let total_h = (pad + title_h + radius * 2.0 + 12.0 + pad).max(pad + title_h + legend_h + pad);

    let mut items = Vec::new();
    if let Some(ref t) = title {
        items.push(centered_text_item(
            total_w * 0.5,
            pad + fs * 0.7,
            vec![t.clone()],
            FontRole::Bold,
            fs * 1.15,
            pal.primary_text,
            fonts,
        ));
    }

    let mut angle = -PI * 0.5;
    for (idx, (_, val)) in slices.iter().enumerate() {
        let sweep = (*val / sum) * 2.0 * PI;
        let col = pal.series[idx % pal.series.len()];
        let cmds = pie_sector_path(cx, cy, radius, angle, sweep);
        items.push(SceneItem::Path {
            cmds,
            fill: Some(col),
            stroke: Some((pal.bg, 1.5, Vec::new(), LineCap::Round, LineJoin::Round)),
            rule: FillRule::NonZero,
        });

        let pct = (*val / sum) * 100.0;
        if pct >= 5.5 {
            let mid = angle + sweep * 0.5;
            let lx = cx + radius * 0.62 * mid.cos();
            let ly = cy + radius * 0.62 * mid.sin();
            let luma = f32::from(col.r) * 0.299 + f32::from(col.g) * 0.587 + f32::from(col.b) * 0.114;
            let txt_col = if luma < 145.0 {
                Rgba::rgb(255, 255, 255)
            } else {
                Rgba::rgb(24, 24, 27)
            };
            items.push(centered_text_item(
                lx,
                ly,
                vec![format!("{pct:.0}%")],
                FontRole::Bold,
                fs * 0.88,
                txt_col,
                fonts,
            ));
        }

        // Legend entry
        let ly = pad + title_h + 14.0 + idx as f32 * (fs * 1.75);
        items.push(SceneItem::Path {
            cmds: rect_to_path(legend_x, ly, 12.0, 12.0, 3.0, 3.0),
            fill: Some(col),
            stroke: None,
            rule: FillRule::NonZero,
        });
        let asc = fs * 0.92 * fonts.face(FontRole::Regular).ascender_ratio();
        items.push(SceneItem::Text {
            x: legend_x + 18.0,
            baseline_y: ly + 6.0 - fs * 0.46 + asc * 0.9,
            lines: vec![legend_rows[idx].clone()],
            line_height: fs * 1.2,
            anchor: TextAnchor::Start,
            role: FontRole::Regular,
            size: fs * 0.92,
            color: pal.primary_text,
            angle_deg: 0.0,
        });

        angle += sweep;
    }

    Ok(DiagramScene {
        width: total_w,
        height: total_h,
        bg: if cfg.transparent_bg { None } else { Some(pal.bg) },
        border: None,
        title,
        items,
    })
}

fn pie_sector_path(cx: f32, cy: f32, r: f32, start: f32, sweep: f32) -> Vec<PathCmd> {
    if sweep >= 2.0 * PI - 1e-4 {
        return markdawn_svg::path::ellipse_to_path(cx, cy, r, r);
    }
    let segs = ((sweep / (PI * 0.5)).ceil() as usize).clamp(1, 8);
    let delta = sweep / segs as f32;
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();
    let mut cmds = vec![
        PathCmd::MoveTo(cx, cy),
        PathCmd::LineTo(cx + r * start.cos(), cy + r * start.sin()),
    ];
    for i in 0..segs {
        let t1 = start + i as f32 * delta;
        let t2 = t1 + delta;
        let (s1, c1v) = t1.sin_cos();
        let (s2, c2v) = t2.sin_cos();
        let cp1 = (cx + r * (c1v - alpha * s1), cy + r * (s1 + alpha * c1v));
        let cp2 = (cx + r * (c2v + alpha * s2), cy + r * (s2 - alpha * c2v));
        let ep = (cx + r * c2v, cy + r * s2);
        cmds.push(PathCmd::CubicTo(cp1.0, cp1.1, cp2.0, cp2.1, ep.0, ep.1));
    }
    cmds.push(PathCmd::Close);
    cmds
}
