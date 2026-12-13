use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Cursor;

use markdawn_font::{FontFace, FontRole, FontSet};
use markdawn_layout::{
    DrawOp, EmbeddedImage, FillRule, GradientStop, ImagePayload, LineCap, LineJoin, LinkTarget,
    PageDocument, Paint, PathCmd,
};
use miniz_oxide::deflate::compress_to_vec_zlib;

#[derive(Clone)]
struct PdfObj {
    body: Vec<u8>,
}

struct PdfBuilder {
    objects: Vec<PdfObj>,
}

impl PdfBuilder {
    fn new() -> Self {
        Self {
            objects: Vec::new(),
        }
    }

    fn alloc(&mut self) -> usize {
        self.objects.push(PdfObj { body: Vec::new() });
        self.objects.len()
    }

    fn set(&mut self, id: usize, body: Vec<u8>) {
        self.objects[id - 1].body = body;
    }

    fn add(&mut self, body: Vec<u8>) -> usize {
        let id = self.alloc();
        self.set(id, body);
        id
    }

    fn finish(self, root_id: usize, info_id: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 * 1024);
        out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

        let mut offsets = Vec::with_capacity(self.objects.len() + 1);
        offsets.push(0usize);

        for (idx, obj) in self.objects.iter().enumerate() {
            offsets.push(out.len());
            let id = idx + 1;
            let _ = write!(out_fmt(&mut out), "{id} 0 obj\n");
            out.extend_from_slice(&obj.body);
            if !out.ends_with(b"\n") {
                out.push(b'\n');
            }
            out.extend_from_slice(b"endobj\n");
        }

        let xref_offset = out.len();
        let total = self.objects.len() + 1;
        let _ = writeln!(out_fmt(&mut out), "xref\n0 {total}\n0000000000 65535 f ");
        for &off in &offsets[1..] {
            let _ = writeln!(out_fmt(&mut out), "{off:010} 00000 n ");
        }
        let _ = write!(
            out_fmt(&mut out),
            "trailer\n<< /Size {total} /Root {root_id} 0 R /Info {info_id} 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
        );
        out
    }
}

struct ByteFmt<'a>(&'a mut Vec<u8>);

impl std::fmt::Write for ByteFmt<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

fn out_fmt(v: &mut Vec<u8>) -> ByteFmt<'_> {
    ByteFmt(v)
}

#[derive(Clone)]
enum PdfFontSlot {
    Standard { obj_id: usize, res_name: String },
    TrueType { obj_id: usize, res_name: String, role: FontRole },
}

