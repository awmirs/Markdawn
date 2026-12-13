#![forbid(unsafe_code)]

mod omml;
mod parts;
mod xml;
mod zip;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use markdawn_ast::{
    Alignment, Block, BlockKind, CalloutKind, Document, Inline, ListItem, plain_text,
};
use markdawn_diagram::{is_diagram_fence, render_mermaid_vector, scene_to_vector};
use markdawn_font::FontSet;
use markdawn_highlight::{TokenKind, tokenize};
use markdawn_layout::{ImagePayload, sniff_embedded_image};
use markdawn_raster::render_vector_scene_png;
use markdawn_style::{DocumentStyle, Orientation, Rgba, TemplateVars, mix_rgba};
use markdawn_svg::parse_svg;

use crate::omml::write_omml_math;
use crate::parts::{
    RelEntry, WordFonts, build_app_props, build_content_types, build_core_props,
    build_footer_xml, build_header_xml, build_numbering_xml, build_rels_xml, build_root_rels,
    build_settings_xml, build_styles_xml, build_theme_xml, resolve_word_fonts,
};
use crate::xml::{
    BorderEdge, CellMargins, PBdr, PInd, PPr, PSpacing, RPr, SectPr, TabStop, TblBorders, TblPr,
    TcPr, TrPr, escape_attr, pt_to_emu, pt_to_half_pt, pt_to_twips,
    rgb_hex, write_run_text,
};
use crate::zip::build_docx_zip;

const REL_STYLES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
const REL_SETTINGS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings";
const REL_NUMBERING: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
const REL_THEME: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
const REL_FOOTNOTES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes";
const REL_HEADER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";
const REL_FOOTER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer";
const REL_IMAGE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const REL_HYPERLINK: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

/// Resolves relative local images or `data:` URIs to raw bytes for `.docx` media embedding.
pub trait MediaResolver {
    fn resolve_bytes(&self, path: &str) -> Option<Vec<u8>>;
}

pub struct NoopMediaResolver;

impl MediaResolver for NoopMediaResolver {
    fn resolve_bytes(&self, _path: &str) -> Option<Vec<u8>> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RelScope {
    Body,
    Footnotes,
}

#[derive(Debug, Clone, Copy)]
struct RunStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    color: Rgba,
    size_pt: f32,
    underline: bool,
    in_hyperlink: bool,
    in_footnote: bool,
}

#[derive(Debug, Clone, Default)]
struct BlockEnv {
    indent_twips: i32,
    shd_fill: Option<String>,
    left_border: Option<BorderEdge>,
    in_footnote: bool,
    list_after_twips: Option<i32>,
}

#[derive(Debug, Clone)]
struct PendingListItem {
    num_id: u32,
    ilvl: u8,
    task_prefix: Option<&'static str>,
    after_twips: i32,
    base_indent_twips: i32,
}

impl PendingListItem {
    fn first_para_ind(&self, total_indent_twips: i32, right_twips: Option<i32>) -> Option<PInd> {
        let level_indent = 360 * (i32::from(self.ilvl) + 1);
        if self.base_indent_twips == 0 && total_indent_twips == level_indent && right_twips.is_none() {
            None
        } else {
            Some(PInd {
                left: Some(total_indent_twips),
                right: right_twips,
                hanging: Some(360),
                ..Default::default()
            })
        }
    }
}

struct MediaFile {
    part_path: String, // e.g. "word/media/image1.png"
    bytes: Vec<u8>,
}

/// Renders a parsed Markdown document and `DocumentStyle` into a complete Word (`.docx`) archive.
pub fn render_docx(
    doc: &Document,
    style: &DocumentStyle,
    fonts: &FontSet,
    vars: &TemplateVars,
    media: &dyn MediaResolver,
) -> Result<Vec<u8>, String> {
    let word_fonts = resolve_word_fonts(style);
    let (page_w_pt, page_h_pt) = style.page_size.dimensions_pt(style.orientation);
    let printable_w_pt = (page_w_pt - style.margins.left - style.margins.right).max(120.0);
    let printable_h_pt = (page_h_pt - style.margins.top - style.margins.bottom).max(120.0);

    let mut ctx = DocxCtx {
        doc,
        style,
        fonts,
        word_fonts: &word_fonts,
        media,
        printable_w_pt,
        printable_h_pt,
        body_xml: String::with_capacity(16_384),
        footnotes_xml: String::new(),
        body_rels: Vec::new(),
        footnote_rels: Vec::new(),
        next_body_rid: 1,
        next_fn_rid: 1,
        next_doc_pr_id: 1,
        next_bookmark_id: 1,
        next_num_id: 2,
        ordered_starts: Vec::new(),
        media_files: Vec::new(),
        has_png: false,
        has_jpg: false,
        has_svg: false,
        bookmarks: build_heading_bookmarks(doc),
        heading_numbers: compute_heading_numbers(&doc.headings),
        heading_idx: 0,
        footnote_ids: build_footnote_id_map(doc),
        emitted_footnotes: Vec::new(),
    };

    // Reserve base document relationships
    ctx.add_body_rel(REL_STYLES, "styles.xml", false);
    ctx.add_body_rel(REL_SETTINGS, "settings.xml", false);
    ctx.add_body_rel(REL_NUMBERING, "numbering.xml", false);
    ctx.add_body_rel(REL_THEME, "theme/theme1.xml", false);

    // 1. Optional Cover Header
    if style.cover_page
        && let Some(ref fm) = doc.front_matter
        && (fm.title.is_some() || fm.author.is_some() || fm.date.is_some())
    {
        ctx.emit_cover_header(fm.title.as_deref(), fm.author.as_deref(), fm.date.as_deref());
    }

    // 2. Optional Native + Pre-populated Table of Contents
    if style.toc && !doc.headings.is_empty() {
        ctx.emit_toc();
    }

    // 3. Body blocks
    let base_env = BlockEnv::default();
    for block in &doc.blocks {
        ctx.emit_block(block, &base_env);
    }

    // Ensure body has at least one paragraph before sectPr
    if ctx.body_xml.is_empty() {
        ctx.body_xml.push_str("<w:p/>");
    }

    // 4. Footnotes part (must precede final relationships / content-types assembly)
    let has_footnotes = !ctx.emitted_footnotes.is_empty();
    let footnotes_xml_doc = if has_footnotes {
        ctx.add_body_rel(REL_FOOTNOTES, "footnotes.xml", false);
        Some(ctx.build_footnotes_part())
    } else {
        None
    };

    // 5. Headers & Footers (with dynamic PAGE/NUMPAGES and optional watermark)
    let printable_w_twips = pt_to_twips(printable_w_pt);
    let mut header_parts: Vec<(&str, String)> = Vec::new();
    let mut footer_parts: Vec<(&str, String)> = Vec::new();
    let mut sect = SectPr {
        header_refs: Vec::new(),
        footer_refs: Vec::new(),
        pg_w_twips: pt_to_twips(page_w_pt),
        pg_h_twips: pt_to_twips(page_h_pt),
        landscape: style.orientation == Orientation::Landscape,
        top_twips: pt_to_twips(style.margins.top),
        right_twips: pt_to_twips(style.margins.right),
        bottom_twips: pt_to_twips(style.margins.bottom),
        left_twips: pt_to_twips(style.margins.left),
        header_dist_twips: pt_to_twips((style.margins.top * 0.48).clamp(18.0, 42.0)),
        footer_dist_twips: pt_to_twips((style.margins.bottom * 0.48).clamp(18.0, 42.0)),
        title_pg: style.suppress_header_first_page,
    };

    let has_header_slots = !style.header.left.trim().is_empty()
        || !style.header.center.trim().is_empty()
        || !style.header.right.trim().is_empty();
    let wm = style
        .watermark
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if has_header_slots || wm.is_some() {
        let hdr_xml = build_header_xml(
            &style.header.left,
            &style.header.center,
            &style.header.right,
            vars,
            style,
            printable_w_twips,
            wm,
            &word_fonts,
        );
        let rid = ctx.add_body_rel(REL_HEADER, "header1.xml", false);
        sect.header_refs.push(("default", rid));
        header_parts.push(("word/header1.xml", hdr_xml));

        if style.suppress_header_first_page {
            let first_hdr = build_header_xml(
                "",
                "",
                "",
                vars,
                style,
                printable_w_twips,
                wm,
                &word_fonts,
            );
            let rid_first = ctx.add_body_rel(REL_HEADER, "header2.xml", false);
            sect.header_refs.push(("first", rid_first));
            header_parts.push(("word/header2.xml", first_hdr));
        }
    }

    let has_footer_slots = !style.footer.left.trim().is_empty()
        || !style.footer.center.trim().is_empty()
        || !style.footer.right.trim().is_empty();
    if has_footer_slots {
        let ftr_xml = build_footer_xml(
            &style.footer.left,
            &style.footer.center,
            &style.footer.right,
            vars,
            style,
            printable_w_twips,
        );
        let rid = ctx.add_body_rel(REL_FOOTER, "footer1.xml", false);
        sect.footer_refs.push(("default", rid.clone()));
        footer_parts.push(("word/footer1.xml", ftr_xml));
        if style.suppress_header_first_page {
            sect.footer_refs.push(("first", rid));
        }
    }

    // 6. Assemble word/document.xml
    let mut document_xml = String::with_capacity(ctx.body_xml.len() + 1024);
    document_xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    document_xml.push_str(
        "\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\" xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\">",
    );
    if style.bg != Rgba::rgb(255, 255, 255) {
        let _ = write!(document_xml, "<w:background w:color=\"{}\"/>", rgb_hex(style.bg));
    }
    document_xml.push_str("<w:body>");
    document_xml.push_str(&ctx.body_xml);
    sect.write_xml(&mut document_xml);
    document_xml.push_str("</w:body></w:document>");

    // 7. Supporting XML parts
    let header_names: Vec<&str> = header_parts.iter().map(|(n, _)| *n).collect();
    let footer_names: Vec<&str> = footer_parts.iter().map(|(n, _)| *n).collect();
    let content_types = build_content_types(
        ctx.has_png,
        ctx.has_jpg,
        ctx.has_svg,
        has_footnotes,
        &header_names,
        &footer_names,
    );
    let root_rels = build_root_rels();
    let doc_rels = build_rels_xml(&ctx.body_rels);
    let styles_xml = build_styles_xml(style, &word_fonts);
    let settings_xml = build_settings_xml(style, has_footnotes);
    let numbering_xml = build_numbering_xml(&ctx.ordered_starts, &word_fonts);
    let theme_xml = build_theme_xml(style, &word_fonts);
    let core_xml = build_core_props(&vars.title, &vars.author);
    let app_xml = build_app_props();
    let fn_rels = if !ctx.footnote_rels.is_empty() {
        Some(build_rels_xml(&ctx.footnote_rels))
    } else {
        None
    };

    // 8. Package into Deflate ZIP
    let mut entries: Vec<(&str, &[u8])> = Vec::with_capacity(16 + ctx.media_files.len());
    entries.push(("[Content_Types].xml", content_types.as_bytes()));
    entries.push(("_rels/.rels", root_rels.as_bytes()));
    entries.push(("word/_rels/document.xml.rels", doc_rels.as_bytes()));
    entries.push(("word/document.xml", document_xml.as_bytes()));
    entries.push(("word/styles.xml", styles_xml.as_bytes()));
    entries.push(("word/settings.xml", settings_xml.as_bytes()));
    entries.push(("word/numbering.xml", numbering_xml.as_bytes()));
    entries.push(("word/theme/theme1.xml", theme_xml.as_bytes()));
    entries.push(("docProps/core.xml", core_xml.as_bytes()));
    entries.push(("docProps/app.xml", app_xml.as_bytes()));

    if let Some(ref fn_xml) = footnotes_xml_doc {
        entries.push(("word/footnotes.xml", fn_xml.as_bytes()));
    }
    if let Some(ref frels) = fn_rels {
        entries.push(("word/_rels/footnotes.xml.rels", frels.as_bytes()));
    }
    for (name, xml) in &header_parts {
        entries.push((name, xml.as_bytes()));
    }
    for (name, xml) in &footer_parts {
        entries.push((name, xml.as_bytes()));
    }
    for mf in &ctx.media_files {
        entries.push((mf.part_path.as_str(), mf.bytes.as_slice()));
    }

    Ok(build_docx_zip(&entries))
}

