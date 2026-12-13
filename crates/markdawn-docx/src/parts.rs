use std::fmt::Write as _;

use markdawn_style::{DocumentStyle, Rgba, TemplateVars};

use crate::xml::{escape_attr, pt_to_half_pt, pt_to_twips, push_xml_text, rgb_hex};

pub struct RelEntry {
    pub id: String,
    pub rel_type: &'static str,
    pub target: String,
    pub external: bool,
}

pub struct WordFonts {
    pub body: String,
    pub heading: String,
    pub mono: String,
}

pub fn resolve_word_fonts(style: &DocumentStyle) -> WordFonts {
    WordFonts {
        body: primary_font_name(&style.body_font, if style.preset_name == "academic-serif" || style.preset_name == "editorial" { "Georgia" } else { "Segoe UI" }),
        heading: primary_font_name(&style.heading_font, if style.preset_name == "academic-serif" { "Georgia" } else { "Segoe UI" }),
        mono: primary_font_name(&style.mono_font, "Consolas"),
    }
}

fn primary_font_name(css_list: &str, fallback: &str) -> String {
    for part in css_list.split(',') {
        let trimmed = part.trim().trim_matches('"').trim_matches('\'').trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "system-ui"
                | "-apple-system"
                | "blinkmacsystemfont"
                | "sans-serif"
                | "serif"
                | "monospace"
                | "ui-monospace"
                | "ui-sans-serif"
                | "ui-serif"
                | "cursive"
                | "fantasy"
        ) {
            continue;
        }
        return trimmed.to_string();
    }
    fallback.to_string()
}

