#![forbid(unsafe_code)]

pub mod css;
pub mod path;
pub mod types;
pub mod xml;

use std::collections::BTreeMap;

use markdawn_font::{FontRole, FontSet};
use markdawn_style::Rgba;

use crate::css::{ColorSpec, CssSheet, extract_url_id, parse_color_spec};
use crate::path::{
    MarkerVertex, ellipse_to_path, parse_svg_path_data, points_to_path, rect_to_path,
};
use crate::types::{parse_num_list, parse_transform_list, path_bounds, transform_path};
use crate::xml::{XmlElement, XmlNode, parse_xml_document};

pub use types::{
    FillRule, GradientStop, LineCap, LineJoin, Paint, PathCmd, PathFill, PathStroke, TextAnchor,
    Transform2D, VectorOp, VectorScene,
};

const MAX_USE_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy)]
pub struct AspectRatio {
    pub align_x: f32,
    pub align_y: f32,
    pub slice: bool,
    pub none: bool,
}

impl Default for AspectRatio {
    fn default() -> Self {
        Self {
            align_x: 0.5,
            align_y: 0.5,
            slice: false,
            none: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SvgDocument {
    pub root: XmlElement,
    pub view_box: Option<[f32; 4]>,
    pub width_pt: f32,
    pub height_pt: f32,
    pub aspect: AspectRatio,
}

pub fn is_svg_bytes(bytes: &[u8]) -> bool {
    let s = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
    let t = s.trim_start_matches('\u{FEFF}').trim_start();
    t.starts_with("<svg")
        || t.starts_with("<SVG")
        || ((t.starts_with("<?xml") || t.starts_with("<!DOCTYPE") || t.starts_with("<!--"))
            && (t.contains("<svg") || t.contains("<SVG")))
}

pub fn parse_svg(raw: &str) -> Result<SvgDocument, String> {
    let root = parse_xml_document(raw)?;
    if root.tag != "svg" {
        return Err(format!("Expected root <svg>, found <{}>", root.tag));
    }
    let view_box = root.attr("viewbox").and_then(parse_view_box);
    let aspect = root
        .attr("preserveaspectratio")
        .map(parse_aspect_ratio)
        .unwrap_or_default();

    let w_attr = root.attr("width").and_then(|v| parse_svg_length_pt(v, 0.0));
    let h_attr = root.attr("height").and_then(|v| parse_svg_length_pt(v, 0.0));

    let (width_pt, height_pt) = match (w_attr, h_attr, view_box) {
        (Some(w), Some(h), _) if w > 0.0 && h > 0.0 => (w, h),
        (Some(w), None, Some([_, _, vw, vh])) if w > 0.0 && vw > 0.0 && vh > 0.0 => {
            (w, w * (vh / vw))
        }
        (None, Some(h), Some([_, _, vw, vh])) if h > 0.0 && vw > 0.0 && vh > 0.0 => {
            (h * (vw / vh), h)
        }
        (_, _, Some([_, _, vw, vh])) if vw > 0.0 && vh > 0.0 => (vw * 0.75, vh * 0.75),
        (Some(w), None, None) if w > 0.0 => (w, w * 0.5),
        (None, Some(h), None) if h > 0.0 => (h * 2.0, h),
        _ => (225.0, 112.5),
    };

    Ok(SvgDocument {
        root,
        view_box,
        width_pt,
        height_pt,
        aspect,
    })
}

impl SvgDocument {
    pub fn intrinsic_size_pt(&self) -> (f32, f32) {
        (self.width_pt, self.height_pt)
    }

    /// Compiles the SVG into a `VectorScene` mapped into `[0..dst_w, 0..dst_h]` (or at `(dst_x, dst_y)`).
    pub fn compile_into_rect(
        &self,
        dst_x: f32,
        dst_y: f32,
        dst_w: f32,
        dst_h: f32,
        current_color: Rgba,
        fonts: &FontSet,
    ) -> VectorScene {
        let mut sheet = CssSheet::default();
        let mut defs: BTreeMap<String, XmlElement> = BTreeMap::new();
        collect_styles_and_defs(&self.root, &mut sheet, &mut defs);

        let [vb_x, vb_y, vb_w, vb_h] = self.view_box.unwrap_or_else(|| {
            // Fall back to px units corresponding to intrinsic pt size
            let px_w = (self.width_pt / 0.75).max(1.0);
            let px_h = (self.height_pt / 0.75).max(1.0);
            [0.0, 0.0, px_w, px_h]
        });

        let root_xform = compute_viewport_transform(
            [vb_x, vb_y, vb_w.max(1e-4), vb_h.max(1e-4)],
            [dst_x, dst_y, dst_w.max(1e-4), dst_h.max(1e-4)],
            self.aspect,
        );

        let mut ops = Vec::new();
        // Clip outer SVG viewport cleanly
        ops.push(VectorOp::PushClip {
            cmds: rect_to_path(dst_x, dst_y, dst_w, dst_h, 0.0, 0.0),
            rule: FillRule::NonZero,
        });

        let mut ctx = CompileCtx {
            sheet: &sheet,
            defs: &defs,
            fonts,
            ops: &mut ops,
            use_depth: 0,
        };
        let root_style = InheritedStyle::root(current_color);
        let root_props = sheet.resolve_element_props(&[], &self.root);
        let style = root_style.merged(&root_props, current_color);
        let mut ancestors: Vec<&XmlElement> = vec![&self.root];
        for child in &self.root.children {
            if let XmlNode::Element(el) = child {
                ctx.visit_element(el, &mut ancestors, root_xform, &style);
            }
        }
        ops.push(VectorOp::PopClip);

        VectorScene {
            width: dst_w,
            height: dst_h,
            ops,
        }
    }

    pub fn compile(&self, current_color: Rgba, fonts: &FontSet) -> VectorScene {
        self.compile_into_rect(0.0, 0.0, self.width_pt, self.height_pt, current_color, fonts)
    }
}

#[derive(Debug, Clone)]
struct InheritedStyle {
    color: Rgba,
    fill: Option<ColorSpec>,
    fill_opacity: f32,
    fill_rule: FillRule,
    stroke: Option<ColorSpec>,
    stroke_width: f32,
    stroke_opacity: f32,
    stroke_linecap: LineCap,
    stroke_linejoin: LineJoin,
    stroke_miterlimit: f32,
    stroke_dasharray: Vec<f32>,
    stroke_dashoffset: f32,
    opacity: f32,
    font_family: String,
    font_size: f32,
    font_bold: bool,
    font_italic: bool,
    text_anchor: TextAnchor,
    dominant_baseline: BaselineMode,
    underline: bool,
    line_through: bool,
    visibility_hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BaselineMode {
    Alphabetic,
    Middle,
    Hanging,
}

impl InheritedStyle {
    fn root(current_color: Rgba) -> Self {
        Self {
            color: current_color,
            fill: Some(ColorSpec::Rgba(Rgba::rgb(0, 0, 0))),
            fill_opacity: 1.0,
            fill_rule: FillRule::NonZero,
            stroke: Some(ColorSpec::None),
            stroke_width: 1.0,
            stroke_opacity: 1.0,
            stroke_linecap: LineCap::Butt,
            stroke_linejoin: LineJoin::Miter,
            stroke_miterlimit: 4.0,
            stroke_dasharray: Vec::new(),
            stroke_dashoffset: 0.0,
            opacity: 1.0,
            font_family: String::new(),
            font_size: 16.0,
            font_bold: false,
            font_italic: false,
            text_anchor: TextAnchor::Start,
            dominant_baseline: BaselineMode::Alphabetic,
            underline: false,
            line_through: false,
            visibility_hidden: false,
        }
    }

    fn merged(&self, props: &BTreeMap<String, String>, fallback_color: Rgba) -> Self {
        let mut s = self.clone();
        // Group opacity multiplies down onto leaves
        if let Some(op) = props.get("opacity").and_then(|v| v.parse::<f32>().ok()) {
            s.opacity *= op.clamp(0.0, 1.0);
        }
        if let Some(col_raw) = props.get("color")
            && let Some(ColorSpec::Rgba(c)) = parse_color_spec(col_raw, fallback_color)
        {
            s.color = c;
        }
        if let Some(v) = props.get("fill")
            && v != "inherit"
        {
            s.fill = parse_color_spec(v, s.color);
        }
        if let Some(v) = props
            .get("fill-opacity")
            .and_then(|v| v.parse::<f32>().ok())
        {
            s.fill_opacity = v.clamp(0.0, 1.0);
        }
        if let Some(v) = props.get("fill-rule") {
            s.fill_rule = if v.eq_ignore_ascii_case("evenodd") {
                FillRule::EvenOdd
            } else {
                FillRule::NonZero
            };
        }
        if let Some(v) = props.get("stroke")
            && v != "inherit"
        {
            s.stroke = parse_color_spec(v, s.color);
        }
        if let Some(v) = props
            .get("stroke-width")
            .and_then(|v| parse_svg_length_px(v, s.font_size))
        {
            s.stroke_width = v.max(0.0);
        }
        if let Some(v) = props
            .get("stroke-opacity")
            .and_then(|v| v.parse::<f32>().ok())
        {
            s.stroke_opacity = v.clamp(0.0, 1.0);
        }
        if let Some(v) = props.get("stroke-linecap") {
            s.stroke_linecap = match v.to_ascii_lowercase().as_str() {
                "round" => LineCap::Round,
                "square" => LineCap::Square,
                _ => LineCap::Butt,
            };
        }
        if let Some(v) = props.get("stroke-linejoin") {
            s.stroke_linejoin = match v.to_ascii_lowercase().as_str() {
                "round" => LineJoin::Round,
                "bevel" => LineJoin::Bevel,
                _ => LineJoin::Miter,
            };
        }
        if let Some(v) = props
            .get("stroke-miterlimit")
            .and_then(|v| v.parse::<f32>().ok())
        {
            s.stroke_miterlimit = v.max(1.0);
        }
        if let Some(v) = props.get("stroke-dasharray") {
            if v.eq_ignore_ascii_case("none") {
                s.stroke_dasharray.clear();
            } else {
                let list = parse_num_list(v)
                    .into_iter()
                    .filter(|&x| x >= 0.0)
                    .collect::<Vec<_>>();
                if !list.is_empty() {
                    s.stroke_dasharray = if list.len() % 2 == 1 {
                        let mut doubled = list.clone();
                        doubled.extend(list);
                        doubled
                    } else {
                        list
                    };
                }
            }
        }
        if let Some(v) = props
            .get("stroke-dashoffset")
            .and_then(|v| parse_svg_length_px(v, s.font_size))
        {
            s.stroke_dashoffset = v;
        }
        if let Some(v) = props.get("font-family") {
            s.font_family = v.clone();
        }
        if let Some(v) = props
            .get("font-size")
            .and_then(|v| parse_svg_length_px(v, s.font_size))
            && v > 0.0
        {
            s.font_size = v;
        }
        if let Some(v) = props.get("font-weight") {
            let lower = v.to_ascii_lowercase();
            s.font_bold = lower == "bold"
                || lower == "bolder"
                || lower.parse::<u32>().is_ok_and(|w| w >= 600);
        }
        if let Some(v) = props.get("font-style") {
            let lower = v.to_ascii_lowercase();
            s.font_italic = lower == "italic" || lower == "oblique";
        }
        if let Some(v) = props.get("text-anchor") {
            s.text_anchor = match v.to_ascii_lowercase().as_str() {
                "middle" => TextAnchor::Middle,
                "end" => TextAnchor::End,
                _ => TextAnchor::Start,
            };
        }
        if let Some(v) = props.get("dominant-baseline") {
            s.dominant_baseline = match v.to_ascii_lowercase().as_str() {
                "middle" | "central" => BaselineMode::Middle,
                "hanging" | "text-before-edge" | "mathematical" => BaselineMode::Hanging,
                _ => BaselineMode::Alphabetic,
            };
        }
        if let Some(v) = props.get("text-decoration") {
            let lower = v.to_ascii_lowercase();
            s.underline = lower.contains("underline");
            s.line_through = lower.contains("line-through");
        }
        if let Some(v) = props.get("visibility") {
            s.visibility_hidden = matches!(v.to_ascii_lowercase().as_str(), "hidden" | "collapse");
        }
        s
    }

    fn font_role(&self) -> FontRole {
        let lower = self.font_family.to_ascii_lowercase();
        let is_mono = lower.contains("mono")
            || lower.contains("courier")
            || lower.contains("consolas")
            || lower.contains("menlo")
            || lower.contains("fira code")
            || lower.contains("jetbrains");
        match (is_mono, self.font_bold, self.font_italic) {
            (true, true, _) => FontRole::MonoBold,
            (true, false, _) => FontRole::Mono,
            (false, true, true) => FontRole::BoldItalic,
            (false, true, false) => FontRole::Bold,
            (false, false, true) => FontRole::Italic,
            (false, false, false) => FontRole::Regular,
        }
    }
}

struct CompileCtx<'a> {
    sheet: &'a CssSheet,
    defs: &'a BTreeMap<String, XmlElement>,
    fonts: &'a FontSet,
    ops: &'a mut Vec<VectorOp>,
    use_depth: usize,
}

impl<'a> CompileCtx<'a> {
    fn visit_element(
        &mut self,
        el: &'a XmlElement,
        ancestors: &mut Vec<&'a XmlElement>,
        parent_xform: Transform2D,
        parent_style: &InheritedStyle,
    ) {
        if matches!(
            el.tag.as_str(),
            "defs" | "style" | "title" | "desc" | "metadata" | "clippath" | "marker"
                | "lineargradient" | "radialgradient" | "symbol"
        ) {
            return;
        }

        let props = self.sheet.resolve_element_props(ancestors, el);
        if props
            .get("display")
            .is_some_and(|v| v.eq_ignore_ascii_case("none"))
        {
            return;
        }

        let local_xform = el
            .attr("transform")
            .map(parse_transform_list)
            .unwrap_or_default();
        let xform = parent_xform.concat(local_xform);
        // Strip opacity from parent when propagating? Keep simple multiplicative opacity at leaves.
        let mut style = parent_style.merged(&props, parent_style.color);
        // Avoid double-multiplying opacity for nested containers by storing only delta on leaves?
        // Actually `parent_style.merged` already sets `s.opacity = parent * local`, so if we pass `local_style_no_parent_op`
        // wait: if parent `<g opacity="0.5">` had `s.opacity = 0.5`, child has `s.opacity = 0.5 * 1.0 = 0.5`! That IS exact!

        let clip_id = props.get("clip-path").and_then(|v| extract_url_id(v));
        let clipped = clip_id
            .as_deref()
            .and_then(|id| self.resolve_clip_path(id, xform));
        if let Some((clip_cmds, clip_rule)) = clipped.clone() {
            self.ops.push(VectorOp::PushClip {
                cmds: clip_cmds,
                rule: clip_rule,
            });
        }

        match el.tag.as_str() {
            "g" | "a" | "switch" => {
                ancestors.push(el);
                for child in &el.children {
                    if let XmlNode::Element(ch) = child {
                        self.visit_element(ch, ancestors, xform, &style);
                    }
                }
                ancestors.pop();
            }
            "svg" => {
                // Nested <svg> viewport
                let sx = el
                    .attr("x")
                    .and_then(|v| parse_svg_length_px(v, style.font_size))
                    .unwrap_or(0.0);
                let sy = el
                    .attr("y")
                    .and_then(|v| parse_svg_length_px(v, style.font_size))
                    .unwrap_or(0.0);
                let vb = el.attr("viewbox").and_then(parse_view_box);
                let sw = el
                    .attr("width")
                    .and_then(|v| parse_svg_length_px(v, style.font_size))
                    .or_else(|| vb.map(|b| b[2]))
                    .unwrap_or(100.0);
                let sh = el
                    .attr("height")
                    .and_then(|v| parse_svg_length_px(v, style.font_size))
                    .or_else(|| vb.map(|b| b[3]))
                    .unwrap_or(100.0);
                let aspect = el
                    .attr("preserveaspectratio")
                    .map(parse_aspect_ratio)
                    .unwrap_or_default();
                let nested_t = if let Some(vb_rect) = vb {
                    xform.concat(compute_viewport_transform(vb_rect, [sx, sy, sw, sh], aspect))
                } else {
                    xform.concat(Transform2D::translate(sx, sy))
                };
                ancestors.push(el);
                for child in &el.children {
                    if let XmlNode::Element(ch) = child {
                        self.visit_element(ch, ancestors, nested_t, &style);
                    }
                }
                ancestors.pop();
            }
            "use" => {
                if self.use_depth < MAX_USE_DEPTH
                    && let Some(href) = el.attr("href")
                    && let Some(target_id) = href.strip_prefix('#')
                    && let Some(target) = self.defs.get(target_id)
                {
                    let ux = el
                        .attr("x")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let uy = el
                        .attr("y")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    self.use_depth += 1;
                    if target.tag == "symbol" {
                        let vb = target.attr("viewbox").and_then(parse_view_box);
                        let uw = el
                            .attr("width")
                            .and_then(|v| parse_svg_length_px(v, style.font_size))
                            .or_else(|| vb.map(|b| b[2]))
                            .unwrap_or(100.0);
                        let uh = el
                            .attr("height")
                            .and_then(|v| parse_svg_length_px(v, style.font_size))
                            .or_else(|| vb.map(|b| b[3]))
                            .unwrap_or(100.0);
                        let aspect = target
                            .attr("preserveaspectratio")
                            .map(parse_aspect_ratio)
                            .unwrap_or_default();
                        let sym_t = if let Some(vb_rect) = vb {
                            xform.concat(compute_viewport_transform(
                                vb_rect,
                                [ux, uy, uw, uh],
                                aspect,
                            ))
                        } else {
                            xform.concat(Transform2D::translate(ux, uy))
                        };
                        for child in &target.children {
                            if let XmlNode::Element(ch) = child {
                                self.visit_element(ch, ancestors, sym_t, &style);
                            }
                        }
                    } else {
                        let use_t = xform.concat(Transform2D::translate(ux, uy));
                        self.visit_element(target, ancestors, use_t, &style);
                    }
                    self.use_depth -= 1;
                }
            }
            "path" => {
                if !style.visibility_hidden
                    && let Some(d) = el.attr("d")
                {
                    let (cmds, verts) = parse_svg_path_data(d);
                    self.emit_shape(&cmds, &verts, &props, xform, &style);
                }
            }
            "rect" => {
                if !style.visibility_hidden {
                    let x = el
                        .attr("x")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let y = el
                        .attr("y")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let w = el
                        .attr("width")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let h = el
                        .attr("height")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let rx_opt = el
                        .attr("rx")
                        .and_then(|v| parse_svg_length_px(v, style.font_size));
                    let ry_opt = el
                        .attr("ry")
                        .and_then(|v| parse_svg_length_px(v, style.font_size));
                    let (rx, ry) = match (rx_opt, ry_opt) {
                        (Some(a), Some(b)) => (a, b),
                        (Some(a), None) => (a, a),
                        (None, Some(b)) => (b, b),
                        (None, None) => (0.0, 0.0),
                    };
                    let cmds = rect_to_path(x, y, w, h, rx, ry);
                    self.emit_shape(&cmds, &[], &props, xform, &style);
                }
            }
            "circle" => {
                if !style.visibility_hidden {
                    let cx = el
                        .attr("cx")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let cy = el
                        .attr("cy")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let r = el
                        .attr("r")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let cmds = ellipse_to_path(cx, cy, r, r);
                    self.emit_shape(&cmds, &[], &props, xform, &style);
                }
            }
            "ellipse" => {
                if !style.visibility_hidden {
                    let cx = el
                        .attr("cx")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let cy = el
                        .attr("cy")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let rx = el
                        .attr("rx")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let ry = el
                        .attr("ry")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let cmds = ellipse_to_path(cx, cy, rx, ry);
                    self.emit_shape(&cmds, &[], &props, xform, &style);
                }
            }
            "line" => {
                if !style.visibility_hidden {
                    let x1 = el
                        .attr("x1")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let y1 = el
                        .attr("y1")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let x2 = el
                        .attr("x2")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let y2 = el
                        .attr("y2")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let ang = (y2 - y1).atan2(x2 - x1);
                    let cmds = vec![PathCmd::MoveTo(x1, y1), PathCmd::LineTo(x2, y2)];
                    let verts = vec![
                        MarkerVertex {
                            x: x1,
                            y: y1,
                            in_angle_rad: ang,
                            out_angle_rad: ang,
                        },
                        MarkerVertex {
                            x: x2,
                            y: y2,
                            in_angle_rad: ang,
                            out_angle_rad: ang,
                        },
                    ];
                    style.fill = Some(ColorSpec::None);
                    self.emit_shape(&cmds, &verts, &props, xform, &style);
                }
            }
            "polyline" | "polygon" => {
                if !style.visibility_hidden
                    && let Some(pts) = el.attr("points")
                {
                    let (cmds, verts) = points_to_path(pts, el.tag == "polygon");
                    self.emit_shape(&cmds, &verts, &props, xform, &style);
                }
            }
            "text" => {
                if !style.visibility_hidden {
                    self.emit_text_element(el, ancestors, xform, &style);
                }
            }
            "image" => {
                if !style.visibility_hidden
                    && let Some(href) = el.attr("href")
                    && let Some(bytes) = decode_data_uri_image(href)
                {
                    let x = el
                        .attr("x")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let y = el
                        .attr("y")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let w = el
                        .attr("width")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let h = el
                        .attr("height")
                        .and_then(|v| parse_svg_length_px(v, style.font_size))
                        .unwrap_or(0.0);
                    let (px, py) = xform.apply_point(x, y);
                    let scale = xform.approx_scale();
                    if w > 0.0 && h > 0.0 {
                        self.ops.push(VectorOp::RasterImage {
                            x: px,
                            y: py,
                            w: w * scale,
                            h: h * scale,
                            bytes,
                        });
                    }
                }
            }
            _ => {
                ancestors.push(el);
                for child in &el.children {
                    if let XmlNode::Element(ch) = child {
                        self.visit_element(ch, ancestors, xform, &style);
                    }
                }
                ancestors.pop();
            }
        }

        if clipped.is_some() {
            self.ops.push(VectorOp::PopClip);
        }
    }

    fn emit_shape(
        &mut self,
        local_cmds: &[PathCmd],
        local_verts: &[MarkerVertex],
        props: &BTreeMap<String, String>,
        xform: Transform2D,
        style: &InheritedStyle,
    ) {
        if local_cmds.is_empty() {
            return;
        }
        let local_bbox = path_bounds(local_cmds).unwrap_or([0.0, 0.0, 0.0, 0.0]);
        let cmds = transform_path(local_cmds, xform);

        let fill = self
            .resolve_paint(
                style.fill.as_ref(),
                style.color,
                style.fill_opacity * style.opacity,
                local_bbox,
                xform,
            )
            .map(|paint| PathFill {
                paint,
                rule: style.fill_rule,
            });

        let stroke_w = style.stroke_width * xform.approx_scale();
        let stroke = if stroke_w > 0.0 {
            self.resolve_paint(
                style.stroke.as_ref(),
                style.color,
                style.stroke_opacity * style.opacity,
                local_bbox,
                xform,
            )
            .map(|paint| PathStroke {
                paint,
                width: stroke_w,
                cap: style.stroke_linecap,
                join: style.stroke_linejoin,
                miter_limit: style.stroke_miterlimit,
                dash_array: style
                    .stroke_dasharray
                    .iter()
                    .map(|d| d * xform.approx_scale())
                    .collect(),
                dash_offset: style.stroke_dashoffset * xform.approx_scale(),
            })
        } else {
            None
        };

        if fill.is_some() || stroke.is_some() {
            self.ops.push(VectorOp::Path { cmds, fill, stroke });
        }

        if !local_verts.is_empty() {
            self.emit_markers(local_verts, props, xform, style);
        }
    }

    fn emit_markers(
        &mut self,
        verts: &[MarkerVertex],
        props: &BTreeMap<String, String>,
        xform: Transform2D,
        style: &InheritedStyle,
    ) {
        let m_start = props.get("marker-start").and_then(|v| extract_url_id(v));
        let m_mid = props.get("marker-mid").and_then(|v| extract_url_id(v));
        let m_end = props.get("marker-end").and_then(|v| extract_url_id(v));
        if m_start.is_none() && m_mid.is_none() && m_end.is_none() {
            return;
        }
        let n = verts.len();
        for (idx, v) in verts.iter().enumerate() {
            let (id, is_start) = if idx == 0 {
                (m_start.as_deref(), true)
            } else if idx + 1 == n {
                (m_end.as_deref(), false)
            } else {
                (m_mid.as_deref(), false)
            };
            let Some(marker_id) = id else { continue };
            let Some(marker_el) = self.defs.get(marker_id) else {
                continue;
            };
            if marker_el.tag != "marker" {
                continue;
            }
            let base_ang = if idx == 0 {
                v.out_angle_rad
            } else if idx + 1 == n {
                v.in_angle_rad
            } else {
                // Bisector angle for mid vertices
                let dx = v.in_angle_rad.cos() + v.out_angle_rad.cos();
                let dy = v.in_angle_rad.sin() + v.out_angle_rad.sin();
                dy.atan2(dx)
            };
            let orient_deg = match marker_el.attr("orient") {
                Some("auto") => base_ang.to_degrees(),
                Some("auto-start-reverse") => {
                    if is_start {
                        base_ang.to_degrees() + 180.0
                    } else {
                        base_ang.to_degrees()
                    }
                }
                Some(ang) => ang.trim_end_matches("deg").parse::<f32>().unwrap_or(0.0),
                None => 0.0,
            };
            let sw = if marker_el.attr("markerunits") == Some("userSpaceOnUse") {
                1.0
            } else {
                style.stroke_width.max(0.5)
            };
            let mw = marker_el
                .attr("markerwidth")
                .and_then(|s| parse_svg_length_px(s, style.font_size))
                .unwrap_or(3.0)
                * sw;
            let mh = marker_el
                .attr("markerheight")
                .and_then(|s| parse_svg_length_px(s, style.font_size))
                .unwrap_or(3.0)
                * sw;
            let ref_x = marker_el
                .attr("refx")
                .and_then(|s| parse_svg_length_px(s, style.font_size))
                .unwrap_or(0.0);
            let ref_y = marker_el
                .attr("refy")
                .and_then(|s| parse_svg_length_px(s, style.font_size))
                .unwrap_or(0.0);

            let vb = marker_el
                .attr("viewbox")
                .and_then(parse_view_box)
                .unwrap_or([0.0, 0.0, mw.max(1.0), mh.max(1.0)]);
            let scale_x = mw / vb[2].max(1e-4);
            let scale_y = mh / vb[3].max(1e-4);
            let ms = scale_x.min(scale_y);

            let marker_t = xform
                .concat(Transform2D::translate(v.x, v.y))
                .concat(Transform2D::rotate_deg(orient_deg))
                .concat(Transform2D::scale(ms, ms))
                .concat(Transform2D::translate(-ref_x, -ref_y));

            let mut m_ancestors = vec![marker_el];
            let m_props = self.sheet.resolve_element_props(&[], marker_el);
            let m_style = InheritedStyle::root(style.color).merged(&m_props, style.color);
            for ch in &marker_el.children {
                if let XmlNode::Element(cel) = ch {
                    self.visit_element(cel, &mut m_ancestors, marker_t, &m_style);
                }
            }
        }
    }

    fn emit_text_element(
        &mut self,
        el: &'a XmlElement,
        ancestors: &mut Vec<&'a XmlElement>,
        xform: Transform2D,
        style: &InheritedStyle,
    ) {
        let base_x = el
            .attr("x")
            .and_then(|v| parse_num_list(v).into_iter().next())
            .unwrap_or(0.0);
        let base_y = el
            .attr("y")
            .and_then(|v| parse_num_list(v).into_iter().next())
            .unwrap_or(0.0);
        let dx = el
            .attr("dx")
            .and_then(|v| parse_svg_length_px(v, style.font_size))
            .unwrap_or(0.0);
        let dy = el
            .attr("dy")
            .and_then(|v| parse_svg_length_px(v, style.font_size))
            .unwrap_or(0.0);

        struct TextRun {
            text: String,
            role: FontRole,
            size: f32,
            color: Rgba,
            anchor: TextAnchor,
            baseline_mode: BaselineMode,
            underline: bool,
            line_through: bool,
            explicit_x: Option<f32>,
            explicit_y: Option<f32>,
            dx: f32,
            dy: f32,
        }

        let mut runs: Vec<TextRun> = Vec::new();

        fn walk_text<'b>(
            nodes: &'b [XmlNode],
            ancestors: &mut Vec<&'b XmlElement>,
            sheet: &CssSheet,
            cur_style: &InheritedStyle,
            out: &mut Vec<TextRun>,
        ) {
            for node in nodes {
                match node {
                    XmlNode::Text(raw) => {
                        let normalized = normalize_svg_text(raw);
                        if normalized.is_empty() {
                            continue;
                        }
                        let col = match cur_style.fill.as_ref() {
                            Some(ColorSpec::None) => continue,
                            Some(ColorSpec::CurrentColor) => cur_style.color,
                            Some(ColorSpec::Rgba(c)) => *c,
                            Some(ColorSpec::Url(_)) | None => Rgba::rgb(0, 0, 0),
                        };
                        let alpha = (f32::from(col.a)
                            * cur_style.fill_opacity
                            * cur_style.opacity)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                        if alpha == 0 {
                            continue;
                        }
                        out.push(TextRun {
                            text: normalized,
                            role: cur_style.font_role(),
                            size: cur_style.font_size,
                            color: Rgba::rgba(col.r, col.g, col.b, alpha),
                            anchor: cur_style.text_anchor,
                            baseline_mode: cur_style.dominant_baseline,
                            underline: cur_style.underline,
                            line_through: cur_style.line_through,
                            explicit_x: None,
                            explicit_y: None,
                            dx: 0.0,
                            dy: 0.0,
                        });
                    }
                    XmlNode::Element(span) if span.tag == "tspan" => {
                        let props = sheet.resolve_element_props(ancestors, span);
                        if props
                            .get("display")
                            .is_some_and(|v| v.eq_ignore_ascii_case("none"))
                        {
                            continue;
                        }
                        let st = cur_style.merged(&props, cur_style.color);
                        let ex = span
                            .attr("x")
                            .and_then(|v| parse_num_list(v).into_iter().next());
                        let ey = span
                            .attr("y")
                            .and_then(|v| parse_num_list(v).into_iter().next());
                        let sdx = span
                            .attr("dx")
                            .and_then(|v| parse_svg_length_px(v, st.font_size))
                            .unwrap_or(0.0);
                        let sdy = span
                            .attr("dy")
                            .and_then(|v| parse_svg_length_px(v, st.font_size))
                            .unwrap_or(0.0);
                        let before_len = out.len();
                        ancestors.push(span);
                        walk_text(&span.children, ancestors, sheet, &st, out);
                        ancestors.pop();
                        if let Some(first) = out.get_mut(before_len) {
                            first.explicit_x = ex;
                            first.explicit_y = ey;
                            first.dx += sdx;
                            first.dy += sdy;
                        }
                    }
                    _ => {}
                }
            }
        }

        ancestors.push(el);
        walk_text(&el.children, ancestors, self.sheet, style, &mut runs);
        ancestors.pop();

        if runs.is_empty() {
            return;
        }
        runs[0].explicit_x = Some(base_x);
        runs[0].explicit_y = Some(base_y);
        runs[0].dx += dx;
        runs[0].dy += dy;

        // Group into text chunks (new chunk whenever explicit x or y is given)
        let mut cur_x = base_x;
        let mut cur_y = base_y;
        let mut idx = 0usize;
        while idx < runs.len() {
            if let Some(ex) = runs[idx].explicit_x {
                cur_x = ex;
            }
            if let Some(ey) = runs[idx].explicit_y {
                cur_y = ey;
            }
            cur_x += runs[idx].dx;
            cur_y += runs[idx].dy;

            let chunk_start = idx;
            let mut chunk_end = idx + 1;
            while chunk_end < runs.len()
                && runs[chunk_end].explicit_x.is_none()
                && runs[chunk_end].explicit_y.is_none()
            {
                chunk_end += 1;
            }

            let mut total_w = 0.0f32;
            for r in &runs[chunk_start..chunk_end] {
                total_w += r.dx + self.fonts.face(r.role).measure_text_pt(&r.text, r.size);
            }
            let anchor_offset = match runs[chunk_start].anchor {
                TextAnchor::Start => 0.0,
                TextAnchor::Middle => -total_w * 0.5,
                TextAnchor::End => -total_w,
            };

            let mut run_x = cur_x + anchor_offset;
            for r in &runs[chunk_start..chunk_end] {
                if r.text.chars().all(|c| c.is_whitespace()) {
                    run_x += self.fonts.face(r.role).measure_text_pt(&r.text, r.size);
                    continue;
                }
                let face = self.fonts.face(r.role);
                let baseline_shift = match r.baseline_mode {
                    BaselineMode::Alphabetic => 0.0,
                    BaselineMode::Middle => r.size * (face.ascender_ratio() * 0.36),
                    BaselineMode::Hanging => r.size * face.ascender_ratio() * 0.85,
                };
                let (px, py) = xform.apply_point(run_x, cur_y + baseline_shift);
                self.ops.push(VectorOp::Text {
                    x: px,
                    baseline_y: py,
                    linear: xform.linear_part(),
                    text: r.text.clone(),
                    role: r.role,
                    size: r.size,
                    color: r.color,
                    underline: r.underline,
                    line_through: r.line_through,
                });
                let adv = face.measure_text_pt(&r.text, r.size);
                run_x += adv;
                cur_y += r.dy;
            }
            cur_x = run_x;
            idx = chunk_end;
        }
    }

    fn resolve_paint(
        &self,
        spec: Option<&ColorSpec>,
        current_color: Rgba,
        alpha_mul: f32,
        local_bbox: [f32; 4],
        xform: Transform2D,
    ) -> Option<Paint> {
        if alpha_mul <= 0.002 {
            return None;
        }
        match spec? {
            ColorSpec::None => None,
            ColorSpec::CurrentColor => Some(Paint::Solid(current_color).with_alpha_mul(alpha_mul)),
            ColorSpec::Rgba(c) => {
                if c.a == 0 {
                    None
                } else {
                    Some(Paint::Solid(*c).with_alpha_mul(alpha_mul))
                }
            }
            ColorSpec::Url(id) => self
                .resolve_gradient(id, current_color, local_bbox, xform)
                .map(|p| p.with_alpha_mul(alpha_mul)),
        }
    }

    fn resolve_gradient(
        &self,
        id: &str,
        current_color: Rgba,
        local_bbox: [f32; 4],
        elem_xform: Transform2D,
    ) -> Option<Paint> {
        let mut chain = Vec::new();
        let mut cur_id = Some(id.to_string());
        for _ in 0..8 {
            let Some(cid) = cur_id else { break };
            let Some(el) = self.defs.get(&cid) else { break };
            chain.push(el);
            cur_id = el
                .attr("href")
                .and_then(|h| h.strip_prefix('#'))
                .map(ToString::to_string);
        }
        let primary = *chain.first()?;
        let mut stops = Vec::new();
        for el in &chain {
            let mut s = collect_gradient_stops(el, self.sheet, current_color);
            if !s.is_empty() {
                stops.append(&mut s);
                break;
            }
        }
        if stops.is_empty() {
            return None;
        }
        stops.sort_by(|a, b| a.offset.total_cmp(&b.offset));

        let attr_from_chain = |name: &str| -> Option<&str> {
            chain.iter().find_map(|el| el.attr(name))
        };
        let is_user_space = attr_from_chain("gradientunits")
            .is_some_and(|v| v.eq_ignore_ascii_case("userSpaceOnUse"));
        let grad_t = attr_from_chain("gradienttransform")
            .map(parse_transform_list)
            .unwrap_or_default();

        let [bx0, by0, bx1, by1] = local_bbox;
        let bw = (bx1 - bx0).max(1e-4);
        let bh = (by1 - by0).max(1e-4);
        let full_t = if is_user_space {
            elem_xform.concat(grad_t)
        } else {
            elem_xform
                .concat(Transform2D::translate(bx0, by0))
                .concat(Transform2D::scale(bw, bh))
                .concat(grad_t)
        };

        if primary.tag == "lineargradient" {
            let x1 = parse_grad_coord(attr_from_chain("x1"), 0.0, is_user_space);
            let y1 = parse_grad_coord(attr_from_chain("y1"), 0.0, is_user_space);
            let x2 = parse_grad_coord(attr_from_chain("x2"), if is_user_space { 100.0 } else { 1.0 }, is_user_space);
            let y2 = parse_grad_coord(attr_from_chain("y2"), 0.0, is_user_space);
            let (px1, py1) = full_t.apply_point(x1, y1);
            let (px2, py2) = full_t.apply_point(x2, y2);
            Some(Paint::LinearGradient {
                x1: px1,
                y1: py1,
                x2: px2,
                y2: py2,
                stops,
            })
        } else if primary.tag == "radialgradient" {
            let cx = parse_grad_coord(attr_from_chain("cx"), if is_user_space { 50.0 } else { 0.5 }, is_user_space);
            let cy = parse_grad_coord(attr_from_chain("cy"), if is_user_space { 50.0 } else { 0.5 }, is_user_space);
            let r = parse_grad_coord(attr_from_chain("r"), if is_user_space { 50.0 } else { 0.5 }, is_user_space);
            let (pcx, pcy) = full_t.apply_point(cx, cy);
            let pr = r * full_t.approx_scale();
            Some(Paint::RadialGradient {
                cx: pcx,
                cy: pcy,
                r: pr.max(1e-4),
                stops,
            })
        } else {
            None
        }
    }

    fn resolve_clip_path(
        &self,
        id: &str,
        parent_xform: Transform2D,
    ) -> Option<(Vec<PathCmd>, FillRule)> {
        let el = self.defs.get(id)?;
        if el.tag != "clippath" {
            return None;
        }
        let clip_t = parent_xform.concat(
            el.attr("transform")
                .map(parse_transform_list)
                .unwrap_or_default(),
        );
        let mut combined = Vec::new();
        let mut rule = FillRule::NonZero;
        for ch in &el.children {
            if let XmlNode::Element(cel) = ch {
                let ct = clip_t.concat(
                    cel.attr("transform")
                        .map(parse_transform_list)
                        .unwrap_or_default(),
                );
                if cel
                    .attr("clip-rule")
                    .is_some_and(|v| v.eq_ignore_ascii_case("evenodd"))
                {
                    rule = FillRule::EvenOdd;
                }
                let local = match cel.tag.as_str() {
                    "path" => cel
                        .attr("d")
                        .map(|d| parse_svg_path_data(d).0)
                        .unwrap_or_default(),
                    "rect" => {
                        let x = cel.attr("x").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        let y = cel.attr("y").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        let w = cel.attr("width").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        let h = cel.attr("height").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        let rx = cel.attr("rx").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        let ry = cel.attr("ry").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(rx);
                        rect_to_path(x, y, w, h, rx, ry)
                    }
                    "circle" => {
                        let cx = cel.attr("cx").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        let cy = cel.attr("cy").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        let r = cel.attr("r").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        ellipse_to_path(cx, cy, r, r)
                    }
                    "ellipse" => {
                        let cx = cel.attr("cx").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        let cy = cel.attr("cy").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        let rx = cel.attr("rx").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        let ry = cel.attr("ry").and_then(|v| parse_svg_length_px(v, 16.0)).unwrap_or(0.0);
                        ellipse_to_path(cx, cy, rx, ry)
                    }
                    "polygon" => cel
                        .attr("points")
                        .map(|p| points_to_path(p, true).0)
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                if !local.is_empty() {
                    combined.extend(transform_path(&local, ct));
                }
            }
        }
        (!combined.is_empty()).then_some((combined, rule))
    }
}

fn collect_styles_and_defs(
    el: &XmlElement,
    sheet: &mut CssSheet,
    defs: &mut BTreeMap<String, XmlElement>,
) {
    if el.tag == "style" {
        sheet.parse_append(&el.text_content());
    }
    if let Some(id) = el.id()
        && !id.is_empty()
    {
        defs.entry(id.to_string()).or_insert_with(|| el.clone());
    }
    for ch in &el.children {
        if let XmlNode::Element(cel) = ch {
            collect_styles_and_defs(cel, sheet, defs);
        }
    }
}

fn collect_gradient_stops(
    grad: &XmlElement,
    sheet: &CssSheet,
    current_color: Rgba,
) -> Vec<GradientStop> {
    let mut stops = Vec::new();
    for ch in &grad.children {
        let XmlNode::Element(stop) = ch else { continue };
        if stop.tag != "stop" {
            continue;
        }
        let props = sheet.resolve_element_props(&[grad], stop);
        let off_raw = stop.attr("offset").unwrap_or("0");
        let offset = if let Some(pct) = off_raw.trim().strip_suffix('%') {
            (pct.trim().parse::<f32>().unwrap_or(0.0) / 100.0).clamp(0.0, 1.0)
        } else {
            off_raw.trim().parse::<f32>().unwrap_or(0.0).clamp(0.0, 1.0)
        };
        let mut color = match props
            .get("stop-color")
            .and_then(|v| parse_color_spec(v, current_color))
        {
            Some(ColorSpec::Rgba(c)) => c,
            Some(ColorSpec::CurrentColor) => current_color,
            _ => Rgba::rgb(0, 0, 0),
        };
        if let Some(op) = props
            .get("stop-opacity")
            .and_then(|v| v.parse::<f32>().ok())
        {
            color.a = (f32::from(color.a) * op.clamp(0.0, 1.0)).round() as u8;
        }
        stops.push(GradientStop { offset, color });
    }
    stops
}

fn parse_grad_coord(raw: Option<&str>, default_val: f32, user_space: bool) -> f32 {
    let Some(v) = raw.map(str::trim) else {
        return default_val;
    };
    if let Some(pct) = v.strip_suffix('%') {
        let f = pct.trim().parse::<f32>().unwrap_or(default_val * 100.0) / 100.0;
        if user_space { f * 100.0 } else { f }
    } else {
        parse_svg_length_px(v, 16.0).unwrap_or(default_val)
    }
}

fn compute_viewport_transform(vb: [f32; 4], dst: [f32; 4], aspect: AspectRatio) -> Transform2D {
    let [vx, vy, vw, vh] = vb;
    let [dx, dy, dw, dh] = dst;
    if aspect.none {
        let sx = dw / vw.max(1e-4);
        let sy = dh / vh.max(1e-4);
        return Transform2D {
            m: [sx, 0.0, 0.0, sy, dx - vx * sx, dy - vy * sy],
        };
    }
    let sx = dw / vw.max(1e-4);
    let sy = dh / vh.max(1e-4);
    let s = if aspect.slice { sx.max(sy) } else { sx.min(sy) };
    let extra_w = dw - vw * s;
    let extra_h = dh - vh * s;
    let tx = dx + extra_w * aspect.align_x - vx * s;
    let ty = dy + extra_h * aspect.align_y - vy * s;
    Transform2D {
        m: [s, 0.0, 0.0, s, tx, ty],
    }
}

fn parse_view_box(raw: &str) -> Option<[f32; 4]> {
    let nums = parse_num_list(raw);
    if nums.len() >= 4 && nums[2] > 0.0 && nums[3] > 0.0 {
        Some([nums[0], nums[1], nums[2], nums[3]])
    } else {
        None
    }
}

fn parse_aspect_ratio(raw: &str) -> AspectRatio {
    let mut ar = AspectRatio::default();
    for tok in raw.split_whitespace() {
        if tok == "none" {
            ar.none = true;
        } else if tok == "slice" {
            ar.slice = true;
        } else if tok == "meet" {
            ar.slice = false;
        } else if tok.len() == 8 {
            let lower = tok.to_ascii_lowercase();
            ar.align_x = if lower.starts_with("xmin") {
                0.0
            } else if lower.starts_with("xmax") {
                1.0
            } else {
                0.5
            };
            ar.align_y = if lower.ends_with("ymin") {
                0.0
            } else if lower.ends_with("ymax") {
                1.0
            } else {
                0.5
            };
        }
    }
    ar
}

fn parse_svg_length_pt(raw: &str, em_pt: f32) -> Option<f32> {
    let t = raw.trim();
    if t.is_empty() || t.ends_with('%') {
        return None;
    }
    if let Some(v) = t.strip_suffix("pt").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v)
    } else if let Some(v) = t.strip_suffix("px").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * 0.75)
    } else if let Some(v) = t.strip_suffix("in").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * 72.0)
    } else if let Some(v) = t.strip_suffix("mm").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * (72.0 / 25.4))
    } else if let Some(v) = t.strip_suffix("cm").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * (72.0 / 2.54))
    } else if let Some(v) = t.strip_suffix("pc").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * 12.0)
    } else if let Some(v) = t.strip_suffix("em").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * if em_pt > 0.0 { em_pt } else { 12.0 })
    } else {
        t.parse::<f32>().ok().map(|v| v * 0.75)
    }
}

