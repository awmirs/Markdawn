use markdawn_ast::{Block, BlockKind, Inline, Span, parse};
use markdawn_lint::{FormatOptions as MdFormatOptions, LintCode, LintSeverity, format_markdown, lint_markdown, upsert_toc};
use openidea_plugin::language_features::{
    DocumentLink, DocumentSymbol, FoldRange, FormatOptions,
};
use openidea_plugin::providers::{
    CodeAction, CompletionItem, CompletionKind, CompletionList, Document as EdDoc,
};
use openidea_plugin::{Diagnostic, Position, Range, Severity, TextEdit, text};

pub fn span_to_range(src: &str, span: Span) -> Range {
    Range::new(text::position(src, span.start), text::position(src, span.end))
}

pub fn build_diagnostics(doc: &EdDoc, project_files: Option<&[String]>) -> Vec<Diagnostic> {
    let issues = lint_markdown(&doc.text, project_files);
    let mut diags: Vec<Diagnostic> = issues
        .into_iter()
        .map(|issue| {
            let sev = match issue.severity {
                LintSeverity::Warning => Severity::Warning,
                LintSeverity::Info => Severity::Info,
            };
            let code_str = match issue.code {
                LintCode::BrokenAnchor => "broken-anchor",
                LintCode::BrokenRelativeLink => "broken-relative-link",
                LintCode::DuplicateHeading => "duplicate-heading",
                LintCode::MissingImageAlt => "missing-image-alt",
                LintCode::UndefinedFootnote => "undefined-footnote",
                LintCode::UnusedFootnote => "unused-footnote",
                LintCode::UnalignedTable => "unaligned-table",
            };
            let mut diag = Diagnostic::new(span_to_range(&doc.text, issue.span), sev, issue.message);
            diag.code = Some(code_str.to_string());
            diag.source = Some("markdawn".to_string());
            diag
        })
        .collect();

    let parsed = parse(&doc.text);
    collect_diagram_diagnostics(&doc.text, &parsed.blocks, &mut diags);
    diags
}

fn collect_diagram_diagnostics(src: &str, blocks: &[Block], out: &mut Vec<Diagnostic>) {
    for b in blocks {
        match &b.kind {
            BlockKind::CodeBlock { info, code, .. }
                if markdawn_diagram::is_diagram_fence(info.as_deref()) =>
            {
                if let Some(err) = markdawn_diagram::validate_mermaid(code) {
                    let start_pos = text::position(src, b.span.start);
                    let target_line = start_pos.line + err.line as u32;
                    let end_pos = text::position(src, b.span.end);
                    let range = if target_line <= end_pos.line {
                        Range::new(Position::new(target_line, 0), Position::new(target_line, 80))
                    } else {
                        span_to_range(src, b.span)
                    };
                    let mut diag = Diagnostic::new(range, Severity::Warning, err.message);
                    diag.code = Some("mermaid-syntax".to_string());
                    diag.source = Some("markdawn".to_string());
                    out.push(diag);
                }
            }
            BlockKind::BlockQuote(children) | BlockKind::Callout { blocks: children, .. } => {
                collect_diagram_diagnostics(src, children, out);
            }
            BlockKind::List { items, .. } => {
                for it in items {
                    collect_diagram_diagnostics(src, &it.blocks, out);
                }
            }
            _ => {}
        }
    }
}

pub fn build_format_edits(doc: &EdDoc, _options: FormatOptions) -> Vec<TextEdit> {
    let formatted = format_markdown(&doc.text, &MdFormatOptions::default());
    if formatted == doc.text {
        return Vec::new();
    }
    let full = Range::new(Position::new(0, 0), text::position(&doc.text, doc.text.len()));
    vec![TextEdit {
        range: full,
        text: formatted,
    }]
}

