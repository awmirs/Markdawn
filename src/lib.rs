mod assets;
mod export;
mod lint_bridge;
mod settings;

use export::{
    ExportFormat, WebRequest, base64_decode, build_export_ready_json,
    build_preview_payload_cached, export_document, parse_json_flat_object, parse_web_request,
};
use markdawn_font::TtfFace;
use markdawn_style::DocumentStyle;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use openidea_plugin::diagnostics::{DiagnosticsProvider, Document as EdDoc};
use openidea_plugin::language_features::{
    DocumentLink, DocumentSymbol, FoldRange, FormatOptions, LanguageFeatures,
};
use openidea_plugin::providers::{CodeAction, CompletionList, Providers};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Context, Diagnostic, DocumentChanged, DocumentTextChange, Error, Event, EventKind,
    Invocation, LogLevel, NotificationLevel, Plugin, Position, Range, TextEdit, host, register_plugin,
};

#[derive(Default)]
struct Markdawn {
    custom_ttf: Option<Vec<u8>>,
    pending_export_json: Option<String>,
    active_doc: Option<(Option<String>, String, String)>,
    active_doc_version: Option<u64>,
    project_files: Option<Vec<String>>,
    last_overrides: Option<BTreeMap<String, String>>,
    subscribed: bool,
    webview_ready: bool,
    style_epoch: u64,
    cached_base_style: Option<(Option<String>, u64, DocumentStyle)>,
    cached_preview: Option<(u64, String)>,
    cached_diags: Option<(String, u64, Vec<Diagnostic>)>,
    sync_scroll: Option<bool>,
    last_caret_line: Option<(String, u32)>,
}

impl Plugin for Markdawn {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        self.ensure_subscribed();
        Ok(())
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        let mut should_sync = false;
        for ev in events {
            match ev {
                Event::EditorFocused(Some(path)) | Event::FileOpened(path) => {
                    if Self::is_markdown_path(path) {
                        self.cache_project_doc(ctx, None, path);
                        should_sync = true;
                        if self.is_sync_scroll_enabled()
                            && let Some(ed) = ctx.editor()
                            && let Ok(sels) = ed.selections()
                            && let Some(first) = sels.first()
                        {
                            let line = first.start.line;
                            self.last_caret_line = Some((path.clone(), line));
                            self.post_editor_scroll(line, true);
                        }
                    }
                }
                Event::DocumentChanged(dc) => {
                    if Self::is_markdown_path(&dc.path) {
                        self.apply_or_reload_change(ctx, dc);
                        should_sync = true;
                    }
                }
                Event::FilesChanged(_) => {
                    self.refresh_project_files(ctx);
                    self.style_epoch = self.style_epoch.wrapping_add(1);
                    self.cached_base_style = None;
                    self.cached_preview = None;
                }
                Event::Other { kind, data } if kind == "caret-moved" => {
                    if let Some((path, line, settled)) = parse_caret_moved_payload(data)
                        && Self::is_markdown_path(&path)
                    {
                        let matches_active = self
                            .active_doc
                            .as_ref()
                            .and_then(|(p, _, _)| p.as_deref())
                            .is_none_or(|p| Self::paths_match(p, &path));
                        if matches_active {
                            if self.active_doc.is_none() {
                                self.cache_project_doc(ctx, None, &path);
                                should_sync = true;
                            }
                            self.last_caret_line = Some((path, line));
                            if self.is_sync_scroll_enabled() {
                                self.post_editor_scroll(line, settled);
                            }
                        }
                    }
                }
                Event::Other { kind, data } if kind == "settings-changed" => {
                    self.style_epoch = self.style_epoch.wrapping_add(1);
                    self.cached_base_style = None;
                    self.cached_preview = None;
                    if data.contains("syncScroll")
                        && let Some(val) = host::setting_bool("syncScroll")
                    {
                        self.set_sync_scroll_state(val);
                    }
                    should_sync = true;
                }
                _ => {}
            }
        }
        if should_sync && self.webview_ready {
            let _ = self.push_live_preview("markdawn-studio", ctx);
        }
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "open.studio" => {
                if self.webview_ready
                    && let Ok((path, name, text)) = self.resolve_markdown_source(ctx, None, None)
                {
                    let preview_json = self.build_cached_preview(
                        ctx,
                        path.as_deref(),
                        &name,
                        &text,
                    );
                    self.pending_export_json = self.pending_export_json.take();
                    host::reveal_view("markdawn-studio")?;
                    let _ = host::post_view_message("markdawn-studio", &preview_json);
                } else {
                    host::reveal_view("markdawn-studio")?;
                }
                Ok(None)
            }
            "export.html" => self.run_export_command(ExportFormat::Html, ctx),
            "export.pdf" => self.run_export_command(ExportFormat::Pdf, ctx),
            "export.docx" => self.run_export_command(ExportFormat::Docx, ctx),
            "export.png" => self.run_export_command(ExportFormat::Png, ctx),
            "export.jpg" => self.run_export_command(ExportFormat::Jpg, ctx),
            _ => Err(Error::NotFound(format!("unknown command: {id}"))),
        }
    }
}

