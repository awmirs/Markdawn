const MAX_XML_DEPTH: usize = 128;
const MAX_XML_NODES: usize = 65_536;

#[derive(Debug, Clone)]
pub enum XmlNode {
    Element(XmlElement),
    Text(String),
}

#[derive(Debug, Clone)]
pub struct XmlElement {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<XmlNode>,
}

impl XmlElement {
    pub fn attr(&self, name: &str) -> Option<&str> {
        for (k, v) in &self.attrs {
            if k == name {
                return Some(v.as_str());
            }
        }
        None
    }

    pub fn id(&self) -> Option<&str> {
        self.attr("id")
    }

    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attr("class")
            .unwrap_or("")
            .split_whitespace()
            .filter(|s| !s.is_empty())
    }

    pub fn text_content(&self) -> String {
        let mut out = String::new();
        for child in &self.children {
            match child {
                XmlNode::Text(t) => out.push_str(t),
                XmlNode::Element(el) => out.push_str(&el.text_content()),
            }
        }
        out
    }
}

pub fn parse_xml_document(raw: &str) -> Result<XmlElement, String> {
    let trimmed = raw.trim_start_matches('\u{FEFF}');
    let mut parser = XmlParser {
        src: trimmed,
        pos: 0,
        node_count: 0,
    };
    parser.parse_root()
}

struct XmlParser<'a> {
    src: &'a str,
    pos: usize,
    node_count: usize,
}