pub fn build_completions(
    doc: &EdDoc,
    at: Position,
    project_files: Option<&[String]>,
) -> CompletionList {
    let Some(byte_idx) = text::offset(&doc.text, at) else {
        return CompletionList::default();
    };
    let before = &doc.text[..byte_idx];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line_prefix = &before[line_start..];
    let mut items = Vec::new();

    // 1. Heading anchor completion: `[text](#...`
    if let Some(hash_pos) = line_prefix.rfind("](#") {
        let typed = &line_prefix[hash_pos + 3..];
        if !typed.contains(')') {
            let parsed = parse(&doc.text);
            let rep_start = text::position(&doc.text, line_start + hash_pos + 2);
            let replace = Some(Range::new(rep_start, at));
            for h in parsed.headings {
                let label = format!("#{}", h.slug);
                let mut item = CompletionItem::new(&label, CompletionKind::Reference);
                item.detail = Some(format!("H{} — {}", h.level, h.text));
                item.replace = replace;
                items.push(item);
            }
            return CompletionList {
                items,
                incomplete: true,
            };
        }
    }

    // 2. Relative project file / image completion: `](...` or `![](...`
    if let Some(paren_pos) = line_prefix.rfind("](") {
        let typed = &line_prefix[paren_pos + 2..];
        if !typed.contains(')') && !typed.starts_with("http") && !typed.starts_with('#') {
            let is_image = line_prefix[..paren_pos].contains("![");
            let rep_start = text::position(&doc.text, line_start + paren_pos + 2);
            let replace = Some(Range::new(rep_start, at));
            if let Some(files) = project_files {
                for f in files {
                    let lower = f.to_ascii_lowercase();
                    let is_img_file = lower.ends_with(".png")
                        || lower.ends_with(".jpg")
                        || lower.ends_with(".jpeg")
                        || lower.ends_with(".svg")
                        || lower.ends_with(".webp")
                        || lower.ends_with(".gif");
                    if is_image && !is_img_file {
                        continue;
                    }
                    let mut item = CompletionItem::new(f, CompletionKind::File);
                    item.detail = Some(if is_img_file { "Image asset" } else { "Project file" }.into());
                    item.replace = replace;
                    items.push(item);
                }
            }
            return CompletionList {
                items,
                incomplete: true,
            };
        }
    }

    // 3. Callout type completion after `> [!`
    if line_prefix.trim_start().starts_with("> [!") && !line_prefix.contains(']') {
        let idx = line_prefix.rfind("[!").unwrap_or(0);
        let rep_start = text::position(&doc.text, line_start + idx);
        let replace = Some(Range::new(rep_start, at));
        for (tag, desc) in [
            ("[!NOTE]", "Informational callout"),
            ("[!TIP]", "Helpful advice callout"),
            ("[!IMPORTANT]", "Key information callout"),
            ("[!WARNING]", "Warning notice callout"),
            ("[!CAUTION]", "Danger / caution callout"),
        ] {
            let mut item = CompletionItem::new(tag, CompletionKind::Keyword);
            item.detail = Some(desc.into());
            item.replace = replace;
            items.push(item);
        }
        return CompletionList {
            items,
            incomplete: true,
        };
    }

    // 3b. Mermaid diagram fence templates starting with ```mer / ```dia
    let trimmed_pfx = line_prefix.trim_start();
    if trimmed_pfx.starts_with("```m") || trimmed_pfx.starts_with("```d") {
        let tick_pos = line_prefix.find("```").unwrap_or(0);
        let rep_start = text::position(&doc.text, line_start + tick_pos);
        let replace = Some(Range::new(rep_start, at));
        for (label, snippet, detail) in [
            (
                "```mermaid (flowchart)",
                "```mermaid\nflowchart TD\n  A[Start] --> B{Condition}\n  B -->|Yes| C[Done]\n  B -->|No| D[Retry]\n```",
                "Insert Mermaid Flowchart",
            ),
            (
                "```mermaid (sequence)",
                "```mermaid\nsequenceDiagram\n  participant A as Client\n  participant B as Server\n  A->>B: Request\n  B-->>A: Response\n```",
                "Insert Mermaid Sequence Diagram",
            ),
            (
                "```mermaid (class)",
                "```mermaid\nclassDiagram\n  class Service {\n    +run()\n  }\n```",
                "Insert Mermaid Class Diagram",
            ),
            (
                "```mermaid (state)",
                "```mermaid\nstateDiagram-v2\n  [*] --> Idle\n  Idle --> Running : start\n  Running --> [*]\n```",
                "Insert Mermaid State Diagram",
            ),
            (
                "```mermaid (erDiagram)",
                "```mermaid\nerDiagram\n  USER ||--o{ ORDER : places\n```",
                "Insert Mermaid ER Diagram",
            ),
            (
                "```mermaid (pie)",
                "```mermaid\npie showData\n  title Breakdown\n  \"Core\" : 70\n  \"Tests\" : 30\n```",
                "Insert Mermaid Pie Chart",
            ),
            (
                "```mermaid (gantt)",
                "```mermaid\ngantt\n  title Schedule\n  section Phase 1\n  Design :a1, 2026-01-01, 5d\n  Build :after a1, 7d\n```",
                "Insert Mermaid Gantt Chart",
            ),
        ] {
            let mut item = CompletionItem::new(label, CompletionKind::Snippet);
            item.insert_text = snippet.to_string();
            item.detail = Some(detail.to_string());
            item.replace = replace;
            items.push(item);
        }
        return CompletionList {
            items,
            incomplete: true,
        };
    }

    // 4. Emoji / symbol shortcodes starting with `:`
    if let Some(colon_rel) = line_prefix.rfind(':') {
        let tail = &line_prefix[colon_rel..];
        if !tail.contains(' ') && tail.len() <= 16 {
            let rep_start = text::position(&doc.text, line_start + colon_rel);
            let replace = Some(Range::new(rep_start, at));
            for (code, glyph) in [
                (":check:", "✅"),
                (":cross:", "❌"),
                (":warn:", "⚠️"),
                (":info:", "ℹ️"),
                (":bulb:", "💡"),
                (":rocket:", "🚀"),
                (":bug:", "🐛"),
                (":star:", "⭐"),
                (":arrow:", "→"),
                (":mdash:", "—"),
            ] {
                let mut item = CompletionItem::new(code, CompletionKind::Snippet);
                item.insert_text = glyph.to_string();
                item.detail = Some(format!("Insert {glyph}"));
                item.filter_text = Some(code.to_string());
                item.replace = replace;
                items.push(item);
            }
            return CompletionList {
                items,
                incomplete: true,
            };
        }
    }

    CompletionList::default()
}

