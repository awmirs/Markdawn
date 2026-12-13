use std::collections::BTreeMap;

use markdawn_style::Rgba;

use crate::xml::XmlElement;

#[derive(Debug, Clone, PartialEq)]
pub enum ColorSpec {
    None,
    CurrentColor,
    Rgba(Rgba),
    Url(String),
}

#[derive(Debug, Clone)]
struct CssPart {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    direct_child: bool,
}

#[derive(Debug, Clone)]
pub struct CssRule {
    chain: Vec<CssPart>,
    specificity: (u32, u32, u32),
    order: usize,
    decls: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct CssSheet {
    rules: Vec<CssRule>,
    pub vars: BTreeMap<String, String>,
}

impl CssSheet {
    pub fn parse_append(&mut self, raw: &str) {
        let cleaned = strip_comments(raw);
        let mut rest = cleaned.as_str();
        while let Some(open) = rest.find('{') {
            let sel_raw = rest[..open].trim();
            let after = &rest[open + 1..];
            let Some(close) = after.find('}') else {
                break;
            };
            let body = &after[..close];
            let decls = parse_decl_list(body);
            for (k, v) in &decls {
                if k.starts_with("--") {
                    self.vars.insert(k.clone(), v.clone());
                }
            }
            let non_var_decls: Vec<(String, String)> = decls
                .into_iter()
                .filter(|(k, _)| !k.starts_with("--"))
                .collect();

            if !non_var_decls.is_empty() {
                for sel in sel_raw.split(',') {
                    if let Some((chain, spec)) = parse_selector_chain(sel.trim()) {
                        let order = self.rules.len();
                        self.rules.push(CssRule {
                            chain,
                            specificity: spec,
                            order,
                            decls: non_var_decls.clone(),
                        });
                    }
                }
            }
            rest = &after[close + 1..];
        }
    }

    pub fn resolve_element_props(
        &self,
        ancestors: &[&XmlElement],
        el: &XmlElement,
    ) -> BTreeMap<String, String> {
        let mut props = BTreeMap::new();

        // 1. Lowest priority: SVG presentation attributes on element itself
        for (k, v) in &el.attrs {
            if is_presentation_attr(k) {
                props.insert(k.clone(), v.clone());
            }
        }

        // 2. Matching <style> rules sorted by (specificity, source order)
        let mut matched: Vec<&CssRule> = self
            .rules
            .iter()
            .filter(|r| matches_chain(&r.chain, ancestors, el))
            .collect();
        matched.sort_by_key(|r| (r.specificity, r.order));
        for rule in matched {
            for (k, v) in &rule.decls {
                props.insert(k.clone(), self.resolve_var(v));
            }
        }

        // 3. Inline style="..." attribute (highest priority)
        if let Some(style_attr) = el.attr("style") {
            for (k, v) in parse_decl_list(style_attr) {
                if !k.starts_with("--") {
                    props.insert(k, self.resolve_var(&v));
                }
            }
        }

        // Resolve any var(...) inside presentation attributes too
        for val in props.values_mut() {
            if val.contains("var(") {
                *val = self.resolve_var(val);
            }
        }
        props
    }

    pub fn resolve_var(&self, raw: &str) -> String {
        let mut cur = raw.trim().to_string();
        for _ in 0..8 {
            let Some(start) = cur.find("var(") else {
                break;
            };
            let after = &cur[start + 4..];
            let mut depth = 1i32;
            let mut end_rel = None;
            for (idx, ch) in after.char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end_rel = Some(idx);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let Some(end) = end_rel else {
                break;
            };
            let inner = after[..end].trim();
            let (name, fallback) = if let Some((n, fb)) = inner.split_once(',') {
                (n.trim(), Some(fb.trim()))
            } else {
                (inner, None)
            };
            let replacement = self
                .vars
                .get(name)
                .map(String::as_str)
                .or(fallback)
                .unwrap_or("");
            let mut next = String::with_capacity(cur.len());
            next.push_str(&cur[..start]);
            next.push_str(replacement);
            next.push_str(&after[end + 1..]);
            cur = next;
        }
        cur
    }
}

pub fn parse_decl_list(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for item in raw.split(';') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let Some((k, v)) = item.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        let val = val
            .strip_suffix("!important")
            .unwrap_or(val)
            .trim()
            .to_string();
        let key = if key.starts_with("--") {
            key.to_string()
        } else {
            key.to_ascii_lowercase()
        };
        if !key.is_empty() && !val.is_empty() {
            out.push((key, val));
        }
    }
    out
}