struct DocxCtx<'a> {
    doc: &'a Document,
    style: &'a DocumentStyle,
    fonts: &'a FontSet,
    word_fonts: &'a WordFonts,
    media: &'a dyn MediaResolver,
    printable_w_pt: f32,
    printable_h_pt: f32,
    body_xml: String,
    footnotes_xml: String,
    body_rels: Vec<RelEntry>,
    footnote_rels: Vec<RelEntry>,
    next_body_rid: usize,
    next_fn_rid: usize,
    next_doc_pr_id: usize,
    next_bookmark_id: usize,
    next_num_id: u32,
    ordered_starts: Vec<(u32, u8, u32)>,
    media_files: Vec<MediaFile>,
    has_png: bool,
    has_jpg: bool,
    has_svg: bool,
    bookmarks: BTreeMap<String, String>,
    heading_numbers: Vec<String>,
    heading_idx: usize,
    footnote_ids: BTreeMap<String, i32>,
    emitted_footnotes: Vec<usize>,
}

impl<'a> DocxCtx<'a> {
    fn out_mut(&mut self, scope: RelScope) -> &mut String {
        match scope {
            RelScope::Body => &mut self.body_xml,
            RelScope::Footnotes => &mut self.footnotes_xml,
        }
    }

    fn add_body_rel(&mut self, rel_type: &'static str, target: &str, external: bool) -> String {
        let id = format!("rId{}", self.next_body_rid);
        self.next_body_rid += 1;
        self.body_rels.push(RelEntry {
            id: id.clone(),
            rel_type,
            target: target.to_string(),
            external,
        });
        id
    }

    fn add_scoped_rel(
        &mut self,
        scope: RelScope,
        rel_type: &'static str,
        target: &str,
        external: bool,
    ) -> String {
        match scope {
            RelScope::Body => self.add_body_rel(rel_type, target, external),
            RelScope::Footnotes => {
                let id = format!("rId{}", self.next_fn_rid);
                self.next_fn_rid += 1;
                self.footnote_rels.push(RelEntry {
                    id: id.clone(),
                    rel_type,
                    target: target.to_string(),
                    external,
                });
                id
            }
        }
    }

    fn add_media(&mut self, ext: &str, bytes: Vec<u8>) -> String {
        match ext {
            "png" => self.has_png = true,
            "jpg" => self.has_jpg = true,
            "svg" => self.has_svg = true,
            _ => {}
        }
        let idx = self.media_files.len() + 1;
        let rel_target = format!("media/image{idx}.{ext}");
        let part_path = format!("word/{rel_target}");
        self.media_files.push(MediaFile { part_path, bytes });
        rel_target
    }

    fn default_run_style(&self, in_footnote: bool) -> RunStyle {
        RunStyle {
            bold: false,
            italic: false,
            strike: false,
            code: false,
            color: self.style.fg,
            size_pt: if in_footnote {
                (self.style.base_font_pt * 0.85).max(8.5)
            } else {
                self.style.base_font_pt
            },
            underline: false,
            in_hyperlink: false,
            in_footnote,
        }
    }

    fn emit_cover_header(&mut self, title: Option<&str>, author: Option<&str>, date: Option<&str>) {
        if let Some(t) = title {
            let ppr = PPr {
                p_style: Some("Title".into()),
                ..Default::default()
            };
            self.body_xml.push_str("<w:p>");
            ppr.write_xml(&mut self.body_xml);
            write_run_text(&mut self.body_xml, t, None);
            self.body_xml.push_str("</w:p>");
        }
        let meta: Vec<&str> = author.into_iter().chain(date).filter(|s| !s.trim().is_empty()).collect();
        if !meta.is_empty() {
            let ppr = PPr {
                p_style: Some("Subtitle".into()),
                ..Default::default()
            };
            self.body_xml.push_str("<w:p>");
            ppr.write_xml(&mut self.body_xml);
            write_run_text(&mut self.body_xml, &meta.join("   •   "), None);
            self.body_xml.push_str("</w:p>");
        }
    }

    fn emit_toc(&mut self) {
        let p_w_tw = pt_to_twips(self.printable_w_pt);
        self.body_xml.push_str(
            "<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val=\"Table of Contents\"/><w:docPartUnique/></w:docPartObj></w:sdtPr><w:sdtContent>",
        );

        let title_ppr = PPr {
            p_style: Some("TOCHeading".into()),
            ..Default::default()
        };
        self.body_xml.push_str("<w:p>");
        title_ppr.write_xml(&mut self.body_xml);
        write_run_text(&mut self.body_xml, "Table of Contents", None);
        self.body_xml.push_str("</w:p>");

        let total = self.doc.headings.len();
        for (idx, h) in self.doc.headings.iter().enumerate() {
            let lvl = h.level.clamp(1, 6);
            let bm = self.bookmarks.get(&h.slug).cloned().unwrap_or_else(|| "bm_1".into());
            let prefix = if self.style.number_headings {
                format!("{} ", self.heading_numbers[idx])
            } else {
                String::new()
            };
            let label = format!("{prefix}{}", h.text);

            let ppr = PPr {
                p_style: Some(format!("TOC{lvl}")),
                tabs: vec![TabStop {
                    val: "right",
                    pos_twips: p_w_tw,
                    leader: Some("dot"),
                }],
                ..Default::default()
            };
            self.body_xml.push_str("<w:p>");
            ppr.write_xml(&mut self.body_xml);
            if idx == 0 {
                self.body_xml.push_str(
                    "<w:r><w:fldChar w:fldCharType=\"begin\" w:dirty=\"true\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> TOC \\o \"1-3\" \\h \\z \\u </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>",
                );
            }
            let rpr = RPr {
                color: Some(rgb_hex(self.style.link)),
                ..Default::default()
            };
            let _ = write!(self.body_xml, "<w:hyperlink w:anchor=\"{}\" w:history=\"1\">", escape_attr(&bm));
            write_run_text(&mut self.body_xml, &label, Some(&rpr));
            self.body_xml.push_str("</w:hyperlink>");
            self.body_xml.push_str("<w:r><w:tab/></w:r>");
            let muted_rpr = RPr {
                color: Some(rgb_hex(self.style.muted)),
                ..Default::default()
            };
            write_run_text(&mut self.body_xml, "\u{2022}", Some(&muted_rpr));
            if idx + 1 == total {
                self.body_xml.push_str("<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>");
            }
            self.body_xml.push_str("</w:p>");
        }

        self.body_xml.push_str("</w:sdtContent></w:sdt>");
    }

    fn emit_block(&mut self, block: &Block, env: &BlockEnv) {
        let mut none = None;
        self.emit_block_item(block, env, &mut none);
    }

    fn emit_empty_list_paragraph(&mut self, li: &PendingListItem, env: &BlockEnv, scope: RelScope) {
        let ppr = PPr {
            p_style: Some("ListParagraph".into()),
            num_pr: Some((li.num_id, li.ilvl)),
            ind: li.first_para_ind(li.base_indent_twips + 360 * (i32::from(li.ilvl) + 1), None),
            spacing: Some(PSpacing {
                before: None,
                after: Some(li.after_twips),
                line: None,
                line_rule: None,
            }),
            shd_fill: env.shd_fill.clone(),
            p_bdr: env.left_border.clone().map(|lb| PBdr {
                left: Some(lb),
                ..Default::default()
            }),
            ..Default::default()
        };
        let out = self.out_mut(scope);
        out.push_str("<w:p>");
        ppr.write_xml(out);
        if let Some(tp) = li.task_prefix {
            write_run_text(out, tp, None);
        }
        out.push_str("</w:p>");
    }