pub fn build_code_actions(
    doc: &EdDoc,
    selection: Range,
    project_files: Option<&[String]>,
) -> Vec<CodeAction> {
    let mut actions = Vec::new();
    let sel_start = text::offset(&doc.text, selection.start).unwrap_or(0);
    let sel_end = text::offset(&doc.text, selection.end).unwrap_or(sel_start);
    let issues = lint_markdown(&doc.text, project_files);

    for issue in issues {
        if issue.span.end < sel_start || issue.span.start > sel_end {
            continue;
        }
        let Some(ref suggestion) = issue.suggestion else {
            continue;
        };
        match issue.code {
            LintCode::UnalignedTable => {
                actions.push(CodeAction {
                    title: "Markdawn: Align Markdown table".into(),
                    kind: Some("quickfix".into()),
                    preferred: true,
                    edits: vec![(
                        doc.path.clone(),
                        vec![TextEdit {
                            range: span_to_range(&doc.text, issue.span),
                            text: format!("{suggestion}\n"),
                        }],
                    )],
                    data: None,
                });
            }
            LintCode::BrokenAnchor => {
                if let Some(slice) = doc.text.get(issue.span.start..issue.span.end)
                    && let Some(rel) = slice.find("](#")
                {
                    let bad_start = issue.span.start + rel + 2;
                    let bad_len = slice[rel + 2..]
                        .find([')', ' '])
                        .unwrap_or(slice[rel + 2..].len());
                    let range = span_to_range(&doc.text, Span::new(bad_start, bad_start + bad_len));
                    actions.push(CodeAction {
                        title: format!("Replace broken anchor with '{suggestion}'"),
                        kind: Some("quickfix".into()),
                        preferred: true,
                        edits: vec![(
                            doc.path.clone(),
                            vec![TextEdit {
                                range,
                                text: suggestion.clone(),
                            }],
                        )],
                        data: None,
                    });
                }
            }
            _ => {}
        }
    }

    // Refactoring: Insert / Update TOC
    let with_toc = upsert_toc(&doc.text, 3);
    if with_toc != doc.text {
        actions.push(CodeAction {
            title: "Markdawn: Insert / Update Table of Contents".into(),
            kind: Some("refactor".into()),
            preferred: false,
            edits: vec![(
                doc.path.clone(),
                vec![TextEdit {
                    range: Range::new(Position::new(0, 0), text::position(&doc.text, doc.text.len())),
                    text: with_toc,
                }],
            )],
            data: None,
        });
    }

    // Refactoring: Format whole Markdown document
    let formatted = format_markdown(&doc.text, &MdFormatOptions::default());
    if formatted != doc.text {
        actions.push(CodeAction {
            title: "Markdawn: Format Document & Align Tables".into(),
            kind: Some("refactor".into()),
            preferred: false,
            edits: vec![(
                doc.path.clone(),
                vec![TextEdit {
                    range: Range::new(Position::new(0, 0), text::position(&doc.text, doc.text.len())),
                    text: formatted,
                }],
            )],
            data: None,
        });
    }

    actions
}

