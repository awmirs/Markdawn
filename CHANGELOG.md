# Changelog

All notable changes to **Markdawn** are documented in this file.

## [0.2.1] - 2026-12-13

- **DOCX List Headings Fix:** Preserve numbered/bulleted list markers (`w:numPr`) when a list item starts with a heading or other non-paragraph block while keeping heading styles.

## [0.2.0] - 2026-12-13

- **Word (`.docx`) Export:** Export editable Word documents with headings, tables, math equations, diagrams, headers/footers, and watermarks.
- **Offline Mermaid & SVG Diagrams:** Render Mermaid diagrams (flowchart, sequence, class, state, ER, pie, gantt, mindmap, gitGraph) and SVGs across Preview and all exports, with live diagram style controls and syntax diagnostics.
- **Sync Scroll (Beta):** Keep the live preview and editor scrolled together via the Studio toolbar toggle.
- **Cleaner Studio UI:** Grouped toolbar icon buttons, a 5-tab Style panel (`Page`, `Text`, `Diagrams`, `Headers`, `Export & CSS`), input placeholders and tooltips, dark/light theme readability fixes, and `.mdstyle.toml` diagram spacing/escaping fixes.

## [0.1.1] - 2026-12-06
- Preserved 4-space indented code blocks verbatim during Markdown formatting while formatting ordinary GFM tables.

## [0.1.0] - 2026-12-06
- Initial public release with live preview, layered styling, HTML/PDF/PNG/JPG export, diagnostics, completions, formatting, and code actions.
