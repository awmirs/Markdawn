#![forbid(unsafe_code)]

pub mod canvas;
pub mod jpeg;
pub mod png_enc;
pub mod vector_font;
pub mod zip;

use std::io::Cursor;

use markdawn_font::{FontRole, FontSet};
use markdawn_layout::{
    DrawOp, ImagePayload, Page, PageDocument, PathCmd, Rect, VectorOp, VectorScene,
    sniff_embedded_image,
};
use markdawn_style::Rgba;

use crate::canvas::Canvas;
use crate::jpeg::encode_jpeg_rgba;
use crate::png_enc::encode_png_rgba;
use crate::zip::build_zip;

const MAX_CANVAS_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterFormat {
    Png { continuous: bool },
    Jpeg { quality: u8 },
}

#[derive(Debug, Clone)]
pub struct RasterOutput {
    pub bytes: Vec<u8>,
    pub extension: &'static str,
    pub page_count: usize,
    pub is_zip: bool,
}

struct DecodedImg {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

pub fn render_raster(
    doc: &PageDocument,
    fonts: &FontSet,
    dpi: u16,
    format: RasterFormat,
) -> Result<RasterOutput, String> {
    if doc.pages.is_empty() {
        return Err("document has no pages".to_string());
    }
    let scale = f32::from(dpi.clamp(72, 600)) / 72.0;

    // Decode any embedded PNG/JPEG document images once (SVG images are already expanded into DrawOps)
    let mut decoded_imgs = Vec::with_capacity(doc.images.len());
    for img in &doc.images {
        if matches!(img.payload, ImagePayload::Svg(_)) {
            decoded_imgs.push(DecodedImg {
                width: 1,
                height: 1,
                rgba: vec![0, 0, 0, 0],
            });
        } else {
            decoded_imgs.push(decode_embedded(&img.payload)?);
        }
    }

    match format {
        RasterFormat::Png { continuous: true } if doc.pages.len() > 1 => {
            let w_px = ((doc.pages[0].width_pt * scale).round() as u32).max(1);
            let total_h: u32 = doc
                .pages
                .iter()
                .map(|p| ((p.height_pt * scale).round() as u32).max(1))
                .sum();
            let total_bytes = (w_px as usize)
                .checked_mul(total_h as usize)
                .and_then(|px| px.checked_mul(4))
                .ok_or_else(|| "continuous PNG overflow".to_string())?;

            if total_bytes <= MAX_CANVAS_BYTES {
                let mut canvas = Canvas::new(w_px, total_h, doc.bg)?;
                let mut y_off = 0.0f32;
                for page in &doc.pages {
                    paint_page_into(&mut canvas, page, fonts, &decoded_imgs, scale, y_off);
                    y_off += (page.height_pt * scale).round();
                }
                let bytes = encode_png_rgba(&canvas.pixels, w_px, total_h)?;
                return Ok(RasterOutput {
                    bytes,
                    extension: "png",
                    page_count: doc.pages.len(),
                    is_zip: false,
                });
            }
            // Fall back to memory-safe per-page ZIP if continuous bitmap would exceed 128 MiB
            render_multi_page_zip(doc, fonts, &decoded_imgs, scale, RasterFormat::Png { continuous: false })
        }
        _ if doc.pages.len() == 1 => {
            let page = &doc.pages[0];
            let (w_px, h_px, pixels) = render_single_page(page, fonts, &decoded_imgs, scale, doc.bg)?;
            let (bytes, extension) = match format {
                RasterFormat::Png { .. } => (encode_png_rgba(&pixels, w_px, h_px)?, "png"),
                RasterFormat::Jpeg { quality } => {
                    (encode_jpeg_rgba(&pixels, w_px, h_px, quality)?, "jpg")
                }
            };
            Ok(RasterOutput {
                bytes,
                extension,
                page_count: 1,
                is_zip: false,
            })
        }
        _ => render_multi_page_zip(doc, fonts, &decoded_imgs, scale, format),
    }
}

/// Rasterizes a standalone `VectorScene` (diagram or compiled SVG) into an RGBA PNG.
pub fn render_vector_scene_png(
    scene: &VectorScene,
    width_pt: f32,
    height_pt: f32,
    bg: Rgba,
    fonts: &FontSet,
    dpi: u16,
) -> Result<Vec<u8>, String> {
    let w_pt = width_pt.max(1.0);
    let h_pt = height_pt.max(1.0);
    let mut scale = f32::from(dpi.clamp(72, 600)) / 72.0;
    loop {
        let w_px = (w_pt * scale).round().max(1.0) as u64;
        let h_px = (h_pt * scale).round().max(1.0) as u64;
        if w_px.saturating_mul(h_px).saturating_mul(4) <= MAX_CANVAS_BYTES as u64 || scale <= 0.5 {
            break;
        }
        scale *= 0.75;
    }
    let w_px = (w_pt * scale).round().max(1.0) as u32;
    let h_px = (h_pt * scale).round().max(1.0) as u32;

    let mut ops = Vec::with_capacity(scene.ops.len());
    let mut decoded_imgs: Vec<DecodedImg> = Vec::new();
    for op in &scene.ops {
        match op {
            VectorOp::Path { cmds, fill, stroke } => ops.push(DrawOp::Path {
                cmds: cmds.clone(),
                fill: fill.clone(),
                stroke: stroke.clone(),
            }),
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
            } => ops.push(DrawOp::VectorText {
                x: *x,
                baseline_y: *baseline_y,
                linear: *linear,
                text: text.clone(),
                role: *role,
                size_pt: *size,
                color: *color,
                underline: *underline,
                line_through: *line_through,
            }),
            VectorOp::PushClip { cmds, rule } => ops.push(DrawOp::PushClip {
                cmds: cmds.clone(),
                rule: *rule,
            }),
            VectorOp::PopClip => ops.push(DrawOp::PopClip),
            VectorOp::RasterImage { x, y, w, h, bytes } => {
                if let Some(emb) = sniff_embedded_image(bytes.clone())
                    && let Ok(dec) = decode_embedded(&emb.payload)
                {
                    let image_idx = decoded_imgs.len();
                    decoded_imgs.push(dec);
                    ops.push(DrawOp::Image {
                        rect: Rect { x: *x, y: *y, w: *w, h: *h },
                        image_idx,
                    });
                }
            }
        }
    }

