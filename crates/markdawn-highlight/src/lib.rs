#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Keyword,
    Type,
    String,
    Number,
    Comment,
    Function,
    Operator,
    Punctuation,
    Attribute,
    DiffAdd,
    DiffDel,
    DiffHeader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token<'a> {
    pub kind: TokenKind,
    pub text: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Rust,
    JsTs,
    Python,
    Go,
    JavaKotlin,
    CLike,
    Json,
    Toml,
    Yaml,
    Sql,
    Shell,
    Markup,
    Css,
    Diff,
    Plain,
}

impl Language {
    pub fn from_info(info: Option<&str>) -> Self {
        let Some(raw) = info else {
            return Self::Plain;
        };
        let lang = raw
            .split(|c: char| c.is_whitespace() || c == '{' || c == ',')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        match lang.as_str() {
            "rust" | "rs" => Self::Rust,
            "js" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" | "mjs" => Self::JsTs,
            "py" | "python" => Self::Python,
            "go" | "golang" => Self::Go,
            "java" | "kt" | "kts" | "kotlin" | "scala" => Self::JavaKotlin,
            "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "csharp" | "cs" => Self::CLike,
            "json" | "jsonc" => Self::Json,
            "toml" => Self::Toml,
            "yaml" | "yml" => Self::Yaml,
            "sql" | "postgres" | "sqlite" | "mysql" => Self::Sql,
            "sh" | "bash" | "zsh" | "shell" | "console" => Self::Shell,
            "html" | "xml" | "svg" | "xhtml" => Self::Markup,
            "css" | "scss" => Self::Css,
            "diff" | "patch" => Self::Diff,
            _ => Self::Plain,
        }
    }

    fn hash_comments(self) -> bool {
        matches!(self, Self::Python | Self::Toml | Self::Yaml | Self::Shell)
    }

    fn slash_comments(self) -> bool {
        matches!(
            self,
            Self::Rust | Self::JsTs | Self::Go | Self::JavaKotlin | Self::CLike | Self::Css
        )
    }

    fn dash_comments(self) -> bool {
        matches!(self, Self::Sql)
    }

    fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::Rust => &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else",
                "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match",
                "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct",
                "super", "trait", "true", "type", "unsafe", "use", "where", "while",
            ],
            Self::JsTs => &[
                "as", "async", "await", "break", "case", "catch", "class", "const", "continue",
                "debugger", "default", "delete", "do", "else", "enum", "export", "extends",
                "false", "finally", "for", "from", "function", "if", "implements", "import", "in",
                "instanceof", "interface", "let", "new", "null", "of", "private", "public",
                "readonly", "return", "static", "super", "switch", "this", "throw", "true", "try",
                "type", "typeof", "undefined", "var", "void", "while", "with", "yield",
            ],
            Self::Python => &[
                "and", "as", "assert", "async", "await", "break", "class", "continue", "def",
                "del", "elif", "else", "except", "False", "finally", "for", "from", "global", "if",
                "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise",
                "return", "True", "try", "while", "with", "yield",
            ],
            Self::Go => &[
                "break", "case", "chan", "const", "continue", "default", "defer", "else",
                "fallthrough", "false", "for", "func", "go", "goto", "if", "import", "interface",
                "map", "nil", "package", "range", "return", "select", "struct", "switch", "true",
                "type", "var",
            ],
            Self::JavaKotlin => &[
                "abstract", "as", "break", "by", "case", "catch", "class", "companion", "const",
                "continue", "data", "default", "do", "else", "enum", "extends", "false", "final",
                "finally", "for", "fun", "if", "implements", "import", "in", "interface", "is",
                "lateinit", "new", "null", "object", "open", "override", "package", "private",
                "protected", "public", "return", "sealed", "static", "super", "suspend", "switch",
                "this", "throw", "throws", "true", "try", "val", "var", "void", "when", "while",
            ],
            Self::CLike => &[
                "auto", "break", "case", "class", "const", "constexpr", "continue", "default",
                "delete", "do", "else", "enum", "extern", "false", "for", "friend", "goto", "if",
                "inline", "namespace", "new", "nullptr", "operator", "private", "protected",
                "public", "return", "sizeof", "static", "struct", "switch", "template", "this",
                "throw", "true", "try", "typedef", "typename", "union", "using", "virtual", "void",
                "volatile", "while",
            ],
            Self::Json | Self::Toml | Self::Yaml => &["true", "false", "null", "yes", "no"],
            Self::Sql => &[
                "ADD", "ALL", "ALTER", "AND", "AS", "ASC", "BEGIN", "BETWEEN", "BY", "CASE",
                "COMMIT", "CREATE", "DELETE", "DESC", "DISTINCT", "DROP", "ELSE", "END", "EXISTS",
                "FALSE", "FROM", "GROUP", "HAVING", "IF", "IN", "INDEX", "INNER", "INSERT", "INTO",
                "IS", "JOIN", "KEY", "LEFT", "LIKE", "LIMIT", "NOT", "NULL", "ON", "OR", "ORDER",
                "OUTER", "PRIMARY", "RIGHT", "ROLLBACK", "SELECT", "SET", "TABLE", "THEN", "TRUE",
                "UNION", "UPDATE", "VALUES", "WHEN", "WHERE", "WITH",
            ],
            Self::Shell => &[
                "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function",
                "if", "in", "local", "return", "select", "then", "until", "while",
            ],
            Self::Css => &["important", "from", "to", "media", "page", "import", "keyframes"],
            _ => &[],
        }
    }

    fn is_keyword(self, ident: &str) -> bool {
        let kws = self.keywords();
        if matches!(self, Self::Sql) {
            kws.iter().any(|k| k.eq_ignore_ascii_case(ident))
        } else {
            kws.contains(&ident)
        }
    }
}

