use markdawn_ast::parse;
use markdawn_font::FontSet;
use markdawn_html::{NoopAssetResolver, infer_document_title, render_standalone_html};
use markdawn_layout::{NoopImageProvider, layout_document};
use markdawn_pdf::render_pdf;
use markdawn_raster::{RasterFormat, render_raster};
use markdawn_style::{DocumentStyle, TemplateVars};
use openidea_plugin::{Error, Invocation, NotificationLevel, Plugin, host, register_plugin};

#[derive(Default)]
struct Markdawn;

impl Plugin for Markdawn {
    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "open.studio" => {
                host::reveal_view("markdawn-studio")?;
                Ok(None)
            }
            "export.html" => {
                let editor = ctx.editor().ok_or("no active Markdown editor")?;
                let doc = editor.document()?;
                let parsed = parse(&doc.text);
                let mut style = DocumentStyle::default();
                if let Some(ref fm) = parsed.front_matter {
                    style.apply_front_matter(fm);
                }
                let title = infer_document_title(&parsed, "document");
                let vars = TemplateVars {
                    title,
                    author: parsed
                    .front_matter
                    .as_ref()
                    .and_then(|fm| fm.author.clone())
                    .unwrap_or_default(),
                    date: parsed
                    .front_matter
                    .as_ref()
                    .and_then(|fm| fm.date.clone())
                    .unwrap_or_default(),
                    filename: "document.md".to_string(),
                    page: 1,
                    pages: 1,
                };
                let html = render_standalone_html(&parsed, &style, &vars, &NoopAssetResolver);
                host::notify(
                    NotificationLevel::Info,
                    "Markdawn",
                    &format!("Generated HTML5 ({} bytes)", html.len()),
                );
                Ok(None)
            }
            "export.pdf" => {
                let editor = ctx.editor().ok_or("no active Markdown editor")?;
                let doc = editor.document()?;
                let parsed = parse(&doc.text);
                let mut style = DocumentStyle::default();
                if let Some(ref fm) = parsed.front_matter {
                    style.apply_front_matter(fm);
                }
                let vars = TemplateVars {
                    title: infer_document_title(&parsed, "document"),
                    author: parsed
                    .front_matter
                    .as_ref()
                    .and_then(|fm| fm.author.clone())
                    .unwrap_or_default(),
                    date: parsed
                    .front_matter
                    .as_ref()
                    .and_then(|fm| fm.date.clone())
                    .unwrap_or_default(),
                    filename: "document.md".to_string(),
                    page: 1,
                    pages: 1,
                };
                let fonts = FontSet::standard_sans();
                let paged = layout_document(&parsed, &style, &fonts, &vars, &NoopImageProvider);
                let pdf_bytes = render_pdf(&paged, &fonts).map_err(Error::Failed)?;
                host::notify(
                    NotificationLevel::Info,
                    "Markdawn",
                    &format!(
                        "Generated PDF ({} pages, {} bytes)",
                        paged.pages.len(),
                        pdf_bytes.len()
                    ),
                );
                Ok(None)
            }
            "export.png" | "export.jpg" => {
                let editor = ctx.editor().ok_or("no active Markdown editor")?;
                let doc = editor.document()?;
                let parsed = parse(&doc.text);
                let mut style = DocumentStyle::default();
                if let Some(ref fm) = parsed.front_matter {
                    style.apply_front_matter(fm);
                }
                let vars = TemplateVars {
                    title: infer_document_title(&parsed, "document"),
                    author: parsed
                    .front_matter
                    .as_ref()
                    .and_then(|fm| fm.author.clone())
                    .unwrap_or_default(),
                    date: parsed
                    .front_matter
                    .as_ref()
                    .and_then(|fm| fm.date.clone())
                    .unwrap_or_default(),
                    filename: "document.md".to_string(),
                    page: 1,
                    pages: 1,
                };
                let fonts = FontSet::standard_sans();
                let paged = layout_document(&parsed, &style, &fonts, &vars, &NoopImageProvider);
                let fmt = if id == "export.png" {
                    RasterFormat::Png {
                        continuous: style.png_continuous,
                    }
                } else {
                    RasterFormat::Jpeg {
                        quality: style.jpg_quality,
                    }
                };
                let out = render_raster(&paged, &fonts, style.dpi, fmt).map_err(Error::Failed)?;
                host::notify(
                    NotificationLevel::Info,
                    "Markdawn",
                    &format!(
                        "Generated {} ({} pages, {} bytes)",
                        out.extension.to_uppercase(),
                        out.page_count,
                        out.bytes.len()
                    ),
                );
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("unknown command: {id}"))),
        }
    }
}

register_plugin!(Markdawn);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_command_and_mock_host() {
        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor("/project/README.md", "markdown", "# Hello Markdawn", &[]);

        Markdawn
            .run_command("export.html", &host.invocation(), None)
            .unwrap();

        let notes = host.notifications();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].body.contains("Generated HTML5"));
    }

    #[test]
    fn smoke_pdf_command() {
        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor("/project/SPEC.md", "markdown", "# PDF Spec\n\nHello!", &[]);

        Markdawn
            .run_command("export.pdf", &host.invocation(), None)
            .unwrap();

        let notes = host.notifications();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].body.contains("Generated PDF"));
    }

    #[test]
    fn smoke_png_and_jpg_commands() {
        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor("/project/IMG.md", "markdown", "# Raster\n\nAir-gapped!", &[]);

        Markdawn
            .run_command("export.png", &host.invocation(), None)
            .unwrap();
        Markdawn
            .run_command("export.jpg", &host.invocation(), None)
            .unwrap();

        let notes = host.notifications();
        assert_eq!(notes.len(), 2);
        assert!(notes[0].body.contains("Generated PNG"));
        assert!(notes[1].body.contains("Generated JPG"));
    }
}
