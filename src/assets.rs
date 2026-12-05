use markdawn_font::{FontFace, FontSet};
use markdawn_html::{AssetResolver, encode_data_uri};
use markdawn_layout::{EmbeddedImage, ImageProvider, sniff_embedded_image};
use markdawn_style::DocumentStyle;
use openidea_plugin::host::Project;

pub struct ProjectAssets {
    project: Option<Project>,
    doc_dir: String,
    inline_images: bool,
}

impl ProjectAssets {
    pub fn new(project: Option<Project>, editor_path: Option<&str>, inline_images: bool) -> Self {
        let root = project.as_ref().and_then(project_root_prefix);
        let doc_dir = editor_path
            .map(|p| doc_relative_dir(root.as_deref(), p))
            .unwrap_or_default();
        Self {
            project,
            doc_dir,
            inline_images,
        }
    }

    pub fn load_bytes(&self, raw_path: &str) -> Option<Vec<u8>> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("data:")
            || trimmed.starts_with('#')
        {
            return None;
        }
        let project = self.project.as_ref()?;
        let rel = normalize_rel_path(&self.doc_dir, trimmed);
        if !rel.is_empty()
            && let Ok(bytes) = project.read_bytes(&rel)
        {
            return Some(bytes);
        }
        let root_rel = normalize_rel_path("", trimmed);
        if !root_rel.is_empty()
            && let Ok(bytes) = project.read_bytes(&root_rel)
        {
            return Some(bytes);
        }
        None
    }

    pub fn load_font_set(&self, style: &DocumentStyle, custom_regular_ttf: Option<&[u8]>) -> FontSet {
        let mut set = bundled_ttf_font_set();

        if let Some(bytes) = custom_regular_ttf
            && let Ok(face) = FontFace::from_ttf(bytes.to_vec())
        {
            set.regular = face;
        }
        if let Some(ref p) = style.font_paths.regular
            && let Some(bytes) = self.load_bytes(p)
            && let Ok(face) = FontFace::from_ttf(bytes)
        {
            set.regular = face;
        }
        if let Some(ref p) = style.font_paths.bold
            && let Some(bytes) = self.load_bytes(p)
            && let Ok(face) = FontFace::from_ttf(bytes)
        {
            set.bold = face;
        }
        if let Some(ref p) = style.font_paths.italic
            && let Some(bytes) = self.load_bytes(p)
            && let Ok(face) = FontFace::from_ttf(bytes)
        {
            set.italic = face;
        }
        if let Some(ref p) = style.font_paths.bold_italic
            && let Some(bytes) = self.load_bytes(p)
            && let Ok(face) = FontFace::from_ttf(bytes)
        {
            set.bold_italic = face;
        }
        if let Some(ref p) = style.font_paths.mono
            && let Some(bytes) = self.load_bytes(p)
            && let Ok(face) = FontFace::from_ttf(bytes)
        {
            set.mono = face;
        }
        set
    }
}

impl AssetResolver for ProjectAssets {
    fn resolve_data_uri(&self, path: &str) -> Option<String> {
        if !self.inline_images {
            return None;
        }
        let bytes = self.load_bytes(path)?;
        Some(encode_data_uri(&bytes, path))
    }
}

impl ImageProvider for ProjectAssets {
    fn load_image(&self, path: &str) -> Option<EmbeddedImage> {
        let bytes = self.load_bytes(path)?;
        sniff_embedded_image(bytes)
    }
}

fn bundled_ttf_font_set() -> FontSet {
    const SANS_REG: &[u8] = include_bytes!("../assets/fonts/DejaVuSans.ttf");
    const SANS_BOLD: &[u8] = include_bytes!("../assets/fonts/DejaVuSans-Bold.ttf");
    const SANS_ITAL: &[u8] = include_bytes!("../assets/fonts/DejaVuSans-Oblique.ttf");
    const MONO_REG: &[u8] = include_bytes!("../assets/fonts/DejaVuSansMono.ttf");

    let mut set = FontSet::standard_sans();
    if let Ok(face) = FontFace::from_ttf(SANS_REG.to_vec()) {
        set.regular = face;
    }
    if let Ok(face) = FontFace::from_ttf(SANS_BOLD.to_vec()) {
        set.bold = face;
    }
    if let Ok(face) = FontFace::from_ttf(SANS_ITAL.to_vec()) {
        set.italic = face;
    }
    set.bold_italic = set.bold.clone();
    if let Ok(face) = FontFace::from_ttf(MONO_REG.to_vec()) {
        set.mono = face.clone();
        set.mono_bold = face;
    }
    set
}

pub fn project_root_prefix(project: &Project) -> Option<String> {
    project.root().ok().map(|r| r.trim_end_matches(['/', '\\']).to_string())
}

pub fn doc_relative_dir(root: Option<&str>, editor_path: &str) -> String {
    let norm_path = editor_path.replace('\\', "/");
    let rel = if let Some(r) = root {
        let nr = r.replace('\\', "/");
        norm_path
            .strip_prefix(&nr)
            .map(|s| s.trim_start_matches('/'))
            .unwrap_or(norm_path.trim_start_matches('/'))
    } else {
        norm_path.trim_start_matches('/')
    };
    match rel.rsplit_once('/') {
        Some((dir, _)) => dir.to_string(),
        None => String::new(),
    }
}

pub fn normalize_rel_path(base_dir: &str, target: &str) -> String {
    let clean = target.split(['?', '#']).next().unwrap_or("").replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    if !clean.starts_with('/') && !base_dir.is_empty() {
        for seg in base_dir.split('/') {
            if !seg.is_empty() && seg != "." {
                parts.push(seg);
            }
        }
    }
    for seg in clean.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}
