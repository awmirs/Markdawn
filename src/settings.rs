use std::collections::BTreeMap;

use markdawn_ast::Document;
use markdawn_style::DocumentStyle;
use openidea_plugin::{Invocation, host};

use crate::assets::{doc_relative_dir, project_root_prefix};

pub fn resolve_base_style(ctx: &Invocation, editor_path: Option<&str>) -> DocumentStyle {
    let mut style = DocumentStyle::default();

    // 1. OpenIDEA global / per-project settings (settings.schema.json)
    apply_ide_settings(&mut style);

    // 2. Project-local .mdstyle.toml / .mdstyle.css (root first, then document folder)
    if let Some(project) = ctx.project() {
        let root = project_root_prefix(&project);
        let rel_dir = editor_path
            .map(|p| doc_relative_dir(root.as_deref(), p))
            .unwrap_or_default();

        let mut candidates = vec![".mdstyle.toml".to_string()];
        if !rel_dir.is_empty() {
            candidates.push(format!("{rel_dir}/.mdstyle.toml"));
        }
        for path in candidates {
            if let Ok(toml) = project.read_file(&path) {
                style.apply_mdstyle_toml(&toml);
            }
        }

        let mut css_candidates = vec![".mdstyle.css".to_string()];
        if !rel_dir.is_empty() {
            css_candidates.push(format!("{rel_dir}/.mdstyle.css"));
        }
        for path in css_candidates {
            if let Ok(css) = project.read_file(&path) {
                style.apply_css_overrides(&css);
            }
        }
    }

    style
}

pub fn apply_doc_and_ui_overrides(
    base: &DocumentStyle,
    doc: &Document,
    ui_overrides: Option<&BTreeMap<String, String>>,
) -> DocumentStyle {
    let mut style = base.clone();

    // 3. Document YAML/TOML front-matter overrides
    if let Some(ref fm) = doc.front_matter {
        style.apply_front_matter(fm);
    }

    // 4. Live WebView Studio control overrides (when invoked from Studio panel)
    if let Some(map) = ui_overrides {
        if let Some(preset) = map.get("preset") {
            style.apply_setting("preset", preset);
        }
        for (k, v) in map {
            if k != "preset" {
                style.apply_setting(k, v);
            }
        }
    }

    style
}

pub fn resolve_style(
    ctx: &Invocation,
    editor_path: Option<&str>,
    doc: &Document,
    ui_overrides: Option<&BTreeMap<String, String>>,
) -> DocumentStyle {
    let base = resolve_base_style(ctx, editor_path);
    apply_doc_and_ui_overrides(&base, doc, ui_overrides)
}

fn apply_ide_settings(style: &mut DocumentStyle) {
    if let Some(preset) = host::setting_string("preset") {
        style.apply_setting("preset", &preset);
    }
    for key in [
        "pageSize",
        "orientation",
        "margins",
        "headerLeft",
        "headerRight",
        "footerLeft",
        "footerRight",
        "watermark",
        "customCss",
        "diagramTheme",
        "diagramLook",
        "diagramCurve",
        "diagramSpacing",
        "diagramBackground",
    ] {
        if let Some(val) = host::setting_string(key) {
            style.apply_setting(key, &val);
        }
    }
    for key in [
        "toc",
        "numberHeadings",
        "coverPage",
        "codeLineNumbers",
        "pngContinuous",
    ] {
        if let Some(val) = host::setting_bool(key) {
            style.apply_setting(key, if val { "true" } else { "false" });
        }
    }
    for key in [
        "fontSizePt",
        "lineHeight",
        "dpi",
        "jpgQuality",
        "diagramFontSizePt",
        "diagramMaxWidthPct",
    ] {
        if let Some(val) = host::setting_number(key) {
            style.apply_setting(key, &format!("{val}"));
        }
    }
}
