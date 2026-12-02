//! Architecture diagram plugin
//!
//! Implements the mermaid `architecture-beta` diagram type as a
//! [`DiagramPipeline`]: groups (rendered as labeled double-line frames),
//! services (small boxes with `(icon)` text tags), junctions (cross
//! points), and edges honoring the declared `T`/`B`/`L`/`R` attachment
//! sides with orthogonal routing and optional arrowheads.

mod database;
mod layout;
mod parser;
mod renderer;

pub use database::{ArchDatabase, Edge, Group, Junction, Service, Side};
pub use layout::{ArchLayout, ArchLayoutAlgorithm, NodeKind, PlacedEdge, PlacedGroup, PlacedNode};
pub use parser::{ArchParser, Statement};
pub use renderer::ArchRenderer;

use crate::core::{skip, Diagnostics, DiagramPipeline, RenderConfig, Source};
use anyhow::Result;
use tracing::{debug, info};

/// Pipeline for the `architecture` diagram type
pub struct ArchitecturePipeline;

const KEYWORDS: &[&str] = &["architecture", "architecture-beta"];

impl DiagramPipeline for ArchitecturePipeline {
    fn name(&self) -> &'static str {
        "architecture"
    }

    fn description(&self) -> &'static str {
        "Architecture diagrams (architecture-beta)"
    }

    fn headers(&self) -> &'static [&'static str] {
        KEYWORDS
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let body = diagram_body(input);
        debug!(body_len = body.len(), "preprocessed architecture input");

        let statements = ArchParser::new().parse_body(&body, diagnostics)?;
        let db = build_database(statements, diagnostics);
        if db.services().is_empty() && db.junctions().is_empty() {
            anyhow::bail!("architecture diagram contains no services or junctions");
        }
        info!(
            groups = db.groups().len(),
            services = db.services().len(),
            junctions = db.junctions().len(),
            edges = db.edges().len(),
            "parsed architecture diagram"
        );

        let layout = ArchLayoutAlgorithm::new().layout(&db)?;
        ArchRenderer::new(config.style).render(&layout)
    }
}

/// Build the database from parsed statements
fn build_database(statements: Vec<Statement>, diagnostics: &mut Diagnostics) -> ArchDatabase {
    let mut db = ArchDatabase::new();
    let mut edges = Vec::new();
    for stmt in statements {
        match stmt {
            Statement::Group(g) => db.add_group(g),
            Statement::Service(s) => db.add_service(s),
            Statement::Junction(j) => db.add_junction(j),
            Statement::Edge(e) => edges.push(e),
            Statement::Ignored => {}
        }
    }
    // Unknown parents are tolerated: the node simply renders ungrouped
    for svc in db.services() {
        if let Some(parent) = &svc.parent {
            if db.group(parent).is_none() {
                skip!(
                    diagnostics,
                    None,
                    format!("{} in {}", svc.id, parent),
                    "service references unknown group"
                );
            }
        }
    }
    // An edge can come before the declaration of its nodes.
    for edge in edges {
        if db.has_node(&edge.lhs_id) && db.has_node(&edge.rhs_id) {
            db.add_edge(edge);
        } else {
            let text = format!("{} -> {}", edge.lhs_id, edge.rhs_id);
            skip!(
                diagnostics,
                None,
                text,
                "edge references an undeclared node"
            );
        }
    }
    db
}

/// Get the text of the diagram without the `architecture-beta` header. Text
/// that follows the header on its line stays.
fn diagram_body(input: &str) -> String {
    let source = Source::new(input);
    let mut lines: Vec<&str> = source.lines().map(|line| line.text).collect();
    let header = lines.iter_mut().find_map(|line| {
        let rest = KEYWORDS
            .iter()
            .filter_map(|keyword| line.trim().strip_prefix(keyword))
            .find(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))?;
        Some((line, rest))
    });
    if let Some((line, rest)) = header {
        *line = rest.trim();
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_database_gets_no_edge_to_an_undeclared_node() {
        let body =
            "service a(server)[A]\na:R --> L:zz\nzz:R --> L:a\nservice b(server)[B]\nb:R --> L:a\n";
        let mut diagnostics = Diagnostics::default();
        let statements = ArchParser::new()
            .parse_body(body, &mut diagnostics)
            .unwrap();
        let db = build_database(statements, &mut diagnostics);
        assert_eq!(db.edges().len(), 1);
        assert_eq!(diagnostics.items().len(), 2);
    }

    use super::*;
    use crate::core::CharacterSet;

    fn process(input: &str) -> String {
        ArchitecturePipeline
            .render(input, &RenderConfig::default(), &mut Diagnostics::default())
            .unwrap()
    }

    #[test]
    fn test_confidence_detects_header() {
        assert!(ArchitecturePipeline.confidence("architecture-beta\n  service db") > 0.5);
        assert_eq!(ArchitecturePipeline.confidence("graph LR; A-->B"), 0.0);
    }

    #[test]
    fn test_confidence_skips_comments() {
        assert!(ArchitecturePipeline.confidence("%% comment\narchitecture-beta\n service a") > 0.5);
    }

    #[test]
    fn test_process_doc_example() {
        let out = process(
            "architecture-beta\n    group api(cloud)[API]\n\n    service db(database)[Database] in api\n    service disk1(disk)[Storage] in api\n    service disk2(disk)[Storage] in api\n    service server(server)[Server] in api\n\n    db:L -- R:server\n    disk1:T -- B:server\n    disk2:T -- B:db\n",
        );
        for needle in [
            "(cloud) API",
            "(db) Database",
            "(disk) Storage",
            "(srv) Server",
        ] {
            assert!(out.contains(needle), "missing {:?} in:\n{}", needle, out);
        }
    }

    #[test]
    fn test_process_tolerates_frontmatter_and_comments() {
        let out = process(
            "---\ntitle: Arch\n---\narchitecture-beta\n%% comment\n    service a[A]\r\n    service b[B]\r\n    a:R -- L:b\r\n",
        );
        assert!(out.contains('A'));
        assert!(out.contains('B'));
    }

    #[test]
    fn test_process_ascii_style() {
        let config = RenderConfig {
            style: CharacterSet::Ascii,
            ..Default::default()
        };
        let out = ArchitecturePipeline
            .render(
                "architecture-beta\n group g[G]\n service a[A] in g\n service b[B] in g\n a:R --> L:b",
                &config, &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(out.is_ascii(), "non-ascii output:\n{}", out);
        assert!(out.contains('+'));
        assert!(out.contains('>'));
    }

    #[test]
    fn test_process_empty_fails() {
        assert!(ArchitecturePipeline
            .render(
                "architecture-beta\n",
                &RenderConfig::default(),
                &mut Diagnostics::default()
            )
            .is_err());
    }

    #[test]
    fn test_diagram_body_strips_header_and_frontmatter() {
        let body = diagram_body("---\nconfig: x\n---\narchitecture-beta\n  service db\n");
        assert!(!body.contains("architecture-beta"));
        assert!(!body.contains("config"));
        assert!(body.contains("service db"));
    }

    #[test]
    fn test_process_unknown_icon_omitted() {
        let out = process("architecture-beta\n service s(logos:aws-ec2)[Server]\n");
        assert!(out.contains("Server"));
        assert!(!out.contains("logos"));
    }
}
