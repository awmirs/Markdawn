pub mod formatter;
pub mod linter;
pub mod tools;

pub use formatter::{FormatOptions, format_markdown};
pub use linter::{LintCode, LintIssue, LintSeverity, lint_markdown};
pub use tools::{csv_to_markdown_table, insert_empty_table, render_toc_markdown, upsert_toc};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_tables_headings_and_preserves_code() {
        let raw = "#   Title  ###\n\n\n\n| Name | Score |\n|:---|---:|\n| Alice | 9 |\n\n```rust\nlet x   =   1;\n\n\n```\n";
        let formatted = format_markdown(raw, &FormatOptions::default());
        assert!(formatted.contains("# Title\n\n| Name  | Score |"));
        assert!(formatted.contains("| :---- | ----: |"));
        assert!(formatted.contains("| Alice |     9 |"));
        assert!(formatted.contains("let x   =   1;\n\n\n```"));
    }

    #[test]
    fn detects_broken_anchors_files_alt_and_footnotes() {
        let md = "# Overview\n\nSee [Intro](#overvew) and [Doc](missing.md) and ![](img.png)[^missing].\n";
        let files = vec!["docs/guide.md".into(), "img.png".into()];
        let issues = lint_markdown(md, Some(&files));

        assert!(issues.iter().any(|i| {
            i.code == LintCode::BrokenAnchor && i.suggestion.as_deref() == Some("#overview")
        }));
        assert!(issues.iter().any(|i| i.code == LintCode::BrokenRelativeLink));
        assert!(issues.iter().any(|i| i.code == LintCode::MissingImageAlt));
        assert!(issues.iter().any(|i| i.code == LintCode::UndefinedFootnote));
    }

    #[test]
    fn upserts_toc_and_converts_csv() {
        let md = "# Guide\n\n## Setup\n\n### Fonts\n";
        let with_toc = upsert_toc(md, 3);
        assert!(with_toc.contains("<!-- TOC -->\n- [Guide](#guide)\n  - [Setup](#setup)\n    - [Fonts](#fonts)\n<!-- /TOC -->"));

        let updated = upsert_toc(&format!("{with_toc}\n## Export\n"), 3);
        assert!(updated.contains("- [Export](#export)"));

        let tbl = csv_to_markdown_table("Item,Notes\n\"Widget, A\",ok\n").unwrap();
        assert!(tbl.contains("| Item      | Notes |"));
        assert!(tbl.contains("| Widget, A | ok    |"));
    }

    #[test]
    fn preserves_indented_code_blocks_and_overwide_rows() {
        let indented = "    | A | B |\n    |---|---|\n    | x | y | KEEP_ME |\n";
        assert_eq!(format_markdown(indented, &FormatOptions::default()), indented);

        let nested = "- item\n\n      | A | B |\n      |---|---|\n      | x | y | KEEP_ME |\n";
        assert_eq!(format_markdown(nested, &FormatOptions::default()), nested);

        let overwide = "| A | B |\n|---|---|\n| 1 | 2 | DO_NOT_DROP |\n";
        assert!(format_markdown(overwide, &FormatOptions::default()).contains("DO_NOT_DROP"));
    }
}
