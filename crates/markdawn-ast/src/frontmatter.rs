use crate::span::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontMatterKind {
    Yaml,
    Toml,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontMatter {
    pub kind: FrontMatterKind,
    pub span: Span,
    pub title: Option<String>,
    pub author: Option<String>,
    pub date: Option<String>,
    pub style: Option<String>,
    pub page_size: Option<String>,
    pub margin: Option<String>,
    pub toc: Option<bool>,
    pub number_headings: Option<bool>,
    pub header: Option<String>,
    pub footer: Option<String>,
    pub custom_css: Option<String>,
    pub diagram_theme: Option<String>,
    pub diagram_look: Option<String>,
    pub diagram_curve: Option<String>,
    pub diagram_font_size: Option<String>,
    pub fields: Vec<(String, String)>,
}

/// Parses leading YAML (`---`) or TOML (`+++`) front-matter if present.
/// Returns `(Some(FrontMatter), body_start_byte_offset)` on success.
pub fn parse_front_matter(src: &str) -> (Option<FrontMatter>, usize) {
    let bom_len = if src.starts_with('\u{FEFF}') { 3 } else { 0 };
    let rest = &src[bom_len..];

    let Some((first_raw, after_first)) = split_line_with_offset(rest, 0) else {
        return (None, bom_len);
    };
    let first = first_raw.trim_end_matches('\r').trim();
    let kind = match first {
        "---" => FrontMatterKind::Yaml,
        "+++" => FrontMatterKind::Toml,
        _ => return (None, bom_len),
    };

    let mut pos = after_first;
    let body_start = bom_len + pos;
    let mut closing_line_start = None;
    let mut next_after_close = None;

    while pos < rest.len() {
        let Some((line_raw, next_pos)) = split_line_with_offset(rest, pos) else {
            break;
        };
        let trimmed = line_raw.trim_end_matches('\r').trim();
        let is_close = match kind {
            FrontMatterKind::Yaml => trimmed == "---" || trimmed == "...",
            FrontMatterKind::Toml => trimmed == "+++",
        };
        if is_close {
            closing_line_start = Some(bom_len + pos);
            next_after_close = Some(bom_len + next_pos);
            break;
        }
        pos = next_pos;
    }

    let (Some(close_start), Some(doc_body_start)) = (closing_line_start, next_after_close) else {
        return (None, bom_len);
    };

    let inner = &src[body_start..close_start];
    let fields = extract_kv_pairs(inner, kind);
    let mut fm = FrontMatter {
        kind,
        span: Span::new(bom_len, doc_body_start),
        title: None,
        author: None,
        date: None,
        style: None,
        page_size: None,
        margin: None,
        toc: None,
        number_headings: None,
        header: None,
        footer: None,
        custom_css: None,
        diagram_theme: None,
        diagram_look: None,
        diagram_curve: None,
        diagram_font_size: None,
        fields: fields.clone(),
    };

    for (k, v) in fields {
        match k.as_str() {
            "title" => fm.title = Some(v),
            "author" => fm.author = Some(v),
            "date" => fm.date = Some(v),
            "style" | "theme" => fm.style = Some(v),
            "page_size" | "page-size" => fm.page_size = Some(v),
            "margin" | "margins" => fm.margin = Some(v),
            "toc" => fm.toc = parse_bool(&v),
            "number_headings" | "number-headings" => fm.number_headings = parse_bool(&v),
            "header" => fm.header = Some(v),
            "footer" => fm.footer = Some(v),
            "css" | "custom_css" => fm.custom_css = Some(v),
            "diagram_theme" | "diagram-theme" | "mermaid_theme" | "mermaid-theme" => {
                fm.diagram_theme = Some(v)
            }
            "diagram_look" | "diagram-look" => fm.diagram_look = Some(v),
            "diagram_curve" | "diagram-curve" => fm.diagram_curve = Some(v),
            "diagram_font_size" | "diagram-font-size" => fm.diagram_font_size = Some(v),
            _ => {}
        }
    }

    (Some(fm), doc_body_start)
}

fn split_line_with_offset(s: &str, start: usize) -> Option<(&str, usize)> {
    if start >= s.len() {
        return None;
    }
    let slice = &s[start..];
    match slice.find('\n') {
        Some(rel) => Some((&slice[..rel], start + rel + 1)),
        None => Some((slice, s.len())),
    }
}

fn extract_kv_pairs(inner: &str, kind: FrontMatterKind) -> Vec<(String, String)> {
    let sep = match kind {
        FrontMatterKind::Yaml => ':',
        FrontMatterKind::Toml => '=',
    };
    let mut out = Vec::new();
    let lines: Vec<&str> = inner.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i].trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            i += 1;
            continue;
        }
        if let Some(idx) = trimmed.find(sep) {
            let key = trimmed[..idx].trim().trim_matches('"').trim_matches('\'');
            let raw_val = trimmed[idx + 1..].trim();
            if key.is_empty() {
                i += 1;
                continue;
            }
            if raw_val == "|" || raw_val == ">" {
                let mut block = String::new();
                i += 1;
                while i < lines.len() {
                    let sub = lines[i].trim_end_matches('\r');
                    if !sub.is_empty() && !sub.starts_with(' ') && !sub.starts_with('\t') {
                        break;
                    }
                    if !block.is_empty() {
                        block.push('\n');
                    }
                    block.push_str(sub.trim_start());
                    i += 1;
                }
                out.push((key.to_ascii_lowercase(), block));
                continue;
            }
            out.push((key.to_ascii_lowercase(), unquote(raw_val)));
        }
        i += 1;
    }
    out
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"'))
            || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}
