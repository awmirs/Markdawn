# Markdawn

A self-contained Markdown authoring, live preview, and multi-format publishing studio for **OpenIDEA**, built in Rust as a sandboxed WebAssembly (`wasm32-wasip2`) plugin.

Markdawn runs completely locally with **no external tools** (no headless browser, Pandoc, Node.js, or network calls required).

---

## Features

### Multi-Format Export (`PDF`, `DOCX`, `PNG`, `JPG`, `HTML`)
* **PDF 1.7**: Vector layout with embedded Unicode TrueType fonts (`DejaVu Sans` / `DejaVu Sans Mono`, or custom `.ttf` fonts), clickable external URLs and internal `#anchor` links, PDF sidebar bookmarks (`/Outlines`), repeating table headers across page breaks, running headers/footers, watermarks, and automatic Table of Contents with page numbers.
* **Word (`.docx`)**: Native editable OOXML documents featuring Heading 1–6 outline styles, dynamic TOC fields, nested ordered/unordered/task lists, styled tables with repeating headers, syntax-highlighted code blocks, callouts, native OMML equations (`$...$` / `$$...$$`), dual-blip SVG + high-DPI PNG Mermaid diagrams and SVGs, embedded images, footnotes, running headers/footers with `PAGE`/`NUMPAGES`, watermarks, and dark-theme page backgrounds.
* **PNG & JPG**: Anti-aliased software rasterizer (`72–600 DPI`, configurable JPEG quality) supporting single-page export, continuous vertical PNG strip, or multi-page `.zip` archives.
* **Standalone HTML5**: Self-contained single-file HTML with embedded theme CSS, `@page` print layout, syntax-highlighted code blocks, LaTeX-style math formatting, and Base64-inlined local images.

### Offline SVG & Mermaid Diagrams
* **Pure-Rust Vector & Diagram Engine**: Renders inline `<svg>`, SVG data URIs, external `.svg` files, and 9 Mermaid diagram types (**Flowchart**, **Sequence**, **Class**, **State**, **ER**, **Pie**, **Gantt**, **Mindmap**, and **GitGraph**) consistently across Preview, HTML, PDF, DOCX, PNG, and JPG.
* **Live Diagram Styling & `%%{init}%%`**: Customize diagram `Theme`, `Look`, `Curve`, `Spacing`, and `Background` in the Studio panel, `.mdstyle.toml`, front-matter, or per-diagram Mermaid `%%{init}%%` directives, with live Mermaid syntax diagnostics.

### Live Styled Preview & Custom Styling
* **Built-in Presets**: `github-light`, `github-dark`, `academic-serif`, `technical-spec`, `editorial`, and `minimal`.
* **Studio Tool Window & Split Custom Editor**: Organized toolbar with bidirectional **Sync Scroll (beta)** and a 5-tab Style drawer (`Page`, `Text`, `Diagrams`, `Headers`, `Export & CSS`) for paper sizes (`A4`, `Letter`, `Legal`, `A5`, `B5`), orientation, margins, typography, diagram options, headers/footers, watermarks, raster DPI/quality, and custom CSS.
* **Layered Configuration**: Global/project OpenIDEA Settings (`Settings › Markdawn`) → project-local `.mdstyle.toml` / `.mdstyle.css` → document YAML/TOML front-matter → live Studio overrides.
* **Custom Fonts**: Load any `.ttf` font directly in the Studio Typography tab or configure `[fonts]` inside `.mdstyle.toml`.

### Authoring & Linting
* **Live Diagnostics**: Flags broken `#heading-slug` anchors (with closest-match suggestions), broken relative file/image links, missing image `alt` text, duplicate heading slugs, undefined/unused footnotes, and unaligned GFM tables.
* **Quick Fixes & Intentions (`Alt+Enter`)**: Fix broken anchors, align tables, format the document, or insert/update `<!-- TOC -->`.
* **Formatter (`Format Document`)**: Aligns GFM tables, normalizes headings, collapses excess blank lines, and leaves fenced code and `$$...$$` math blocks untouched.
* **Completions & Navigation**: Autocompletes `#anchors` after `](#`, project files/images after `](` / `![](`, callout blocks after `> [!`, and `:emoji:` shortcodes, alongside section/code folding, outline symbols, and clickable links.

---

## Project Styling (`.mdstyle.toml`)

Place an optional `.mdstyle.toml` in your project root (or alongside a document):

```toml
preset = "technical-spec"

[page]
size = "A4"
orientation = "portrait"
margins = "20mm 18mm"

[typography]
font_size = "11pt"
line_height = 1.6
toc = true
number_headings = true
code_line_numbers = true

[header]
left = "{title}"
right = "{date}"

[footer]
left = "{author}"
right = "Page {page} of {pages}"

[export]
dpi = 150
jpg_quality = 90
watermark = ""

[diagram]
theme = "auto"
look = "modern"
curve = "smooth"
spacing = "normal"
transparent_bg = false

[fonts]
regular = "fonts/CustomSans.ttf"
mono = "fonts/CustomMono.ttf"
```

Document front-matter keys (`title`, `author`, `date`, `style`, `page_size`, `margin`, `toc`, `number_headings`, `header`, `footer`, `css`, `diagram_theme`, `diagram_look`, `diagram_curve`, `diagram_font_size`) override `.mdstyle.toml` per file.

---

## Permissions

Markdawn requests **only Low-risk capabilities**:

| Capability | Purpose |
| :--- | :--- |
| `project.read` | Read `.mdstyle.toml`/`.mdstyle.css`, local images, custom `.ttf` fonts, and project file paths for link validation and completion. |
| `editor.read` | Read the active Markdown document text for live preview, exports, diagnostics, formatting, and completions. |
| `storage` | Persist plugin state cleanly across idle reclaim. |
| `events` | Observe document edits, focused editors, file tree updates, and settings changes for live preview sync. |

All exports are saved via OpenIDEA's native Save dialog (`saveFile`) with zero filesystem write grants or network access.

---

## Building from Source

```sh
rustup target add wasm32-wasip2
cargo test --workspace
openidea-plugin build
```

## License

Licensed under the **Apache License 2.0** (see [`LICENSE`](LICENSE)).
Bundled fallback fonts in `assets/fonts/` (`DejaVu Sans` and `DejaVu Sans Mono`) are distributed under the Bitstream Vera / DejaVu Fonts License (see [`assets/fonts/NOTICE.txt`](assets/fonts/NOTICE.txt)).