pub fn build_content_types(
    has_png: bool,
    has_jpg: bool,
    has_svg: bool,
    has_footnotes: bool,
    header_parts: &[&str],
    footer_parts: &[&str],
) -> String {
    let mut out = String::with_capacity(2048);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str("\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">");
    out.push_str(r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#);
    out.push_str(r#"<Default Extension="xml" ContentType="application/xml"/>"#);
    if has_png {
        out.push_str(r#"<Default Extension="png" ContentType="image/png"/>"#);
    }
    if has_jpg {
        out.push_str(r#"<Default Extension="jpg" ContentType="image/jpeg"/>"#);
    }
    if has_svg {
        out.push_str(r#"<Default Extension="svg" ContentType="image/svg+xml"/>"#);
    }
    out.push_str(r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#);
    out.push_str(r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#);
    out.push_str(r#"<Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>"#);
    out.push_str(r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>"#);
    out.push_str(r#"<Override PartName="/word/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#);
    if has_footnotes {
        out.push_str(r#"<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>"#);
    }
    for hp in header_parts {
        let _ = write!(
            out,
            "<Override PartName=\"/{hp}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>"
        );
    }
    for fp in footer_parts {
        let _ = write!(
            out,
            "<Override PartName=\"/{fp}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>"
        );
    }
    out.push_str(r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#);
    out.push_str(r#"<Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/>"#);
    out.push_str("</Types>");
    out
}

pub fn build_root_rels() -> String {
    concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        "\n",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>"#,
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>"#,
        r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/>"#,
        r#"</Relationships>"#,
    )
    .to_string()
}

pub fn build_rels_xml(rels: &[RelEntry]) -> String {
    let mut out = String::with_capacity(512 + rels.len() * 128);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str("\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    for r in rels {
        if r.external {
            let _ = write!(
                out,
                "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\" TargetMode=\"External\"/>",
                escape_attr(&r.id),
                r.rel_type,
                escape_attr(&r.target)
            );
        } else {
            let _ = write!(
                out,
                "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"/>",
                escape_attr(&r.id),
                r.rel_type,
                escape_attr(&r.target)
            );
        }
    }
    out.push_str("</Relationships>");
    out
}

pub fn build_core_props(title: &str, author: &str) -> String {
    let mut out = String::with_capacity(512);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str(
        "\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
    );
    out.push_str("<dc:title>");
    push_xml_text(&mut out, title);
    out.push_str("</dc:title><dc:creator>");
    push_xml_text(&mut out, author);
    out.push_str("</dc:creator><cp:lastModifiedBy>");
    push_xml_text(&mut out, if author.is_empty() { "Markdawn" } else { author });
    out.push_str("</cp:lastModifiedBy></cp:coreProperties>");
    out
}

pub fn build_app_props() -> String {
    concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        "\n",
        r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties">"#,
        r#"<Application>Markdawn</Application>"#,
        r#"<AppVersion>1.0</AppVersion>"#,
        r#"</Properties>"#,
    )
    .to_string()
}

pub fn build_settings_xml(style: &DocumentStyle, has_footnotes: bool) -> String {
    let mut out = String::with_capacity(1024);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str(
        "\n<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\">",
    );
    out.push_str("<w:zoom w:percent=\"100\"/>");
    if style.bg != Rgba::rgb(255, 255, 255) {
        out.push_str("<w:displayBackgroundShape/>");
    }
    out.push_str("<w:defaultTabStop w:val=\"720\"/>");
    out.push_str("<w:characterSpacingControl w:val=\"doNotCompress\"/>");
    out.push_str("<w:updateFields w:val=\"true\"/>");
    if has_footnotes {
        out.push_str("<w:footnotePr><w:footnote w:id=\"-1\"/><w:footnote w:id=\"0\"/></w:footnotePr>");
    }
    out.push_str(
        "<w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat>",
    );
    out.push_str(
        "<m:mathPr><m:mathFont m:val=\"Cambria Math\"/><m:brkBin m:val=\"before\"/><m:brkBinSub m:val=\"--\"/><m:smallFrac m:val=\"0\"/><m:dispDef/><m:lMargin m:val=\"0\"/><m:rMargin m:val=\"0\"/><m:defJc m:val=\"centerGroup\"/><m:wrapIndent m:val=\"1440\"/><m:intLim m:val=\"subSup\"/><m:naryLim m:val=\"undOvr\"/></m:mathPr>",
    );
    out.push_str("<w:themeFontLang w:val=\"en-US\"/>");
    out.push_str("</w:settings>");
    out
}

pub fn build_theme_xml(style: &DocumentStyle, fonts: &WordFonts) -> String {
    let fg = rgb_hex(style.fg);
    let bg = rgb_hex(style.bg);
    let accent = rgb_hex(style.accent);
    let link = rgb_hex(style.link);
    let muted = rgb_hex(style.muted);
    let hfont = escape_attr(&fonts.heading);
    let bfont = escape_attr(&fonts.body);
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            "\n",
            r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Markdawn">"#,
            r#"<a:themeElements>"#,
            r#"<a:clrScheme name="Markdawn">"#,
            r#"<a:dk1><a:srgbClr val="{fg}"/></a:dk1>"#,
            r#"<a:lt1><a:srgbClr val="{bg}"/></a:lt1>"#,
            r#"<a:dk2><a:srgbClr val="{muted}"/></a:dk2>"#,
            r#"<a:lt2><a:srgbClr val="{bg}"/></a:lt2>"#,
            r#"<a:accent1><a:srgbClr val="{accent}"/></a:accent1>"#,
            r#"<a:accent2><a:srgbClr val="{link}"/></a:accent2>"#,
            r#"<a:accent3><a:srgbClr val="{muted}"/></a:accent3>"#,
            r#"<a:accent4><a:srgbClr val="{accent}"/></a:accent4>"#,
            r#"<a:accent5><a:srgbClr val="{link}"/></a:accent5>"#,
            r#"<a:accent6><a:srgbClr val="{muted}"/></a:accent6>"#,
            r#"<a:hlink><a:srgbClr val="{link}"/></a:hlink>"#,
            r#"<a:folHlink><a:srgbClr val="{link}"/></a:folHlink>"#,
            r#"</a:clrScheme>"#,
            r#"<a:fontScheme name="Markdawn">"#,
            r#"<a:majorFont><a:latin typeface="{hfont}"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont>"#,
            r#"<a:minorFont><a:latin typeface="{bfont}"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont>"#,
            r#"</a:fontScheme>"#,
            r#"<a:fmtScheme name="Markdawn">"#,
            r#"<a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst>"#,
            r#"<a:lnStyleLst><a:ln w="9525"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="25400"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst>"#,
            r#"<a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst>"#,
            r#"<a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst>"#,
            r#"</a:fmtScheme>"#,
            r#"</a:themeElements>"#,
            r#"</a:theme>"#
        ),
        fg = fg,
        bg = bg,
        accent = accent,
        link = link,
        muted = muted,
        hfont = hfont,
        bfont = bfont
    )
}

pub fn build_styles_xml(style: &DocumentStyle, fonts: &WordFonts) -> String {
    let body_sz = pt_to_half_pt(style.base_font_pt);
    let line_240 = (style.line_height * 240.0).round().clamp(240.0, 720.0) as i32;
    let after_tw = pt_to_twips(style.paragraph_spacing_pt);
    let fg = rgb_hex(style.fg);
    let hcol = rgb_hex(style.heading_color);
    let muted = rgb_hex(style.muted);
    let link = rgb_hex(style.link);
    let bdr = rgb_hex(style.border);
    let bf = escape_attr(&fonts.body);
    let hf = escape_attr(&fonts.heading);

    let mut out = String::with_capacity(6144);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str("\n<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">");

    // docDefaults
    let _ = write!(
        out,
        concat!(
            "<w:docDefaults>",
            "<w:rPrDefault><w:rPr>",
            "<w:rFonts w:ascii=\"{bf}\" w:hAnsi=\"{bf}\" w:cs=\"{bf}\"/>",
            "<w:color w:val=\"{fg}\"/>",
            "<w:sz w:val=\"{body_sz}\"/><w:szCs w:val=\"{body_sz}\"/>",
            "</w:rPr></w:rPrDefault>",
            "<w:pPrDefault><w:pPr><w:spacing w:after=\"{after_tw}\" w:line=\"{line_240}\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>",
            "</w:docDefaults>"
        ),
        bf = bf,
        fg = fg,
        body_sz = body_sz,
        after_tw = after_tw,
        line_240 = line_240
    );

    // Normal
    let _ = write!(
        out,
        "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>"
    );

    // Heading 1..6
    for idx in 0..6usize {
        let lvl = idx + 1;
        let h_sz = pt_to_half_pt(style.base_font_pt * style.heading_scales[idx]);
        let before = pt_to_twips((style.base_font_pt * style.heading_scales[idx] * 0.75).max(6.0));
        let after = pt_to_twips((style.paragraph_spacing_pt * 0.6).max(3.0));
        let bdr_xml = if lvl <= 2 {
            format!("<w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"4\" w:color=\"{bdr}\"/></w:pBdr>")
        } else {
            String::new()
        };
        let _ = write!(
            out,
            concat!(
                "<w:style w:type=\"paragraph\" w:styleId=\"Heading{lvl}\">",
                "<w:name w:val=\"heading {lvl}\"/>",
                "<w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>",
                "<w:pPr><w:keepNext/><w:keepLines/>{bdr_xml}<w:spacing w:before=\"{before}\" w:after=\"{after}\"/><w:outlineLvl w:val=\"{olvl}\"/></w:pPr>",
                "<w:rPr><w:rFonts w:ascii=\"{hf}\" w:hAnsi=\"{hf}\" w:cs=\"{hf}\"/><w:b/><w:bCs/><w:color w:val=\"{hcol}\"/><w:sz w:val=\"{h_sz}\"/><w:szCs w:val=\"{h_sz}\"/></w:rPr>",
                "</w:style>"
            ),
            lvl = lvl,
            bdr_xml = bdr_xml,
            before = before,
            after = after,
            olvl = idx,
            hf = hf,
            hcol = hcol,
            h_sz = h_sz
        );
    }

    // Title & Subtitle (Cover)
    let title_sz = pt_to_half_pt((style.base_font_pt * 2.4).max(20.0));
    let sub_sz = pt_to_half_pt((style.base_font_pt * 1.05).max(10.0));
    let _ = write!(
        out,
        concat!(
            "<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/>",
            "<w:pPr><w:spacing w:before=\"0\" w:after=\"120\"/></w:pPr>",
            "<w:rPr><w:rFonts w:ascii=\"{hf}\" w:hAnsi=\"{hf}\" w:cs=\"{hf}\"/><w:b/><w:bCs/><w:color w:val=\"{hcol}\"/><w:sz w:val=\"{title_sz}\"/><w:szCs w:val=\"{title_sz}\"/></w:rPr></w:style>",
            "<w:style w:type=\"paragraph\" w:styleId=\"Subtitle\"><w:name w:val=\"Subtitle\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/>",
            "<w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"12\" w:space=\"8\" w:color=\"{accent}\"/></w:pBdr><w:spacing w:before=\"0\" w:after=\"240\"/></w:pPr>",
            "<w:rPr><w:color w:val=\"{muted}\"/><w:sz w:val=\"{sub_sz}\"/><w:szCs w:val=\"{sub_sz}\"/></w:rPr></w:style>"
        ),
        hf = hf,
        hcol = hcol,
        title_sz = title_sz,
        accent = rgb_hex(style.accent),
        muted = muted,
        sub_sz = sub_sz
    );

    // TOC Heading & TOC 1..6
    let toc_h_sz = pt_to_half_pt((style.base_font_pt * 1.25).max(12.0));
    let _ = write!(
        out,
        concat!(
            "<w:style w:type=\"paragraph\" w:styleId=\"TOCHeading\"><w:name w:val=\"TOC Heading\"/><w:basedOn w:val=\"Normal\"/>",
            "<w:pPr><w:keepNext/><w:spacing w:before=\"120\" w:after=\"100\"/></w:pPr>",
            "<w:rPr><w:rFonts w:ascii=\"{hf}\" w:hAnsi=\"{hf}\" w:cs=\"{hf}\"/><w:b/><w:bCs/><w:color w:val=\"{hcol}\"/><w:sz w:val=\"{toc_h_sz}\"/><w:szCs w:val=\"{toc_h_sz}\"/></w:rPr></w:style>"
        ),
        hf = hf,
        hcol = hcol,
        toc_h_sz = toc_h_sz
    );
    for lvl in 1..=6usize {
        let indent = (lvl - 1) * 280;
        let _ = write!(
            out,
            concat!(
                "<w:style w:type=\"paragraph\" w:styleId=\"TOC{lvl}\"><w:name w:val=\"toc {lvl}\"/><w:basedOn w:val=\"Normal\"/>",
                "<w:pPr><w:spacing w:before=\"0\" w:after=\"60\"/><w:ind w:left=\"{indent}\"/></w:pPr></w:style>"
            ),
            lvl = lvl,
            indent = indent
        );
    }

    // ListParagraph, Header, Footer, FootnoteText, FootnoteReference, Hyperlink
    let hf_sz = pt_to_half_pt((style.base_font_pt * 0.82).max(8.0));
    let fn_sz = pt_to_half_pt((style.base_font_pt * 0.85).max(8.5));
    let _ = write!(
        out,
        concat!(
            "<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/>",
            "<w:pPr><w:contextualSpacing/></w:pPr></w:style>",
            "<w:style w:type=\"paragraph\" w:styleId=\"Header\"><w:name w:val=\"header\"/><w:basedOn w:val=\"Normal\"/>",
            "<w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>",
            "<w:rPr><w:color w:val=\"{muted}\"/><w:sz w:val=\"{hf_sz}\"/><w:szCs w:val=\"{hf_sz}\"/></w:rPr></w:style>",
            "<w:style w:type=\"paragraph\" w:styleId=\"Footer\"><w:name w:val=\"footer\"/><w:basedOn w:val=\"Normal\"/>",
            "<w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>",
            "<w:rPr><w:color w:val=\"{muted}\"/><w:sz w:val=\"{hf_sz}\"/><w:szCs w:val=\"{hf_sz}\"/></w:rPr></w:style>",
            "<w:style w:type=\"paragraph\" w:styleId=\"FootnoteText\"><w:name w:val=\"footnote text\"/><w:basedOn w:val=\"Normal\"/>",
            "<w:pPr><w:spacing w:after=\"60\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>",
            "<w:rPr><w:sz w:val=\"{fn_sz}\"/><w:szCs w:val=\"{fn_sz}\"/></w:rPr></w:style>",
            "<w:style w:type=\"character\" w:styleId=\"FootnoteReference\"><w:name w:val=\"footnote reference\"/>",
            "<w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr></w:style>",
            "<w:style w:type=\"character\" w:styleId=\"Hyperlink\"><w:name w:val=\"Hyperlink\"/>",
            "<w:rPr><w:color w:val=\"{link}\"/><w:u w:val=\"single\"/></w:rPr></w:style>"
        ),
        muted = muted,
        hf_sz = hf_sz,
        fn_sz = fn_sz,
        link = link
    );

    out.push_str("</w:styles>");
    out
}

pub fn build_numbering_xml(ordered_starts: &[(u32, u8, u32)], fonts: &WordFonts) -> String {
    let bf = escape_attr(&fonts.body);
    let mut out = String::with_capacity(4096);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str("\n<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">");

    // abstractNumId=0: Bullet list (levels 0..8)
    out.push_str("<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>");
    let bullets = ["\u{2022}", "\u{25E6}", "\u{25AA}"];
    for ilvl in 0u8..9 {
        let indent = 360 * (i32::from(ilvl) + 1);
        let glyph = bullets[(ilvl as usize) % bullets.len()];
        let _ = write!(
            out,
            concat!(
                "<w:lvl w:ilvl=\"{ilvl}\">",
                "<w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"{glyph}\"/><w:lvlJc w:val=\"left\"/>",
                "<w:pPr><w:ind w:left=\"{indent}\" w:hanging=\"360\"/></w:pPr>",
                "<w:rPr><w:rFonts w:ascii=\"{bf}\" w:hAnsi=\"{bf}\" w:cs=\"{bf}\"/></w:rPr>",
                "</w:lvl>"
            ),
            ilvl = ilvl,
            glyph = glyph,
            indent = indent,
            bf = bf
        );
    }
    out.push_str("</w:abstractNum>");

    // abstractNumId=1: Ordered decimal list (levels 0..8)
    out.push_str("<w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/>");
    for ilvl in 0u8..9 {
        let indent = 360 * (i32::from(ilvl) + 1);
        let lvl_num = ilvl + 1;
        let _ = write!(
            out,
            concat!(
                "<w:lvl w:ilvl=\"{ilvl}\">",
                "<w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%{lvl_num}.\"/><w:lvlJc w:val=\"left\"/>",
                "<w:pPr><w:ind w:left=\"{indent}\" w:hanging=\"360\"/></w:pPr>",
                "</w:lvl>"
            ),
            ilvl = ilvl,
            lvl_num = lvl_num,
            indent = indent
        );
    }
    out.push_str("</w:abstractNum>");

    // numId=1: shared unordered bullets
    out.push_str("<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>");

    // Fresh numId>=2 per ordered list instance so lists restart cleanly at `start`
    for &(num_id, ilvl, start) in ordered_starts {
        let _ = write!(
            out,
            "<w:num w:numId=\"{num_id}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"{ilvl}\"><w:startOverride w:val=\"{start}\"/></w:lvlOverride></w:num>"
        );
    }

    out.push_str("</w:numbering>");
    out
}

pub fn build_header_xml(
    left_tpl: &str,
    center_tpl: &str,
    right_tpl: &str,
    vars: &TemplateVars,
    style: &DocumentStyle,
    printable_w_twips: i32,
    watermark: Option<&str>,
    fonts: &WordFonts,
) -> String {
    let mut out = String::with_capacity(2048);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str(
        "\n<w:hdr xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\">",
    );
    if let Some(wm) = watermark
        && !wm.trim().is_empty()
    {
        write_watermark_para(&mut out, wm.trim(), style, fonts);
    }
    if !left_tpl.trim().is_empty() || !center_tpl.trim().is_empty() || !right_tpl.trim().is_empty() {
        write_slot_para(&mut out, "Header", left_tpl, center_tpl, right_tpl, vars, style, printable_w_twips, true);
    } else if watermark.is_none() {
        out.push_str("<w:p><w:pPr><w:pStyle w:val=\"Header\"/></w:pPr></w:p>");
    }
    out.push_str("</w:hdr>");
    out
}

pub fn build_footer_xml(
    left_tpl: &str,
    center_tpl: &str,
    right_tpl: &str,
    vars: &TemplateVars,
    style: &DocumentStyle,
    printable_w_twips: i32,
) -> String {
    let mut out = String::with_capacity(1024);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str("\n<w:ftr xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">");
    write_slot_para(&mut out, "Footer", left_tpl, center_tpl, right_tpl, vars, style, printable_w_twips, false);
    out.push_str("</w:ftr>");
    out
}

fn write_watermark_para(out: &mut String, text: &str, style: &DocumentStyle, fonts: &WordFonts) {
    let wm_hex = rgb_hex(style.muted);
    let font_esc = escape_attr(&fonts.heading);
    let text_esc = escape_attr(text);
    let _ = write!(
        out,
        concat!(
            "<w:p><w:pPr><w:pStyle w:val=\"Header\"/></w:pPr><w:r><w:rPr><w:noProof/></w:rPr><w:pict>",
            "<v:shapetype id=\"_x0000_t136\" coordsize=\"21600,21600\" o:spt=\"136\" adj=\"10800\" path=\"m@7,l@8,m@5,21600l@6,21600e\">",
            "<v:formulas><v:f eqn=\"sum #0 0 10800\"/><v:f eqn=\"prod #0 2 1\"/><v:f eqn=\"sum 21600 0 @1\"/><v:f eqn=\"sum 0 0 @2\"/><v:f eqn=\"sum 21600 0 @3\"/><v:f eqn=\"if @0 @3 0\"/><v:f eqn=\"if @0 21600 @1\"/><v:f eqn=\"if @0 0 @2\"/><v:f eqn=\"if @0 @4 21600\"/><v:f eqn=\"mid @5 @6\"/><v:f eqn=\"mid @8 @5\"/><v:f eqn=\"mid @7 @8\"/><v:f eqn=\"mid @6 @7\"/><v:f eqn=\"sum @6 0 @5\"/></v:formulas>",
            "<v:path textpathok=\"t\" o:connecttype=\"custom\" o:connectlocs=\"@9,0;@10,10800;@11,21600;@12,10800\" o:connectangles=\"270,180,90,0\"/>",
            "<v:textpath on=\"t\" fitshape=\"t\"/>",
            "<v:handles><v:h position=\"#0,bottomRight\" xrange=\"6629,14971\"/></v:handles>",
            "<o:lock v:ext=\"edit\" text=\"t\" shapetype=\"t\"/></v:shapetype>",
            "<v:shape id=\"PowerPlusWaterMarkObject1\" o:spid=\"_x0000_s1025\" type=\"#_x0000_t136\" ",
            "style=\"position:absolute;margin-left:0;margin-top:0;width:468pt;height:117pt;rotation:315;z-index:-251657216;mso-position-horizontal:center;mso-position-horizontal-relative:margin;mso-position-vertical:center;mso-position-vertical-relative:margin\" ",
            "o:allowincell=\"f\" fillcolor=\"#{wm_hex}\" stroked=\"f\">",
            "<v:fill opacity=\".20\"/>",
            "<v:textpath style=\"font-family:&quot;{font_esc}&quot;;font-size:1pt\" string=\"{text_esc}\"/>",
            "</v:shape></w:pict></w:r></w:p>"
        ),
        wm_hex = wm_hex,
        font_esc = font_esc,
        text_esc = text_esc
    );
}

#[allow(clippy::too_many_arguments)]
fn write_slot_para(
    out: &mut String,
    p_style: &str,
    left_tpl: &str,
    center_tpl: &str,
    right_tpl: &str,
    vars: &TemplateVars,
    style: &DocumentStyle,
    printable_w_twips: i32,
    is_header: bool,
) {
    let center_pos = (printable_w_twips / 2).max(720);
    let right_pos = printable_w_twips.max(1440);
    let bdr_color = rgb_hex(style.border);
    let bdr = if is_header {
        format!("<w:pBdr><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"4\" w:color=\"{bdr_color}\"/></w:pBdr>")
    } else {
        format!("<w:pBdr><w:top w:val=\"single\" w:sz=\"4\" w:space=\"4\" w:color=\"{bdr_color}\"/></w:pBdr>")
    };
    let _ = write!(
        out,
        "<w:p><w:pPr><w:pStyle w:val=\"{p_style}\"/>{bdr}<w:tabs><w:tab w:val=\"center\" w:pos=\"{center_pos}\"/><w:tab w:val=\"right\" w:pos=\"{right_pos}\"/></w:tabs></w:pPr>"
    );
    write_template_runs(out, left_tpl, vars);
    if !center_tpl.trim().is_empty() || !right_tpl.trim().is_empty() {
        out.push_str("<w:r><w:tab/></w:r>");
        write_template_runs(out, center_tpl, vars);
    }
    if !right_tpl.trim().is_empty() {
        out.push_str("<w:r><w:tab/></w:r>");
        write_template_runs(out, right_tpl, vars);
    }
    out.push_str("</w:p>");
}

fn write_template_runs(out: &mut String, tpl: &str, vars: &TemplateVars) {
    let expanded = tpl
        .replace("{title}", &vars.title)
        .replace("{author}", &vars.author)
        .replace("{date}", &vars.date)
        .replace("{filename}", &vars.filename);

    let mut rest = expanded.as_str();
    while !rest.is_empty() {
        let p_idx = rest.find("{page}");
        let ps_idx = rest.find("{pages}");
        let next = match (p_idx, ps_idx) {
            (Some(a), Some(b)) => Some((a.min(b), a <= b)),
            (Some(a), None) => Some((a, true)),
            (None, Some(b)) => Some((b, false)),
            (None, None) => None,
        };
        match next {
            Some((idx, is_page)) => {
                if idx > 0 {
                    out.push_str("<w:r><w:t xml:space=\"preserve\">");
                    push_xml_text(out, &rest[..idx]);
                    out.push_str("</w:t></w:r>");
                }
                let instr = if is_page { " PAGE " } else { " NUMPAGES " };
                let _ = write!(
                    out,
                    "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\">{instr}</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
                );
                let tok_len = if is_page { "{page}".len() } else { "{pages}".len() };
                rest = &rest[idx + tok_len..];
            }
            None => {
                out.push_str("<w:r><w:t xml:space=\"preserve\">");
                push_xml_text(out, rest);
                out.push_str("</w:t></w:r>");
                break;
            }
        }
    }
}