    fn emit_block_item(
        &mut self,
        block: &Block,
        env: &BlockEnv,
        pending: &mut Option<PendingListItem>,
    ) {
        let scope = if env.in_footnote {
            RelScope::Footnotes
        } else {
            RelScope::Body
        };
        match &block.kind {
            BlockKind::Heading { level, slug, inlines } => {
                let lvl = (*level).clamp(1, 6);
                let num_prefix = if self.style.number_headings && self.heading_idx < self.heading_numbers.len() {
                    format!("{} ", self.heading_numbers[self.heading_idx])
                } else {
                    String::new()
                };
                self.heading_idx += 1;

                let bm_name = self.bookmarks.get(slug).cloned();
                let bm_id = self.next_bookmark_id;
                self.next_bookmark_id += 1;

                let list_item = pending.take();
                let ppr = PPr {
                    p_style: Some(format!("Heading{lvl}")),
                    num_pr: list_item.as_ref().map(|li| (li.num_id, li.ilvl)),
                    ind: match list_item {
                        Some(ref li) => li.first_para_ind(env.indent_twips, None),
                        None => (env.indent_twips > 0).then(|| PInd {
                            left: Some(env.indent_twips),
                            ..Default::default()
                        }),
                    },
                    shd_fill: env.shd_fill.clone(),
                    p_bdr: env.left_border.clone().map(|lb| PBdr {
                        left: Some(lb),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                let size_pt = self.style.base_font_pt * self.style.heading_scales[usize::from(lvl - 1)];
                let rstyle = RunStyle {
                    bold: true,
                    color: self.style.heading_color,
                    size_pt,
                    ..self.default_run_style(env.in_footnote)
                };

                {
                    let out = self.out_mut(scope);
                    out.push_str("<w:p>");
                    ppr.write_xml(out);
                    if let Some(ref bm) = bm_name {
                        let _ = write!(out, "<w:bookmarkStart w:id=\"{bm_id}\" w:name=\"{}\"/>", escape_attr(bm));
                    }
                    if let Some(ref li) = list_item
                        && let Some(tp) = li.task_prefix
                    {
                        write_run_text(out, tp, None);
                    }
                    if !num_prefix.is_empty() {
                        write_run_text(out, &num_prefix, None);
                    }
                }
                self.emit_inlines(
                    inlines,
                    rstyle,
                    scope,
                    (self.printable_w_pt - (env.indent_twips as f32 / 20.0)).max(60.0),
                );
                if bm_name.is_some() {
                    let _ = write!(self.out_mut(scope), "<w:bookmarkEnd w:id=\"{bm_id}\"/>");
                }
                self.out_mut(scope).push_str("</w:p>");
            }
            BlockKind::Paragraph(inlines) => {
                let list_item = pending.take();
                let spacing_after = list_item
                    .as_ref()
                    .map(|li| li.after_twips)
                    .or(env.list_after_twips);
                let ppr = PPr {
                    p_style: list_item.as_ref().map(|_| "ListParagraph".to_string()),
                    num_pr: list_item.as_ref().map(|li| (li.num_id, li.ilvl)),
                    shd_fill: env.shd_fill.clone(),
                    p_bdr: env.left_border.clone().map(|lb| PBdr {
                        left: Some(lb),
                        ..Default::default()
                    }),
                    spacing: spacing_after.map(|after| PSpacing {
                        before: None,
                        after: Some(after),
                        line: None,
                        line_rule: None,
                    }),
                    ind: match list_item {
                        Some(ref li) => li.first_para_ind(env.indent_twips, None),
                        None => (env.indent_twips > 0).then(|| PInd {
                            left: Some(env.indent_twips),
                            ..Default::default()
                        }),
                    },
                    ..Default::default()
                };
                self.emit_paragraph_with_ppr_and_prefix(
                    inlines,
                    ppr,
                    env.in_footnote,
                    scope,
                    env.indent_twips,
                    list_item.and_then(|li| li.task_prefix),
                );
            }
            BlockKind::CodeBlock { info, code, .. } => {
                if !env.in_footnote && is_diagram_fence(info.as_deref()) {
                    self.emit_mermaid_diagram(code, env, pending);
                } else {
                    self.emit_code_block(code, info.as_deref(), env, scope, pending);
                }
            }
            BlockKind::MathBlock(tex) => {
                let list_item = pending.take();
                let ppr = PPr {
                    num_pr: list_item.as_ref().map(|li| (li.num_id, li.ilvl)),
                    shd_fill: env.shd_fill.clone(),
                    p_bdr: env.left_border.clone().map(|lb| PBdr {
                        left: Some(lb),
                        ..Default::default()
                    }),
                    ind: match list_item {
                        Some(ref li) => li.first_para_ind(env.indent_twips, None),
                        None => (env.indent_twips > 0).then(|| PInd {
                            left: Some(env.indent_twips),
                            ..Default::default()
                        }),
                    },
                    jc: Some("center"),
                    ..Default::default()
                };
                let hex = rgb_hex(self.style.fg);
                let sz = pt_to_half_pt(self.style.base_font_pt * 1.08);
                let out = self.out_mut(scope);
                out.push_str("<w:p>");
                ppr.write_xml(out);
                if let Some(ref li) = list_item
                    && let Some(tp) = li.task_prefix
                {
                    write_run_text(out, tp, None);
                }
                write_omml_math(out, tex, true, &hex, sz);
                out.push_str("</w:p>");
            }
            BlockKind::BlockQuote(children) => {
                let mut child_env = env.clone();
                child_env.indent_twips += 320;
                child_env.shd_fill = Some(rgb_hex(self.style.quote_bg));
                child_env.left_border = Some(BorderEdge::single(24, 10, self.style.quote_border));
                for c in children {
                    self.emit_block_item(c, &child_env, pending);
                }
            }
            BlockKind::Callout { kind, title, blocks } => {
                let (accent_col, default_title) = match kind {
                    CalloutKind::Note => (self.style.accent, "Note"),
                    CalloutKind::Tip => (Rgba::rgb(26, 127, 55), "Tip"),
                    CalloutKind::Important => (Rgba::rgb(130, 80, 223), "Important"),
                    CalloutKind::Warning => (Rgba::rgb(154, 103, 0), "Warning"),
                    CalloutKind::Caution => (Rgba::rgb(207, 34, 46), "Caution"),
                };
                let bg_col = mix_rgba(self.style.bg, accent_col, if self.style.is_dark { 0.14 } else { 0.08 });
                let bg_hex = rgb_hex(bg_col);
                let bdr = BorderEdge::single(24, 10, accent_col);
                let heading = title.as_deref().unwrap_or(default_title);

                let list_item = pending.take();
                // Emit callout title paragraph
                let title_ppr = PPr {
                    keep_next: true,
                    num_pr: list_item.as_ref().map(|li| (li.num_id, li.ilvl)),
                    shd_fill: Some(bg_hex.clone()),
                    p_bdr: Some(PBdr {
                        left: Some(bdr.clone()),
                        ..Default::default()
                    }),
                    spacing: Some(PSpacing {
                        before: Some(100),
                        after: Some(60),
                        line: None,
                        line_rule: None,
                    }),
                    ind: match list_item {
                        Some(ref li) => li.first_para_ind(env.indent_twips + 260, Some(120)),
                        None => Some(PInd {
                            left: Some(env.indent_twips + 260),
                            right: Some(120),
                            ..Default::default()
                        }),
                    },
                    ..Default::default()
                };
                let title_rpr = RPr {
                    bold: true,
                    color: Some(rgb_hex(accent_col)),
                    ..Default::default()
                };
                {
                    let out = self.out_mut(scope);
                    out.push_str("<w:p>");
                    title_ppr.write_xml(out);
                    if let Some(ref li) = list_item
                        && let Some(tp) = li.task_prefix
                    {
                        write_run_text(out, tp, Some(&title_rpr));
                    }
                    write_run_text(out, heading, Some(&title_rpr));
                    out.push_str("</w:p>");
                }

                let mut child_env = env.clone();
                child_env.indent_twips += 260;
                child_env.shd_fill = Some(bg_hex);
                child_env.left_border = Some(bdr);
                for c in blocks {
                    self.emit_block_item(c, &child_env, pending);
                }
            }
            BlockKind::List {
                ordered,
                start,
                tight,
                items,
            } => {
                if let Some(li) = pending.take() {
                    self.emit_empty_list_paragraph(&li, env, scope);
                }
                self.emit_list(*ordered, *start, *tight, items, 0, env, scope);
            }
            BlockKind::Table {
                alignments,
                header,
                rows,
            } => {
                if let Some(li) = pending.take() {
                    self.emit_empty_list_paragraph(&li, env, scope);
                }
                self.emit_table(alignments, header, rows, env, scope);
            }
            BlockKind::ThematicBreak => {
                let list_item = pending.take();
                let ppr = PPr {
                    num_pr: list_item.as_ref().map(|li| (li.num_id, li.ilvl)),
                    ind: list_item
                        .as_ref()
                        .and_then(|li| li.first_para_ind(env.indent_twips, None)),
                    p_bdr: Some(PBdr {
                        bottom: Some(BorderEdge::single(8, 4, self.style.border)),
                        ..Default::default()
                    }),
                    spacing: Some(PSpacing {
                        before: Some(100),
                        after: Some(140),
                        line: None,
                        line_rule: None,
                    }),
                    ..Default::default()
                };
                let out = self.out_mut(scope);
                out.push_str("<w:p>");
                ppr.write_xml(out);
                if let Some(ref li) = list_item
                    && let Some(tp) = li.task_prefix
                {
                    write_run_text(out, tp, None);
                }
                out.push_str("</w:p>");
            }
            BlockKind::PageBreak => {
                if !env.in_footnote {
                    if let Some(li) = pending.take() {
                        self.emit_empty_list_paragraph(&li, env, scope);
                    }
                    self.body_xml.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
                }
            }
            BlockKind::HtmlBlock(raw) => {
                self.emit_html_fallback(raw, env, scope, pending);
            }
        }
    }

    fn emit_paragraph_with_ppr(
        &mut self,
        inlines: &[Inline],
        ppr: PPr,
        in_footnote: bool,
        scope: RelScope,
        indent_twips: i32,
    ) {
        self.emit_paragraph_with_ppr_and_prefix(inlines, ppr, in_footnote, scope, indent_twips, None);
    }

    fn emit_paragraph_with_ppr_and_prefix(
        &mut self,
        inlines: &[Inline],
        mut ppr: PPr,
        in_footnote: bool,
        scope: RelScope,
        indent_twips: i32,
        prefix: Option<&str>,
    ) {
        let is_standalone_img = inlines.len() == 1 && matches!(inlines[0], Inline::Image { .. });
        if is_standalone_img && ppr.jc.is_none() && ppr.num_pr.is_none() {
            ppr.jc = Some("center");
        }
        {
            let out = self.out_mut(scope);
            out.push_str("<w:p>");
            ppr.write_xml(out);
            if let Some(tp) = prefix {
                write_run_text(out, tp, None);
            }
        }
        let rstyle = self.default_run_style(in_footnote);
        let max_w_pt = (self.printable_w_pt - (indent_twips as f32 / 20.0)).max(60.0);
        self.emit_inlines(inlines, rstyle, scope, max_w_pt);
        self.out_mut(scope).push_str("</w:p>");
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_list(
        &mut self,
        ordered: bool,
        start: u32,
        tight: bool,
        items: &[ListItem],
        depth: u8,
        env: &BlockEnv,
        scope: RelScope,
    ) {
        let ilvl = depth.min(8);
        let num_id = if ordered {
            let id = self.next_num_id;
            self.next_num_id += 1;
            self.ordered_starts.push((id, ilvl, start.max(1)));
            id
        } else {
            1
        };

        let after_twips = if tight {
            40
        } else {
            pt_to_twips((self.style.paragraph_spacing_pt * 0.65).max(3.0))
        };

        for item in items {
            let task_prefix = item.checked.map(|c| if c { "\u{2611} " } else { "\u{2610} " });
            let mut pending = Some(PendingListItem {
                num_id,
                ilvl,
                task_prefix,
                after_twips,
                base_indent_twips: env.indent_twips,
            });
            if item.blocks.is_empty() {
                if let Some(li) = pending.take() {
                    self.emit_empty_list_paragraph(&li, env, scope);
                }
                continue;
            }

            let mut item_env = env.clone();
            item_env.indent_twips += 360 * (i32::from(ilvl) + 1);
            item_env.list_after_twips = Some(after_twips);

            for child in &item.blocks {
                match &child.kind {
                    BlockKind::List {
                        ordered: sub_ord,
                        start: sub_start,
                        tight: sub_tight,
                        items: sub_items,
                    } => {
                        if let Some(li) = pending.take() {
                            self.emit_empty_list_paragraph(&li, env, scope);
                        }
                        self.emit_list(*sub_ord, *sub_start, *sub_tight, sub_items, depth + 1, env, scope);
                    }
                    _ => {
                        self.emit_block_item(child, &item_env, &mut pending);
                    }
                }
            }

            if let Some(li) = pending.take() {
                self.emit_empty_list_paragraph(&li, env, scope);
            }
        }
    }

    fn emit_code_block(
        &mut self,
        code: &str,
        info: Option<&str>,
        env: &BlockEnv,
        scope: RelScope,
        pending: &mut Option<PendingListItem>,
    ) {
        let code_fill = rgb_hex(self.style.code_bg);
        let bdr = BorderEdge::single(4, 6, self.style.border);
        let list_item = pending.take();
        let ppr = PPr {
            keep_lines: code.lines().count() <= 24,
            num_pr: list_item.as_ref().map(|li| (li.num_id, li.ilvl)),
            p_bdr: Some(PBdr {
                top: Some(bdr.clone()),
                left: Some(bdr.clone()),
                bottom: Some(bdr.clone()),
                right: Some(bdr),
                between: None,
            }),
            shd_fill: Some(code_fill),
            spacing: Some(PSpacing {
                before: Some(80),
                after: Some(pt_to_twips(self.style.paragraph_spacing_pt)),
                line: Some(276),
                line_rule: Some("auto"),
            }),
            ind: match list_item {
                Some(ref li) => li.first_para_ind(env.indent_twips + 80, Some(80)),
                None => Some(PInd {
                    left: Some(env.indent_twips + 80),
                    right: Some(80),
                    ..Default::default()
                }),
            },
            ..Default::default()
        };

        let mono = self.word_fonts.mono.clone();
        let code_sz = pt_to_half_pt((self.style.base_font_pt * 0.88).max(8.0));
        let colored_tokens: Vec<(String, &str)> = tokenize(code.trim_end_matches(['\r', '\n']), info)
            .into_iter()
            .map(|t| (rgb_hex(token_color(t.kind, self.style)), t.text))
            .collect();
        let muted_hex = rgb_hex(self.style.muted);
        let show_line_numbers = self.style.code_line_numbers;

        let out = self.out_mut(scope);
        out.push_str("<w:p>");
        ppr.write_xml(out);
        if let Some(ref li) = list_item
            && let Some(tp) = li.task_prefix
        {
            write_run_text(out, tp, None);
        }

        let mut line_no = 1usize;
        if show_line_numbers {
            let num_rpr = RPr {
                fonts: Some((mono.clone(), mono.clone(), mono.clone())),
                color: Some(muted_hex.clone()),
                sz: Some(code_sz),
                ..Default::default()
            };
            write_run_text(out, &format!("{line_no:>3} | "), Some(&num_rpr));
        }

        for (col, text) in colored_tokens {
            let rpr = RPr {
                fonts: Some((mono.clone(), mono.clone(), mono.clone())),
                color: Some(col),
                sz: Some(code_sz),
                ..Default::default()
            };
            let parts: Vec<&str> = text.split('\n').collect();
            for (idx, seg) in parts.iter().enumerate() {
                if !seg.is_empty() {
                    write_run_text(out, seg, Some(&rpr));
                }
                if idx + 1 < parts.len() {
                    out.push_str("<w:r><w:br/></w:r>");
                    line_no += 1;
                    if show_line_numbers {
                        let num_rpr = RPr {
                            fonts: Some((mono.clone(), mono.clone(), mono.clone())),
                            color: Some(muted_hex.clone()),
                            sz: Some(code_sz),
                            ..Default::default()
                        };
                        write_run_text(out, &format!("{line_no:>3} | "), Some(&num_rpr));
                    }
                }
            }
        }

        out.push_str("</w:p>");
    }

    fn emit_table(
        &mut self,
        alignments: &[Alignment],
        header: &[Vec<Inline>],
        rows: &[Vec<Vec<Inline>>],
        env: &BlockEnv,
        scope: RelScope,
    ) {
        let col_count = header
            .len()
            .max(rows.iter().map(Vec::len).max().unwrap_or(0))
            .max(1);
        let avail_twips = (pt_to_twips(self.printable_w_pt) - env.indent_twips).max(1440);
        let col_w = compute_table_col_widths(col_count, avail_twips, header, rows);
        let total_w: i32 = col_w.iter().sum();

        let edge = BorderEdge::single(4, 0, self.style.border);
        let tbl_pr = TblPr {
            tbl_w: Some(total_w),
            jc: Some("left"),
            tbl_ind: (env.indent_twips > 0).then_some(env.indent_twips),
            borders: Some(TblBorders {
                top: Some(edge.clone()),
                left: Some(edge.clone()),
                bottom: Some(edge.clone()),
                right: Some(edge.clone()),
                inside_h: Some(edge.clone()),
                inside_v: Some(edge),
            }),
            shd_fill: None,
            fixed_layout: true,
            cell_mar: Some(CellMargins {
                top: 80,
                left: 120,
                bottom: 80,
                right: 120,
            }),
        };

        {
            let out = self.out_mut(scope);
            out.push_str("<w:tbl>");
            tbl_pr.write_xml(out);
            out.push_str("<w:tblGrid>");
            for &w in &col_w {
                let _ = write!(out, "<w:gridCol w:w=\"{w}\"/>");
            }
            out.push_str("</w:tblGrid>");
        }

        // Header row
        let hdr_fill = rgb_hex(self.style.table_header_bg);
        let hdr_bdr = TblBorders {
            bottom: Some(BorderEdge::single(10, 0, self.style.border)),
            ..Default::default()
        };
        let hdr_tr = TrPr {
            cant_split: true,
            tbl_header: true,
        };
        {
            let out = self.out_mut(scope);
            out.push_str("<w:tr>");
            hdr_tr.write_xml(out);
        }
        for c_idx in 0..col_count {
            let align = alignments.get(c_idx).copied().unwrap_or(Alignment::None);
            let cell = header.get(c_idx).map(Vec::as_slice).unwrap_or(&[]);
            self.emit_table_cell(
                cell,
                col_w[c_idx],
                align,
                Some(&hdr_fill),
                Some(&hdr_bdr),
                true,
                env.in_footnote,
                scope,
            );
        }
        self.out_mut(scope).push_str("</w:tr>");

        // Data rows
        let stripe_fill = rgb_hex(self.style.table_stripe_bg);
        let row_tr = TrPr {
            cant_split: true,
            tbl_header: false,
        };
        for (r_idx, row) in rows.iter().enumerate() {
            let fill = (r_idx % 2 == 1).then_some(stripe_fill.as_str());
            {
                let out = self.out_mut(scope);
                out.push_str("<w:tr>");
                row_tr.write_xml(out);
            }
            for c_idx in 0..col_count {
                let align = alignments.get(c_idx).copied().unwrap_or(Alignment::None);
                let cell = row.get(c_idx).map(Vec::as_slice).unwrap_or(&[]);
                self.emit_table_cell(
                    cell,
                    col_w[c_idx],
                    align,
                    fill,
                    None,
                    false,
                    env.in_footnote,
                    scope,
                );
            }
            self.out_mut(scope).push_str("</w:tr>");
        }

        {
            let trail_after = pt_to_twips((self.style.paragraph_spacing_pt * 0.6).max(3.0));
            let out = self.out_mut(scope);
            out.push_str("</w:tbl>");
            // Trailing spacing paragraph after table
            let sp = PPr {
                spacing: Some(PSpacing {
                    before: Some(0),
                    after: Some(trail_after),
                    line: Some(240),
                    line_rule: Some("auto"),
                }),
                ..Default::default()
            };
            out.push_str("<w:p>");
            sp.write_xml(out);
            out.push_str("</w:p>");
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_table_cell(
        &mut self,
        inlines: &[Inline],
        width_twips: i32,
        align: Alignment,
        shd_fill: Option<&str>,
        borders: Option<&TblBorders>,
        is_header: bool,
        in_footnote: bool,
        scope: RelScope,
    ) {
        let tc_pr = TcPr {
            tc_w: Some(width_twips),
            borders: borders.cloned(),
            shd_fill: shd_fill.map(str::to_string),
            tc_mar: None,
            v_align: Some("center"),
        };
        let jc = match align {
            Alignment::Center => Some("center"),
            Alignment::Right => Some("right"),
            Alignment::Left | Alignment::None => Some("left"),
        };
        let ppr = PPr {
            spacing: Some(PSpacing {
                before: Some(0),
                after: Some(0),
                line: Some(260),
                line_rule: Some("auto"),
            }),
            jc,
            ..Default::default()
        };
        {
            let out = self.out_mut(scope);
            out.push_str("<w:tc>");
            tc_pr.write_xml(out);
            out.push_str("<w:p>");
            ppr.write_xml(out);
        }
        let mut rstyle = self.default_run_style(in_footnote);
        if is_header {
            rstyle.bold = true;
            rstyle.color = self.style.heading_color;
        }
        let cell_pt = (width_twips as f32 / 20.0 - 12.0).max(40.0);
        self.emit_inlines(inlines, rstyle, scope, cell_pt);
        self.out_mut(scope).push_str("</w:p></w:tc>");
    }

    fn emit_mermaid_diagram(
        &mut self,
        code: &str,
        env: &BlockEnv,
        pending: &mut Option<PendingListItem>,
    ) {
        let (nat_w, nat_h, scene) = render_mermaid_vector(code, self.style, self.fonts);
        let nat_w = nat_w.max(1.0);
        let nat_h = nat_h.max(1.0);
        let pct = f32::from(self.style.diagram.max_width_pct.clamp(25, 100)) / 100.0;
        let max_w = ((self.printable_w_pt - env.indent_twips as f32 / 20.0) * pct).max(60.0);
        let max_h = (self.printable_h_pt * 0.85).max(80.0);
        let scale = (max_w / nat_w).min(max_h / nat_h).min(1.0);
        let draw_w = nat_w * scale;
        let draw_h = nat_h * scale;

        let svg_str = scene.to_svg_string(&self.word_fonts.body);
        let vec_scene = scene_to_vector(&scene, 0.0, 0.0, draw_w, draw_h, self.fonts);
        let raster_bg = if self.style.diagram.transparent_bg {
            self.style.bg
        } else {
            self.style.resolved_diagram_palette().bg
        };
        let fallback_dpi = self.style.dpi.clamp(150, 300);
        let png_bytes = render_vector_scene_png(
            &vec_scene,
            draw_w,
            draw_h,
            raster_bg,
            self.fonts,
            fallback_dpi,
        );

        let list_item = pending.take();
        let ppr = PPr {
            num_pr: list_item.as_ref().map(|li| (li.num_id, li.ilvl)),
            jc: list_item.is_none().then_some("center"),
            ind: match list_item {
                Some(ref li) => li.first_para_ind(env.indent_twips, None),
                None => (env.indent_twips > 0).then(|| PInd {
                    left: Some(env.indent_twips),
                    ..Default::default()
                }),
            },
            ..Default::default()
        };
        self.body_xml.push_str("<w:p>");
        ppr.write_xml(&mut self.body_xml);
        if let Some(ref li) = list_item
            && let Some(tp) = li.task_prefix
        {
            write_run_text(&mut self.body_xml, tp, None);
        }

        match png_bytes {
            Ok(png) => {
                let png_target = self.add_media("png", png);
                let svg_target = self.add_media("svg", svg_str.into_bytes());
                let png_rid = self.add_body_rel(REL_IMAGE, &png_target, false);
                let svg_rid = self.add_body_rel(REL_IMAGE, &svg_target, false);
                let alt = scene.title.as_deref().unwrap_or("Mermaid Diagram");
                self.emit_drawing_dual_blip(
                    RelScope::Body,
                    &png_rid,
                    Some(&svg_rid),
                    pt_to_emu(draw_w),
                    pt_to_emu(draw_h),
                    alt,
                );
            }
            Err(_) => {
                write_run_text(&mut self.body_xml, "[Diagram]", None);
            }
        }
        self.body_xml.push_str("</w:p>");
    }

    fn emit_inlines(
        &mut self,
        inlines: &[Inline],
        rstyle: RunStyle,
        scope: RelScope,
        max_w_pt: f32,
    ) {
        for inline in inlines {
            match inline {
                Inline::Text(s) => {
                    let rpr = self.build_rpr(&rstyle);
                    write_run_text(self.out_mut(scope), s, Some(&rpr));
                }
                Inline::SoftBreak => {
                    let rpr = self.build_rpr(&rstyle);
                    write_run_text(self.out_mut(scope), " ", Some(&rpr));
                }
                Inline::HardBreak => {
                    self.out_mut(scope).push_str("<w:r><w:br/></w:r>");
                }
                Inline::Code(s) => {
                    let mut code_st = rstyle;
                    code_st.code = true;
                    code_st.size_pt = (rstyle.size_pt * 0.90).max(8.0);
                    if !rstyle.in_hyperlink {
                        code_st.color = self.style.code_fg;
                    }
                    let rpr = self.build_rpr(&code_st);
                    write_run_text(self.out_mut(scope), s, Some(&rpr));
                }
                Inline::Math(tex) => {
                    let hex = rgb_hex(rstyle.color);
                    let sz = pt_to_half_pt(rstyle.size_pt);
                    write_omml_math(self.out_mut(scope), tex, false, &hex, sz);
                }
                Inline::Emphasis(children) => {
                    let mut st = rstyle;
                    st.italic = true;
                    self.emit_inlines(children, st, scope, max_w_pt);
                }
                Inline::Strong(children) => {
                    let mut st = rstyle;
                    st.bold = true;
                    self.emit_inlines(children, st, scope, max_w_pt);
                }
                Inline::Strikethrough(children) => {
                    let mut st = rstyle;
                    st.strike = true;
                    self.emit_inlines(children, st, scope, max_w_pt);
                }
                Inline::Link { text, url, title: _ } => {
                    if rstyle.in_hyperlink || url.trim().is_empty() {
                        self.emit_inlines(text, rstyle, scope, max_w_pt);
                        continue;
                    }
                    let mut link_st = rstyle;
                    link_st.color = self.style.link;
                    link_st.underline = true;
                    link_st.in_hyperlink = true;

                    if let Some(slug) = url.trim().strip_prefix('#') {
                        let bm = self
                            .bookmarks
                            .get(slug)
                            .cloned()
                            .unwrap_or_else(|| sanitize_bookmark_name(slug));
                        let _ = write!(
                            self.out_mut(scope),
                            "<w:hyperlink w:anchor=\"{}\" w:history=\"1\">",
                            escape_attr(&bm)
                        );
                        self.emit_inlines(text, link_st, scope, max_w_pt);
                        self.out_mut(scope).push_str("</w:hyperlink>");
                    } else if is_safe_external_url(url) {
                        let rid = self.add_scoped_rel(scope, REL_HYPERLINK, url.trim(), true);
                        let _ = write!(
                            self.out_mut(scope),
                            "<w:hyperlink r:id=\"{rid}\" w:history=\"1\">"
                        );
                        self.emit_inlines(text, link_st, scope, max_w_pt);
                        self.out_mut(scope).push_str("</w:hyperlink>");
                    } else {
                        self.emit_inlines(text, rstyle, scope, max_w_pt);
                    }
                }
                Inline::Image { alt, src, title: _ } => {
                    self.emit_inline_image(src, alt, scope, max_w_pt);
                }
                Inline::FootnoteRef(id) => {
                    if rstyle.in_footnote {
                        let rpr = RPr {
                            vert_align: Some("superscript"),
                            ..Default::default()
                        };
                        write_run_text(self.out_mut(scope), &format!("[^{id}]"), Some(&rpr));
                    } else if let Some(&fn_num) = self.footnote_ids.get(id) {
                        if let Some(def_idx) = self.doc.footnotes.iter().position(|f| f.id == *id)
                            && !self.emitted_footnotes.contains(&def_idx)
                        {
                            self.emitted_footnotes.push(def_idx);
                        }
                        let _ = write!(
                            self.out_mut(scope),
                            "<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteReference w:id=\"{fn_num}\"/></w:r>"
                        );
                    } else {
                        let rpr = RPr {
                            vert_align: Some("superscript"),
                            ..Default::default()
                        };
                        write_run_text(self.out_mut(scope), &format!("[^{id}]"), Some(&rpr));
                    }
                }
            }
        }
    }

    fn emit_inline_image(&mut self, src: &str, alt: &str, scope: RelScope, max_w_pt: f32) {
        let Some(raw_bytes) = self.media.resolve_bytes(src) else {
            let label = if alt.trim().is_empty() {
                format!("[Image: {src}]")
            } else {
                format!("[Image: {alt}]")
            };
            let rpr = RPr {
                italic: true,
                color: Some(rgb_hex(self.style.muted)),
                ..Default::default()
            };
            write_run_text(self.out_mut(scope), &label, Some(&rpr));
            return;
        };

        let Some(embedded) = sniff_embedded_image(raw_bytes.clone()) else {
            let label = if alt.trim().is_empty() { src } else { alt };
            let rpr = RPr {
                italic: true,
                color: Some(rgb_hex(self.style.muted)),
                ..Default::default()
            };
            write_run_text(self.out_mut(scope), &format!("[Image: {label}]"), Some(&rpr));
            return;
        };

        let nat_w_pt = (embedded.width as f32 * 0.75).max(1.0);
        let nat_h_pt = (embedded.height as f32 * 0.75).max(1.0);
        let max_h_pt = (self.printable_h_pt * 0.80).max(60.0);
        let scale = (max_w_pt / nat_w_pt).min(max_h_pt / nat_h_pt).min(1.0);
        let draw_w = nat_w_pt * scale;
        let draw_h = nat_h_pt * scale;

        match embedded.payload {
            ImagePayload::PngRaw(png) => {
                let target = self.add_media("png", png);
                let rid = self.add_scoped_rel(scope, REL_IMAGE, &target, false);
                self.emit_drawing_dual_blip(
                    scope,
                    &rid,
                    None,
                    pt_to_emu(draw_w),
                    pt_to_emu(draw_h),
                    alt,
                );
            }
            ImagePayload::JpegRaw(jpg) => {
                let target = self.add_media("jpg", jpg);
                let rid = self.add_scoped_rel(scope, REL_IMAGE, &target, false);
                self.emit_drawing_dual_blip(
                    scope,
                    &rid,
                    None,
                    pt_to_emu(draw_w),
                    pt_to_emu(draw_h),
                    alt,
                );
            }
            ImagePayload::Svg(svg_doc) => {
                let scene = svg_doc.compile_into_rect(
                    0.0,
                    0.0,
                    draw_w,
                    draw_h,
                    self.style.fg,
                    self.fonts,
                );
                let dpi = self.style.dpi.clamp(150, 300);
                match render_vector_scene_png(&scene, draw_w, draw_h, self.style.bg, self.fonts, dpi) {
                    Ok(png) => {
                        let png_target = self.add_media("png", png);
                        let svg_bytes = sanitize_svg_for_docx(&raw_bytes);
                        let svg_target = self.add_media("svg", svg_bytes);
                        let png_rid = self.add_scoped_rel(scope, REL_IMAGE, &png_target, false);
                        let svg_rid = self.add_scoped_rel(scope, REL_IMAGE, &svg_target, false);
                        self.emit_drawing_dual_blip(
                            scope,
                            &png_rid,
                            Some(&svg_rid),
                            pt_to_emu(draw_w),
                            pt_to_emu(draw_h),
                            alt,
                        );
                    }
                    Err(_) => {
                        write_run_text(self.out_mut(scope), &format!("[SVG: {alt}]"), None);
                    }
                }
            }
            ImagePayload::Rgba { .. } => {}
        }
    }

    fn emit_drawing_dual_blip(
        &mut self,
        scope: RelScope,
        primary_rid: &str,
        svg_rid: Option<&str>,
        cx_emu: i64,
        cy_emu: i64,
        alt: &str,
    ) {
        let doc_pr_id = self.next_doc_pr_id;
        self.next_doc_pr_id += 1;
        let cx = cx_emu.max(12_700);
        let cy = cy_emu.max(12_700);
        let alt_esc = escape_attr(if alt.trim().is_empty() { "Image" } else { alt });

        let svg_ext = if let Some(srid) = svg_rid {
            format!(
                "<a:extLst><a:ext uri=\"{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}\"><asvg:svgBlip r:embed=\"{srid}\"/></a:ext></a:extLst>"
            )
        } else {
            String::new()
        };

        let out = self.out_mut(scope);
        let _ = write!(
            out,
            concat!(
                "<w:r><w:drawing>",
                "<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">",
                "<wp:extent cx=\"{cx}\" cy=\"{cy}\"/>",
                "<wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>",
                "<wp:docPr id=\"{doc_pr_id}\" name=\"Picture {doc_pr_id}\" descr=\"{alt_esc}\"/>",
                "<wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>",
                "<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">",
                "<a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">",
                "<pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">",
                "<pic:nvPicPr><pic:cNvPr id=\"{doc_pr_id}\" name=\"Picture {doc_pr_id}\" descr=\"{alt_esc}\"/><pic:cNvPicPr/></pic:nvPicPr>",
                "<pic:blipFill><a:blip r:embed=\"{primary_rid}\">{svg_ext}</a:blip><a:stretch><a:fillRect/></a:stretch></pic:blipFill>",
                "<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr>",
                "</pic:pic></a:graphicData></a:graphic>",
                "</wp:inline></w:drawing></w:r>"
            ),
            cx = cx,
            cy = cy,
            doc_pr_id = doc_pr_id,
            alt_esc = alt_esc,
            primary_rid = primary_rid,
            svg_ext = svg_ext
        );
    }

    fn emit_html_fallback(
        &mut self,
        raw: &str,
        env: &BlockEnv,
        scope: RelScope,
        pending: &mut Option<PendingListItem>,
    ) {
        let trimmed = raw.trim();
        // Skip HTML comments
        if trimmed.starts_with("<!--") && trimmed.ends_with("-->") {
            return;
        }
        // Handle inline <svg> blocks in Markdown as true vector + PNG graphics
        if (trimmed.starts_with("<svg") || trimmed.starts_with("<SVG"))
            && let Ok(svg_doc) = parse_svg(trimmed)
            && !env.in_footnote
        {
            let (nat_w, nat_h) = svg_doc.intrinsic_size_pt();
            let max_w = (self.printable_w_pt - env.indent_twips as f32 / 20.0).max(60.0);
            let max_h = (self.printable_h_pt * 0.80).max(60.0);
            let scale = (max_w / nat_w.max(1.0)).min(max_h / nat_h.max(1.0)).min(1.0);
            let draw_w = nat_w.max(1.0) * scale;
            let draw_h = nat_h.max(1.0) * scale;
            let scene = svg_doc.compile_into_rect(
                0.0,
                0.0,
                draw_w,
                draw_h,
                self.style.fg,
                self.fonts,
            );
            let dpi = self.style.dpi.clamp(150, 300);
            if let Ok(png) = render_vector_scene_png(&scene, draw_w, draw_h, self.style.bg, self.fonts, dpi) {
                let png_target = self.add_media("png", png);
                let svg_target = self.add_media("svg", sanitize_svg_for_docx(trimmed.as_bytes()));
                let png_rid = self.add_body_rel(REL_IMAGE, &png_target, false);
                let svg_rid = self.add_body_rel(REL_IMAGE, &svg_target, false);
                let list_item = pending.take();
                let ppr = PPr {
                    num_pr: list_item.as_ref().map(|li| (li.num_id, li.ilvl)),
                    jc: list_item.is_none().then_some("center"),
                    ind: list_item
                        .as_ref()
                        .and_then(|li| li.first_para_ind(env.indent_twips, None)),
                    ..Default::default()
                };
                self.body_xml.push_str("<w:p>");
                ppr.write_xml(&mut self.body_xml);
                if let Some(ref li) = list_item
                    && let Some(tp) = li.task_prefix
                {
                    write_run_text(&mut self.body_xml, tp, None);
                }
                self.emit_drawing_dual_blip(
                    RelScope::Body,
                    &png_rid,
                    Some(&svg_rid),
                    pt_to_emu(draw_w),
                    pt_to_emu(draw_h),
                    "SVG Graphic",
                );
                self.body_xml.push_str("</w:p>");
                return;
            }
        }
        if trimmed.eq_ignore_ascii_case("<hr>") || trimmed.eq_ignore_ascii_case("<hr/>") || trimmed.eq_ignore_ascii_case("<hr />") {
            self.emit_block_item(
                &Block {
                    span: markdawn_ast::Span::new(0, 0),
                    kind: BlockKind::ThematicBreak,
                },
                env,
                pending,
            );
            return;
        }
        let plain = strip_html_tags(trimmed);
        if !plain.trim().is_empty() {
            let list_item = pending.take();
            let ppr = PPr {
                num_pr: list_item.as_ref().map(|li| (li.num_id, li.ilvl)),
                ind: match list_item {
                    Some(ref li) => li.first_para_ind(env.indent_twips, None),
                    None => (env.indent_twips > 0).then(|| PInd {
                        left: Some(env.indent_twips),
                        ..Default::default()
                    }),
                },
                ..Default::default()
            };
            let out = self.out_mut(scope);
            out.push_str("<w:p>");
            ppr.write_xml(out);
            if let Some(ref li) = list_item
                && let Some(tp) = li.task_prefix
            {
                write_run_text(out, tp, None);
            }
            write_run_text(out, plain.trim(), None);
            out.push_str("</w:p>");
        }
    }

    fn build_rpr(&self, st: &RunStyle) -> RPr {
        let mut rpr = RPr {
            bold: st.bold,
            italic: st.italic,
            strike: st.strike,
            color: Some(rgb_hex(st.color)),
            sz: Some(pt_to_half_pt(st.size_pt)),
            u: st.underline.then_some("single"),
            ..Default::default()
        };
        if st.code {
            let m = self.word_fonts.mono.clone();
            rpr.fonts = Some((m.clone(), m.clone(), m));
            rpr.shd_fill = Some(rgb_hex(self.style.code_bg));
        }
        rpr
    }

    fn build_footnotes_part(&mut self) -> String {
        let mut out = String::with_capacity(2048);
        out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
        out.push_str(
            "\n<w:footnotes xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\" xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\">",
        );
        out.push_str("<w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr><w:r><w:separator/></w:r></w:p></w:footnote>");
        out.push_str("<w:footnote w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>");

        let order = self.emitted_footnotes.clone();
        for def_idx in order {
            let fdef = &self.doc.footnotes[def_idx];
            let Some(&fn_num) = self.footnote_ids.get(&fdef.id) else {
                continue;
            };
            self.footnotes_xml.clear();
            let fn_env = BlockEnv {
                in_footnote: true,
                ..Default::default()
            };
            if fdef.blocks.is_empty() {
                let ppr = PPr {
                    p_style: Some("FootnoteText".into()),
                    ..Default::default()
                };
                self.footnotes_xml.push_str("<w:p>");
                ppr.write_xml(&mut self.footnotes_xml);
                self.footnotes_xml.push_str(
                    "<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteRef/></w:r></w:p>",
                );
            } else {
                for (b_idx, b) in fdef.blocks.iter().enumerate() {
                    if b_idx == 0
                        && let BlockKind::Paragraph(inlines) = &b.kind
                    {
                        let ppr = PPr {
                            p_style: Some("FootnoteText".into()),
                            ..Default::default()
                        };
                        self.footnotes_xml.push_str("<w:p>");
                        ppr.write_xml(&mut self.footnotes_xml);
                        self.footnotes_xml.push_str(
                            "<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space=\"preserve\"> </w:t></w:r>",
                        );
                        let rstyle = self.default_run_style(true);
                        self.emit_inlines(inlines, rstyle, RelScope::Footnotes, self.printable_w_pt);
                        self.footnotes_xml.push_str("</w:p>");
                    } else {
                        if b_idx == 0 {
                            let ppr = PPr {
                                p_style: Some("FootnoteText".into()),
                                ..Default::default()
                            };
                            self.footnotes_xml.push_str("<w:p>");
                            ppr.write_xml(&mut self.footnotes_xml);
                            self.footnotes_xml.push_str(
                                "<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteRef/></w:r></w:p>",
                            );
                        }
                        self.emit_block(b, &fn_env);
                    }
                }
            }
            let _ = write!(out, "<w:footnote w:id=\"{fn_num}\">{}</w:footnote>", self.footnotes_xml);
        }
        out.push_str("</w:footnotes>");
        out
    }
}

fn compute_table_col_widths(
    col_count: usize,
    total_twips: i32,
    header: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
) -> Vec<i32> {
    let mut max_chars = vec![6usize; col_count];
    for (idx, cell) in header.iter().enumerate().take(col_count) {
        max_chars[idx] = max_chars[idx].max(plain_text(cell).chars().count());
    }
    for row in rows {
        for (idx, cell) in row.iter().enumerate().take(col_count) {
            max_chars[idx] = max_chars[idx].max(plain_text(cell).chars().count());
        }
    }
    let weights: Vec<f32> = max_chars.iter().map(|&c| (c as f32).clamp(6.0, 48.0)).collect();
    let sum: f32 = weights.iter().sum();
    let mut widths: Vec<i32> = weights
        .iter()
        .map(|w| ((w / sum) * total_twips as f32).round() as i32)
        .collect();
    let min_w = (total_twips / (col_count as i32 * 2)).max(480);
    for w in &mut widths {
        if *w < min_w {
            *w = min_w;
        }
    }
    let cur_sum: i32 = widths.iter().sum();
    if let Some(last) = widths.last_mut() {
        *last = (*last + (total_twips - cur_sum)).max(360);
    }
    widths
}

fn build_heading_bookmarks(doc: &Document) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut used = std::collections::BTreeSet::new();
    for h in &doc.headings {
        let base = sanitize_bookmark_name(&h.slug);
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        while !used.insert(candidate.clone()) {
            let tag = format!("_{suffix}");
            let max_base = 40usize.saturating_sub(tag.len());
            let prefix: String = base.chars().take(max_base).collect();
            candidate = format!("{prefix}{tag}");
            suffix += 1;
        }
        map.insert(h.slug.clone(), candidate);
    }
    map
}

fn sanitize_bookmark_name(slug: &str) -> String {
    let mut out = String::from("h_");
    for ch in slug.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if ch == '-' {
            out.push('_');
        }
        if out.len() >= 40 {
            break;
        }
    }
    out
}

fn build_footnote_id_map(doc: &Document) -> BTreeMap<String, i32> {
    let mut map = BTreeMap::new();
    for (idx, f) in doc.footnotes.iter().enumerate() {
        map.insert(f.id.clone(), (idx + 1) as i32);
    }
    map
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

fn is_safe_external_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
}

fn sanitize_svg_for_docx(raw: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(raw);
    if text.contains("xmlns=\"http://www.w3.org/2000/svg\"") {
        raw.to_vec()
    } else if let Some(idx) = text.find("<svg") {
        let mut out = String::with_capacity(text.len() + 48);
        out.push_str(&text[..idx + 4]);
        out.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
        out.push_str(&text[idx + 4..]);
        out.into_bytes()
    } else {
        raw.to_vec()
    }
}

fn strip_html_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdawn_ast::parse;
    use markdawn_style::DocumentStyle;
    use std::collections::BTreeMap;

    struct MapMedia(BTreeMap<String, Vec<u8>>);
    impl MediaResolver for MapMedia {
        fn resolve_bytes(&self, path: &str) -> Option<Vec<u8>> {
            self.0.get(path).cloned()
        }
    }

    fn minimal_1x1_png() -> Vec<u8> {
        let scene = markdawn_layout::VectorScene {
            width: 4.0,
            height: 4.0,
            ops: vec![],
        };
        render_vector_scene_png(&scene, 4.0, 4.0, Rgba::rgb(255, 0, 0), &FontSet::standard_sans(), 72)
            .unwrap()
    }

    /// Lightweight XML parser + ECMA-376 element-order validator for test assertions.
    fn assert_valid_xml_and_ooxml_order(name: &str, bytes: &[u8]) {
        let s = std::str::from_utf8(bytes).unwrap_or_else(|e| panic!("{name}: invalid UTF-8: {e}"));
        let mut stack: Vec<String> = Vec::new();
        let b = s.as_bytes();
        let mut i = 0usize;
        while i < b.len() {
            if b[i] == b'<' {
                if s[i..].starts_with("<?") {
                    let end = s[i..].find("?>").unwrap_or_else(|| panic!("{name}: unclosed PI"));
                    i += end + 2;
                    continue;
                }
                if s[i..].starts_with("<!--") {
                    let end = s[i..].find("-->").unwrap_or_else(|| panic!("{name}: unclosed comment"));
                    i += end + 3;
                    continue;
                }
                let close = find_tag_end(&s[i..]).unwrap_or_else(|| panic!("{name}: unclosed tag at {i}"));
                let tag_body = &s[i + 1..i + close];
                if let Some(closing) = tag_body.strip_prefix('/') {
                    let tname = closing.trim();
                    let top = stack.pop().unwrap_or_else(|| panic!("{name}: unexpected </{tname}>"));
                    assert_eq!(top, tname, "{name}: mismatched closing tag </{tname}> vs <{top}>");
                } else {
                    let self_closing = tag_body.ends_with('/');
                    let tname = tag_body
                        .trim_end_matches('/')
                        .split_whitespace()
                        .next()
                        .unwrap_or("");
                    assert!(!tname.is_empty(), "{name}: empty tag");
                    if !self_closing {
                        stack.push(tname.to_string());
                    }
                }
                i += close + 1;
            } else {
                assert!(b[i] != b'>', "{name}: stray '>' in text at {i}");
                if b[i] == b'&' {
                    let semi = s[i..].find(';').unwrap_or_else(|| panic!("{name}: unescaped '&' at {i}"));
                    let ent = &s[i + 1..i + semi];
                    assert!(
                        matches!(ent, "amp" | "lt" | "gt" | "quot" | "apos")
                            || ent.starts_with('#'),
                        "{name}: unknown XML entity &{ent};"
                    );
                }
                i += s[i..].chars().next().unwrap().len_utf8();
            }
        }
        assert!(stack.is_empty(), "{name}: unclosed tags: {stack:?}");

        if name == "word/document.xml" {
            // Verify w:sectPr is the final child of w:body
            let body_end = s.rfind("</w:body>").expect("missing </w:body>");
            let sect_end = s.rfind("</w:sectPr>").expect("missing </w:sectPr>");
            assert_eq!(sect_end + "</w:sectPr>".len(), body_end, "w:sectPr must be last child in w:body");
            assert_child_order(s, "<w:pPr>", "</w:pPr>", &[
                "w:pStyle", "w:keepNext", "w:keepLines", "w:pageBreakBefore", "w:widowControl",
                "w:numPr", "w:pBdr", "w:shd", "w:tabs", "w:spacing", "w:ind", "w:jc", "w:outlineLvl", "w:rPr",
            ]);
            assert_child_order(s, "<w:tblPr>", "</w:tblPr>", &[
                "w:tblW", "w:jc", "w:tblInd", "w:tblBorders", "w:shd", "w:tblLayout", "w:tblCellMar",
            ]);
            assert_child_order(s, "<w:trPr>", "</w:trPr>", &["w:cantSplit", "w:tblHeader"]);
            assert_child_order(s, "<w:tcPr>", "</w:tcPr>", &[
                "w:tcW", "w:tcBorders", "w:shd", "w:tcMar", "w:vAlign",
            ]);
            assert_child_order(s, "<w:sectPr>", "</w:sectPr>", &[
                "w:headerReference", "w:footerReference", "w:footnotePr", "w:pgSz", "w:pgMar",
                "w:cols", "w:titlePg", "w:docGrid",
            ]);
        }
        if name == "word/settings.xml" {
            assert_child_order(s, "<w:settings", "</w:settings>", &[
                "w:zoom", "w:displayBackgroundShape", "w:defaultTabStop", "w:characterSpacingControl",
                "w:updateFields", "w:footnotePr", "w:compat", "m:mathPr", "w:themeFontLang",
            ]);
        }
    }

    fn find_tag_end(s: &str) -> Option<usize> {
        let mut quote: Option<u8> = None;
        for (idx, &byte) in s.as_bytes().iter().enumerate() {
            match quote {
                Some(q) if byte == q => quote = None,
                Some(_) => {}
                None if byte == b'"' || byte == b'\'' => quote = Some(byte),
                None if byte == b'>' => return Some(idx),
                None => {}
            }
        }
        None
    }

    fn assert_child_order(xml: &str, start_pat: &str, end_pat: &str, order: &[&str]) {
        let mut cursor = 0usize;
        while let Some(rel_start) = xml[cursor..].find(start_pat) {
            let abs_start = cursor + rel_start;
            let open_end = xml[abs_start..].find('>').unwrap() + abs_start + 1;
            let rel_end = xml[open_end..].find(end_pat).unwrap();
            let inner = &xml[open_end..open_end + rel_end];
            let mut last_rank = 0usize;
            let mut pos = 0usize;
            let mut depth = 0usize;
            while pos < inner.len() {
                if inner.as_bytes()[pos] == b'<' {
                    let close = find_tag_end(&inner[pos..]).unwrap();
                    let body = &inner[pos + 1..pos + close];
                    if body.starts_with('/') {
                        depth = depth.saturating_sub(1);
                    } else {
                        let tname = body.trim_end_matches('/').split_whitespace().next().unwrap();
                        if depth == 0 {
                            let rank = order
                                .iter()
                                .position(|&o| o == tname)
                                .unwrap_or_else(|| panic!("Unexpected child <{tname}> in {start_pat}"));
                            assert!(
                                rank >= last_rank,
                                "Out-of-order <{tname}> (rank {rank} < {last_rank}) inside {start_pat}: {inner}"
                            );
                            last_rank = rank;
                        }
                        if !body.ends_with('/') {
                            depth += 1;
                        }
                    }
                    pos += close + 1;
                } else {
                    pos += 1;
                }
            }
            cursor = open_end + rel_end + end_pat.len();
        }
    }

    #[test]
    fn generates_full_featured_ooxml_package_with_valid_schema_and_rels() {
        let md = concat!(
            "---\n",
            "title: Engineering Report\n",
            "author: Ada Lovelace\n",
            "date: 2026-12-13\n",
            "toc: true\n",
            "number_headings: true\n",
            "---\n\n",
            "# Overview\n\n",
            "See [Section 2](#math--diagrams) and [Example](https://example.com)[^n1].\n\n",
            "Inline math $E = mc^2$ and $\\alpha_1 + \\beta^2$.\n\n",
            "> [!WARNING]\n> Check bounds before indexing.\n\n",
            "- [x] Done item\n- [ ] Pending item\n  1. Nested step\n  2. Next step\n\n",
            "5. Ordered list starting at 5\n6. Sixth item\n\n",
            "## Math & Diagrams\n\n",
            "$$\\sum_{i=1}^{n} \\frac{\\sqrt{x_i}}{2} = \\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}$$\n\n",
            "```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n\n",
            "```mermaid\nflowchart LR\n  A[Input] --> B[Output]\n```\n\n",
            "| Col A | Col B |\n| :--- | ---: |\n| Left | 42 |\n\n",
            "![Logo](logo.svg) and ![Dot](dot.png)\n\n",
            "[^n1]: Footnote with [link](https://rust-lang.org).\n",
        );

        let doc = parse(md);
        let mut style = DocumentStyle::preset("technical-spec");
        style.cover_page = true;
        style.watermark = Some("CONFIDENTIAL".into());
        let fonts = FontSet::standard_sans();
        let vars = TemplateVars {
            title: "Engineering Report".into(),
            author: "Ada Lovelace".into(),
            date: "2026-12-13".into(),
            filename: "report.md".into(),
            page: 1,
            pages: 1,
        };
        let mut media_map = BTreeMap::new();
        media_map.insert("dot.png".to_string(), minimal_1x1_png());
        media_map.insert(
            "logo.svg".to_string(),
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><circle cx="12" cy="12" r="10" fill="#2563eb"/></svg>"##.to_vec(),
        );
        let resolver = MapMedia(media_map);

        let bytes = render_docx(&doc, &style, &fonts, &vars, &resolver).unwrap();
        let entries = crate::zip::read_zip_entries(&bytes).expect("ZIP must decompress cleanly");

        for req in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/document.xml",
            "word/_rels/document.xml.rels",
            "word/styles.xml",
            "word/settings.xml",
            "word/numbering.xml",
            "word/theme/theme1.xml",
            "word/footnotes.xml",
            "word/_rels/footnotes.xml.rels",
            "word/header1.xml",
            "word/footer1.xml",
            "docProps/core.xml",
            "docProps/app.xml",
        ] {
            assert!(entries.contains_key(req), "Missing required part: {req}");
        }

        for (name, data) in &entries {
            if name.ends_with(".xml") || name.ends_with(".rels") {
                assert_valid_xml_and_ooxml_order(name, data);
            }
        }

        let doc_xml = std::str::from_utf8(&entries["word/document.xml"]).unwrap();
        assert!(doc_xml.contains("<m:oMathPara>"));
        assert!(doc_xml.contains("<m:f>"));
        assert!(doc_xml.contains("<m:rad>"));
        assert!(doc_xml.contains("<m:nary>"));
        assert!(doc_xml.contains("<m:m>"));
        assert!(doc_xml.contains("<asvg:svgBlip"));
        assert!(doc_xml.contains("Table of Contents"));
        assert!(doc_xml.contains("<w:footnoteReference w:id=\"1\"/>"));
        assert!(doc_xml.contains("<w:tblHeader/>"));

        let num_xml = std::str::from_utf8(&entries["word/numbering.xml"]).unwrap();
        assert!(num_xml.contains("<w:startOverride w:val=\"5\"/>"));

        let hdr_xml = std::str::from_utf8(&entries["word/header1.xml"]).unwrap();
        assert!(hdr_xml.contains("CONFIDENTIAL"));
        let ftr_xml = std::str::from_utf8(&entries["word/footer1.xml"]).unwrap();
        assert!(ftr_xml.contains("PAGE"));
        assert!(ftr_xml.contains("NUMPAGES"));

        let doc_rels = std::str::from_utf8(&entries["word/_rels/document.xml.rels"]).unwrap();
        assert_all_rids_resolve(doc_xml, doc_rels, &entries);
        let fn_xml = std::str::from_utf8(&entries["word/footnotes.xml"]).unwrap();
        let fn_rels = std::str::from_utf8(&entries["word/_rels/footnotes.xml.rels"]).unwrap();
        assert_all_rids_resolve(fn_xml, fn_rels, &entries);
    }

    fn assert_all_rids_resolve(
        part_xml: &str,
        rels_xml: &str,
        entries: &std::collections::BTreeMap<String, Vec<u8>>,
    ) {
        for attr in ["r:id=\"", "r:embed=\""] {
            let mut cursor = 0usize;
            while let Some(pos) = part_xml[cursor..].find(attr) {
                let start = cursor + pos + attr.len();
                let end = part_xml[start..].find('"').unwrap() + start;
                let rid = &part_xml[start..end];
                let needle = format!("Id=\"{rid}\"");
                let rel_pos = rels_xml.find(&needle).unwrap_or_else(|| {
                    panic!("Missing relationship {rid} in rels")
                });
                let rel_end = rels_xml[rel_pos..].find("/>").unwrap() + rel_pos;
                let rel_tag = &rels_xml[rel_pos..rel_end];
                if !rel_tag.contains("TargetMode=\"External\"") {
                    let t_start = rel_tag.find("Target=\"").unwrap() + "Target=\"".len();
                    let t_end = rel_tag[t_start..].find('"').unwrap() + t_start;
                    let target = &rel_tag[t_start..t_end];
                    let zip_key = format!("word/{target}");
                    assert!(entries.contains_key(&zip_key), "Missing target part {zip_key} for {rid}");
                }
                cursor = end + 1;
            }
        }
    }

    #[test]
    fn dark_preset_enables_background_and_display_background_shape() {
        let doc = parse("# Dark Mode\n\nParagraph text.\n");
        let style = DocumentStyle::preset("github-dark");
        let bytes = render_docx(
            &doc,
            &style,
            &FontSet::standard_sans(),
            &TemplateVars::default(),
            &NoopMediaResolver,
        )
        .unwrap();
        let entries = crate::zip::read_zip_entries(&bytes).unwrap();
        let doc_xml = std::str::from_utf8(&entries["word/document.xml"]).unwrap();
        let settings_xml = std::str::from_utf8(&entries["word/settings.xml"]).unwrap();
        assert_valid_xml_and_ooxml_order("word/document.xml", doc_xml.as_bytes());
        assert_valid_xml_and_ooxml_order("word/settings.xml", settings_xml.as_bytes());
        assert!(doc_xml.contains("<w:background w:color=\"0D1117\"/>"));
        assert!(settings_xml.contains("<w:displayBackgroundShape/>"));
    }

    #[test]
    fn handles_callouts_line_numbers_complex_omml_inline_svg_and_fallbacks() {
        let md = concat!(
            "# Edge Cases\n\n",
            "> [!NOTE]\n> Note body\n\n",
            "> [!TIP]\n> Tip body\n\n",
            "> [!IMPORTANT]\n> Important body\n\n",
            "> [!CAUTION]\n> Caution body\n\n",
            "```python\ndef f(x):\n    return x + 1\n```\n\n",
            "$$\\lim_{x \\to 0} \\frac{\\sin x}{x} = \\sqrt[3]{\\binom{4}{2}} + \\begin{cases} \\hat{y} & x \\ge 0 \\\\ \\overline{AB} & x < 0 \\end{cases}$$",
            "\n\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"20\"><rect width=\"40\" height=\"20\" fill=\"#10b981\"/></svg>\n\n",
            "<!-- hidden html comment -->\n\n",
            "![Missing](nope.png)\n\n",
            "---\n"
        );
        let doc = parse(md);
        let mut style = DocumentStyle::preset("academic-serif");
        style.code_line_numbers = true;
        let bytes = render_docx(
            &doc,
            &style,
            &FontSet::standard_sans(),
            &TemplateVars::default(),
            &NoopMediaResolver,
        )
        .unwrap();
        let entries = crate::zip::read_zip_entries(&bytes).unwrap();
        for (name, data) in &entries {
            if name.ends_with(".xml") || name.ends_with(".rels") {
                assert_valid_xml_and_ooxml_order(name, data);
            }
        }
        let doc_xml = std::str::from_utf8(&entries["word/document.xml"]).unwrap();
        assert!(doc_xml.contains("<m:limLow>"));
        assert!(doc_xml.contains("<m:acc>"));
        assert!(doc_xml.contains("<m:bar>"));
        assert!(doc_xml.contains("1 | "));
        assert!(doc_xml.contains("[Image: Missing]"));
        assert!(!doc_xml.contains("hidden html comment"));
        assert!(doc_xml.contains("<asvg:svgBlip"));
    }

    fn extract_paragraphs_containing<'a>(doc_xml: &'a str, needle: &str) -> Vec<&'a str> {
        let mut hits = Vec::new();
        let mut cursor = 0usize;
        while let Some(rel) = doc_xml[cursor..].find("<w:p>") {
            let start = cursor + rel;
            let end = doc_xml[start..].find("</w:p>").unwrap() + start + "</w:p>".len();
            let para = &doc_xml[start..end];
            if para.contains(needle) {
                hits.push(para);
            }
            cursor = end;
        }
        hits
    }

