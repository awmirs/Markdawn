use std::collections::BTreeMap;

use markdawn_ast::{Alignment, Block, BlockKind, CalloutKind, Document, Inline, plain_text};
use markdawn_font::{FontRole, FontSet};
use markdawn_highlight::{TokenKind, tokenize};
use markdawn_diagram::{is_diagram_fence, render_mermaid_vector, scene_to_vector};
use markdawn_style::{DocumentStyle, Rgba, TemplateVars, expand_template};
pub use markdawn_svg::{
    FillRule, GradientStop, LineCap, LineJoin, Paint, PathCmd, PathFill, PathStroke, SvgDocument,
    VectorOp, VectorScene, is_svg_bytes, parse_svg,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LinkTarget {
    Url(String),
    Anchor(String),
    Page { page_idx: usize, y_pt: f32 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinkRect {
    pub rect: Rect,
    pub target: LinkTarget,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    pub level: u8,
    pub title: String,
    pub slug: String,
    pub page_idx: usize,
    pub y_pt: f32,
}

#[derive(Debug, Clone)]
pub enum ImagePayload {
    JpegRaw(Vec<u8>),
    PngRaw(Vec<u8>),
    Rgba { width: u32, height: u32, pixels: Vec<u8> },
    Svg(SvgDocument),
}

#[derive(Debug, Clone)]
pub struct EmbeddedImage {
    pub width: u32,
    pub height: u32,
    pub payload: ImagePayload,
}

pub trait ImageProvider {
    fn load_image(&self, path: &str) -> Option<EmbeddedImage>;
}

pub struct NoopImageProvider;

impl ImageProvider for NoopImageProvider {
    fn load_image(&self, _path: &str) -> Option<EmbeddedImage> {
        None
    }
}

/// Sniffs dimensions from PNG `IHDR` or JPEG `SOF0..SOF2` headers without external crates.
pub fn sniff_embedded_image(bytes: Vec<u8>) -> Option<EmbeddedImage> {
    if bytes.len() >= 24 && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        if w > 0 && h > 0 {
            return Some(EmbeddedImage {
                width: w,
                height: h,
                payload: ImagePayload::PngRaw(bytes),
            });
        }
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if matches!(marker, 0xD8 | 0xD9 | 0x00 | 0x01) {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
            if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF)
                && i + 7 < bytes.len()
            {
                let h = u32::from(u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]));
                let w = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
                if w > 0 && h > 0 {
                    return Some(EmbeddedImage {
                        width: w,
                        height: h,
                        payload: ImagePayload::JpegRaw(bytes),
                    });
                }
            }
            if seg_len < 2 {
                break;
            }
            i += seg_len;
        }
    }
    if is_svg_bytes(&bytes)
        && let Ok(text) = std::str::from_utf8(&bytes)
        && let Ok(svg) = parse_svg(text)
    {
        let (w_pt, h_pt) = svg.intrinsic_size_pt();
        return Some(EmbeddedImage {
            width: (w_pt / 0.75).round().max(1.0) as u32,
            height: (h_pt / 0.75).round().max(1.0) as u32,
            payload: ImagePayload::Svg(svg),
        });
    }
    None
}

#[derive(Debug, Clone)]
pub enum DrawOp {
    FillRect {
        rect: Rect,
        radius: f32,
        color: Rgba,
    },
    StrokeRect {
        rect: Rect,
        radius: f32,
        width: f32,
        color: Rgba,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: Rgba,
    },
    Text {
        x: f32,
        baseline_y: f32,
        text: String,
        role: FontRole,
        size_pt: f32,
        color: Rgba,
    },
    Image {
        rect: Rect,
        image_idx: usize,
    },
    Path {
        cmds: Vec<PathCmd>,
        fill: Option<PathFill>,
        stroke: Option<PathStroke>,
    },
    PushClip {
        cmds: Vec<PathCmd>,
        rule: FillRule,
    },
    PopClip,
    VectorText {
        x: f32,
        baseline_y: f32,
        linear: [f32; 4],
        text: String,
        role: FontRole,
        size_pt: f32,
        color: Rgba,
        underline: bool,
        line_through: bool,
    },
}

#[derive(Debug, Clone)]
pub struct Page {
    pub width_pt: f32,
    pub height_pt: f32,
    pub ops: Vec<DrawOp>,
    pub links: Vec<LinkRect>,
}

#[derive(Debug, Clone)]
pub struct PageDocument {
    pub pages: Vec<Page>,
    pub outline: Vec<OutlineItem>,
    pub anchors: BTreeMap<String, (usize, f32)>,
    pub images: Vec<EmbeddedImage>,
    pub title: String,
    pub author: String,
    pub bg: Rgba,
}

#[derive(Clone)]
struct InlineRun {
    text: String,
    role: FontRole,
    size_pt: f32,
    color: Rgba,
    bg_pill: Option<Rgba>,
    underline: bool,
    strikethrough: bool,
    link: Option<LinkTarget>,
}

struct LayoutCtx<'a> {
    style: &'a DocumentStyle,
    fonts: &'a FontSet,
    images_provider: &'a dyn ImageProvider,
    vars: &'a TemplateVars,
    page_w: f32,
    page_h: f32,
    content_x: f32,
    content_w: f32,
    top_y: f32,
    bottom_y: f32,
    pages: Vec<Page>,
    cur_page_ops: Vec<DrawOp>,
    cur_page_links: Vec<LinkRect>,
    cursor_y: f32,
    outline: Vec<OutlineItem>,
    anchors: BTreeMap<String, (usize, f32)>,
    images: Vec<EmbeddedImage>,
    image_cache: BTreeMap<String, usize>,
    heading_numbers: Vec<String>,
    heading_cursor: usize,
}

pub fn layout_document(
    doc: &Document,
    style: &DocumentStyle,
    fonts: &FontSet,
    vars: &TemplateVars,
    images_provider: &dyn ImageProvider,
) -> PageDocument {
    let first = run_layout_pass(doc, style, fonts, vars, images_provider, None);
    let final_doc = if style.toc && !first.outline.is_empty() {
        run_layout_pass(doc, style, fonts, vars, images_provider, Some(&first.outline))
    } else {
        first
    };

    final_doc
}

fn run_layout_pass(
    doc: &Document,
    style: &DocumentStyle,
    fonts: &FontSet,
    vars: &TemplateVars,
    images_provider: &dyn ImageProvider,
    resolved_toc: Option<&[OutlineItem]>,
) -> PageDocument {
    let (page_w, page_h) = style.page_size.dimensions_pt(style.orientation);
    let content_x = style.margins.left;
    let content_w = (page_w - style.margins.left - style.margins.right).max(120.0);
    let top_y = style.margins.top;
    let bottom_y = (page_h - style.margins.bottom).max(top_y + 72.0);

    let mut ctx = LayoutCtx {
        style,
        fonts,
        images_provider,
        vars,
        page_w,
        page_h,
        content_x,
        content_w,
        top_y,
        bottom_y,
        pages: Vec::new(),
        cur_page_ops: Vec::new(),
        cur_page_links: Vec::new(),
        cursor_y: top_y,
        outline: Vec::new(),
        anchors: BTreeMap::new(),
        images: Vec::new(),
        image_cache: BTreeMap::new(),
        heading_numbers: compute_heading_numbers(&doc.headings),
        heading_cursor: 0,
    };

    ctx.start_page_bg();

    if style.cover_page
        && let Some(ref fm) = doc.front_matter
        && (fm.title.is_some() || fm.author.is_some() || fm.date.is_some())
    {
        ctx.layout_cover(fm.title.as_deref(), fm.author.as_deref(), fm.date.as_deref());
    }

    if style.toc && !doc.headings.is_empty() {
        let placeholder: Vec<OutlineItem> = doc
            .headings
            .iter()
            .map(|h| OutlineItem {
                level: h.level,
                title: h.text.clone(),
                slug: h.slug.clone(),
                page_idx: 0,
                y_pt: 0.0,
            })
            .collect();
        let toc_entries = resolved_toc.unwrap_or(&placeholder);
        ctx.layout_toc(toc_entries);
    }

    for block in &doc.blocks {
        ctx.layout_block(block, ctx.content_x, ctx.content_w);
    }

    if !doc.footnotes.is_empty() {
        ctx.layout_footnotes(&doc.footnotes);
    }

    ctx.finish_current_page();
    ctx.stamp_running_chrome_and_links();

    PageDocument {
        pages: ctx.pages,
        outline: ctx.outline,
        anchors: ctx.anchors,
        images: ctx.images,
        title: vars.title.clone(),
        author: vars.author.clone(),
        bg: style.bg,
    }
}

