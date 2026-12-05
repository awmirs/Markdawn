use markdawn_ast::{Alignment, parse};

use crate::formatter::format_table_lines;

pub fn render_toc_markdown(src: &str, max_depth: u8) -> String {
    let doc = parse(src);
    let min_level = doc
        .headings
        .iter()
        .filter(|h| h.level <= max_depth)
        .map(|h| h.level)
        .min()
        .unwrap_or(1);

    let mut out = String::new();
    for h in doc.headings {
        if h.level > max_depth {
            continue;
        }
        let indent = usize::from(h.level.saturating_sub(min_level)) * 2;
        for _ in 0..indent {
            out.push(' ');
        }
        out.push_str(&format!("- [{}](#{})\n", h.text, h.slug));
    }
    out
}

pub fn upsert_toc(src: &str, max_depth: u8) -> String {
    const START: &str = "<!-- TOC -->";
    const END: &str = "<!-- /TOC -->";

    let body = render_toc_markdown(src, max_depth);
    let block = format!("{START}\n{body}{END}");

    if let Some(s_idx) = src.find(START)
        && let Some(e_rel) = src[s_idx..].find(END)
    {
        let e_idx = s_idx + e_rel + END.len();
        let mut out = String::with_capacity(src.len() + block.len());
        out.push_str(&src[..s_idx]);
        out.push_str(&block);
        out.push_str(&src[e_idx..]);
        return out;
    }

    // Otherwise insert cleanly after front-matter (if any) or at top
    let doc = parse(src);
    let insert_at = doc.front_matter.as_ref().map_or(0, |fm| fm.span.end);
    let mut out = String::with_capacity(src.len() + block.len() + 4);
    out.push_str(&src[..insert_at]);
    if insert_at > 0 && !out.ends_with("\n\n") {
        out.push('\n');
    }
    out.push_str(&block);
    out.push_str("\n\n");
    out.push_str(src[insert_at..].trim_start_matches('\n'));
    out
}

pub fn insert_empty_table(rows: usize, cols: usize) -> String {
    let cols = cols.max(1);
    let aligns = vec![Alignment::None; cols];
    let header: Vec<String> = (1..=cols).map(|c| format!("Column {c}")).collect();
    let body = vec![vec![String::new(); cols]; rows.max(1)];
    format_table_lines(&aligns, &header, &body).join("\n")
}

pub fn csv_to_markdown_table(csv: &str) -> Result<String, &'static str> {
    let records = parse_csv_records(csv);
    if records.is_empty() {
        return Err("empty CSV input");
    }
    let ncols = records.iter().map(Vec::len).max().unwrap_or(0);
    if ncols == 0 {
        return Err("CSV has no columns");
    }
    let mut header = records[0].clone();
    header.resize(ncols, String::new());
    let rows: Vec<Vec<String>> = records[1..]
        .iter()
        .map(|r| {
            let mut row = r.clone();
            row.resize(ncols, String::new());
            row
        })
        .collect();
    let aligns = vec![Alignment::None; ncols];
    Ok(format_table_lines(&aligns, &header, &rows).join("\n"))
}

fn parse_csv_records(input: &str) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if in_quotes {
            if b == b'"' {
                if bytes.get(i + 1).copied() == Some(b'"') {
                    field.push('"');
                    i += 2;
                } else {
                    in_quotes = false;
                    i += 1;
                }
            } else {
                let ch = input[i..].chars().next().unwrap();
                field.push(ch);
                i += ch.len_utf8();
            }
        } else {
            match b {
                b'"' if field.is_empty() => {
                    in_quotes = true;
                    i += 1;
                }
                b',' => {
                    row.push(escape_cell(&field));
                    field.clear();
                    i += 1;
                }
                b'\r' => i += 1,
                b'\n' => {
                    row.push(escape_cell(&field));
                    field.clear();
                    if row.iter().any(|c| !c.is_empty()) || !records.is_empty() {
                        records.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                    i += 1;
                }
                _ => {
                    let ch = input[i..].chars().next().unwrap();
                    field.push(ch);
                    i += ch.len_utf8();
                }
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(escape_cell(&field));
        records.push(row);
    }
    records
}

fn escape_cell(raw: &str) -> String {
    raw.trim().replace('|', "\\|")
}