fn parse_svg_length_px(raw: &str, em_px: f32) -> Option<f32> {
    let t = raw.trim();
    if t.is_empty() || t.ends_with('%') {
        return None;
    }
    if let Some(v) = t.strip_suffix("px").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v)
    } else if let Some(v) = t.strip_suffix("pt").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v / 0.75)
    } else if let Some(v) = t.strip_suffix("em").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * em_px)
    } else if let Some(v) = t.strip_suffix("rem").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * 16.0)
    } else if let Some(v) = t.strip_suffix("mm").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * (96.0 / 25.4))
    } else if let Some(v) = t.strip_suffix("cm").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * (96.0 / 2.54))
    } else if let Some(v) = t.strip_suffix("in").and_then(|s| s.trim().parse::<f32>().ok()) {
        Some(v * 96.0)
    } else {
        t.parse::<f32>().ok()
    }
}

fn normalize_svg_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_ws = false;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn decode_data_uri_image(href: &str) -> Option<Vec<u8>> {
    let trimmed = href.trim();
    let rest = trimmed.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    if !meta.contains(";base64") {
        return None;
    }
    base64_decode(data)
}

pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::NAMED_COLORS;

    #[test]
    fn named_colors_table_is_strictly_sorted() {
        assert!(NAMED_COLORS.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn parses_svg_paths_arcs_css_vars_markers_and_gradients() {
        let svg = r##"
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100" width="200px" height="100px">
          <defs>
            <linearGradient id="g0">
              <stop offset="0%" stop-color="#ff0000" />
              <stop offset="100%" stop-color="#0000ff" />
            </linearGradient>
            <linearGradient id="g1" xlink:href="#g0" x1="0%" y1="0%" x2="100%" y2="0%" />
            <marker id="arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">
              <path d="M0 0 L10 5 L0 10 z" fill="currentColor" />
            </marker>
            <clipPath id="clip1"><rect x="0" y="0" width="200" height="100" rx="8" /></clipPath>
          </defs>
          <style>
            :root { --accent: #0969da; }
            .box { fill: url(#g1); stroke: var(--accent, #000); stroke-width: 2; }
          </style>
          <g clip-path="url(#clip1)" transform="translate(10, 5)">
            <rect class="box" x="0" y="0" width="80" height="40" rx="6" />
            <path d="M10 50 A20 20 0 0150 50 L90 50" fill="none" stroke="currentColor" stroke-width="2" marker-end="url(#arrow)" />
            <text x="40" y="24" text-anchor="middle" font-weight="bold">Hello</text>
          </g>
        </svg>
        "##;

        let doc = parse_svg(svg).expect("should parse SVG");
        assert_eq!(doc.intrinsic_size_pt(), (150.0, 75.0));

        let fonts = FontSet::standard_sans();
        let scene = doc.compile(Rgba::rgb(31, 35, 40), &fonts);
        assert!(!scene.ops.is_empty());

        let path_count = scene
            .ops
            .iter()
            .filter(|op| matches!(op, VectorOp::Path { .. }))
            .count();
        // rect + arc path + marker path = 3 VectorOp::Path
        assert_eq!(path_count, 3);

        let has_grad = scene.ops.iter().any(|op| {
            matches!(
                op,
                VectorOp::Path {
                    fill: Some(PathFill {
                        paint: Paint::LinearGradient { .. },
                        ..
                    }),
                    ..
                }
            )
        });
        assert!(has_grad);

        let text_op = scene.ops.iter().find_map(|op| match op {
            VectorOp::Text { text, role, .. } => Some((text.as_str(), *role)),
            _ => None,
        });
        assert_eq!(text_op, Some(("Hello", FontRole::Bold)));
    }

    #[test]
    fn guards_against_recursive_use_cycles() {
        let svg = r##"
        <svg viewBox="0 0 100 100">
          <defs><g id="loop"><use href="#loop" x="1" y="1"/><rect width="5" height="5"/></g></defs>
          <use href="#loop"/>
        </svg>
        "##;
        let doc = parse_svg(svg).unwrap();
        let scene = doc.compile(Rgba::rgb(0, 0, 0), &FontSet::standard_sans());
        assert!(!scene.ops.is_empty());
    }
}
