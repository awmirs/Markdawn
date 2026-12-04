use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Cursor;

use markdawn_font::{FontFace, FontRole, FontSet};
use markdawn_layout::{DrawOp, EmbeddedImage, ImagePayload, LinkTarget, PageDocument};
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
            "<< /Title ({}) /Author ({}) /Producer (Markdawn Air-Gapped PDF Engine) >>",
            escape_pdf_literal(&doc.title),
            escape_pdf_literal(&doc.author)
        )
        .into_bytes(),
    );

    // Collect used characters per FontRole for clean TrueType CID width & ToUnicode embedding
    let mut used_chars: BTreeMap<FontRole, BTreeSet<char>> = BTreeMap::new();
    for page in &doc.pages {
        for op in &page.ops {
            if let DrawOp::Text { text, role, .. } = op {
                used_chars
                    .entry(*role)
                    .or_default()
                    .extend(text.chars());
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

    // ExtGState for translucent fills/watermarks
    let mut alpha_states: BTreeMap<u8, usize> = BTreeMap::new();
    for page in &doc.pages {
        for op in &page.ops {
            let a = match op {
                DrawOp::FillRect { color, .. }
                    | DrawOp::StrokeRect { color, .. }
                    | DrawOp::Line { color, .. }
                    | DrawOp::Text { color, .. } => color.a,
                DrawOp::Image { .. } => 255,
            };
            if a < 255 && !alpha_states.contains_key(&a) {
                let ca = f32::from(a) / 255.0;
                let gs_id = pdf.add(
                    format!("<< /Type /ExtGState /ca {ca:.3} /CA {ca:.3} >>").into_bytes(),
                );
                alpha_states.insert(a, gs_id);
            }
        }
    }

    if !alpha_states.is_empty() && !alpha_states.contains_key(&255) {
        let gs_id = pdf.add(b"<< /Type /ExtGState /ca 1.000 /CA 1.000 >>".to_vec());
        alpha_states.insert(255, gs_id);
    }

    // Embed images as PDF XObjects
    let mut image_obj_ids = Vec::with_capacity(doc.images.len());
    for img in &doc.images {
        image_obj_ids.push(embed_image_xobject(&mut pdf, img)?);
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
    for (&alpha, &gs_id) in &alpha_states {
        let _ = write!(gs_dict, "/GS{alpha} {gs_id} 0 R ");
    }
    gs_dict.push_str(">>");

    for (p_idx, page) in doc.pages.iter().enumerate() {
        let mut stream = String::with_capacity(8192);
        let h = page.height_pt;
        let mut used_imgs = BTreeSet::new();
        let mut cur_alpha = 255u8;

        for op in &page.ops {
            match op {
                DrawOp::FillRect { rect, radius: _, color } => {
                    sync_alpha(&mut stream, &mut cur_alpha, color.a);
                    let [r, g, b] = color.to_pdf_rgb();
                    let ry = h - rect.y - rect.h;
                    let _ = writeln!(
                        stream,
                        "{r:.4} {g:.4} {b:.4} rg {:.2} {ry:.2} {:.2} {:.2} re f",
                        rect.x, rect.w, rect.h
                    );
                }
                DrawOp::StrokeRect {
                    rect,
                    radius: _,
                    width,
                    color,
                } => {
                    sync_alpha(&mut stream, &mut cur_alpha, color.a);
                    let [r, g, b] = color.to_pdf_rgb();
                    let ry = h - rect.y - rect.h;
                    let _ = writeln!(
                        stream,
                        "{width:.2} w {r:.4} {g:.4} {b:.4} RG {:.2} {ry:.2} {:.2} {:.2} re S",
                        rect.x, rect.w, rect.h
                    );
                }
                DrawOp::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    width,
                    color,
                } => {
                    sync_alpha(&mut stream, &mut cur_alpha, color.a);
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
                    sync_alpha(&mut stream, &mut cur_alpha, color.a);
                    let [r, g, b] = color.to_pdf_rgb();
                    let py = h - baseline_y;
                    let slot = font_slots
                        .get(role)
                        .or_else(|| font_slots.get(&FontRole::Regular))
                        .unwrap();

                    match slot {
                        PdfFontSlot::Standard { res_name, .. } => {
                            let encoded = encode_winansi_literal(text);
                            let _ = writeln!(
                                stream,
                                "BT /{res_name} {size_pt:.2} Tf {r:.4} {g:.4} {b:.4} rg {x:.2} {py:.2} Td {encoded} Tj ET"
                            );
                        }
                        PdfFontSlot::TrueType { res_name, role: r_id, .. } => {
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
                                    "BT /{res_name} {size_pt:.2} Tf {r:.4} {g:.4} {b:.4} rg {x:.2} {py:.2} Td {hex} Tj ET"
                                );
                            }
                        }
                    }
                }
                DrawOp::Image { rect, image_idx } => {
                    sync_alpha(&mut stream, &mut cur_alpha, 255);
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
            let _ = write!(xobj_dict, "/Im{} {obj_id} 0 R ", idx + 1);
        }
        xobj_dict.push_str(">>");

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
            "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font {fonts_dict} /ExtGState {gs_dict} /XObject {xobj_dict} >> /Contents {content_id} 0 R {annots_entry} >>",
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

fn sync_alpha(stream: &mut String, cur_alpha: &mut u8, next: u8) {
    if *cur_alpha != next {
        if next == 255 {
            // Reset default 1.0 alpha via inline state if we had gs; allocate GS255 or just ignore when 255 isn't mapped
            let _ = writeln!(stream, "/GS255 gs");
        } else {
            let _ = writeln!(stream, "/GS{next} gs");
        }
        *cur_alpha = next;
    }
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
