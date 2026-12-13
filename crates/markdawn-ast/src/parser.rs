use std::collections::BTreeMap;

use crate::frontmatter::{FrontMatter, parse_front_matter};
use crate::inline::{
    Inline, LinkDef, normalize_ref_label, parse_inline_destination, parse_inlines, plain_text,
};
use crate::span::{LineIndex, Span};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub front_matter: Option<FrontMatter>,
    pub blocks: Vec<Block>,
    pub footnotes: Vec<FootnoteDef>,
    pub headings: Vec<HeadingEntry>,
    pub link_defs: BTreeMap<String, LinkDef>,
    pub line_index: LineIndex,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadingEntry {
    pub level: u8,
    pub text: String,
    pub slug: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FootnoteDef {
    pub id: String,
    pub blocks: Vec<Block>,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    None,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalloutKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub span: Span,
    pub kind: BlockKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Heading {
        level: u8,
        slug: String,
        inlines: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    CodeBlock {
        info: Option<String>,
        code: String,
        fenced: bool,
    },
    MathBlock(String),
    BlockQuote(Vec<Block>),
    Callout {
        kind: CalloutKind,
        title: Option<String>,
        blocks: Vec<Block>,
    },
    List {
        ordered: bool,
        start: u32,
        tight: bool,
        items: Vec<ListItem>,
    },
    Table {
        alignments: Vec<Alignment>,
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    ThematicBreak,
    PageBreak,
    HtmlBlock(String),
}

#[derive(Clone, Copy)]
struct Line<'a> {
    text: &'a str,
    start: usize,
    end: usize,
}

pub fn parse_document(src: &str) -> Document {
    let line_index = LineIndex::build(src);
    let (front_matter, body_start) = parse_front_matter(src);
    let lines = collect_lines(src, body_start);

    // Pre-pass: collect link reference definitions and footnotes outside fenced code blocks
    let mut link_defs = BTreeMap::new();
    let mut raw_footnotes: Vec<(String, Span, Vec<Line<'_>>)> = Vec::new();
    let filtered_lines = extract_defs(&lines, &mut link_defs, &mut raw_footnotes);

    let mut blocks = parse_blocks(&filtered_lines, &link_defs);

    let footnotes = raw_footnotes
        .into_iter()
        .map(|(id, span, f_lines)| FootnoteDef {
            id,
            blocks: parse_blocks(&f_lines, &link_defs),
            span,
        })
        .collect();

    // Assign deterministic unique GitHub-compatible heading slugs and collect outline entries
    let mut slug_counts = BTreeMap::new();
    let mut headings = Vec::new();
    assign_heading_slugs(&mut blocks, &mut slug_counts, &mut headings);

    Document {
        front_matter,
        blocks,
        footnotes,
        headings,
        link_defs,
        line_index,
    }
}

fn collect_lines(src: &str, start_offset: usize) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    let mut pos = start_offset;
    while pos < src.len() {
        let slice = &src[pos..];
        match slice.find('\n') {
            Some(rel) => {
                let raw = &slice[..rel];
                let text = raw.strip_suffix('\r').unwrap_or(raw);
                out.push(Line {
                    text,
                    start: pos,
                    end: pos + rel + 1,
                });
                pos += rel + 1;
            }
            None => {
                let text = slice.strip_suffix('\r').unwrap_or(slice);
                out.push(Line {
                    text,
                    start: pos,
                    end: src.len(),
                });
                break;
            }
        }
    }
    out
}

fn extract_defs<'a>(
    lines: &[Line<'a>],
    link_defs: &mut BTreeMap<String, LinkDef>,
    footnotes: &mut Vec<(String, Span, Vec<Line<'a>>)>,
) -> Vec<Line<'a>> {
    let mut out = Vec::with_capacity(lines.len());
    let mut i = 0;
    let mut fence: Option<(u8, usize)> = None;

    while i < lines.len() {
        let line = lines[i];
        if let Some((fch, flen)) = fence {
            out.push(line);
            if is_closing_fence(line.text, fch, flen) {
                fence = None;
            }
            i += 1;
            continue;
        }
        if let Some((fch, flen, _)) = parse_fence_open(line.text) {
            fence = Some((fch, flen));
            out.push(line);
            i += 1;
            continue;
        }

        // Footnote definition: `[^id]: ...`
        if let Some((fn_id, first_body, first_offset)) = parse_footnote_header(line.text) {
            let span_start = line.start;
            let mut span_end = line.end;
            let mut fn_lines = Vec::new();
            if !first_body.is_empty() {
                fn_lines.push(Line {
                    text: first_body,
                    start: line.start + first_offset,
                    end: line.end,
                });
            }
            i += 1;
            while i < lines.len() {
                let next = lines[i];
                if next.text.trim().is_empty() {
                    if i + 1 < lines.len() && indent_width(lines[i + 1].text) >= 2 {
                        fn_lines.push(next);
                        i += 1;
                        continue;
                    }
                    break;
                }
                let ind = indent_width(next.text);
                if ind >= 2 {
                    let stripped = strip_indent(next.text, 4.min(ind));
                    fn_lines.push(Line {
                        text: stripped.0,
                        start: next.start + stripped.1,
                        end: next.end,
                    });
                    span_end = next.end;
                    i += 1;
                } else {
                    break;
                }
            }
            footnotes.push((fn_id, Span::new(span_start, span_end), fn_lines));
            continue;
        }

        // Link reference definition: `[label]: url "title"`
        if let Some((label, def)) = parse_link_ref_def(line.text) {
            link_defs.entry(label).or_insert(def);
            i += 1;
            continue;
        }

        out.push(line);
        i += 1;
    }
    out
}

fn parse_footnote_header(text: &str) -> Option<(String, &str, usize)> {
    let ind = indent_width(text);
    if ind > 3 {
        return None;
    }
    let trimmed = &text[ind..];
    let after = trimmed.strip_prefix("[^")?;
    let close = after.find("]:")?;
    let id = &after[..close];
    if id.is_empty() || id.chars().any(char::is_whitespace) {
        return None;
    }
    let rest = &after[close + 2..];
    let ws = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    let offset = ind + 2 + close + 2 + ws;
    Some((id.to_string(), &rest[ws..], offset))
}

fn parse_link_ref_def(text: &str) -> Option<(String, LinkDef)> {
    let ind = indent_width(text);
    if ind > 3 {
        return None;
    }
    let trimmed = &text[ind..];
    if !trimmed.starts_with('[') || trimmed.starts_with("[^") {
        return None;
    }
    let close = trimmed.find("]:")?;
    let label = normalize_ref_label(&trimmed[1..close]);
    if label.is_empty() {
        return None;
    }
    let rest = trimmed[close + 2..].trim();
    if rest.is_empty() {
        return None;
    }
    // Reuse inline destination parser by wrapping in parentheses if needed
    let wrapped = format!("({rest})");
    if let Some((def, end)) = parse_inline_destination(&wrapped, 0)
        && end == wrapped.len()
    {
        return Some((label, def));
    }
    None
}

fn parse_blocks(lines: &[Line<'_>], defs: &BTreeMap<String, LinkDef>) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        if line.text.trim().is_empty() {
            i += 1;
            continue;
        }

        // Explicit page break comment or LaTeX-style command
        let trimmed = line.text.trim();
        if matches!(
            trimmed,
            "<!-- pagebreak -->" | "<!--pagebreak-->" | "\\pagebreak" | "\\newpage"
        ) {
            blocks.push(Block {
                span: Span::new(line.start, line.end),
                kind: BlockKind::PageBreak,
            });
            i += 1;
            continue;
        }

        // Display math block ($$ ... $$)
        if let Some((block, next_i)) = try_parse_math_block(lines, i) {
            blocks.push(block);
            i = next_i;
            continue;
        }

        // Fenced callout container (:::note Title ... :::)
        if let Some((block, next_i)) = try_parse_container_callout(lines, i, defs) {
            blocks.push(block);
            i = next_i;
            continue;
        }

        // Fenced code block
        if let Some((fch, flen, info)) = parse_fence_open(line.text) {
            let start = line.start;
            let mut end = line.end;
            let mut code = String::new();
            let base_indent = indent_width(line.text);
            i += 1;
            while i < lines.len() {
                let cur = lines[i];
                end = cur.end;
                if is_closing_fence(cur.text, fch, flen) {
                    i += 1;
                    break;
                }
                if !code.is_empty() {
                    code.push('\n');
                }
                let (stripped, _) = strip_indent(cur.text, base_indent);
                code.push_str(stripped);
                i += 1;
            }
            blocks.push(Block {
                span: Span::new(start, end),
                kind: BlockKind::CodeBlock {
                    info,
                    code,
                    fenced: true,
                },
            });
            continue;
        }

        // ATX Heading
        if let Some((level, content)) = parse_atx_heading(line.text) {
            blocks.push(Block {
                span: Span::new(line.start, line.end),
                kind: BlockKind::Heading {
                    level,
                    slug: String::new(),
                    inlines: parse_inlines(content, defs),
                },
            });
            i += 1;
            continue;
        }

        // Thematic break (`---`, `***`, `___`)
        if is_thematic_break(line.text) {
            blocks.push(Block {
                span: Span::new(line.start, line.end),
                kind: BlockKind::ThematicBreak,
            });
            i += 1;
            continue;
        }

        // Indented code block (4+ spaces)
        if indent_width(line.text) >= 4 {
            let start = line.start;
            let mut end = line.end;
            let mut raw_lines = Vec::new();
            while i < lines.len() {
                let cur = lines[i];
                if cur.text.trim().is_empty() {
                    raw_lines.push("");
                    i += 1;
                } else if indent_width(cur.text) >= 4 {
                    raw_lines.push(strip_indent(cur.text, 4).0);
                    end = cur.end;
                    i += 1;
                } else {
                    break;
                }
            }
            while raw_lines.last() == Some(&"") {
                raw_lines.pop();
            }
            blocks.push(Block {
                span: Span::new(start, end),
                kind: BlockKind::CodeBlock {
                    info: None,
                    code: raw_lines.join("\n"),
                    fenced: false,
                },
            });
            continue;
        }

        // Blockquote / GitHub Callout (`> ...`)
        if is_blockquote_line(line.text) {
            let (block, next_i) = parse_blockquote(lines, i, defs);
            blocks.push(block);
            i = next_i;
            continue;
        }

        // List (ordered or unordered)
        if parse_list_marker(line.text).is_some() {
            let (block, next_i) = parse_list(lines, i, defs);
            blocks.push(block);
            i = next_i;
            continue;
        }

        // GFM Table (header row + separator row)
        if i + 1 < lines.len()
            && lines[i].text.contains('|')
            && let Some(alignments) = parse_table_separator(lines[i + 1].text)
        {
            let header_cells = split_table_row(lines[i].text);
            if header_cells.len() == alignments.len() {
                let start = lines[i].start;
                let mut end = lines[i + 1].end;
                let header = header_cells
                    .into_iter()
                    .map(|c| parse_inlines(&c, defs))
                    .collect();
                let mut rows = Vec::new();
                i += 2;
                while i < lines.len() {
                    let cur = lines[i];
                    if cur.text.trim().is_empty()
                        || !cur.text.contains('|')
                        || is_block_starter(cur.text)
                    {
                        break;
                    }
                    let mut cells = split_table_row(cur.text);
                    cells.resize(alignments.len(), String::new());
                    cells.truncate(alignments.len());
                    rows.push(cells.into_iter().map(|c| parse_inlines(&c, defs)).collect());
                    end = cur.end;
                    i += 1;
                }
                blocks.push(Block {
                    span: Span::new(start, end),
                    kind: BlockKind::Table {
                        alignments,
                        header,
                        rows,
                    },
                });
                continue;
            }
        }

        // HTML Block (`<tag>...</tag>` or `<!-- ... -->` at line start)
        if let Some((block, next_i)) = try_parse_html_block(lines, i) {
            blocks.push(block);
            i = next_i;
            continue;
        }

        // Paragraph (or Setext heading if next line is `===` / `---`)
        let start = line.start;
        let mut end = line.end;
        let mut p_lines = vec![line.text.trim()];
        i += 1;
        let mut setext_level = None;

        while i < lines.len() {
            let cur = lines[i];
            if cur.text.trim().is_empty() {
                break;
            }
            if let Some(lvl) = parse_setext_underline(cur.text) {
                setext_level = Some(lvl);
                end = cur.end;
                i += 1;
                break;
            }
            if is_block_starter(cur.text) {
                break;
            }
            p_lines.push(cur.text.trim());
            end = cur.end;
            i += 1;
        }

        let joined = p_lines.join("\n");
        let inlines = parse_inlines(&joined, defs);
        let kind = if let Some(level) = setext_level {
            BlockKind::Heading {
                level,
                slug: String::new(),
                inlines,
            }
        } else {
            BlockKind::Paragraph(inlines)
        };
        blocks.push(Block {
            span: Span::new(start, end),
            kind,
        });
    }

    blocks
}

fn indent_width(text: &str) -> usize {
    let mut n = 0;
    for b in text.bytes() {
        match b {
            b' ' => n += 1,
            b'\t' => n += 4 - (n % 4),
            _ => break,
        }
    }
    n
}

fn strip_indent(text: &str, max_cols: usize) -> (&str, usize) {
    let mut cols = 0;
    let mut byte_idx = 0;
    for (idx, b) in text.bytes().enumerate() {
        if cols >= max_cols {
            break;
        }
        match b {
            b' ' => {
                cols += 1;
                byte_idx = idx + 1;
            }
            b'\t' => {
                cols += 4 - (cols % 4);
                byte_idx = idx + 1;
            }
            _ => break,
        }
    }
    (&text[byte_idx..], byte_idx)
}

fn parse_fence_open(text: &str) -> Option<(u8, usize, Option<String>)> {
    let ind = indent_width(text);
    if ind > 3 {
        return None;
    }
    let trimmed = &text[ind..];
    let ch = trimmed.as_bytes().first().copied()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == ch).count();
    if count < 3 {
        return None;
    }
    let rest = trimmed[count..].trim();
    if ch == b'`' && rest.contains('`') {
        return None;
    }
    let info = if rest.is_empty() {
        None
    } else {
        Some(rest.to_string())
    };
    Some((ch, count, info))
}

