mod math;

use markdawn_ast::{
    Alignment, Block, BlockKind, CalloutKind, Document, HeadingEntry, Inline, plain_text,
};
use markdawn_diagram::{is_diagram_fence, render_mermaid_svg_inline};
use markdawn_font::FontSet;
use markdawn_highlight::{TokenKind, tokenize};
use markdawn_style::{DocumentStyle, TemplateVars, expand_template};

pub trait AssetResolver {
    fn resolve_data_uri(&self, path: &str) -> Option<String>;
}

pub struct NoopAssetResolver;

impl AssetResolver for NoopAssetResolver {
    fn resolve_data_uri(&self, _path: &str) -> Option<String> {
        None
    }
}

pub struct PreviewRender {
    pub css: String,
    pub body_html: String,
    pub headings: Vec<HeadingEntry>,
}

pub fn render_standalone_html(
    doc: &Document,
    style: &DocumentStyle,
    vars: &TemplateVars,
    assets: &dyn AssetResolver,
) -> String {
    render_standalone_html_with_fonts(doc, style, vars, assets, &FontSet::standard_sans())
}

pub fn render_standalone_html_with_fonts(
    doc: &Document,
    style: &DocumentStyle,
    vars: &TemplateVars,
    assets: &dyn AssetResolver,
    fonts: &FontSet,
) -> String {
    let title = doc
        .front_matter
        .as_ref()
        .and_then(|fm| fm.title.as_deref())
        .filter(|t| !t.is_empty())
        .unwrap_or(if vars.title.is_empty() {
            "Document"
        } else {
            vars.title.as_str()
        });

    let css = build_stylesheet(style, vars);
    let body = render_body(doc, style, assets, fonts);
    let watermark_html = style
        .watermark
        .as_ref()
        .map(|w| format!("<div class=\"md-watermark\">{}</div>", escape_html(w)))
        .unwrap_or_default();

    format!(
        concat!(
            "<!doctype html>\n",
            "<html lang=\"en\">\n",
            "<head>\n",
            "  <meta charset=\"utf-8\" />\n",
            "  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n",
            "  <meta name=\"generator\" content=\"Markdawn\" />\n",
            "  <title>{title}</title>\n",
            "  <style>\n{css}\n  </style>\n",
            "</head>\n",
            "<body>\n",
            "  {watermark}\n",
            "  <article class=\"markdawn-doc\">\n{body}\n  </article>\n",
            "</body>\n",
            "</html>\n"
        ),
        title = escape_html(title),
        css = css,
        watermark = watermark_html,
        body = body,
    )
}

pub fn render_preview(
    doc: &Document,
    style: &DocumentStyle,
    vars: &TemplateVars,
    assets: &dyn AssetResolver,
) -> PreviewRender {
    render_preview_with_fonts(doc, style, vars, assets, &FontSet::standard_sans())
}

pub fn render_preview_with_fonts(
    doc: &Document,
    style: &DocumentStyle,
    vars: &TemplateVars,
    assets: &dyn AssetResolver,
    fonts: &FontSet,
) -> PreviewRender {
    PreviewRender {
        css: build_stylesheet(style, vars),
        body_html: render_body(doc, style, assets, fonts),
        headings: doc.headings.clone(),
    }
}

pub fn encode_data_uri(bytes: &[u8], path_hint: &str) -> String {
    let mime = detect_mime(bytes, path_hint);
    let b64 = base64_encode(bytes);
    format!("data:{mime};base64,{b64}")
}

fn detect_mime(bytes: &[u8], path: &str) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return "image/png";
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg";
    }
    if bytes.starts_with(b"GIF8") {
        return "image/gif";
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp";
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]);
    let trimmed = head.trim_start_matches('\u{FEFF}').trim_start();
    if trimmed.starts_with("<svg")
        || ((trimmed.starts_with("<?xml") || trimmed.starts_with("<!DOCTYPE"))
            && trimmed.contains("<svg"))
    {
        return "image/svg+xml";
    }
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".svg") {
        "image/svg+xml"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else {
        "application/octet-stream"
    }
}

pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn build_stylesheet(style: &DocumentStyle, vars: &TemplateVars) -> String {
    let header_left = escape_css_content(&expand_template(&style.header.left, vars));
    let header_right = escape_css_content(&expand_template(&style.header.right, vars));
    let footer_left = escape_css_content(&expand_template(&style.footer.left, vars));
    let page_size_css = style.page_size.css_name();
    let orient_css = match style.orientation {
        markdawn_style::Orientation::Portrait => "portrait",
        markdawn_style::Orientation::Landscape => "landscape",
    };

    format!(
        r#"@page {{
        size: {page_size_css} {orient_css};
        margin: {mt:.2}pt {mr:.2}pt {mb:.2}pt {ml:.2}pt;
        @top-left {{ content: "{header_left}"; font-size: 9pt; color: {muted}; }}
        @top-right {{ content: "{header_right}"; font-size: 9pt; color: {muted}; }}
        @bottom-left {{ content: "{footer_left}"; font-size: 9pt; color: {muted}; }}
        @bottom-right {{ content: "Page " counter(page) " of " counter(pages); font-size: 9pt; color: {muted}; }}
        }}
        :root {{
        --md-bg: {bg};
        --md-fg: {fg};
        --md-muted: {muted};
        --md-accent: {accent};
        --md-link: {link};
        --md-border: {border};
        --md-heading: {heading};
        --md-code-bg: {code_bg};
        --md-code-fg: {code_fg};
        --md-quote-bg: {quote_bg};
        --md-quote-border: {quote_border};
        --md-th-bg: {th_bg};
        --md-tr-stripe: {stripe_bg};
        --tok-kw: {tkw};
        --tok-ty: {tty};
        --tok-str: {tstr};
        --tok-num: {tnum};
        --tok-cmt: {tcmt};
        --tok-fn: {tfn};
        --tok-op: {top};
        --tok-attr: {tattr};
        --tok-add: {tadd};
        --tok-del: {tdel};
        }}
        html, body {{
        margin: 0;
        padding: 0;
        background: var(--md-bg);
        color: var(--md-fg);
        font-family: {body_font};
        font-size: {base_pt}pt;
        line-height: {line_height};
        }}
        .markdawn-doc {{
        max-width: {max_w}px;
        margin: 0 auto;
        padding: 32px 28px 64px;
        }}
        .md-cover {{
        border-bottom: 2px solid var(--md-accent);
        padding-bottom: 18px;
        margin-bottom: 28px;
        }}
        .md-cover-title {{ margin: 0 0 8px; font-size: 2.2em; color: var(--md-heading); }}
        .md-cover-meta {{ color: var(--md-muted); font-size: 0.92em; display: flex; gap: 16px; flex-wrap: wrap; }}
        .md-toc {{
        background: var(--md-code-bg);
        border: 1px solid var(--md-border);
        border-radius: 6px;
        padding: 14px 18px;
        margin: 0 0 24px;
        }}
        .md-toc-title {{ font-weight: 700; margin-bottom: 8px; color: var(--md-heading); }}
        .md-toc ul {{ list-style: none; padding-left: 14px; margin: 4px 0; }}
        .md-toc li {{ margin: 3px 0; }}
        h1, h2, h3, h4, h5, h6 {{
        font-family: {heading_font};
        color: var(--md-heading);
        margin: 1.35em 0 0.55em;
        line-height: 1.25;
        page-break-after: avoid;
        }}
        h1 {{ font-size: {h1}em; border-bottom: 1px solid var(--md-border); padding-bottom: 0.25em; }}
        h2 {{ font-size: {h2}em; border-bottom: 1px solid var(--md-border); padding-bottom: 0.2em; }}
        h3 {{ font-size: {h3}em; }}
        h4 {{ font-size: {h4}em; }}
        h5 {{ font-size: {h5}em; }}
        h6 {{ font-size: {h6}em; color: var(--md-muted); }}
        p {{ margin: 0 0 {p_space}pt; }}
        a {{ color: var(--md-link); text-decoration: none; }}
        a:hover {{ text-decoration: underline; }}
        code {{
        font-family: {mono_font};
        font-size: 0.9em;
        background: var(--md-code-bg);
        color: var(--md-code-fg);
        padding: 0.15em 0.35em;
        border-radius: 4px;
        }}
        pre {{
        font-family: {mono_font};
        background: var(--md-code-bg);
        color: var(--md-code-fg);
        border: 1px solid var(--md-border);
        border-radius: 6px;
        padding: 12px 14px;
        overflow-x: auto;
        line-height: 1.48;
        page-break-inside: avoid;
        }}
        pre code {{ background: transparent; padding: 0; font-size: 0.88em; }}
        .md-code-ln {{ display: inline-block; width: 2.5em; color: var(--md-muted); user-select: none; }}
        .tok-kw {{ color: var(--tok-kw); font-weight: 600; }}
        .tok-ty {{ color: var(--tok-ty); }}
        .tok-str {{ color: var(--tok-str); }}
        .tok-num {{ color: var(--tok-num); }}
        .tok-cmt {{ color: var(--tok-cmt); font-style: italic; }}
        .tok-fn {{ color: var(--tok-fn); }}
        .tok-op {{ color: var(--tok-op); }}
        .tok-attr {{ color: var(--tok-attr); }}
        .tok-add {{ color: var(--tok-add); }}
        .tok-del {{ color: var(--tok-del); }}
        blockquote {{
        margin: 14px 0;
        padding: 10px 14px;
        background: var(--md-quote-bg);
        border-left: 4px solid var(--md-quote-border);
        border-radius: 0 6px 6px 0;
        }}
        blockquote > :last-child {{ margin-bottom: 0; }}
        .md-callout {{
        margin: 14px 0;
        padding: 12px 14px;
        border-left: 4px solid var(--md-accent);
        background: var(--md-quote-bg);
        border-radius: 0 6px 6px 0;
        page-break-inside: avoid;
        }}
        .md-callout-title {{ font-weight: 700; margin-bottom: 6px; }}
        .md-callout-note {{ border-left-color: #0969da; }}
        .md-callout-tip {{ border-left-color: #1a7f37; }}
        .md-callout-important {{ border-left-color: #8250df; }}
        .md-callout-warning {{ border-left-color: #9a6700; }}
        .md-callout-caution {{ border-left-color: #cf222e; }}
        table {{
        width: 100%;
        border-collapse: collapse;
        margin: 16px 0;
        page-break-inside: avoid;
        }}
        th, td {{
        border: 1px solid var(--md-border);
        padding: 7px 11px;
        }}
        th {{ background: var(--md-th-bg); font-weight: 600; }}
        tbody tr:nth-child(even) {{ background: var(--md-tr-stripe); }}
        img {{ max-width: 100%; height: auto; border-radius: 4px; }}
        .markdawn-doc svg, .markdawn-doc canvas.md-svg-bmp {{ max-width: 100%; height: auto; }}
        .md-diagram {{ margin: 18px 0; text-align: center; page-break-inside: avoid; contain: layout style; }}
        .md-diagram svg, .md-diagram canvas {{ max-width: {diag_max_w}%; height: auto; display: inline-block; }}
        .md-diagram svg text {{ font-family: {body_font}; }}
        .md-diagram svg text.m {{ font-family: {mono_font}; }}
        .md-diagram-error {{ padding: 10px 14px; border: 1px solid #cf222e; border-radius: 6px; color: #cf222e; background: var(--md-quote-bg); text-align: left; font-size: 0.92em; }}
        hr {{ border: 0; border-top: 1px solid var(--md-border); margin: 22px 0; }}
        .md-pagebreak {{ page-break-after: always; break-after: page; height: 0; }}
        .md-math-block {{ text-align: center; margin: 14px 0; font-size: 1.08em; }}
        .md-math {{ font-family: "Cambria Math", "STIX Two Math", Georgia, serif; }}
        .md-frac {{ display: inline-flex; flex-direction: column; vertical-align: middle; text-align: center; margin: 0 2px; font-size: 0.88em; }}
        .md-frac-num {{ border-bottom: 1px solid currentColor; padding: 0 3px; }}
        .md-frac-den {{ padding: 0 3px; }}
        .md-sqrt-rad {{ border-top: 1px solid currentColor; padding-left: 2px; }}
        .md-footnotes {{ margin-top: 28px; padding-top: 12px; border-top: 1px solid var(--md-border); font-size: 0.9em; }}
        .md-watermark {{
        position: fixed; top: 45%; left: 50%;
        transform: translate(-50%, -50%) rotate(-32deg);
        font-size: 4.5em; font-weight: 700; opacity: 0.07; pointer-events: none;
        }}
        @media print {{
        .markdawn-doc {{ max-width: none; padding: 0; }}
        }}
        {custom_css}"#,
        mt = style.margins.top,
        mr = style.margins.right,
        mb = style.margins.bottom,
        ml = style.margins.left,
        bg = style.bg.to_css(),
        fg = style.fg.to_css(),
        muted = style.muted.to_css(),
        accent = style.accent.to_css(),
        link = style.link.to_css(),
        border = style.border.to_css(),
        heading = style.heading_color.to_css(),
        code_bg = style.code_bg.to_css(),
        code_fg = style.code_fg.to_css(),
        quote_bg = style.quote_bg.to_css(),
        quote_border = style.quote_border.to_css(),
        th_bg = style.table_header_bg.to_css(),
        stripe_bg = style.table_stripe_bg.to_css(),
        tkw = style.syntax.keyword.to_css(),
        tty = style.syntax.type_name.to_css(),
        tstr = style.syntax.string.to_css(),
        tnum = style.syntax.number.to_css(),
        tcmt = style.syntax.comment.to_css(),
        tfn = style.syntax.function.to_css(),
        top = style.syntax.operator.to_css(),
        tattr = style.syntax.attribute.to_css(),
        tadd = style.syntax.diff_add.to_css(),
        tdel = style.syntax.diff_del.to_css(),
        body_font = style.body_font,
        heading_font = style.heading_font,
        mono_font = style.mono_font,
        base_pt = style.base_font_pt,
        line_height = style.line_height,
        max_w = style.content_max_width_px,
        h1 = style.heading_scales[0],
        h2 = style.heading_scales[1],
        h3 = style.heading_scales[2],
        h4 = style.heading_scales[3],
        h5 = style.heading_scales[4],
        h6 = style.heading_scales[5],
        p_space = style.paragraph_spacing_pt,
        diag_max_w = style.diagram.max_width_pct.clamp(25, 100),
        custom_css = style.custom_css,
    )
}

fn render_body(
    doc: &Document,
    style: &DocumentStyle,
    assets: &dyn AssetResolver,
    fonts: &FontSet,
) -> String {
    let mut out = String::new();

    if style.cover_page
        && let Some(ref fm) = doc.front_matter
        && (fm.title.is_some() || fm.author.is_some() || fm.date.is_some())
    {
        out.push_str("<header class=\"md-cover\">");
        if let Some(ref t) = fm.title {
            out.push_str(&format!("<h1 class=\"md-cover-title\">{}</h1>", escape_html(t)));
        }
        out.push_str("<div class=\"md-cover-meta\">");
        if let Some(ref a) = fm.author {
            out.push_str(&format!("<span>{}</span>", escape_html(a)));
        }
        if let Some(ref d) = fm.date {
            out.push_str(&format!("<span>{}</span>", escape_html(d)));
        }
        out.push_str("</div></header>\n");
    }

    let heading_numbers = compute_heading_numbers(&doc.headings);

    if style.toc && !doc.headings.is_empty() {
        out.push_str("<nav class=\"md-toc\"><div class=\"md-toc-title\">Table of Contents</div><ul>\n");
        for (idx, h) in doc.headings.iter().enumerate() {
            let indent = (usize::from(h.level).saturating_sub(1)) * 14;
            let num_prefix = if style.number_headings {
                format!("{} ", heading_numbers[idx])
            } else {
                String::new()
            };
            out.push_str(&format!(
                "<li style=\"margin-left:{indent}px\"><a href=\"#{}\">{}{}</a></li>\n",
                escape_html(&h.slug),
                escape_html(&num_prefix),
                escape_html(&h.text)
            ));
        }
        out.push_str("</ul></nav>\n");
    }

    let mut h_idx = 0usize;
    for block in &doc.blocks {
        render_block(
            block,
            doc,
            style,
            assets,
            fonts,
            &heading_numbers,
            &mut h_idx,
            &mut out,
        );
    }

    if !doc.footnotes.is_empty() {
        out.push_str("<section class=\"md-footnotes\"><ol>\n");
        for f in &doc.footnotes {
            let id = escape_html(&f.id);
            out.push_str(&format!("<li id=\"fn-{id}\">"));
            for b in &f.blocks {
                render_block(b, doc, style, assets, fonts, &heading_numbers, &mut h_idx, &mut out);
            }
            out.push_str(&format!(" <a href=\"#fnref-{id}\">↩</a></li>\n"));
        }
        out.push_str("</ol></section>\n");
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn render_block(
    block: &Block,
    doc: &Document,
    style: &DocumentStyle,
    assets: &dyn AssetResolver,
    fonts: &FontSet,
    heading_numbers: &[String],
    h_idx: &mut usize,
    out: &mut String,
) {
    let line = doc.line_index.line_of(block.span.start);
    let end_line = doc
        .line_index
        .line_of(block.span.end.saturating_sub(1).max(block.span.start))
        .max(line);
    match &block.kind {
        BlockKind::Heading {
            level,
            slug,
            inlines,
        } => {
            let prefix = if style.number_headings && *h_idx < heading_numbers.len() {
                format!("{} ", heading_numbers[*h_idx])
            } else {
                String::new()
            };
            *h_idx += 1;
            out.push_str(&format!(
                "<h{level} id=\"{}\" data-source-line=\"{line}\" data-source-end=\"{end_line}\">{}{}</h{level}>\n",
                escape_html(slug),
                escape_html(&prefix),
                render_inlines(inlines, assets)
            ));
        }
        BlockKind::Paragraph(inlines) => {
            out.push_str(&format!(
                "<p data-source-line=\"{line}\" data-source-end=\"{end_line}\">{}</p>\n",
                render_inlines(inlines, assets)
            ));
        }
        BlockKind::CodeBlock { info, code, .. } => {
            if is_diagram_fence(info.as_deref()) {
                let svg = render_mermaid_svg_inline(code, style, fonts);
                out.push_str(&format!(
                    "<figure class=\"md-diagram md-mermaid\" data-source-line=\"{line}\" data-source-end=\"{end_line}\">{svg}</figure>\n"
                ));
            } else {
                out.push_str(&format!(
                    "<pre data-source-line=\"{line}\" data-source-end=\"{end_line}\"><code>{}</code></pre>\n",
                    render_code(code, info.as_deref(), style.code_line_numbers)
                ));
            }
        }
        BlockKind::MathBlock(tex) => {
            out.push_str(&format!(
                "<div data-source-line=\"{line}\" data-source-end=\"{end_line}\">{}</div>\n",
                math::render_math_html(tex, true)
            ));
        }
        BlockKind::BlockQuote(children) => {
            out.push_str(&format!("<blockquote data-source-line=\"{line}\" data-source-end=\"{end_line}\">\n"));
            for c in children {
                render_block(c, doc, style, assets, fonts, heading_numbers, h_idx, out);
            }
            out.push_str("</blockquote>\n");
        }
        BlockKind::Callout {
            kind,
            title,
            blocks,
        } => {
            let (cls, default_title) = match kind {
                CalloutKind::Note => ("md-callout-note", "Note"),
                CalloutKind::Tip => ("md-callout-tip", "Tip"),
                CalloutKind::Important => ("md-callout-important", "Important"),
                CalloutKind::Warning => ("md-callout-warning", "Warning"),
                CalloutKind::Caution => ("md-callout-caution", "Caution"),
            };
            let heading = title.as_deref().unwrap_or(default_title);
            out.push_str(&format!(
                "<div class=\"md-callout {cls}\" data-source-line=\"{line}\" data-source-end=\"{end_line}\"><div class=\"md-callout-title\" data-source-line=\"{line}\" data-source-end=\"{line}\">{}</div>\n",
                escape_html(heading)
            ));
            for c in blocks {
                render_block(c, doc, style, assets, fonts, heading_numbers, h_idx, out);
            }
            out.push_str("</div>\n");
        }
        BlockKind::List {
            ordered,
            start,
            tight,
            items,
        } => {
            if *ordered {
                if *start == 1 {
                    out.push_str(&format!("<ol data-source-line=\"{line}\" data-source-end=\"{end_line}\">\n"));
                } else {
                    out.push_str(&format!("<ol start=\"{start}\" data-source-line=\"{line}\" data-source-end=\"{end_line}\">\n"));
                }
            } else {
                out.push_str(&format!("<ul data-source-line=\"{line}\" data-source-end=\"{end_line}\">\n"));
            }
            for item in items {
                let item_line = doc.line_index.line_of(item.span.start);
                let item_end = doc
                    .line_index
                    .line_of(item.span.end.saturating_sub(1).max(item.span.start))
                    .max(item_line);
                out.push_str(&format!(
                    "<li data-source-line=\"{item_line}\" data-source-end=\"{item_end}\">"
                ));
                if let Some(checked) = item.checked {
                    let attr = if checked { " checked" } else { "" };
                    out.push_str(&format!("<input type=\"checkbox\" disabled{attr} /> "));
                }
                if *tight
                    && item.blocks.len() == 1
                    && let BlockKind::Paragraph(inlines) = &item.blocks[0].kind
                {
                    out.push_str(&render_inlines(inlines, assets));
                } else {
                    for b in &item.blocks {
                        render_block(b, doc, style, assets, fonts, heading_numbers, h_idx, out);
                    }
                }
                out.push_str("</li>\n");
            }
            out.push_str(if *ordered { "</ol>\n" } else { "</ul>\n" });
        }
        BlockKind::Table {
            alignments,
            header,
            rows,
        } => {
            out.push_str(&format!("<table data-source-line=\"{line}\" data-source-end=\"{end_line}\"><thead><tr data-source-line=\"{line}\" data-source-end=\"{line}\">"));
            for (idx, cell) in header.iter().enumerate() {
                let align = align_attr(alignments.get(idx).copied().unwrap_or(Alignment::None));
                out.push_str(&format!("<th{align}>{}</th>", render_inlines(cell, assets)));
            }
            out.push_str("</tr></thead><tbody>\n");
            for (r_idx, row) in rows.iter().enumerate() {
                let row_line = (line + 2 + r_idx).min(end_line);
                out.push_str(&format!("<tr data-source-line=\"{row_line}\" data-source-end=\"{row_line}\">"));
                for (idx, cell) in row.iter().enumerate() {
                    let align = align_attr(alignments.get(idx).copied().unwrap_or(Alignment::None));
                    out.push_str(&format!("<td{align}>{}</td>", render_inlines(cell, assets)));
                }
                out.push_str("</tr>\n");
            }
            out.push_str("</tbody></table>\n");
        }
        BlockKind::ThematicBreak => {
            out.push_str(&format!("<hr data-source-line=\"{line}\" data-source-end=\"{end_line}\" />\n"));
        }
        BlockKind::PageBreak => {
            out.push_str(&format!("<div class=\"md-pagebreak\" data-source-line=\"{line}\" data-source-end=\"{end_line}\"></div>\n"));
        }
        BlockKind::HtmlBlock(raw) => {
            out.push_str(raw);
            out.push('\n');
        }
    }
}

fn render_code(code: &str, info: Option<&str>, with_line_numbers: bool) -> String {
    let tokens = tokenize(code, info);
    let mut out = String::with_capacity(code.len() * 2);
    let mut line_no = 1usize;
    if with_line_numbers {
        out.push_str(&format!("<span class=\"md-code-ln\">{line_no:>3}</span>"));
    }

    for tok in tokens {
        let cls = match tok.kind {
            TokenKind::Plain | TokenKind::Punctuation => None,
            TokenKind::Keyword => Some("tok-kw"),
            TokenKind::Type => Some("tok-ty"),
            TokenKind::String => Some("tok-str"),
            TokenKind::Number => Some("tok-num"),
            TokenKind::Comment => Some("tok-cmt"),
            TokenKind::Function => Some("tok-fn"),
            TokenKind::Operator => Some("tok-op"),
            TokenKind::Attribute => Some("tok-attr"),
            TokenKind::DiffAdd => Some("tok-add"),
            TokenKind::DiffDel => Some("tok-del"),
            TokenKind::DiffHeader => Some("tok-attr"),
        };

        if with_line_numbers && tok.text.contains('\n') {
            for (seg_idx, seg) in tok.text.split('\n').enumerate() {
                if seg_idx > 0 {
                    out.push('\n');
                    line_no += 1;
                    out.push_str(&format!("<span class=\"md-code-ln\">{line_no:>3}</span>"));
                }
                push_token(&mut out, cls, seg);
            }
        } else {
            push_token(&mut out, cls, tok.text);
        }
    }
    out
}

fn push_token(out: &mut String, cls: Option<&str>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(c) = cls {
        out.push_str("<span class=\"");
        out.push_str(c);
        out.push_str("\">");
        out.push_str(&escape_html(text));
        out.push_str("</span>");
    } else {
        out.push_str(&escape_html(text));
    }
}

fn render_inlines(inlines: &[Inline], assets: &dyn AssetResolver) -> String {
    let mut out = String::new();
    for node in inlines {
        match node {
            Inline::Text(t) => out.push_str(&escape_html(t)),
            Inline::SoftBreak => out.push('\n'),
            Inline::HardBreak => out.push_str("<br />\n"),
            Inline::Code(c) => {
                out.push_str("<code>");
                out.push_str(&escape_html(c));
                out.push_str("</code>");
            }
            Inline::Math(m) => out.push_str(&math::render_math_html(m, false)),
            Inline::Emphasis(c) => {
                out.push_str("<em>");
                out.push_str(&render_inlines(c, assets));
                out.push_str("</em>");
            }
            Inline::Strong(c) => {
                out.push_str("<strong>");
                out.push_str(&render_inlines(c, assets));
                out.push_str("</strong>");
            }
            Inline::Strikethrough(c) => {
                out.push_str("<del>");
                out.push_str(&render_inlines(c, assets));
                out.push_str("</del>");
            }
            Inline::Link { text, url, title } => {
                let safe_url = sanitize_url(url);
                let title_attr = title
                    .as_ref()
                    .map(|t| format!(" title=\"{}\"", escape_html(t)))
                    .unwrap_or_default();
                out.push_str(&format!(
                    "<a href=\"{}\"{title_attr}>{}</a>",
                    escape_html(safe_url),
                    render_inlines(text, assets)
                ));
            }
            Inline::Image { alt, src, title } => {
                let resolved = assets
                    .resolve_data_uri(src)
                    .unwrap_or_else(|| sanitize_url(src).to_string());
                let title_attr = title
                    .as_ref()
                    .map(|t| format!(" title=\"{}\"", escape_html(t)))
                    .unwrap_or_default();
                out.push_str(&format!(
                    "<img src=\"{}\" alt=\"{}\"{title_attr} />",
                    escape_html(&resolved),
                    escape_html(alt)
                ));
            }
            Inline::FootnoteRef(id) => {
                let esc = escape_html(id);
                out.push_str(&format!(
                    "<sup id=\"fnref-{esc}\"><a href=\"#fn-{esc}\">[{esc}]</a></sup>"
                ));
            }
        }
    }
    out
}

fn compute_heading_numbers(headings: &[HeadingEntry]) -> Vec<String> {
    let mut counts = [0usize; 6];
    let mut out = Vec::with_capacity(headings.len());
    for h in headings {
        let lvl = usize::from(h.level.clamp(1, 6)) - 1;
        counts[lvl] += 1;
        for c in &mut counts[lvl + 1..] {
            *c = 0;
        }
        let num = counts[..=lvl]
            .iter()
            .filter(|&&n| n > 0)
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(".");
        out.push(format!("{num}."));
    }
    out
}

fn align_attr(align: Alignment) -> &'static str {
    match align {
        Alignment::None => "",
        Alignment::Left => " style=\"text-align:left\"",
        Alignment::Center => " style=\"text-align:center\"",
        Alignment::Right => " style=\"text-align:right\"",
    }
}

fn sanitize_url(url: &str) -> &str {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("vbscript:") {
        "#"
    } else {
        trimmed
    }
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn escape_css_content(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Helper to build plain text summary of rendered document title
pub fn infer_document_title(doc: &Document, fallback_name: &str) -> String {
    if let Some(ref fm) = doc.front_matter
        && let Some(ref title) = fm.title
        && !title.trim().is_empty()
    {
        return title.trim().to_string();
    }
    if let Some(Block {
        kind: BlockKind::Heading { inlines, .. },
        ..
    }) = doc.blocks.first()
    {
        let txt = plain_text(inlines);
        if !txt.trim().is_empty() {
            return txt;
        }
    }
    fallback_name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdawn_ast::parse;

    struct FakeImg;
    impl AssetResolver for FakeImg {
        fn resolve_data_uri(&self, path: &str) -> Option<String> {
            (path == "logo.png").then(|| encode_data_uri(&[0x89, b'P', b'N', b'G', 1, 2], path))
        }
    }

    #[test]
    fn renders_standalone_html_with_math_toc_code_and_data_uri() {
        let md = "---\ntitle: Offline Guide\ntoc: true\n---\n\n# Overview\n\n$$\\frac{a^2}{\\sqrt{b}}$$\n\n```rust\nfn ok() {}\n```\n\n![Logo](logo.png)\n";
        let doc = parse(md);
        let mut style = DocumentStyle::preset("technical-spec");
        style.apply_front_matter(doc.front_matter.as_ref().unwrap());
        let vars = TemplateVars {
            title: infer_document_title(&doc, "guide.md"),
            ..Default::default()
        };

        let html = render_standalone_html(&doc, &style, &vars, &FakeImg);
        assert!(html.contains("<!doctype html>"));
        assert!(html.contains("Table of Contents"));
        assert!(html.contains("md-frac"));
        assert!(html.contains("tok-kw"));
        assert!(html.contains("data:image/png;base64,"));
    }

    #[test]
    fn renders_mermaid_diagram_as_inline_svg_figure() {
        let md = "```mermaid\nflowchart LR\n  A[API] --> B[DB]\n```\n";
        let doc = parse(md);
        let style = DocumentStyle::preset("github-dark");
        let html = render_standalone_html(&doc, &style, &TemplateVars::default(), &NoopAssetResolver);
        assert!(html.contains("md-diagram md-mermaid"));
        assert!(html.contains("<svg"));
        assert!(html.contains("API"));
        assert!(html.contains("DB"));
    }

    #[test]
    fn emits_source_line_and_end_anchors_for_scroll_sync() {
        let md = "# Title\n\n- item 1\n- item 2\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let doc = parse(md);
        let prev = render_preview(&doc, &DocumentStyle::default(), &TemplateVars::default(), &NoopAssetResolver);
        assert!(prev.body_html.contains("data-source-line=\"1\" data-source-end=\"1\""));
        assert!(prev.body_html.contains("<li data-source-line=\"3\" data-source-end=\"3\">"));
        assert!(prev.body_html.contains("<tr data-source-line=\"8\" data-source-end=\"8\">"));
    }
}
