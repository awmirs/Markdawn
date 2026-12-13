use std::collections::BTreeMap;

use markdawn_font::{FontRole, FontSet};
use markdawn_style::Rgba;
use markdawn_svg::{
    FillRule, LineCap, LineJoin, PathCmd, TextAnchor,
    path::{ellipse_to_path, rect_to_path},
};

use crate::canvas::{
    ArrowHead, DiagramScene, SceneItem, build_arrow_marker, centered_text_item,
    measure_text_block, split_label_lines,
};
use crate::config::{EffectiveConfig, parse_any_color};
use crate::flowchart::{strip_mermaid_comment, strip_quotes};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActorKind {
    Participant,
    Actor,
}

#[derive(Debug, Clone)]
struct Participant {
    label: String,
    kind: ActorKind,
}

#[derive(Debug, Clone)]
struct SeqBox {
    title: String,
    color: Option<Rgba>,
    participants: Vec<usize>,
}

#[derive(Debug, Clone)]
enum SeqArrow {
    Solid,
    Dotted,
}

#[derive(Debug, Clone)]
struct SeqMessage {
    from: usize,
    to: usize,
    line: SeqArrow,
    start_head: ArrowHead,
    end_head: ArrowHead,
    text: String,
    activate_to: bool,
    deactivate_from: bool,
    num: Option<usize>,
}

#[derive(Debug, Clone)]
enum NotePos {
    LeftOf(usize),
    RightOf(usize),
    Over(usize, usize),
}

#[derive(Debug, Clone)]
struct SeqNote {
    pos: NotePos,
    text: String,
}

#[derive(Debug, Clone)]
enum SeqEvent {
    Msg(SeqMessage),
    Note(SeqNote),
    Activate(usize),
    Deactivate(usize),
    BlockStart {
        kind: String,
        label: String,
        rect_color: Option<Rgba>,
    },
    BlockDivider {
        kind: String,
        label: String,
    },
    BlockEnd,
}