impl<'a> XmlParser<'a> {
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn bump(&mut self, bytes: usize) {
        self.pos = (self.pos + bytes).min(self.src.len());
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.rest().as_bytes().first().copied() {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_root(&mut self) -> Result<XmlElement, String> {
        while self.pos < self.src.len() {
            self.skip_ws();
            if self.rest().is_empty() {
                break;
            }
            if self.rest().starts_with("<!--") {
                self.skip_comment();
            } else if self.rest().starts_with("<?") {
                self.skip_pi();
            } else if self.rest().starts_with("<!DOCTYPE") || self.rest().starts_with("<!doctype") {
                self.skip_doctype();
            } else if self.rest().starts_with("<!") {
                self.skip_until(">");
            } else if self.rest().starts_with('<') && !self.rest().starts_with("</") {
                return self.parse_element(0);
            } else {
                let next_lt = self.rest().find('<').unwrap_or(self.rest().len());
                if next_lt == 0 {
                    self.bump(1);
                } else {
                    self.bump(next_lt);
                }
            }
        }
        Err("No root SVG element found".to_string())
    }

    fn parse_element(&mut self, depth: usize) -> Result<XmlElement, String> {
        if depth > MAX_XML_DEPTH {
            return Err("SVG XML nesting exceeds maximum depth".to_string());
        }
        self.node_count += 1;
        if self.node_count > MAX_XML_NODES {
            return Err("SVG XML exceeds maximum node count".to_string());
        }

        if !self.rest().starts_with('<') {
            return Err("Expected '<'".to_string());
        }
        self.bump(1);

        let raw_name = self.read_name();
        if raw_name.is_empty() {
            return Err("Empty XML tag name".to_string());
        }
        let tag = strip_ns(raw_name).to_ascii_lowercase();
        let mut attrs = Vec::new();
        let mut self_closing = false;

        loop {
            self.skip_ws();
            if self.rest().is_empty() {
                break;
            }
            if self.rest().starts_with("/>") {
                self.bump(2);
                self_closing = true;
                break;
            }
            if self.rest().starts_with('>') {
                self.bump(1);
                break;
            }
            let attr_raw = self.read_name();
            if attr_raw.is_empty() {
                self.bump(1);
                continue;
            }
            let attr_name = normalize_attr_name(attr_raw);
            self.skip_ws();
            let val = if self.rest().starts_with('=') {
                self.bump(1);
                self.skip_ws();
                self.read_attr_value()
            } else {
                String::new()
            };
            attrs.push((attr_name, val));
        }

        let mut children = Vec::new();
        if self_closing {
            return Ok(XmlElement {
                tag,
                attrs,
                children,
            });
        }

        if tag == "style" {
            let css = self.read_raw_until_close("style");
            if !css.is_empty() {
                children.push(XmlNode::Text(css));
            }
            return Ok(XmlElement {
                tag,
                attrs,
                children,
            });
        }

        while self.pos < self.src.len() {
            if self.rest().starts_with("<!--") {
                self.skip_comment();
            } else if self.rest().starts_with("<![CDATA[") {
                let cdata = self.read_cdata();
                if !cdata.is_empty() {
                    children.push(XmlNode::Text(cdata));
                }
            } else if self.rest().starts_with("<?") {
                self.skip_pi();
            } else if self.rest().starts_with("</") {
                let saved = self.pos;
                self.bump(2);
                let close_raw = self.read_name();
                let close_tag = strip_ns(close_raw).to_ascii_lowercase();
                if let Some(gt) = self.rest().find('>') {
                    self.bump(gt + 1);
                } else {
                    self.pos = self.src.len();
                }
                if close_tag == tag || close_tag.is_empty() {
                    break;
                }
                // Unmatched closing tag of ancestor? Rewind and let caller close.
                if depth > 0 {
                    self.pos = saved;
                    break;
                }
            } else if self.rest().starts_with('<') {
                if let Ok(child) = self.parse_element(depth + 1) {
                    children.push(XmlNode::Element(child));
                } else {
                    self.bump(1);
                }
            } else {
                let text_end = self.rest().find('<').unwrap_or(self.rest().len());
                let raw_text = &self.rest()[..text_end];
                self.bump(text_end);
                let decoded = decode_entities(raw_text);
                if !decoded.is_empty() {
                    children.push(XmlNode::Text(decoded));
                }
            }
        }

        Ok(XmlElement {
            tag,
            attrs,
            children,
        })
    }

    fn read_name(&mut self) -> &'a str {
        let start = self.pos;
        let bytes = self.src.as_bytes();
        while self.pos < bytes.len() {
            let b = bytes[self.pos];
            if b.is_ascii_whitespace() || matches!(b, b'=' | b'>' | b'/' | b'<' | b'"' | b'\'') {
                break;
            }
            self.pos += 1;
        }
        &self.src[start..self.pos]
    }

    fn read_attr_value(&mut self) -> String {
        let bytes = self.rest().as_bytes();
        let Some(&first) = bytes.first() else {
            return String::new();
        };
        if first == b'"' || first == b'\'' {
            self.bump(1);
            let q = first as char;
            let len = self.rest().find(q).unwrap_or(self.rest().len());
            let slice = &self.rest()[..len];
            self.bump(len);
            if self.rest().starts_with(q) {
                self.bump(1);
            }
            decode_entities(slice)
        } else {
            let len = self
                .rest()
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .unwrap_or(self.rest().len());
            let slice = &self.rest()[..len];
            self.bump(len);
            decode_entities(slice)
        }
    }

    fn read_raw_until_close(&mut self, tag: &str) -> String {
        let mut out = String::new();
        while self.pos < self.src.len() {
            if self.rest().starts_with("<![CDATA[") {
                out.push_str(&self.read_cdata());
                continue;
            }
            if self.rest().starts_with("</") {
                let after = &self.rest()[2..];
                let name_len = after
                    .find(|c: char| c.is_whitespace() || c == '>')
                    .unwrap_or(after.len());
                if strip_ns(&after[..name_len]).eq_ignore_ascii_case(tag) {
                    self.bump(2 + name_len);
                    if let Some(gt) = self.rest().find('>') {
                        self.bump(gt + 1);
                    }
                    break;
                }
            }
            let next_lt = self.rest().as_bytes()[1..]
                .iter()
                .position(|&b| b == b'<')
                .map_or(self.rest().len(), |i| i + 1);
            out.push_str(&self.rest()[..next_lt]);
            self.bump(next_lt);
        }
        out
    }

    fn read_cdata(&mut self) -> String {
        self.bump(9); // "<![CDATA["
        if let Some(end) = self.rest().find("]]>") {
            let s = self.rest()[..end].to_string();
            self.bump(end + 3);
            s
        } else {
            let s = self.rest().to_string();
            self.pos = self.src.len();
            s
        }
    }

    fn skip_comment(&mut self) {
        self.bump(4);
        self.skip_until("-->");
    }

    fn skip_pi(&mut self) {
        self.bump(2);
        self.skip_until("?>");
    }

    fn skip_doctype(&mut self) {
        self.bump(9);
        let mut in_brackets = false;
        while self.pos < self.src.len() {
            let b = self.src.as_bytes()[self.pos];
            self.pos += 1;
            if b == b'[' {
                in_brackets = true;
            } else if b == b']' {
                in_brackets = false;
            } else if b == b'>' && !in_brackets {
                break;
            }
        }
    }

    fn skip_until(&mut self, pat: &str) {
        if let Some(idx) = self.rest().find(pat) {
            self.bump(idx + pat.len());
        } else {
            self.pos = self.src.len();
        }
    }
}

fn strip_ns(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

fn normalize_attr_name(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if let Some((ns, local)) = lower.split_once(':')
        && matches!(ns, "xlink" | "xml" | "svg")
    {
        return local.to_string();
    }
    lower
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';')
            && semi <= 12
        {
            let entity = &after[..semi];
            if let Some(rep) = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{00A0}'),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => entity[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            } {
                out.push(rep);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}
