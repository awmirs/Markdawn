use std::collections::BTreeMap;

use markdawn_ast::parse;
use markdawn_docx::render_docx;
use markdawn_html::{
    base64_encode, infer_document_title, render_preview_with_fonts,
    render_standalone_html_with_fonts,
};
use markdawn_layout::layout_document;
use markdawn_pdf::render_pdf;
use markdawn_raster::{RasterFormat, render_raster};
use markdawn_style::TemplateVars;
use openidea_plugin::{Error, Invocation};

use markdawn_font::FontSet;
use markdawn_style::DocumentStyle;

use crate::assets::ProjectAssets;
use crate::settings::{apply_doc_and_ui_overrides, resolve_style};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Html,
    Pdf,
    Docx,
    Png,
    Jpg,
}

impl ExportFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Html => "HTML",
            Self::Pdf => "PDF",
            Self::Docx => "DOCX",
            Self::Png => "PNG",
            Self::Jpg => "JPG",
        }
    }

    pub fn from_command_or_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "export.html" | "html" => Some(Self::Html),
            "export.pdf" | "pdf" => Some(Self::Pdf),
            "export.docx" | "docx" => Some(Self::Docx),
            "export.png" | "png" => Some(Self::Png),
            "export.jpg" | "jpg" | "jpeg" => Some(Self::Jpg),
            _ => None,
        }
    }
}

pub struct ExportArtifact {
    pub filename: String,
    pub bytes: Vec<u8>,
    pub is_utf8: bool,
    pub summary: String,
}

#[allow(dead_code)]
pub fn build_preview_payload(
    ctx: &Invocation,
    doc_path: Option<&str>,
    doc_name: &str,
    text: &str,
    overrides: Option<&BTreeMap<String, String>>,
) -> String {
    let parsed = parse(text);
    let style = resolve_style(ctx, doc_path, &parsed, overrides);
    build_preview_with_style(ctx, doc_path, doc_name, text, &parsed, &style)
}

pub fn build_preview_payload_cached(
    ctx: &Invocation,
    doc_path: Option<&str>,
    doc_name: &str,
    text: &str,
    base_style: &DocumentStyle,
    overrides: Option<&BTreeMap<String, String>>,
) -> String {
    let parsed = parse(text);
    let style = apply_doc_and_ui_overrides(base_style, &parsed, overrides);
    build_preview_with_style(ctx, doc_path, doc_name, text, &parsed, &style)
}

fn build_preview_with_style(
    ctx: &Invocation,
    doc_path: Option<&str>,
    doc_name: &str,
    text: &str,
    parsed: &markdawn_ast::Document,
    style: &DocumentStyle,
) -> String {
    let assets = ProjectAssets::new(ctx.project(), doc_path, style.inline_images);
    // HTML preview uses browser CSS fonts; skip parsing 2.4 MB of TTF glyph tables on preview.
    let fonts = if style.preset_name == "academic-serif" {
        FontSet::standard_serif()
    } else {
        FontSet::standard_sans()
    };
    let vars = build_template_vars(parsed, doc_name);
    let preview = render_preview_with_fonts(parsed, style, &vars, &assets, &fonts);
    let words = text.split_whitespace().count();
    let line_count = text.bytes().filter(|&b| b == b'\n').count() + 1;
    let stats = format!("{words} words • {} blocks", parsed.blocks.len());

    format!(
        r#"{{"kind":"preview","docName":"{}","css":"{}","html":"{}","stats":"{}","lineCount":{line_count}}}"#,
        escape_json(doc_name),
        escape_json(&preview.css),
        escape_json(&preview.body_html),
        escape_json(&stats),
    )
}