fn parse_selector_chain(sel: &str) -> Option<(Vec<CssPart>, (u32, u32, u32))> {
    if sel.is_empty() || sel.starts_with('@') {
        return None;
    }
    let normalized = sel.replace('>', " > ");
    let mut parts = Vec::new();
    let mut next_direct = false;
    let mut ids = 0u32;
    let mut classes = 0u32;
    let mut tags = 0u32;

    for tok in normalized.split_whitespace() {
        if tok == ">" {
            next_direct = true;
            continue;
        }
        // Strip pseudo-classes like :first-child if present
        let core = tok.split(':').next().unwrap_or(tok);
        if core.is_empty() {
            continue;
        }
        let mut part = CssPart {
            tag: None,
            id: None,
            classes: Vec::new(),
            direct_child: next_direct,
        };
        next_direct = false;

        let mut cur = core;
        // Leading tag if not starting with . or # or *
        let first_sep = cur.find(['.', '#']).unwrap_or(cur.len());
        let tag_slice = &cur[..first_sep];
        if !tag_slice.is_empty() && tag_slice != "*" {
            part.tag = Some(tag_slice.to_ascii_lowercase());
            tags += 1;
        }
        cur = &cur[first_sep..];

        while !cur.is_empty() {
            let prefix = cur.as_bytes()[0];
            let rest = &cur[1..];
            let next_sep = rest.find(['.', '#']).unwrap_or(rest.len());
            let ident = &rest[..next_sep];
            if !ident.is_empty() {
                if prefix == b'#' {
                    part.id = Some(ident.to_string());
                    ids += 1;
                } else if prefix == b'.' {
                    part.classes.push(ident.to_string());
                    classes += 1;
                }
            }
            cur = &rest[next_sep..];
        }
        parts.push(part);
    }

    if parts.is_empty() {
        None
    } else {
        Some((parts, (ids, classes, tags)))
    }
}

fn matches_part(part: &CssPart, el: &XmlElement) -> bool {
    if let Some(ref t) = part.tag
        && el.tag != *t
    {
        return false;
    }
    if let Some(ref id) = part.id
        && el.id() != Some(id.as_str())
    {
        return false;
    }
    for cls in &part.classes {
        if !el.classes().any(|c| c == cls.as_str()) {
            return false;
        }
    }
    true
}

fn matches_chain(chain: &[CssPart], ancestors: &[&XmlElement], el: &XmlElement) -> bool {
    let Some(last) = chain.last() else {
        return false;
    };
    if !matches_part(last, el) {
        return false;
    }
    if chain.len() == 1 {
        return true;
    }
    let mut anc_idx = ancestors.len();
    let mut direct = last.direct_child;
    for part in chain[..chain.len() - 1].iter().rev() {
        if direct {
            if anc_idx == 0 {
                return false;
            }
            anc_idx -= 1;
            if !matches_part(part, ancestors[anc_idx]) {
                return false;
            }
        } else {
            let mut found = false;
            while anc_idx > 0 {
                anc_idx -= 1;
                if matches_part(part, ancestors[anc_idx]) {
                    found = true;
                    break;
                }
            }
            if !found {
                return false;
            }
        }
        direct = part.direct_child;
    }
    true
}

