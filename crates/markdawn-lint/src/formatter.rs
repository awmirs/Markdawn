use markdawn_ast::{Alignment, Block, BlockKind, LineIndex, parse};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatOptions {
    pub align_tables: bool,
    pub normalize_headings: bool,
    pub collapse_blank_lines: bool,
    pub trim_trailing_spaces: bool,
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            align_tables: true,
            normalize_headings: true,
            collapse_blank_lines: true,
            trim_trailing_spaces: true,
        }
    }
}

pub fn format_markdown(src: &str, opts: &FormatOptions) -> String {
    let normalized = src.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let parsed = parse(&normalized);
    let mut protected_lines = vec![false; lines.len()];
    mark_protected_blocks(&parsed.blocks, &parsed.line_index, &mut protected_lines);
    for f in &parsed.footnotes {
        mark_protected_blocks(&f.blocks, &parsed.line_index, &mut protected_lines);
    }

    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0usize;

    // Preserve leading YAML/TOML front-matter verbatim
    if let Some(first) = lines.first().map(|s| s.trim())
        && (first == "---" || first == "+++")
    {
        let close_tok = if first == "---" { ["---", "..."] } else { ["+++", "+++"] };
        if let Some(end_idx) = lines
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(idx, l)| {
                let t = l.trim();
                (t == close_tok[0] || t == close_tok[1]).then_some(idx)
            })
        {
            for l in &lines[..=end_idx] {
                out.push((*l).to_string());
            }
            i = end_idx + 1;
        }
    }

    let mut fence: Option<(u8, usize)> = None;
    let mut in_math = false;
    let mut consecutive_blanks = 0usize;

    while i < lines.len() {
        let line = lines[i];

        // Preserve any AST-classified code (indented or fenced) or math block line verbatim
        if protected_lines.get(i).copied().unwrap_or(false) {
            out.push(line.to_string());
            consecutive_blanks = 0;
            i += 1;
            continue;
        }

        // Preserve fenced code blocks verbatim
        if let Some((fch, flen)) = fence {
            out.push(line.to_string());
            if is_closing_fence(line, fch, flen) {
                fence = None;
            }
            consecutive_blanks = 0;
            i += 1;
            continue;
        }
        if let Some((fch, flen)) = parse_fence_open(line) {
            fence = Some((fch, flen));
            out.push(line.trim_end().to_string());
            consecutive_blanks = 0;
            i += 1;
            continue;
        }

        // Preserve $$ display math blocks verbatim
        if line.trim() == "$$" {
            in_math = !in_math;
            out.push("$$".to_string());
            consecutive_blanks = 0;
            i += 1;
            continue;
        }
        if in_math {
            out.push(line.to_string());
            consecutive_blanks = 0;
            i += 1;
            continue;
        }

        // Collapse excessive blank lines
        if line.trim().is_empty() {
            consecutive_blanks += 1;
            if !opts.collapse_blank_lines || consecutive_blanks <= 1 {
                out.push(String::new());
            }
            i += 1;
            continue;
        }
        consecutive_blanks = 0;

        // Format GFM table block if header + separator match (never crossing into protected code lines)
        if opts.align_tables
            && i + 1 < lines.len()
            && !protected_lines.get(i + 1).copied().unwrap_or(false)
            && line.contains('|')
            && let Some(aligns) = parse_separator_row(lines[i + 1])
        {
            let header = split_table_cells(line);
            if header.len() == aligns.len() {
                let mut rows = Vec::new();
                let mut has_overwide_row = false;
                let mut j = i + 2;
                while j < lines.len() {
                    let cur = lines[j];
                    if cur.trim().is_empty()
                        || !cur.contains('|')
                        || protected_lines.get(j).copied().unwrap_or(false)
                        || parse_fence_open(cur).is_some()
                    {
                        break;
                    }
                    let mut cells = split_table_cells(cur);
                    if cells.len() > aligns.len() {
                        has_overwide_row = true;
                        break;
                    }
                    cells.resize(aligns.len(), String::new());
                    rows.push(cells);
                    j += 1;
                }
                if !has_overwide_row {
                    for formatted_row in format_table_lines(&aligns, &header, &rows) {
                        out.push(formatted_row);
                    }
                    i = j;
                    continue;
                }
            }
        }

        // Normalize ATX headings (`##   Title  ##` -> `## Title`)
        if opts.normalize_headings
            && let Some(formatted_heading) = normalize_atx_heading(line)
        {
            out.push(formatted_heading);
            i += 1;
            continue;
        }

        // Trim trailing whitespace while keeping intentional 2-space Markdown hard line breaks
        if opts.trim_trailing_spaces {
            let without_tabs = line.trim_end_matches('\t');
            let trailing_spaces = without_tabs.len() - without_tabs.trim_end_matches(' ').len();
            if trailing_spaces >= 2 {
                out.push(format!("{}  ", without_tabs.trim_end_matches(' ')));
            } else {
                out.push(without_tabs.trim_end_matches(' ').to_string());
            }
        } else {
            out.push(line.to_string());
        }
        i += 1;
    }

    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    let mut joined = out.join("\n");
    if !joined.is_empty() {
        joined.push('\n');
    }
    joined
}

