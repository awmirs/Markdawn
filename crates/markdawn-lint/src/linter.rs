use std::collections::BTreeSet;

use markdawn_ast::{Block, BlockKind, Document, Inline, Span, parse, slugify};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LintSeverity {
    Warning,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LintCode {
    BrokenAnchor,
    BrokenRelativeLink,
    DuplicateHeading,
    MissingImageAlt,
    UndefinedFootnote,
    UnusedFootnote,
    UnalignedTable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintIssue {
    pub code: LintCode,
    pub severity: LintSeverity,
    pub message: String,
    pub line: usize,
    pub span: Span,
    pub suggestion: Option<String>,
}

pub fn lint_markdown(src: &str, project_files: Option<&[String]>) -> Vec<LintIssue> {
    let doc = parse(src);
    let mut issues = Vec::new();

    // 1. Check duplicate heading slugs
    let mut seen_base = BTreeSet::new();
    let valid_slugs: BTreeSet<String> = doc.headings.iter().map(|h| h.slug.clone()).collect();
    for h in &doc.headings {
        let base = slugify(&h.text);
        if !seen_base.insert(base) {
            issues.push(LintIssue {
                code: LintCode::DuplicateHeading,
                severity: LintSeverity::Info,
                message: format!("Duplicate heading '{}' creates disambiguated anchor '#{}'", h.text, h.slug),
                line: doc.line_index.line_of(h.span.start),
                span: h.span,
                suggestion: None,
            });
        }
    }

    // 2. Walk blocks for links, images, footnotes, and unaligned tables
    let defined_footnotes: BTreeSet<String> = doc.footnotes.iter().map(|f| f.id.clone()).collect();
    let mut used_footnotes = BTreeSet::new();

    walk_blocks(
        src,
        &doc,
        &doc.blocks,
        &valid_slugs,
        &defined_footnotes,
        project_files,
        &mut used_footnotes,
        &mut issues,
    );

    // 3. Check unused footnote definitions
    for f in &doc.footnotes {
        if !used_footnotes.contains(&f.id) {
            issues.push(LintIssue {
                code: LintCode::UnusedFootnote,
                severity: LintSeverity::Info,
                message: format!("Footnote '[^{}]' is defined but never referenced", f.id),
                line: doc.line_index.line_of(f.span.start),
                span: f.span,
                suggestion: None,
            });
        }
    }

    issues
}

#[allow(clippy::too_many_arguments)]
fn walk_blocks(
    src: &str,
    doc: &Document,
    blocks: &[Block],
    valid_slugs: &BTreeSet<String>,
    defined_footnotes: &BTreeSet<String>,
    project_files: Option<&[String]>,
    used_footnotes: &mut BTreeSet<String>,
    issues: &mut Vec<LintIssue>,
) {
    for block in blocks {
        let line = doc.line_index.line_of(block.span.start);
        match &block.kind {
            BlockKind::Heading { inlines, .. } | BlockKind::Paragraph(inlines) => {
                walk_inlines(
                    inlines,
                    block.span,
                    line,
                    valid_slugs,
                    defined_footnotes,
                    project_files,
                    used_footnotes,
                    issues,
                );
            }
            BlockKind::Table {
                alignments,
                header,
                rows,
            } => {
                for cell in header {
                    walk_inlines(
                        cell,
                        block.span,
                        line,
                        valid_slugs,
                        defined_footnotes,
                        project_files,
                        used_footnotes,
                        issues,
                    );
                }
                for row in rows {
                    for cell in row {
                        walk_inlines(
                            cell,
                            block.span,
                            line,
                            valid_slugs,
                            defined_footnotes,
                            project_files,
                            used_footnotes,
                            issues,
                        );
                    }
                }
                if let Some(raw_table) = src.get(block.span.start..block.span.end) {
                    let formatted = crate::formatter::format_markdown(
                        raw_table,
                        &crate::formatter::FormatOptions::default(),
                    );
                    if raw_table.trim_end() != formatted.trim_end() {
                        let _ = alignments;
                        issues.push(LintIssue {
                            code: LintCode::UnalignedTable,
                            severity: LintSeverity::Info,
                            message: "Markdown table columns are unaligned".to_string(),
                            line,
                            span: block.span,
                            suggestion: Some(formatted.trim_end().to_string()),
                        });
                    }
                }
            }
            BlockKind::BlockQuote(children) | BlockKind::Callout { blocks: children, .. } => {
                walk_blocks(
                    src,
                    doc,
                    children,
                    valid_slugs,
                    defined_footnotes,
                    project_files,
                    used_footnotes,
                    issues,
                );
            }
            BlockKind::List { items, .. } => {
                for item in items {
                    walk_blocks(
                        src,
                        doc,
                        &item.blocks,
                        valid_slugs,
                        defined_footnotes,
                        project_files,
                        used_footnotes,
                        issues,
                    );
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_inlines(
    inlines: &[Inline],
    span: Span,
    line: usize,
    valid_slugs: &BTreeSet<String>,
    defined_footnotes: &BTreeSet<String>,
    project_files: Option<&[String]>,
    used_footnotes: &mut BTreeSet<String>,
    issues: &mut Vec<LintIssue>,
) {
    for node in inlines {
        match node {
            Inline::Emphasis(c) | Inline::Strong(c) | Inline::Strikethrough(c) => {
                walk_inlines(
                    c,
                    span,
                    line,
                    valid_slugs,
                    defined_footnotes,
                    project_files,
                    used_footnotes,
                    issues,
                );
            }
            Inline::Link { text, url, .. } => {
                walk_inlines(
                    text,
                    span,
                    line,
                    valid_slugs,
                    defined_footnotes,
                    project_files,
                    used_footnotes,
                    issues,
                );
                if let Some(slug) = url.strip_prefix('#') {
                    if !slug.is_empty() && !valid_slugs.contains(slug) {
                        let suggestion = closest_match(slug, valid_slugs.iter().map(String::as_str));
                        issues.push(LintIssue {
                            code: LintCode::BrokenAnchor,
                            severity: LintSeverity::Warning,
                            message: format!("Broken heading anchor '#{slug}'"),
                            line,
                            span,
                            suggestion: suggestion.map(|s| format!("#{s}")),
                        });
                    }
                } else {
                    check_relative_target(url, span, line, project_files, issues);
                }
            }
            Inline::Image { alt, src, .. } => {
                if alt.trim().is_empty() {
                    issues.push(LintIssue {
                        code: LintCode::MissingImageAlt,
                        severity: LintSeverity::Info,
                        message: format!("Image '{src}' is missing alt text"),
                        line,
                        span,
                        suggestion: None,
                    });
                }
                check_relative_target(src, span, line, project_files, issues);
            }
            Inline::FootnoteRef(id) => {
                used_footnotes.insert(id.clone());
                if !defined_footnotes.contains(id) {
                    issues.push(LintIssue {
                        code: LintCode::UndefinedFootnote,
                        severity: LintSeverity::Warning,
                        message: format!("Undefined footnote reference '[^{id}]'"),
                        line,
                        span,
                        suggestion: None,
                    });
                }
            }
            _ => {}
        }
    }
}

fn check_relative_target(
    url: &str,
    span: Span,
    line: usize,
    project_files: Option<&[String]>,
    issues: &mut Vec<LintIssue>,
) {
    let Some(files) = project_files else {
        return;
    };
    let clean = url.split(['?', '#']).next().unwrap_or("").trim();
    if clean.is_empty()
        || clean.contains("://")
        || clean.starts_with("mailto:")
        || clean.starts_with("data:")
    {
        return;
    }
    let norm = clean.trim_start_matches("./").replace('\\', "/");
    let found = files
        .iter()
        .any(|f| f == &norm || f.ends_with(&format!("/{norm}")));
    if !found {
        issues.push(LintIssue {
            code: LintCode::BrokenRelativeLink,
            severity: LintSeverity::Warning,
            message: format!("Target file not found in project: '{clean}'"),
            line,
            span,
            suggestion: closest_match(&norm, files.iter().map(String::as_str)),
        });
    }
}

fn closest_match<'a>(needle: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for cand in candidates {
        let dist = edit_distance(needle, cand);
        if dist <= (needle.len().max(cand.len()) / 2).max(2)
            && best.as_ref().is_none_or(|(b, _)| dist < *b)
        {
            best = Some((dist, cand.to_string()));
        }
    }
    best.map(|(_, s)| s)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=bc.len()).collect();
    let mut cur = vec![0usize; bc.len() + 1];
    for (i, &ca) in ac.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in bc.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (cur[j] + 1).min(prev[j + 1] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[bc.len()]
}
