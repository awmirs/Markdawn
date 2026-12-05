mod assets;
mod export;
mod settings;

use export::{
    ExportFormat, WebRequest, base64_decode, build_export_ready_json, build_preview_payload,
    export_document, parse_web_request,
};
use markdawn_font::TtfFace;
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{Error, Invocation, NotificationLevel, Plugin, host, register_plugin};

#[derive(Default)]
struct Markdawn {
    custom_ttf: Option<Vec<u8>>,
    pending_export_json: Option<String>,
}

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
                if let Some(editor) = ctx.editor()
                    && let Ok(doc) = editor.document()
                {
                    let path = editor.path();
                    let name = path.rsplit(['/', '\\']).next().unwrap_or("document.md");
                    let preview_json = build_preview_payload(ctx, Some(&path), name, &doc.text, None);
                    let _ = host::post_view_message("markdawn-studio", &preview_json);
                }
                Ok(None)
            }
            "export.html" => self.run_export_command(ExportFormat::Html, ctx),
            "export.pdf" => self.run_export_command(ExportFormat::Pdf, ctx),
            "export.png" => self.run_export_command(ExportFormat::Png, ctx),
            "export.jpg" => self.run_export_command(ExportFormat::Jpg, ctx),
            _ => Err(Error::NotFound(format!("unknown command: {id}"))),
        }
    }
}

impl Markdawn {
    fn run_export_command(
        &mut self,
        fmt: ExportFormat,
        ctx: &Invocation,
    ) -> Result<Option<String>, Error> {
        let editor = ctx.editor().ok_or("no active Markdown editor")?;
        let path = editor.path();
        let name = path.rsplit(['/', '\\']).next().unwrap_or("document.md");
        let doc = editor.document()?;

        let _task = host::begin_task(&format!("Exporting {}...", fmt.label()), false);
        let artifact = export_document(
            ctx,
            fmt,
            Some(&path),
            name,
            &doc.text,
            None,
            self.custom_ttf.as_deref(),
        )?;
        let export_msg = build_export_ready_json(&artifact);
        self.pending_export_json = Some(export_msg.clone());

        let _ = host::reveal_view("markdawn-studio");
        let _ = host::post_view_message("markdawn-studio", &export_msg);
        let _ = host::post_view_message("markdawn-preview", &export_msg);

        host::notify(NotificationLevel::Info, "Markdawn", &artifact.summary);
        Ok(None)
    }

