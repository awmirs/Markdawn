use std::fmt::Write as _;

use markdawn_style::Rgba;

pub fn pt_to_twips(pt: f32) -> i32 {
    (pt * 20.0).round() as i32
}

pub fn pt_to_half_pt(pt: f32) -> u32 {
    (pt * 2.0).round().max(2.0) as u32
}

pub fn pt_to_emu(pt: f32) -> i64 {
    (f64::from(pt) * 12_700.0).round() as i64
}

pub fn rgb_hex(c: Rgba) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

pub fn is_valid_xml_char(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

pub fn push_xml_text(out: &mut String, s: &str) {
    for ch in s.chars() {
        if !is_valid_xml_char(ch) {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

pub fn push_xml_attr(out: &mut String, s: &str) {
    for ch in s.chars() {
        if !is_valid_xml_char(ch) {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
}

pub fn escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    push_xml_attr(&mut out, s);
    out
}

#[derive(Debug, Clone)]
pub struct BorderEdge {
    pub val: &'static str,
    pub sz: u32,
    pub space: u32,
    pub color: String,
}

impl BorderEdge {
    pub fn single(sz_eighth_pt: u32, space_pt: u32, color: Rgba) -> Self {
        Self {
            val: "single",
            sz: sz_eighth_pt,
            space: space_pt,
            color: rgb_hex(color),
        }
    }

    fn write_xml(&self, out: &mut String, tag: &str) {
        let _ = write!(
            out,
            "<{tag} w:val=\"{}\" w:sz=\"{}\" w:space=\"{}\" w:color=\"{}\"/>",
            self.val, self.sz, self.space, self.color
        );
    }
}

#[derive(Debug, Clone, Default)]
pub struct PBdr {
    pub top: Option<BorderEdge>,
    pub left: Option<BorderEdge>,
    pub bottom: Option<BorderEdge>,
    pub right: Option<BorderEdge>,
    pub between: Option<BorderEdge>,
}

impl PBdr {
    pub fn write_xml(&self, out: &mut String) {
        if self.top.is_none()
            && self.left.is_none()
            && self.bottom.is_none()
            && self.right.is_none()
            && self.between.is_none()
        {
            return;
        }
        out.push_str("<w:pBdr>");
        if let Some(ref b) = self.top {
            b.write_xml(out, "w:top");
        }
        if let Some(ref b) = self.left {
            b.write_xml(out, "w:left");
        }
        if let Some(ref b) = self.bottom {
            b.write_xml(out, "w:bottom");
        }
        if let Some(ref b) = self.right {
            b.write_xml(out, "w:right");
        }
        if let Some(ref b) = self.between {
            b.write_xml(out, "w:between");
        }
        out.push_str("</w:pBdr>");
    }
}

#[derive(Debug, Clone)]
pub struct TabStop {
    pub val: &'static str,
    pub pos_twips: i32,
    pub leader: Option<&'static str>,
}

#[derive(Debug, Clone, Default)]
pub struct PSpacing {
    pub before: Option<i32>,
    pub after: Option<i32>,
    pub line: Option<i32>,
    pub line_rule: Option<&'static str>,
}

#[derive(Debug, Clone, Default)]
pub struct PInd {
    pub left: Option<i32>,
    pub right: Option<i32>,
    pub hanging: Option<i32>,
    pub first_line: Option<i32>,
}

/// Canonical ECMA-376 `CT_RPr` builder (strict child order).
#[derive(Debug, Clone, Default)]
pub struct RPr {
    pub r_style: Option<String>,
    pub fonts: Option<(String, String, String)>, // ascii, hAnsi, cs
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub color: Option<String>,
    pub sz: Option<u32>,
    pub u: Option<&'static str>,
    pub shd_fill: Option<String>,
    pub vert_align: Option<&'static str>,
}

impl RPr {
    pub fn is_empty(&self) -> bool {
        self.r_style.is_none()
            && self.fonts.is_none()
            && !self.bold
            && !self.italic
            && !self.strike
            && self.color.is_none()
            && self.sz.is_none()
            && self.u.is_none()
            && self.shd_fill.is_none()
            && self.vert_align.is_none()
    }

    pub fn write_xml(&self, out: &mut String) {
        if self.is_empty() {
            return;
        }
        out.push_str("<w:rPr>");
        if let Some(ref rs) = self.r_style {
            let _ = write!(out, "<w:rStyle w:val=\"{}\"/>", escape_attr(rs));
        }
        if let Some((ref ascii, ref hansi, ref cs)) = self.fonts {
            let _ = write!(
                out,
                "<w:rFonts w:ascii=\"{}\" w:hAnsi=\"{}\" w:cs=\"{}\"/>",
                escape_attr(ascii),
                escape_attr(hansi),
                escape_attr(cs)
            );
        }
        if self.bold {
            out.push_str("<w:b/><w:bCs/>");
        }
        if self.italic {
            out.push_str("<w:i/><w:iCs/>");
        }
        if self.strike {
            out.push_str("<w:strike/>");
        }
        if let Some(ref col) = self.color {
            let _ = write!(out, "<w:color w:val=\"{col}\"/>");
        }
        if let Some(sz) = self.sz {
            let _ = write!(out, "<w:sz w:val=\"{sz}\"/><w:szCs w:val=\"{sz}\"/>");
        }
        if let Some(u) = self.u {
            let _ = write!(out, "<w:u w:val=\"{u}\"/>");
        }
        if let Some(ref fill) = self.shd_fill {
            let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
        }
        if let Some(va) = self.vert_align {
            let _ = write!(out, "<w:vertAlign w:val=\"{va}\"/>");
        }
        out.push_str("</w:rPr>");
    }
}

/// Canonical ECMA-376 `CT_PPr` builder (strict child order).
#[derive(Debug, Clone, Default)]
pub struct PPr {
    pub p_style: Option<String>,
    pub keep_next: bool,
    pub keep_lines: bool,
    pub page_break_before: bool,
    pub widow_control: Option<bool>,
    pub num_pr: Option<(u32, u8)>, // (num_id, ilvl)
    pub p_bdr: Option<PBdr>,
    pub shd_fill: Option<String>,
    pub tabs: Vec<TabStop>,
    pub spacing: Option<PSpacing>,
    pub ind: Option<PInd>,
    pub jc: Option<&'static str>,
    pub outline_lvl: Option<u8>,
    pub r_pr: Option<RPr>,
}

impl PPr {
    pub fn is_empty(&self) -> bool {
        self.p_style.is_none()
            && !self.keep_next
            && !self.keep_lines
            && !self.page_break_before
            && self.widow_control.is_none()
            && self.num_pr.is_none()
            && self.p_bdr.is_none()
            && self.shd_fill.is_none()
            && self.tabs.is_empty()
            && self.spacing.is_none()
            && self.ind.is_none()
            && self.jc.is_none()
            && self.outline_lvl.is_none()
            && self.r_pr.as_ref().is_none_or(RPr::is_empty)
    }

    pub fn write_xml(&self, out: &mut String) {
        if self.is_empty() {
            return;
        }
        out.push_str("<w:pPr>");
        if let Some(ref ps) = self.p_style {
            let _ = write!(out, "<w:pStyle w:val=\"{}\"/>", escape_attr(ps));
        }
        if self.keep_next {
            out.push_str("<w:keepNext/>");
        }
        if self.keep_lines {
            out.push_str("<w:keepLines/>");
        }
        if self.page_break_before {
            out.push_str("<w:pageBreakBefore/>");
        }
        if let Some(wc) = self.widow_control {
            let v = if wc { "1" } else { "0" };
            let _ = write!(out, "<w:widowControl w:val=\"{v}\"/>");
        }
        if let Some((num_id, ilvl)) = self.num_pr {
            let _ = write!(
                out,
                "<w:numPr><w:ilvl w:val=\"{ilvl}\"/><w:numId w:val=\"{num_id}\"/></w:numPr>"
            );
        }
        if let Some(ref bdr) = self.p_bdr {
            bdr.write_xml(out);
        }
        if let Some(ref fill) = self.shd_fill {
            let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
        }
        if !self.tabs.is_empty() {
            out.push_str("<w:tabs>");
            for t in &self.tabs {
                if let Some(ldr) = t.leader {
                    let _ = write!(
                        out,
                        "<w:tab w:val=\"{}\" w:leader=\"{ldr}\" w:pos=\"{}\"/>",
                        t.val, t.pos_twips
                    );
                } else {
                    let _ = write!(out, "<w:tab w:val=\"{}\" w:pos=\"{}\"/>", t.val, t.pos_twips);
                }
            }
            out.push_str("</w:tabs>");
        }
        if let Some(ref sp) = self.spacing {
            out.push_str("<w:spacing");
            if let Some(b) = sp.before {
                let _ = write!(out, " w:before=\"{b}\"");
            }
            if let Some(a) = sp.after {
                let _ = write!(out, " w:after=\"{a}\"");
            }
            if let Some(l) = sp.line {
                let _ = write!(out, " w:line=\"{l}\"");
            }
            if let Some(lr) = sp.line_rule {
                let _ = write!(out, " w:lineRule=\"{lr}\"");
            }
            out.push_str("/>");
        }
        if let Some(ref ind) = self.ind {
            out.push_str("<w:ind");
            if let Some(l) = ind.left {
                let _ = write!(out, " w:left=\"{l}\"");
            }
            if let Some(r) = ind.right {
                let _ = write!(out, " w:right=\"{r}\"");
            }
            if let Some(h) = ind.hanging {
                let _ = write!(out, " w:hanging=\"{h}\"");
            }
            if let Some(f) = ind.first_line {
                let _ = write!(out, " w:firstLine=\"{f}\"");
            }
            out.push_str("/>");
        }
        if let Some(jc) = self.jc {
            let _ = write!(out, "<w:jc w:val=\"{jc}\"/>");
        }
        if let Some(lvl) = self.outline_lvl {
            let _ = write!(out, "<w:outlineLvl w:val=\"{lvl}\"/>");
        }
        if let Some(ref rpr) = self.r_pr {
            rpr.write_xml(out);
        }
        out.push_str("</w:pPr>");
    }
}

#[derive(Debug, Clone, Default)]
pub struct TblBorders {
    pub top: Option<BorderEdge>,
    pub left: Option<BorderEdge>,
    pub bottom: Option<BorderEdge>,
    pub right: Option<BorderEdge>,
    pub inside_h: Option<BorderEdge>,
    pub inside_v: Option<BorderEdge>,
}

impl TblBorders {
    pub fn write_xml(&self, out: &mut String, tag: &str) {
        out.push('<');
        out.push_str(tag);
        out.push('>');
        if let Some(ref b) = self.top {
            b.write_xml(out, "w:top");
        }
        if let Some(ref b) = self.left {
            b.write_xml(out, "w:left");
        }
        if let Some(ref b) = self.bottom {
            b.write_xml(out, "w:bottom");
        }
        if let Some(ref b) = self.right {
            b.write_xml(out, "w:right");
        }
        if let Some(ref b) = self.inside_h {
            b.write_xml(out, "w:insideH");
        }
        if let Some(ref b) = self.inside_v {
            b.write_xml(out, "w:insideV");
        }
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CellMargins {
    pub top: i32,
    pub left: i32,
    pub bottom: i32,
    pub right: i32,
}

impl CellMargins {
    pub fn write_xml(&self, out: &mut String, tag: &str) {
        let _ = write!(
            out,
            "<{tag}><w:top w:w=\"{}\" w:type=\"dxa\"/><w:left w:w=\"{}\" w:type=\"dxa\"/><w:bottom w:w=\"{}\" w:type=\"dxa\"/><w:right w:w=\"{}\" w:type=\"dxa\"/></{tag}>",
            self.top, self.left, self.bottom, self.right
        );
    }
}

/// Canonical ECMA-376 `CT_TblPr` builder.
#[derive(Debug, Clone, Default)]
pub struct TblPr {
    pub tbl_w: Option<i32>,
    pub jc: Option<&'static str>,
    pub tbl_ind: Option<i32>,
    pub borders: Option<TblBorders>,
    pub shd_fill: Option<String>,
    pub fixed_layout: bool,
    pub cell_mar: Option<CellMargins>,
}

impl TblPr {
    pub fn write_xml(&self, out: &mut String) {
        out.push_str("<w:tblPr>");
        if let Some(w) = self.tbl_w {
            let _ = write!(out, "<w:tblW w:w=\"{w}\" w:type=\"dxa\"/>");
        }
        if let Some(jc) = self.jc {
            let _ = write!(out, "<w:jc w:val=\"{jc}\"/>");
        }
        if let Some(ind) = self.tbl_ind {
            let _ = write!(out, "<w:tblInd w:w=\"{ind}\" w:type=\"dxa\"/>");
        }
        if let Some(ref b) = self.borders {
            b.write_xml(out, "w:tblBorders");
        }
        if let Some(ref fill) = self.shd_fill {
            let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
        }
        if self.fixed_layout {
            out.push_str("<w:tblLayout w:type=\"fixed\"/>");
        }
        if let Some(ref cm) = self.cell_mar {
            cm.write_xml(out, "w:tblCellMar");
        }
        out.push_str("</w:tblPr>");
    }
}

/// Canonical ECMA-376 `CT_TrPr` builder.
#[derive(Debug, Clone, Default)]
pub struct TrPr {
    pub cant_split: bool,
    pub tbl_header: bool,
}

impl TrPr {
    pub fn write_xml(&self, out: &mut String) {
        if !self.cant_split && !self.tbl_header {
            return;
        }
        out.push_str("<w:trPr>");
        if self.cant_split {
            out.push_str("<w:cantSplit/>");
        }
        if self.tbl_header {
            out.push_str("<w:tblHeader/>");
        }
        out.push_str("</w:trPr>");
    }
}

/// Canonical ECMA-376 `CT_TcPr` builder.
#[derive(Debug, Clone, Default)]
pub struct TcPr {
    pub tc_w: Option<i32>,
    pub borders: Option<TblBorders>,
    pub shd_fill: Option<String>,
    pub tc_mar: Option<CellMargins>,
    pub v_align: Option<&'static str>,
}

impl TcPr {
    pub fn write_xml(&self, out: &mut String) {
        out.push_str("<w:tcPr>");
        if let Some(w) = self.tc_w {
            let _ = write!(out, "<w:tcW w:w=\"{w}\" w:type=\"dxa\"/>");
        }
        if let Some(ref b) = self.borders {
            b.write_xml(out, "w:tcBorders");
        }
        if let Some(ref fill) = self.shd_fill {
            let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
        }
        if let Some(ref cm) = self.tc_mar {
            cm.write_xml(out, "w:tcMar");
        }
        if let Some(va) = self.v_align {
            let _ = write!(out, "<w:vAlign w:val=\"{va}\"/>");
        }
        out.push_str("</w:tcPr>");
    }
}

/// Canonical ECMA-376 `CT_SectPr` builder.
#[derive(Debug, Clone, Default)]
pub struct SectPr {
    pub header_refs: Vec<(&'static str, String)>, // (type: "default"|"first", rId)
    pub footer_refs: Vec<(&'static str, String)>,
    pub pg_w_twips: i32,
    pub pg_h_twips: i32,
    pub landscape: bool,
    pub top_twips: i32,
    pub right_twips: i32,
    pub bottom_twips: i32,
    pub left_twips: i32,
    pub header_dist_twips: i32,
    pub footer_dist_twips: i32,
    pub title_pg: bool,
}

impl SectPr {
    pub fn write_xml(&self, out: &mut String) {
        out.push_str("<w:sectPr>");
        for (kind, rid) in &self.header_refs {
            let _ = write!(out, "<w:headerReference w:type=\"{kind}\" r:id=\"{rid}\"/>");
        }
        for (kind, rid) in &self.footer_refs {
            let _ = write!(out, "<w:footerReference w:type=\"{kind}\" r:id=\"{rid}\"/>");
        }
        out.push_str("<w:footnotePr><w:numFmt w:val=\"decimal\"/></w:footnotePr>");
        if self.landscape {
            let _ = write!(
                out,
                "<w:pgSz w:w=\"{}\" w:h=\"{}\" w:orient=\"landscape\"/>",
                self.pg_w_twips, self.pg_h_twips
            );
        } else {
            let _ = write!(
                out,
                "<w:pgSz w:w=\"{}\" w:h=\"{}\"/>",
                self.pg_w_twips, self.pg_h_twips
            );
        }
        let _ = write!(
            out,
            "<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/>",
            self.top_twips,
            self.right_twips,
            self.bottom_twips,
            self.left_twips,
            self.header_dist_twips,
            self.footer_dist_twips
        );
        out.push_str("<w:cols w:space=\"708\"/>");
        if self.title_pg {
            out.push_str("<w:titlePg/>");
        }
        out.push_str("<w:docGrid w:linePitch=\"360\"/>");
        out.push_str("</w:sectPr>");
    }
}

pub fn write_run_text(out: &mut String, text: &str, rpr: Option<&RPr>) {
    out.push_str("<w:r>");
    if let Some(r) = rpr {
        r.write_xml(out);
    }
    out.push_str("<w:t xml:space=\"preserve\">");
    push_xml_text(out, text);
    out.push_str("</w:t></w:r>");
}