pub fn tokenize<'a>(code: &'a str, info: Option<&str>) -> Vec<Token<'a>> {
    let lang = Language::from_info(info);
    if lang == Language::Plain {
        return vec![Token {
            kind: TokenKind::Plain,
            text: code,
        }];
    }
    if lang == Language::Diff {
        return tokenize_diff(code);
    }

    let mut out = Vec::new();
    let bytes = code.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];

        // Whitespace
        if b.is_ascii_whitespace() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            push_merged(&mut out, TokenKind::Plain, &code[start..i]);
            continue;
        }

        // Line comments: `//`, `#`, `--`
        if (lang.slash_comments() && bytes[i..].starts_with(b"//"))
            || (lang.hash_comments() && b == b'#')
            || (lang.dash_comments() && bytes[i..].starts_with(b"--"))
        {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            out.push(Token {
                kind: TokenKind::Comment,
                text: &code[start..i],
            });
            continue;
        }

        // Block comments: `/* ... */` or `<!-- ... -->`
        if lang.slash_comments() && bytes[i..].starts_with(b"/*") {
            let start = i;
            i += 2;
            while i < bytes.len() && !bytes[i..].starts_with(b"*/") {
                i += code[i..].chars().next().map_or(1, char::len_utf8);
            }
            if i < bytes.len() {
                i += 2;
            }
            out.push(Token {
                kind: TokenKind::Comment,
                text: &code[start..i],
            });
            continue;
        }
        if lang == Language::Markup && bytes[i..].starts_with(b"<!--") {
            let start = i;
            i += 4;
            while i < bytes.len() && !bytes[i..].starts_with(b"-->") {
                i += code[i..].chars().next().map_or(1, char::len_utf8);
            }
            if i < bytes.len() {
                i += 3;
            }
            out.push(Token {
                kind: TokenKind::Comment,
                text: &code[start..i],
            });
            continue;
        }

        // Rust attributes `#[...]` / `#![...]` or Java/Python `@attr`
        if (lang == Language::Rust && (bytes[i..].starts_with(b"#[") || bytes[i..].starts_with(b"#![")))
            || (matches!(lang, Language::Python | Language::JavaKotlin | Language::Css) && b == b'@')
        {
            let start = i;
            if b == b'#' {
                let mut depth = 0usize;
                while i < bytes.len() {
                    if bytes[i] == b'[' {
                        depth += 1;
                    } else if bytes[i] == b']' {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    } else if bytes[i] == b'\n' && depth == 0 {
                        break;
                    }
                    i += code[i..].chars().next().map_or(1, char::len_utf8);
                }
            } else {
                i += 1;
                while i < bytes.len() && is_ident_continue(bytes[i]) {
                    i += 1;
                }
            }
            out.push(Token {
                kind: TokenKind::Attribute,
                text: &code[start..i],
            });
            continue;
        }

        // Strings (`"`, `'`, `` ` ``)
        if b == b'"' || (b == b'\'' && lang != Language::Rust) || (b == b'`' && matches!(lang, Language::JsTs | Language::Go | Language::Shell | Language::Sql)) {
            let start = i;
            let quote = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() && quote != b'`' {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' && !matches!(lang, Language::JsTs | Language::Go | Language::Python | Language::Rust | Language::Toml) {
                    break;
                }
                i += code[i..].chars().next().map_or(1, char::len_utf8);
            }
            out.push(Token {
                kind: TokenKind::String,
                text: &code[start..i],
            });
            continue;
        }

        // Rust char literal vs lifetime (`'a` vs `'x'`)
        if b == b'\'' && lang == Language::Rust {
            if let Some(end) = try_rust_char_or_lifetime(code, i) {
                let kind = if code[i..end].ends_with('\'') {
                    TokenKind::String
                } else {
                    TokenKind::Type
                };
                out.push(Token {
                    kind,
                    text: &code[i..end],
                });
                i = end;
                continue;
            }
        }

        // Numbers
        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || bytes[i] == b'_'
                    || (bytes[i] == b'.'
                        && i + 1 < bytes.len()
                        && bytes[i + 1].is_ascii_digit()))
                {
                    i += 1;
                }
            out.push(Token {
                kind: TokenKind::Number,
                text: &code[start..i],
            });
            continue;
        }

        // Identifiers / Keywords / Types / Function Calls / Markup tags
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < bytes.len() && (is_ident_continue(bytes[i]) || (lang == Language::Css && bytes[i] == b'-')) {
                i += 1;
            }
            let ident = &code[start..i];
            let next_non_ws = code[i..].bytes().find(|c| !c.is_ascii_whitespace());

            let kind = if lang.is_keyword(ident) {
                TokenKind::Keyword
            } else if lang == Language::Rust && next_non_ws == Some(b'!') {
                TokenKind::Attribute
            } else if matches!(lang, Language::Json | Language::Toml | Language::Yaml)
                && next_non_ws == Some(b':')
                || (matches!(lang, Language::Toml) && next_non_ws == Some(b'='))
            {
                TokenKind::Attribute
            } else if next_non_ws == Some(b'(') {
                TokenKind::Function
            } else if ident.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && ident.chars().any(|c| c.is_ascii_lowercase())
            {
                TokenKind::Type
            } else if lang == Language::Markup
                && start > 0
                && matches!(bytes[start - 1], b'<' | b'/')
            {
                TokenKind::Keyword
            } else {
                TokenKind::Plain
            };
            push_merged(&mut out, kind, ident);
            continue;
        }

        // Operators vs Punctuation
        if b < 0x80 {
            let kind = if matches!(b, b'(' | b')' | b'{' | b'}' | b'[' | b']' | b',' | b';' | b'.' | b':') {
                TokenKind::Punctuation
            } else {
                TokenKind::Operator
            };
            push_merged(&mut out, kind, &code[i..i + 1]);
            i += 1;
        } else {
            let ch = code[i..].chars().next().unwrap();
            push_merged(&mut out, TokenKind::Plain, &code[i..i + ch.len_utf8()]);
            i += ch.len_utf8();
        }
    }

    out
}

