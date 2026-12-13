use std::collections::BTreeMap;

use markdawn_style::{
    DiagramCurve, DiagramLook, DiagramPalette, DiagramTheme, DocumentStyle, Rgba,
};
use markdawn_svg::css::{ColorSpec, parse_color_spec};

#[derive(Debug, Clone)]
pub struct EffectiveConfig {
    pub title: Option<String>,
    pub palette: DiagramPalette,
    pub look: DiagramLook,
    pub curve: DiagramCurve,
    pub font_size: f32,
    pub node_spacing: f32,
    pub rank_spacing: f32,
    pub padding: f32,
    pub transparent_bg: bool,
}

/// Strips leading YAML frontmatter (`--- ... ---`) and `%%{init: ... }%%` directives,
/// returning `(body_start_byte_offset, line_offset, EffectiveConfig)`.
pub fn extract_config_and_body<'a>(
    src: &'a str,
    doc_style: &DocumentStyle,
) -> (&'a str, usize, EffectiveConfig) {
    let mut cfg = EffectiveConfig {
        title: None,
        palette: doc_style.resolved_diagram_palette(),
        look: doc_style.diagram.look,
        curve: doc_style.diagram.curve,
        font_size: doc_style
            .diagram
            .font_size_pt
            .unwrap_or_else(|| (doc_style.base_font_pt * 0.92).clamp(8.5, 14.0)),
        node_spacing: doc_style.diagram.node_spacing,
        rank_spacing: doc_style.diagram.rank_spacing,
        padding: doc_style.diagram.padding,
        transparent_bg: doc_style.diagram.transparent_bg,
    };

    let mut rest = src;
    let mut base_line = 0usize;

    // 1. Optional Mermaid YAML frontmatter (`---\ntitle: ...\nconfig:\n  theme: ...\n---`)
    if let Some(after_open) = strip_leading_fm_fence(rest)
        && let Some(close_idx) = find_fm_close(after_open)
    {
        let yaml = &after_open[..close_idx];
        let consumed = (after_open.as_ptr() as usize - rest.as_ptr() as usize)
            + close_idx
            + after_open[close_idx..]
                .find('\n')
                .map_or(after_open[close_idx..].len(), |n| n + 1);
        base_line += rest[..consumed].bytes().filter(|&b| b == b'\n').count();
        apply_mermaid_yaml_config(yaml, doc_style, &mut cfg);
        rest = &rest[consumed..];
    }

    // 2. Optional `%%{init: { ... }}%%` directives (zero or more at top)
    loop {
        let trimmed = rest.trim_start();
        let skipped = rest.len() - trimmed.len();
        if let Some(after_open) = trimmed.strip_prefix("%%{")
            && let Some(end_idx) = after_open.find("}%%")
        {
            base_line += rest[..skipped].bytes().filter(|&b| b == b'\n').count();
            let inner = after_open[..end_idx].trim();
            base_line += after_open[..end_idx].bytes().filter(|&b| b == b'\n').count();
            if let Some(init_body) = inner.strip_prefix("init") {
                let obj = init_body.trim_start().trim_start_matches(':').trim();
                apply_init_object(obj, doc_style, &mut cfg);
            }
            rest = &after_open[end_idx + 3..];
            continue;
        }
        break;
    }

    (rest, base_line, cfg)
}

fn strip_leading_fm_fence(s: &str) -> Option<&str> {
    let trimmed = s.trim_start_matches('\u{FEFF}');
    let nl = trimmed.find('\n')?;
    if trimmed[..nl].trim() == "---" {
        Some(&trimmed[nl + 1..])
    } else {
        None
    }
}

fn find_fm_close(s: &str) -> Option<usize> {
    let mut pos = 0usize;
    while pos < s.len() {
        let line_end = s[pos..].find('\n').map_or(s.len(), |n| pos + n);
        if s[pos..line_end].trim() == "---" {
            return Some(pos);
        }
        if line_end == s.len() {
            break;
        }
        pos = line_end + 1;
    }
    None
}

fn apply_mermaid_yaml_config(yaml: &str, doc_style: &DocumentStyle, cfg: &mut EffectiveConfig) {
    let mut section = String::new();
    for raw in yaml.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            section.clear();
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let val = unquote_val(v.trim());
            if val.is_empty() {
                section = key.to_ascii_lowercase();
                continue;
            }
            if indent == 0 && key.eq_ignore_ascii_case("title") {
                cfg.title = Some(val.to_string());
            } else {
                apply_kv_pair(&section, key, val, doc_style, cfg);
            }
        }
    }
}

fn apply_init_object(raw: &str, doc_style: &DocumentStyle, cfg: &mut EffectiveConfig) {
    let map = parse_relaxed_object(raw);
    for (k, v) in &map {
        match k.as_str() {
            "theme" => apply_kv_pair("", "theme", v, doc_style, cfg),
            "look" => apply_kv_pair("", "look", v, doc_style, cfg),
            "curve" => apply_kv_pair("", "curve", v, doc_style, cfg),
            "fontSize" => apply_kv_pair("", "fontSize", v, doc_style, cfg),
            "themeVariables" => {
                let vars = parse_relaxed_object(v);
                for (vk, vv) in vars {
                    apply_kv_pair("themevariables", &vk, &vv, doc_style, cfg);
                }
            }
            "flowchart" | "sequence" | "class" | "state" | "er" => {
                let sub = parse_relaxed_object(v);
                for (sk, sv) in sub {
                    apply_kv_pair(k, &sk, &sv, doc_style, cfg);
                }
            }
            _ => {}
        }
    }
}