fn is_presentation_attr(k: &str) -> bool {
    matches!(
        k,
        "fill"
            | "fill-opacity"
            | "fill-rule"
            | "stroke"
            | "stroke-width"
            | "stroke-opacity"
            | "stroke-linecap"
            | "stroke-linejoin"
            | "stroke-miterlimit"
            | "stroke-dasharray"
            | "stroke-dashoffset"
            | "opacity"
            | "font-family"
            | "font-size"
            | "font-weight"
            | "font-style"
            | "text-anchor"
            | "dominant-baseline"
            | "text-decoration"
            | "letter-spacing"
            | "color"
            | "display"
            | "visibility"
            | "clip-path"
            | "marker-start"
            | "marker-mid"
            | "marker-end"
            | "stop-color"
            | "stop-opacity"
    )
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(s) = rest.find("/*") {
        out.push_str(&rest[..s]);
        if let Some(e) = rest[s + 2..].find("*/") {
            rest = &rest[s + 2 + e + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

pub fn extract_url_id(val: &str) -> Option<String> {
    let t = val.trim();
    let start = t.find("url(")?;
    let after = &t[start + 4..];
    let end = after.find(')')?;
    let inner = after[..end].trim().trim_matches(['"', '\'']);
    inner.strip_prefix('#').map(ToString::to_string)
}

pub fn parse_color_spec(raw: &str, current_color: Rgba) -> Option<ColorSpec> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if lower == "none" {
        return Some(ColorSpec::None);
    }
    if lower == "transparent" {
        return Some(ColorSpec::Rgba(Rgba::rgba(0, 0, 0, 0)));
    }
    if lower == "currentcolor" {
        return Some(ColorSpec::CurrentColor);
    }
    if lower.starts_with("url(") {
        return extract_url_id(t).map(ColorSpec::Url);
    }
    if let Some(hex) = Rgba::parse_hex(&lower) {
        return Some(ColorSpec::Rgba(hex));
    }
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'))
    {
        return parse_rgb_fn(inner).map(ColorSpec::Rgba);
    }
    if let Some(inner) = lower
        .strip_prefix("hsla(")
        .or_else(|| lower.strip_prefix("hsl("))
        .and_then(|s| s.strip_suffix(')'))
    {
        return parse_hsl_fn(inner).map(ColorSpec::Rgba);
    }
    if let Ok(idx) = NAMED_COLORS.binary_search_by_key(&lower.as_str(), |(n, _)| *n) {
        let [r, g, b] = NAMED_COLORS[idx].1;
        return Some(ColorSpec::Rgba(Rgba::rgb(r, g, b)));
    }
    let _ = current_color;
    None
}

fn parse_rgb_fn(inner: &str) -> Option<Rgba> {
    let normalized = inner.replace(['/', ','], " ");
    let parts: Vec<&str> = normalized.split_whitespace().collect();
    if parts.len() < 3 {
        return None;
    }
    let parse_chan = |s: &str| -> Option<u8> {
        if let Some(pct) = s.strip_suffix('%') {
            let v = pct.parse::<f32>().ok()?;
            Some((v * 2.55).round().clamp(0.0, 255.0) as u8)
        } else {
            let v = s.parse::<f32>().ok()?;
            Some(v.round().clamp(0.0, 255.0) as u8)
        }
    };
    let r = parse_chan(parts[0])?;
    let g = parse_chan(parts[1])?;
    let b = parse_chan(parts[2])?;
    let a = if let Some(a_str) = parts.get(3) {
        if let Some(pct) = a_str.strip_suffix('%') {
            (pct.parse::<f32>().ok()? * 2.55).round().clamp(0.0, 255.0) as u8
        } else {
            let v = a_str.parse::<f32>().ok()?;
            if v <= 1.0 {
                (v * 255.0).round().clamp(0.0, 255.0) as u8
            } else {
                v.round().clamp(0.0, 255.0) as u8
            }
        }
    } else {
        255
    };
    Some(Rgba::rgba(r, g, b, a))
}

fn parse_hsl_fn(inner: &str) -> Option<Rgba> {
    let normalized = inner.replace(['/', ','], " ");
    let parts: Vec<&str> = normalized.split_whitespace().collect();
    if parts.len() < 3 {
        return None;
    }
    let h_str = parts[0].strip_suffix("deg").unwrap_or(parts[0]);
    let h = h_str.parse::<f32>().ok()?.rem_euclid(360.0) / 360.0;
    let s = parts[1].strip_suffix('%')?.parse::<f32>().ok()?.clamp(0.0, 100.0) / 100.0;
    let l = parts[2].strip_suffix('%')?.parse::<f32>().ok()?.clamp(0.0, 100.0) / 100.0;
    let a = if let Some(a_str) = parts.get(3) {
        if let Some(pct) = a_str.strip_suffix('%') {
            (pct.parse::<f32>().ok()? * 2.55).round().clamp(0.0, 255.0) as u8
        } else {
            (a_str.parse::<f32>().ok()?.clamp(0.0, 1.0) * 255.0).round() as u8
        }
    } else {
        255
    };

    let (r, g, b) = if s <= 1e-5 {
        let v = (l * 255.0).round() as u8;
        (v, v, v)
    } else {
        let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
        let p = 2.0 * l - q;
        let hue2rgb = |mut t: f32| -> u8 {
            if t < 0.0 {
                t += 1.0;
            }
            if t > 1.0 {
                t -= 1.0;
            }
            let v = if t < 1.0 / 6.0 {
                p + (q - p) * 6.0 * t
            } else if t < 0.5 {
                q
            } else if t < 2.0 / 3.0 {
                p + (q - p) * (2.0 / 3.0 - t) * 6.0
            } else {
                p
            };
            (v * 255.0).round().clamp(0.0, 255.0) as u8
        };
        (
            hue2rgb(h + 1.0 / 3.0),
            hue2rgb(h),
            hue2rgb(h - 1.0 / 3.0),
        )
    };
    Some(Rgba::rgba(r, g, b, a))
}

pub(crate) const NAMED_COLORS: &[(&str, [u8; 3])] = &[
    ("aliceblue", [240, 248, 255]),
    ("antiquewhite", [250, 235, 215]),
    ("aqua", [0, 255, 255]),
    ("aquamarine", [127, 255, 212]),
    ("azure", [240, 255, 255]),
    ("beige", [245, 245, 220]),
    ("bisque", [255, 228, 196]),
    ("black", [0, 0, 0]),
    ("blanchedalmond", [255, 235, 205]),
    ("blue", [0, 0, 255]),
    ("blueviolet", [138, 43, 226]),
    ("brown", [165, 42, 42]),
    ("burlywood", [222, 184, 135]),
    ("cadetblue", [95, 158, 160]),
    ("chartreuse", [127, 255, 0]),
    ("chocolate", [210, 105, 30]),
    ("coral", [255, 127, 80]),
    ("cornflowerblue", [100, 149, 237]),
    ("cornsilk", [255, 248, 220]),
    ("crimson", [220, 20, 60]),
    ("cyan", [0, 255, 255]),
    ("darkblue", [0, 0, 139]),
    ("darkcyan", [0, 139, 139]),
    ("darkgoldenrod", [184, 134, 11]),
    ("darkgray", [169, 169, 169]),
    ("darkgreen", [0, 100, 0]),
    ("darkgrey", [169, 169, 169]),
    ("darkkhaki", [189, 183, 107]),
    ("darkmagenta", [139, 0, 139]),
    ("darkolivegreen", [85, 107, 47]),
    ("darkorange", [255, 140, 0]),
    ("darkorchid", [153, 50, 204]),
    ("darkred", [139, 0, 0]),
    ("darksalmon", [233, 150, 122]),
    ("darkseagreen", [143, 188, 143]),
    ("darkslateblue", [72, 61, 139]),
    ("darkslategray", [47, 79, 79]),
    ("darkslategrey", [47, 79, 79]),
    ("darkturquoise", [0, 206, 209]),
    ("darkviolet", [148, 0, 211]),
    ("deeppink", [255, 20, 147]),
    ("deepskyblue", [0, 191, 255]),
    ("dimgray", [105, 105, 105]),
    ("dimgrey", [105, 105, 105]),
    ("dodgerblue", [30, 144, 255]),
    ("firebrick", [178, 34, 34]),
    ("floralwhite", [255, 250, 240]),
    ("forestgreen", [34, 139, 34]),
    ("fuchsia", [255, 0, 255]),
    ("gainsboro", [220, 220, 220]),
    ("ghostwhite", [248, 248, 255]),
    ("gold", [255, 215, 0]),
    ("goldenrod", [218, 165, 32]),
    ("gray", [128, 128, 128]),
    ("green", [0, 128, 0]),
    ("greenyellow", [173, 255, 47]),
    ("grey", [128, 128, 128]),
    ("honeydew", [240, 255, 240]),
    ("hotpink", [255, 105, 180]),
    ("indianred", [205, 92, 92]),
    ("indigo", [75, 0, 130]),
    ("ivory", [255, 255, 240]),
    ("khaki", [240, 230, 140]),
    ("lavender", [230, 230, 250]),
    ("lavenderblush", [255, 240, 245]),
    ("lawngreen", [124, 252, 0]),
    ("lemonchiffon", [255, 250, 205]),
    ("lightblue", [173, 216, 230]),
    ("lightcoral", [240, 128, 128]),
    ("lightcyan", [224, 255, 255]),
    ("lightgoldenrodyellow", [250, 250, 210]),
    ("lightgray", [211, 211, 211]),
    ("lightgreen", [144, 238, 144]),
    ("lightgrey", [211, 211, 211]),
    ("lightpink", [255, 182, 193]),
    ("lightsalmon", [255, 160, 122]),
    ("lightseagreen", [32, 178, 170]),
    ("lightskyblue", [135, 206, 250]),
    ("lightslategray", [119, 136, 153]),
    ("lightslategrey", [119, 136, 153]),
    ("lightsteelblue", [176, 196, 222]),
    ("lightyellow", [255, 255, 224]),
    ("lime", [0, 255, 0]),
    ("limegreen", [50, 205, 50]),
    ("linen", [250, 240, 230]),
    ("magenta", [255, 0, 255]),
    ("maroon", [128, 0, 0]),
    ("mediumaquamarine", [102, 205, 170]),
    ("mediumblue", [0, 0, 205]),
    ("mediumorchid", [186, 85, 211]),
    ("mediumpurple", [147, 112, 219]),
    ("mediumseagreen", [60, 179, 113]),
    ("mediumslateblue", [123, 104, 238]),
    ("mediumspringgreen", [0, 250, 154]),
    ("mediumturquoise", [72, 209, 204]),
    ("mediumvioletred", [199, 21, 133]),
    ("midnightblue", [25, 25, 112]),
    ("mintcream", [245, 255, 250]),
    ("mistyrose", [255, 228, 225]),
    ("moccasin", [255, 228, 181]),
    ("navajowhite", [255, 222, 173]),
    ("navy", [0, 0, 128]),
    ("oldlace", [253, 245, 230]),
    ("olive", [128, 128, 0]),
    ("olivedrab", [107, 142, 35]),
    ("orange", [255, 165, 0]),
    ("orangered", [255, 69, 0]),
    ("orchid", [218, 112, 214]),
    ("palegoldenrod", [238, 232, 170]),
    ("palegreen", [152, 251, 152]),
    ("paleturquoise", [175, 238, 238]),
    ("palevioletred", [219, 112, 147]),
    ("papayawhip", [255, 239, 213]),
    ("peachpuff", [255, 218, 185]),
    ("peru", [205, 133, 63]),
    ("pink", [255, 192, 203]),
    ("plum", [221, 160, 221]),
    ("powderblue", [176, 224, 230]),
    ("purple", [128, 0, 128]),
    ("rebeccapurple", [102, 51, 153]),
    ("red", [255, 0, 0]),
    ("rosybrown", [188, 143, 143]),
    ("royalblue", [65, 105, 225]),
    ("saddlebrown", [139, 69, 19]),
    ("salmon", [250, 128, 114]),
    ("sandybrown", [244, 164, 96]),
    ("seagreen", [46, 139, 87]),
    ("seashell", [255, 245, 238]),
    ("sienna", [160, 82, 45]),
    ("silver", [192, 192, 192]),
    ("skyblue", [135, 206, 235]),
    ("slateblue", [106, 90, 205]),
    ("slategray", [112, 128, 144]),
    ("slategrey", [112, 128, 144]),
    ("snow", [255, 250, 250]),
    ("springgreen", [0, 255, 127]),
    ("steelblue", [70, 130, 180]),
    ("tan", [210, 180, 140]),
    ("teal", [0, 128, 128]),
    ("thistle", [216, 191, 216]),
    ("tomato", [255, 99, 71]),
    ("turquoise", [64, 224, 208]),
    ("violet", [238, 130, 238]),
    ("wheat", [245, 222, 179]),
    ("white", [255, 255, 255]),
    ("whitesmoke", [245, 245, 245]),
    ("yellow", [255, 255, 0]),
    ("yellowgreen", [154, 205, 50]),
];