impl Markdawn {
    fn is_markdown_path(path: &str) -> bool {
        let lower = path.to_ascii_lowercase();
        lower.ends_with(".md")
            || lower.ends_with(".markdown")
            || lower.ends_with(".mdown")
            || lower.ends_with(".mkd")
            || lower.ends_with(".mkdn")
    }

    fn resolve_markdown_source(
        &mut self,
        ctx: &Invocation,
        req_name: Option<String>,
        req_text: Option<String>,
    ) -> Result<(Option<String>, String, String), Error> {
        if let Some(text) = req_text {
            let path = ctx.editor().map(|e| e.path());
            let name = req_name.unwrap_or_else(|| {
                path.as_deref()
                    .and_then(|p| p.rsplit(['/', '\\']).next())
                    .unwrap_or("document.md")
                    .to_string()
            });
            let resolved = (path, name, text);
            self.active_doc = Some(resolved.clone());
            return Ok(resolved);
        }

        if let Some(editor) = ctx.editor() {
            let path = editor.path();
            if Self::is_markdown_path(&path)
                && let Ok(doc) = editor.document()
            {
                let same_as_cached = self
                    .active_doc
                    .as_ref()
                    .and_then(|(cp, _, _)| cp.as_deref())
                    .is_some_and(|cp| cp == path || path.ends_with(&format!("/{cp}")));
                if same_as_cached
                    && self.active_doc_version.is_some_and(|v| v > doc.version)
                    && let Some(cached) = self.active_doc.clone()
                {
                    return Ok(cached);
                }
                let name = path
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("document.md")
                    .to_string();
                self.active_doc_version = Some(doc.version);
                let resolved = (Some(path), name, doc.text);
                self.active_doc = Some(resolved.clone());
                return Ok(resolved);
            }
        }

        if let Some((cached_path, cached_name, cached_text)) = self.active_doc.clone() {
            if let Some(ref p) = cached_path
                && let Some(project) = ctx.project()
                && let Ok(fresh) = project.document(p)
            {
                let updated = (Some(p.clone()), cached_name, fresh.text);
                self.active_doc = Some(updated.clone());
                return Ok(updated);
            }
            return Ok((cached_path, cached_name, cached_text));
        }

        Err(Error::Failed(
            "No Markdown (.md) file active. Open a Markdown editor first.".into(),
        ))
    }

