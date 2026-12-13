#![forbid(unsafe_code)]

use std::sync::Arc;

pub mod standard;
pub mod ttf;

pub use standard::StandardFont;
pub use ttf::{OutlineCmd, TtfFace};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FontRole {
    Regular,
    Bold,
    Italic,
    BoldItalic,
    Mono,
    MonoBold,
}

#[derive(Debug, Clone)]
pub enum FontFace {
    Standard(StandardFont),
    TrueType(Arc<TtfFace>),
}

impl FontFace {
    pub fn from_ttf(bytes: Vec<u8>) -> Result<Self, &'static str> {
        Ok(Self::TrueType(Arc::new(TtfFace::parse(bytes)?)))
    }

    pub fn ascender_ratio(&self) -> f32 {
        match self {
            Self::Standard(_) => 0.80,
            Self::TrueType(f) => f32::from(f.ascender) / f32::from(f.units_per_em),
        }
    }

    pub fn descender_ratio(&self) -> f32 {
        match self {
            Self::Standard(_) => -0.20,
            Self::TrueType(f) => f32::from(f.descender) / f32::from(f.units_per_em),
        }
    }

    pub fn char_width_pt(&self, ch: char, size_pt: f32) -> f32 {
        match self {
            Self::Standard(sf) => (f32::from(sf.width_1000(ch)) / 1000.0) * size_pt,
            Self::TrueType(f) => {
                let gid = f.glyph_index(ch);
                let adv = f.advance_units(gid);
                (f32::from(adv) / f32::from(f.units_per_em)) * size_pt
            }
        }
    }

    pub fn kerning_pt(&self, prev: char, cur: char, size_pt: f32) -> f32 {
        match self {
            Self::Standard(_) => 0.0,
            Self::TrueType(f) => {
                let g1 = f.glyph_index(prev);
                let g2 = f.glyph_index(cur);
                let k = f.kerning_units(g1, g2);
                (f32::from(k) / f32::from(f.units_per_em)) * size_pt
            }
        }
    }

    pub fn measure_text_pt(&self, text: &str, size_pt: f32) -> f32 {
        let mut total = 0.0f32;
        let mut prev: Option<char> = None;
        for ch in text.chars() {
            if let Some(p) = prev {
                total += self.kerning_pt(p, ch, size_pt);
            }
            total += self.char_width_pt(ch, size_pt);
            prev = Some(ch);
        }
        total
    }
}

#[derive(Debug, Clone)]
pub struct FontSet {
    pub regular: FontFace,
    pub bold: FontFace,
    pub italic: FontFace,
    pub bold_italic: FontFace,
    pub mono: FontFace,
    pub mono_bold: FontFace,
}

impl FontSet {
    pub fn standard_sans() -> Self {
        Self {
            regular: FontFace::Standard(StandardFont::Helvetica),
            bold: FontFace::Standard(StandardFont::HelveticaBold),
            italic: FontFace::Standard(StandardFont::HelveticaOblique),
            bold_italic: FontFace::Standard(StandardFont::HelveticaBoldOblique),
            mono: FontFace::Standard(StandardFont::Courier),
            mono_bold: FontFace::Standard(StandardFont::CourierBold),
        }
    }

    pub fn standard_serif() -> Self {
        Self {
            regular: FontFace::Standard(StandardFont::TimesRoman),
            bold: FontFace::Standard(StandardFont::TimesBold),
            italic: FontFace::Standard(StandardFont::TimesItalic),
            bold_italic: FontFace::Standard(StandardFont::TimesBoldItalic),
            mono: FontFace::Standard(StandardFont::Courier),
            mono_bold: FontFace::Standard(StandardFont::CourierBold),
        }
    }

    pub fn face(&self, role: FontRole) -> &FontFace {
        match role {
            FontRole::Regular => &self.regular,
            FontRole::Bold => &self.bold,
            FontRole::Italic => &self.italic,
            FontRole::BoldItalic => &self.bold_italic,
            FontRole::Mono => &self.mono,
            FontRole::MonoBold => &self.mono_bold,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_minimal_ttf() -> Vec<u8> {
        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        head[50..52].copy_from_slice(&0i16.to_be_bytes()); // short loca

        let mut hhea = vec![0u8; 36];
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[34..36].copy_from_slice(&2u16.to_be_bytes());

        let mut maxp = vec![0u8; 6];
        maxp[4..6].copy_from_slice(&2u16.to_be_bytes());

        let mut hmtx = vec![0u8; 8];
        hmtx[0..2].copy_from_slice(&500u16.to_be_bytes());
        hmtx[4..6].copy_from_slice(&620u16.to_be_bytes());

        // Minimal cmap format 4 mapping `'A'` (65) -> glyph 1
        let mut cmap = Vec::new();
        cmap.extend_from_slice(&0u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes());
        cmap.extend_from_slice(&3u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes());
        cmap.extend_from_slice(&12u32.to_be_bytes());
        // Subtable at offset 12: format 4, segCount=2 (A + sentinel 0xFFFF)
        cmap.extend_from_slice(&4u16.to_be_bytes());
        cmap.extend_from_slice(&32u16.to_be_bytes());
        cmap.extend_from_slice(&0u16.to_be_bytes());
        cmap.extend_from_slice(&4u16.to_be_bytes()); // segCountX2
        cmap.extend_from_slice(&4u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes());
        cmap.extend_from_slice(&0u16.to_be_bytes());
        cmap.extend_from_slice(&65u16.to_be_bytes()); // endCode[0]
        cmap.extend_from_slice(&0xFFFFu16.to_be_bytes()); // endCode[1]
        cmap.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
        cmap.extend_from_slice(&65u16.to_be_bytes()); // startCode[0]
        cmap.extend_from_slice(&0xFFFFu16.to_be_bytes()); // startCode[1]
        cmap.extend_from_slice(&(-64i16).to_be_bytes()); // idDelta[0]: 65 - 64 = 1
        cmap.extend_from_slice(&1i16.to_be_bytes()); // idDelta[1]
        cmap.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[0]
        cmap.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[1]

        let tables: [(&[u8; 4], &[u8]); 5] = [
            (b"cmap", &cmap),
            (b"head", &head),
            (b"hhea", &hhea),
            (b"hmtx", &hmtx),
            (b"maxp", &maxp),
        ];

        let mut out = Vec::new();
        out.extend_from_slice(&0x00010000u32.to_be_bytes());
        out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        out.extend_from_slice(&[0u8; 6]);
        let dir_end = 12 + tables.len() * 16;
        let mut cursor = dir_end;
        for (tag, data) in tables {
            out.extend_from_slice(tag);
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&(cursor as u32).to_be_bytes());
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            cursor += data.len();
        }
        for (_, data) in tables {
            out.extend_from_slice(data);
        }
        out
    }

    #[test]
    fn parses_synthetic_ttf_cmap_and_metrics() {
        let face = TtfFace::parse(build_minimal_ttf()).unwrap();
        assert_eq!(face.glyph_index('A'), 1);
        assert_eq!(face.advance_units(1), 620);
        let wrapped = FontFace::TrueType(Arc::new(face));
        assert!((wrapped.measure_text_pt("AA", 10.0) - 12.4).abs() < 0.01);
    }
}