pub fn format_table_lines(
    aligns: &[Alignment],
    header: &[String],
    rows: &[Vec<String>],
) -> Vec<String> {
    let ncols = aligns.len();
    let mut widths = vec![3usize; ncols];
    for (c, cell) in header.iter().enumerate() {
        widths[c] = widths[c].max(cell.chars().count());
    }
    for row in rows {
        for (c, cell) in row.iter().enumerate() {
            if c < ncols {
                widths[c] = widths[c].max(cell.chars().count());
            }
        }
    }

    let mut out = Vec::with_capacity(2 + rows.len());
    out.push(render_padded_row(header, &widths, aligns));

    let mut sep = String::from("|");
    for (c, &w) in widths.iter().enumerate() {
        let dashes = "-".repeat(w.max(3));
        let seg = match aligns[c] {
            Alignment::None => format!(" {dashes} "),
            Alignment::Left => format!(" :{dashes} ")
                .chars()
                .take(w + 2)
                .collect::<String>(),
            Alignment::Right => format!(" {}:", "-".repeat(w.saturating_sub(1).max(2))),
            Alignment::Center => format!(" :{}:", "-".repeat(w.saturating_sub(2).max(1))),
        };
        let _ = seg;
        // Exact padded separator matching column width + 2 surrounding spaces
        match aligns[c] {
            Alignment::None => {
                sep.push(' ');
                for _ in 0..w {
                    sep.push('-');
                }
                sep.push(' ');
            }
            Alignment::Left => {
                sep.push_str(" :");
                for _ in 0..w.saturating_sub(1).max(2) {
                    sep.push('-');
                }
                sep.push(' ');
            }
            Alignment::Right => {
                sep.push(' ');
                for _ in 0..w.saturating_sub(1).max(2) {
                    sep.push('-');
                }
                sep.push_str(": ");
            }
            Alignment::Center => {
                sep.push_str(" :");
                for _ in 0..w.saturating_sub(2).max(1) {
                    sep.push('-');
                }
                sep.push_str(": ");
            }
        }
        sep.push('|');
    }
    out.push(sep);

    for row in rows {
        out.push(render_padded_row(row, &widths, aligns));
    }
    out
}

fn render_padded_row(cells: &[String], widths: &[usize], aligns: &[Alignment]) -> String {
    let mut line = String::from("|");
    for (c, &w) in widths.iter().enumerate() {
        let txt = cells.get(c).map_or("", String::as_str);
        let len = txt.chars().count();
        let pad = w.saturating_sub(len);
        line.push(' ');
        match aligns.get(c).copied().unwrap_or(Alignment::None) {
            Alignment::Right => {
                for _ in 0..pad {
                    line.push(' ');
                }
                line.push_str(txt);
            }
            Alignment::Center => {
                let left = pad / 2;
                let right = pad - left;
                for _ in 0..left {
                    line.push(' ');
                }
                line.push_str(txt);
                for _ in 0..right {
                    line.push(' ');
                }
            }
            Alignment::Left | Alignment::None => {
                line.push_str(txt);
                for _ in 0..pad {
                    line.push(' ');
                }
            }
        }
        line.push_str(" |");
    }
    line
}

pub fn split_table_cells(line: &str) -> Vec<String> {
    let mut s = line.trim();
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
            cur.push_str("\\|");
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

pub fn parse_separator_row(line: &str) -> Option<Vec<Alignment>> {
    if !line.contains('-') {
        return None;
    }
    let cells = split_table_cells(line);
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for c in cells {
        if c.is_empty() {
            return None;
        }
        let left = c.starts_with(':');
        let right = c.ends_with(':');
        let mid = c.trim_start_matches(':').trim_end_matches(':');
        if mid.is_empty() || !mid.bytes().all(|b| b == b'-') {
            return None;
        }
        aligns.push(match (left, right) {
            (true, true) => Alignment::Center,
            (true, false) => Alignment::Left,
            (false, true) => Alignment::Right,
            (false, false) => Alignment::None,
        });
    }
    Some(aligns)
}

fn parse_fence_open(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    if indent > 3 {
        return None;
    }
    let ch = *trimmed.as_bytes().first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == ch).count();
    if count < 3 {
        return None;
    }
    if ch == b'`' && trimmed[count..].contains('`') {
        return None;
    }
    Some((ch, count))
}

fn is_closing_fence(line: &str, ch: u8, open_len: usize) -> bool {
    let trimmed = line.trim();
    let count = trimmed.bytes().take_while(|&b| b == ch).count();
    count >= open_len && count == trimmed.len()
}

fn mark_protected_blocks(blocks: &[Block], line_index: &LineIndex, protected: &mut [bool]) {
    for block in blocks {
        match &block.kind {
            BlockKind::CodeBlock { .. } | BlockKind::MathBlock(_) => {
                let start_line = line_index.line_of(block.span.start).saturating_sub(1);
                let end_off = block.span.end.saturating_sub(1).max(block.span.start);
                let end_line = line_index.line_of(end_off).saturating_sub(1);
                for slot in protected
                    .iter_mut()
                    .take(end_line.saturating_add(1))
                    .skip(start_line)
                {
                    *slot = true;
                }
            }
            BlockKind::BlockQuote(children) | BlockKind::Callout { blocks: children, .. } => {
                mark_protected_blocks(children, line_index, protected);
            }
            BlockKind::List { items, .. } => {
                for item in items {
                    mark_protected_blocks(&item.blocks, line_index, protected);
                }
            }
            _ => {}
        }
    }
}

fn normalize_atx_heading(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let level = trimmed.bytes().take_while(|&b| b == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let after = &trimmed[level..];
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    let mut body = after.trim();
    let stripped = body.trim_end_matches('#');
    if stripped.len() < body.len() && (stripped.is_empty() || stripped.ends_with([' ', '\t'])) {
        body = stripped.trim_end();
    }
    let hashes = "#".repeat(level);
    if body.is_empty() {
        Some(hashes)
    } else {
        Some(format!("{hashes} {body}"))
    }
}