    #[test]
    fn preserves_list_numbering_when_item_starts_with_non_paragraph_block() {
        let md = concat!(
            "1. ### Install\n\n",
            "   Run the setup.\n\n",
            "2. ### Verify\n\n",
            "   Check the version.\n\n",
            "3. ```rust\n",
            "   let ok = true;\n",
            "   ```\n\n",
            "4. > Quoted step\n",
            "   >\n",
            "   > Quoted continuation\n\n",
            "5. <!-- leading comment -->\n\n",
            "   ### After Comment\n\n",
            "6. | ColA | ColB |\n",
            "   | --- | --- |\n",
            "   | Cell1 | Cell2 |\n\n",
            "- [ ] ### Task Heading\n"
        );
        let doc = parse(md);
        let style = DocumentStyle::preset("github-light");
        let bytes = render_docx(
            &doc,
            &style,
            &FontSet::standard_sans(),
            &TemplateVars::default(),
            &NoopMediaResolver,
        )
        .unwrap();
        let entries = crate::zip::read_zip_entries(&bytes).unwrap();
        for (name, data) in &entries {
            if name.ends_with(".xml") || name.ends_with(".rels") {
                assert_valid_xml_and_ooxml_order(name, data);
            }
        }
        let doc_xml = std::str::from_utf8(&entries["word/document.xml"]).unwrap();

        // Steps 1 & 2 keep Heading3 style AND attach w:numPr, while continuation paragraphs stay unnumbered.
        let install_p = extract_paragraphs_containing(doc_xml, "Install");
        assert_eq!(install_p.len(), 1);
        assert!(install_p[0].contains("<w:pStyle w:val=\"Heading3\"/>"));
        assert!(install_p[0].contains("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/></w:numPr>"));
        assert!(!install_p[0].contains("<w:ind "), "Heading list item should inherit numbering.xml hanging indent");

        let setup_p = extract_paragraphs_containing(doc_xml, "Run the setup.");
        assert_eq!(setup_p.len(), 1);
        assert!(!setup_p[0].contains("<w:numPr>"));
        assert!(setup_p[0].contains("<w:ind w:left=\"360\"/>"));

        let verify_p = extract_paragraphs_containing(doc_xml, "Verify");
        assert_eq!(verify_p.len(), 1);
        assert!(verify_p[0].contains("<w:pStyle w:val=\"Heading3\"/>"));
        assert!(verify_p[0].contains("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/></w:numPr>"));

        let check_p = extract_paragraphs_containing(doc_xml, "Check the version.");
        assert_eq!(check_p.len(), 1);
        assert!(!check_p[0].contains("<w:numPr>"));
        assert!(check_p[0].contains("<w:ind w:left=\"360\"/>"));

        // Step 3 (code block first) & Step 4 (blockquote first) attach w:numPr to their first paragraph.
        let code_p = extract_paragraphs_containing(doc_xml, "let");
        assert_eq!(code_p.len(), 1);
        assert!(code_p[0].contains("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/></w:numPr>"));

        let quote_first = extract_paragraphs_containing(doc_xml, "Quoted step");
        assert_eq!(quote_first.len(), 1);
        assert!(quote_first[0].contains("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/></w:numPr>"));
        let quote_cont = extract_paragraphs_containing(doc_xml, "Quoted continuation");
        assert_eq!(quote_cont.len(), 1);
        assert!(!quote_cont[0].contains("<w:numPr>"));

        // Step 5 (HTML comment emits no paragraph) still numbers the subsequent Heading3.
        let after_comment = extract_paragraphs_containing(doc_xml, "After Comment");
        assert_eq!(after_comment.len(), 1);
        assert!(after_comment[0].contains("<w:pStyle w:val=\"Heading3\"/>"));
        assert!(after_comment[0].contains("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/></w:numPr>"));

        // Step 6 (table first) emits a numbered paragraph before the table and does NOT put w:numPr inside table cells.
        let cell_p = extract_paragraphs_containing(doc_xml, "ColA");
        assert_eq!(cell_p.len(), 1);
        assert!(!cell_p[0].contains("<w:numPr>"));
        assert_eq!(
            doc_xml.matches("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/></w:numPr>").count(),
            6
        );

        // Task list item starting with a heading preserves task glyph, Heading3 style, and bullet numbering (numId=1).
        let task_h = extract_paragraphs_containing(doc_xml, "Task Heading");
        assert_eq!(task_h.len(), 1);
        assert!(task_h[0].contains("<w:pStyle w:val=\"Heading3\"/>"));
        assert!(task_h[0].contains("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>"));
        assert!(task_h[0].contains("\u{2610}"));
    }
}