pub fn render_pdf(doc: &PageDocument, fonts: &FontSet) -> Result<Vec<u8>, String> {
    let mut pdf = PdfBuilder::new();
    let catalog_id = pdf.alloc();
    let pages_id = pdf.alloc();

    let info_id = pdf.add(
        format!(
            "<< /Title ({}) /Author ({}) /Producer (Markdawn PDF Engine) >>",
            escape_pdf_literal(&doc.title),
            escape_pdf_literal(&doc.author)
        )
        .into_bytes(),
    );

    // Collect used characters per FontRole for clean TrueType CID width & ToUnicode embedding
    let mut used_chars: BTreeMap<FontRole, BTreeSet<char>> = BTreeMap::new();
    for page in &doc.pages {
        for op in &page.ops {
            match op {
                DrawOp::Text { text, role, .. } | DrawOp::VectorText { text, role, .. } => {
                    used_chars
                        .entry(*role)
                        .or_default()
                        .extend(text.chars());
                }
                _ => {}
            }
        }
    }

    let mut font_slots: BTreeMap<FontRole, PdfFontSlot> = BTreeMap::new();
    for (idx, role) in [
        FontRole::Regular,
        FontRole::Bold,
        FontRole::Italic,
        FontRole::BoldItalic,
        FontRole::Mono,
        FontRole::MonoBold,
    ]
        .into_iter()
        .enumerate()
        {
            if !used_chars.contains_key(&role) && role != FontRole::Regular {
                continue;
            }
            let res_name = format!("F{}", idx + 1);
            let slot = match fonts.face(role) {
                FontFace::Standard(sf) => {
                    let obj_id = pdf.add(
                        format!(
                            "<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding >>",
                            sf.pdf_name()
                        )
                        .into_bytes(),
                    );
                    PdfFontSlot::Standard { obj_id, res_name }
                }
                FontFace::TrueType(ttf) => {
                    let chars = used_chars.get(&role).cloned().unwrap_or_default();
                    let obj_id = embed_truetype_font(&mut pdf, ttf, &chars);
                    PdfFontSlot::TrueType {
                        obj_id,
                        res_name,
                        role,
                    }
                }
            };
            font_slots.insert(role, slot);
        }

    // ExtGState for translucent fills/strokes/watermarks (keyed by (fill_alpha, stroke_alpha))
    let mut alpha_states: BTreeMap<(u8, u8), usize> = BTreeMap::new();
    let mut reg_alpha = |pdf: &mut PdfBuilder, fa: u8, sa: u8| {
        if (fa < 255 || sa < 255) && !alpha_states.contains_key(&(fa, sa)) {
            let ca = f32::from(fa) / 255.0;
            let cap = f32::from(sa) / 255.0;
            let gs_id = pdf.add(
                format!("<< /Type /ExtGState /ca {ca:.3} /CA {cap:.3} >>").into_bytes(),
            );
            alpha_states.insert((fa, sa), gs_id);
        }
    };
    for page in &doc.pages {
        for op in &page.ops {
            match op {
                DrawOp::FillRect { color, .. } => reg_alpha(&mut pdf, color.a, 255),
                DrawOp::StrokeRect { color, .. } | DrawOp::Line { color, .. } => {
                    reg_alpha(&mut pdf, 255, color.a);
                }
                DrawOp::Text { color, .. } | DrawOp::VectorText { color, .. } => {
                    reg_alpha(&mut pdf, color.a, color.a);
                }
                DrawOp::Path { fill, stroke, .. } => {
                    let fa = fill
                        .as_ref()
                        .map(|f| f.paint.primary_rgba().a)
                        .unwrap_or(255);
                    let sa = stroke
                        .as_ref()
                        .map(|s| s.paint.primary_rgba().a)
                        .unwrap_or(255);
                    reg_alpha(&mut pdf, fa, sa);
                }
                DrawOp::Image { .. } | DrawOp::PushClip { .. } | DrawOp::PopClip => {}
            }
        }
    }

    if !alpha_states.is_empty() && !alpha_states.contains_key(&(255, 255)) {
        let gs_id = pdf.add(b"<< /Type /ExtGState /ca 1.000 /CA 1.000 >>".to_vec());
        alpha_states.insert((255, 255), gs_id);
    }

    // Embed images as PDF XObjects (SVG images are already expanded into vector DrawOps)
    let mut image_obj_ids = Vec::with_capacity(doc.images.len());
    for img in &doc.images {
        if matches!(img.payload, ImagePayload::Svg(_)) {
            image_obj_ids.push(0);
        } else {
            image_obj_ids.push(embed_image_xobject(&mut pdf, img)?);
        }
    }

    // Pre-allocate Page object IDs so Link annotations and Outlines can reference pages
    let page_obj_ids: Vec<usize> = (0..doc.pages.len()).map(|_| pdf.alloc()).collect();

    // Font dictionary snippet shared per page
    let mut fonts_dict = String::from("<< ");
    for slot in font_slots.values() {
        let (name, id) = match slot {
            PdfFontSlot::Standard { obj_id, res_name }
                | PdfFontSlot::TrueType { obj_id, res_name, .. } => (res_name, *obj_id),
        };
        let _ = write!(fonts_dict, "/{name} {id} 0 R ");
    }
    fonts_dict.push_str(">>");

    let mut gs_dict = String::from("<< ");
    for (&(fa, sa), &gs_id) in &alpha_states {
        let _ = write!(gs_dict, "/GS_{fa}_{sa} {gs_id} 0 R ");
    }
    gs_dict.push_str(">>");

    for (p_idx, page) in doc.pages.iter().enumerate() {
        let mut stream = String::with_capacity(8192);
        let h = page.height_pt;
        let mut used_imgs = BTreeSet::new();
        let mut page_shadings: Vec<(String, usize)> = Vec::new();
        let mut cur_alpha = (255u8, 255u8);
        let mut alpha_stack: Vec<(u8, u8)> = Vec::new();

        for op in &page.ops {
            match op {
                DrawOp::FillRect { rect, radius, color } => {
                    sync_alpha(&mut stream, &mut cur_alpha, (color.a, 255));
                    let [r, g, b] = color.to_pdf_rgb();
                    let ry = h - rect.y - rect.h;
                    let _ = write!(stream, "{r:.4} {g:.4} {b:.4} rg ");
                    write_rounded_rect_path(&mut stream, rect.x, ry, rect.w, rect.h, *radius);
                    let _ = writeln!(stream, " f");
                }
                DrawOp::StrokeRect {
                    rect,
                    radius,
                    width,
                    color,
                } => {
                    sync_alpha(&mut stream, &mut cur_alpha, (255, color.a));
                    let [r, g, b] = color.to_pdf_rgb();
                    let ry = h - rect.y - rect.h;
                    let _ = write!(stream, "{width:.2} w {r:.4} {g:.4} {b:.4} RG ");
                    write_rounded_rect_path(&mut stream, rect.x, ry, rect.w, rect.h, *radius);
                    let _ = writeln!(stream, " S");
                }
                DrawOp::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    width,
                    color,
                } => {
                    sync_alpha(&mut stream, &mut cur_alpha, (255, color.a));
                    let [r, g, b] = color.to_pdf_rgb();
                    let py1 = h - y1;
                    let py2 = h - y2;
                    let _ = writeln!(
                        stream,
                        "{width:.2} w {r:.4} {g:.4} {b:.4} RG {x1:.2} {py1:.2} m {x2:.2} {py2:.2} l S"
                    );
                }
                DrawOp::Text {
                    x,
                    baseline_y,
                    text,
                    role,
                    size_pt,
                    color,
                } => {
                    if text.is_empty() {
                        continue;
                    }
                    sync_alpha(&mut stream, &mut cur_alpha, (color.a, color.a));
                    let py = h - baseline_y;
                    emit_pdf_text(
                        &mut stream,
                        &font_slots,
                        fonts,
                        *role,
                        *size_pt,
                        *color,
                        [1.0, 0.0, 0.0, 1.0],
                        *x,
                        py,
                        text,
                    );
                }
                DrawOp::VectorText {
                    x,
                    baseline_y,
                    linear,
                    text,
                    role,
                    size_pt,
                    color,
                    underline,
                    line_through,
                } => {
                    if text.is_empty() {
                        continue;
                    }
                    sync_alpha(&mut stream, &mut cur_alpha, (color.a, color.a));
                    let py = h - baseline_y;
                    let tm = [linear[0], -linear[1], -linear[2], linear[3]];
                    emit_pdf_text(
                        &mut stream,
                        &font_slots,
                        fonts,
                        *role,
                        *size_pt,
                        *color,
                        tm,
                        *x,
                        py,
                        text,
                    );
                    if *underline || *line_through {
                        let w = fonts.face(*role).measure_text_pt(text, *size_pt);
                        let [r, g, b] = color.to_pdf_rgb();
                        let lw = (size_pt * 0.07).max(0.5);
                        if *underline {
                            let dy = size_pt * 0.14;
                            let x1 = x + linear[2] * dy;
                            let y1 = baseline_y + linear[3] * dy;
                            let x2 = x1 + linear[0] * w;
                            let y2 = y1 + linear[1] * w;
                            let _ = writeln!(
                                stream,
                                "{lw:.2} w {r:.4} {g:.4} {b:.4} RG {x1:.2} {:.2} m {x2:.2} {:.2} l S",
                                h - y1,
                                h - y2
                            );
                        }
                        if *line_through {
                            let dy = -size_pt * 0.30;
                            let x1 = x + linear[2] * dy;
                            let y1 = baseline_y + linear[3] * dy;
                            let x2 = x1 + linear[0] * w;
                            let y2 = y1 + linear[1] * w;
                            let _ = writeln!(
                                stream,
                                "{lw:.2} w {r:.4} {g:.4} {b:.4} RG {x1:.2} {:.2} m {x2:.2} {:.2} l S",
                                h - y1,
                                h - y2
                            );
                        }
                    }
                }
                DrawOp::Image { rect, image_idx } => {
                    sync_alpha(&mut stream, &mut cur_alpha, (255, 255));
                    used_imgs.insert(*image_idx);
                    let ry = h - rect.y - rect.h;
                    let _ = writeln!(
                        stream,
                        "q {:.2} 0 0 {:.2} {:.2} {ry:.2} cm /Im{} Do Q",
                        rect.w,
                        rect.h,
                        rect.x,
                        image_idx + 1
                    );
                }
                DrawOp::PushClip { cmds, rule } => {
                    alpha_stack.push(cur_alpha);
                    let _ = writeln!(stream, "q");
                    write_pdf_path(&mut stream, cmds, h);
                    match rule {
                        FillRule::NonZero => {
                            let _ = writeln!(stream, "W n");
                        }
                        FillRule::EvenOdd => {
                            let _ = writeln!(stream, "W* n");
                        }
                    }
                }
                DrawOp::PopClip => {
                    let _ = writeln!(stream, "Q");
                    cur_alpha = alpha_stack.pop().unwrap_or((255, 255));
                }
                DrawOp::Path { cmds, fill, stroke } => {
                    if cmds.is_empty() || (fill.is_none() && stroke.is_none()) {
                        continue;
                    }
                    let fa = fill
                        .as_ref()
                        .map(|f| f.paint.primary_rgba().a)
                        .unwrap_or(255);
                    let sa = stroke
                        .as_ref()
                        .map(|s| s.paint.primary_rgba().a)
                        .unwrap_or(255);
                    sync_alpha(&mut stream, &mut cur_alpha, (fa, sa));

                    let has_grad_fill = matches!(
                        fill.as_ref().map(|f| &f.paint),
                        Some(Paint::LinearGradient { .. } | Paint::RadialGradient { .. })
                    );

                    if has_grad_fill {
                        if let Some(f) = fill
                            && let Some(sh_id) = build_pdf_shading(&mut pdf, &f.paint, h)
                        {
                            let sh_name = format!("SH{}", page_shadings.len() + 1);
                            page_shadings.push((sh_name.clone(), sh_id));
                            let _ = writeln!(stream, "q");
                            write_pdf_path(&mut stream, cmds, h);
                            let clip_op = match f.rule {
                                FillRule::NonZero => "W n",
                                FillRule::EvenOdd => "W* n",
                            };
                            let _ = writeln!(stream, "{clip_op} /{sh_name} sh Q");
                        }
                        if let Some(s) = stroke {
                            let _ = writeln!(stream, "q");
                            write_stroke_state(&mut stream, s);
                            write_pdf_path(&mut stream, cmds, h);
                            let _ = writeln!(stream, "S Q");
                        }
                    } else {
                        let _ = writeln!(stream, "q");
                        if let Some(f) = fill {
                            let [r, g, b] = f.paint.primary_rgba().to_pdf_rgb();
                            let _ = write!(stream, "{r:.4} {g:.4} {b:.4} rg ");
                        }
                        if let Some(s) = stroke {
                            write_stroke_state(&mut stream, s);
                        }
                        write_pdf_path(&mut stream, cmds, h);
                        let paint_op = match (fill.as_ref(), stroke.as_ref()) {
                            (Some(f), Some(_)) => match f.rule {
                                FillRule::NonZero => "B",
                                FillRule::EvenOdd => "B*",
                            },
                            (Some(f), None) => match f.rule {
                                FillRule::NonZero => "f",
                                FillRule::EvenOdd => "f*",
                            },
                            (None, Some(_)) => "S",
                            (None, None) => "n",
                        };
                        let _ = writeln!(stream, " {paint_op} Q");
                    }
                }
            }
        }

        let compressed = compress_to_vec_zlib(stream.as_bytes(), 6);
        let mut content_obj = Vec::new();
        let _ = write!(
            out_fmt(&mut content_obj),
            "<< /Length {} /Filter /FlateDecode >>\nstream\n",
            compressed.len()
        );
        content_obj.extend_from_slice(&compressed);
        content_obj.extend_from_slice(b"\nendstream");
        let content_id = pdf.add(content_obj);

        let mut xobj_dict = String::from("<< ");
        for idx in used_imgs {
            let obj_id = image_obj_ids[idx];
            if obj_id != 0 {
                let _ = write!(xobj_dict, "/Im{} {obj_id} 0 R ", idx + 1);
            }
        }
        xobj_dict.push_str(">>");

        let shading_entry = if page_shadings.is_empty() {
            String::new()
        } else {
            let mut s = String::from(" /Shading << ");
            for (name, id) in &page_shadings {
                let _ = write!(s, "/{name} {id} 0 R ");
            }
            s.push_str(">>");
            s
        };

        // Clickable Link Annotations
        let mut annot_ids = Vec::new();
        for link in &page.links {
            let x1 = link.rect.x;
            let y1 = h - link.rect.y - link.rect.h;
            let x2 = link.rect.x + link.rect.w;
            let y2 = h - link.rect.y;
            let action = match &link.target {
                LinkTarget::Url(u) => format!(
                    "/A << /S /URI /URI ({}) >>",
                    escape_pdf_literal(u)
                ),
                LinkTarget::Page { page_idx, y_pt } => {
                    if let Some(&target_page_obj) = page_obj_ids.get(*page_idx) {
                        let target_h = doc.pages[*page_idx].height_pt;
                        let ty = (target_h - y_pt + 16.0).clamp(0.0, target_h);
                        format!("/Dest [{target_page_obj} 0 R /XYZ 0 {ty:.2} null]")
                    } else {
                        continue;
                    }
                }
                LinkTarget::Anchor(_) => continue,
            };
            let annot_id = pdf.add(
                format!(
                    "<< /Type /Annot /Subtype /Link /Rect [{x1:.2} {y1:.2} {x2:.2} {y2:.2}] /Border [0 0 0] {action} >>"
                )
                .into_bytes(),
            );
            annot_ids.push(annot_id);
        }

        let annots_entry = if annot_ids.is_empty() {
            String::new()
        } else {
            let refs: Vec<String> = annot_ids.iter().map(|id| format!("{id} 0 R")).collect();
            format!("/Annots [{}]", refs.join(" "))
        };

        let page_dict = format!(
            "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font {fonts_dict} /ExtGState {gs_dict} /XObject {xobj_dict}{shading_entry} >> /Contents {content_id} 0 R {annots_entry} >>",
            page.width_pt, page.height_pt
        );
        pdf.set(page_obj_ids[p_idx], page_dict.into_bytes());
    }

    let kids: Vec<String> = page_obj_ids.iter().map(|id| format!("{id} 0 R")).collect();
    pdf.set(
        pages_id,
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            page_obj_ids.len(),
            kids.join(" ")
        )
        .into_bytes(),
    );

    // Document PDF Bookmarks (/Outlines) from AST headings
    let outlines_entry = if let Some(outlines_id) = build_outlines(&mut pdf, doc, &page_obj_ids) {
        format!(" /Outlines {outlines_id} 0 R /PageMode /UseOutlines")
    } else {
        String::new()
    };

    pdf.set(
        catalog_id,
        format!("<< /Type /Catalog /Pages {pages_id} 0 R{outlines_entry} >>").into_bytes(),
    );

    Ok(pdf.finish(catalog_id, info_id))
}

