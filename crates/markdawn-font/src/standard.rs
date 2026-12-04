#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StandardFont {
    Helvetica,
    HelveticaBold,
    HelveticaOblique,
    HelveticaBoldOblique,
    TimesRoman,
    TimesBold,
    TimesItalic,
    TimesBoldItalic,
    Courier,
    CourierBold,
}

impl StandardFont {
    pub fn pdf_name(self) -> &'static str {
        match self {
            Self::Helvetica => "Helvetica",
            Self::HelveticaBold => "Helvetica-Bold",
            Self::HelveticaOblique => "Helvetica-Oblique",
            Self::HelveticaBoldOblique => "Helvetica-BoldOblique",
            Self::TimesRoman => "Times-Roman",
            Self::TimesBold => "Times-Bold",
            Self::TimesItalic => "Times-Italic",
            Self::TimesBoldItalic => "Times-BoldItalic",
            Self::Courier => "Courier",
            Self::CourierBold => "Courier-Bold",
        }
    }

    /// Character advance in 1/1000 em units.
    pub fn width_1000(self, ch: char) -> u16 {
        if matches!(self, Self::Courier | Self::CourierBold) {
            return 600;
        }
        let bold = matches!(
            self,
            Self::HelveticaBold
            | Self::HelveticaBoldOblique
            | Self::TimesBold
            | Self::TimesBoldItalic
        );
        let serif = matches!(
            self,
            Self::TimesRoman | Self::TimesBold | Self::TimesItalic | Self::TimesBoldItalic
        );
        let base = if serif {
            times_width(ch)
        } else {
            helvetica_width(ch)
        };
        if bold {
            ((u32::from(base) * 104) / 100) as u16
        } else {
            base
        }
    }
}

fn helvetica_width(ch: char) -> u16 {
    match ch {
        ' ' | '\u{00A0}' => 278,
        '!' | 'i' | 'j' | 'l' | '|' | '.' | ',' | ':' | ';' | '\'' | '`' => 278,
        'I' | 't' | 'f' | 'r' | '(' | ')' | '[' | ']' => 333,
        '"' | '-' | '/' | '\\' => 333,
        'c' | 'k' | 's' | 'v' | 'x' | 'y' | 'z' | 'J' => 500,
        'a' | 'b' | 'd' | 'e' | 'g' | 'h' | 'n' | 'o' | 'p' | 'q' | 'u' => 556,
        '0'..='9' | '?' | '$' | '*' | '+' | '=' | '<' | '>' | '^' | '~' => 556,
        'M' | 'W' | '%' | '@' | '&' => 833,
        'A'..='H' | 'K'..='N' | 'P'..='Z' | 'm' | 'w' => 722,
        '—' => 1000,
        '–' => 556,
        '•' => 350,
        _ if ch as u32 > 0x2E80 => 950,
        _ => 556,
    }
}

fn times_width(ch: char) -> u16 {
    match ch {
        ' ' | '\u{00A0}' => 250,
        '!' | 'i' | 'j' | 'l' | '.' | ',' | ':' | ';' | '\'' => 278,
        't' | 'f' | 'r' | '(' | ')' | '[' | ']' | '-' | '/' => 333,
        'c' | 'e' | 's' | 'z' | 'a' => 444,
        'b' | 'd' | 'g' | 'h' | 'k' | 'n' | 'o' | 'p' | 'q' | 'u' | 'v' | 'x' | 'y' => 500,
        '0'..='9' => 500,
        'm' | 'w' => 722,
        'M' | 'W' => 889,
        'A'..='Z' => 667,
        _ if ch as u32 > 0x2E80 => 950,
        _ => 500,
    }
}
