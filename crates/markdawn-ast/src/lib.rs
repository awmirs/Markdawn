pub mod frontmatter;
pub mod inline;
pub mod parser;
pub mod span;

pub use frontmatter::{FrontMatter, FrontMatterKind};
pub use inline::{Inline, LinkDef, plain_text};
pub use parser::{
    Alignment, Block, BlockKind, CalloutKind, Document, FootnoteDef, HeadingEntry, ListItem,
    parse_document as parse, slugify,
};
pub use span::{LineIndex, Span};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_front_matter_and_unique_heading_slugs() {
        let md = "---\ntitle: Spec\ntoc: true\npage_size: A4\n---\n\n# Intro\n\n## Intro\n";
        let doc = parse(md);
        let fm = doc.front_matter.as_ref().unwrap();
        assert_eq!(fm.title.as_deref(), Some("Spec"));
        assert_eq!(fm.toc, Some(true));
        assert_eq!(fm.page_size.as_deref(), Some("A4"));

        assert_eq!(doc.headings.len(), 2);
        assert_eq!(doc.headings[0].slug, "intro");
        assert_eq!(doc.headings[1].slug, "intro-1");
        assert_eq!(doc.line_index.line_of(doc.headings[0].span.start), 7);
    }

    #[test]
    fn parses_gfm_table_escaped_pipes_and_alignment() {
        let md = "| Col A | `x | y` | Esc \\| Pipe |\n| :--- | :---: | ---: |\n| 1 | 2 | 3 |\n";
        let doc = parse(md);
        assert_eq!(doc.blocks.len(), 1);
        match &doc.blocks[0].kind {
            BlockKind::Table {
                alignments,
                header,
                rows,
            } => {
                assert_eq!(
                    alignments,
                    &vec![Alignment::Left, Alignment::Center, Alignment::Right]
                );
                assert_eq!(header.len(), 3);
                assert_eq!(plain_text(&header[1]), "x | y");
                assert_eq!(plain_text(&header[2]), "Esc | Pipe");
                assert_eq!(rows.len(), 1);
            }
            other => panic!("expected table, got {other:?}"),
        }
    }

    #[test]
    fn parses_math_callouts_footnotes_and_currency() {
        let md = concat!(
            "> [!WARNING] Offline\n",
            "> Cost is $5 and $10, while $E = mc^2$ works[^1].\n\n",
            "$$\n\\int_0^1 x\\,dx = \\frac{1}{2}\n$$\n\n",
            "[^1]: Pure Rust footnote.\n"
        );
        let doc = parse(md);
        assert_eq!(doc.footnotes.len(), 1);
        assert_eq!(doc.footnotes[0].id, "1");

        match &doc.blocks[0].kind {
            BlockKind::Callout {
                kind,
                title,
                blocks,
            } => {
                assert_eq!(*kind, CalloutKind::Warning);
                assert_eq!(title.as_deref(), Some("Offline"));
                match &blocks[0].kind {
                    BlockKind::Paragraph(inlines) => {
                        assert!(inlines.iter().any(|n| matches!(n, Inline::Math(m) if m == "E = mc^2")));
                        assert!(inlines.iter().any(|n| matches!(n, Inline::FootnoteRef(id) if id == "1")));
                        assert!(plain_text(inlines).contains("$5 and $10"));
                    }
                    other => panic!("expected paragraph, got {other:?}"),
                }
            }
            other => panic!("expected callout, got {other:?}"),
        }

        assert!(matches!(&doc.blocks[1].kind, BlockKind::MathBlock(_)));
    }

    #[test]
    fn parses_task_lists_and_utf8_safety() {
        let md = "- [x] Größe prüfen 🚀\n- [ ] Export *PDF* & ~~draft~~\n";
        let doc = parse(md);
        match &doc.blocks[0].kind {
            BlockKind::List { items, tight, .. } => {
                assert!(*tight);
                assert_eq!(items.len(), 2);
                assert_eq!(items[0].checked, Some(true));
                assert_eq!(items[1].checked, Some(false));
            }
            other => panic!("expected list, got {other:?}"),
        }
    }
}