pub fn export_document(
    ctx: &Invocation,
    format: ExportFormat,
    doc_path: Option<&str>,
    doc_name: &str,
    text: &str,
    overrides: Option<&BTreeMap<String, String>>,
    custom_ttf: Option<&[u8]>,
) -> Result<ExportArtifact, Error> {
    let parsed = parse(text);
    let style = resolve_style(ctx, doc_path, &parsed, overrides);
    let assets = ProjectAssets::new(ctx.project(), doc_path, style.inline_images);
    let vars = build_template_vars(&parsed, doc_name);
    let stem = derive_stem(doc_path.unwrap_or(doc_name));

    match format {
        ExportFormat::Html => {
            let fonts = assets.load_font_set(&style, custom_ttf);
            let html = render_standalone_html_with_fonts(&parsed, &style, &vars, &assets, &fonts);
            let len = html.len();
            Ok(ExportArtifact {
                filename: format!("{stem}.html"),
                bytes: html.into_bytes(),
                is_utf8: true,
                summary: format!("Generated HTML5 ({len} bytes)"),
            })
        }
        ExportFormat::Pdf => {
            let fonts = assets.load_font_set(&style, custom_ttf);
            let paged = layout_document(&parsed, &style, &fonts, &vars, &assets);
            let bytes = render_pdf(&paged, &fonts).map_err(Error::Failed)?;
            Ok(ExportArtifact {
                filename: format!("{stem}.pdf"),
                bytes: bytes.clone(),
                is_utf8: false,
                summary: format!(
                    "Generated PDF ({} pages, {} bytes)",
                    paged.pages.len(),
                    bytes.len()
                ),
            })
        }
        ExportFormat::Docx => {
            let fonts = assets.load_font_set(&style, custom_ttf);
            let bytes = render_docx(&parsed, &style, &fonts, &vars, &assets)
                .map_err(Error::Failed)?;
            Ok(ExportArtifact {
                filename: format!("{stem}.docx"),
                summary: format!("Generated DOCX ({} bytes)", bytes.len()),
                bytes,
                is_utf8: false,
            })
        }
        ExportFormat::Png => {
            let fonts = assets.load_font_set(&style, custom_ttf);
            let paged = layout_document(&parsed, &style, &fonts, &vars, &assets);
            let out = render_raster(
                &paged,
                &fonts,
                style.dpi,
                RasterFormat::Png {
                    continuous: style.png_continuous,
                },
            )
            .map_err(Error::Failed)?;
            Ok(ExportArtifact {
                filename: format!("{stem}.{}", out.extension),
                summary: format!(
                    "Generated PNG ({} pages, {} bytes)",
                    out.page_count,
                    out.bytes.len()
                ),
                bytes: out.bytes,
                is_utf8: false,
            })
        }
        ExportFormat::Jpg => {
            let fonts = assets.load_font_set(&style, custom_ttf);
            let paged = layout_document(&parsed, &style, &fonts, &vars, &assets);
            let out = render_raster(
                &paged,
                &fonts,
                style.dpi,
                RasterFormat::Jpeg {
                    quality: style.jpg_quality,
                },
            )
            .map_err(Error::Failed)?;
            Ok(ExportArtifact {
                filename: format!("{stem}.{}", out.extension),
                summary: format!(
                    "Generated JPG ({} pages, {} bytes)",
                    out.page_count,
                    out.bytes.len()
                ),
                bytes: out.bytes,
                is_utf8: false,
            })
        }
    }
}

pub fn build_export_ready_json(artifact: &ExportArtifact) -> String {
    if artifact.is_utf8 {
        let utf8 = String::from_utf8_lossy(&artifact.bytes);
        format!(
            r#"{{"kind":"export_ready","filename":"{}","encoding":"utf8","data":"{}"}}"#,
            escape_json(&artifact.filename),
            escape_json(&utf8),
        )
    } else {
        let b64 = base64_encode(&artifact.bytes);
        format!(
            r#"{{"kind":"export_ready","filename":"{}","encoding":"base64","data":"{}"}}"#,
            escape_json(&artifact.filename),
            b64,
        )
    }
}

fn build_template_vars(parsed: &markdawn_ast::Document, doc_name: &str) -> TemplateVars {
    let stem = derive_stem(doc_name);
    TemplateVars {
        title: infer_document_title(parsed, &stem),
        author: parsed
            .front_matter
            .as_ref()
            .and_then(|fm| fm.author.clone())
            .unwrap_or_default(),
        date: parsed
            .front_matter
            .as_ref()
            .and_then(|fm| fm.date.clone())
            .unwrap_or_default(),
        filename: doc_name.to_string(),
        page: 1,
        pages: 1,
    }
}

pub fn derive_stem(path_or_name: &str) -> String {
    let normalized = path_or_name.replace('\\', "/");
    let name = normalized
        .rsplit('/')
        .next()
        .unwrap_or("document");
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    if stem.is_empty() {
        "document".to_string()
    } else {
        stem.to_string()
    }
}

pub fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub enum WebRequest {
    Ready {
        skip_preview: bool,
        overrides: BTreeMap<String, String>,
    },
    RenderPreview {
        name: Option<String>,
        text: Option<String>,
        overrides: BTreeMap<String, String>,
    },
    Export {
        format: ExportFormat,
        name: Option<String>,
        text: Option<String>,
        overrides: BTreeMap<String, String>,
    },
    LoadFont {
        name: String,
        base64: String,
    },
    SetSyncScroll {
        enabled: bool,
    },
    ScrollEditor {
        line: u32,
    },
    IndexFiles,
}