fn tokenize_diff(code: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < code.len() {
        let rest = &code[pos..];
        let len = rest.find('\n').map_or(rest.len(), |n| n + 1);
        let line = &rest[..len];
        let kind = if line.starts_with("@@")
            || line.starts_with("diff ")
            || line.starts_with("index ")
            || line.starts_with("+++")
            || line.starts_with("---")
        {
            TokenKind::DiffHeader
        } else if line.starts_with('+') {
            TokenKind::DiffAdd
        } else if line.starts_with('-') {
            TokenKind::DiffDel
        } else {
            TokenKind::Plain
        };
        out.push(Token { kind, text: line });
        pos += len;
    }
    out
}

fn try_rust_char_or_lifetime(code: &str, start: usize) -> Option<usize> {
    let rest = &code[start + 1..];
    if let Some(after) = rest.strip_prefix('\\') {
        let mut chars = after.char_indices();
        let (_, _) = chars.next()?;
        for (idx, c) in chars {
            if c == '\'' {
                return Some(start + 2 + idx + 1);
            }
            if c == '\n' {
                return None;
            }
        }
        return None;
    }
    let mut chars = rest.chars();
    let c1 = chars.next()?;
    if c1 == '\'' || c1 == '\n' {
        return None;
    }
    if chars.next() == Some('\'') {
        return Some(start + 1 + c1.len_utf8() + 1);
    }
    if c1.is_ascii_alphabetic() || c1 == '_' {
        let mut end = start + 1 + c1.len_utf8();
        while end < code.len() && is_ident_continue(code.as_bytes()[end]) {
            end += 1;
        }
        return Some(end);
    }
    None
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn push_merged<'a>(out: &mut Vec<Token<'a>>, kind: TokenKind, text: &'a str) {
    if text.is_empty() {
        return;
    }
    if let Some(prev) = out.last_mut()
        && prev.kind == kind
    {
        let prev_start = prev.text.as_ptr() as usize;
        let cur_start = text.as_ptr() as usize;
        if prev_start + prev.text.len() == cur_start {
            // Adjacent slice inside original string
            let merged_len = prev.text.len() + text.len();
            // Safety: both slices came sequentially from the same &str
            let combined = unsafe {
                std::str::from_utf8_unchecked(std::slice::from_raw_parts(
                    prev.text.as_ptr(),
                    merged_len,
                ))
            };
            prev.text = combined;
            return;
        }
    }
    out.push(Token { kind, text });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_rust_keywords_strings_and_comments() {
        let tokens = tokenize("fn main() {\n  // hi\n  let x = \"ok\";\n}", Some("rust"));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Keyword && t.text == "fn"));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Function && t.text == "main"));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Comment && t.text == "// hi"));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::String && t.text == "\"ok\""));
    }

    #[test]
    fn highlights_diff_lines() {
        let tokens = tokenize("--- a/f\n+added\n-removed\n", Some("diff"));
        assert_eq!(tokens[0].kind, TokenKind::DiffHeader);
        assert_eq!(tokens[1].kind, TokenKind::DiffAdd);
        assert_eq!(tokens[2].kind, TokenKind::DiffDel);
    }
}
