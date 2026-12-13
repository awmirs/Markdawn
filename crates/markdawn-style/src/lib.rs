use markdawn_ast::FrontMatter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn parse_hex(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#')?;
        match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some(Self::rgb(r, g, b))
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Self::rgb(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(Self::rgba(r, g, b, a))
            }
            _ => None,
        }
    }

    pub fn to_css(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            let alpha = f32::from(self.a) / 255.0;
            format!("rgba({}, {}, {}, {:.3})", self.r, self.g, self.b, alpha)
        }
    }

    pub fn to_pdf_rgb(self) -> [f32; 3] {
        [
            f32::from(self.r) / 255.0,
            f32::from(self.g) / 255.0,
            f32::from(self.b) / 255.0,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PageSize {
    A4,
    Letter,
    Legal,
    A5,
    B5,
    Custom { width_pt: f32, height_pt: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
}

impl PageSize {
    pub fn parse(s: &str) -> Option<Self> {
        let norm = s.trim().to_ascii_lowercase();
        match norm.as_str() {
            "a4" => Some(Self::A4),
            "letter" | "us-letter" => Some(Self::Letter),
            "legal" | "us-legal" => Some(Self::Legal),
            "a5" => Some(Self::A5),
            "b5" => Some(Self::B5),
            _ => {
                let parts: Vec<&str> = norm.split(['x', '×', ' ']).filter(|p| !p.is_empty()).collect();
                if parts.len() == 2 {
                    let w = parse_length_pt(parts[0])?;
                    let h = parse_length_pt(parts[1])?;
                    if w > 36.0 && h > 36.0 {
                        return Some(Self::Custom {
                            width_pt: w,
                            height_pt: h,
                        });
                    }
                }
                None
            }
        }
    }

    pub fn dimensions_pt(self, orientation: Orientation) -> (f32, f32) {
        let (w, h) = match self {
            Self::A4 => (595.28, 841.89),
            Self::Letter => (612.0, 792.0),
            Self::Legal => (612.0, 1008.0),
            Self::A5 => (419.53, 595.28),
            Self::B5 => (498.90, 708.66),
            Self::Custom {
                width_pt,
                height_pt,
            } => (width_pt, height_pt),
        };
        match orientation {
            Orientation::Portrait => (w, h),
            Orientation::Landscape => (h, w),
        }
    }

    pub fn css_name(self) -> String {
        match self {
            Self::A4 => "A4".to_string(),
            Self::Letter => "letter".to_string(),
            Self::Legal => "legal".to_string(),
            Self::A5 => "A5".to_string(),
            Self::B5 => "B5".to_string(),
            Self::Custom {
                width_pt,
                height_pt,
            } => format!("{width_pt:.2}pt {height_pt:.2}pt"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Margins {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Margins {
    pub const fn uniform(pt: f32) -> Self {
        Self {
            top: pt,
            right: pt,
            bottom: pt,
            left: pt,
        }
    }

    /// Parses CSS-style shorthand: `"20mm"`, `"20mm 15mm"`, or `"20mm 15mm 20mm 15mm"`.
    pub fn parse_shorthand(s: &str) -> Option<Self> {
        let vals: Option<Vec<f32>> = s
            .split_whitespace()
            .map(parse_length_pt)
            .collect();
        let vals = vals?;
        match vals.as_slice() {
            [all] => Some(Self::uniform(*all)),
            [v, h] => Some(Self {
                top: *v,
                right: *h,
                bottom: *v,
                left: *h,
            }),
            [t, h, b] => Some(Self {
                top: *t,
                right: *h,
                bottom: *b,
                left: *h,
            }),
            [t, r, b, l] => Some(Self {
                top: *t,
                right: *r,
                bottom: *b,
                left: *l,
            }),
            _ => None,
        }
    }
}

pub fn parse_length_pt(raw: &str) -> Option<f32> {
    let s = raw.trim().to_ascii_lowercase();
    if let Some(v) = s.strip_suffix("mm") {
        v.trim().parse::<f32>().ok().map(|n| n * 72.0 / 25.4)
    } else if let Some(v) = s.strip_suffix("cm") {
        v.trim().parse::<f32>().ok().map(|n| n * 72.0 / 2.54)
    } else if let Some(v) = s.strip_suffix("in") {
        v.trim().parse::<f32>().ok().map(|n| n * 72.0)
    } else if let Some(v) = s.strip_suffix("pt") {
        v.trim().parse::<f32>().ok()
    } else if let Some(v) = s.strip_suffix("px") {
        v.trim().parse::<f32>().ok().map(|n| n * 0.75)
    } else {
        s.parse::<f32>().ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotTemplate {
    pub left: String,
    pub center: String,
    pub right: String,
}

#[derive(Debug, Clone, Default)]
pub struct TemplateVars {
    pub title: String,
    pub author: String,
    pub date: String,
    pub filename: String,
    pub page: usize,
    pub pages: usize,
}

pub fn expand_template(tpl: &str, vars: &TemplateVars) -> String {
    tpl.replace("{title}", &vars.title)
    .replace("{author}", &vars.author)
    .replace("{date}", &vars.date)
    .replace("{filename}", &vars.filename)
    .replace("{page}", &vars.page.to_string())
    .replace("{pages}", &vars.pages.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxPalette {
    pub keyword: Rgba,
    pub type_name: Rgba,
    pub string: Rgba,
    pub number: Rgba,
    pub comment: Rgba,
    pub function: Rgba,
    pub operator: Rgba,
    pub attribute: Rgba,
    pub diff_add: Rgba,
    pub diff_del: Rgba,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiagramTheme {
    #[default]
    Auto,
    Default,
    Neutral,
    Dark,
    Forest,
    Base,
}

impl DiagramTheme {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "default" | "indigo" => Some(Self::Default),
            "neutral" | "mono" | "grayscale" => Some(Self::Neutral),
            "dark" => Some(Self::Dark),
            "forest" | "green" => Some(Self::Forest),
            "base" | "accent" => Some(Self::Base),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Default => "default",
            Self::Neutral => "neutral",
            Self::Dark => "dark",
            Self::Forest => "forest",
            Self::Base => "base",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiagramLook {
    #[default]
    Modern,
    Classic,
    Rounded,
    Sharp,
}

impl DiagramLook {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "modern" | "handdrawn" => Some(Self::Modern),
            "classic" => Some(Self::Classic),
            "rounded" | "pill" => Some(Self::Rounded),
            "sharp" | "square" => Some(Self::Sharp),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Modern => "modern",
            Self::Classic => "classic",
            Self::Rounded => "rounded",
            Self::Sharp => "sharp",
        }
    }

    pub fn corner_radius(self) -> f32 {
        match self {
            Self::Modern => 6.0,
            Self::Classic => 3.0,
            Self::Rounded => 11.0,
            Self::Sharp => 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiagramCurve {
    #[default]
    Smooth,
    Orthogonal,
    Straight,
}

impl DiagramCurve {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "smooth" | "basis" | "catmullrom" | "curved" => Some(Self::Smooth),
            "orthogonal" | "step" | "stepbefore" | "stepafter" | "elbow" => Some(Self::Orthogonal),
            "straight" | "linear" => Some(Self::Straight),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Orthogonal => "orthogonal",
            Self::Straight => "straight",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiagramPalette {
    pub bg: Rgba,
    pub surface: Rgba,
    pub primary_bg: Rgba,
    pub primary_border: Rgba,
    pub primary_text: Rgba,
    pub secondary_bg: Rgba,
    pub secondary_border: Rgba,
    pub tertiary_bg: Rgba,
    pub tertiary_border: Rgba,
    pub line: Rgba,
    pub label_bg: Rgba,
    pub cluster_bg: Rgba,
    pub cluster_border: Rgba,
    pub note_bg: Rgba,
    pub note_border: Rgba,
    pub note_text: Rgba,
    pub actor_bg: Rgba,
    pub actor_border: Rgba,
    pub alt_band: Rgba,
    pub crit: Rgba,
    pub done: Rgba,
    pub series: [Rgba; 8],
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiagramStyle {
    pub theme: DiagramTheme,
    pub look: DiagramLook,
    pub curve: DiagramCurve,
    pub font_size_pt: Option<f32>,
    pub node_spacing: f32,
    pub rank_spacing: f32,
    pub padding: f32,
    pub max_width_pct: u8,
    pub transparent_bg: bool,
    pub primary_bg: Option<Rgba>,
    pub primary_border: Option<Rgba>,
    pub primary_text: Option<Rgba>,
    pub secondary_bg: Option<Rgba>,
    pub tertiary_bg: Option<Rgba>,
    pub line_color: Option<Rgba>,
    pub cluster_bg: Option<Rgba>,
    pub cluster_border: Option<Rgba>,
    pub note_bg: Option<Rgba>,
    pub note_border: Option<Rgba>,
}

impl Default for DiagramStyle {
    fn default() -> Self {
        Self {
            theme: DiagramTheme::Auto,
            look: DiagramLook::Modern,
            curve: DiagramCurve::Smooth,
            font_size_pt: None,
            node_spacing: 34.0,
            rank_spacing: 46.0,
            padding: 16.0,
            max_width_pct: 100,
            transparent_bg: false,
            primary_bg: None,
            primary_border: None,
            primary_text: None,
            secondary_bg: None,
            tertiary_bg: None,
            line_color: None,
            cluster_bg: None,
            cluster_border: None,
            note_bg: None,
            note_border: None,
        }
    }
}

pub fn mix_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let f = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| -> u8 {
        (f32::from(x) * (1.0 - f) + f32::from(y) * f)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgba::rgba(ch(a.r, b.r), ch(a.g, b.g), ch(a.b, b.b), ch(a.a, b.a))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FontPaths {
    pub regular: Option<String>,
    pub bold: Option<String>,
    pub italic: Option<String>,
    pub bold_italic: Option<String>,
    pub mono: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DocumentStyle {
    pub preset_name: String,
    pub font_paths: FontPaths,
    pub is_dark: bool,
    pub page_size: PageSize,
    pub orientation: Orientation,
    pub margins: Margins,
    pub body_font: String,
    pub heading_font: String,
    pub mono_font: String,
    pub base_font_pt: f32,
    pub line_height: f32,
    pub paragraph_spacing_pt: f32,
    pub heading_scales: [f32; 6],
    pub number_headings: bool,
    pub toc: bool,
    pub cover_page: bool,
    pub code_line_numbers: bool,
    pub content_max_width_px: u32,
    pub bg: Rgba,
    pub fg: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    pub link: Rgba,
    pub border: Rgba,
    pub heading_color: Rgba,
    pub code_bg: Rgba,
    pub code_fg: Rgba,
    pub quote_bg: Rgba,
    pub quote_border: Rgba,
    pub table_header_bg: Rgba,
    pub table_stripe_bg: Rgba,
    pub syntax: SyntaxPalette,
    pub header: SlotTemplate,
    pub footer: SlotTemplate,
    pub suppress_header_first_page: bool,
    pub watermark: Option<String>,
    pub dpi: u16,
    pub jpg_quality: u8,
    pub png_continuous: bool,
    pub inline_images: bool,
    pub custom_css: String,
    pub diagram: DiagramStyle,
}

impl Default for DocumentStyle {
    fn default() -> Self {
        Self::preset("github-light")
    }
}

impl DocumentStyle {
    pub fn preset(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "github-dark" | "dark" => Self::github_dark(),
            "academic" | "academic-serif" | "latex" => Self::academic_serif(),
            "technical" | "technical-spec" | "spec" => Self::technical_spec(),
            "editorial" | "magazine" => Self::editorial(),
            "minimal" | "clean" => Self::minimal(),
            _ => Self::github_light(),
        }
    }

    pub fn available_presets() -> &'static [&'static str] {
        &[
            "github-light",
            "github-dark",
            "academic-serif",
            "technical-spec",
            "editorial",
            "minimal",
        ]
    }

    fn base_layout(preset_name: &str) -> Self {
        Self {
            preset_name: preset_name.to_string(),
            is_dark: false,
            page_size: PageSize::A4,
            orientation: Orientation::Portrait,
            margins: Margins::uniform(56.69), // 20mm
            body_font: "\"Inter\", \"Segoe UI\", system-ui, -apple-system, sans-serif".into(),
            heading_font: "\"Inter\", \"Segoe UI\", system-ui, -apple-system, sans-serif".into(),
            mono_font: "\"JetBrains Mono\", \"Fira Code\", ui-monospace, monospace".into(),
            base_font_pt: 11.0,
            line_height: 1.6,
            paragraph_spacing_pt: 9.0,
            heading_scales: [2.0, 1.5, 1.25, 1.05, 0.95, 0.875],
            number_headings: false,
            toc: false,
            cover_page: false,
            code_line_numbers: false,
            content_max_width_px: 860,
            bg: Rgba::rgb(255, 255, 255),
            fg: Rgba::rgb(31, 35, 40),
            muted: Rgba::rgb(101, 109, 118),
            accent: Rgba::rgb(9, 105, 218),
            link: Rgba::rgb(9, 105, 218),
            border: Rgba::rgb(208, 215, 222),
            heading_color: Rgba::rgb(31, 35, 40),
            code_bg: Rgba::rgb(246, 248, 250),
            code_fg: Rgba::rgb(31, 35, 40),
            quote_bg: Rgba::rgb(248, 250, 252),
            quote_border: Rgba::rgb(208, 215, 222),
            table_header_bg: Rgba::rgb(246, 248, 250),
            table_stripe_bg: Rgba::rgb(250, 251, 252),
            syntax: SyntaxPalette {
                keyword: Rgba::rgb(207, 34, 46),
                type_name: Rgba::rgb(149, 56, 0),
                string: Rgba::rgb(10, 48, 105),
                number: Rgba::rgb(5, 80, 174),
                comment: Rgba::rgb(110, 119, 129),
                function: Rgba::rgb(130, 80, 223),
                operator: Rgba::rgb(31, 35, 40),
                attribute: Rgba::rgb(5, 80, 174),
                diff_add: Rgba::rgb(17, 99, 41),
                diff_del: Rgba::rgb(164, 14, 38),
            },
            header: SlotTemplate {
                left: "{title}".into(),
                center: String::new(),
                right: "{date}".into(),
            },
            footer: SlotTemplate {
                left: "{author}".into(),
                center: String::new(),
                right: "Page {page} of {pages}".into(),
            },
            suppress_header_first_page: true,
            watermark: None,
            dpi: 150,
            jpg_quality: 90,
            png_continuous: false,
            inline_images: true,
            custom_css: String::new(),
            font_paths: FontPaths::default(),
            diagram: DiagramStyle::default(),
        }
    }

    pub fn github_light() -> Self {
        Self::base_layout("github-light")
    }

    pub fn github_dark() -> Self {
        let mut s = Self::base_layout("github-dark");
        s.is_dark = true;
        s.bg = Rgba::rgb(13, 17, 23);
        s.fg = Rgba::rgb(230, 237, 243);
        s.muted = Rgba::rgb(139, 148, 158);
        s.accent = Rgba::rgb(88, 166, 255);
        s.link = Rgba::rgb(88, 166, 255);
        s.border = Rgba::rgb(48, 54, 61);
        s.heading_color = Rgba::rgb(240, 246, 252);
        s.code_bg = Rgba::rgb(22, 27, 34);
        s.code_fg = Rgba::rgb(230, 237, 243);
        s.quote_bg = Rgba::rgb(22, 27, 34);
        s.quote_border = Rgba::rgb(63, 73, 84);
        s.table_header_bg = Rgba::rgb(22, 27, 34);
        s.table_stripe_bg = Rgba::rgb(18, 23, 29);
        s.syntax = SyntaxPalette {
            keyword: Rgba::rgb(255, 123, 114),
            type_name: Rgba::rgb(255, 166, 87),
            string: Rgba::rgb(165, 214, 255),
            number: Rgba::rgb(121, 192, 255),
            comment: Rgba::rgb(139, 148, 158),
            function: Rgba::rgb(210, 168, 255),
            operator: Rgba::rgb(201, 209, 217),
            attribute: Rgba::rgb(121, 192, 255),
            diff_add: Rgba::rgb(126, 231, 135),
            diff_del: Rgba::rgb(255, 161, 152),
        };
        s
    }

    pub fn academic_serif() -> Self {
        let mut s = Self::base_layout("academic-serif");
        s.body_font = "\"Source Serif 4\", Georgia, \"Times New Roman\", serif".into();
        s.heading_font = "\"Source Serif 4\", Georgia, serif".into();
        s.base_font_pt = 10.5;
        s.line_height = 1.5;
        s.margins = Margins::uniform(72.0); // 1 inch
        s.number_headings = true;
        s.accent = Rgba::rgb(30, 58, 138);
        s.link = Rgba::rgb(30, 58, 138);
        s.heading_color = Rgba::rgb(17, 24, 39);
        s.quote_bg = Rgba::rgb(249, 250, 251);
        s.quote_border = Rgba::rgb(30, 58, 138);
        s
    }

    pub fn technical_spec() -> Self {
        let mut s = Self::base_layout("technical-spec");
        s.number_headings = true;
        s.toc = true;
        s.code_line_numbers = true;
        s.accent = Rgba::rgb(15, 118, 110);
        s.link = Rgba::rgb(15, 118, 110);
        s.quote_border = Rgba::rgb(15, 118, 110);
        s.table_header_bg = Rgba::rgb(240, 253, 250);
        s
    }

    pub fn editorial() -> Self {
        let mut s = Self::base_layout("editorial");
        s.body_font = "Georgia, \"Palatino Linotype\", serif".into();
        s.heading_font = "\"Inter\", \"Helvetica Neue\", sans-serif".into();
        s.base_font_pt = 11.5;
        s.line_height = 1.72;
        s.accent = Rgba::rgb(180, 83, 9);
        s.link = Rgba::rgb(180, 83, 9);
        s.quote_bg = Rgba::rgb(255, 251, 235);
        s.quote_border = Rgba::rgb(217, 119, 6);
        s
    }

    pub fn minimal() -> Self {
        let mut s = Self::base_layout("minimal");
        s.fg = Rgba::rgb(38, 38, 38);
        s.accent = Rgba::rgb(23, 23, 23);
        s.link = Rgba::rgb(64, 64, 64);
        s.border = Rgba::rgb(229, 229, 229);
        s.code_bg = Rgba::rgb(245, 245, 245);
        s.table_header_bg = Rgba::rgb(250, 250, 250);
        s.header = SlotTemplate {
            left: String::new(),
            center: String::new(),
            right: String::new(),
        };
        s.footer = SlotTemplate {
            left: String::new(),
            center: "{page}".into(),
            right: String::new(),
        };
        s
    }

    pub fn apply_front_matter(&mut self, fm: &FrontMatter) {
        if let Some(ref style_name) = fm.style {
            let mut next = Self::preset(style_name);
            next.custom_css = self.custom_css.clone();
            next.diagram = self.diagram.clone();
            *self = next;
        }
        if let Some(ref ps) = fm.page_size
            && let Some(parsed) = PageSize::parse(ps)
        {
            self.page_size = parsed;
        }
        if let Some(ref margin) = fm.margin
            && let Some(parsed) = Margins::parse_shorthand(margin)
        {
            self.margins = parsed;
        }
        if let Some(toc) = fm.toc {
            self.toc = toc;
        }
        if let Some(nh) = fm.number_headings {
            self.number_headings = nh;
        }
        if let Some(ref h) = fm.header {
            self.header.center = h.clone();
        }
        if let Some(ref f) = fm.footer {
            self.footer.center = f.clone();
        }
        if let Some(ref css) = fm.custom_css {
            self.apply_css_overrides(css);
        }
        if let Some(ref dt) = fm.diagram_theme {
            self.set_kv("diagram", "theme", dt);
        }
        if let Some(ref dl) = fm.diagram_look {
            self.set_kv("diagram", "look", dl);
        }
        if let Some(ref dc) = fm.diagram_curve {
            self.set_kv("diagram", "curve", dc);
        }
        if let Some(ref dfs) = fm.diagram_font_size {
            self.set_kv("diagram", "font_size", dfs);
        }
    }

    /// Parses a `.mdstyle.toml` configuration file without external dependencies.
    pub fn apply_mdstyle_toml(&mut self, src: &str) {
        let mut section = String::new();
        let lines: Vec<&str> = src.lines().collect();
        let mut i = 0;

        while i < lines.len() {
            let trimmed = lines[i].trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                i += 1;
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                section = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
                i += 1;
                continue;
            }
            let Some((k, raw_v)) = trimmed.split_once('=') else {
                i += 1;
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let mut val = raw_v.trim().to_string();

            // Support multiline `"""..."""` for `custom_css`
            if val.starts_with("\"\"\"") && !val[3..].contains("\"\"\"") {
                let mut ml = val[3..].to_string();
                i += 1;
                while i < lines.len() {
                    if let Some(end_idx) = lines[i].find("\"\"\"") {
                        ml.push('\n');
                        ml.push_str(&lines[i][..end_idx]);
                        break;
                    }
                    ml.push('\n');
                    ml.push_str(lines[i]);
                    i += 1;
                }
                val = ml;
            } else {
                // Strip trailing `# comment` outside quotes
                if !val.starts_with('"') && !val.starts_with('\'')
                    && let Some(c_idx) = val.find('#')
                {
                    val = val[..c_idx].trim().to_string();
                }
                val = strip_toml_quotes(&val);
            }

            self.set_kv(&section, &key, &val);
            i += 1;
        }
    }

    fn set_kv(&mut self, section: &str, key: &str, val: &str) {
        match (section, key) {
            ("", "preset" | "theme") | ("style", "preset" | "theme") => {
                *self = Self::preset(val);
            }
            ("", "custom_css") | ("style", "custom_css") => self.apply_css_overrides(val),
            ("page", "size") => {
                if let Some(ps) = PageSize::parse(val) {
                    self.page_size = ps;
                }
            }
            ("page", "orientation") => {
                self.orientation = if val.eq_ignore_ascii_case("landscape") {
                    Orientation::Landscape
                } else {
                    Orientation::Portrait
                };
            }
            ("page", "margin" | "margins") | ("margins", "all") => {
                if let Some(m) = Margins::parse_shorthand(val) {
                    self.margins = m;
                }
            }
            ("margins", "top") => {
                if let Some(v) = parse_length_pt(val) {
                    self.margins.top = v;
                }
            }
            ("margins", "right") => {
                if let Some(v) = parse_length_pt(val) {
                    self.margins.right = v;
                }
            }
            ("margins", "bottom") => {
                if let Some(v) = parse_length_pt(val) {
                    self.margins.bottom = v;
                }
            }
            ("margins", "left") => {
                if let Some(v) = parse_length_pt(val) {
                    self.margins.left = v;
                }
            }
            ("typography", "body_font") => self.body_font = val.to_string(),
            ("typography", "heading_font") => self.heading_font = val.to_string(),
            ("typography", "mono_font") => self.mono_font = val.to_string(),
            ("typography", "font_size" | "base_font_pt") => {
                if let Some(v) = parse_length_pt(val) {
                    self.base_font_pt = v.clamp(6.0, 36.0);
                }
            }
            ("typography", "line_height") => {
                if let Ok(v) = val.parse::<f32>() {
                    self.line_height = v.clamp(1.0, 3.0);
                }
            }
            ("typography", "number_headings") => {
                if let Some(b) = parse_bool_str(val) {
                    self.number_headings = b;
                }
            }
            ("typography", "toc") => {
                if let Some(b) = parse_bool_str(val) {
                    self.toc = b;
                }
            }
            ("typography", "cover_page") => {
                if let Some(b) = parse_bool_str(val) {
                    self.cover_page = b;
                }
            }
            ("typography", "code_line_numbers") => {
                if let Some(b) = parse_bool_str(val) {
                    self.code_line_numbers = b;
                }
            }
            ("colors", "bg" | "background") => apply_hex(&mut self.bg, val),
            ("colors", "fg" | "text") => apply_hex(&mut self.fg, val),
            ("colors", "muted") => apply_hex(&mut self.muted, val),
            ("colors", "accent") => apply_hex(&mut self.accent, val),
            ("colors", "link") => apply_hex(&mut self.link, val),
            ("colors", "border") => apply_hex(&mut self.border, val),
            ("colors", "heading") => apply_hex(&mut self.heading_color, val),
            ("colors", "code_bg") => apply_hex(&mut self.code_bg, val),
            ("colors", "code_fg") => apply_hex(&mut self.code_fg, val),
            ("colors", "quote_bg") => apply_hex(&mut self.quote_bg, val),
            ("colors", "quote_border") => apply_hex(&mut self.quote_border, val),
            ("header", "left") => self.header.left = val.to_string(),
            ("header", "center") => self.header.center = val.to_string(),
            ("header", "right") => self.header.right = val.to_string(),
            ("header", "suppress_first_page") => {
                if let Some(b) = parse_bool_str(val) {
                    self.suppress_header_first_page = b;
                }
            }
            ("footer", "left") => self.footer.left = val.to_string(),
            ("footer", "center") => self.footer.center = val.to_string(),
            ("footer", "right") => self.footer.right = val.to_string(),
            ("export", "watermark") => {
                self.watermark = if val.is_empty() {
                    None
                } else {
                    Some(val.to_string())
                };
            }
            ("export", "dpi") => {
                if let Ok(d) = val.parse::<u16>() {
                    self.dpi = d.clamp(72, 600);
                }
            }
            ("export", "jpg_quality") => {
                if let Ok(q) = val.parse::<u8>() {
                    self.jpg_quality = q.clamp(10, 100);
                }
            }
            ("export", "png_continuous") => {
                if let Some(b) = parse_bool_str(val) {
                    self.png_continuous = b;
                }
            }
            ("export", "inline_images") => {
                if let Some(b) = parse_bool_str(val) {
                    self.inline_images = b;
                }
            }
            ("fonts", "regular") => self.font_paths.regular = non_empty_opt(val),
            ("fonts", "bold") => self.font_paths.bold = non_empty_opt(val),
            ("fonts", "italic") => self.font_paths.italic = non_empty_opt(val),
            ("fonts", "bold_italic") => self.font_paths.bold_italic = non_empty_opt(val),
            ("fonts", "mono") => self.font_paths.mono = non_empty_opt(val),
            ("diagram" | "mermaid", "theme") => {
                if let Some(t) = DiagramTheme::parse(val) {
                    self.diagram.theme = t;
                }
            }
            ("diagram" | "mermaid", "look") => {
                if let Some(l) = DiagramLook::parse(val) {
                    self.diagram.look = l;
                }
            }
            ("diagram" | "mermaid", "curve") => {
                if let Some(c) = DiagramCurve::parse(val) {
                    self.diagram.curve = c;
                }
            }
            ("diagram" | "mermaid", "spacing") => apply_diagram_spacing(&mut self.diagram, val),
            ("diagram" | "mermaid", "font_size" | "font_size_pt") => {
                if let Some(v) = parse_length_pt(val) {
                    self.diagram.font_size_pt = if v <= 0.0 {
                        None
                    } else {
                        Some(v.clamp(7.0, 24.0))
                    };
                }
            }
            ("diagram" | "mermaid", "node_spacing") => {
                if let Ok(v) = val.parse::<f32>() {
                    self.diagram.node_spacing = v.clamp(12.0, 120.0);
                }
            }
            ("diagram" | "mermaid", "rank_spacing") => {
                if let Ok(v) = val.parse::<f32>() {
                    self.diagram.rank_spacing = v.clamp(16.0, 160.0);
                }
            }
            ("diagram" | "mermaid", "padding") => {
                if let Ok(v) = val.parse::<f32>() {
                    self.diagram.padding = v.clamp(4.0, 64.0);
                }
            }
            ("diagram" | "mermaid", "max_width" | "max_width_pct") => {
                let clean = val.trim().trim_end_matches('%');
                if let Ok(v) = clean.parse::<u8>() {
                    self.diagram.max_width_pct = v.clamp(25, 100);
                }
            }
            ("diagram" | "mermaid", "transparent_bg") => {
                if let Some(b) = parse_bool_str(val) {
                    self.diagram.transparent_bg = b;
                }
            }
            ("diagram" | "mermaid", "primary_bg") => {
                self.diagram.primary_bg = Rgba::parse_hex(val);
            }
            ("diagram" | "mermaid", "primary_border") => {
                self.diagram.primary_border = Rgba::parse_hex(val);
            }
            ("diagram" | "mermaid", "primary_text") => {
                self.diagram.primary_text = Rgba::parse_hex(val);
            }
            ("diagram" | "mermaid", "secondary_bg") => {
                self.diagram.secondary_bg = Rgba::parse_hex(val);
            }
            ("diagram" | "mermaid", "tertiary_bg") => {
                self.diagram.tertiary_bg = Rgba::parse_hex(val);
            }
            ("diagram" | "mermaid", "line_color") => {
                self.diagram.line_color = Rgba::parse_hex(val);
            }
            ("diagram" | "mermaid", "cluster_bg") => {
                self.diagram.cluster_bg = Rgba::parse_hex(val);
            }
            ("diagram" | "mermaid", "cluster_border") => {
                self.diagram.cluster_border = Rgba::parse_hex(val);
            }
            ("diagram" | "mermaid", "note_bg") => {
                self.diagram.note_bg = Rgba::parse_hex(val);
            }
            ("diagram" | "mermaid", "note_border") => {
                self.diagram.note_border = Rgba::parse_hex(val);
            }
            _ => {}
        }
    }

    /// Applies flat IDE / WebView UI settings on top of the current style.
    pub fn apply_setting(&mut self, key: &str, val: &str) {
        match key {
            "preset" => {
                let saved_css = self.custom_css.clone();
                let saved_fonts = self.font_paths.clone();
                let saved_diagram = self.diagram.clone();
                *self = Self::preset(val);
                self.font_paths = saved_fonts;
                self.diagram = saved_diagram;
                if !saved_css.is_empty() {
                    self.apply_css_overrides(&saved_css);
                }
            }
            "pageSize" => self.set_kv("page", "size", val),
            "orientation" => self.set_kv("page", "orientation", val),
            "margins" => self.set_kv("page", "margins", val),
            "fontSizePt" => self.set_kv("typography", "font_size", val),
            "lineHeight" => self.set_kv("typography", "line_height", val),
            "toc" => self.set_kv("typography", "toc", val),
            "numberHeadings" => self.set_kv("typography", "number_headings", val),
            "coverPage" => self.set_kv("typography", "cover_page", val),
            "codeLineNumbers" => self.set_kv("typography", "code_line_numbers", val),
            "dpi" => self.set_kv("export", "dpi", val),
            "jpgQuality" => self.set_kv("export", "jpg_quality", val),
            "pngContinuous" => self.set_kv("export", "png_continuous", val),
            "headerLeft" => self.set_kv("header", "left", val),
            "headerRight" => self.set_kv("header", "right", val),
            "footerLeft" => self.set_kv("footer", "left", val),
            "footerRight" => self.set_kv("footer", "right", val),
            "watermark" => self.set_kv("export", "watermark", val),
            "customCss" => self.apply_css_overrides(val),
            "diagramTheme" => self.set_kv("diagram", "theme", val),
            "diagramLook" => self.set_kv("diagram", "look", val),
            "diagramCurve" => self.set_kv("diagram", "curve", val),
            "diagramFontSizePt" => self.set_kv("diagram", "font_size_pt", val),
            "diagramSpacing" => apply_diagram_spacing(&mut self.diagram, val),
            "diagramMaxWidthPct" => self.set_kv("diagram", "max_width_pct", val),
            "diagramBackground" => {
                self.diagram.transparent_bg = val.trim().eq_ignore_ascii_case("transparent");
            }
            _ => {}
        }
    }

    /// Applies raw CSS to HTML/Preview AND extracts key CSS properties (`@page`, `body`, `h1`, `code`, `a`)
    /// so PDF/PNG/JPG honor basic custom CSS rules offline without a browser engine.
    pub fn apply_css_overrides(&mut self, css: &str) {
        if !css.trim().is_empty() {
            if !self.custom_css.is_empty() {
                self.custom_css.push('\n');
            }
            self.custom_css.push_str(css);
        }

        let cleaned = strip_css_comments(css);
        let mut rest = cleaned.as_str();
        while let Some(open) = rest.find('{') {
            let selector = rest[..open].trim().to_ascii_lowercase();
            let after_open = &rest[open + 1..];
            let Some(close) = after_open.find('}') else {
                break;
            };
            let body = &after_open[..close];
            for decl in body.split(';') {
                let Some((prop, val)) = decl.split_once(':') else {
                    continue;
                };
                let prop = prop.trim().to_ascii_lowercase();
                let val = val.trim();
                match (selector.as_str(), prop.as_str()) {
                    ("@page", "margin") => {
                        if let Some(m) = Margins::parse_shorthand(val) {
                            self.margins = m;
                        }
                    }
                    ("@page", "size") => {
                        if let Some(ps) = PageSize::parse(val) {
                            self.page_size = ps;
                        }
                    }
                    ("body", "color") => apply_hex(&mut self.fg, val),
                    ("body", "background" | "background-color") => apply_hex(&mut self.bg, val),
                    ("body", "font-family") => self.body_font = val.to_string(),
                    ("body", "font-size") => {
                        if let Some(pt) = parse_length_pt(val) {
                            self.base_font_pt = pt.clamp(6.0, 36.0);
                        }
                    }
                    ("body", "line-height") => {
                        if let Ok(lh) = val.parse::<f32>() {
                            self.line_height = lh.clamp(1.0, 3.0);
                        }
                    }
                    ("h1" | "h1, h2, h3", "color") => apply_hex(&mut self.heading_color, val),
                    ("a", "color") => apply_hex(&mut self.link, val),
                    ("code" | "pre", "background" | "background-color") => {
                        apply_hex(&mut self.code_bg, val)
                    }
                    ("code" | "pre", "color") => apply_hex(&mut self.code_fg, val),
                    ("blockquote", "border-left-color") => apply_hex(&mut self.quote_border, val),
                    ("blockquote", "background" | "background-color") => {
                        apply_hex(&mut self.quote_bg, val)
                    }
                    (".md-diagram" | ".mermaid", "background" | "background-color") => {
                        if val.eq_ignore_ascii_case("transparent") {
                            self.diagram.transparent_bg = true;
                        } else if let Some(c) = Rgba::parse_hex(val) {
                            self.diagram.primary_bg = Some(c);
                        }
                    }
                    (".md-diagram" | ".mermaid", "border-color") => {
                        self.diagram.primary_border = Rgba::parse_hex(val);
                    }
                    (".md-diagram" | ".mermaid", "color") => {
                        self.diagram.primary_text = Rgba::parse_hex(val);
                    }
                    (".md-diagram" | ".mermaid", "font-size") => {
                        if let Some(pt) = parse_length_pt(val) {
                            self.diagram.font_size_pt = Some(pt.clamp(7.0, 24.0));
                        }
                    }
                    _ => {}
                }
            }
            rest = &after_open[close + 1..];
        }
    }

    pub fn resolved_diagram_palette(&self) -> DiagramPalette {
        let mut p = match self.diagram.theme {
            DiagramTheme::Auto => self.auto_diagram_palette(),
            DiagramTheme::Default => DiagramPalette {
                bg: Rgba::rgb(255, 255, 255),
                surface: Rgba::rgb(248, 249, 252),
                primary_bg: Rgba::rgb(236, 236, 255),
                primary_border: Rgba::rgb(147, 112, 219),
                primary_text: Rgba::rgb(31, 35, 40),
                secondary_bg: Rgba::rgb(255, 255, 222),
                secondary_border: Rgba::rgb(170, 170, 51),
                tertiary_bg: Rgba::rgb(244, 244, 248),
                tertiary_border: Rgba::rgb(160, 160, 190),
                line: Rgba::rgb(51, 51, 51),
                label_bg: Rgba::rgba(255, 255, 255, 235),
                cluster_bg: Rgba::rgb(255, 255, 222),
                cluster_border: Rgba::rgb(170, 170, 51),
                note_bg: Rgba::rgb(255, 245, 173),
                note_border: Rgba::rgb(170, 170, 51),
                note_text: Rgba::rgb(51, 51, 51),
                actor_bg: Rgba::rgb(236, 236, 255),
                actor_border: Rgba::rgb(147, 112, 219),
                alt_band: Rgba::rgba(147, 112, 219, 24),
                crit: Rgba::rgb(214, 64, 69),
                done: Rgba::rgb(148, 163, 184),
                series: [
                    Rgba::rgb(129, 140, 248),
                    Rgba::rgb(52, 211, 153),
                    Rgba::rgb(251, 191, 36),
                    Rgba::rgb(244, 114, 182),
                    Rgba::rgb(56, 189, 248),
                    Rgba::rgb(167, 139, 250),
                    Rgba::rgb(251, 146, 60),
                    Rgba::rgb(45, 212, 191),
                ],
            },
            DiagramTheme::Neutral => DiagramPalette {
                bg: Rgba::rgb(255, 255, 255),
                surface: Rgba::rgb(250, 250, 250),
                primary_bg: Rgba::rgb(244, 244, 244),
                primary_border: Rgba::rgb(102, 102, 102),
                primary_text: Rgba::rgb(26, 26, 26),
                secondary_bg: Rgba::rgb(232, 232, 232),
                secondary_border: Rgba::rgb(115, 115, 115),
                tertiary_bg: Rgba::rgb(249, 249, 249),
                tertiary_border: Rgba::rgb(140, 140, 140),
                line: Rgba::rgb(64, 64, 64),
                label_bg: Rgba::rgba(255, 255, 255, 240),
                cluster_bg: Rgba::rgb(245, 245, 245),
                cluster_border: Rgba::rgb(153, 153, 153),
                note_bg: Rgba::rgb(238, 238, 238),
                note_border: Rgba::rgb(128, 128, 128),
                note_text: Rgba::rgb(26, 26, 26),
                actor_bg: Rgba::rgb(244, 244, 244),
                actor_border: Rgba::rgb(82, 82, 82),
                alt_band: Rgba::rgba(0, 0, 0, 16),
                crit: Rgba::rgb(64, 64, 64),
                done: Rgba::rgb(163, 163, 163),
                series: [
                    Rgba::rgb(64, 64, 64),
                    Rgba::rgb(115, 115, 115),
                    Rgba::rgb(163, 163, 163),
                    Rgba::rgb(82, 82, 82),
                    Rgba::rgb(140, 140, 140),
                    Rgba::rgb(185, 185, 185),
                    Rgba::rgb(48, 48, 48),
                    Rgba::rgb(212, 212, 212),
                ],
            },
            DiagramTheme::Dark => DiagramPalette {
                bg: Rgba::rgb(22, 27, 34),
                surface: Rgba::rgb(28, 33, 41),
                primary_bg: Rgba::rgb(31, 41, 55),
                primary_border: Rgba::rgb(129, 177, 219),
                primary_text: Rgba::rgb(226, 232, 240),
                secondary_bg: Rgba::rgb(42, 48, 60),
                secondary_border: Rgba::rgb(148, 163, 184),
                tertiary_bg: Rgba::rgb(24, 30, 38),
                tertiary_border: Rgba::rgb(100, 116, 139),
                line: Rgba::rgb(186, 200, 216),
                label_bg: Rgba::rgba(22, 27, 34, 235),
                cluster_bg: Rgba::rgb(26, 32, 42),
                cluster_border: Rgba::rgb(71, 85, 105),
                note_bg: Rgba::rgb(66, 58, 30),
                note_border: Rgba::rgb(202, 168, 72),
                note_text: Rgba::rgb(250, 240, 195),
                actor_bg: Rgba::rgb(31, 41, 55),
                actor_border: Rgba::rgb(96, 165, 250),
                alt_band: Rgba::rgba(96, 165, 250, 28),
                crit: Rgba::rgb(248, 113, 113),
                done: Rgba::rgb(100, 116, 139),
                series: [
                    Rgba::rgb(96, 165, 250),
                    Rgba::rgb(52, 211, 153),
                    Rgba::rgb(251, 191, 36),
                    Rgba::rgb(244, 114, 182),
                    Rgba::rgb(167, 139, 250),
                    Rgba::rgb(45, 212, 191),
                    Rgba::rgb(251, 146, 60),
                    Rgba::rgb(248, 113, 113),
                ],
            },
            DiagramTheme::Forest => DiagramPalette {
                bg: Rgba::rgb(252, 254, 250),
                surface: Rgba::rgb(246, 251, 242),
                primary_bg: Rgba::rgb(205, 228, 152),
                primary_border: Rgba::rgb(19, 84, 12),
                primary_text: Rgba::rgb(24, 52, 20),
                secondary_bg: Rgba::rgb(236, 251, 223),
                secondary_border: Rgba::rgb(77, 124, 15),
                tertiary_bg: Rgba::rgb(243, 248, 236),
                tertiary_border: Rgba::rgb(101, 163, 13),
                line: Rgba::rgb(30, 86, 28),
                label_bg: Rgba::rgba(255, 255, 255, 235),
                cluster_bg: Rgba::rgb(238, 247, 229),
                cluster_border: Rgba::rgb(112, 158, 72),
                note_bg: Rgba::rgb(254, 249, 195),
                note_border: Rgba::rgb(161, 98, 7),
                note_text: Rgba::rgb(54, 42, 12),
                actor_bg: Rgba::rgb(217, 240, 186),
                actor_border: Rgba::rgb(22, 101, 52),
                alt_band: Rgba::rgba(22, 101, 52, 20),
                crit: Rgba::rgb(185, 28, 28),
                done: Rgba::rgb(134, 168, 130),
                series: [
                    Rgba::rgb(22, 163, 74),
                    Rgba::rgb(101, 163, 13),
                    Rgba::rgb(13, 148, 136),
                    Rgba::rgb(217, 119, 6),
                    Rgba::rgb(5, 150, 105),
                    Rgba::rgb(132, 204, 22),
                    Rgba::rgb(180, 83, 9),
                    Rgba::rgb(21, 128, 61),
                ],
            },
            DiagramTheme::Base => self.auto_diagram_palette(),
        };

        if let Some(c) = self.diagram.primary_bg {
            p.primary_bg = c;
        }
        if let Some(c) = self.diagram.primary_border {
            p.primary_border = c;
        }
        if let Some(c) = self.diagram.primary_text {
            p.primary_text = c;
        }
        if let Some(c) = self.diagram.secondary_bg {
            p.secondary_bg = c;
        }
        if let Some(c) = self.diagram.tertiary_bg {
            p.tertiary_bg = c;
        }
        if let Some(c) = self.diagram.line_color {
            p.line = c;
        }
        if let Some(c) = self.diagram.cluster_bg {
            p.cluster_bg = c;
        }
        if let Some(c) = self.diagram.cluster_border {
            p.cluster_border = c;
        }
        if let Some(c) = self.diagram.note_bg {
            p.note_bg = c;
        }
        if let Some(c) = self.diagram.note_border {
            p.note_border = c;
        }
        p
    }

    fn auto_diagram_palette(&self) -> DiagramPalette {
        if self.is_dark {
            let primary_bg = mix_rgba(self.code_bg, self.accent, 0.16);
            DiagramPalette {
                bg: self.bg,
                surface: self.code_bg,
                primary_bg,
                primary_border: self.accent,
                primary_text: self.fg,
                secondary_bg: mix_rgba(self.code_bg, self.fg, 0.08),
                secondary_border: self.border,
                tertiary_bg: self.quote_bg,
                tertiary_border: self.quote_border,
                line: mix_rgba(self.muted, self.fg, 0.55),
                label_bg: Rgba::rgba(self.bg.r, self.bg.g, self.bg.b, 235),
                cluster_bg: mix_rgba(self.bg, self.code_bg, 0.65),
                cluster_border: self.border,
                note_bg: Rgba::rgb(59, 51, 24),
                note_border: Rgba::rgb(210, 168, 60),
                note_text: Rgba::rgb(250, 240, 195),
                actor_bg: primary_bg,
                actor_border: self.accent,
                alt_band: Rgba::rgba(self.accent.r, self.accent.g, self.accent.b, 26),
                crit: Rgba::rgb(248, 113, 113),
                done: self.muted,
                series: [
                    self.accent,
                    Rgba::rgb(52, 211, 153),
                    Rgba::rgb(251, 191, 36),
                    Rgba::rgb(244, 114, 182),
                    Rgba::rgb(167, 139, 250),
                    Rgba::rgb(45, 212, 191),
                    Rgba::rgb(251, 146, 60),
                    Rgba::rgb(248, 113, 113),
                ],
            }
        } else {
            let primary_bg = mix_rgba(self.bg, self.accent, 0.11);
            DiagramPalette {
                bg: self.bg,
                surface: self.code_bg,
                primary_bg,
                primary_border: self.accent,
                primary_text: self.fg,
                secondary_bg: self.code_bg,
                secondary_border: self.border,
                tertiary_bg: self.quote_bg,
                tertiary_border: self.quote_border,
                line: mix_rgba(self.muted, self.fg, 0.55),
                label_bg: Rgba::rgba(self.bg.r, self.bg.g, self.bg.b, 235),
                cluster_bg: mix_rgba(self.bg, self.code_bg, 0.72),
                cluster_border: self.border,
                note_bg: Rgba::rgb(255, 248, 209),
                note_border: Rgba::rgb(212, 167, 44),
                note_text: Rgba::rgb(58, 43, 10),
                actor_bg: primary_bg,
                actor_border: self.accent,
                alt_band: Rgba::rgba(self.accent.r, self.accent.g, self.accent.b, 18),
                crit: Rgba::rgb(207, 34, 46),
                done: self.muted,
                series: [
                    self.accent,
                    Rgba::rgb(26, 127, 55),
                    Rgba::rgb(217, 119, 6),
                    Rgba::rgb(130, 80, 223),
                    Rgba::rgb(14, 116, 144),
                    Rgba::rgb(190, 24, 93),
                    Rgba::rgb(234, 88, 12),
                    Rgba::rgb(79, 70, 229),
                ],
            }
        }
    }
}

fn apply_hex(target: &mut Rgba, val: &str) {
    if let Some(c) = Rgba::parse_hex(val) {
        *target = c;
    }
}

fn apply_diagram_spacing(diag: &mut DiagramStyle, val: &str) {
    match val.trim().to_ascii_lowercase().as_str() {
        "compact" => {
            diag.node_spacing = 22.0;
            diag.rank_spacing = 32.0;
            diag.padding = 12.0;
        }
        "spacious" | "relaxed" => {
            diag.node_spacing = 48.0;
            diag.rank_spacing = 62.0;
            diag.padding = 22.0;
        }
        _ => {
            diag.node_spacing = 34.0;
            diag.rank_spacing = 46.0;
            diag.padding = 16.0;
        }
    }
}

fn strip_toml_quotes(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        return t[1..t.len() - 1].to_string();
    }
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        let inner = &t[1..t.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        return out;
    }
    t.to_string()
}

fn non_empty_opt(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

fn parse_bool_str(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" => Some(true),
        "false" | "no" | "0" => Some(false),
        _ => None,
    }
}

fn strip_css_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 2..].find("*/") {
            rest = &rest[start + 2 + end + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mdstyle_toml_and_css_subset() {
        let mut style = DocumentStyle::preset("github-light");
        style.apply_mdstyle_toml(
            r##"
            [page]
            size = "letter"
            orientation = "landscape"
            margin = "1in 0.5in"

            [typography]
            font_size = "12pt"
            number_headings = true

            [colors]
            accent = "#dc2626"
            "##,
        );
        style.apply_css_overrides("body { color: #111827; } code { background: #f3f4f6; }");

        assert_eq!(
            style.page_size.dimensions_pt(style.orientation),
            (792.0, 612.0)
        );
        assert!((style.margins.top - 72.0).abs() < 0.01);
        assert!((style.margins.left - 36.0).abs() < 0.01);
        assert_eq!(style.accent, Rgba::rgb(220, 38, 38));
        assert_eq!(style.fg, Rgba::rgb(17, 24, 39));
        assert_eq!(style.code_bg, Rgba::rgb(243, 244, 246));
        assert!(style.number_headings);

        style.apply_mdstyle_toml(
            r##"
            [export]
            watermark = "CONFIDENTIAL \"V2\""

            [diagram]
            theme = "forest"
            look = "rounded"
            curve = "orthogonal"
            spacing = "spacious"
            primary_bg = "#dcfce7"
            "##,
        );
        assert_eq!(style.watermark.as_deref(), Some("CONFIDENTIAL \"V2\""));
        assert_eq!(style.diagram.theme, DiagramTheme::Forest);
        assert_eq!(style.diagram.look, DiagramLook::Rounded);
        assert_eq!(style.diagram.curve, DiagramCurve::Orthogonal);
        assert_eq!(style.diagram.node_spacing, 48.0);
        let pal = style.resolved_diagram_palette();
        assert_eq!(pal.primary_bg, Rgba::rgb(220, 252, 231));
    }
}
