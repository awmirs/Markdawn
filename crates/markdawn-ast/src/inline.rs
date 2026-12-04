use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkDef {
    pub url: String,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    SoftBreak,
    HardBreak,
    Code(String),
    Math(String),
    Emphasis(Vec<Inline>),
    Strong(Vec<Inline>),
    Strikethrough(Vec<Inline>),
    Link {
        text: Vec<Inline>,
        url: String,
        title: Option<String>,
    },
    Image {
        alt: String,
        src: String,
        title: Option<String>,
    },
    FootnoteRef(String),
}

pub fn normalize_ref_label(label: &str) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in label.trim().chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            prev_space = false;
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

pub fn plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    collect_plain_text(inlines, &mut out);
    out
}

fn collect_plain_text(inlines: &[Inline], out: &mut String) {
    for node in inlines {
        match node {
            Inline::Text(t) | Inline::Code(t) | Inline::Math(t) => out.push_str(t),
            Inline::SoftBreak | Inline::HardBreak => out.push(' '),
            Inline::Emphasis(c) | Inline::Strong(c) | Inline::Strikethrough(c) => {
                collect_plain_text(c, out);
            }
            Inline::Link { text, .. } => collect_plain_text(text, out),
            Inline::Image { alt, .. } => out.push_str(alt),
            Inline::FootnoteRef(id) => {
                out.push('[');
                out.push_str(id);
                out.push(']');
            }
        }
    }
}

pub fn parse_inlines(src: &str, defs: &BTreeMap<String, LinkDef>) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let bytes = src.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            // Backslash escape or hard break (`\<newline>`)
            b'\\' => {
                if i + 1 < bytes.len() {
                    let next = bytes[i + 1];
                    if next == b'\n' {
                        flush_text(&mut buf, &mut out);
                        out.push(Inline::HardBreak);
                        i += 2;
                        continue;
                    }
                    if next == b'\r' && i + 2 < bytes.len() && bytes[i + 2] == b'\n' {
                        flush_text(&mut buf, &mut out);
                        out.push(Inline::HardBreak);
                        i += 3;
                        continue;
                    }
                    if next.is_ascii_punctuation() {
                        buf.push(next as char);
                        i += 2;
                        continue;
                    }
                }
                buf.push('\\');
                i += 1;
            }

            // Line break (check two+ trailing spaces before \n for hard break)
            b'\n' => {
                let trailing_spaces = buf.len() - buf.trim_end_matches(' ').len();
                if trailing_spaces >= 2 {
                    buf.truncate(buf.len() - trailing_spaces);
                    flush_text(&mut buf, &mut out);
                    out.push(Inline::HardBreak);
                } else {
                    if trailing_spaces == 1 {
                        buf.pop();
                    }
                    flush_text(&mut buf, &mut out);
                    out.push(Inline::SoftBreak);
                }
                i += 1;
                // Strip leading spaces after line break per CommonMark
                while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                    i += 1;
                }
            }
            b'\r' => {
                i += 1;
            }

            // Code span (`...`)
            b'`' => {
                if let Some((code, end)) = try_parse_code_span(src, i) {
                    flush_text(&mut buf, &mut out);
                    out.push(Inline::Code(code));
                    i = end;
                } else {
                    let count = count_byte(bytes, i, b'`');
                    for _ in 0..count {
                        buf.push('`');
                    }
                    i += count;
                }
            }

            // Inline math ($...$)
            b'$' => {
                if let Some((math, end)) = try_parse_inline_math(src, i) {
                    flush_text(&mut buf, &mut out);
                    out.push(Inline::Math(math));
                    i = end;
                } else {
                    buf.push('$');
                    i += 1;
                }
            }

            // Image (![alt](src))
            b'!' if i + 1 < bytes.len() && bytes[i + 1] == b'[' => {
                if let Some((img, end)) = try_parse_image(src, i, defs) {
                    flush_text(&mut buf, &mut out);
                    out.push(img);
                    i = end;
                } else {
                    buf.push('!');
                    i += 1;
                }
            }

            // Footnote ref ([^id]) or Link ([text](url) / [text][ref])
            b'[' => {
                if let Some((node, end)) = try_parse_footnote_or_link(src, i, defs) {
                    flush_text(&mut buf, &mut out);
                    out.push(node);
                    i = end;
                } else {
                    buf.push('[');
                    i += 1;
                }
            }

            // Autolink (<https://...> or <user@host>)
            b'<' => {
                if let Some((node, end)) = try_parse_autolink(src, i) {
                    flush_text(&mut buf, &mut out);
                    out.push(node);
                    i = end;
                } else {
                    buf.push('<');
                    i += 1;
                }
            }

            // HTML character entity (&amp;, &#123;, &#x1F;)
            b'&' => {
                if let Some((decoded, end)) = try_decode_entity(src, i) {
                    buf.push_str(&decoded);
                    i = end;
                } else {
                    buf.push('&');
                    i += 1;
                }
            }

            // Strikethrough (~~...~~)
            b'~' if i + 1 < bytes.len() && bytes[i + 1] == b'~' => {
                if let Some((inner, end)) = try_parse_delimited(src, i, b"~~") {
                    flush_text(&mut buf, &mut out);
                    out.push(Inline::Strikethrough(parse_inlines(inner, defs)));
                    i = end;
                } else {
                    buf.push_str("~~");
                    i += 2;
                }
            }

            // Emphasis / Strong (* or _)
            b'*' | b'_' => {
                if let Some((node, end)) = try_parse_emphasis(src, i, b, defs) {
                    flush_text(&mut buf, &mut out);
                    out.push(node);
                    i = end;
                } else {
                    buf.push(b as char);
                    i += 1;
                }
            }

            // Plain UTF-8 character
            _ => {
                let ch = src[i..].chars().next().unwrap();
                buf.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    flush_text(&mut buf, &mut out);
    out
}