pub fn build_document_links(doc: &EdDoc) -> Vec<DocumentLink> {
    let parsed = parse(&doc.text);
    let mut links = Vec::new();
    for block in &parsed.blocks {
        collect_links_in_block(block, &doc.text, &mut links);
    }
    links
}

fn collect_links_in_block(block: &Block, src: &str, out: &mut Vec<DocumentLink>) {
    match &block.kind {
        BlockKind::Heading { inlines, .. } | BlockKind::Paragraph(inlines) => {
            collect_links_in_inlines(inlines, block.span, src, out);
        }
        BlockKind::BlockQuote(c) | BlockKind::Callout { blocks: c, .. } => {
            for b in c {
                collect_links_in_block(b, src, out);
            }
        }
        BlockKind::List { items, .. } => {
            for item in items {
                for b in &item.blocks {
                    collect_links_in_block(b, src, out);
                }
            }
        }
        _ => {}
    }
}

fn collect_links_in_inlines(inlines: &[Inline], block_span: Span, src: &str, out: &mut Vec<DocumentLink>) {
    let slice = src.get(block_span.start..block_span.end).unwrap_or("");
    for node in inlines {
        match node {
            Inline::Link { url, .. }
                if url.starts_with("https://") || url.starts_with("http://") =>
            {
                if let Some(rel) = slice.find(url.as_str()) {
                    let s = block_span.start + rel;
                    out.push(DocumentLink {
                        range: span_to_range(src, Span::new(s, s + url.len())),
                        target: url.clone(),
                    });
                }
            }
            Inline::Emphasis(c) | Inline::Strong(c) | Inline::Strikethrough(c) => {
                collect_links_in_inlines(c, block_span, src, out);
            }
            _ => {}
        }
    }
}

pub fn build_folding(doc: &EdDoc) -> Vec<FoldRange> {
    let parsed = parse(&doc.text);
    let mut ranges = Vec::new();
    let total_lines = parsed.line_index.line_count() as u32;

    // Heading sections
    for (idx, h) in parsed.headings.iter().enumerate() {
        let start_line = (parsed.line_index.line_of(h.span.start) as u32).saturating_sub(1);
        let end_line = parsed.headings[idx + 1..]
            .iter()
            .find(|next| next.level <= h.level)
            .map_or(total_lines.saturating_sub(1), |next| {
                (parsed.line_index.line_of(next.span.start) as u32).saturating_sub(2)
            });
        if end_line > start_line {
            ranges.push(FoldRange {
                start_line,
                end_line,
                kind: "region".into(),
            });
        }
    }

    // Fenced code blocks & tables
    for b in &parsed.blocks {
        if matches!(b.kind, BlockKind::CodeBlock { .. } | BlockKind::Table { .. }) {
            let s = (parsed.line_index.line_of(b.span.start) as u32).saturating_sub(1);
            let e = (parsed.line_index.line_of(b.span.end.saturating_sub(1)) as u32).saturating_sub(1);
            if e > s {
                ranges.push(FoldRange {
                    start_line: s,
                    end_line: e,
                    kind: "region".into(),
                });
            }
        }
    }
    ranges
}

pub fn build_document_symbols(doc: &EdDoc) -> Vec<DocumentSymbol> {
    let parsed = parse(&doc.text);
    let mut symbols = Vec::with_capacity(parsed.headings.len());
    let mut stack: Vec<(u8, u32)> = Vec::new();

    for (idx, h) in parsed.headings.iter().enumerate() {
        while stack.last().is_some_and(|&(lvl, _)| lvl >= h.level) {
            stack.pop();
        }
        let parent = stack.last().map(|&(_, p_idx)| p_idx);
        let range = span_to_range(&doc.text, h.span);
        symbols.push(DocumentSymbol {
            name: h.text.clone(),
            detail: format!("H{}", h.level),
            kind: "string".into(),
            range,
            selection_range: range,
            parent,
        });
        stack.push((h.level, idx as u32));
    }
    symbols
}
