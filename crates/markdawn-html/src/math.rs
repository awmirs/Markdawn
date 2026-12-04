/// Converts common LaTeX math syntax (`\frac`, `\sqrt`, Greek symbols, scripts, operators)
/// into semantic HTML without any external JS/CDN dependency.
pub fn render_math_html(tex: &str, display: bool) -> String {
    let body = convert_expr(tex.trim());
    if display {
        format!("<div class=\"md-math-block\"><span class=\"md-math\">{body}</span></div>")
    } else {
        format!("<span class=\"md-math md-math-inline\">{body}</span>")
    }
}

fn convert_expr(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    let bytes = s.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                if !bytes[i].is_ascii_alphabetic() {
                    let sym = match bytes[i] {
                        b',' | b':' | b';' => "\u{2009}",
                        b' ' => "&nbsp;",
                        b'\\' => "<br/>",
                        b'{' => "{",
                        b'}' => "}",
                        b'%' => "%",
                        b'_' => "_",
                        b'$' => "$",
                        other => {
                            out.push(other as char);
                            i += 1;
                            continue;
                        }
                    };
                    out.push_str(sym);
                    i += 1;
                    continue;
                }
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let cmd = &s[start..i];
                match cmd {
                    "frac" | "dfrac" | "tfrac" => {
                        let (num, next1) = read_arg(s, i);
                        let (den, next2) = read_arg(s, next1);
                        i = next2;
                        out.push_str(&format!(
                            "<span class=\"md-frac\"><span class=\"md-frac-num\">{}</span><span class=\"md-frac-den\">{}</span></span>",
                            convert_expr(num),
                            convert_expr(den)
                        ));
                    }
                    "sqrt" => {
                        let (arg, next) = read_arg(s, i);
                        i = next;
                        out.push_str(&format!(
                            "<span class=\"md-sqrt\">&radic;<span class=\"md-sqrt-rad\">{}</span></span>",
                            convert_expr(arg)
                        ));
                    }
                    "text" | "mathrm" | "textrm" => {
                        let (arg, next) = read_arg(s, i);
                        i = next;
                        out.push_str("<span class=\"md-math-rm\">");
                        push_escaped(&mut out, arg);
                        out.push_str("</span>");
                    }
                    "mathbf" | "boldsymbol" => {
                        let (arg, next) = read_arg(s, i);
                        i = next;
                        out.push_str("<strong>");
                        out.push_str(&convert_expr(arg));
                        out.push_str("</strong>");
                    }
                    "left" | "right" => {}
                    _ => out.push_str(symbol_for(cmd)),
                }
            }
            b'^' | b'_' => {
                let tag = if bytes[i] == b'^' { "sup" } else { "sub" };
                let (arg, next) = read_arg(s, i + 1);
                i = next;
                out.push('<');
                out.push_str(tag);
                out.push('>');
                out.push_str(&convert_expr(arg));
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
            }
            b'{' => {
                let (arg, next) = read_braced(s, i);
                i = next;
                out.push_str(&convert_expr(arg));
            }
            b'&' => {
                out.push_str("&amp;");
                i += 1;
            }
            b'<' => {
                out.push_str("&lt;");
                i += 1;
            }
            b'>' => {
                out.push_str("&gt;");
                i += 1;
            }
            _ => {
                let ch = s[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

fn read_arg(s: &str, mut i: usize) -> (&str, usize) {
    let bytes = s.as_bytes();
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() {
        return ("", i);
    }
    if bytes[i] == b'{' {
        return read_braced(s, i);
    }
    let ch = s[i..].chars().next().unwrap();
    (&s[i..i + ch.len_utf8()], i + ch.len_utf8())
}

fn read_braced(s: &str, open: usize) -> (&str, usize) {
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return (&s[open + 1..i], i + 1);
                }
            }
            _ => {}
        }
        i += s[i..].chars().next().map_or(1, char::len_utf8);
    }
    (&s[open + 1..], s.len())
}

fn symbol_for(cmd: &str) -> &str {
    match cmd {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" => "θ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" => "π",
        "rho" => "ρ",
        "sigma" => "σ",
        "tau" => "τ",
        "phi" | "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Sigma" => "Σ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "sum" => "∑",
        "prod" => "∏",
        "int" => "∫",
        "oint" => "∮",
        "infty" => "∞",
        "partial" => "∂",
        "nabla" => "∇",
        "pm" => "±",
        "mp" => "∓",
        "times" => "×",
        "div" => "÷",
        "cdot" => "·",
        "leq" | "le" => "≤",
        "geq" | "ge" => "≥",
        "neq" | "ne" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "sim" => "∼",
        "to" | "rightarrow" => "→",
        "leftarrow" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" => "⇔",
        "forall" => "∀",
        "exists" => "∃",
        "in" => "∈",
        "notin" => "∉",
        "subset" => "⊂",
        "subseteq" => "⊆",
        "cup" => "∪",
        "cap" => "∩",
        "emptyset" | "varnothing" => "∅",
        "dots" | "ldots" => "…",
        "cdots" => "⋯",
        "langle" => "⟨",
        "rangle" => "⟩",
        _ => cmd,
    }
}

fn push_escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}
