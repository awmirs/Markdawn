#![forbid(unsafe_code)]

pub mod canvas;
pub mod class_diagram;
pub mod config;
pub mod er_diagram;
pub mod flowchart;
pub mod gantt;
pub mod gitgraph;
pub mod mindmap;
pub mod pie;
pub mod sequence;
pub mod state_diagram;
pub mod sugiyama;

use markdawn_font::{FontRole, FontSet};
use markdawn_style::{DocumentStyle, Rgba};
use markdawn_svg::{
    FillRule, LineCap, LineJoin, TextAnchor, VectorScene, path::rect_to_path,
};

use crate::canvas::{DiagramScene, SceneItem, escape_xml};
use crate::config::extract_config_and_body;

#[derive(Debug, Clone)]
pub struct DiagramError {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagramKind {
    Flowchart,
    Sequence,
    Class,
    State,
    Er,
    Pie,
    Gantt,
    Mindmap,
    GitGraph,
}

pub fn is_diagram_fence(info: Option<&str>) -> bool {
    let Some(lang) = info
        .and_then(|s| s.split_whitespace().next())
        .map(|s| s.to_ascii_lowercase())
    else {
        return false;
    };
    matches!(lang.as_str(), "mermaid" | "mmd")
}

pub fn render_mermaid(
    src: &str,
    style: &DocumentStyle,
    fonts: &FontSet,
) -> Result<DiagramScene, DiagramError> {
    let (body, line_offset, cfg) = extract_config_and_body(src, style);
    let kind = detect_kind(body).ok_or_else(|| DiagramError {
        line: line_offset + 1,
        message: "Unrecognized or unsupported Mermaid diagram type".to_string(),
    })?;

    match kind {
        DiagramKind::Flowchart => flowchart::render_flowchart(body, &cfg, fonts),
        DiagramKind::Sequence => sequence::render_sequence(body, &cfg, fonts),
        DiagramKind::Class => class_diagram::render_class_diagram(body, &cfg, fonts),
        DiagramKind::State => state_diagram::render_state_diagram(body, &cfg, fonts),
        DiagramKind::Er => er_diagram::render_er_diagram(body, &cfg, fonts),
        DiagramKind::Pie => pie::render_pie(body, &cfg, fonts),
        DiagramKind::Gantt => gantt::render_gantt(body, &cfg, fonts),
        DiagramKind::Mindmap => mindmap::render_mindmap(body, &cfg, fonts),
        DiagramKind::GitGraph => gitgraph::render_gitgraph(body, &cfg, fonts),
    }
    .map_err(|msg| DiagramError {
        line: line_offset + 1,
        message: msg,
    })
}

pub fn validate_mermaid(src: &str) -> Option<DiagramError> {
    let style = DocumentStyle::default();
    let fonts = FontSet::standard_sans();
    render_mermaid(src, &style, &fonts).err()
}

pub fn render_mermaid_svg(src: &str, style: &DocumentStyle, fonts: &FontSet) -> String {
    match render_mermaid(src, style, fonts) {
        Ok(scene) => scene.to_svg_string(&style.body_font),
        Err(err) => render_error_svg(&err, style),
    }
}

/// Renders SVG markup without embedded `<style>` font rules (when host HTML stylesheet already provides `.md-diagram svg text`).
pub fn render_mermaid_svg_inline(src: &str, style: &DocumentStyle, fonts: &FontSet) -> String {
    match render_mermaid(src, style, fonts) {
        Ok(scene) => scene.to_svg_string(""),
        Err(err) => render_error_svg(&err, style),
    }
}

pub fn render_mermaid_vector(
    src: &str,
    style: &DocumentStyle,
    fonts: &FontSet,
) -> (f32, f32, DiagramScene) {
    match render_mermaid(src, style, fonts) {
        Ok(scene) => (scene.width, scene.height, scene),
        Err(err) => {
            let scene = render_error_scene(&err, style, fonts);
            (scene.width, scene.height, scene)
        }
    }
}

pub fn scene_to_vector(
    scene: &DiagramScene,
    dst_x: f32,
    dst_y: f32,
    dst_w: f32,
    dst_h: f32,
    fonts: &FontSet,
) -> VectorScene {
    scene.to_vector_scene(dst_x, dst_y, dst_w, dst_h, fonts)
}

fn detect_kind(body: &str) -> Option<DiagramKind> {
    for raw in body.lines() {
        let line = flowchart::strip_mermaid_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let first = lower.split_whitespace().next().unwrap_or("");
        return match first {
            "flowchart" | "graph" | "flowchart-v2" => Some(DiagramKind::Flowchart),
            "sequencediagram" => Some(DiagramKind::Sequence),
            "classdiagram" | "classdiagram-v2" => Some(DiagramKind::Class),
            "statediagram" | "statediagram-v2" => Some(DiagramKind::State),
            "erdiagram" => Some(DiagramKind::Er),
            "pie" => Some(DiagramKind::Pie),
            "gantt" => Some(DiagramKind::Gantt),
            "mindmap" => Some(DiagramKind::Mindmap),
            "gitgraph" => Some(DiagramKind::GitGraph),
            _ => None,
        };
    }
    None
}

fn render_error_scene(err: &DiagramError, style: &DocumentStyle, fonts: &FontSet) -> DiagramScene {
    let msg = format!("Mermaid diagram error (line {}): {}", err.line, err.message);
    let tw = fonts.face(FontRole::Bold).measure_text_pt(&msg, 10.5);
    let w = (tw + 32.0).max(260.0);
    let h = 44.0;
    DiagramScene {
        width: w,
        height: h,
        bg: Some(style.quote_bg),
        border: Some(Rgba::rgb(207, 34, 46)),
        title: None,
        items: vec![
            SceneItem::Path {
                cmds: rect_to_path(0.5, 0.5, w - 1.0, h - 1.0, 6.0, 6.0),
                fill: Some(style.quote_bg),
                stroke: Some((Rgba::rgb(207, 34, 46), 1.2, Vec::new(), LineCap::Butt, LineJoin::Miter)),
                rule: FillRule::NonZero,
            },
            SceneItem::Text {
                x: 14.0,
                baseline_y: 26.0,
                lines: vec![msg],
                line_height: 14.0,
                anchor: TextAnchor::Start,
                role: FontRole::Bold,
                size: 10.5,
                color: Rgba::rgb(207, 34, 46),
                angle_deg: 0.0,
            },
        ],
    }
}

fn render_error_svg(err: &DiagramError, _style: &DocumentStyle) -> String {
    format!(
        "<div class=\"md-diagram-error\"><strong>Mermaid error (line {}):</strong> {}</div>",
        err.line,
        escape_xml(&err.message)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_flowchart_with_subgraphs_styles_and_curves() {
        let src = r##"
%%{init: {'theme': 'forest', 'flowchart': {'curve': 'orthogonal'}}}%%
flowchart LR
  subgraph API
    A([Client]) -->|HTTP/2| B{Gateway}
  end
  B -->|OK| C[(Postgres)]
  B -.->|Error| D((DLQ)):::err
  classDef err fill:#fee2e2,stroke:#dc2626,color:#7f1d1d
"##;
        let style = DocumentStyle::default();
        let fonts = FontSet::standard_sans();
        let scene = render_mermaid(src, &style, &fonts).expect("flowchart should parse");
        assert!(scene.width > 100.0 && scene.height > 60.0);
        let svg = scene.to_svg_string("sans-serif");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("Gateway"));
        assert!(svg.contains("Postgres"));
    }

    #[test]
    fn renders_sequence_diagram_with_activations_notes_and_alt_blocks() {
        let src = r##"
sequenceDiagram
  autonumber
  actor U as User
  participant S as Server
  U->>+S: Login Request
  Note right of S: Verify JWT
  alt Valid
    S-->>U: 200 OK
  else Invalid
    S--x-U: 401 Unauthorized
  end
"##;
        let style = DocumentStyle::default();
        let fonts = FontSet::standard_sans();
        let scene = render_mermaid(src, &style, &fonts).expect("sequence should parse");
        let svg = scene.to_svg_string("sans-serif");
        assert!(svg.contains("1. Login Request"));
        assert!(svg.contains("Verify JWT"));
        assert!(svg.contains("alt"));
    }

    #[test]
    fn renders_class_state_er_pie_gantt_mindmap_and_gitgraph_diagrams() {
        let style = DocumentStyle::default();
        let fonts = FontSet::standard_sans();

        let class_src = "classDiagram\nclass Animal {\n+String name\n+speak()\n}\nAnimal <|-- Dog";
        assert!(render_mermaid_svg(class_src, &style, &fonts).contains("Animal"));

        let state_src = "stateDiagram-v2\n[*] --> Idle\nIdle --> Active : start\nActive --> [*]";
        assert!(render_mermaid_svg(state_src, &style, &fonts).contains("Active"));

        let er_src = "erDiagram\nCUSTOMER ||--o{ ORDER : places\nCUSTOMER {\nint id PK\nstring email\n}";
        assert!(render_mermaid_svg(er_src, &style, &fonts).contains("CUSTOMER"));

        let pie_src = "pie showData\ntitle Stack\n\"Rust\" : 70\n\"JS\" : 30";
        assert!(render_mermaid_svg(pie_src, &style, &fonts).contains("70%"));

        let gantt_src = "gantt\ntitle Plan\nsection Build\nCore :a1, 2026-01-01, 5d\nUI :after a1, 3d";
        assert!(render_mermaid_svg(gantt_src, &style, &fonts).contains("Core"));

        let mm_src = "mindmap\n  root((Markdawn))\n    SVG\n    Mermaid\n      Flowchart\n      Sequence";
        assert!(render_mermaid_svg(mm_src, &style, &fonts).contains("Mermaid"));

        let git_src = "gitGraph\ncommit id:\"init\" tag:\"v0.1\"\nbranch feat\ncommit\ncheckout main\nmerge feat";
        let git_scene = render_mermaid(git_src, &style, &fonts).expect("gitGraph should parse");
        let vec_scene = scene_to_vector(&git_scene, 0.0, 0.0, 400.0, 200.0, &fonts);
        assert!(!vec_scene.ops.is_empty());
    }
}