fn sync_alpha(stream: &mut String, cur_alpha: &mut (u8, u8), next: (u8, u8)) {
    if *cur_alpha != next {
        let (fa, sa) = next;
        let _ = writeln!(stream, "/GS_{fa}_{sa} gs");
        *cur_alpha = next;
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_pdf_text(
    stream: &mut String,
    font_slots: &BTreeMap<FontRole, PdfFontSlot>,
    fonts: &FontSet,
    role: FontRole,
    size_pt: f32,
    color: markdawn_style::Rgba,
    tm: [f32; 4],
    x: f32,
    py: f32,
    text: &str,
) {
    let [r, g, b] = color.to_pdf_rgb();
    let slot = font_slots
        .get(&role)
        .or_else(|| font_slots.get(&FontRole::Regular))
        .unwrap();

    match slot {
        PdfFontSlot::Standard { res_name, .. } => {
            let encoded = encode_winansi_literal(text);
            let _ = writeln!(
                stream,
                "BT /{res_name} {size_pt:.2} Tf {r:.4} {g:.4} {b:.4} rg {:.4} {:.4} {:.4} {:.4} {x:.2} {py:.2} Tm {encoded} Tj ET",
                tm[0], tm[1], tm[2], tm[3]
            );
        }
        PdfFontSlot::TrueType {
            res_name,
            role: r_id,
            ..
        } => {
            if let FontFace::TrueType(ttf) = fonts.face(*r_id) {
                let mut hex = String::with_capacity(text.len() * 4 + 2);
                hex.push('<');
                for ch in text.chars() {
                    let gid = ttf.glyph_index(ch);
                    let _ = write!(hex, "{gid:04X}");
                }
                hex.push('>');
                let _ = writeln!(
                    stream,
                    "BT /{res_name} {size_pt:.2} Tf {r:.4} {g:.4} {b:.4} rg {:.4} {:.4} {:.4} {:.4} {x:.2} {py:.2} Tm {hex} Tj ET",
                    tm[0], tm[1], tm[2], tm[3]
                );
            }
        }
    }
}

fn write_rounded_rect_path(stream: &mut String, x: f32, ry: f32, w: f32, h: f32, radius: f32) {
    let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.15 {
        let _ = write!(stream, "{x:.2} {ry:.2} {w:.2} {h:.2} re");
        return;
    }
    let k = r * 0.552_284_8;
    let x1 = x + r;
    let x2 = x + w - r;
    let x3 = x + w;
    let y1 = ry + r;
    let y2 = ry + h - r;
    let y3 = ry + h;
    let _ = write!(stream, "{x1:.2} {ry:.2} m {x2:.2} {ry:.2} l ");
    let _ = write!(
        stream,
        "{:.2} {ry:.2} {x3:.2} {:.2} {x3:.2} {y1:.2} c ",
        x2 + k,
        y1 - k
    );
    let _ = write!(
        stream,
        "{x3:.2} {y2:.2} l {x3:.2} {:.2} {:.2} {y3:.2} {x2:.2} {y3:.2} c ",
        y2 + k,
        x2 + k
    );
    let _ = write!(
        stream,
        "{x1:.2} {y3:.2} l {:.2} {y3:.2} {x:.2} {:.2} {x:.2} {y2:.2} c ",
        x1 - k,
        y2 + k
    );
    let _ = write!(
        stream,
        "{x:.2} {y1:.2} l {x:.2} {:.2} {:.2} {ry:.2} {x1:.2} {ry:.2} c h",
        y1 - k,
        x1 - k
    );
}

fn write_stroke_state(stream: &mut String, s: &markdawn_layout::PathStroke) {
    let [r, g, b] = s.paint.primary_rgba().to_pdf_rgb();
    let cap = match s.cap {
        LineCap::Butt => 0,
        LineCap::Round => 1,
        LineCap::Square => 2,
    };
    let join = match s.join {
        LineJoin::Miter => 0,
        LineJoin::Round => 1,
        LineJoin::Bevel => 2,
    };
    let _ = write!(
        stream,
        "{:.2} w {cap} J {join} j {:.2} M {r:.4} {g:.4} {b:.4} RG ",
        s.width,
        s.miter_limit.max(1.0)
    );
    if !s.dash_array.is_empty() {
        stream.push('[');
        for (i, d) in s.dash_array.iter().enumerate() {
            if i > 0 {
                stream.push(' ');
            }
            let _ = write!(stream, "{d:.2}");
        }
        let _ = write!(stream, "] {:.2} d ", s.dash_offset);
    }
}

fn write_pdf_path(stream: &mut String, cmds: &[PathCmd], page_h: f32) {
    let mut cur = (0.0f32, 0.0f32);
    for &cmd in cmds {
        match cmd {
            PathCmd::MoveTo(x, y) => {
                let _ = write!(stream, "{x:.2} {:.2} m ", page_h - y);
                cur = (x, y);
            }
            PathCmd::LineTo(x, y) => {
                let _ = write!(stream, "{x:.2} {:.2} l ", page_h - y);
                cur = (x, y);
            }
            PathCmd::QuadTo(cx, cy, x, y) => {
                let cp1x = cur.0 + (2.0 / 3.0) * (cx - cur.0);
                let cp1y = cur.1 + (2.0 / 3.0) * (cy - cur.1);
                let cp2x = x + (2.0 / 3.0) * (cx - x);
                let cp2y = y + (2.0 / 3.0) * (cy - y);
                let _ = write!(
                    stream,
                    "{cp1x:.2} {:.2} {cp2x:.2} {:.2} {x:.2} {:.2} c ",
                    page_h - cp1y,
                    page_h - cp2y,
                    page_h - y
                );
                cur = (x, y);
            }
            PathCmd::CubicTo(cx1, cy1, cx2, cy2, x, y) => {
                let _ = write!(
                    stream,
                    "{cx1:.2} {:.2} {cx2:.2} {:.2} {x:.2} {:.2} c ",
                    page_h - cy1,
                    page_h - cy2,
                    page_h - y
                );
                cur = (x, y);
            }
            PathCmd::Close => {
                stream.push_str("h ");
            }
        }
    }
}

fn build_pdf_shading(pdf: &mut PdfBuilder, paint: &Paint, page_h: f32) -> Option<usize> {
    let (stops, is_linear, coords) = match paint {
        Paint::LinearGradient {
            x1,
            y1,
            x2,
            y2,
            stops,
        } => (stops, true, [*x1, page_h - *y1, *x2, page_h - *y2, 0.0, 0.0]),
        Paint::RadialGradient { cx, cy, r, stops } => (
            stops,
            false,
            [*cx, page_h - *cy, 0.0, *cx, page_h - *cy, (*r).max(0.01)],
        ),
        Paint::Solid(_) => return None,
    };

    if stops.is_empty() {
        return None;
    }
    let mut norm: Vec<GradientStop> = stops.clone();
    norm.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    if norm[0].offset > 0.0 {
        norm.insert(
            0,
            GradientStop {
                offset: 0.0,
                color: norm[0].color,
            },
        );
    }
    if norm.last().unwrap().offset < 1.0 {
        norm.push(GradientStop {
            offset: 1.0,
            color: norm.last().unwrap().color,
        });
    }
    if norm.len() < 2 {
        norm.push(norm[0]);
    }

    let fn_id = if norm.len() == 2 {
        let c0 = norm[0].color.to_pdf_rgb();
        let c1 = norm[1].color.to_pdf_rgb();
        pdf.add(
            format!(
                "<< /FunctionType 2 /Domain [0 1] /C0 [{:.4} {:.4} {:.4}] /C1 [{:.4} {:.4} {:.4}] /N 1 >>",
                c0[0], c0[1], c0[2], c1[0], c1[1], c1[2]
            )
            .into_bytes(),
        )
    } else {
        let mut sub_fns = Vec::new();
        let mut bounds = Vec::new();
        let mut encode = Vec::new();
        for i in 0..norm.len() - 1 {
            let c0 = norm[i].color.to_pdf_rgb();
            let c1 = norm[i + 1].color.to_pdf_rgb();
            let fid = pdf.add(
                format!(
                    "<< /FunctionType 2 /Domain [0 1] /C0 [{:.4} {:.4} {:.4}] /C1 [{:.4} {:.4} {:.4}] /N 1 >>",
                    c0[0], c0[1], c0[2], c1[0], c1[1], c1[2]
                )
                .into_bytes(),
            );
            sub_fns.push(format!("{fid} 0 R"));
            encode.push("0 1");
            if i + 1 < norm.len() - 1 {
                let mut b = norm[i + 1].offset;
                if let Some(&prev) = bounds.last()
                    && b <= prev
                {
                    b = (prev + 0.0001).min(0.9999);
                }
                bounds.push(b);
            }
        }
        let b_str: Vec<String> = bounds.iter().map(|v| format!("{v:.4}")).collect();
        pdf.add(
            format!(
                "<< /FunctionType 3 /Domain [0 1] /Functions [{}] /Bounds [{}] /Encode [{}] >>",
                sub_fns.join(" "),
                b_str.join(" "),
                encode.join(" ")
            )
            .into_bytes(),
        )
    };

    let sh_body = if is_linear {
        format!(
            "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [{:.2} {:.2} {:.2} {:.2}] /Function {fn_id} 0 R /Extend [true true] >>",
            coords[0], coords[1], coords[2], coords[3]
        )
    } else {
        format!(
            "<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}] /Function {fn_id} 0 R /Extend [true true] >>",
            coords[0], coords[1], coords[2], coords[3], coords[4], coords[5]
        )
    };
    Some(pdf.add(sh_body.into_bytes()))
}

fn build_outlines(
    pdf: &mut PdfBuilder,
    doc: &PageDocument,
    page_obj_ids: &[usize],
) -> Option<usize> {
    if doc.outline.is_empty() {
        return None;
    }
    let root_id = pdf.alloc();
    let item_ids: Vec<usize> = (0..doc.outline.len()).map(|_| pdf.alloc()).collect();

    for (idx, item) in doc.outline.iter().enumerate() {
        let Some(&page_obj) = page_obj_ids.get(item.page_idx) else {
            continue;
        };
        let target_h = doc.pages[item.page_idx].height_pt;
        let ty = (target_h - item.y_pt + 16.0).clamp(0.0, target_h);
        let prev = idx
            .checked_sub(1)
            .map(|p| format!(" /Prev {} 0 R", item_ids[p]))
            .unwrap_or_default();
        let next = (idx + 1 < item_ids.len())
            .then(|| format!(" /Next {} 0 R", item_ids[idx + 1]))
            .unwrap_or_default();
        let dict = format!(
            "<< /Title ({}) /Parent {root_id} 0 R /Dest [{page_obj} 0 R /XYZ 0 {ty:.2} null]{prev}{next} >>",
            escape_pdf_literal(&item.title)
        );
        pdf.set(item_ids[idx], dict.into_bytes());
    }

    pdf.set(
        root_id,
        format!(
            "<< /Type /Outlines /First {} 0 R /Last {} 0 R /Count {} >>",
            item_ids[0],
            item_ids[item_ids.len() - 1],
            item_ids.len()
        )
        .into_bytes(),
    );
    Some(root_id)
}

fn embed_truetype_font(
    pdf: &mut PdfBuilder,
    ttf: &markdawn_font::TtfFace,
    used_chars: &BTreeSet<char>,
) -> usize {
    let scale = 1000.0 / f32::from(ttf.units_per_em);

    // 1. FontFile2 stream (compressed raw TTF)
    let compressed_ttf = compress_to_vec_zlib(&ttf.raw, 6);
    let mut font_file_obj = Vec::new();
    let _ = write!(
        out_fmt(&mut font_file_obj),
        "<< /Length {} /Length1 {} /Filter /FlateDecode >>\nstream\n",
        compressed_ttf.len(),
        ttf.raw.len()
    );
    font_file_obj.extend_from_slice(&compressed_ttf);
    font_file_obj.extend_from_slice(b"\nendstream");
    let font_file_id = pdf.add(font_file_obj);

    // 2. FontDescriptor
    let bbox = ttf.bbox.map(|v| (f32::from(v) * scale).round() as i32);
    let asc = (f32::from(ttf.ascender) * scale).round() as i32;
    let desc = (f32::from(ttf.descender) * scale).round() as i32;
    let fd_id = pdf.add(
        format!(
            "<< /Type /FontDescriptor /FontName /{} /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {asc} /Descent {desc} /CapHeight {asc} /StemV 80 /FontFile2 {font_file_id} 0 R >>",
            ttf.ps_name, bbox[0], bbox[1], bbox[2], bbox[3]
        )
        .into_bytes(),
    );

    // 3. Widths `/W` + `/ToUnicode` CMap
    let mut gid_to_char: BTreeMap<u16, char> = BTreeMap::new();
    for &ch in used_chars {
        let gid = ttf.glyph_index(ch);
        gid_to_char.entry(gid).or_insert(ch);
    }

    let mut w_arr = String::from("[");
    for &gid in gid_to_char.keys() {
        let w = (f32::from(ttf.advance_units(gid)) * scale).round() as u32;
        let _ = write!(w_arr, "{gid} [{w}] ");
    }
    w_arr.push(']');

    let cid_id = pdf.add(
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {fd_id} 0 R /DW 500 /W {w_arr} /CIDToGIDMap /Identity >>",
            ttf.ps_name
        )
        .into_bytes(),
    );

    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let pairs: Vec<(u16, char)> = gid_to_char.into_iter().collect();
    for chunk in pairs.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
        for &(gid, ch) in chunk {
            let mut utf16 = [0u16; 2];
            let encoded = ch.encode_utf16(&mut utf16);
            if encoded.len() == 1 {
                let _ = writeln!(cmap, "<{gid:04X}> <{:04X}>", encoded[0]);
            } else {
                let _ = writeln!(cmap, "<{gid:04X}> <{:04X}{:04X}>", encoded[0], encoded[1]);
            }
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend");
    let cmap_zlib = compress_to_vec_zlib(cmap.as_bytes(), 6);
    let mut tounicode_obj = Vec::new();
    let _ = write!(
        out_fmt(&mut tounicode_obj),
        "<< /Length {} /Filter /FlateDecode >>\nstream\n",
        cmap_zlib.len()
    );
    tounicode_obj.extend_from_slice(&cmap_zlib);
    tounicode_obj.extend_from_slice(b"\nendstream");
    let tounicode_id = pdf.add(tounicode_obj);

    pdf.add(
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [{cid_id} 0 R] /ToUnicode {tounicode_id} 0 R >>",
            ttf.ps_name
        )
        .into_bytes(),
    )
}

fn embed_image_xobject(pdf: &mut PdfBuilder, img: &EmbeddedImage) -> Result<usize, String> {
    match &img.payload {
        ImagePayload::JpegRaw(raw) => {
            let mut obj = Vec::new();
            let _ = write!(
                out_fmt(&mut obj),
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                img.width,
                img.height,
                raw.len()
            );
            obj.extend_from_slice(raw);
            obj.extend_from_slice(b"\nendstream");
            Ok(pdf.add(obj))
        }
        ImagePayload::PngRaw(raw) => {
            let mut decoder = png::Decoder::new(Cursor::new(raw.as_slice()));
            decoder.set_transformations(png::Transformations::normalize_to_color8());
            let mut reader = decoder.read_info().map_err(|e| format!("png decode: {e}"))?;
            let buf_len = reader
                .output_buffer_size()
                .ok_or_else(|| "png size overflow".to_string())?;
            let mut buf = vec![0u8; buf_len];
            let info = reader
                .next_frame(&mut buf)
                .map_err(|e| format!("png frame: {e}"))?;
            let data = &buf[..info.buffer_size()];
            let rgba = to_rgba_bytes(data, info.color_type);
            embed_rgba_xobject(pdf, info.width, info.height, &rgba)
        }
        ImagePayload::Rgba {
            width,
            height,
            pixels,
        } => embed_rgba_xobject(pdf, *width, *height, pixels),
        ImagePayload::Svg(_) => Err("SVG image must be vector-expanded before PDF embedding".into()),
    }
}

fn embed_rgba_xobject(
    pdf: &mut PdfBuilder,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<usize, String> {
    let n_px = (width as usize).saturating_mul(height as usize);
    let mut rgb = Vec::with_capacity(n_px * 3);
    let mut alpha = Vec::with_capacity(n_px);
    let mut has_alpha = false;

    for px in rgba.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
        alpha.push(px[3]);
        if px[3] != 255 {
            has_alpha = true;
        }
    }

    let smask_entry = if has_alpha {
        let a_zlib = compress_to_vec_zlib(&alpha, 6);
        let mut smask_obj = Vec::new();
        let _ = write!(
            out_fmt(&mut smask_obj),
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            a_zlib.len()
        );
        smask_obj.extend_from_slice(&a_zlib);
        smask_obj.extend_from_slice(b"\nendstream");
        let smask_id = pdf.add(smask_obj);
        format!(" /SMask {smask_id} 0 R")
    } else {
        String::new()
    };

    let rgb_zlib = compress_to_vec_zlib(&rgb, 6);
    let mut img_obj = Vec::new();
    let _ = write!(
        out_fmt(&mut img_obj),
        "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {}{smask_entry} >>\nstream\n",
        rgb_zlib.len()
    );
    img_obj.extend_from_slice(&rgb_zlib);
    img_obj.extend_from_slice(b"\nendstream");
    Ok(pdf.add(img_obj))
}

fn to_rgba_bytes(data: &[u8], ct: png::ColorType) -> Vec<u8> {
    match ct {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((data.len() / 3) * 4);
            for c in data.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(data.len() * 2);
            for c in data.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(data.len() * 4);
            for &g in data {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => data.to_vec(),
    }
}

fn encode_winansi_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('(');
    for ch in s.chars() {
        let code = unicode_to_winansi(ch);
        match code {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(code as char);
            }
            0x20..=0x7E => out.push(code as char),
            other => {
                let _ = write!(out, "\\{other:03o}");
            }
        }
    }
    out.push(')');
    out
}