    fn run_export_command(
        &mut self,
        fmt: ExportFormat,
        ctx: &Invocation,
    ) -> Result<Option<String>, Error> {
        let (path, name, text) = self.resolve_markdown_source(ctx, None, None)?;

        let _task = host::begin_task(&format!("Exporting {}...", fmt.label()), false);
        let artifact = export_document(
            ctx,
            fmt,
            path.as_deref(),
            &name,
            &text,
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
            WebRequest::Ready {
                skip_preview,
                overrides,
            } => {
                self.ensure_subscribed();
                self.webview_ready = true;
                if !overrides.is_empty() {
                    self.last_overrides = Some(overrides);
                }
                let sync_enabled = self.is_sync_scroll_enabled();
                let _ = host::post_view_message(
                    view,
                    &format!(r#"{{"kind":"sync_scroll_state","enabled":{sync_enabled}}}"#),
                );
                if let Some(pending) = self.pending_export_json.take() {
                    let _ = host::post_view_message(view, &pending);
                }
                if !skip_preview {
                    let _ = self.push_live_preview(view, ctx);
                }
                if sync_enabled
                    && let Some(line) = self.current_caret_line_for_view(ctx)
                {
                    let _ = host::post_view_message(
                        view,
                        &format!(r#"{{"kind":"editor_scroll","line":{line},"settled":true}}"#),
                    );
                }
            }
            WebRequest::IndexFiles => {
                if self.project_files.is_none() {
                    self.refresh_project_files(ctx);
                    self.cached_diags = None;
                }
            }
            WebRequest::RenderPreview {
                name,
                text,
                overrides,
            } => {
                self.last_overrides = Some(overrides);
                if let Ok((path, doc_name, doc_text)) =
                    self.resolve_markdown_source(ctx, name, text)
                {
                    let preview_json = self.build_cached_preview(
                        ctx,
                        path.as_deref(),
                        &doc_name,
                        &doc_text,
                    );
                    let _ = host::post_view_message(view, &preview_json);
                } else {
                    let _ = host::post_view_message(
                        view,
                        r#"{"kind":"preview","docName":"No Markdown document active","css":"","html":"<p class=\"hint\">Open or focus a <code>.md</code> file, then click ↻ Sync.</p>","stats":"0 words • 0 blocks"}"#,
                    );
                }
            }
            WebRequest::Export {
                format,
                name,
                text,
                overrides,
            } => {
                self.last_overrides = Some(overrides.clone());
                let (path, doc_name, doc_text) =
                    match self.resolve_markdown_source(ctx, name, text) {
                        Ok(res) => res,
                        Err(err) => {
                            host::notify(NotificationLevel::Warning, "Markdawn", &err.to_string());
                            let _ = host::post_view_message(view, r#"{"kind":"error"}"#);
                            return Ok(());
                        }
                    };
                let _task = host::begin_task(&format!("Exporting {}...", format.label()), false);
                match export_document(
                    ctx,
                    format,
                    path.as_deref(),
                    &doc_name,
                    &doc_text,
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
            WebRequest::SetSyncScroll { enabled } => {
                self.set_sync_scroll_state(enabled);
                if enabled && let Some(line) = self.current_caret_line_for_view(ctx) {
                    self.post_editor_scroll(line, true);
                }
            }
            WebRequest::ScrollEditor { line } => {
                if self.is_sync_scroll_enabled() {
                    self.reveal_editor_line(ctx, line);
                }
            }
        }
        Ok(())
    }
}

impl Markdawn {
    fn ensure_subscribed(&mut self) {
        if self.subscribed {
            return;
        }
        if let Err(e) = host::subscribe_paths(
            "document-changed",
            &[
                "*.md",
                "**/*.md",
                "*.markdown",
                "**/*.markdown",
                "*.mdown",
                "**/*.mdown",
                "*.mkd",
                "**/*.mkd",
                "*.mkdn",
                "**/*.mkdn",
            ],
        ) {
            host::log(LogLevel::Warn, &format!("subscribe document-changed: {e}"));
        }
        let _ = host::subscribe(EventKind::EditorFocused);
        let _ = host::subscribe(EventKind::FileOpened);
        let _ = host::subscribe(EventKind::FilesChanged);
        let _ = host::subscribe(EventKind::SettingsChanged);
        let _ = host::subscribe(EventKind::CaretMoved);
        self.subscribed = true;
    }

    fn refresh_project_files(&mut self, ctx: &Invocation) {
        let projects = ctx
            .project()
            .map(|p| vec![p])
            .unwrap_or_else(|| host::projects().unwrap_or_default());
        for project in projects {
            if let Ok(root) = project.root()
                && let Ok(found) = project.find_files("**/*", 300)
            {
                let norm_root = root.trim_end_matches(['/', '\\']).replace('\\', "/");
                let rels = found
                    .into_iter()
                    .map(|p| {
                        let np = p.replace('\\', "/");
                        np.strip_prefix(&norm_root)
                            .map(|s| s.trim_start_matches('/').to_string())
                            .unwrap_or(np)
                    })
                    .collect();
                self.project_files = Some(rels);
                return;
            }
        }
    }

    fn cache_project_doc(&mut self, ctx: &Invocation, project_hint: Option<&str>, path: &str) {
        let name = path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("document.md")
            .to_string();

        if let Some(project) = ctx.project()
            && let Ok(doc) = project.document(path)
        {
            self.active_doc = Some((Some(path.to_string()), name, doc.text));
            self.active_doc_version = Some(doc.version);
            return;
        }

        if let Ok(projects) = host::projects() {
            for project in projects {
                if let Some(hint) = project_hint
                    && let Ok(root) = project.root()
                    && root.trim_end_matches(['/', '\\']) != hint.trim_end_matches(['/', '\\'])
                {
                    continue;
                }
                if let Ok(doc) = project.document(path) {
                    self.active_doc = Some((Some(path.to_string()), name, doc.text));
                    self.active_doc_version = Some(doc.version);
                    return;
                }
            }
        }

        if let Some(editor) = ctx.editor()
            && let Ok(doc) = editor.document()
        {
            let ep = editor.path();
            if Self::is_markdown_path(&ep) {
                self.active_doc = Some((Some(ep), name, doc.text));
                self.active_doc_version = Some(doc.version);
            }
        }
    }

    fn apply_or_reload_change(&mut self, ctx: &Invocation, dc: &DocumentChanged) {
        let same_path = self
            .active_doc
            .as_ref()
            .and_then(|(p, _, _)| p.as_deref())
            .is_some_and(|p| p == dc.path || p.ends_with(&format!("/{}", dc.path)));

        if same_path && self.active_doc_version.is_some_and(|v| v >= dc.version) {
            return;
        }

        let can_patch = same_path && self.active_doc_version == Some(dc.base_version);

        if can_patch
            && let Some((_, _, ref mut text)) = self.active_doc
            && apply_utf16_changes(text, &dc.changes)
        {
            self.active_doc_version = Some(dc.version);
            return;
        }
        self.cache_project_doc(ctx, dc.project.as_deref(), &dc.path);
    }

    fn get_base_style(&mut self, ctx: &Invocation, doc_path: Option<&str>) -> DocumentStyle {
        let doc_dir = doc_path
            .and_then(|p| p.rsplit_once(['/', '\\']).map(|(d, _)| d.to_string()));
        if let Some((ref cached_dir, epoch, ref style)) = self.cached_base_style
            && *cached_dir == doc_dir
            && epoch == self.style_epoch
        {
            return style.clone();
        }
        let resolved = settings::resolve_base_style(ctx, doc_path);
        self.cached_base_style = Some((doc_dir, self.style_epoch, resolved.clone()));
        resolved
    }

    fn build_cached_preview(
        &mut self,
        ctx: &Invocation,
        doc_path: Option<&str>,
        doc_name: &str,
        doc_text: &str,
    ) -> String {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        doc_path.hash(&mut hasher);
        doc_name.hash(&mut hasher);
        doc_text.hash(&mut hasher);
        self.style_epoch.hash(&mut hasher);
        if let Some(ref ov) = self.last_overrides {
            for (k, v) in ov {
                k.hash(&mut hasher);
                v.hash(&mut hasher);
            }
        }
        let key = hasher.finish();
        if let Some((cached_key, ref payload)) = self.cached_preview
            && cached_key == key
        {
            return payload.clone();
        }
        let base_style = self.get_base_style(ctx, doc_path);
        let payload = build_preview_payload_cached(
            ctx,
            doc_path,
            doc_name,
            doc_text,
            &base_style,
            self.last_overrides.as_ref(),
        );
        self.cached_preview = Some((key, payload.clone()));
        payload
    }

    fn push_live_preview(&mut self, view: &str, ctx: &Invocation) -> Result<(), Error> {
        let (path, doc_name, doc_text) = self.resolve_markdown_source(ctx, None, None)?;
        let preview_json = self.build_cached_preview(
            ctx,
            path.as_deref(),
            &doc_name,
            &doc_text,
        );
        let _ = host::post_view_message(view, &preview_json);
        Ok(())
    }

    fn paths_match(a: &str, b: &str) -> bool {
        a == b || a.ends_with(&format!("/{b}")) || b.ends_with(&format!("/{a}"))
    }

    fn is_sync_scroll_enabled(&mut self) -> bool {
        if let Some(v) = self.sync_scroll {
            return v;
        }
        let stored = host::storage::get("sync_scroll")
            .ok()
            .flatten()
            .and_then(|s| match s.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            });
        let resolved = stored
            .or_else(|| host::setting_bool("syncScroll"))
            .unwrap_or(true);
        self.sync_scroll = Some(resolved);
        resolved
    }

    fn set_sync_scroll_state(&mut self, enabled: bool) {
        self.sync_scroll = Some(enabled);
        let _ = host::storage::set("sync_scroll", if enabled { "true" } else { "false" });
        let msg = format!(r#"{{"kind":"sync_scroll_state","enabled":{enabled}}}"#);
        let _ = host::post_view_message("markdawn-studio", &msg);
        let _ = host::post_view_message("markdawn-preview", &msg);
    }

    fn post_editor_scroll(&self, line: u32, settled: bool) {
        let msg = format!(r#"{{"kind":"editor_scroll","line":{line},"settled":{settled}}}"#);
        let _ = host::post_view_message("markdawn-studio", &msg);
        let _ = host::post_view_message("markdawn-preview", &msg);
    }

    fn current_caret_line_for_view(&mut self, ctx: &Invocation) -> Option<u32> {
        if let Some(ed) = ctx.editor()
            && Self::is_markdown_path(&ed.path())
            && let Ok(sels) = ed.selections()
            && let Some(first) = sels.first()
        {
            let line = first.start.line;
            self.last_caret_line = Some((ed.path(), line));
            return Some(line);
        }
        if let Some((ref cpath, line)) = self.last_caret_line {
            let active_matches = self
                .active_doc
                .as_ref()
                .and_then(|(p, _, _)| p.as_deref())
                .is_none_or(|p| Self::paths_match(p, cpath));
            if active_matches {
                return Some(line);
            }
        }
        None
    }

    fn reveal_editor_line(&self, ctx: &Invocation, line: u32) {
        let Some(ed) = ctx.editor() else {
            return;
        };
        let ed_path = ed.path();
        if !Self::is_markdown_path(&ed_path) {
            return;
        }
        if let Some((Some(ref ap), _, _)) = self.active_doc
            && !Self::paths_match(ap, &ed_path)
        {
            return;
        }
        let Ok(doc) = ed.document() else {
            return;
        };
        let max_line = doc.text.bytes().filter(|&b| b == b'\n').count() as u32;
        let target = line.min(max_line);
        let pos = Position::new(target, 0);
        let _ = ed.reveal(Range::new(pos, pos));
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

impl DiagnosticsProvider for Markdawn {
    fn diagnostics(&mut self, doc: &EdDoc) -> Vec<Diagnostic> {
        if let Some((ref cp, cv, ref diags)) = self.cached_diags
            && *cp == doc.path
            && cv == doc.version
        {
            return diags.clone();
        }
        let name = doc
            .path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("document.md")
            .to_string();
        self.active_doc = Some((Some(doc.path.clone()), name, doc.text.clone()));
        self.active_doc_version = Some(doc.version);
        let diags = lint_bridge::build_diagnostics(doc, self.project_files.as_deref());
        self.cached_diags = Some((doc.path.clone(), doc.version, diags.clone()));
        diags
    }
}

impl Providers for Markdawn {
    fn completion_list(&mut self, doc: &EdDoc, at: Position, _trigger: Option<&str>) -> CompletionList {
        lint_bridge::build_completions(doc, at, self.project_files.as_deref())
    }

    fn code_actions(&mut self, doc: &EdDoc, selection: Range) -> Vec<CodeAction> {
        lint_bridge::build_code_actions(doc, selection, self.project_files.as_deref())
    }
}

impl LanguageFeatures for Markdawn {
    fn format(
        &mut self,
        doc: &EdDoc,
        _range: Option<Range>,
        options: FormatOptions,
    ) -> Result<Vec<TextEdit>, Error> {
        Ok(lint_bridge::build_format_edits(doc, options))
    }

    fn document_links(&mut self, doc: &EdDoc) -> Vec<DocumentLink> {
        lint_bridge::build_document_links(doc)
    }

    fn folding(&mut self, doc: &EdDoc) -> Vec<FoldRange> {
        lint_bridge::build_folding(doc)
    }

    fn document_symbols(&mut self, doc: &EdDoc) -> Vec<DocumentSymbol> {
        lint_bridge::build_document_symbols(doc)
    }
}

fn apply_utf16_changes(text: &mut String, changes: &[DocumentTextChange]) -> bool {
    let mut byte_edits: Vec<(usize, usize, &str)> = Vec::with_capacity(changes.len());
    for c in changes {
        let Some(start) = utf16_offset_to_byte(text, c.from) else {
            return false;
        };
        let Some(end) = utf16_offset_to_byte(text, c.to) else {
            return false;
        };
        if start > end {
            return false;
        }
        byte_edits.push((start, end, c.insert.as_str()));
    }
    byte_edits.sort_by(|a, b| b.0.cmp(&a.0));
    for (start, end, insert) in byte_edits {
        text.replace_range(start..end, insert);
    }
    true
}

fn parse_caret_moved_payload(raw: &str) -> Option<(String, u32, bool)> {
    let map = parse_json_flat_object(raw)?;
    let path = map.get("path")?.clone();
    let line = map.get("line")?.parse::<u32>().ok()?;
    let settled = map.get("settled").is_some_and(|v| v == "true");
    Some((path, line, settled))
}

fn utf16_offset_to_byte(text: &str, target_units: u32) -> Option<usize> {
    let mut units = 0u32;
    for (byte_idx, ch) in text.char_indices() {
        if units == target_units {
            return Some(byte_idx);
        }
        let w = ch.len_utf16() as u32;
        if units + w > target_units {
            return None;
        }
        units += w;
    }
    (units == target_units).then_some(text.len())
}

register_plugin!(
    Markdawn,
    views,
    diagnostics,
    providers,
    completion_list,
    language_features
);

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
    fn smoke_docx_command_and_webview_export() {
        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor(
            "/project/WORD.md",
            "markdown",
            "# Word Spec\n\nMath $a^2 + b^2 = c^2$ and **bold**.",
            &[],
        );

        let mut plugin = Markdawn::default();
        plugin
            .run_command("export.docx", &host.invocation(), None)
            .unwrap();

        let notes = host.notifications();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].body.contains("Generated DOCX"));
        let pending = plugin.pending_export_json.as_deref().unwrap();
        assert!(pending.contains("WORD.docx") && pending.contains("base64"));

        let raw = r##"{"kind":"export","format":"docx","name":"WORD.md","text":"# Docx\n\n- item 1","overrides":{"preset":"academic-serif"}}"##;
        plugin
            .handle("markdawn-studio", ViewEvent::Message(raw.into()), &host.invocation())
            .unwrap();
        assert_eq!(host.notifications().len(), 2);
        assert!(host.notifications()[1].body.contains("Generated DOCX"));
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

    #[test]
    fn live_sync_updates_active_doc_on_focus_event() {
        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor("/project/NOTES.md", "markdown", "# Live Notes\n\nUpdated", &[]);

        let mut plugin = Markdawn::default();
        plugin.handle_events(
            &[Event::EditorFocused(Some("/project/NOTES.md".into()))],
            &host.invocation(),
        );

        let cached = plugin.active_doc.as_ref().unwrap();
        assert_eq!(cached.1, "NOTES.md");
        assert!(cached.2.contains("Updated"));
    }

    #[test]
    fn applies_utf16_document_changed_delta_and_runs_providers() {
        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor("/project/DOC.md", "markdown", "# Hello", &[]);

        let mut plugin = Markdawn::default();
        plugin.active_doc = Some((
            Some("DOC.md".into()),
            "DOC.md".into(),
            "# Hello".into(),
        ));
        plugin.active_doc_version = Some(1);

        let dc = DocumentChanged {
            path: "DOC.md".into(),
            project: None,
            base_version: 1,
            version: 2,
            changes: vec![DocumentTextChange {
                from: 7,
                to: 7,
                insert: " World\n\nSee [x](#missing).".into(),
            }],
        };
        plugin.handle_events(&[Event::DocumentChanged(dc)], &host.invocation());
        let cached = plugin.active_doc.as_ref().unwrap();
        assert!(cached.2.contains("# Hello World"));
        assert_eq!(plugin.active_doc_version, Some(2));

        let ed_doc = EdDoc {
            path: "/project/DOC.md".into(),
            language: "markdown".into(),
            version: 2,
            text: cached.2.clone(),
        };
        let diags = plugin.diagnostics(&ed_doc);
        assert!(diags.iter().any(|d| d.code.as_deref() == Some("broken-anchor")));

        let comp = plugin.completion_list(&EdDoc {
            path: "/project/DOC.md".into(),
            language: "markdown".into(),
            version: 2,
            text: "# Hello World\n\nSee [link](#".into(),
        }, Position::new(2, 12), Some("#"));
        assert!(comp.items.iter().any(|i| i.label == "#hello-world"));
    }

    fn apply_editor_edits(src: &str, edits: &[TextEdit]) -> String {
        let mut out = src.to_string();
        let mut byte_edits: Vec<(usize, usize, &str)> = edits
            .iter()
            .map(|e| {
                let s = openidea_plugin::text::offset(&out, e.range.start).unwrap();
                let end = openidea_plugin::text::offset(&out, e.range.end).unwrap();
                (s, end, e.text.as_str())
            })
            .collect();
        byte_edits.sort_by(|a, b| b.0.cmp(&a.0));
        for (s, e, t) in byte_edits {
            out.replace_range(s..e, t);
        }
        out
    }

    #[test]
    fn format_provider_preserves_indented_and_fenced_code_while_formatting_tables() {
        let host = openidea_plugin::mock::MockHost::install();
        let mut plugin = Markdawn::default();
        let fmt_opts = FormatOptions {
            tab_size: 4,
            insert_spaces: true,
        };

        // 1. Control: ordinary GFM table is formatted cleanly
        let table_src = "| A | B |\n|---|---|\n| x | y |\n";
        host.open_editor("/project/table.md", "markdown", table_src, &[]);
        let doc = host.invocation().editor().unwrap().document().unwrap();
        let table_edits = plugin
            .format(
                &EdDoc {
                    path: "/project/table.md".into(),
                    language: "markdown".into(),
                    version: doc.version,
                    text: doc.text.clone(),
                },
                None,
                fmt_opts.clone(),
            )
            .unwrap();
        assert_eq!(table_edits.len(), 1);
        assert_eq!(
            apply_editor_edits(&doc.text, &table_edits),
            "| A   | B   |\n| --- | --- |\n| x   | y   |\n"
        );

        // 2. Control: fenced code block looking like a table is preserved verbatim
        let fenced_src = "```markdown\n| A | B |\n|---|---|\n| x | y | KEEP_ME |\n```\n";
        host.open_editor("/project/fenced.md", "markdown", fenced_src, &[]);
        let doc = host.invocation().editor().unwrap().document().unwrap();
        let fenced_edits = plugin
            .format(
                &EdDoc {
                    path: "/project/fenced.md".into(),
                    language: "markdown".into(),
                    version: doc.version,
                    text: doc.text.clone(),
                },
                None,
                fmt_opts.clone(),
            )
            .unwrap();
        assert!(fenced_edits.is_empty());
        assert_eq!(apply_editor_edits(&doc.text, &fenced_edits), fenced_src);

        // 3. Regression: 4-space indented code block looking like a table preserves indentation and KEEP_ME
        let indented_src = "    | A | B |\n    |---|---|\n    | x | y | KEEP_ME |\n";
        host.open_editor("/project/indented.md", "markdown", indented_src, &[]);
        let doc = host.invocation().editor().unwrap().document().unwrap();
        let indented_edits = plugin
            .format(
                &EdDoc {
                    path: "/project/indented.md".into(),
                    language: "markdown".into(),
                    version: doc.version,
                    text: doc.text.clone(),
                },
                None,
                fmt_opts.clone(),
            )
            .unwrap();
        assert!(indented_edits.is_empty());
        assert_eq!(apply_editor_edits(&doc.text, &indented_edits), indented_src);

        // 4. Mixed document: formats the ordinary table while preserving the indented code block verbatim
        let mixed_src = concat!(
            "    | A | B |\n",
            "    |---|---|\n",
            "    | x | y | KEEP_ME |\n\n",
            "| Col1 | Col2 |\n",
            "|---|---|\n",
            "| a | b |\n",
        );
        host.open_editor("/project/mixed.md", "markdown", mixed_src, &[]);
        let doc = host.invocation().editor().unwrap().document().unwrap();
        let mixed_edits = plugin
            .format(
                &EdDoc {
                    path: "/project/mixed.md".into(),
                    language: "markdown".into(),
                    version: doc.version,
                    text: doc.text.clone(),
                },
                None,
                fmt_opts,
            )
            .unwrap();
        assert_eq!(mixed_edits.len(), 1);
        let after = apply_editor_edits(&doc.text, &mixed_edits);
        assert!(after.contains("    | A | B |\n    |---|---|\n    | x | y | KEEP_ME |\n"));
        assert!(after.contains("| Col1 | Col2 |\n| ---- | ---- |\n| a    | b    |\n"));
    }

    #[test]
    fn scroll_sync_handles_caret_moved_toggle_and_editor_reveal() {
        let host = openidea_plugin::mock::MockHost::install();
        host.open_editor(
            "/project/GUIDE.md",
            "markdown",
            "# L0\nL1\nL2\nL3\nL4\nL5\nL6\nL7\nL8\nL9",
            &[],
        );

        let mut plugin = Markdawn::default();
        plugin.activate(&openidea_plugin::Context::default()).unwrap();
        plugin
            .handle(
                "markdawn-studio",
                ViewEvent::Message(r##"{"kind":"ready","skipPreview":false,"overrides":{}}"##.into()),
                &host.invocation(),
            )
            .unwrap();
        let studio_msgs = || {
            host.view_messages()
                .into_iter()
                .filter(|(v, _)| v == "markdawn-studio")
                .map(|(_, m)| m)
                .collect::<Vec<_>>()
        };
        let msgs = studio_msgs();
        assert!(msgs.iter().any(|m| m.contains(r#""kind":"sync_scroll_state","enabled":true"#)));
        assert!(msgs.iter().any(|m| m.contains(r#""lineCount":10"#)));

        // 1. Editor caret moved -> posts editor_scroll to views
        plugin.handle_events(
            &[Event::Other {
                kind: "caret-moved".into(),
                data: r##"{"path":"/project/GUIDE.md","line":5,"col":0,"settled":true}"##.into(),
            }],
            &host.invocation(),
        );
        let msgs = studio_msgs();
        assert!(msgs.iter().any(|m| m.contains(r#""kind":"editor_scroll","line":5,"settled":true"#)));

        // 2. Preview scrolled -> reveals line in editor (clamped safely) without moving caret
        plugin
            .handle(
                "markdawn-studio",
                ViewEvent::Message(r##"{"kind":"scroll_editor","line":7}"##.into()),
                &host.invocation(),
            )
            .unwrap();
        plugin
            .handle(
                "markdawn-studio",
                ViewEvent::Message(r##"{"kind":"scroll_editor","line":999}"##.into()),
                &host.invocation(),
            )
            .unwrap();
        let revealed = host.revealed_ranges();
        assert_eq!(revealed.len(), 2);
        assert_eq!(revealed[0], Range::new(Position::new(7, 0), Position::new(7, 0)));
        assert_eq!(revealed[1], Range::new(Position::new(9, 0), Position::new(9, 0)));

        // 3. Disabling sync scroll persists and suppresses both directions
        plugin
            .handle(
                "markdawn-studio",
                ViewEvent::Message(r##"{"kind":"set_sync_scroll","enabled":false}"##.into()),
                &host.invocation(),
            )
            .unwrap();
        assert_eq!(host::storage::get("sync_scroll").unwrap().as_deref(), Some("false"));
        let before_count = studio_msgs().len();
        plugin.handle_events(
            &[Event::Other {
                kind: "caret-moved".into(),
                data: r##"{"path":"/project/GUIDE.md","line":2,"col":0,"settled":true}"##.into(),
            }],
            &host.invocation(),
        );
        assert_eq!(studio_msgs().len(), before_count);
        plugin
            .handle(
                "markdawn-studio",
                ViewEvent::Message(r##"{"kind":"scroll_editor","line":1}"##.into()),
                &host.invocation(),
            )
            .unwrap();
        assert_eq!(host.revealed_ranges().len(), 2);
    }
}