    fn handle_webview_message(
        &mut self,
        view: &str,
        raw: &str,
        ctx: &Invocation,
    ) -> Result<(), Error> {
        let Some(req) = parse_web_request(raw) else {
            return Ok(());
        };
        match req {
            WebRequest::Ready => {
                if let Some(pending) = self.pending_export_json.take() {
                    let _ = host::post_view_message(view, &pending);
                }
                if let Some(editor) = ctx.editor()
                    && let Ok(doc) = editor.document()
                {
                    let path = editor.path();
                    let name = path.rsplit(['/', '\\']).next().unwrap_or("document.md");
                    let preview_json =
                        build_preview_payload(ctx, Some(&path), name, &doc.text, None);
                    let _ = host::post_view_message(view, &preview_json);
                }
            }
            WebRequest::RenderPreview {
                name,
                text,
                overrides,
            } => {
                let doc_path = ctx.editor().map(|e| e.path());
                let preview_json = build_preview_payload(
                    ctx,
                    doc_path.as_deref(),
                    &name,
                    &text,
                    Some(&overrides),
                );
                let _ = host::post_view_message(view, &preview_json);
            }
            WebRequest::Export {
                format,
                name,
                text,
                overrides,
            } => {
                let doc_path = ctx.editor().map(|e| e.path());
                let _task = host::begin_task(&format!("Exporting {}...", format.label()), false);
                match export_document(
                    ctx,
                    format,
                    doc_path.as_deref(),
                    &name,
                    &text,
                    Some(&overrides),
                    self.custom_ttf.as_deref(),
                ) {
                    Ok(artifact) => {
                        let msg = build_export_ready_json(&artifact);
                        let _ = host::post_view_message(view, &msg);
                        host::notify(NotificationLevel::Info, "Markdawn", &artifact.summary);
                    }
                    Err(err) => {
                        let _ = host::post_view_message(view, r#"{"kind":"error"}"#);
                        return Err(err);
                    }
                }
            }
            WebRequest::LoadFont { name, base64 } => {
                let bytes = base64_decode(&base64)
                    .ok_or_else(|| Error::Invalid("invalid font base64 payload".into()))?;
                TtfFace::parse(bytes.clone()).map_err(|e| Error::Invalid(e.into()))?;
                self.custom_ttf = Some(bytes);
                host::notify(
                    NotificationLevel::Info,
                    "Markdawn",
                    &format!("Loaded custom TrueType font: {name}"),
                );
            }
        }
        Ok(())
    }
}

impl Views for Markdawn {
    fn render(
        &mut self,
        _view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        Ok(View::message(""))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if let ViewEvent::Message(payload) = event {
            self.handle_webview_message(view, &payload, ctx)?;
        }
        Ok(())
    }
}

register_plugin!(Markdawn, views);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_command_and_mock_host() {
        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor("/project/README.md", "markdown", "# Hello Markdawn", &[]);

        let mut plugin = Markdawn::default();
        plugin
            .run_command("export.html", &host.invocation(), None)
            .unwrap();

        let notes = host.notifications();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].body.contains("Generated HTML5"));
        assert!(
            plugin
                .pending_export_json
                .as_deref()
                .is_some_and(|j| j.contains("README.html"))
        );
    }

    #[test]
    fn smoke_pdf_command() {
        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor("/project/SPEC.md", "markdown", "# PDF Spec\n\nHello!", &[]);

        let mut plugin = Markdawn::default();
        plugin
            .run_command("export.pdf", &host.invocation(), None)
            .unwrap();

        let notes = host.notifications();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].body.contains("Generated PDF"));
        assert!(
            plugin
                .pending_export_json
                .as_deref()
                .is_some_and(|j| j.contains("SPEC.pdf") && j.contains("base64"))
        );
    }

    #[test]
    fn smoke_png_and_jpg_commands() {
        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor("/project/IMG.md", "markdown", "# Raster\n\nAir-gapped!", &[]);

        let mut plugin = Markdawn::default();
        plugin
            .run_command("export.png", &host.invocation(), None)
            .unwrap();
        plugin
            .run_command("export.jpg", &host.invocation(), None)
            .unwrap();

        let notes = host.notifications();
        assert_eq!(notes.len(), 2);
        assert!(notes[0].body.contains("Generated PNG"));
        assert!(notes[1].body.contains("Generated JPG"));
    }

    #[test]
    fn normalizes_relative_asset_paths() {
        assert_eq!(
            assets::normalize_rel_path("docs/guides", "../images/arch.png?raw=1"),
            "docs/images/arch.png"
        );
        assert_eq!(
            assets::doc_relative_dir(Some("/repo"), "/repo/docs/guide.md"),
            "docs"
        );
    }

    #[test]
    fn parses_webview_messages_and_handles_export_event() {
        let raw = r##"{"kind":"export","format":"pdf","name":"guide.md","text":"# Title\nBody","overrides":{"preset":"academic-serif","toc":"true"}}"##;
        let parsed = parse_web_request(raw).unwrap();
        assert!(matches!(
            parsed,
            WebRequest::Export {
                format: ExportFormat::Pdf,
                ..
            }
        ));

        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor("/project/guide.md", "markdown", "# Title\nBody", &[]);
        let mut plugin = Markdawn::default();
        plugin
            .handle("markdawn-studio", ViewEvent::Message(raw.into()), &host.invocation())
            .unwrap();
        assert_eq!(host.notifications().len(), 1);
        assert!(host.notifications()[0].body.contains("Generated PDF"));
    }
}
