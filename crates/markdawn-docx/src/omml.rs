use std::fmt::Write as _;

use crate::xml::{escape_attr, push_xml_text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MathStyle {
    MathItalic,
    Plain,
    Bold,
    DoubleStruck,
    Script,
}

#[derive(Debug, Clone)]
enum MathNode {
    Seq(Vec<MathNode>),
    Text { text: String, style: MathStyle },
    Frac {
        num: Box<MathNode>,
        den: Box<MathNode>,
        no_bar: bool,
    },
    Sqrt {
        deg: Option<Box<MathNode>>,
        rad: Box<MathNode>,
    },
    Script {
        base: Box<MathNode>,
        sub: Option<Box<MathNode>>,
        sup: Option<Box<MathNode>>,
    },
    Nary {
        op: &'static str,
        sub: Option<Box<MathNode>>,
        sup: Option<Box<MathNode>>,
        body: Box<MathNode>,
    },
    Delim {
        open: String,
        close: String,
        body: Box<MathNode>,
    },
    Matrix {
        rows: Vec<Vec<MathNode>>,
        open: Option<&'static str>,
        close: Option<&'static str>,
    },
    Accent {
        ch: &'static str,
        body: Box<MathNode>,
    },
    Bar {
        pos: &'static str,
        body: Box<MathNode>,
    },
    Lim {
        upper: bool,
        base: Box<MathNode>,
        lim: Box<MathNode>,
    },
}

/// Converts a LaTeX math expression into an OOXML `<m:oMath>` (or `<m:oMathPara>` when `display` is true).
pub fn write_omml_math(out: &mut String, tex: &str, display: bool, color_hex: &str, sz_half_pt: u32) {
    let trimmed = tex.trim();
    let mut parser = Parser::new(trimmed);
    let node = parser.parse_seq(&[]);
    if display {
        out.push_str("<m:oMathPara><m:oMath>");
        emit_node(out, &node, color_hex, sz_half_pt);
        out.push_str("</m:oMath></m:oMathPara>");
    } else {
        out.push_str("<m:oMath>");
        emit_node(out, &node, color_hex, sz_half_pt);
        out.push_str("</m:oMath>");
    }
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn starts_with(&self, pat: &str) -> bool {
        self.src[self.pos..].starts_with(pat)
    }

    fn parse_seq(&mut self, stop_tokens: &[&str]) -> MathNode {
        let mut items = Vec::new();
        while self.pos < self.bytes.len() {
            self.skip_ws();
            if self.pos >= self.bytes.len() {
                break;
            }
            if stop_tokens.iter().any(|t| self.starts_with(t)) {
                break;
            }
            if matches!(self.peek(), Some(b'}')) {
                break;
            }
            if self.starts_with("\\right") || self.starts_with("\\end{") {
                break;
            }
            items.push(self.parse_scripted_atom());
        }
        simplify_seq(items)
    }

    fn parse_scripted_atom(&mut self) -> MathNode {
        let atom = self.parse_atom();
        self.attach_scripts(atom)
    }

    fn attach_scripts(&mut self, mut base: MathNode) -> MathNode {
        let mut sub: Option<Box<MathNode>> = None;
        let mut sup: Option<Box<MathNode>> = None;

        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'_') if sub.is_none() => {
                    self.pos += 1;
                    sub = Some(Box::new(self.parse_arg()));
                }
                Some(b'^') if sup.is_none() => {
                    self.pos += 1;
                    sup = Some(Box::new(self.parse_arg()));
                }
                _ => break,
            }
        }

        if sub.is_none() && sup.is_none() {
            return base;
        }

        // Convert `\lim_{...}` / `\max_{...}` / `\min_{...}` into lower-limit when subscripted.
        if let MathNode::Text { ref text, style: MathStyle::Plain } = base
            && matches!(text.as_str(), "lim" | "max" | "min" | "sup" | "inf" | "limsup" | "liminf" | "argmax" | "argmin")
            && let Some(lim) = sub.take()
        {
            base = MathNode::Lim {
                upper: false,
                base: Box::new(base),
                lim,
            };
            if sup.is_none() {
                return base;
            }
        }

        MathNode::Script {
            base: Box::new(base),
            sub,
            sup,
        }
    }

    fn parse_arg(&mut self) -> MathNode {
        self.skip_ws();
        if self.pos >= self.bytes.len() {
            return MathNode::Seq(Vec::new());
        }
        if self.peek() == Some(b'{') {
            self.pos += 1;
            let inner = self.parse_seq(&[]);
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
            }
            inner
        } else {
            self.parse_atom()
        }
    }

    fn parse_bracket_opt(&mut self) -> Option<MathNode> {
        self.skip_ws();
        if self.peek() != Some(b'[') {
            return None;
        }
        self.pos += 1;
        let inner = self.parse_seq(&["]"]);
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
        }
        Some(inner)
    }

    fn parse_atom(&mut self) -> MathNode {
        self.skip_ws();
        let Some(b) = self.peek() else {
            return MathNode::Seq(Vec::new());
        };
        match b {
            b'{' => {
                self.pos += 1;
                let inner = self.parse_seq(&[]);
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                }
                inner
            }
            b'\\' => self.parse_command(),
            b'0'..=b'9' => {
                let start = self.pos;
                while self.pos < self.bytes.len()
                    && (self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'.')
                {
                    self.pos += 1;
                }
                MathNode::Text {
                    text: self.src[start..self.pos].to_string(),
                    style: MathStyle::Plain,
                }
            }
            b'a'..=b'z' | b'A'..=b'Z' => {
                let ch = self.src[self.pos..].chars().next().unwrap();
                self.pos += ch.len_utf8();
                MathNode::Text {
                    text: ch.to_string(),
                    style: MathStyle::MathItalic,
                }
            }
            _ => {
                let ch = self.src[self.pos..].chars().next().unwrap();
                self.pos += ch.len_utf8();
                let mapped = match ch {
                    '-' => "\u{2212}".to_string(),
                    '*' => "\u{2217}".to_string(),
                    _ => ch.to_string(),
                };
                MathNode::Text {
                    text: mapped,
                    style: MathStyle::Plain,
                }
            }
        }
    }

    fn parse_command(&mut self) -> MathNode {
        self.pos += 1; // skip '\\'
        if self.pos >= self.bytes.len() {
            return MathNode::Seq(Vec::new());
        }
        if !self.bytes[self.pos].is_ascii_alphabetic() {
            let ch = self.src[self.pos..].chars().next().unwrap();
            self.pos += ch.len_utf8();
            let sym = match ch {
                ',' => "\u{2009}",
                ':' | ';' => "\u{2005}",
                ' ' => "\u{00A0}",
                '!' => "",
                '{' => "{",
                '}' => "}",
                '\\' => "\n",
                '%' => "%",
                '#' => "#",
                '&' => "&",
                '$' => "$",
                '_' => "_",
                '|' => "\u{2016}",
                _ => {
                    return MathNode::Text {
                        text: ch.to_string(),
                        style: MathStyle::Plain,
                    };
                }
            };
            return MathNode::Text {
                text: sym.to_string(),
                style: MathStyle::Plain,
            };
        }

        let start = self.pos;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_alphabetic() {
            self.pos += 1;
        }
        let cmd = &self.src[start..self.pos];
        match cmd {
            "frac" | "dfrac" | "tfrac" => {
                let num = Box::new(self.parse_arg());
                let den = Box::new(self.parse_arg());
                MathNode::Frac {
                    num,
                    den,
                    no_bar: false,
                }
            }
            "binom" | "dbinom" | "tbinom" => {
                let num = Box::new(self.parse_arg());
                let den = Box::new(self.parse_arg());
                MathNode::Delim {
                    open: "(".into(),
                    close: ")".into(),
                    body: Box::new(MathNode::Frac {
                        num,
                        den,
                        no_bar: true,
                    }),
                }
            }
            "sqrt" => {
                let deg = self.parse_bracket_opt().map(Box::new);
                let rad = Box::new(self.parse_arg());
                MathNode::Sqrt { deg, rad }
            }
            "left" => {
                let open = self.read_delimiter();
                let body = Box::new(self.parse_seq(&[]));
                let close = if self.starts_with("\\right") {
                    self.pos += "\\right".len();
                    self.read_delimiter()
                } else {
                    String::new()
                };
                MathNode::Delim { open, close, body }
            }
            "right" => {
                let _ = self.read_delimiter();
                MathNode::Seq(Vec::new())
            }
            "begin" => self.parse_environment(),
            "text" | "textrm" | "mathrm" | "operatorname" | "mbox" => {
                let txt = self.read_raw_arg_or_node();
                MathNode::Text {
                    text: txt,
                    style: MathStyle::Plain,
                }
            }
            "mathbf" | "textbf" | "boldsymbol" | "bm" => {
                let inner = self.parse_arg();
                restyle_node(inner, MathStyle::Bold)
            }
            "mathit" | "textit" => {
                let inner = self.parse_arg();
                restyle_node(inner, MathStyle::MathItalic)
            }
            "mathbb" => {
                let txt = self.read_raw_arg_or_node();
                MathNode::Text {
                    text: map_blackboard(&txt),
                    style: MathStyle::DoubleStruck,
                }
            }
            "mathcal" | "mathscr" => {
                let txt = self.read_raw_arg_or_node();
                MathNode::Text {
                    text: txt,
                    style: MathStyle::Script,
                }
            }
            "hat" | "widehat" => MathNode::Accent {
                ch: "\u{0302}",
                body: Box::new(self.parse_arg()),
            },
            "tilde" | "widetilde" => MathNode::Accent {
                ch: "\u{0303}",
                body: Box::new(self.parse_arg()),
            },
            "vec" | "overrightarrow" => MathNode::Accent {
                ch: "\u{20D7}",
                body: Box::new(self.parse_arg()),
            },
            "bar" => MathNode::Accent {
                ch: "\u{0304}",
                body: Box::new(self.parse_arg()),
            },
            "dot" => MathNode::Accent {
                ch: "\u{0307}",
                body: Box::new(self.parse_arg()),
            },
            "ddot" => MathNode::Accent {
                ch: "\u{0308}",
                body: Box::new(self.parse_arg()),
            },
            "overline" => MathNode::Bar {
                pos: "top",
                body: Box::new(self.parse_arg()),
            },
            "underline" => MathNode::Bar {
                pos: "bot",
                body: Box::new(self.parse_arg()),
            },
            "underset" => {
                let lim = Box::new(self.parse_arg());
                let base = Box::new(self.parse_arg());
                MathNode::Lim {
                    upper: false,
                    base,
                    lim,
                }
            }
            "overset" => {
                let lim = Box::new(self.parse_arg());
                let base = Box::new(self.parse_arg());
                MathNode::Lim {
                    upper: true,
                    base,
                    lim,
                }
            }
            "sum" | "prod" | "coprod" | "int" | "iint" | "iiint" | "oint" | "bigcup"
            | "bigcap" | "bigoplus" | "bigotimes" | "bigwedge" | "bigvee" => {
                let op = nary_symbol(cmd);
                let mut sub = None;
                let mut sup = None;
                loop {
                    self.skip_ws();
                    match self.peek() {
                        Some(b'_') if sub.is_none() => {
                            self.pos += 1;
                            sub = Some(Box::new(self.parse_arg()));
                        }
                        Some(b'^') if sup.is_none() => {
                            self.pos += 1;
                            sup = Some(Box::new(self.parse_arg()));
                        }
                        _ => break,
                    }
                }
                let body = Box::new(self.parse_nary_body());
                MathNode::Nary { op, sub, sup, body }
            }
            "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "arcsin" | "arccos" | "arctan"
            | "sinh" | "cosh" | "tanh" | "log" | "ln" | "lg" | "exp" | "lim" | "limsup"
            | "liminf" | "max" | "min" | "sup" | "inf" | "det" | "dim" | "gcd" | "deg"
            | "arg" | "hom" | "ker" | "Pr" | "mod" | "bmod" | "pmod" => MathNode::Text {
                text: cmd.to_string(),
                style: MathStyle::Plain,
            },
            "limits" | "nolimits" | "displaystyle" | "textstyle" | "scriptstyle" => {
                MathNode::Seq(Vec::new())
            }
            _ => {
                let sym = symbol_for(cmd);
                let style = if is_greek_lower(cmd) {
                    MathStyle::MathItalic
                } else {
                    MathStyle::Plain
                };
                MathNode::Text {
                    text: sym.to_string(),
                    style,
                }
            }
        }
    }

    fn parse_nary_body(&mut self) -> MathNode {
        let mut items = Vec::new();
        while self.pos < self.bytes.len() {
            self.skip_ws();
            if self.pos >= self.bytes.len() {
                break;
            }
            if matches!(
                self.peek(),
                Some(b'}' | b')' | b']' | b',' | b'=' | b'<' | b'>' | b'+' | b'-' | b'&')
            ) {
                break;
            }
            if self.starts_with("\\right")
                || self.starts_with("\\end{")
                || self.starts_with("\\\\")
                || self.starts_with("\\leq")
                || self.starts_with("\\le")
                || self.starts_with("\\geq")
                || self.starts_with("\\ge")
                || self.starts_with("\\neq")
                || self.starts_with("\\approx")
                || self.starts_with("\\equiv")
                || self.starts_with("\\to")
                || self.starts_with("\\rightarrow")
                || self.starts_with("\\Rightarrow")
            {
                break;
            }
            items.push(self.parse_scripted_atom());
        }
        if items.is_empty() {
            MathNode::Text {
                text: "\u{200B}".into(),
                style: MathStyle::Plain,
            }
        } else {
            simplify_seq(items)
        }
    }

    fn read_delimiter(&mut self) -> String {
        self.skip_ws();
        if self.pos >= self.bytes.len() {
            return String::new();
        }
        if self.peek() == Some(b'\\') {
            self.pos += 1;
            if self.pos < self.bytes.len() && !self.bytes[self.pos].is_ascii_alphabetic() {
                let ch = self.src[self.pos..].chars().next().unwrap();
                self.pos += ch.len_utf8();
                return match ch {
                    '|' => "\u{2016}".into(),
                    '{' => "{".into(),
                    '}' => "}".into(),
                    _ => ch.to_string(),
                };
            }
            let start = self.pos;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_alphabetic() {
                self.pos += 1;
            }
            let cmd = &self.src[start..self.pos];
            return match cmd {
                "langle" => "\u{27E8}".into(),
                "rangle" => "\u{27E9}".into(),
                "lfloor" => "\u{230A}".into(),
                "rfloor" => "\u{230B}".into(),
                "lceil" => "\u{2308}".into(),
                "rceil" => "\u{2309}".into(),
                "lbrace" => "{".into(),
                "rbrace" => "}".into(),
                "lvert" | "rvert" => "|".into(),
                "lVert" | "rVert" => "\u{2016}".into(),
                _ => symbol_for(cmd).into(),
            };
        }
        let ch = self.src[self.pos..].chars().next().unwrap();
        self.pos += ch.len_utf8();
        if ch == '.' {
            String::new()
        } else {
            ch.to_string()
        }
    }

    fn read_raw_arg_or_node(&mut self) -> String {
        self.skip_ws();
        if self.peek() == Some(b'{') {
            self.pos += 1;
            let start = self.pos;
            let mut depth = 1usize;
            while self.pos < self.bytes.len() && depth > 0 {
                match self.bytes[self.pos] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            let s = self.src[start..self.pos].to_string();
                            self.pos += 1;
                            return s;
                        }
                    }
                    _ => {}
                }
                self.pos += 1;
            }
            self.src[start..].to_string()
        } else if self.pos < self.bytes.len() {
            let ch = self.src[self.pos..].chars().next().unwrap();
            self.pos += ch.len_utf8();
            ch.to_string()
        } else {
            String::new()
        }
    }

    fn parse_environment(&mut self) -> MathNode {
        let env = self.read_raw_arg_or_node();
        let (open, close) = match env.as_str() {
            "pmatrix" | "pmatrix*" => (Some("("), Some(")")),
            "bmatrix" | "bmatrix*" => (Some("["), Some("]")),
            "Bmatrix" | "Bmatrix*" => (Some("{"), Some("}")),
            "vmatrix" | "vmatrix*" => (Some("|"), Some("|")),
            "Vmatrix" | "Vmatrix*" => (Some("\u{2016}"), Some("\u{2016}")),
            "cases" | "dcases" => (Some("{"), Some("")),
            _ => (None, None),
        };

        let mut rows: Vec<Vec<MathNode>> = Vec::new();
        let mut cur_row: Vec<MathNode> = Vec::new();
        loop {
            let cell = self.parse_seq(&["&", "\\\\"]);
            cur_row.push(cell);
            self.skip_ws();
            if self.starts_with("&") {
                self.pos += 1;
                continue;
            }
            if self.starts_with("\\\\") {
                self.pos += 2;
                // Optional `[length]` spacing after `\\`
                let _ = self.parse_bracket_opt();
                rows.push(std::mem::take(&mut cur_row));
                continue;
            }
            if self.starts_with("\\end{") {
                self.pos += "\\end".len();
                let _ = self.read_raw_arg_or_node();
                break;
            }
            break;
        }
        if !cur_row.is_empty() {
            rows.push(cur_row);
        }
        if rows.is_empty() {
            rows.push(vec![MathNode::Seq(Vec::new())]);
        }
        let max_cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        for row in &mut rows {
            while row.len() < max_cols {
                row.push(MathNode::Seq(Vec::new()));
            }
        }
        MathNode::Matrix { rows, open, close }
    }
}