fn flush_text(buf: &mut String, out: &mut Vec<Inline>) {
    if buf.is_empty() {
        return;
    }
    let taken = std::mem::take(buf);
    if let Some(Inline::Text(prev)) = out.last_mut() {
        prev.push_str(&taken);
    } else {
        out.push(Inline::Text(taken));
    }
}

fn count_byte(bytes: &[u8], start: usize, target: u8) -> usize {
    let mut n = 0;
    while start + n < bytes.len() && bytes[start + n] == target {
        n += 1;
    }
    n
}

fn try_parse_code_span(src: &str, start: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    let open_len = count_byte(bytes, start, b'`');
    let mut i = start + open_len;

    while i < bytes.len() {
        if bytes[i] == b'`' {
            let close_len = count_byte(bytes, i, b'`');
            if close_len == open_len {
                let raw = &src[start + open_len..i];
                let mut code = raw.replace(['\r', '\n'], " ");
                if code.len() >= 2
                    && code.starts_with(' ')
                    && code.ends_with(' ')
                    && code.bytes().any(|b| b != b' ')
                {
                    code = code[1..code.len() - 1].to_string();
                }
                return Some((code, i + close_len));
            }
            i += close_len;
        } else {
            i += src[i..].chars().next()?.len_utf8();
        }
    }
    None
}

fn try_parse_inline_math(src: &str, start: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    // Require single `$` ($$ is display math or literal)
    if start + 1 >= bytes.len() || bytes[start + 1] == b'$' {
        return None;
    }
    // Opening `$` cannot be followed by whitespace
    if bytes[start + 1].is_ascii_whitespace() {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b'\n' => return None,
            b'$' => {
                if bytes[i - 1].is_ascii_whitespace() {
                    return None;
                }
                // Avoid treating `$5 and $10` as inline math
                if i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                    return None;
                }
                let inner = src[start + 1..i].to_string();
                return Some((inner, i + 1));
            }
            _ => i += src[i..].chars().next()?.len_utf8(),
        }
    }
    None
}

fn try_parse_delimited<'a>(src: &'a str, start: usize, delim: &[u8]) -> Option<(&'a str, usize)> {
    let dlen = delim.len();
    let bytes = src.as_bytes();
    if start + dlen >= bytes.len() || bytes[start + dlen].is_ascii_whitespace() {
        return None;
    }
    let mut i = start + dlen;
    while i + dlen <= bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b'`'
            && let Some((_, end)) = try_parse_code_span(src, i)
        {
            i = end;
            continue;
        }
        if &bytes[i..i + dlen] == delim && !bytes[i - 1].is_ascii_whitespace() {
            return Some((&src[start + dlen..i], i + dlen));
        }
        i += src[i..].chars().next()?.len_utf8();
    }
    None
}