impl<'a> LayoutCtx<'a> {
    fn start_page_bg(&mut self) {
        self.cur_page_ops.push(DrawOp::FillRect {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: self.page_w,
                h: self.page_h,
            },
            radius: 0.0,
            color: self.style.bg,
        });
    }

    fn finish_current_page(&mut self) {
        let ops = std::mem::take(&mut self.cur_page_ops);
        let links = std::mem::take(&mut self.cur_page_links);
        self.pages.push(Page {
            width_pt: self.page_w,
            height_pt: self.page_h,
            ops,
            links,
        });
    }

    fn new_page(&mut self) {
        self.finish_current_page();
        self.start_page_bg();
        self.cursor_y = self.top_y;
    }

    fn ensure_space(&mut self, needed_pt: f32) {
        if self.cursor_y + needed_pt > self.bottom_y && self.cursor_y > self.top_y + 1.0 {
            self.new_page();
        }
    }

    fn current_page_idx(&self) -> usize {
        self.pages.len()
    }

    fn layout_cover(&mut self, title: Option<&str>, author: Option<&str>, date: Option<&str>) {
        if let Some(t) = title {
            let size = self.style.base_font_pt * 2.2;
            let runs = vec![InlineRun {
                text: t.to_string(),
                role: FontRole::Bold,
                size_pt: size,
                color: self.style.heading_color,
                bg_pill: None,
                underline: false,
                strikethrough: false,
                link: None,
            }];
            self.draw_runs(&runs, self.content_x, self.content_w, 1.25);
        }
        let meta = [author, date]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  •  ");
        if !meta.is_empty() {
            let runs = vec![InlineRun {
                text: meta,
                role: FontRole::Regular,
                size_pt: self.style.base_font_pt * 0.95,
                color: self.style.muted,
                bg_pill: None,
                underline: false,
                strikethrough: false,
                link: None,
            }];
            self.draw_runs(&runs, self.content_x, self.content_w, 1.3);
        }
        self.cursor_y += 6.0;
        self.cur_page_ops.push(DrawOp::Line {
            x1: self.content_x,
            y1: self.cursor_y,
            x2: self.content_x + self.content_w,
            y2: self.cursor_y,
            width: 1.5,
            color: self.style.accent,
        });
        self.cursor_y += 18.0;
    }

    fn layout_toc(&mut self, entries: &[OutlineItem]) {
        let title_size = self.style.base_font_pt * 1.15;
        self.ensure_space(title_size * 2.0);
        let title_face = self.fonts.face(FontRole::Bold);
        self.cur_page_ops.push(DrawOp::Text {
            x: self.content_x,
            baseline_y: self.cursor_y + title_size * title_face.ascender_ratio(),
            text: "Table of Contents".to_string(),
            role: FontRole::Bold,
            size_pt: title_size,
            color: self.style.heading_color,
        });
        self.cursor_y += title_size * 1.55;

        let item_size = self.style.base_font_pt * 0.95;
        let line_h = item_size * 1.5;
        for (idx, item) in entries.iter().enumerate() {
            self.ensure_space(line_h);
            let indent = (f32::from(item.level.saturating_sub(1))) * 14.0;
            let prefix = if self.style.number_headings && idx < self.heading_numbers.len() {
                format!("{} ", self.heading_numbers[idx])
            } else {
                String::new()
            };
            let label = format!("{prefix}{}", item.title);
            let page_str = format!("{}", item.page_idx + 1);

            let face = self.fonts.face(FontRole::Regular);
            let asc = item_size * face.ascender_ratio();
            let baseline = self.cursor_y + asc;
            let page_w = face.measure_text_pt(&page_str, item_size);
            let max_label_w = (self.content_w - indent - page_w - 16.0).max(40.0);
            let clipped = clip_to_width(&label, face, item_size, max_label_w);
            let label_w = face.measure_text_pt(&clipped, item_size);

            self.cur_page_ops.push(DrawOp::Text {
                x: self.content_x + indent,
                baseline_y: baseline,
                text: clipped,
                role: FontRole::Regular,
                size_pt: item_size,
                color: self.style.link,
            });

            // Dot leader
            let dots_start = self.content_x + indent + label_w + 6.0;
            let dots_end = self.content_x + self.content_w - page_w - 6.0;
            if dots_end > dots_start + 8.0 {
                let dot_w = face.measure_text_pt(". ", item_size).max(4.0);
                let count = ((dots_end - dots_start) / dot_w) as usize;
                let dots = ". ".repeat(count);
                self.cur_page_ops.push(DrawOp::Text {
                    x: dots_start,
                    baseline_y: baseline,
                    text: dots,
                    role: FontRole::Regular,
                    size_pt: item_size,
                    color: self.style.muted,
                });
            }

            self.cur_page_ops.push(DrawOp::Text {
                x: self.content_x + self.content_w - page_w,
                baseline_y: baseline,
                text: page_str,
                role: FontRole::Regular,
                size_pt: item_size,
                color: self.style.muted,
            });

            self.cur_page_links.push(LinkRect {
                rect: Rect {
                    x: self.content_x + indent,
                    y: self.cursor_y,
                    w: self.content_w - indent,
                    h: line_h,
                },
                target: LinkTarget::Anchor(item.slug.clone()),
            });

            self.cursor_y += line_h;
        }
        self.cursor_y += 14.0;
    }

    fn layout_block(&mut self, block: &Block, x: f32, max_w: f32) {
        match &block.kind {
            BlockKind::Heading {
                level,
                slug,
                inlines,
            } => {
                let idx = usize::from((*level).clamp(1, 6)) - 1;
                let scale = self.style.heading_scales[idx];
                let size_pt = self.style.base_font_pt * scale;
                // Keep-with-next: ensure room for heading plus ~2 lines of following text
                self.ensure_space(size_pt * 1.4 + self.style.base_font_pt * 2.8);
                if self.cursor_y > self.top_y + 1.0 {
                    self.cursor_y += size_pt * 0.45;
                }

                let page_idx = self.current_page_idx();
                let y_pt = self.cursor_y;
                self.anchors.insert(slug.clone(), (page_idx, y_pt));

                let prefix = if self.style.number_headings
                    && self.heading_cursor < self.heading_numbers.len()
                {
                    format!("{} ", self.heading_numbers[self.heading_cursor])
                } else {
                    String::new()
                };
                self.heading_cursor += 1;

                self.outline.push(OutlineItem {
                    level: *level,
                    title: plain_text(inlines),
                    slug: slug.clone(),
                    page_idx,
                    y_pt,
                });

                let mut runs = Vec::new();
                if !prefix.is_empty() {
                    runs.push(InlineRun {
                        text: prefix,
                        role: FontRole::Bold,
                        size_pt,
                        color: self.style.heading_color,
                        bg_pill: None,
                        underline: false,
                        strikethrough: false,
                        link: None,
                    });
                }
                self.collect_runs(inlines, FontRole::Bold, size_pt, self.style.heading_color, None, &mut runs);
                self.draw_runs(&runs, x, max_w, 1.25);

                if *level <= 2 {
                    self.cursor_y += 2.0;
                    self.cur_page_ops.push(DrawOp::Line {
                        x1: x,
                        y1: self.cursor_y,
                        x2: x + max_w,
                        y2: self.cursor_y,
                        width: 0.75,
                        color: self.style.border,
                    });
                    self.cursor_y += 6.0;
                } else {
                    self.cursor_y += 4.0;
                }
            }
            BlockKind::Paragraph(inlines) => {
                // Single standalone image paragraph renders full scaled image
                if inlines.len() == 1
                    && let Inline::Image { alt, src, .. } = &inlines[0]
                {
                    self.layout_image(src, alt, x, max_w);
                    return;
                }
                let mut runs = Vec::new();
                self.collect_runs(
                    inlines,
                    FontRole::Regular,
                    self.style.base_font_pt,
                    self.style.fg,
                    None,
                    &mut runs,
                );
                self.draw_runs(&runs, x, max_w, self.style.line_height);
                self.cursor_y += self.style.paragraph_spacing_pt;
            }
            BlockKind::CodeBlock { info, code, .. } => {
                if is_diagram_fence(info.as_deref()) {
                    self.layout_mermaid_diagram(code, x, max_w);
                } else {
                    self.layout_code_block(code, info.as_deref(), x, max_w);
                }
            }
            BlockKind::MathBlock(tex) => {
                let mut runs = vec![InlineRun {
                    text: prettify_math_text(tex.trim()),
                    role: FontRole::Italic,
                    size_pt: self.style.base_font_pt * 1.08,
                    color: self.style.fg,
                    bg_pill: None,
                    underline: false,
                    strikethrough: false,
                    link: None,
                }];
                let pad_y = 8.0;
                let line_h = self.style.base_font_pt * 1.6;
                self.ensure_space(line_h + pad_y * 2.0);
                self.cursor_y += pad_y;
                // Center single line when possible
                let w = self.fonts.face(FontRole::Italic).measure_text_pt(&runs[0].text, runs[0].size_pt);
                let cx = if w < max_w {
                    x + (max_w - w) * 0.5
                } else {
                    x
                };
                self.draw_runs(&std::mem::take(&mut runs), cx, max_w, 1.4);
                self.cursor_y += pad_y + self.style.paragraph_spacing_pt * 0.5;
            }
            BlockKind::BlockQuote(children) => {
                self.layout_quoted_box(children, x, max_w, self.style.quote_bg, self.style.quote_border, None);
            }
            BlockKind::Callout {
                kind,
                title,
                blocks,
            } => {
                let (accent, default_title) = match kind {
                    CalloutKind::Note => (Rgba::rgb(9, 105, 218), "Note"),
                    CalloutKind::Tip => (Rgba::rgb(26, 127, 55), "Tip"),
                    CalloutKind::Important => (Rgba::rgb(130, 80, 223), "Important"),
                    CalloutKind::Warning => (Rgba::rgb(154, 103, 0), "Warning"),
                    CalloutKind::Caution => (Rgba::rgb(207, 34, 46), "Caution"),
                };
                let label = title.as_deref().unwrap_or(default_title);
                self.layout_quoted_box(blocks, x, max_w, self.style.quote_bg, accent, Some((label, accent)));
            }
            BlockKind::List {
                ordered,
                start,
                tight,
                items,
            } => {
                let indent = 18.0;
                for (idx, item) in items.iter().enumerate() {
                    self.ensure_space(self.style.base_font_pt * self.style.line_height);
                    let marker = if let Some(checked) = item.checked {
                        let box_y = self.cursor_y + 2.0;
                        let box_sz = (self.style.base_font_pt * 0.8).clamp(7.5, 11.0);
                        self.cur_page_ops.push(DrawOp::StrokeRect {
                            rect: Rect {
                                x: x + 2.0,
                                y: box_y,
                                w: box_sz,
                                h: box_sz,
                            },
                            radius: 1.5,
                            width: 0.9,
                            color: if checked { self.style.accent } else { self.style.muted },
                        });
                        if checked {
                            self.cur_page_ops.push(DrawOp::FillRect {
                                rect: Rect {
                                    x: x + 4.0,
                                    y: box_y + 2.0,
                                    w: box_sz - 4.0,
                                    h: box_sz - 4.0,
                                },
                                radius: 0.5,
                                color: self.style.accent,
                            });
                        }
                        String::new()
                    } else if *ordered {
                        format!("{}.", start + idx as u32)
                    } else {
                        "•".to_string()
                    };

                    if !marker.is_empty() {
                        let face = self.fonts.face(FontRole::Regular);
                        let baseline =
                            self.cursor_y + self.style.base_font_pt * face.ascender_ratio();
                        self.cur_page_ops.push(DrawOp::Text {
                            x: x + 2.0,
                            baseline_y: baseline,
                            text: marker,
                            role: FontRole::Regular,
                            size_pt: self.style.base_font_pt,
                            color: self.style.fg,
                        });
                    }

                    for b in &item.blocks {
                        let saved_spacing = if *tight {
                            0.0
                        } else {
                            self.style.paragraph_spacing_pt
                        };
                        let before_y = self.cursor_y;
                        self.layout_block(b, x + indent, (max_w - indent).max(60.0));
                        if *tight && self.cursor_y > before_y {
                            self.cursor_y -= self.style.paragraph_spacing_pt * 0.55;
                            let _ = saved_spacing;
                        }
                    }
                }
                self.cursor_y += self.style.paragraph_spacing_pt * 0.6;
            }
            BlockKind::Table {
                alignments,
                header,
                rows,
            } => {
                self.layout_table(alignments, header, rows, x, max_w);
            }
            BlockKind::ThematicBreak => {
                self.ensure_space(16.0);
                self.cursor_y += 7.0;
                self.cur_page_ops.push(DrawOp::Line {
                    x1: x,
                    y1: self.cursor_y,
                    x2: x + max_w,
                    y2: self.cursor_y,
                    width: 1.0,
                    color: self.style.border,
                });
                self.cursor_y += 11.0;
            }
            BlockKind::PageBreak => {
                self.new_page();
            }
            BlockKind::HtmlBlock(raw) => {
                if is_svg_bytes(raw.as_bytes())
                    && let Ok(svg) = parse_svg(raw)
                {
                    self.layout_svg_doc(&svg, x, max_w);
                }
            }
        }
    }

    fn layout_quoted_box(
        &mut self,
        children: &[Block],
        x: f32,
        max_w: f32,
        bg: Rgba,
        bar_color: Rgba,
        title: Option<(&str, Rgba)>,
    ) {
        self.ensure_space(self.style.base_font_pt * 2.5);
        let pad_x = 12.0;
        let pad_y = 6.0;
        let mut seg_page = self.current_page_idx();
        let mut seg_top = self.cursor_y;
        self.cursor_y += pad_y;

        if let Some((t, col)) = title {
            let runs = vec![InlineRun {
                text: t.to_string(),
                role: FontRole::Bold,
                size_pt: self.style.base_font_pt,
                color: col,
                bg_pill: None,
                underline: false,
                strikethrough: false,
                link: None,
            }];
            self.draw_runs(&runs, x + pad_x, (max_w - pad_x - 6.0).max(60.0), 1.35);
            self.cursor_y += 3.0;
        }

        for child in children {
            if self.current_page_idx() != seg_page {
                // Close previous page's quote bar cleanly
                self.draw_quote_chrome_on_page(seg_page, x, max_w, seg_top, self.bottom_y, bg, bar_color);
                seg_page = self.current_page_idx();
                seg_top = self.top_y;
            }
            self.layout_block(child, x + pad_x, (max_w - pad_x - 6.0).max(60.0));
        }

        let end_page = self.current_page_idx();
        let end_y = self.cursor_y + 2.0;
        if end_page == seg_page {
            self.draw_quote_chrome_current(x, max_w, seg_top, end_y, bg, bar_color);
        } else {
            self.draw_quote_chrome_on_page(seg_page, x, max_w, seg_top, self.bottom_y, bg, bar_color);
            self.draw_quote_chrome_current(x, max_w, self.top_y, end_y, bg, bar_color);
        }
        self.cursor_y = end_y + self.style.paragraph_spacing_pt;
    }

    fn draw_quote_chrome_current(
        &mut self,
        x: f32,
        w: f32,
        top: f32,
        bottom: f32,
        _bg: Rgba,
        bar: Rgba,
    ) {
        if bottom > top {
            self.cur_page_ops.push(DrawOp::FillRect {
                rect: Rect {
                    x,
                    y: top,
                    w: 3.0,
                    h: bottom - top,
                },
                radius: 1.0,
                color: bar,
            });
            let _ = w;
        }
    }

    fn draw_quote_chrome_on_page(
        &mut self,
        page_idx: usize,
        x: f32,
        _w: f32,
        top: f32,
        bottom: f32,
        _bg: Rgba,
        bar: Rgba,
    ) {
        if bottom > top
            && let Some(page) = self.pages.get_mut(page_idx)
        {
            page.ops.push(DrawOp::FillRect {
                rect: Rect {
                    x,
                    y: top,
                    w: 3.0,
                    h: bottom - top,
                },
                radius: 1.0,
                color: bar,
            });
        }
    }

    fn layout_code_block(&mut self, code: &str, info: Option<&str>, x: f32, max_w: f32) {
        let code_size = self.style.base_font_pt * 0.86;
        let line_h = code_size * 1.45;
        let pad_x = 10.0;
        let pad_y = 8.0;
        let tokens = tokenize(code, info);

        // Split tokens into per-line runs with syntax colors
        let mut lines_runs: Vec<Vec<(String, Rgba)>> = vec![Vec::new()];
        for tok in tokens {
            let color = token_color(tok.kind, self.style);
            for (i, seg) in tok.text.split('\n').enumerate() {
                if i > 0 {
                    lines_runs.push(Vec::new());
                }
                if !seg.is_empty() {
                    lines_runs.last_mut().unwrap().push((seg.to_string(), color));
                }
            }
        }
        if lines_runs.last().is_some_and(Vec::is_empty) && lines_runs.len() > 1 {
            lines_runs.pop();
        }

        let mono_face = self.fonts.face(FontRole::Mono);
        let gutter_w = if self.style.code_line_numbers {
            mono_face.measure_text_pt("999 ", code_size)
        } else {
            0.0
        };
        let inner_w = (max_w - pad_x * 2.0 - gutter_w).max(40.0);

        // Wrap long code lines cleanly
        let mut visual_lines: Vec<(Option<usize>, Vec<(String, Rgba)>)> = Vec::new();
        for (line_idx, segs) in lines_runs.into_iter().enumerate() {
            let wrapped = wrap_colored_segments(segs, mono_face, code_size, inner_w);
            for (wrap_idx, wline) in wrapped.into_iter().enumerate() {
                visual_lines.push((if wrap_idx == 0 { Some(line_idx + 1) } else { None }, wline));
            }
        }

        let total_h = visual_lines.len() as f32 * line_h + pad_y * 2.0;
        if total_h <= (self.bottom_y - self.top_y) {
            self.ensure_space(total_h);
        } else {
            self.ensure_space(line_h * 2.0 + pad_y * 2.0);
        }

        // Render slice by slice per page
        let mut idx = 0usize;
        while idx < visual_lines.len() {
            let avail = (self.bottom_y - self.cursor_y - pad_y * 2.0).max(line_h);
            let fit = ((avail / line_h).floor() as usize).max(1);
            let end = (idx + fit).min(visual_lines.len());
            let box_h = (end - idx) as f32 * line_h + pad_y * 2.0;

            let rect = Rect {
                x,
                y: self.cursor_y,
                w: max_w,
                h: box_h,
            };
            self.cur_page_ops.push(DrawOp::FillRect {
                rect,
                radius: 4.0,
                color: self.style.code_bg,
            });
            self.cur_page_ops.push(DrawOp::StrokeRect {
                rect,
                radius: 4.0,
                width: 0.6,
                color: self.style.border,
            });

            let asc = code_size * mono_face.ascender_ratio();
            let mut cy = self.cursor_y + pad_y;
            for (ln_opt, segs) in &visual_lines[idx..end] {
                if self.style.code_line_numbers
                    && let Some(ln) = ln_opt
                {
                    self.cur_page_ops.push(DrawOp::Text {
                        x: x + pad_x,
                        baseline_y: cy + asc,
                        text: format!("{ln:>3}"),
                        role: FontRole::Mono,
                        size_pt: code_size,
                        color: self.style.muted,
                    });
                }
                let mut cx = x + pad_x + gutter_w;
                for (text, color) in segs {
                    let w = mono_face.measure_text_pt(text, code_size);
                    self.cur_page_ops.push(DrawOp::Text {
                        x: cx,
                        baseline_y: cy + asc,
                        text: text.clone(),
                        role: FontRole::Mono,
                        size_pt: code_size,
                        color: *color,
                    });
                    cx += w;
                }
                cy += line_h;
            }
            self.cursor_y += box_h;
            idx = end;
            if idx < visual_lines.len() {
                self.new_page();
            }
        }
        self.cursor_y += self.style.paragraph_spacing_pt;
    }

    fn layout_table(
        &mut self,
        alignments: &[Alignment],
        header: &[Vec<Inline>],
        rows: &[Vec<Vec<Inline>>],
        x: f32,
        max_w: f32,
    ) {
        let ncols = header.len().max(1);
        let cell_pad_x = 6.0;
        let cell_pad_y = 5.0;
        let font_sz = self.style.base_font_pt * 0.92;
        let line_h = font_sz * 1.38;

        // Solve proportional column widths from widest cell content
        let mut desired = vec![40.0f32; ncols];
        let face_bold = self.fonts.face(FontRole::Bold);
        let face_reg = self.fonts.face(FontRole::Regular);
        for (c, cell) in header.iter().enumerate() {
            let w = face_bold.measure_text_pt(&plain_text(cell), font_sz) + cell_pad_x * 2.0 + 4.0;
            desired[c] = desired[c].max(w);
        }
        for row in rows {
            for (c, cell) in row.iter().enumerate() {
                if c < ncols {
                    let w = face_reg.measure_text_pt(&plain_text(cell), font_sz) + cell_pad_x * 2.0 + 4.0;
                    desired[c] = desired[c].max(w);
                }
            }
        }
        let sum: f32 = desired.iter().sum();
        let col_widths: Vec<f32> = if sum > max_w || sum <= 0.0 {
            desired.iter().map(|d| (d / sum.max(1.0)) * max_w).collect()
        } else {
            let extra = (max_w - sum) / ncols as f32;
            desired.iter().map(|d| d + extra).collect()
        };

        let header_prepared = self.prepare_table_row(header, &col_widths, FontRole::Bold, font_sz, cell_pad_x, cell_pad_y, line_h);
        let rows_prepared: Vec<_> = rows
            .iter()
            .map(|r| self.prepare_table_row(r, &col_widths, FontRole::Regular, font_sz, cell_pad_x, cell_pad_y, line_h))
            .collect();

        // Ensure header + first row fit before starting table
        let min_start_h = header_prepared.height + rows_prepared.first().map_or(0.0, |r| r.height);
        self.ensure_space(min_start_h.min(self.bottom_y - self.top_y));

        self.draw_table_row(
            &header_prepared,
            alignments,
            &col_widths,
            x,
            self.style.table_header_bg,
            cell_pad_x,
            cell_pad_y,
            line_h,
        );

        for (r_idx, row_prep) in rows_prepared.iter().enumerate() {
            if self.cursor_y + row_prep.height > self.bottom_y && self.cursor_y > self.top_y + 1.0 {
                self.new_page();
                // Repeat table header after page split
                self.draw_table_row(
                    &header_prepared,
                    alignments,
                    &col_widths,
                    x,
                    self.style.table_header_bg,
                    cell_pad_x,
                    cell_pad_y,
                    line_h,
                );
            }
            let bg = if r_idx % 2 == 1 {
                self.style.table_stripe_bg
            } else {
                self.style.bg
            };
            self.draw_table_row(
                row_prep,
                alignments,
                &col_widths,
                x,
                bg,
                cell_pad_x,
                cell_pad_y,
                line_h,
            );
        }
        self.cursor_y += self.style.paragraph_spacing_pt;
    }

    fn prepare_table_row(
        &mut self,
        cells: &[Vec<Inline>],
        col_widths: &[f32],
        base_role: FontRole,
        size_pt: f32,
        pad_x: f32,
        pad_y: f32,
        line_h: f32,
    ) -> PreparedRow {
        let mut cell_lines = Vec::with_capacity(col_widths.len());
        let mut max_lines = 1usize;
        for (c, &col_w) in col_widths.iter().enumerate() {
            let mut runs = Vec::new();
            if let Some(inlines) = cells.get(c) {
                self.collect_runs(inlines, base_role, size_pt, self.style.fg, None, &mut runs);
            }
            let lines = wrap_inline_runs(&runs, self.fonts, (col_w - pad_x * 2.0).max(16.0));
            max_lines = max_lines.max(lines.len());
            cell_lines.push(lines);
        }
        PreparedRow {
            height: max_lines as f32 * line_h + pad_y * 2.0,
            cell_lines,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_table_row(
        &mut self,
        row: &PreparedRow,
        alignments: &[Alignment],
        col_widths: &[f32],
        x: f32,
        bg: Rgba,
        pad_x: f32,
        pad_y: f32,
        line_h: f32,
    ) {
        let row_y = self.cursor_y;
        let mut cx = x;
        for (c, &col_w) in col_widths.iter().enumerate() {
            let rect = Rect {
                x: cx,
                y: row_y,
                w: col_w,
                h: row.height,
            };
            self.cur_page_ops.push(DrawOp::FillRect {
                rect,
                radius: 0.0,
                color: bg,
            });
            self.cur_page_ops.push(DrawOp::StrokeRect {
                rect,
                radius: 0.0,
                width: 0.5,
                color: self.style.border,
            });
            let align = alignments.get(c).copied().unwrap_or(Alignment::None);
            let mut ly = row_y + pad_y;
            if let Some(lines) = row.cell_lines.get(c) {
                for line in lines {
                    let line_w: f32 = line.iter().map(|s| s.width_pt).sum();
                    let inner_w = (col_w - pad_x * 2.0).max(1.0);
                    let lx = match align {
                        Alignment::Center => cx + pad_x + (inner_w - line_w).max(0.0) * 0.5,
                        Alignment::Right => cx + pad_x + (inner_w - line_w).max(0.0),
                        _ => cx + pad_x,
                    };
                    self.emit_wrapped_line(line, lx, ly, line_h);
                    ly += line_h;
                }
            }
            cx += col_w;
        }
        self.cursor_y += row.height;
    }

    fn layout_image(&mut self, src: &str, alt: &str, x: f32, max_w: f32) {
        let img_idx = if let Some(&cached) = self.image_cache.get(src) {
            Some(cached)
        } else if let Some(loaded) = self.images_provider.load_image(src) {
            let idx = self.images.len();
            self.images.push(loaded);
            self.image_cache.insert(src.to_string(), idx);
            Some(idx)
        } else {
            None
        };

        let Some(image_idx) = img_idx else {
            if !alt.is_empty() {
                let runs = vec![InlineRun {
                    text: format!("[Image: {alt}]"),
                    role: FontRole::Italic,
                    size_pt: self.style.base_font_pt,
                    color: self.style.muted,
                    bg_pill: None,
                    underline: false,
                    strikethrough: false,
                    link: None,
                }];
                self.draw_runs(&runs, x, max_w, self.style.line_height);
                self.cursor_y += self.style.paragraph_spacing_pt;
            }
            return;
        };

        if let ImagePayload::Svg(svg) = self.images[image_idx].payload.clone() {
            self.layout_svg_doc(&svg, x, max_w);
            return;
        }

        let img = &self.images[image_idx];
        let nat_w = (img.width as f32) * 0.75;
        let nat_h = (img.height as f32) * 0.75;
        let max_h = (self.bottom_y - self.top_y - 12.0).max(60.0);
        let scale = (max_w / nat_w).min(max_h / nat_h).min(1.0);
        let draw_w = nat_w * scale;
        let draw_h = nat_h * scale;

        self.ensure_space(draw_h);
        self.cur_page_ops.push(DrawOp::Image {
            rect: Rect {
                x,
                y: self.cursor_y,
                w: draw_w,
                h: draw_h,
            },
            image_idx,
        });
        self.cursor_y += draw_h + self.style.paragraph_spacing_pt;
    }

    fn layout_mermaid_diagram(&mut self, code: &str, x: f32, max_w: f32) {
        let (nat_w, nat_h, scene) = render_mermaid_vector(code, self.style, self.fonts);
        let nat_w = nat_w.max(1.0);
        let nat_h = nat_h.max(1.0);
        let pct = f32::from(self.style.diagram.max_width_pct.clamp(25, 100)) / 100.0;
        let eff_max_w = (max_w * pct).max(60.0);
        let max_h = (self.bottom_y - self.top_y - 12.0).max(60.0);
        let scale = (eff_max_w / nat_w).min(max_h / nat_h).min(1.0);
        let draw_w = nat_w * scale;
        let draw_h = nat_h * scale;
        let draw_x = x + (max_w - draw_w) * 0.5;

        self.ensure_space(draw_h);
        let vec_scene = scene_to_vector(&scene, draw_x, self.cursor_y, draw_w, draw_h, self.fonts);
        self.emit_vector_scene(&vec_scene);
        self.cursor_y += draw_h + self.style.paragraph_spacing_pt;
    }

    fn layout_svg_doc(&mut self, svg: &SvgDocument, x: f32, max_w: f32) {
        let (nat_w, nat_h) = svg.intrinsic_size_pt();
        let nat_w = nat_w.max(1.0);
        let nat_h = nat_h.max(1.0);
        let max_h = (self.bottom_y - self.top_y - 12.0).max(60.0);
        let scale = (max_w / nat_w).min(max_h / nat_h).min(1.0);
        let draw_w = nat_w * scale;
        let draw_h = nat_h * scale;

        self.ensure_space(draw_h);
        let scene = svg.compile_into_rect(
            x,
            self.cursor_y,
            draw_w,
            draw_h,
            self.style.fg,
            self.fonts,
        );
        self.emit_vector_scene(&scene);
        self.cursor_y += draw_h + self.style.paragraph_spacing_pt;
    }

    fn emit_vector_scene(&mut self, scene: &VectorScene) {
        for op in &scene.ops {
            match op {
                VectorOp::Path { cmds, fill, stroke } => {
                    self.cur_page_ops.push(DrawOp::Path {
                        cmds: cmds.clone(),
                        fill: fill.clone(),
                        stroke: stroke.clone(),
                    });
                }
                VectorOp::Text {
                    x,
                    baseline_y,
                    linear,
                    text,
                    role,
                    size,
                    color,
                    underline,
                    line_through,
                } => {
                    self.cur_page_ops.push(DrawOp::VectorText {
                        x: *x,
                        baseline_y: *baseline_y,
                        linear: *linear,
                        text: text.clone(),
                        role: *role,
                        size_pt: *size,
                        color: *color,
                        underline: *underline,
                        line_through: *line_through,
                    });
                }
                VectorOp::PushClip { cmds, rule } => {
                    self.cur_page_ops.push(DrawOp::PushClip {
                        cmds: cmds.clone(),
                        rule: *rule,
                    });
                }
                VectorOp::PopClip => {
                    self.cur_page_ops.push(DrawOp::PopClip);
                }
                VectorOp::RasterImage { x, y, w, h, bytes } => {
                    if let Some(embedded) = sniff_embedded_image(bytes.clone()) {
                        let image_idx = self.images.len();
                        self.images.push(embedded);
                        self.cur_page_ops.push(DrawOp::Image {
                            rect: Rect {
                                x: *x,
                                y: *y,
                                w: *w,
                                h: *h,
                            },
                            image_idx,
                        });
                    }
                }
            }
        }
    }

    fn layout_footnotes(&mut self, footnotes: &[markdawn_ast::FootnoteDef]) {
        self.ensure_space(36.0);
        self.cursor_y += 10.0;
        self.cur_page_ops.push(DrawOp::Line {
            x1: self.content_x,
            y1: self.cursor_y,
            x2: self.content_x + self.content_w * 0.35,
            y2: self.cursor_y,
            width: 0.75,
            color: self.style.border,
        });
        self.cursor_y += 10.0;

        let sz = self.style.base_font_pt * 0.88;
        for fn_def in footnotes {
            self.anchors
                .insert(format!("fn-{}", fn_def.id), (self.current_page_idx(), self.cursor_y));
            let mut runs = vec![InlineRun {
                text: format!("[{}] ", fn_def.id),
                role: FontRole::Bold,
                size_pt: sz,
                color: self.style.accent,
                bg_pill: None,
                underline: false,
                strikethrough: false,
                link: None,
            }];
            for b in &fn_def.blocks {
                if let BlockKind::Paragraph(inlines) = &b.kind {
                    self.collect_runs(inlines, FontRole::Regular, sz, self.style.muted, None, &mut runs);
                    runs.push(InlineRun {
                        text: " ".to_string(),
                        role: FontRole::Regular,
                        size_pt: sz,
                        color: self.style.muted,
                        bg_pill: None,
                        underline: false,
                        strikethrough: false,
                        link: None,
                    });
                }
            }
            self.draw_runs(&runs, self.content_x, self.content_w, 1.4);
            self.cursor_y += 4.0;
        }
    }

    fn stamp_running_chrome_and_links(&mut self) {
        let total = self.pages.len();
        let chrome_size = 8.5f32;
        let face = self.fonts.face(FontRole::Regular);
        let asc = chrome_size * face.ascender_ratio();

        for idx in 0..total {
            let mut vars = self.vars.clone();
            vars.page = idx + 1;
            vars.pages = total;

            let suppress = idx == 0 && self.style.suppress_header_first_page;
            if !suppress {
                let hl = expand_template(&self.style.header.left, &vars);
                let hc = expand_template(&self.style.header.center, &vars);
                let hr = expand_template(&self.style.header.right, &vars);
                let hy = (self.top_y - 22.0).max(12.0) + asc;
                self.stamp_slots(idx, hy, &hl, &hc, &hr, chrome_size);
            }

            let fl = expand_template(&self.style.footer.left, &vars);
            let fc = expand_template(&self.style.footer.center, &vars);
            let fr = expand_template(&self.style.footer.right, &vars);
            let fy = (self.bottom_y + 14.0).min(self.page_h - 10.0);
            self.stamp_slots(idx, fy, &fl, &fc, &fr, chrome_size);

            if let Some(ref wm) = self.style.watermark {
                let w_sz = 44.0f32;
                let ww = face.measure_text_pt(wm, w_sz);
                self.pages[idx].ops.push(DrawOp::Text {
                    x: (self.page_w - ww) * 0.5,
                    baseline_y: self.page_h * 0.5,
                    text: wm.clone(),
                    role: FontRole::Bold,
                    size_pt: w_sz,
                    color: Rgba::rgba(self.style.muted.r, self.style.muted.g, self.style.muted.b, 32),
                });
            }

            // Resolve internal `#slug` targets to concrete page & y coordinates
            for link in &mut self.pages[idx].links {
                if let LinkTarget::Anchor(slug) = &link.target
                    && let Some(&(target_page, target_y)) = self.anchors.get(slug)
                {
                    link.target = LinkTarget::Page {
                        page_idx: target_page,
                        y_pt: target_y,
                    };
                }
            }
        }
    }

    fn stamp_slots(
        &mut self,
        page_idx: usize,
        baseline_y: f32,
        left: &str,
        center: &str,
        right: &str,
        size: f32,
    ) {
        let face = self.fonts.face(FontRole::Regular);
        if !left.is_empty() {
            self.pages[page_idx].ops.push(DrawOp::Text {
                x: self.content_x,
                baseline_y,
                text: left.to_string(),
                role: FontRole::Regular,
                size_pt: size,
                color: self.style.muted,
            });
        }
        if !center.is_empty() {
            let w = face.measure_text_pt(center, size);
            self.pages[page_idx].ops.push(DrawOp::Text {
                x: self.content_x + (self.content_w - w) * 0.5,
                baseline_y,
                text: center.to_string(),
                role: FontRole::Regular,
                size_pt: size,
                color: self.style.muted,
            });
        }
        if !right.is_empty() {
            let w = face.measure_text_pt(right, size);
            self.pages[page_idx].ops.push(DrawOp::Text {
                x: self.content_x + self.content_w - w,
                baseline_y,
                text: right.to_string(),
                role: FontRole::Regular,
                size_pt: size,
                color: self.style.muted,
            });
        }
    }

    fn collect_runs(
        &self,
        inlines: &[Inline],
        role: FontRole,
        size_pt: f32,
        color: Rgba,
        link: Option<LinkTarget>,
        out: &mut Vec<InlineRun>,
    ) {
        for node in inlines {
            match node {
                Inline::Text(t) => out.push(InlineRun {
                    text: t.clone(),
                    role,
                    size_pt,
                    color,
                    bg_pill: None,
                    underline: link.is_some(),
                    strikethrough: false,
                    link: link.clone(),
                }),
                Inline::SoftBreak => out.push(InlineRun {
                    text: " ".to_string(),
                    role,
                    size_pt,
                    color,
                    bg_pill: None,
                    underline: link.is_some(),
                    strikethrough: false,
                    link: link.clone(),
                }),
                Inline::HardBreak => out.push(InlineRun {
                    text: "\n".to_string(),
                    role,
                    size_pt,
                    color,
                    bg_pill: None,
                    underline: false,
                    strikethrough: false,
                    link: None,
                }),
                Inline::Code(c) => out.push(InlineRun {
                    text: c.clone(),
                    role: FontRole::Mono,
                    size_pt: size_pt * 0.9,
                    color: self.style.code_fg,
                    bg_pill: Some(self.style.code_bg),
                    underline: false,
                    strikethrough: false,
                    link: link.clone(),
                }),
                Inline::Math(m) => out.push(InlineRun {
                    text: prettify_math_text(m),
                    role: FontRole::Italic,
                    size_pt,
                    color,
                    bg_pill: None,
                    underline: false,
                    strikethrough: false,
                    link: link.clone(),
                }),
                Inline::Emphasis(children) => {
                    let next_role = match role {
                        FontRole::Bold | FontRole::BoldItalic => FontRole::BoldItalic,
                        _ => FontRole::Italic,
                    };
                    self.collect_runs(children, next_role, size_pt, color, link.clone(), out);
                }
                Inline::Strong(children) => {
                    let next_role = match role {
                        FontRole::Italic | FontRole::BoldItalic => FontRole::BoldItalic,
                        FontRole::Mono | FontRole::MonoBold => FontRole::MonoBold,
                        _ => FontRole::Bold,
                    };
                    self.collect_runs(children, next_role, size_pt, color, link.clone(), out);
                }
                Inline::Strikethrough(children) => {
                    let before = out.len();
                    self.collect_runs(children, role, size_pt, color, link.clone(), out);
                    for r in &mut out[before..] {
                        r.strikethrough = true;
                    }
                }
                Inline::Link { text, url, .. } => {
                    let target = if let Some(slug) = url.strip_prefix('#') {
                        LinkTarget::Anchor(slug.to_string())
                    } else {
                        LinkTarget::Url(url.clone())
                    };
                    self.collect_runs(text, role, size_pt, self.style.link, Some(target), out);
                }
                Inline::Image { alt, .. } => {
                    if !alt.is_empty() {
                        out.push(InlineRun {
                            text: format!("[{alt}]"),
                            role: FontRole::Italic,
                            size_pt,
                            color: self.style.muted,
                            bg_pill: None,
                            underline: false,
                            strikethrough: false,
                            link: link.clone(),
                        });
                    }
                }
                Inline::FootnoteRef(id) => out.push(InlineRun {
                    text: format!("[{id}]"),
                    role: FontRole::Bold,
                    size_pt: size_pt * 0.78,
                    color: self.style.accent,
                    bg_pill: None,
                    underline: false,
                    strikethrough: false,
                    link: Some(LinkTarget::Anchor(format!("fn-{id}"))),
                }),
            }
        }
    }

    fn draw_runs(&mut self, runs: &[InlineRun], x: f32, max_w: f32, line_height: f32) {
        let lines = wrap_inline_runs(runs, self.fonts, max_w);
        for line in lines {
            let max_sz = line
                .iter()
                .map(|s| s.size_pt)
                .fold(self.style.base_font_pt, f32::max);
            let lh = max_sz * line_height;
            self.ensure_space(lh);
            self.emit_wrapped_line(&line, x, self.cursor_y, lh);
            self.cursor_y += lh;
        }
    }

    fn emit_wrapped_line(&mut self, line: &[WrappedSpan], x: f32, top_y: f32, _lh: f32) {
        let mut cx = x;
        for seg in line {
            let face = self.fonts.face(seg.role);
            let asc = seg.size_pt * face.ascender_ratio();
            let baseline = top_y + asc;

            if let Some(bg) = seg.bg_pill {
                self.cur_page_ops.push(DrawOp::FillRect {
                    rect: Rect {
                        x: cx - 1.5,
                        y: top_y + 1.0,
                        w: seg.width_pt + 3.0,
                        h: seg.size_pt * 1.25,
                    },
                    radius: 2.5,
                    color: bg,
                });
            }

            if !seg.text.trim_matches('\0').is_empty() {
                self.cur_page_ops.push(DrawOp::Text {
                    x: cx,
                    baseline_y: baseline,
                    text: seg.text.clone(),
                    role: seg.role,
                    size_pt: seg.size_pt,
                    color: seg.color,
                });
            }

            if seg.underline {
                self.cur_page_ops.push(DrawOp::Line {
                    x1: cx,
                    y1: baseline + 1.8,
                    x2: cx + seg.width_pt,
                    y2: baseline + 1.8,
                    width: 0.6,
                    color: seg.color,
                });
            }
            if seg.strikethrough {
                let mid = baseline - seg.size_pt * 0.3;
                self.cur_page_ops.push(DrawOp::Line {
                    x1: cx,
                    y1: mid,
                    x2: cx + seg.width_pt,
                    y2: mid,
                    width: 0.7,
                    color: seg.color,
                });
            }
            if let Some(ref target) = seg.link {
                self.cur_page_links.push(LinkRect {
                    rect: Rect {
                        x: cx,
                        y: top_y,
                        w: seg.width_pt,
                        h: seg.size_pt * 1.35,
                    },
                    target: target.clone(),
                });
            }
            cx += seg.width_pt;
        }
    }
}

struct PreparedRow {
    height: f32,
    cell_lines: Vec<Vec<Vec<WrappedSpan>>>,
}

#[derive(Clone)]
struct WrappedSpan {
    text: String,
    role: FontRole,
    size_pt: f32,
    color: Rgba,
    bg_pill: Option<Rgba>,
    underline: bool,
    strikethrough: bool,
    link: Option<LinkTarget>,
    width_pt: f32,
}

fn wrap_inline_runs(runs: &[InlineRun], fonts: &FontSet, max_w: f32) -> Vec<Vec<WrappedSpan>> {
    let mut lines: Vec<Vec<WrappedSpan>> = vec![Vec::new()];
    let mut line_w = 0.0f32;

    for run in runs {
        if run.text == "\n" {
            lines.push(Vec::new());
            line_w = 0.0;
            continue;
        }
        let face = fonts.face(run.role);
        for token in split_wrap_tokens(&run.text) {
            let is_ws = token.chars().all(char::is_whitespace);
            if lines.last().unwrap().is_empty() && is_ws {
                continue;
            }
            let tw = face.measure_text_pt(&token, run.size_pt);
            if line_w + tw <= max_w {
                append_span(lines.last_mut().unwrap(), run, token, tw);
                line_w += tw;
            } else if tw <= max_w {
                lines.push(Vec::new());
                line_w = 0.0;
                if !is_ws {
                    append_span(lines.last_mut().unwrap(), run, token, tw);
                    line_w += tw;
                }
            } else {
                // Break long unspaced words / URLs across lines
                for piece in split_chars_to_fit(&token, face, run.size_pt, max_w, max_w - line_w) {
                    let pw = face.measure_text_pt(&piece, run.size_pt);
                    if line_w + pw > max_w && !lines.last().unwrap().is_empty() {
                        lines.push(Vec::new());
                        line_w = 0.0;
                    }
                    append_span(lines.last_mut().unwrap(), run, piece, pw);
                    line_w += pw;
                }
            }
        }
    }

    lines
}

fn append_span(line: &mut Vec<WrappedSpan>, run: &InlineRun, text: String, width_pt: f32) {
    if let Some(prev) = line.last_mut()
        && prev.role == run.role
        && (prev.size_pt - run.size_pt).abs() < 0.01
        && prev.color == run.color
        && prev.bg_pill == run.bg_pill
        && prev.underline == run.underline
        && prev.strikethrough == run.strikethrough
        && prev.link == run.link
    {
        prev.text.push_str(&text);
        prev.width_pt += width_pt;
        return;
    }
    line.push(WrappedSpan {
        text,
        role: run.role,
        size_pt: run.size_pt,
        color: run.color,
        bg_pill: run.bg_pill,
        underline: run.underline,
        strikethrough: run.strikethrough,
        link: run.link.clone(),
        width_pt,
    });
}

fn split_wrap_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_ws = None;
    for ch in s.chars() {
        let is_ws = ch.is_whitespace();
        if let Some(prev_ws) = cur_ws
            && prev_ws != is_ws
            && !cur.is_empty()
        {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(ch);
        cur_ws = Some(is_ws);
        if !is_ws && (ch as u32 >= 0x2E80) {
            out.push(std::mem::take(&mut cur));
            cur_ws = None;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn split_chars_to_fit(
    word: &str,
    face: &markdawn_font::FontFace,
    size_pt: f32,
    max_w: f32,
    first_avail: f32,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0.0f32;
    let mut budget = if first_avail > size_pt * 1.5 {
        first_avail
    } else {
        max_w
    };
    for ch in word.chars() {
        let cw = face.char_width_pt(ch, size_pt);
        if !cur.is_empty() && cur_w + cw > budget {
            out.push(std::mem::take(&mut cur));
            cur_w = 0.0;
            budget = max_w;
        }
        cur.push(ch);
        cur_w += cw;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn wrap_colored_segments(
    segs: Vec<(String, Rgba)>,
    face: &markdawn_font::FontFace,
    size_pt: f32,
    max_w: f32,
) -> Vec<Vec<(String, Rgba)>> {
    let mut lines: Vec<Vec<(String, Rgba)>> = vec![Vec::new()];
    let mut lw = 0.0f32;
    for (text, color) in segs {
        for ch in text.chars() {
            let cw = face.char_width_pt(ch, size_pt);
            if lw + cw > max_w && !lines.last().unwrap().is_empty() {
                lines.push(Vec::new());
                lw = 0.0;
            }
            let cur_line = lines.last_mut().unwrap();
            if let Some((prev_txt, prev_col)) = cur_line.last_mut()
                && *prev_col == color
            {
                prev_txt.push(ch);
            } else {
                cur_line.push((ch.to_string(), color));
            }
            lw += cw;
        }
    }
    lines
}

fn clip_to_width(s: &str, face: &markdawn_font::FontFace, size_pt: f32, max_w: f32) -> String {
    if face.measure_text_pt(s, size_pt) <= max_w {
        return s.to_string();
    }
    let mut out = String::new();
    let ell_w = face.measure_text_pt("…", size_pt);
    let mut w = 0.0f32;
    for ch in s.chars() {
        let cw = face.char_width_pt(ch, size_pt);
        if w + cw + ell_w > max_w {
            out.push('…');
            break;
        }
        out.push(ch);
        w += cw;
    }
    out
}

fn compute_heading_numbers(headings: &[markdawn_ast::HeadingEntry]) -> Vec<String> {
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

fn token_color(kind: TokenKind, style: &DocumentStyle) -> Rgba {
    match kind {
        TokenKind::Plain | TokenKind::Punctuation => style.code_fg,
        TokenKind::Keyword => style.syntax.keyword,
        TokenKind::Type => style.syntax.type_name,
        TokenKind::String => style.syntax.string,
        TokenKind::Number => style.syntax.number,
        TokenKind::Comment => style.syntax.comment,
        TokenKind::Function => style.syntax.function,
        TokenKind::Operator => style.syntax.operator,
        TokenKind::Attribute | TokenKind::DiffHeader => style.syntax.attribute,
        TokenKind::DiffAdd => style.syntax.diff_add,
        TokenKind::DiffDel => style.syntax.diff_del,
    }
}

fn prettify_math_text(tex: &str) -> String {
    tex.replace("\\alpha", "α")
    .replace("\\beta", "β")
    .replace("\\gamma", "γ")
    .replace("\\delta", "δ")
    .replace("\\theta", "θ")
    .replace("\\lambda", "λ")
    .replace("\\pi", "π")
    .replace("\\sigma", "σ")
    .replace("\\omega", "ω")
    .replace("\\sum", "∑")
    .replace("\\prod", "∏")
    .replace("\\int", "∫")
    .replace("\\infty", "∞")
    .replace("\\pm", "±")
    .replace("\\times", "×")
    .replace("\\cdot", "·")
    .replace("\\leq", "≤")
    .replace("\\le", "≤")
    .replace("\\geq", "≥")
    .replace("\\ge", "≥")
    .replace("\\neq", "≠")
    .replace("\\approx", "≈")
    .replace("\\to", "→")
    .replace("\\rightarrow", "→")
    .replace("\\Rightarrow", "⇒")
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdawn_ast::parse;

    #[test]
    fn renders_svg_image_and_inline_svg_block_as_vector_draw_ops() {
        struct SvgImg;
        impl ImageProvider for SvgImg {
            fn load_image(&self, path: &str) -> Option<EmbeddedImage> {
                if path == "diagram.svg" {
                    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect x="2" y="2" width="96" height="46" rx="6" fill="#eef"/><text x="50" y="28" text-anchor="middle">Box</text></svg>"##;
                    sniff_embedded_image(svg.to_vec())
                } else {
                    None
                }
            }
        }

        let md = "# Diagrams\n\n![arch](diagram.svg)\n\n<svg viewBox=\"0 0 60 30\">\n\n<circle cx=\"30\" cy=\"15\" r=\"10\" fill=\"#0969da\"/>\n</svg>\n";
        let doc = markdawn_ast::parse(md);
        let style = DocumentStyle::default();
        let fonts = FontSet::standard_sans();
        let paged = layout_document(&doc, &style, &fonts, &TemplateVars::default(), &SvgImg);

        assert_eq!(paged.pages.len(), 1);
        let path_ops = paged.pages[0]
            .ops
            .iter()
            .filter(|op| matches!(op, DrawOp::Path { .. }))
            .count();
        assert!(path_ops >= 2, "expected vector Path ops for external and inline SVG");
        assert!(
            paged.pages[0]
                .ops
                .iter()
                .any(|op| matches!(op, DrawOp::VectorText { text, .. } if text == "Box"))
        );
    }

    #[test]
    fn lays_out_mermaid_flowchart_and_sequence_as_vector_draw_ops() {
        let md = "```mermaid\nflowchart TD\n  A[Start] --> B[End]\n```\n\n```mermaid\nsequenceDiagram\n  Alice->>Bob: Ping\n```\n";
        let doc = markdawn_ast::parse(md);
        let style = DocumentStyle::default();
        let fonts = FontSet::standard_sans();
        let paged = layout_document(&doc, &style, &fonts, &TemplateVars::default(), &NoopImageProvider);

        assert!(
            paged.pages[0]
                .ops
                .iter()
                .any(|op| matches!(op, DrawOp::VectorText { text, .. } if text == "Start"))
        );
        assert!(
            paged.pages[0]
                .ops
                .iter()
                .any(|op| matches!(op, DrawOp::VectorText { text, .. } if text == "Ping"))
        );
    }

    #[test]
    fn paginates_long_document_with_toc_and_repeating_table_headers() {
        let mut md = String::from("---\ntitle: Spec\ntoc: true\n---\n\n# Section 1\n\n");
        for i in 0..45 {
            md.push_str(&format!("Paragraph line {i}: testing multi-page pagination and word wrapping across margins.\n\n"));
        }
        md.push_str("## Data Table\n\n| Key | Value |\n| :--- | ---: |\n");
        for i in 0..35 {
            md.push_str(&format!("| row_{i} | {} |\n", i * 10));
        }

        let doc = parse(&md);
        let mut style = DocumentStyle::preset("academic-serif");
        style.apply_front_matter(doc.front_matter.as_ref().unwrap());
        let vars = TemplateVars {
            title: "Spec".into(),
            author: "Markdawn".into(),
            ..Default::default()
        };

        let paged = layout_document(&doc, &style, &FontSet::standard_serif(), &vars, &NoopImageProvider);
        assert!(paged.pages.len() >= 2);
        assert_eq!(paged.outline.len(), 2);
        assert!(paged.anchors.contains_key("data-table"));
    }
}