    let page = Page {
        width_pt: w_pt,
        height_pt: h_pt,
        ops,
        links: Vec::new(),
    };
    let mut canvas = Canvas::new(w_px, h_px, bg)?;
    paint_page_into(&mut canvas, &page, fonts, &decoded_imgs, scale, 0.0);
    encode_png_rgba(&canvas.pixels, w_px, h_px)
}

fn render_multi_page_zip(
    doc: &PageDocument,
    fonts: &FontSet,
    decoded_imgs: &[DecodedImg],
    scale: f32,
    format: RasterFormat,
) -> Result<RasterOutput, String> {
    let ext = match format {
        RasterFormat::Png { .. } => "png",
        RasterFormat::Jpeg { .. } => "jpg",
    };

    let mut named_files: Vec<(String, Vec<u8>)> = Vec::with_capacity(doc.pages.len());
    for (idx, page) in doc.pages.iter().enumerate() {
        let (w_px, h_px, pixels) = render_single_page(page, fonts, decoded_imgs, scale, doc.bg)?;
        let encoded = match format {
            RasterFormat::Png { .. } => encode_png_rgba(&pixels, w_px, h_px)?,
            RasterFormat::Jpeg { quality } => encode_jpeg_rgba(&pixels, w_px, h_px, quality)?,
        };
        // `pixels` drops immediately at end of loop iteration to keep WASM memory low
        named_files.push((format!("page-{:03}.{ext}", idx + 1), encoded));
    }

    let refs: Vec<(&str, &[u8])> = named_files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let zip_bytes = build_zip(&refs);
    Ok(RasterOutput {
        bytes: zip_bytes,
        extension: "zip",
        page_count: doc.pages.len(),
        is_zip: true,
    })
}

fn render_single_page(
    page: &Page,
    fonts: &FontSet,
    decoded_imgs: &[DecodedImg],
    scale: f32,
    bg: Rgba,
) -> Result<(u32, u32, Vec<u8>), String> {
    let w_px = ((page.width_pt * scale).round() as u32).max(1);
    let h_px = ((page.height_pt * scale).round() as u32).max(1);
    let byte_len = (w_px as usize)
        .checked_mul(h_px as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "page pixel buffer overflow".to_string())?;
    if byte_len > MAX_CANVAS_BYTES {
        return Err(format!(
            "page raster ({w_px}x{h_px}) exceeds 128 MiB limit; reduce DPI"
        ));
    }
    let mut canvas = Canvas::new(w_px, h_px, bg)?;
    paint_page_into(&mut canvas, page, fonts, decoded_imgs, scale, 0.0);
    Ok((w_px, h_px, canvas.pixels))
}