fn is_flanking(src: &str, open_start: usize, delim_len: usize, delim: u8) -> (bool, bool) {
    let before = src[..open_start].chars().next_back();
    let after = src[open_start + delim_len..].chars().next();

    let before_ws = before.is_none_or(char::is_whitespace);
    let after_ws = after.is_none_or(char::is_whitespace);
    let before_punct = before.is_some_and(is_unicode_punct);
    let after_punct = after.is_some_and(is_unicode_punct);

    let left = !after_ws && (!after_punct || before_ws || before_punct);
    let right = !before_ws && (!before_punct || after_ws || after_punct);

    if delim == b'_' {
        (
            left && (!right || before_punct),
            right && (!left || after_punct),
        )
    } else {
        (left, right)
    }
}

fn is_unicode_punct(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace())
}

fn try_parse_emphasis(
    src: &str,
    start: usize,
    delim: u8,
    defs: &BTreeMap<String, LinkDef>,
) -> Option<(Inline, usize)> {
    let bytes = src.as_bytes();
    let run = count_byte(bytes, start, delim);
    let (can_open, _) = is_flanking(src, start, run, delim);
    if !can_open {
        return None;
    }

    // Try 2-char strong first when run >= 2, then 1-char emphasis
    for target in if run >= 2 { [2usize, 1] } else { [1, 0] } {
        if target == 0 {
            continue;
        }
        let mut i = start + target;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == b'`'
                && let Some((_, end)) = try_parse_code_span(src, i)
            {
                i = end;
                continue;
            }
            if bytes[i] == delim {
                let close_run = count_byte(bytes, i, delim);
                let (_, can_close) = is_flanking(src, i, close_run, delim);
                if can_close && close_run >= target {
                    let inner = &src[start + target..i];
                    if !inner.is_empty() {
                        let children = parse_inlines(inner, defs);
                        let node = if target == 2 {
                            Inline::Strong(children)
                        } else {
                            Inline::Emphasis(children)
                        };
                        return Some((node, i + target));
                    }
                }
                i += close_run;
            } else {
                i += src[i..].chars().next()?.len_utf8();
            }
        }
    }
    None
}

fn find_closing_bracket(src: &str, open_bracket: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    let mut i = open_bracket;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b'`' => {
                if let Some((_, end)) = try_parse_code_span(src, i) {
                    i = end;
                } else {
                    i += count_byte(bytes, i, b'`');
                }
            }
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += src[i..].chars().next()?.len_utf8(),
        }
    }
    None
}

fn try_parse_image(
    src: &str,
    start: usize,
    defs: &BTreeMap<String, LinkDef>,
) -> Option<(Inline, usize)> {
    let close_bracket = find_closing_bracket(src, start + 1)?;
    let alt_raw = &src[start + 2..close_bracket];
    let alt = plain_text(&parse_inlines(alt_raw, defs));
    let (def, end) = parse_link_tail(src, close_bracket + 1, alt_raw, defs)?;
    Some((
        Inline::Image {
            alt,
            src: def.url,
            title: def.title,
        },
        end,
    ))
}

fn try_parse_footnote_or_link(
    src: &str,
    start: usize,
    defs: &BTreeMap<String, LinkDef>,
) -> Option<(Inline, usize)> {
    let close_bracket = find_closing_bracket(src, start)?;
    let label_raw = &src[start + 1..close_bracket];

    // Check footnote reference [^id] (must not be followed by `:` definition or `(`/`[`)
    if let Some(fn_id) = label_raw.strip_prefix('^')
        && !fn_id.is_empty()
        && !fn_id.chars().any(char::is_whitespace)
    {
        let after = src.as_bytes().get(close_bracket + 1).copied();
        if after != Some(b':') && after != Some(b'(') {
            return Some((Inline::FootnoteRef(fn_id.to_string()), close_bracket + 1));
        }
    }

    let (def, end) = parse_link_tail(src, close_bracket + 1, label_raw, defs)?;
    Some((
        Inline::Link {
            text: parse_inlines(label_raw, defs),
            url: def.url,
            title: def.title,
        },
        end,
    ))
}

fn parse_link_tail(
    src: &str,
    after_bracket: usize,
    fallback_label: &str,
    defs: &BTreeMap<String, LinkDef>,
) -> Option<(LinkDef, usize)> {
    let bytes = src.as_bytes();
    if after_bracket < bytes.len() && bytes[after_bracket] == b'(' {
        return parse_inline_destination(src, after_bracket);
    }
    if after_bracket < bytes.len() && bytes[after_bracket] == b'[' {
        let close2 = find_closing_bracket(src, after_bracket)?;
        let ref_raw = &src[after_bracket + 1..close2];
        let key = if ref_raw.is_empty() {
            normalize_ref_label(fallback_label)
        } else {
            normalize_ref_label(ref_raw)
        };
        return defs.get(&key).cloned().map(|d| (d, close2 + 1));
    }
    // Shortcut reference link [label]
    let key = normalize_ref_label(fallback_label);
    defs.get(&key).cloned().map(|d| (d, after_bracket))
}