fn is_closing_fence(text: &str, ch: u8, open_len: usize) -> bool {
    let ind = indent_width(text);
    if ind > 3 {
        return false;
    }
    let trimmed = text[ind..].trim_end();
    let count = trimmed.bytes().take_while(|&b| b == ch).count();
    count >= open_len && trimmed.len() == count
}

fn parse_atx_heading(text: &str) -> Option<(u8, &str)> {
    let ind = indent_width(text);
    if ind > 3 {
        return None;
    }
    let trimmed = &text[ind..];
    let level = trimmed.bytes().take_while(|&b| b == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let after = &trimmed[level..];
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    let mut content = after.trim();
    // Strip optional closing `###` sequence preceded by whitespace
    let without_hashes = content.trim_end_matches('#');
    if without_hashes.len() < content.len()
        && (without_hashes.is_empty() || without_hashes.ends_with([' ', '\t']))
    {
        content = without_hashes.trim_end();
    }
    Some((level as u8, content))
}

fn parse_setext_underline(text: &str) -> Option<u8> {
    let ind = indent_width(text);
    if ind > 3 {
        return None;
    }
    let trimmed = text[ind..].trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.bytes().all(|b| b == b'=') {
        Some(1)
    } else if trimmed.bytes().all(|b| b == b'-') {
        Some(2)
    } else {
        None
    }
}

fn is_thematic_break(text: &str) -> bool {
    let ind = indent_width(text);
    if ind > 3 {
        return false;
    }
    let chars: Vec<char> = text[ind..].chars().filter(|c| !c.is_whitespace()).collect();
    if chars.len() < 3 {
        return false;
    }
    let first = chars[0];
    matches!(first, '-' | '*' | '_') && chars.iter().all(|&c| c == first)
}

fn try_parse_math_block(lines: &[Line<'_>], start_idx: usize) -> Option<(Block, usize)> {
    let first = lines[start_idx];
    let ind = indent_width(first.text);
    if ind > 3 {
        return None;
    }
    let trimmed = first.text[ind..].trim();
    if !trimmed.starts_with("$$") {
        return None;
    }
    // Single-line `$$ E = mc^2 $$`
    if trimmed.len() > 4 && trimmed.ends_with("$$") {
        let math = trimmed[2..trimmed.len() - 2].trim().to_string();
        return Some((
            Block {
                span: Span::new(first.start, first.end),
                kind: BlockKind::MathBlock(math),
            },
            start_idx + 1,
        ));
    }
    if trimmed != "$$" {
        return None;
    }
    let mut i = start_idx + 1;
    let mut content = String::new();
    while i < lines.len() {
        let cur = lines[i];
        if cur.text.trim() == "$$" {
            return Some((
                Block {
                    span: Span::new(first.start, cur.end),
                    kind: BlockKind::MathBlock(content),
                },
                i + 1,
            ));
        }
        if !content.is_empty() {
            content.push('\n');
        }
        content.push_str(cur.text);
        i += 1;
    }
    None
}

fn try_parse_container_callout(
    lines: &[Line<'_>],
    start_idx: usize,
    defs: &BTreeMap<String, LinkDef>,
) -> Option<(Block, usize)> {
    let first = lines[start_idx];
    let trimmed = first.text.trim();
    let header = trimmed.strip_prefix(":::")?.trim();
    if header.is_empty() {
        return None;
    }
    let mut parts = header.splitn(2, char::is_whitespace);
    let kind_str = parts.next()?.to_ascii_lowercase();
    let kind = parse_callout_kind(&kind_str)?;
    let title = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let mut i = start_idx + 1;
    let mut inner = Vec::new();
    let mut end = first.end;
    while i < lines.len() {
        let cur = lines[i];
        end = cur.end;
        if cur.text.trim() == ":::" {
            i += 1;
            break;
        }
        inner.push(cur);
        i += 1;
    }

    Some((
        Block {
            span: Span::new(first.start, end),
            kind: BlockKind::Callout {
                kind,
                title,
                blocks: parse_blocks(&inner, defs),
            },
        },
        i,
    ))
}

fn parse_callout_kind(s: &str) -> Option<CalloutKind> {
    match s {
        "note" | "info" => Some(CalloutKind::Note),
        "tip" | "hint" => Some(CalloutKind::Tip),
        "important" => Some(CalloutKind::Important),
        "warning" | "warn" => Some(CalloutKind::Warning),
        "caution" | "danger" => Some(CalloutKind::Caution),
        _ => None,
    }
}

fn is_blockquote_line(text: &str) -> bool {
    let ind = indent_width(text);
    ind <= 3 && text[ind..].starts_with('>')
}

fn strip_blockquote_prefix(text: &str) -> (&str, usize) {
    let ind = indent_width(text);
    let after_gt = &text[ind + 1..];
    if let Some(stripped) = after_gt.strip_prefix(' ') {
        (stripped, ind + 2)
    } else {
        (after_gt, ind + 1)
    }
}

fn parse_blockquote(
    lines: &[Line<'_>],
    start_idx: usize,
    defs: &BTreeMap<String, LinkDef>,
) -> (Block, usize) {
    let start = lines[start_idx].start;
    let mut end = lines[start_idx].end;
    let mut inner = Vec::new();
    let mut i = start_idx;

    while i < lines.len() {
        let cur = lines[i];
        if is_blockquote_line(cur.text) {
            let (stripped, off) = strip_blockquote_prefix(cur.text);
            inner.push(Line {
                text: stripped,
                start: cur.start + off,
                end: cur.end,
            });
            end = cur.end;
            i += 1;
        } else if !cur.text.trim().is_empty()
            && !is_block_starter(cur.text)
            && inner.last().is_some_and(|l| !l.text.trim().is_empty())
        {
            // Lazy continuation line
            inner.push(cur);
            end = cur.end;
            i += 1;
        } else {
            break;
        }
    }

    // Check GitHub-style callout header: `> [!NOTE] Optional title`
    if let Some(first) = inner.first()
        && let Some((kind, title)) = parse_gfm_callout_tag(first.text)
    {
        let blocks = parse_blocks(&inner[1..], defs);
        return (
            Block {
                span: Span::new(start, end),
                kind: BlockKind::Callout {
                    kind,
                    title,
                    blocks,
                },
            },
            i,
        );
    }

    (
        Block {
            span: Span::new(start, end),
            kind: BlockKind::BlockQuote(parse_blocks(&inner, defs)),
        },
        i,
    )
}

fn parse_gfm_callout_tag(line: &str) -> Option<(CalloutKind, Option<String>)> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix("[!")?;
    let close = rest.find(']')?;
    let kind = parse_callout_kind(&rest[..close].to_ascii_lowercase())?;
    let title = rest[close + 1..].trim();
    Some((
        kind,
        if title.is_empty() {
            None
        } else {
            Some(title.to_string())
        },
    ))
}

#[derive(Clone, Copy)]
struct ListMarker {
    ordered: bool,
    start: u32,
    bullet: u8,
    content_col: usize,
    text_byte_offset: usize,
}

fn parse_list_marker(text: &str) -> Option<ListMarker> {
    let ind = indent_width(text);
    if ind > 3 {
        return None;
    }
    let trimmed = &text[ind..];
    let bytes = trimmed.as_bytes();
    let first = *bytes.first()?;

    if matches!(first, b'-' | b'*' | b'+') {
        let after = bytes.get(1).copied();
        if after.is_none() || matches!(after, Some(b' ' | b'\t')) {
            let ws = if after.is_some() { 1 } else { 0 };
            return Some(ListMarker {
                ordered: false,
                start: 1,
                bullet: first,
                content_col: ind + 1 + ws,
                text_byte_offset: ind + 1 + ws,
            });
        }
        return None;
    }

    if first.is_ascii_digit() {
        let digits = bytes
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
            .min(9);
        let sep = bytes.get(digits).copied()?;
        if !matches!(sep, b'.' | b')') {
            return None;
        }
        let after = bytes.get(digits + 1).copied();
        if after.is_some() && !matches!(after, Some(b' ' | b'\t')) {
            return None;
        }
        let num = trimmed[..digits].parse::<u32>().ok()?;
        let ws = if after.is_some() { 1 } else { 0 };
        return Some(ListMarker {
            ordered: true,
            start: num,
            bullet: sep,
            content_col: ind + digits + 1 + ws,
            text_byte_offset: ind + digits + 1 + ws,
        });
    }
    None
}

fn parse_list(
    lines: &[Line<'_>],
    start_idx: usize,
    defs: &BTreeMap<String, LinkDef>,
) -> (Block, usize) {
    let first_marker = parse_list_marker(lines[start_idx].text).unwrap();
    let start = lines[start_idx].start;
    let mut end = lines[start_idx].end;
    let mut items = Vec::new();
    let mut tight = true;
    let mut i = start_idx;

    while i < lines.len() {
        let cur = lines[i];
        let Some(marker) = parse_list_marker(cur.text) else {
            break;
        };
        if marker.ordered != first_marker.ordered || marker.bullet != first_marker.bullet {
            break;
        }
        // Reject thematic break masquerading as `- - -`
        if !marker.ordered && is_thematic_break(cur.text) {
            break;
        }

        let item_start = cur.start;
        let mut item_end = cur.end;
        let mut item_lines = Vec::new();
        let mut first_slice = &cur.text[marker.text_byte_offset..];
        let mut first_off = marker.text_byte_offset;
        let mut checked = None;

        if let Some(after_box) = first_slice
            .strip_prefix("[ ] ")
            .or_else(|| first_slice.strip_prefix("[ ]\t"))
        {
            checked = Some(false);
            first_off += first_slice.len() - after_box.len();
            first_slice = after_box;
        } else if let Some(after_box) = first_slice
            .strip_prefix("[x] ")
            .or_else(|| first_slice.strip_prefix("[X] "))
            .or_else(|| first_slice.strip_prefix("[x]\t"))
            .or_else(|| first_slice.strip_prefix("[X]\t"))
        {
            checked = Some(true);
            first_off += first_slice.len() - after_box.len();
            first_slice = after_box;
        }

        item_lines.push(Line {
            text: first_slice,
            start: cur.start + first_off,
            end: cur.end,
        });
        i += 1;

        let mut saw_blank = false;
        while i < lines.len() {
            let next = lines[i];
            if next.text.trim().is_empty() {
                saw_blank = true;
                item_lines.push(next);
                i += 1;
                continue;
            }
            let ind = indent_width(next.text);
            if ind >= marker.content_col {
                if saw_blank {
                    tight = false;
                }
                let (stripped, off) = strip_indent(next.text, marker.content_col);
                item_lines.push(Line {
                    text: stripped,
                    start: next.start + off,
                    end: next.end,
                });
                item_end = next.end;
                end = next.end;
                i += 1;
                saw_blank = false;
            } else if !saw_blank
                && parse_list_marker(next.text).is_none()
                && !is_block_starter(next.text)
            {
                item_lines.push(next);
                item_end = next.end;
                end = next.end;
                i += 1;
            } else {
                if saw_blank
                    && let Some(next_m) = parse_list_marker(next.text)
                    && next_m.ordered == first_marker.ordered
                    && next_m.bullet == first_marker.bullet
                {
                    tight = false;
                }
                break;
            }
        }

        items.push(ListItem {
            checked,
            blocks: parse_blocks(&item_lines, defs),
            span: Span::new(item_start, item_end),
        });
    }

    (
        Block {
            span: Span::new(start, end),
            kind: BlockKind::List {
                ordered: first_marker.ordered,
                start: first_marker.start,
                tight,
                items,
            },
        },
        i,
    )
}

fn split_table_row(text: &str) -> Vec<String> {
    let mut s = text.trim();
    if let Some(after) = s.strip_prefix('|') {
        s = after;
    }
    if let Some(before) = s.strip_suffix('|')
        && !before.ends_with('\\')
    {
        s = before;
    }

    let mut cells = Vec::new();
    let mut cur = String::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut code_ticks = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'|' && code_ticks == 0 {
            cur.push('|');
            i += 2;
            continue;
        }
        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if code_ticks == 0 {
                code_ticks = run;
            } else if code_ticks == run {
                code_ticks = 0;
            }
            for _ in 0..run {
                cur.push('`');
            }
            i += run;
            continue;
        }
        if bytes[i] == b'|' && code_ticks == 0 {
            cells.push(cur.trim().to_string());
            cur.clear();
            i += 1;
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        cur.push(ch);
        i += ch.len_utf8();
    }
    cells.push(cur.trim().to_string());
    cells
}

fn parse_table_separator(text: &str) -> Option<Vec<Alignment>> {
    if !text.contains('-') {
        return None;
    }
    let cells = split_table_row(text);
    if cells.is_empty() {
        return None;
    }
    let mut alignments = Vec::with_capacity(cells.len());
    for cell in cells {
        if cell.is_empty() {
            return None;
        }
        let left = cell.starts_with(':');
        let right = cell.ends_with(':');
        let mid = cell
            .trim_start_matches(':')
            .trim_end_matches(':');
        if mid.is_empty() || !mid.bytes().all(|b| b == b'-') {
            return None;
        }
        alignments.push(match (left, right) {
            (true, true) => Alignment::Center,
            (true, false) => Alignment::Left,
            (false, true) => Alignment::Right,
            (false, false) => Alignment::None,
        });
    }
    Some(alignments)
}

fn try_parse_html_block(lines: &[Line<'_>], start_idx: usize) -> Option<(Block, usize)> {
    let first = lines[start_idx];
    let trimmed = first.text.trim_start();
    if !trimmed.starts_with('<') {
        return None;
    }
    // Single-line or multi-line HTML comment
    if trimmed.starts_with("<!--") {
        let mut i = start_idx;
        let mut raw = String::new();
        let mut end = first.end;
        while i < lines.len() {
            let cur = lines[i];
            if !raw.is_empty() {
                raw.push('\n');
            }
            raw.push_str(cur.text);
            end = cur.end;
            i += 1;
            if cur.text.contains("-->") {
                break;
            }
        }
        return Some((
            Block {
                span: Span::new(first.start, end),
                kind: BlockKind::HtmlBlock(raw),
            },
            i,
        ));
    }

    // Block-level HTML tags
    let tag_end = trimmed[1..]
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .map(|p| p + 1)?;
    let tag = trimmed[1..tag_end].to_ascii_lowercase();
    let is_block_tag = matches!(
        tag.as_str(),
        "div" | "section" | "article" | "header" | "footer" | "aside" | "details" | "summary"
        | "figure" | "figcaption" | "table" | "style" | "hr" | "br" | "p" | "blockquote"
        | "pre" | "ul" | "ol" | "dl" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "svg"
    );
    if !is_block_tag {
        return None;
    }

    let mut i = start_idx;
    let mut raw = String::new();
    let mut end = first.end;
    if tag == "svg" {
        let mut svg_depth = 0isize;
        while i < lines.len() {
            let cur = lines[i];
            if !raw.is_empty() {
                raw.push('\n');
            }
            raw.push_str(cur.text);
            end = cur.end;
            i += 1;
            svg_depth += count_tag_occurrences(cur.text, "<svg");
            svg_depth -= count_tag_occurrences(cur.text, "</svg");
            if cur.text.contains("/>") && svg_depth <= 1 && i == start_idx + 1 {
                let lower = cur.text.to_ascii_lowercase();
                if !lower.contains("</svg") && lower.find("/>").is_some() {
                    break;
                }
            }
            if svg_depth <= 0 {
                break;
            }
        }
    } else {
        while i < lines.len() {
            let cur = lines[i];
            if cur.text.trim().is_empty() {
                break;
            }
            if !raw.is_empty() {
                raw.push('\n');
            }
            raw.push_str(cur.text);
            end = cur.end;
            i += 1;
        }
    }
    Some((
        Block {
            span: Span::new(first.start, end),
            kind: BlockKind::HtmlBlock(raw),
        },
        i,
    ))
}

fn count_tag_occurrences(line: &str, needle: &str) -> isize {
    let lower = line.to_ascii_lowercase();
    let mut count = 0isize;
    let mut pos = 0usize;
    while let Some(found) = lower[pos..].find(needle) {
        let end = pos + found + needle.len();
        let next = lower.as_bytes().get(end).copied();
        if matches!(next, None | Some(b' ' | b'\t' | b'>' | b'/')) {
            count += 1;
        }
        pos = end;
    }
    count
}

fn is_block_starter(text: &str) -> bool {
    parse_fence_open(text).is_some()
    || parse_atx_heading(text).is_some()
    || is_thematic_break(text)
    || is_blockquote_line(text)
    || parse_list_marker(text).is_some()
    || text.trim_start().starts_with("$$")
    || text.trim_start().starts_with(":::")
}

fn assign_heading_slugs(
    blocks: &mut [Block],
    counts: &mut BTreeMap<String, usize>,
    headings: &mut Vec<HeadingEntry>,
) {
    for block in blocks {
        let span = block.span;
        match &mut block.kind {
            BlockKind::Heading {
                level,
                slug,
                inlines,
            } => {
                let text = plain_text(inlines);
                let base = slugify(&text);
                let count = counts.entry(base.clone()).or_insert(0);
                let final_slug = if *count == 0 {
                    base
                } else {
                    format!("{base}-{count}")
                };
                *count += 1;
                *slug = final_slug.clone();
                headings.push(HeadingEntry {
                    level: *level,
                    text,
                    slug: final_slug,
                    span,
                });
            }
            BlockKind::BlockQuote(children) | BlockKind::Callout { blocks: children, .. } => {
                assign_heading_slugs(children, counts, headings);
            }
            BlockKind::List { items, .. } => {
                for item in items {
                    assign_heading_slugs(&mut item.blocks, counts, headings);
                }
            }
            _ => {}
        }
    }
}

pub fn slugify(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.trim().chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        } else if ch == ' ' || ch == '-' || ch == '_' {
            out.push('-');
        }
    }
    if out.is_empty() {
        "section".to_string()
    } else {
        out
    }
}