fn simplify_seq(items: Vec<MathNode>) -> MathNode {
    if items.len() == 1 {
        items.into_iter().next().unwrap()
    } else {
        MathNode::Seq(items)
    }
}

fn restyle_node(node: MathNode, target: MathStyle) -> MathNode {
    match node {
        MathNode::Text { text, .. } => MathNode::Text { text, style: target },
        MathNode::Seq(list) => {
            MathNode::Seq(list.into_iter().map(|n| restyle_node(n, target)).collect())
        }
        other => other,
    }
}

fn emit_node(out: &mut String, node: &MathNode, color_hex: &str, sz: u32) {
    match node {
        MathNode::Seq(items) => {
            for item in items {
                emit_node(out, item, color_hex, sz);
            }
        }
        MathNode::Text { text, style } => {
            if text.is_empty() {
                return;
            }
            out.push_str("<m:r>");
            match style {
                MathStyle::Plain => out.push_str("<m:rPr><m:sty m:val=\"p\"/></m:rPr>"),
                MathStyle::Bold => out.push_str("<m:rPr><m:sty m:val=\"b\"/></m:rPr>"),
                MathStyle::Script => out.push_str("<m:rPr><m:scr m:val=\"script\"/></m:rPr>"),
                MathStyle::MathItalic | MathStyle::DoubleStruck => {}
            }
            let _ = write!(
                out,
                "<w:rPr><w:rFonts w:ascii=\"Cambria Math\" w:hAnsi=\"Cambria Math\"/><w:color w:val=\"{color_hex}\"/><w:sz w:val=\"{sz}\"/><w:szCs w:val=\"{sz}\"/></w:rPr>"
            );
            out.push_str("<m:t xml:space=\"preserve\">");
            push_xml_text(out, text);
            out.push_str("</m:t></m:r>");
        }
        MathNode::Frac { num, den, no_bar } => {
            out.push_str("<m:f>");
            if *no_bar {
                out.push_str("<m:fPr><m:type m:val=\"noBar\"/></m:fPr>");
            } else {
                out.push_str("<m:fPr><m:type m:val=\"bar\"/></m:fPr>");
            }
            out.push_str("<m:num>");
            emit_node(out, num, color_hex, sz);
            out.push_str("</m:num><m:den>");
            emit_node(out, den, color_hex, sz);
            out.push_str("</m:den></m:f>");
        }
        MathNode::Sqrt { deg, rad } => {
            out.push_str("<m:rad>");
            if deg.is_none() {
                out.push_str("<m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/>");
            } else {
                out.push_str("<m:radPr/><m:deg>");
                if let Some(d) = deg {
                    emit_node(out, d, color_hex, sz);
                }
                out.push_str("</m:deg>");
            }
            out.push_str("<m:e>");
            emit_node(out, rad, color_hex, sz);
            out.push_str("</m:e></m:rad>");
        }
        MathNode::Script { base, sub, sup } => match (sub, sup) {
            (Some(s), None) => {
                out.push_str("<m:sSub><m:e>");
                emit_node(out, base, color_hex, sz);
                out.push_str("</m:e><m:sub>");
                emit_node(out, s, color_hex, sz);
                out.push_str("</m:sub></m:sSub>");
            }
            (None, Some(p)) => {
                out.push_str("<m:sSup><m:e>");
                emit_node(out, base, color_hex, sz);
                out.push_str("</m:e><m:sup>");
                emit_node(out, p, color_hex, sz);
                out.push_str("</m:sup></m:sSup>");
            }
            (Some(s), Some(p)) => {
                out.push_str("<m:sSubSup><m:e>");
                emit_node(out, base, color_hex, sz);
                out.push_str("</m:e><m:sub>");
                emit_node(out, s, color_hex, sz);
                out.push_str("</m:sub><m:sup>");
                emit_node(out, p, color_hex, sz);
                out.push_str("</m:sup></m:sSubSup>");
            }
            (None, None) => emit_node(out, base, color_hex, sz),
        },
        MathNode::Nary { op, sub, sup, body } => {
            out.push_str("<m:nary><m:naryPr>");
            let _ = write!(out, "<m:chr m:val=\"{}\"/>", escape_attr(op));
            out.push_str("<m:limLoc m:val=\"undOvr\"/>");
            if sub.is_none() {
                out.push_str("<m:subHide m:val=\"1\"/>");
            }
            if sup.is_none() {
                out.push_str("<m:supHide m:val=\"1\"/>");
            }
            out.push_str("</m:naryPr>");
            if let Some(s) = sub {
                out.push_str("<m:sub>");
                emit_node(out, s, color_hex, sz);
                out.push_str("</m:sub>");
            } else {
                out.push_str("<m:sub/>");
            }
            if let Some(p) = sup {
                out.push_str("<m:sup>");
                emit_node(out, p, color_hex, sz);
                out.push_str("</m:sup>");
            } else {
                out.push_str("<m:sup/>");
            }
            out.push_str("<m:e>");
            emit_node(out, body, color_hex, sz);
            out.push_str("</m:e></m:nary>");
        }
        MathNode::Delim { open, close, body } => {
            let _ = write!(
                out,
                "<m:d><m:dPr><m:begChr m:val=\"{}\"/><m:endChr m:val=\"{}\"/></m:dPr><m:e>",
                escape_attr(open),
                escape_attr(close)
            );
            emit_node(out, body, color_hex, sz);
            out.push_str("</m:e></m:d>");
        }
        MathNode::Matrix { rows, open, close } => {
            if let (Some(o), Some(c)) = (open, close) {
                let _ = write!(
                    out,
                    "<m:d><m:dPr><m:begChr m:val=\"{}\"/><m:endChr m:val=\"{}\"/></m:dPr><m:e>",
                    escape_attr(o),
                    escape_attr(c)
                );
            }
            let cols = rows.first().map_or(1, Vec::len).max(1);
            let _ = write!(
                out,
                "<m:m><m:mPr><m:mcs><m:mc><m:mcPr><m:count m:val=\"{cols}\"/><m:mcJc m:val=\"center\"/></m:mcPr></m:mc></m:mcs></m:mPr>"
            );
            for row in rows {
                out.push_str("<m:mr>");
                for cell in row {
                    out.push_str("<m:e>");
                    emit_node(out, cell, color_hex, sz);
                    out.push_str("</m:e>");
                }
                out.push_str("</m:mr>");
            }
            out.push_str("</m:m>");
            if open.is_some() && close.is_some() {
                out.push_str("</m:e></m:d>");
            }
        }
        MathNode::Accent { ch, body } => {
            let _ = write!(
                out,
                "<m:acc><m:accPr><m:chr m:val=\"{}\"/></m:accPr><m:e>",
                escape_attr(ch)
            );
            emit_node(out, body, color_hex, sz);
            out.push_str("</m:e></m:acc>");
        }
        MathNode::Bar { pos, body } => {
            let _ = write!(
                out,
                "<m:bar><m:barPr><m:pos m:val=\"{pos}\"/></m:barPr><m:e>"
            );
            emit_node(out, body, color_hex, sz);
            out.push_str("</m:e></m:bar>");
        }
        MathNode::Lim { upper, base, lim } => {
            let tag = if *upper { "m:limUpp" } else { "m:limLow" };
            let _ = write!(out, "<{tag}><m:e>");
            emit_node(out, base, color_hex, sz);
            out.push_str("</m:e><m:lim>");
            emit_node(out, lim, color_hex, sz);
            let _ = write!(out, "</m:lim></{tag}>");
        }
    }
}