fn apply_kv_pair(
    section: &str,
    key: &str,
    val: &str,
    doc_style: &DocumentStyle,
    cfg: &mut EffectiveConfig,
) {
    let k = key.to_ascii_lowercase();
    match k.as_str() {
        "theme" => {
            if let Some(t) = DiagramTheme::parse(val) {
                let mut cloned = doc_style.clone();
                cloned.diagram.theme = t;
                cfg.palette = cloned.resolved_diagram_palette();
            }
        }
        "look" => {
            if let Some(l) = DiagramLook::parse(val) {
                cfg.look = l;
            }
        }
        "curve" => {
            if let Some(c) = DiagramCurve::parse(val) {
                cfg.curve = c;
            }
        }
        "fontsize" | "font_size" => {
            let clean = val.trim().trim_end_matches("px").trim_end_matches("pt");
            if let Ok(n) = clean.parse::<f32>() {
                cfg.font_size = n.clamp(7.0, 24.0);
            }
        }
        "nodespacing" | "node_spacing" => {
            if let Ok(n) = val.parse::<f32>() {
                cfg.node_spacing = n.clamp(12.0, 120.0);
            }
        }
        "rankspacing" | "rank_spacing" => {
            if let Ok(n) = val.parse::<f32>() {
                cfg.rank_spacing = n.clamp(16.0, 160.0);
            }
        }
        "padding" | "diagramPadding" => {
            if let Ok(n) = val.parse::<f32>() {
                cfg.padding = n.clamp(4.0, 64.0);
            }
        }
        _ if section == "themevariables" || section.is_empty() => {
            if let Some(col) = parse_any_color(val) {
                match k.as_str() {
                    "primarycolor" => cfg.palette.primary_bg = col,
                    "primarybordercolor" => cfg.palette.primary_border = col,
                    "primarytextcolor" => cfg.palette.primary_text = col,
                    "secondarycolor" => cfg.palette.secondary_bg = col,
                    "secondarybordercolor" => cfg.palette.secondary_border = col,
                    "tertiarycolor" => cfg.palette.tertiary_bg = col,
                    "tertiarybordercolor" => cfg.palette.tertiary_border = col,
                    "linecolor" => cfg.palette.line = col,
                    "clusterbkg" => cfg.palette.cluster_bg = col,
                    "clusterborder" => cfg.palette.cluster_border = col,
                    "notebkgcolor" => cfg.palette.note_bg = col,
                    "notebordercolor" => cfg.palette.note_border = col,
                    "notetextcolor" => cfg.palette.note_text = col,
                    "actorbkg" => cfg.palette.actor_bg = col,
                    "actorborder" => cfg.palette.actor_border = col,
                    "background" | "mainbkg" => cfg.palette.bg = col,
                    "pie1" => cfg.palette.series[0] = col,
                    "pie2" => cfg.palette.series[1] = col,
                    "pie3" => cfg.palette.series[2] = col,
                    "pie4" => cfg.palette.series[3] = col,
                    "pie5" => cfg.palette.series[4] = col,
                    "pie6" => cfg.palette.series[5] = col,
                    "pie7" => cfg.palette.series[6] = col,
                    "pie8" => cfg.palette.series[7] = col,
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

pub fn parse_any_color(raw: &str) -> Option<Rgba> {
    match parse_color_spec(raw, Rgba::rgb(0, 0, 0))? {
        ColorSpec::Rgba(c) => Some(c),
        _ => None,
    }
}

fn unquote_val(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

/// Parses a relaxed JSON/JS object `{ key: 'val', nested: { ... } }` into top-level `key -> raw_val`.
pub fn parse_relaxed_object(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let s = raw.trim();
    if !s.starts_with('{') {
        return map;
    }
    let bytes = s.as_bytes();
    let mut i = 1usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'}' {
            break;
        }
        let key = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let (k, next) = read_quoted(s, i);
            i = next;
            k
        } else {
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && bytes[i] != b':'
                && bytes[i] != b'}'
            {
                i += 1;
            }
            s[start..i].to_string()
        };
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b':' {
            break;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let (v, next) = read_quoted(s, i);
            i = next;
            v
        } else if bytes[i] == b'{' || bytes[i] == b'[' {
            let open = bytes[i];
            let close = if open == b'{' { b'}' } else { b']' };
            let start = i;
            let mut depth = 0i32;
            let mut in_q: Option<u8> = None;
            while i < bytes.len() {
                let b = bytes[i];
                if let Some(q) = in_q {
                    if b == b'\\' {
                        i += 2;
                        continue;
                    }
                    if b == q {
                        in_q = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    in_q = Some(b);
                } else if b == open {
                    depth += 1;
                } else if b == close {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            s[start..i].to_string()
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b',' && bytes[i] != b'}' {
                i += 1;
            }
            s[start..i].trim().to_string()
        };
        if !key.is_empty() {
            map.insert(key, val);
        }
    }
    map
}

fn read_quoted(s: &str, start: usize) -> (String, usize) {
    let bytes = s.as_bytes();
    let q = bytes[start];
    let mut i = start + 1;
    let mut out = String::new();
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            out.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        if bytes[i] == q {
            return (out, i + 1);
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, i)
}
