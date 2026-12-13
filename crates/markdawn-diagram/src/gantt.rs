use std::collections::BTreeMap;

use markdawn_font::{FontRole, FontSet};
use markdawn_svg::{FillRule, LineCap, LineJoin, PathCmd, TextAnchor, path::rect_to_path};

use crate::canvas::{DiagramScene, SceneItem, centered_text_item};
use crate::config::EffectiveConfig;
use crate::flowchart::{strip_mermaid_comment, strip_quotes};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskStatus {
    Normal,
    Done,
    Active,
    Crit,
    Milestone,
}

#[derive(Debug, Clone)]
struct GanttTask {
    section: usize,
    name: String,
    id: Option<String>,
    status: TaskStatus,
    start_day: f32,
    dur_days: f32,
    after_id: Option<String>,
}

pub fn render_gantt(
    body: &str,
    cfg: &EffectiveConfig,
    fonts: &FontSet,
) -> Result<DiagramScene, String> {
    let mut title = cfg.title.clone();
    let mut sections: Vec<String> = Vec::new();
    let mut tasks: Vec<GanttTask> = Vec::new();
    let mut id_end_day: BTreeMap<String, f32> = BTreeMap::new();
    let mut base_epoch_days: Option<i64> = None;
    let mut last_end = 0.0f32;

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
        if lower.starts_with("title ") {
            title = Some(strip_quotes(line[6..].trim()));
            continue;
        }
        if lower.starts_with("dateformat ") || lower.starts_with("axisformat ")
            || lower.starts_with("excludes ") || lower.starts_with("todaymarker ")
        {
            continue;
        }
        if lower.starts_with("section ") {
            sections.push(strip_quotes(line[8..].trim()));
            continue;
        }

        if let Some((name_raw, spec_raw)) = line.split_once(':') {
            if sections.is_empty() {
                sections.push("Tasks".to_string());
            }
            let name = name_raw.trim().to_string();
            let parts: Vec<&str> = spec_raw.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            let mut status = TaskStatus::Normal;
            let mut id: Option<String> = None;
            let mut start_day: Option<f32> = None;
            let mut end_day: Option<f32> = None;
            let mut dur_days: Option<f32> = None;
            let mut after_id: Option<String> = None;

            for p in &parts {
                let pl = p.to_ascii_lowercase();
                match pl.as_str() {
                    "done" => status = TaskStatus::Done,
                    "active" => status = TaskStatus::Active,
                    "crit" => status = TaskStatus::Crit,
                    "milestone" => status = TaskStatus::Milestone,
                    _ if pl.starts_with("after ") => {
                        let target = p[6..].trim().to_string();
                        start_day = Some(id_end_day.get(&target).copied().unwrap_or(last_end));
                        after_id = Some(target);
                    }
                    _ if parse_duration_days(&pl).is_some() => {
                        dur_days = parse_duration_days(&pl);
                    }
                    _ if parse_ymd_days(p).is_some() => {
                        let d = parse_ymd_days(p).unwrap();
                        let base = *base_epoch_days.get_or_insert(d);
                        let rel = (d - base) as f32;
                        if start_day.is_none() {
                            start_day = Some(rel);
                        } else {
                            end_day = Some(rel);
                        }
                    }
                    _ => {
                        if id.is_none() {
                            id = Some((*p).to_string());
                        }
                    }
                }
            }

            let s = start_day.unwrap_or(last_end);
            let dur = if status == TaskStatus::Milestone {
                0.0
            } else if let Some(e) = end_day {
                (e - s).max(1.0)
            } else {
                dur_days.unwrap_or(3.0).max(0.5)
            };
            let end_val = s + dur;
            last_end = end_val;
            if let Some(ref tid) = id {
                id_end_day.insert(tid.clone(), end_val);
            }
            tasks.push(GanttTask {
                section: sections.len() - 1,
                name,
                id,
                status,
                start_day: s,
                dur_days: dur,
                after_id,
            });
        }
    }

    if tasks.is_empty() {
        return Err("Gantt chart has no tasks".to_string());
    }

    let min_day = tasks.iter().map(|t| t.start_day).fold(f32::MAX, f32::min).min(0.0);
    let max_day = tasks
        .iter()
        .map(|t| t.start_day + t.dur_days.max(1.0))
        .fold(1.0f32, f32::max);
    let span_days = (max_day - min_day).max(5.0);

    let fs = cfg.font_size;
    let pad = cfg.padding;
    let title_h = title.as_ref().map_or(0.0, |_| fs * 2.0);
    let label_col_w = tasks
        .iter()
        .map(|t| fonts.face(FontRole::Regular).measure_text_pt(&t.name, fs * 0.92))
        .chain(sections.iter().map(|s| fonts.face(FontRole::Bold).measure_text_pt(s, fs * 0.95)))
        .fold(80.0f32, f32::max)
        + 26.0;
    let chart_w = 360.0f32;
    let total_w = pad * 2.0 + label_col_w + chart_w;
    let row_h = (fs * 2.1).max(24.0);
    let axis_h = 26.0;
    let chart_x = pad + label_col_w;
    let chart_y = pad + title_h + axis_h;
    let total_h = chart_y + tasks.len() as f32 * row_h + pad;

    let pal = &cfg.palette;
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

    // Grid & day axis
    let tick_count = 6usize;
    let day_to_x = |d: f32| -> f32 { chart_x + ((d - min_day) / span_days) * chart_w };
    for ti in 0..=tick_count {
        let d = min_day + (span_days * ti as f32 / tick_count as f32);
        let gx = day_to_x(d);
        items.push(SceneItem::Path {
            cmds: vec![
                PathCmd::MoveTo(gx, chart_y),
                PathCmd::LineTo(gx, chart_y + tasks.len() as f32 * row_h),
            ],
            fill: None,
            stroke: Some((pal.cluster_border, 0.8, vec![3.0, 3.0], LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
        let tick_lbl = if let Some(base) = base_epoch_days {
            format_ymd_days(base + d.round() as i64)
        } else {
            format!("D{}", d.round() as i32)
        };
        items.push(centered_text_item(
            gx,
            chart_y - 10.0,
            vec![tick_lbl],
            FontRole::Regular,
            fs * 0.8,
            pal.primary_text,
            fonts,
        ));
    }

    // Rows & task bars
    let mut task_rect_by_id: BTreeMap<String, (f32, f32, f32)> = BTreeMap::new();
    for (i, t) in tasks.iter().enumerate() {
        let ry = chart_y + i as f32 * row_h;
        if !i.is_multiple_of(2) {
            items.push(SceneItem::Path {
                cmds: rect_to_path(pad, ry, label_col_w + chart_w, row_h, 0.0, 0.0),
                fill: Some(pal.alt_band),
                stroke: None,
                rule: FillRule::NonZero,
            });
        }
        let asc = fs * 0.9 * fonts.face(FontRole::Regular).ascender_ratio();
        items.push(SceneItem::Text {
            x: pad + 8.0,
            baseline_y: ry + row_h * 0.5 - fs * 0.45 + asc * 0.9,
            lines: vec![t.name.clone()],
            line_height: row_h,
            anchor: TextAnchor::Start,
            role: FontRole::Regular,
            size: fs * 0.9,
            color: pal.primary_text,
            angle_deg: 0.0,
        });

        let bx = day_to_x(t.start_day);
        let bw = ((t.dur_days / span_days) * chart_w).max(8.0);
        let by = ry + 4.0;
        let bh = row_h - 8.0;
        if let Some(ref tid) = t.id {
            task_rect_by_id.insert(tid.clone(), (bx, bx + bw, by + bh));
        }

        if let Some(ref dep) = t.after_id
            && let Some(&(_, dep_x1, dep_bottom)) = task_rect_by_id.get(dep)
        {
            let cur_cy = ry + row_h * 0.5;
            let tap_x = (dep_x1 - 8.0).max(chart_x + 4.0);
            let cmds = if bx > dep_x1 + 8.0 {
                let mid_x = (dep_x1 + bx) * 0.5;
                let dep_cy = dep_bottom - bh * 0.5;
                vec![
                    PathCmd::MoveTo(dep_x1, dep_cy),
                    PathCmd::LineTo(mid_x, dep_cy),
                    PathCmd::LineTo(mid_x, cur_cy),
                    PathCmd::LineTo(bx, cur_cy),
                ]
            } else {
                vec![
                    PathCmd::MoveTo(tap_x, dep_bottom),
                    PathCmd::LineTo(tap_x, cur_cy),
                    PathCmd::LineTo(bx, cur_cy),
                ]
            };
            items.push(SceneItem::Path {
                cmds,
                fill: None,
                stroke: Some((pal.line, 1.1, Vec::new(), LineCap::Round, LineJoin::Round)),
                rule: FillRule::NonZero,
            });
        }

        if t.status == TaskStatus::Milestone {
            let cy = ry + row_h * 0.5;
            let r = bh * 0.48;
            items.push(SceneItem::Path {
                cmds: vec![
                    PathCmd::MoveTo(bx, cy - r),
                    PathCmd::LineTo(bx + r, cy),
                    PathCmd::LineTo(bx, cy + r),
                    PathCmd::LineTo(bx - r, cy),
                    PathCmd::Close,
                ],
                fill: Some(pal.crit),
                stroke: Some((pal.primary_border, 1.2, Vec::new(), LineCap::Round, LineJoin::Round)),
                rule: FillRule::NonZero,
            });
        } else {
            let (fill, border) = match t.status {
                TaskStatus::Done => (pal.done, pal.cluster_border),
                TaskStatus::Active => (pal.series[1 % pal.series.len()], pal.primary_border),
                TaskStatus::Crit => (pal.crit, pal.crit),
                _ => (pal.series[t.section % pal.series.len()], pal.primary_border),
            };
            items.push(SceneItem::Path {
                cmds: rect_to_path(bx, by, bw, bh, 4.0, 4.0),
                fill: Some(fill),
                stroke: Some((border, 1.0, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
        }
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

fn parse_duration_days(s: &str) -> Option<f32> {
    if let Some(n) = s.strip_suffix('d').and_then(|v| v.parse::<f32>().ok()) {
        Some(n)
    } else if let Some(n) = s.strip_suffix('w').and_then(|v| v.parse::<f32>().ok()) {
        Some(n * 7.0)
    } else {
        s.strip_suffix('h')
            .and_then(|v| v.parse::<f32>().ok())
            .map(|n| n / 24.0)
    }
}

fn parse_ymd_days(s: &str) -> Option<i64> {
    let clean = s.trim().replace('/', "-");
    let parts: Vec<&str> = clean.split('-').collect();
    if parts.len() < 2 {
        return None;
    }
    let y: i64 = parts[0].parse().ok()?;
    let m: i64 = parts[1].parse().ok()?;
    let d: i64 = parts.get(2).and_then(|p| p.parse().ok()).unwrap_or(1);
    if !(1900..=2200).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(y * 365 + (m - 1) * 30 + d)
}

fn format_ymd_days(days: i64) -> String {
    let y = days / 365;
    let rem = days.rem_euclid(365);
    let m = (rem / 30).min(11) + 1;
    let d = (rem % 30).max(1);
    format!("{y:04}-{m:02}-{d:02}")
}