fn nary_symbol(cmd: &str) -> &'static str {
    match cmd {
        "sum" => "\u{2211}",
        "prod" => "\u{220F}",
        "coprod" => "\u{2210}",
        "int" => "\u{222B}",
        "iint" => "\u{222C}",
        "iiint" => "\u{222D}",
        "oint" => "\u{222E}",
        "bigcup" => "\u{22C3}",
        "bigcap" => "\u{22C2}",
        "bigoplus" => "\u{2A01}",
        "bigotimes" => "\u{2A02}",
        "bigwedge" => "\u{22C0}",
        "bigvee" => "\u{22C1}",
        _ => "\u{2211}",
    }
}

fn is_greek_lower(cmd: &str) -> bool {
    matches!(
        cmd,
        "alpha"
            | "beta"
            | "gamma"
            | "delta"
            | "epsilon"
            | "varepsilon"
            | "zeta"
            | "eta"
            | "theta"
            | "vartheta"
            | "iota"
            | "kappa"
            | "lambda"
            | "mu"
            | "nu"
            | "xi"
            | "pi"
            | "varpi"
            | "rho"
            | "varrho"
            | "sigma"
            | "varsigma"
            | "tau"
            | "upsilon"
            | "phi"
            | "varphi"
            | "chi"
            | "psi"
            | "omega"
    )
}