fn unicode_to_winansi(ch: char) -> u8 {
    match ch {
        '\u{0020}'..='\u{007E}' => ch as u8,
        '\u{00A0}'..='\u{00FF}' => ch as u8,
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '†' => 0x86,
        '‡' => 0x87,
        'ˆ' => 0x88,
        '‰' => 0x89,
        'Š' => 0x8A,
        '‹' => 0x8B,
        'Œ' => 0x8C,
        'Ž' => 0x8E,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '˜' => 0x98,
        '™' => 0x99,
        'š' => 0x9A,
        '›' => 0x9B,
        'œ' => 0x9C,
        'ž' => 0x9E,
        'Ÿ' => 0x9F,
        '≤' => b'<',
        '≥' => b'>',
        '≠' => b'=',
        '≈' => b'~',
        '→' => b'>',
        '←' => b'<',
        '∑' | '∏' | '∫' | '∞' => b'*',
        _ => b'?',
    }
}

fn escape_pdf_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let b = unicode_to_winansi(ch);
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            0x20..=0x7E => out.push(b as char),
            _ => out.push(' '),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdawn_ast::parse;
    use markdawn_font::FontSet;
    use markdawn_layout::{NoopImageProvider, layout_document};
    use markdawn_style::{DocumentStyle, TemplateVars};

    #[test]
    fn generates_valid_pdf_with_svg_vector_paths_gradients_and_clips() {
        let md = r##"
# SVG PDF Test

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 60" width="120" height="60">
  <defs>
    <linearGradient id="g"><stop offset="0%" stop-color="#ff0000"/><stop offset="100%" stop-color="#00ff00"/></linearGradient>
  </defs>
  <rect x="4" y="4" width="112" height="52" rx="8" fill="url(#g)" stroke="#111" stroke-width="2" stroke-dasharray="4 2"/>
  <text x="60" y="34" text-anchor="middle">Vector</text>
</svg>
"##;
        let doc = markdawn_ast::parse(md);
        let style = markdawn_style::DocumentStyle::default();
        let fonts = FontSet::standard_sans();
        let paged = markdawn_layout::layout_document(
            &doc,
            &style,
            &fonts,
            &markdawn_style::TemplateVars::default(),
            &markdawn_layout::NoopImageProvider,
        );
        let bytes = render_pdf(&paged, &fonts).expect("SVG PDF render should succeed");
        let raw = String::from_utf8_lossy(&bytes);
        assert!(raw.starts_with("%PDF-1.7"));
        assert!(raw.contains("/ShadingType 2"), "expected axial gradient shading object");
        assert!(raw.contains("/ExtGState"), "expected ExtGState");
    }

    #[test]
    fn renders_mermaid_flowchart_sequence_and_pie_into_pdf() {
        let md = concat!(
            "# Architecture\n\n",
            "```mermaid\nflowchart LR\n  A([Client]) --> B{API}\n  B --> C[(DB)]\n```\n\n",
            "```mermaid\nsequenceDiagram\n  Client->>API: GET /data\n  API-->>Client: 200 OK\n```\n\n",
            "```mermaid\npie\n  \"Rust\" : 80\n  \"Other\" : 20\n```\n"
        );
        let doc = markdawn_ast::parse(md);
        let style = markdawn_style::DocumentStyle::default();
        let fonts = FontSet::standard_sans();
        let paged = markdawn_layout::layout_document(
            &doc,
            &style,
            &fonts,
            &markdawn_style::TemplateVars::default(),
            &markdawn_layout::NoopImageProvider,
        );
        let bytes = render_pdf(&paged, &fonts).expect("Mermaid PDF render should succeed");
        assert!(bytes.starts_with(b"%PDF-1.7"));
        assert!(bytes.len() > 2000);
    }

    #[test]
    fn generates_valid_pdf_with_bookmarks_links_and_flate_streams() {
        let md = "---\ntitle: PDF Test\nauthor: Markdawn\ntoc: true\n---\n\n# First Chapter\n\nVisit [OpenIDEA](https://openidea.sh) or jump to [Second](#second-chapter).\n\n```rust\nfn hello() {}\n```\n\n## Second Chapter\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let doc = parse(md);
        let mut style = DocumentStyle::preset("technical-spec");
        style.apply_front_matter(doc.front_matter.as_ref().unwrap());
        let vars = TemplateVars {
            title: "PDF Test".into(),
            author: "Markdawn".into(),
            ..Default::default()
        };
        let paged = layout_document(
            &doc,
            &style,
            &FontSet::standard_sans(),
            &vars,
            &NoopImageProvider,
        );
        let bytes = render_pdf(&paged, &FontSet::standard_sans()).unwrap();

        let text = String::from_utf8_lossy(&bytes);
        assert!(bytes.starts_with(b"%PDF-1.7"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("/Type /Outlines"));
        assert!(text.contains("/Subtype /Link"));
        assert!(text.contains("/URI (https://openidea.sh)"));
        assert!(text.contains("/Filter /FlateDecode"));
    }
}
