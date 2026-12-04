use markdawn_ast::parse;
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
            "export.html" | "export.pdf" | "export.png" | "export.jpg" => {
                let editor = ctx.editor().ok_or("no active Markdown editor")?;
                let doc = editor.document()?;
                let parsed = parse(&doc.text);
                host::notify(
                    NotificationLevel::Info,
                    "Markdawn",
                    &format!(
                        "Prepared {id} ({} bytes, {} blocks)",
                        doc.text.len(),
                        parsed.blocks.len()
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
        assert!(notes[0].body.contains("export.html"));
        assert!(notes[0].body.contains("1 blocks"));
    }
}
