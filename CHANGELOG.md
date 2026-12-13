# Changelog

All notable changes to **Markdawn** are documented in this file.

## [0.2.0] - 2026-12-13

### Added
- **Native Word (`.docx`) Export:** Added `markdawn-docx` crate with full OOXML packaging, Heading 1–6 outline styles, dynamic TOC fields, native OMML math equations (`$...$` / `$$...$$`), dual-blip SVG + high-DPI PNG Mermaid diagrams and SVGs, repeating-header tables, callouts, syntax-highlighted code blocks, footnotes, running headers/footers (`PAGE`/`NUMPAGES`), watermarks, and dark-theme page backgrounds. Wired `Markdawn: Export as Word (.docx)` command, context/tools menus, and Studio format selector.
- **Offline SVG & Mermaid Diagram Engine:** Added pure-Rust `markdawn-svg` and `markdawn-diagram` crates supporting inline/data-URI/external SVGs and 9 Mermaid diagram types (`flowchart`, `sequenceDiagram`, `classDiagram`, `stateDiagram-v2`, `erDiagram`, `pie`, `gantt`, `mindmap`, `gitGraph`) across Preview, HTML, PDF, DOCX, PNG, and JPG.
- **Diagram Styling & Diagnostics:** Added cascading `DiagramStyle` controls (`Theme`, `Look`, `Curve`, `Spacing`, `Background`), `%%{init}%%` directive overrides, Mermaid syntax diagnostics (`mermaid-syntax`), and lazy HiDPI `<canvas>` diagram caching.
- **Bidirectional Scroll Sync (Beta):** Added source line anchors to HTML preview blocks and a `Sync Scroll` toggle (`syncScroll` setting persisted across sessions) for preview ↔ editor scrolling.

### Changed
- **Neatified Studio UI:** Grouped toolbar actions into document sync, theme/style, and export clusters with SVG icon buttons, active states, input placeholders, descriptive tooltips, and a 5-tab Style drawer (`Page`, `Text`, `Diagrams`, `Headers`, `Export & CSS`).
- **IDE Theme Isolation:** Scoped Studio UI colors to `--openidea-*` CSS variables so labels, dropdowns, tabs, and toggle pills remain legible regardless of light/dark preview preset mismatch.

### Fixed
- **`.mdstyle.toml` Round-Trip:** Added `[diagram] spacing` serialization/parsing and proper TOML string escaping/unescaping for special characters and quotes.

## [0.1.1] - 2026-12-06
- Preserved 4-space indented code blocks verbatim during Markdown formatting while formatting ordinary GFM tables.

## [0.1.0] - 2026-12-06
- Initial public release with live preview, layered styling, HTML/PDF/PNG/JPG export, diagnostics, completions, formatting, and code actions.