fn paint_page_into(
    canvas: &mut Canvas,
    page: &Page,
    fonts: &FontSet,
    decoded_imgs: &[DecodedImg],
    scale: f32,
    y_offset_px: f32,
) {
    for op in &page.ops {
        match op {
            DrawOp::FillRect {
                rect,
                radius,
                color,
            } => {
                canvas.fill_rounded_rect(
                    rect.x * scale,
                    rect.y * scale + y_offset_px,
                    rect.w * scale,
                    rect.h * scale,
                    radius * scale,
                    *color,
                );
            }
            DrawOp::StrokeRect {
                rect,
                radius,
                width,
                color,
            } => {
                canvas.stroke_rounded_rect(
                    rect.x * scale,
                    rect.y * scale + y_offset_px,
                    rect.w * scale,
                    rect.h * scale,
                    radius * scale,
                    (width * scale).max(0.75),
                    *color,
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
                canvas.draw_line(
                    x1 * scale,
                    y1 * scale + y_offset_px,
                    x2 * scale,
                    y2 * scale + y_offset_px,
                    (width * scale).max(0.75),
                    *color,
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
                let face = fonts.face(*role);
                let bold = matches!(role, FontRole::Bold | FontRole::BoldItalic | FontRole::MonoBold);
                canvas.draw_text(
                    x * scale,
                    baseline_y * scale + y_offset_px,
                    text,
                    face,
                    size_pt * scale,
                    bold,
                    *color,
                );
            }
            DrawOp::Image { rect, image_idx } => {
                if let Some(img) = decoded_imgs.get(*image_idx) {
                    canvas.blit_rgba_bilinear(
                        rect.x * scale,
                        rect.y * scale + y_offset_px,
                        rect.w * scale,
                        rect.h * scale,
                        &img.rgba,
                        img.width,
                        img.height,
                    );
                }
            }
            DrawOp::Path { cmds, fill, stroke } => {
                let scaled_cmds = scale_cmds(cmds, scale, y_offset_px);
                if let Some(f) = fill {
                    let scaled_paint = scale_paint(&f.paint, scale, y_offset_px);
                    canvas.fill_path(&scaled_cmds, f.rule, &scaled_paint);
                }
                if let Some(s) = stroke {
                    let scaled_paint = scale_paint(&s.paint, scale, y_offset_px);
                    let scaled_dash: Vec<f32> = s.dash_array.iter().map(|d| d * scale).collect();
                    canvas.stroke_path(
                        &scaled_cmds,
                        &scaled_paint,
                        (s.width * scale).max(0.65),
                        s.cap,
                        s.join,
                        s.miter_limit,
                        &scaled_dash,
                        s.dash_offset * scale,
                    );
                }
            }
            DrawOp::PushClip { cmds, rule } => {
                let scaled_cmds = scale_cmds(cmds, scale, y_offset_px);
                canvas.push_clip(&scaled_cmds, *rule);
            }
            DrawOp::PopClip => {
                canvas.pop_clip();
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
                let face = fonts.face(*role);
                let bold = matches!(role, FontRole::Bold | FontRole::BoldItalic | FontRole::MonoBold);
                let px = x * scale;
                let py = baseline_y * scale + y_offset_px;
                let size_px = size_pt * scale;
                canvas.draw_transformed_text(px, py, *linear, text, face, size_px, bold, *color);
                if *underline || *line_through {
                    let w = face.measure_text_pt(text, size_px);
                    let lw = (size_px * 0.07).max(0.75);
                    if *underline {
                        let dy = size_px * 0.14;
                        let x1 = px + linear[2] * dy;
                        let y1 = py + linear[3] * dy;
                        canvas.draw_line(
                            x1,
                            y1,
                            x1 + linear[0] * w,
                            y1 + linear[1] * w,
                            lw,
                            *color,
                        );
                    }
                    if *line_through {
                        let dy = -size_px * 0.30;
                        let x1 = px + linear[2] * dy;
                        let y1 = py + linear[3] * dy;
                        canvas.draw_line(
                            x1,
                            y1,
                            x1 + linear[0] * w,
                            y1 + linear[1] * w,
                            lw,
                            *color,
                        );
                    }
                }
            }
        }
    }
}

fn scale_cmds(cmds: &[PathCmd], scale: f32, y_off: f32) -> Vec<PathCmd> {
    cmds.iter()
        .map(|&c| match c {
            PathCmd::MoveTo(x, y) => PathCmd::MoveTo(x * scale, y * scale + y_off),
            PathCmd::LineTo(x, y) => PathCmd::LineTo(x * scale, y * scale + y_off),
            PathCmd::QuadTo(cx, cy, x, y) => {
                PathCmd::QuadTo(cx * scale, cy * scale + y_off, x * scale, y * scale + y_off)
            }
            PathCmd::CubicTo(cx1, cy1, cx2, cy2, x, y) => PathCmd::CubicTo(
                cx1 * scale,
                cy1 * scale + y_off,
                cx2 * scale,
                cy2 * scale + y_off,
                x * scale,
                y * scale + y_off,
            ),
            PathCmd::Close => PathCmd::Close,
        })
        .collect()
}

fn scale_paint(
    paint: &markdawn_layout::Paint,
    scale: f32,
    y_off: f32,
) -> markdawn_layout::Paint {
    match paint {
        markdawn_layout::Paint::Solid(c) => markdawn_layout::Paint::Solid(*c),
        markdawn_layout::Paint::LinearGradient {
            x1,
            y1,
            x2,
            y2,
            stops,
        } => markdawn_layout::Paint::LinearGradient {
            x1: x1 * scale,
            y1: y1 * scale + y_off,
            x2: x2 * scale,
            y2: y2 * scale + y_off,
            stops: stops.clone(),
        },
        markdawn_layout::Paint::RadialGradient { cx, cy, r, stops } => {
            markdawn_layout::Paint::RadialGradient {
                cx: cx * scale,
                cy: cy * scale + y_off,
                r: r * scale,
                stops: stops.clone(),
            }
        }
    }
}

fn decode_embedded(payload: &ImagePayload) -> Result<DecodedImg, String> {
    match payload {
        ImagePayload::Rgba {
            width,
            height,
            pixels,
        } => Ok(DecodedImg {
            width: *width,
            height: *height,
            rgba: pixels.clone(),
        }),
        ImagePayload::PngRaw(raw) => {
            let mut dec = png::Decoder::new(Cursor::new(raw.as_slice()));
            dec.set_transformations(png::Transformations::normalize_to_color8());
            let mut reader = dec.read_info().map_err(|e| format!("png: {e}"))?;
            let len = reader
                .output_buffer_size()
                .ok_or_else(|| "png buffer overflow".to_string())?;
            let mut buf = vec![0u8; len];
            let info = reader.next_frame(&mut buf).map_err(|e| format!("png: {e}"))?;
            let data = &buf[..info.buffer_size()];
            let rgba = match info.color_type {
                png::ColorType::Rgba => data.to_vec(),
                png::ColorType::Rgb => data
                    .chunks_exact(3)
                    .flat_map(|c| [c[0], c[1], c[2], 255])
                    .collect(),
                png::ColorType::GrayscaleAlpha => data
                    .chunks_exact(2)
                    .flat_map(|c| [c[0], c[0], c[0], c[1]])
                    .collect(),
                png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
                png::ColorType::Indexed => data.to_vec(),
            };
            Ok(DecodedImg {
                width: info.width,
                height: info.height,
                rgba,
            })
        }
        ImagePayload::JpegRaw(raw) => {
            let mut dec = jpeg_decoder::Decoder::new(Cursor::new(raw.as_slice()));
            let data = dec.decode().map_err(|e| format!("jpeg: {e}"))?;
            let info = dec.info().ok_or_else(|| "missing jpeg info".to_string())?;
            let rgba = match info.pixel_format {
                jpeg_decoder::PixelFormat::RGB24 => data
                    .chunks_exact(3)
                    .flat_map(|c| [c[0], c[1], c[2], 255])
                    .collect(),
                jpeg_decoder::PixelFormat::L8 => {
                    data.iter().flat_map(|&g| [g, g, g, 255]).collect()
                }
                jpeg_decoder::PixelFormat::CMYK32 => data
                    .chunks_exact(4)
                    .flat_map(|c| {
                        let k = 255 - c[3];
                        let r = ((u16::from(255 - c[0]) * u16::from(k)) / 255) as u8;
                        let g = ((u16::from(255 - c[1]) * u16::from(k)) / 255) as u8;
                        let b = ((u16::from(255 - c[2]) * u16::from(k)) / 255) as u8;
                        [r, g, b, 255]
                    })
                    .collect(),
                _ => return Err("unsupported jpeg pixel format".to_string()),
            };
            Ok(DecodedImg {
                width: u32::from(info.width),
                height: u32::from(info.height),
                rgba,
            })
        }
        ImagePayload::Svg(_) => Err("SVG image must be vector-expanded before rasterizing".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use markdawn_ast::parse;
    use markdawn_layout::{NoopImageProvider, layout_document};
    use markdawn_style::{DocumentStyle, TemplateVars};

    #[test]
    fn renders_antialiased_svg_paths_and_gradients_in_png() {
        let md = r##"
# SVG Raster Test

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 60" width="120" height="60">
  <defs>
    <linearGradient id="g"><stop offset="0%" stop-color="#e11d48"/><stop offset="100%" stop-color="#2563eb"/></linearGradient>
  </defs>
  <rect x="6" y="6" width="108" height="48" rx="10" fill="url(#g)" stroke="#111827" stroke-width="2.5"/>
  <path d="M20 40 A20 20 0 0160 40" fill="none" stroke="#ffffff" stroke-width="3" stroke-linecap="round"/>
</svg>
"##;
        let doc = parse(md);
        let style = markdawn_style::DocumentStyle::default();
        let fonts = FontSet::standard_sans();
        let paged = layout_document(
            &doc,
            &style,
            &fonts,
            &markdawn_style::TemplateVars::default(),
            &NoopImageProvider,
        );
        let out = render_raster(&paged, &fonts, 120, RasterFormat::Png { continuous: false })
            .expect("SVG PNG render should succeed");
        assert!(out.bytes.starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(out.bytes.len() > 800);
    }

    #[test]
    fn renders_mermaid_flowchart_and_pie_into_png() {
        let md = concat!(
            "```mermaid\nflowchart LR\n  A[Start] --> B((Finish))\n```\n\n",
            "```mermaid\npie\n  \"A\" : 60\n  \"B\" : 40\n```\n"
        );
        let doc = parse(md);
        let style = markdawn_style::DocumentStyle::default();
        let fonts = FontSet::standard_sans();
        let paged = layout_document(
            &doc,
            &style,
            &fonts,
            &markdawn_style::TemplateVars::default(),
            &NoopImageProvider,
        );
        let out = render_raster(&paged, &fonts, 120, RasterFormat::Png { continuous: false })
            .expect("Mermaid PNG render should succeed");
        assert!(out.bytes.starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(out.bytes.len() > 1200);
    }

    #[test]
    fn render_vector_scene_png_encodes_valid_rgba_png() {
        let svg = markdawn_layout::parse_svg(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="30"><rect x="2" y="2" width="56" height="26" fill="#0969da"/></svg>"##,
        )
        .unwrap();
        let fonts = FontSet::standard_sans();
        let scene = svg.compile(Rgba::rgb(0, 0, 0), &fonts);
        let png = render_vector_scene_png(&scene, 60.0, 30.0, Rgba::rgb(255, 255, 255), &fonts, 144).unwrap();
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
        let dec = png::Decoder::new(Cursor::new(png.as_slice()));
        let info = dec.read_info().unwrap().info().clone();
        assert_eq!(info.width, 120);
        assert_eq!(info.height, 60);
    }

    #[test]
    fn renders_valid_png_and_jpeg_and_multipage_zip() {
        let md = "# Export Test\n\nParagraph with `inline code` and **bold** text.\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let doc = parse(md);
        let style = DocumentStyle::preset("github-light");
        let vars = TemplateVars {
            title: "Export Test".into(),
            ..Default::default()
        };
        let fonts = FontSet::standard_sans();
        let paged = layout_document(&doc, &style, &fonts, &vars, &NoopImageProvider);

        // 1. PNG round-trip
        let png_out = render_raster(&paged, &fonts, 96, RasterFormat::Png { continuous: false }).unwrap();
        assert!(png_out.bytes.starts_with(&[0x89, b'P', b'N', b'G']));
        assert_eq!(png_out.extension, "png");
        let dec = png::Decoder::new(Cursor::new(png_out.bytes.as_slice()));
        assert!(dec.read_info().is_ok());

        // 2. JPEG round-trip
        let jpg_out = render_raster(&paged, &fonts, 96, RasterFormat::Jpeg { quality: 88 }).unwrap();
        assert!(jpg_out.bytes.starts_with(&[0xFF, 0xD8]));
        assert!(jpg_out.bytes.ends_with(&[0xFF, 0xD9]));
        let mut jdec = jpeg_decoder::Decoder::new(Cursor::new(jpg_out.bytes.as_slice()));
        assert!(jdec.decode().is_ok());

        // 3. Multi-page ZIP
        let mut long_md = String::from("# Multi\n\n");
        for i in 0..70 {
            long_md.push_str(&format!("Line {i}: verifying multi-page ZIP bundle export.\n\n"));
        }
        let long_doc = parse(&long_md);
        let long_paged = layout_document(&long_doc, &style, &fonts, &vars, &NoopImageProvider);
        assert!(long_paged.pages.len() >= 2);
        let zip_out =
            render_raster(&long_paged, &fonts, 72, RasterFormat::Png { continuous: false }).unwrap();
        assert!(zip_out.is_zip);
        assert_eq!(zip_out.extension, "zip");
        assert!(zip_out.bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]));
    }
}