pub fn render_sequence(
    body: &str,
    cfg: &EffectiveConfig,
    fonts: &FontSet,
) -> Result<DiagramScene, String> {
    let mut participants: Vec<Participant> = Vec::new();
    let mut part_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut boxes: Vec<SeqBox> = Vec::new();
    let mut cur_box: Option<usize> = None;
    let mut events: Vec<SeqEvent> = Vec::new();
    let mut autonumber = false;
    let mut msg_counter = 1usize;
    let mut block_depth = 0usize;

    let ensure_part = |id_raw: &str,
                       participants: &mut Vec<Participant>,
                       part_map: &mut BTreeMap<String, usize>,
                       cur_box: Option<usize>,
                       boxes: &mut Vec<SeqBox>|
     -> usize {
        let id = id_raw.trim().to_string();
        if let Some(&idx) = part_map.get(&id) {
            return idx;
        }
        let idx = participants.len();
        participants.push(Participant {
            label: id.clone(),
            kind: ActorKind::Participant,
        });
        if let Some(bi) = cur_box {
            boxes[bi].participants.push(idx);
        }
        part_map.insert(id, idx);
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
        let lower = line.to_ascii_lowercase();
        if lower == "autonumber" || lower.starts_with("autonumber ") {
            autonumber = true;
            continue;
        }
        if lower.starts_with("participant ")
            || lower.starts_with("actor ")
            || lower.starts_with("create participant ")
            || lower.starts_with("create actor ")
        {
            let is_actor = lower.contains("actor ");
            let rest = line
                .split_once("actor ")
                .or_else(|| line.split_once("participant "))
                .map_or("", |x| x.1)
                .trim();
            let (id, label) = if let Some((l, r)) = rest.split_once(" as ") {
                (l.trim(), strip_quotes(r.trim()))
            } else {
                let s = strip_quotes(rest);
                (rest, s)
            };
            let idx = ensure_part(id, &mut participants, &mut part_map, cur_box, &mut boxes);
            participants[idx].label = label;
            participants[idx].kind = if is_actor {
                ActorKind::Actor
            } else {
                ActorKind::Participant
            };
            continue;
        }
        if lower.starts_with("box ") || lower == "box" {
            let rest = line["box".len()..].trim();
            let (color, title) = parse_box_header(rest);
            let bi = boxes.len();
            boxes.push(SeqBox {
                title,
                color,
                participants: Vec::new(),
            });
            cur_box = Some(bi);
            continue;
        }
        if lower == "end" {
            if block_depth > 0 {
                block_depth -= 1;
                events.push(SeqEvent::BlockEnd);
            } else {
                cur_box = None;
            }
            continue;
        }
        if let Some(rest) = strip_kw_prefix(line, "activate") {
            let idx = ensure_part(rest, &mut participants, &mut part_map, None, &mut boxes);
            events.push(SeqEvent::Activate(idx));
            continue;
        }
        if let Some(rest) = strip_kw_prefix(line, "deactivate") {
            let idx = ensure_part(rest, &mut participants, &mut part_map, None, &mut boxes);
            events.push(SeqEvent::Deactivate(idx));
            continue;
        }
        if let Some((kw, rest)) = parse_block_start_kw(line) {
            block_depth += 1;
            let rect_color = if kw == "rect" {
                parse_any_color(rest).or_else(|| Some(Rgba::rgba(147, 112, 219, 32)))
            } else {
                None
            };
            events.push(SeqEvent::BlockStart {
                kind: kw.to_string(),
                label: if kw == "rect" { String::new() } else { rest.to_string() },
                rect_color,
            });
            continue;
        }
        if let Some((kw, rest)) = parse_block_div_kw(line) {
            events.push(SeqEvent::BlockDivider {
                kind: kw.to_string(),
                label: rest.to_string(),
            });
            continue;
        }
        if lower.starts_with("note ") {
            if let Some(note) = parse_note_line(line, &mut participants, &mut part_map) {
                events.push(SeqEvent::Note(note));
            }
            continue;
        }
        if let Some(msg) = parse_message_line(
            line,
            &mut participants,
            &mut part_map,
            if autonumber { Some(&mut msg_counter) } else { None },
        ) {
            events.push(SeqEvent::Msg(msg));
        }
    }

    if participants.is_empty() {
        return Err("Sequence diagram has no participants".to_string());
    }

    let fs = cfg.font_size;
    let pal = &cfg.palette;
    let pad = cfg.padding;

    // 1. Measure participant boxes & compute column widths
    let p_count = participants.len();
    let mut part_w = vec![0.0f32; p_count];
    let mut part_lines = Vec::with_capacity(p_count);
    let mut has_any_actor = false;
    for (i, p) in participants.iter().enumerate() {
        if p.kind == ActorKind::Actor {
            has_any_actor = true;
        }
        let lines = split_label_lines(&p.label);
        let (tw, _, _) = measure_text_block(fonts, &lines, FontRole::Bold, fs, 1.2);
        part_w[i] = (tw + 28.0).max(86.0);
        part_lines.push(lines);
    }

    let header_h = if has_any_actor { 62.0 } else { 38.0 };
    let mut col_gap = vec![44.0f32; p_count.saturating_sub(1)];
    for ev in &events {
        if let SeqEvent::Msg(m) = ev {
            let label = format_msg_label(m);
            let lines = split_label_lines(&label);
            let (lw, _, _) = measure_text_block(fonts, &lines, FontRole::Regular, fs * 0.92, 1.2);
            if m.from != m.to {
                let lo = m.from.min(m.to);
                let hi = m.from.max(m.to);
                let span_needed = lw + 42.0;
                let cur_span: f32 = (lo..hi)
                    .map(|k| part_w[k] * 0.5 + part_w[k + 1] * 0.5 + col_gap[k])
                    .sum();
                if cur_span < span_needed {
                    let add_each = (span_needed - cur_span) / (hi - lo) as f32;
                    for gap in &mut col_gap[lo..hi] {
                        *gap += add_each;
                    }
                }
            }
        }
    }

    let mut part_cx = vec![0.0f32; p_count];
    let mut cursor_x = pad + part_w[0] * 0.5;
    for i in 0..p_count {
        part_cx[i] = cursor_x;
        if i + 1 < p_count {
            cursor_x += part_w[i] * 0.5 + col_gap[i] + part_w[i + 1] * 0.5;
        }
    }
    let right_edge = cursor_x + part_w[p_count - 1] * 0.5 + pad;

    // 2. Vertical timeline layout
    let title_h = cfg.title.as_ref().map_or(0.0, |_| fs * 1.8);
    let box_header_h = if boxes.is_empty() { 0.0 } else { 22.0 };
    let top_y = pad + title_h + box_header_h;
    let mut cur_y = top_y + header_h + 22.0;

    let mut items = Vec::new();
    let mut active_stacks: Vec<Vec<(f32, usize)>> = vec![Vec::new(); p_count];
    let mut act_bars: Vec<(usize, f32, f32, usize)> = Vec::new();
    struct OpenSeqBlock {
        kind: String,
        label: String,
        rect_color: Option<Rgba>,
        start_y: f32,
        divs: Vec<(f32, String)>,
    }
    struct CompletedSeqBlock {
        kind: String,
        label: String,
        rect_color: Option<Rgba>,
        start_y: f32,
        end_y: f32,
        depth: usize,
        divs: Vec<(f32, String)>,
    }
    let mut open_blocks: Vec<OpenSeqBlock> = Vec::new();
    let mut completed_blocks: Vec<CompletedSeqBlock> = Vec::new();

    // Collect activation bars + vertical step layout first so lifelines & blocks draw underneath messages
    enum ScheduledOp {
        Msg { msg: SeqMessage, y: f32, label_h: f32 },
        Note { x: f32, y: f32, w: f32, h: f32, lines: Vec<String> },
    }
    let mut scheduled = Vec::new();

    for ev in events {
        match ev {
            SeqEvent::Activate(p) => {
                let d = active_stacks[p].len();
                active_stacks[p].push((cur_y - 8.0, d));
            }
            SeqEvent::Deactivate(p) => {
                if let Some((start_y, d)) = active_stacks[p].pop() {
                    act_bars.push((p, start_y, (cur_y - 4.0).max(start_y + 12.0), d));
                }
            }
            SeqEvent::BlockStart {
                kind,
                label,
                rect_color,
            } => {
                cur_y += 26.0;
                open_blocks.push(OpenSeqBlock {
                    kind,
                    label,
                    rect_color,
                    start_y: cur_y - 22.0,
                    divs: Vec::new(),
                });
            }
            SeqEvent::BlockDivider { kind, label } => {
                cur_y += 14.0;
                if let Some(top) = open_blocks.last_mut() {
                    top.divs.push((cur_y, format!("[{kind}] {label}")));
                }
                cur_y += 22.0;
            }
            SeqEvent::BlockEnd => {
                cur_y += 12.0;
                if let Some(b) = open_blocks.pop() {
                    completed_blocks.push(CompletedSeqBlock {
                        kind: b.kind,
                        label: b.label,
                        rect_color: b.rect_color,
                        start_y: b.start_y,
                        end_y: cur_y,
                        depth: open_blocks.len(),
                        divs: b.divs,
                    });
                }
                cur_y += 14.0;
            }
            SeqEvent::Note(note) => {
                let lines = split_label_lines(&note.text);
                let (tw, th, _) = measure_text_block(fonts, &lines, FontRole::Regular, fs * 0.9, 1.2);
                let nw = (tw + 20.0).max(70.0);
                let nh = (th + 14.0).max(28.0);
                let nx = match note.pos {
                    NotePos::LeftOf(p) => part_cx[p] - nw - 14.0,
                    NotePos::RightOf(p) => part_cx[p] + 14.0,
                    NotePos::Over(a, b) => (part_cx[a] + part_cx[b]) * 0.5 - nw * 0.5,
                };
                scheduled.push(ScheduledOp::Note {
                    x: nx,
                    y: cur_y,
                    w: nw,
                    h: nh,
                    lines,
                });
                cur_y += nh + 16.0;
            }
            SeqEvent::Msg(msg) => {
                let label = format_msg_label(&msg);
                let lines = split_label_lines(&label);
                let (_, lh, _) = measure_text_block(fonts, &lines, FontRole::Regular, fs * 0.92, 1.2);
                let msg_y = cur_y + lh + 6.0;
                if msg.deactivate_from
                    && let Some((sy, d)) = active_stacks[msg.from].pop()
                {
                    act_bars.push((msg.from, sy, msg_y.max(sy + 12.0), d));
                }
                if msg.activate_to {
                    let d = active_stacks[msg.to].len();
                    active_stacks[msg.to].push((msg_y, d));
                }
                let step = if msg.from == msg.to { 36.0 + lh } else { 22.0 + lh };
                scheduled.push(ScheduledOp::Msg {
                    msg,
                    y: msg_y,
                    label_h: lh,
                });
                cur_y += step;
            }
        }
    }

    let bottom_box_y = cur_y + 12.0;
    for (p, stack) in active_stacks.into_iter().enumerate() {
        for (sy, d) in stack {
            act_bars.push((p, sy, (bottom_box_y - 10.0).max(sy + 12.0), d));
        }
    }

    let min_x_note = scheduled
        .iter()
        .filter_map(|op| match op {
            ScheduledOp::Note { x, .. } => Some(*x - pad),
            _ => None,
        })
        .fold(0.0f32, f32::min);
    let shift_x = if min_x_note < 0.0 { -min_x_note } else { 0.0 };
    for cx in &mut part_cx {
        *cx += shift_x;
    }
    let max_x_note = scheduled
        .iter()
        .filter_map(|op| match op {
            ScheduledOp::Note { x, w, .. } => Some(*x + shift_x + *w + pad),
            _ => None,
        })
        .fold(right_edge + shift_x, f32::max);
    let total_w = max_x_note.max(180.0);
    let total_h = bottom_box_y + header_h + pad;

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

    // 3. Draw participant group boxes
    for bx in &boxes {
        if bx.participants.is_empty() {
            continue;
        }
        let x0 = bx
            .participants
            .iter()
            .map(|&pi| part_cx[pi] - part_w[pi] * 0.5)
            .fold(f32::MAX, f32::min)
            - 8.0;
        let x1 = bx
            .participants
            .iter()
            .map(|&pi| part_cx[pi] + part_w[pi] * 0.5)
            .fold(f32::MIN, f32::max)
            + 8.0;
        let fill = bx.color.unwrap_or(pal.cluster_bg);
        items.push(SceneItem::Path {
            cmds: rect_to_path(x0, top_y - 20.0, x1 - x0, bottom_box_y + header_h - top_y + 28.0, 6.0, 6.0),
            fill: Some(fill),
            stroke: Some((pal.cluster_border, 1.0, Vec::new(), LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
        if !bx.title.is_empty() {
            items.push(centered_text_item(
                (x0 + x1) * 0.5,
                top_y - 9.0,
                vec![bx.title.clone()],
                FontRole::Bold,
                fs * 0.9,
                pal.primary_text,
                fonts,
            ));
        }
    }

    // 4. Draw combined fragments (`alt`, `loop`, `opt`, `rect`)
    let frame_x0 = (part_cx[0] - part_w[0] * 0.5 - 12.0).max(pad * 0.5);
    let frame_x1 = (part_cx[p_count - 1] + part_w[p_count - 1] * 0.5 + 12.0).min(total_w - pad * 0.5);
    for CompletedSeqBlock {
        kind,
        label,
        rect_color: rect_col,
        start_y: sy,
        end_y: ey,
        depth,
        divs,
    } in completed_blocks
    {
        let inset = depth as f32 * 8.0;
        let fx = frame_x0 + inset;
        let fw = (frame_x1 - frame_x0 - inset * 2.0).max(60.0);
        let fh = (ey - sy).max(24.0);
        if let Some(rc) = rect_col {
            items.push(SceneItem::Path {
                cmds: rect_to_path(fx, sy, fw, fh, 3.0, 3.0),
                fill: Some(rc),
                stroke: None,
                rule: FillRule::NonZero,
            });
            continue;
        }
        items.push(SceneItem::Path {
            cmds: rect_to_path(fx, sy, fw, fh, 4.0, 4.0),
            fill: Some(pal.alt_band),
            stroke: Some((pal.cluster_border, 1.1, Vec::new(), LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
        // Pentagon tag in top-left of fragment
        let kw_w = (fonts.face(FontRole::Bold).measure_text_pt(&kind, fs * 0.85) + 18.0).max(40.0);
        items.push(SceneItem::Path {
            cmds: vec![
                PathCmd::MoveTo(fx, sy),
                PathCmd::LineTo(fx + kw_w, sy),
                PathCmd::LineTo(fx + kw_w, sy + 13.0),
                PathCmd::LineTo(fx + kw_w - 6.0, sy + 19.0),
                PathCmd::LineTo(fx, sy + 19.0),
                PathCmd::Close,
            ],
            fill: Some(pal.secondary_bg),
            stroke: Some((pal.cluster_border, 1.0, Vec::new(), LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
        items.push(centered_text_item(
            fx + kw_w * 0.5 - 2.0,
            sy + 9.5,
            vec![kind],
            FontRole::Bold,
            fs * 0.82,
            pal.primary_text,
            fonts,
        ));
        if !label.is_empty() {
            items.push(SceneItem::Text {
                x: fx + kw_w + 8.0,
                baseline_y: sy + 13.5,
                lines: vec![format!("[{label}]")],
                line_height: fs,
                anchor: TextAnchor::Start,
                role: FontRole::Bold,
                size: fs * 0.85,
                color: pal.primary_text,
                angle_deg: 0.0,
            });
        }
        for (dy, dlabel) in divs {
            items.push(SceneItem::Path {
                cmds: vec![PathCmd::MoveTo(fx, dy), PathCmd::LineTo(fx + fw, dy)],
                fill: None,
                stroke: Some((pal.cluster_border, 1.0, vec![4.0, 3.0], LineCap::Butt, LineJoin::Miter)),
                rule: FillRule::NonZero,
            });
            items.push(centered_text_item(
                fx + fw * 0.5,
                dy + 11.0,
                vec![dlabel],
                FontRole::Bold,
                fs * 0.84,
                pal.primary_text,
                fonts,
            ));
        }
    }

    // 5. Lifelines
    for &cx in &part_cx {
        items.push(SceneItem::Path {
            cmds: vec![
                PathCmd::MoveTo(cx, top_y + header_h),
                PathCmd::LineTo(cx, bottom_box_y),
            ],
            fill: None,
            stroke: Some((pal.cluster_border, 1.1, vec![4.0, 4.0], LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
    }

    // 6. Activation bars
    for (pi, sy, ey, depth) in act_bars {
        let bx = part_cx[pi] - 5.0 + depth as f32 * 4.0;
        items.push(SceneItem::Path {
            cmds: rect_to_path(bx, sy, 10.0, (ey - sy).max(8.0), 2.0, 2.0),
            fill: Some(pal.secondary_bg),
            stroke: Some((pal.actor_border, 1.1, Vec::new(), LineCap::Butt, LineJoin::Miter)),
            rule: FillRule::NonZero,
        });
    }

    // 7. Participant headers (top & bottom)
    for y_base in [top_y, bottom_box_y] {
        for (i, p) in participants.iter().enumerate() {
            let cx = part_cx[i];
            let pw = part_w[i];
            let rad = cfg.look.corner_radius();
            if p.kind == ActorKind::Actor {
                // Crisp stick-figure actor above label
                let head_cy = y_base + 10.0;
                items.push(SceneItem::Path {
                    cmds: ellipse_to_path(cx, head_cy, 7.0, 7.0),
                    fill: Some(pal.actor_bg),
                    stroke: Some((pal.actor_border, 1.5, Vec::new(), LineCap::Round, LineJoin::Round)),
                    rule: FillRule::NonZero,
                });
                items.push(SceneItem::Path {
                    cmds: vec![
                        PathCmd::MoveTo(cx, head_cy + 7.0),
                        PathCmd::LineTo(cx, head_cy + 24.0),
                        PathCmd::MoveTo(cx - 11.0, head_cy + 14.0),
                        PathCmd::LineTo(cx + 11.0, head_cy + 14.0),
                        PathCmd::MoveTo(cx, head_cy + 24.0),
                        PathCmd::LineTo(cx - 9.0, head_cy + 36.0),
                        PathCmd::MoveTo(cx, head_cy + 24.0),
                        PathCmd::LineTo(cx + 9.0, head_cy + 36.0),
                    ],
                    fill: None,
                    stroke: Some((pal.actor_border, 1.5, Vec::new(), LineCap::Round, LineJoin::Round)),
                    rule: FillRule::NonZero,
                });
                items.push(centered_text_item(
                    cx,
                    y_base + 54.0,
                    part_lines[i].clone(),
                    FontRole::Bold,
                    fs,
                    pal.primary_text,
                    fonts,
                ));
            } else {
                items.push(SceneItem::Path {
                    cmds: rect_to_path(cx - pw * 0.5, y_base, pw, header_h, rad, rad),
                    fill: Some(pal.actor_bg),
                    stroke: Some((pal.actor_border, 1.5, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                    rule: FillRule::NonZero,
                });
                items.push(centered_text_item(
                    cx,
                    y_base + header_h * 0.5,
                    part_lines[i].clone(),
                    FontRole::Bold,
                    fs,
                    pal.primary_text,
                    fonts,
                ));
            }
        }
    }

    // 8. Messages and notes
    for op in scheduled {
        match op {
            ScheduledOp::Note { x, y, w, h, lines, .. } => {
                let nx = x + shift_x;
                let fold = 8.0;
                items.push(SceneItem::Path {
                    cmds: vec![
                        PathCmd::MoveTo(nx, y),
                        PathCmd::LineTo(nx + w - fold, y),
                        PathCmd::LineTo(nx + w, y + fold),
                        PathCmd::LineTo(nx + w, y + h),
                        PathCmd::LineTo(nx, y + h),
                        PathCmd::Close,
                    ],
                    fill: Some(pal.note_bg),
                    stroke: Some((pal.note_border, 1.2, Vec::new(), LineCap::Round, LineJoin::Round)),
                    rule: FillRule::NonZero,
                });
                items.push(SceneItem::Path {
                    cmds: vec![
                        PathCmd::MoveTo(nx + w - fold, y),
                        PathCmd::LineTo(nx + w - fold, y + fold),
                        PathCmd::LineTo(nx + w, y + fold),
                    ],
                    fill: None,
                    stroke: Some((pal.note_border, 1.1, Vec::new(), LineCap::Round, LineJoin::Round)),
                    rule: FillRule::NonZero,
                });
                items.push(centered_text_item(
                    nx + w * 0.5,
                    y + h * 0.5,
                    lines,
                    FontRole::Regular,
                    fs * 0.9,
                    pal.note_text,
                    fonts,
                ));
            }
            ScheduledOp::Msg { msg, y, label_h } => {
                let dash = match msg.line {
                    SeqArrow::Solid => Vec::new(),
                    SeqArrow::Dotted => vec![5.0, 4.0],
                };
                let label = format_msg_label(&msg);
                let lines = split_label_lines(&label);
                if msg.from == msg.to {
                    let x0 = part_cx[msg.from] + 4.0;
                    let loop_x = x0 + 36.0;
                    let y2 = y + 22.0;
                    items.push(SceneItem::Path {
                        cmds: vec![
                            PathCmd::MoveTo(x0, y),
                            PathCmd::LineTo(loop_x, y),
                            PathCmd::LineTo(loop_x, y2),
                            PathCmd::LineTo(x0, y2),
                        ],
                        fill: None,
                        stroke: Some((pal.line, 1.5, dash, LineCap::Round, LineJoin::Round)),
                        rule: FillRule::NonZero,
                    });
                    items.extend(build_arrow_marker(
                        (x0, y2),
                        std::f32::consts::PI,
                        msg.end_head,
                        pal.line,
                        pal.bg,
                        1.5,
                        1.0,
                    ));
                    if !label.is_empty() {
                        items.push(SceneItem::Text {
                            x: loop_x + 6.0,
                            baseline_y: (y + y2) * 0.5 + fs * 0.3,
                            lines,
                            line_height: fs * 1.15,
                            anchor: TextAnchor::Start,
                            role: FontRole::Regular,
                            size: fs * 0.92,
                            color: pal.primary_text,
                            angle_deg: 0.0,
                        });
                    }
                } else {
                    let x1 = part_cx[msg.from];
                    let x2 = part_cx[msg.to];
                    items.push(SceneItem::Path {
                        cmds: vec![PathCmd::MoveTo(x1, y), PathCmd::LineTo(x2, y)],
                        fill: None,
                        stroke: Some((pal.line, 1.5, dash, LineCap::Round, LineJoin::Round)),
                        rule: FillRule::NonZero,
                    });
                    let end_ang = if x2 >= x1 { 0.0 } else { std::f32::consts::PI };
                    let start_ang = std::f32::consts::PI - end_ang;
                    items.extend(build_arrow_marker(
                        (x2, y),
                        end_ang,
                        msg.end_head,
                        pal.line,
                        pal.bg,
                        1.5,
                        1.0,
                    ));
                    items.extend(build_arrow_marker(
                        (x1, y),
                        start_ang,
                        msg.start_head,
                        pal.line,
                        pal.bg,
                        1.5,
                        1.0,
                    ));
                    if !label.is_empty() {
                        items.push(centered_text_item(
                            (x1 + x2) * 0.5,
                            y - label_h * 0.5 - 4.0,
                            lines,
                            FontRole::Regular,
                            fs * 0.92,
                            pal.primary_text,
                            fonts,
                        ));
                    }
                }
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

fn format_msg_label(m: &SeqMessage) -> String {
    match m.num {
        Some(n) if !m.text.is_empty() => format!("{n}. {}", m.text),
        Some(n) => format!("{n}."),
        None => m.text.clone(),
    }
}

fn strip_kw_prefix<'a>(line: &'a str, kw: &str) -> Option<&'a str> {
    let lower = line.to_ascii_lowercase();
    if lower.starts_with(kw) && lower.as_bytes().get(kw.len()) == Some(&b' ') {
        Some(line[kw.len() + 1..].trim())
    } else {
        None
    }
}

fn parse_block_start_kw(line: &str) -> Option<(&'static str, &str)> {
    for kw in ["loop", "alt", "opt", "par", "critical", "break", "rect"] {
        if let Some(rest) = strip_kw_prefix(line, kw) {
            return Some((kw, rest));
        }
    }
    None
}

fn parse_block_div_kw(line: &str) -> Option<(&'static str, &str)> {
    for kw in ["else", "and", "option"] {
        if let Some(rest) = strip_kw_prefix(line, kw) {
            return Some((kw, rest));
        }
        if line.eq_ignore_ascii_case(kw) {
            return Some((kw, ""));
        }
    }
    None
}

fn parse_box_header(rest: &str) -> (Option<Rgba>, String) {
    let t = rest.trim();
    if t.is_empty() {
        return (None, String::new());
    }
    if let Some((first, after)) = t.split_once(char::is_whitespace) {
        if let Some(col) = parse_any_color(first) {
            return (Some(col), strip_quotes(after.trim()));
        }
    } else if let Some(col) = parse_any_color(t) {
        return (Some(col), String::new());
    }
    (None, strip_quotes(t))
}

fn parse_note_line(
    line: &str,
    participants: &mut Vec<Participant>,
    part_map: &mut BTreeMap<String, usize>,
) -> Option<SeqNote> {
    let (head, text) = line.split_once(':')?;
    let rest = head[4..].trim();
    let lower = rest.to_ascii_lowercase();
    let mut add = |id: &str| -> usize {
        if let Some(&i) = part_map.get(id.trim()) {
            i
        } else {
            let idx = participants.len();
            let clean = id.trim().to_string();
            participants.push(Participant {
                label: clean.clone(),
                kind: ActorKind::Participant,
            });
            part_map.insert(clean, idx);
            idx
        }
    };
    let pos = if let Some(who) = lower.strip_prefix("left of ") {
        NotePos::LeftOf(add(&rest[8..rest.len().min(8 + who.len())]))
    } else if let Some(who) = lower.strip_prefix("right of ") {
        NotePos::RightOf(add(&rest[9..rest.len().min(9 + who.len())]))
    } else if lower.starts_with("over ") {
        let who = rest[5..].trim();
        if let Some((a, b)) = who.split_once(',') {
            NotePos::Over(add(a), add(b))
        } else {
            let i = add(who);
            NotePos::Over(i, i)
        }
    } else {
        return None;
    };
    Some(SeqNote {
        pos,
        text: text.trim().to_string(),
    })
}

fn parse_message_line(
    line: &str,
    participants: &mut Vec<Participant>,
    part_map: &mut BTreeMap<String, usize>,
    mut counter: Option<&mut usize>,
) -> Option<SeqMessage> {
    let (lhs_rhs, text_raw) = line.split_once(':')?;
    let text = text_raw.trim().to_string();
    let ops: &[(&str, SeqArrow, ArrowHead, ArrowHead)] = &[
        ("<<-->>", SeqArrow::Dotted, ArrowHead::Triangle, ArrowHead::Triangle),
        ("<<->>", SeqArrow::Solid, ArrowHead::Triangle, ArrowHead::Triangle),
        ("-->>", SeqArrow::Dotted, ArrowHead::None, ArrowHead::Triangle),
        ("->>", SeqArrow::Solid, ArrowHead::None, ArrowHead::Triangle),
        ("--x", SeqArrow::Dotted, ArrowHead::None, ArrowHead::Cross),
        ("-x", SeqArrow::Solid, ArrowHead::None, ArrowHead::Cross),
        ("--)", SeqArrow::Dotted, ArrowHead::None, ArrowHead::OpenArrow),
        ("-)", SeqArrow::Solid, ArrowHead::None, ArrowHead::OpenArrow),
        ("-->", SeqArrow::Dotted, ArrowHead::None, ArrowHead::OpenArrow),
        ("->", SeqArrow::Solid, ArrowHead::None, ArrowHead::OpenArrow),
    ];

    for (op_str, line_kind, sh, eh) in ops {
        if let Some(pos) = lhs_rhs.find(op_str) {
            let from_raw = lhs_rhs[..pos].trim();
            let mut to_raw = lhs_rhs[pos + op_str.len()..].trim();
            let mut activate_to = false;
            let mut deactivate_from = false;
            if let Some(stripped) = to_raw.strip_prefix('+') {
                activate_to = true;
                to_raw = stripped.trim();
            } else if let Some(stripped) = to_raw.strip_prefix('-') {
                deactivate_from = true;
                to_raw = stripped.trim();
            }
            if from_raw.is_empty() || to_raw.is_empty() {
                return None;
            }
            let mut ensure = |id: &str| -> usize {
                if let Some(&i) = part_map.get(id) {
                    i
                } else {
                    let idx = participants.len();
                    let s = id.to_string();
                    participants.push(Participant {
                        label: s.clone(),
                        kind: ActorKind::Participant,
                    });
                    part_map.insert(s, idx);
                    idx
                }
            };
            let from = ensure(from_raw);
            let to = ensure(to_raw);
            let num = counter.as_deref_mut().map(|c| {
                let v = *c;
                *c += 1;
                v
            });
            return Some(SeqMessage {
                from,
                to,
                line: line_kind.clone(),
                start_head: *sh,
                end_head: *eh,
                text,
                activate_to,
                deactivate_from,
                num,
            });
        }
    }
    None
}