pub fn parse_inline_destination(src: &str, open_paren: usize) -> Option<(LinkDef, usize)> {
    let bytes = src.as_bytes();
    let mut i = open_paren + 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }

    let url = if i < bytes.len() && bytes[i] == b'<' {
        i += 1;
        let url_start = i;
        while i < bytes.len() && bytes[i] != b'>' && bytes[i] != b'\n' {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
            } else {
                i += 1;
            }
        }
        if i >= bytes.len() || bytes[i] != b'>' {
            return None;
        }
        let u = unescape_ascii(&src[url_start..i]);
        i += 1;
        u
    } else {
        let url_start = i;
        let mut parens = 0usize;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' if i + 1 < bytes.len() => i += 2,
                b'(' => {
                    parens += 1;
                    i += 1;
                }
                b')' => {
                    if parens == 0 {
                        break;
                    }
                    parens -= 1;
                    i += 1;
                }
                c if c.is_ascii_whitespace() => break,
                _ => i += src[i..].chars().next()?.len_utf8(),
            }
        }
        unescape_ascii(&src[url_start..i])
    };

    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }

    let mut title = None;
    if i < bytes.len() && matches!(bytes[i], b'"' | b'\'' | b'(') {
        let close_quote = if bytes[i] == b'(' { b')' } else { bytes[i] };
        i += 1;
        let t_start = i;
        while i < bytes.len() && bytes[i] != close_quote {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
            } else {
                i += src[i..].chars().next()?.len_utf8();
            }
        }
        if i >= bytes.len() {
            return None;
        }
        title = Some(unescape_ascii(&src[t_start..i]));
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
    }

    if i < bytes.len() && bytes[i] == b')' {
        Some((LinkDef { url, title }, i + 1))
    } else {
        None
    }
}

fn try_parse_autolink(src: &str, start: usize) -> Option<(Inline, usize)> {
    let rest = &src[start + 1..];
    let end_rel = rest.find('>')?;
    let inner = &rest[..end_rel];
    if inner.contains(char::is_whitespace) || inner.contains('<') {
        return None;
    }
    if inner.contains("://") || inner.starts_with("mailto:") {
        return Some((
            Inline::Link {
                text: vec![Inline::Text(inner.to_string())],
                url: inner.to_string(),
                title: None,
            },
            start + 1 + end_rel + 1,
        ));
    }
    if let Some((user, domain)) = inner.split_once('@')
        && !user.is_empty()
        && domain.contains('.')
    {
        return Some((
            Inline::Link {
                text: vec![Inline::Text(inner.to_string())],
                url: format!("mailto:{inner}"),
                title: None,
            },
            start + 1 + end_rel + 1,
        ));
    }
    None
}

fn try_decode_entity(src: &str, start: usize) -> Option<(String, usize)> {
    let rest = &src[start + 1..];
    let semi = rest.find(';')?;
    if semi == 0 || semi > 16 {
        return None;
    }
    let name = &rest[..semi];
    let decoded = if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
        let code = u32::from_str_radix(hex, 16).ok()?;
        char::from_u32(code).unwrap_or('\u{FFFD}').to_string()
    } else if let Some(dec) = name.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        char::from_u32(code).unwrap_or('\u{FFFD}').to_string()
    } else {
        match name {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            "nbsp" => "\u{00A0}",
            "ndash" => "\u{2013}",
            "mdash" => "\u{2014}",
            "hellip" => "\u{2026}",
            "copy" => "\u{00A9}",
            "reg" => "\u{00AE}",
            "trade" => "\u{2122}",
            "larr" => "\u{2190}",
            "rarr" => "\u{2192}",
            "uarr" => "\u{2191}",
            "darr" => "\u{2193}",
            "times" => "\u{00D7}",
            "divide" => "\u{00F7}",
            "plusmn" => "\u{00B1}",
            "deg" => "\u{00B0}",
            "middot" => "\u{00B7}",
            "laquo" => "\u{00AB}",
            "raquo" => "\u{00BB}",
            "lsquo" => "\u{2018}",
            "rsquo" => "\u{2019}",
            "ldquo" => "\u{201C}",
            "rdquo" => "\u{201D}",
            _ => return None,
        }
        .to_string()
    };
    Some((decoded, start + 1 + semi + 1))
}

fn unescape_ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && next.is_ascii_punctuation()
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}