fn map_blackboard(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'C' => '\u{2102}',
            'H' => '\u{210D}',
            'N' => '\u{2115}',
            'P' => '\u{2119}',
            'Q' => '\u{211A}',
            'R' => '\u{211D}',
            'Z' => '\u{2124}',
            _ => c,
        })
        .collect()
}

fn symbol_for(cmd: &str) -> &str {
    match cmd {
        "alpha" => "\u{03B1}",
        "beta" => "\u{03B2}",
        "gamma" => "\u{03B3}",
        "delta" => "\u{03B4}",
        "epsilon" | "varepsilon" => "\u{03B5}",
        "zeta" => "\u{03B6}",
        "eta" => "\u{03B7}",
        "theta" | "vartheta" => "\u{03B8}",
        "iota" => "\u{03B9}",
        "kappa" => "\u{03BA}",
        "lambda" => "\u{03BB}",
        "mu" => "\u{03BC}",
        "nu" => "\u{03BD}",
        "xi" => "\u{03BE}",
        "pi" | "varpi" => "\u{03C0}",
        "rho" | "varrho" => "\u{03C1}",
        "sigma" | "varsigma" => "\u{03C3}",
        "tau" => "\u{03C4}",
        "upsilon" => "\u{03C5}",
        "phi" | "varphi" => "\u{03C6}",
        "chi" => "\u{03C7}",
        "psi" => "\u{03C8}",
        "omega" => "\u{03C9}",
        "Gamma" => "\u{0393}",
        "Delta" => "\u{0394}",
        "Theta" => "\u{0398}",
        "Lambda" => "\u{039B}",
        "Xi" => "\u{039E}",
        "Pi" => "\u{03A0}",
        "Sigma" => "\u{03A3}",
        "Upsilon" => "\u{03A5}",
        "Phi" => "\u{03A6}",
        "Psi" => "\u{03A8}",
        "Omega" => "\u{03A9}",
        "infty" => "\u{221E}",
        "partial" => "\u{2202}",
        "nabla" => "\u{2207}",
        "pm" => "\u{00B1}",
        "mp" => "\u{2213}",
        "times" => "\u{00D7}",
        "div" => "\u{00F7}",
        "cdot" => "\u{22C5}",
        "ast" => "\u{2217}",
        "star" => "\u{22C6}",
        "circ" => "\u{2218}",
        "bullet" => "\u{2022}",
        "oplus" => "\u{2295}",
        "otimes" => "\u{2297}",
        "leq" | "le" => "\u{2264}",
        "geq" | "ge" => "\u{2265}",
        "neq" | "ne" => "\u{2260}",
        "approx" => "\u{2248}",
        "equiv" => "\u{2261}",
        "sim" => "\u{223C}",
        "simeq" => "\u{2243}",
        "cong" => "\u{2245}",
        "propto" => "\u{221D}",
        "ll" => "\u{226A}",
        "gg" => "\u{226B}",
        "to" | "rightarrow" => "\u{2192}",
        "leftarrow" => "\u{2190}",
        "leftrightarrow" => "\u{2194}",
        "mapsto" => "\u{21A6}",
        "Rightarrow" => "\u{21D2}",
        "Leftarrow" => "\u{21D0}",
        "Leftrightarrow" | "iff" => "\u{21D4}",
        "forall" => "\u{2200}",
        "exists" => "\u{2203}",
        "nexists" => "\u{2204}",
        "neg" | "lnot" => "\u{00AC}",
        "land" | "wedge" => "\u{2227}",
        "lor" | "vee" => "\u{2228}",
        "in" => "\u{2208}",
        "notin" => "\u{2209}",
        "ni" => "\u{220B}",
        "subset" => "\u{2282}",
        "subseteq" => "\u{2286}",
        "supset" => "\u{2283}",
        "supseteq" => "\u{2287}",
        "cup" => "\u{222A}",
        "cap" => "\u{2229}",
        "setminus" => "\u{2216}",
        "emptyset" | "varnothing" => "\u{2205}",
        "dots" | "ldots" => "\u{2026}",
        "cdots" => "\u{22EF}",
        "vdots" => "\u{22EE}",
        "ddots" => "\u{22F1}",
        "langle" => "\u{27E8}",
        "rangle" => "\u{27E9}",
        "lfloor" => "\u{230A}",
        "rfloor" => "\u{230B}",
        "lceil" => "\u{2308}",
        "rceil" => "\u{2309}",
        "prime" => "\u{2032}",
        "hbar" => "\u{210F}",
        "ell" => "\u{2113}",
        "Re" => "\u{211C}",
        "Im" => "\u{2111}",
        "aleph" => "\u{2135}",
        "therefore" => "\u{2234}",
        "because" => "\u{2235}",
        "quad" => "\u{2003}",
        "qquad" => "\u{2003}\u{2003}",
        _ => cmd,
    }
}