pub fn parse_web_request(raw: &str) -> Option<WebRequest> {
    let top = parse_json_flat_object(raw)?;
    let kind = top.get("kind")?.as_str();
    match kind {
        "ready" => Some(WebRequest::Ready {
            skip_preview: top.get("skipPreview").is_some_and(|v| v == "true"),
            overrides: top
                .get("overrides")
                .and_then(|s| parse_json_flat_object(s))
                .unwrap_or_default(),
        }),
        "render_preview" => Some(WebRequest::RenderPreview {
            name: top.get("name").cloned(),
            text: top.get("text").cloned(),
            overrides: top
                .get("overrides")
                .and_then(|s| parse_json_flat_object(s))
                .unwrap_or_default(),
        }),
        "export" => {
            let fmt = ExportFormat::from_command_or_name(top.get("format")?)?;
            Some(WebRequest::Export {
                format: fmt,
                name: top.get("name").cloned(),
                text: top.get("text").cloned(),
                overrides: top
                    .get("overrides")
                    .and_then(|s| parse_json_flat_object(s))
                    .unwrap_or_default(),
            })
        }
        "load_font" => Some(WebRequest::LoadFont {
            name: top.get("name").cloned().unwrap_or_else(|| "custom.ttf".into()),
            base64: top.get("base64").cloned().unwrap_or_default(),
        }),
        "set_sync_scroll" => Some(WebRequest::SetSyncScroll {
            enabled: top.get("enabled").is_some_and(|v| v == "true"),
        }),
        "scroll_editor" => Some(WebRequest::ScrollEditor {
            line: top
                .get("line")
                .and_then(|v| v.parse::<f64>().ok())
                .map(|n| n.max(0.0).round() as u32)
                .unwrap_or(0),
        }),
        "index_files" => Some(WebRequest::IndexFiles),
        _ => None,
    }
}

pub fn parse_json_flat_object(src: &str) -> Option<BTreeMap<String, String>> {
    let bytes = src.as_bytes();
    let mut i = skip_ws(bytes, 0);
    if bytes.get(i).copied() != Some(b'{') {
        return None;
    }
    i += 1;
    let mut map = BTreeMap::new();

    loop {
        i = skip_ws(bytes, i);
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'}' {
            return Some(map);
        }
        if bytes[i] == b',' {
            i += 1;
            continue;
        }
        let (key, after_key) = parse_json_string(src, i)?;
        i = skip_ws(bytes, after_key);
        if bytes.get(i).copied() != Some(b':') {
            return None;
        }
        i = skip_ws(bytes, i + 1);
        if i >= bytes.len() {
            return None;
        }
        let (val, after_val) = match bytes[i] {
            b'"' => parse_json_string(src, i)?,
            b'{' | b'[' => {
                let close = if bytes[i] == b'{' { b'}' } else { b']' };
                let end = skip_balanced(src, i, bytes[i], close)?;
                (src[i..end].to_string(), end)
            }
            _ => {
                let start = i;
                while i < bytes.len() && !matches!(bytes[i], b',' | b'}' | b' ' | b'\n' | b'\r' | b'\t') {
                    i += 1;
                }
                (src[start..i].to_string(), i)
            }
        };
        map.insert(key, val);
        i = after_val;
    }
    None
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_balanced(src: &str, start: usize, open: u8, close: u8) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let (_, next) = parse_json_string(src, i)?;
            i = next;
            continue;
        }
        if bytes[i] == open {
            depth += 1;
        } else if bytes[i] == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(i + 1);
            }
        }
        i += src[i..].chars().next()?.len_utf8();
    }
    None
}

fn parse_json_string(src: &str, start: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    if bytes.get(start).copied() != Some(b'"') {
        return None;
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((out, i + 1)),
            b'\\' => {
                i += 1;
                let esc = *bytes.get(i)?;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = src.get(i + 1..i + 5)?;
                        let code = u32::from_str_radix(hex, 16).ok()?;
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                        i += 4;
                    }
                    other => out.push(other as char),
                }
                i += 1;
            }
            _ => {
                let ch = src[i..].chars().next()?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    None
}

pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() / 4) * 3);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        if b.is_ascii_whitespace() || b == b'=' {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}
