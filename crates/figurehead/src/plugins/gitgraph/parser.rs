//! Git graph parser implementation
//!
//! Parses git graph syntax using the syntax parser abstraction.

use super::config::GitGraphConfig;
use super::database::{CommitMeta, CommitType, EdgeKind};
use super::syntax_parser::{GitGraphSyntaxParser, TAG_SEPARATOR};
use super::GitGraphDatabase;
use crate::core::{Database, EdgeData, NodeData, NodeShape, Parser, SyntaxParser};
use anyhow::Result;
use tracing::{debug, info, span, trace, Level};

/// Git graph parser implementation
pub struct GitGraphParser {
    syntax_parser: GitGraphSyntaxParser,
}

impl GitGraphParser {
    pub fn new() -> Self {
        Self {
            syntax_parser: GitGraphSyntaxParser::new(),
        }
    }
}

impl Default for GitGraphParser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser<GitGraphDatabase> for GitGraphParser {
    fn parse(&self, input: &str, database: &mut GitGraphDatabase) -> Result<()> {
        let parse_span = span!(Level::INFO, "parse_gitgraph", input_len = input.len());
        let _enter = parse_span.enter();

        trace!("Starting git graph parsing");

        // Diagram-level configuration: orientation suffix (gitGraph LR:/TB:/BT:),
        // frontmatter title and gitGraph options, %%{init}%% directives.
        let config = GitGraphConfig::from_input(input);
        if let Some(direction) = config.direction {
            database.set_direction(direction);
            debug!(?direction, "Parsed git graph orientation");
        }
        database.set_title(config.title.clone());
        database.set_show_commit_label(config.show_commit_label);
        database.set_show_branches(config.show_branches);
        database.set_main_branch(&config.main_branch_name);
        database.set_main_branch_order(config.main_branch_order);

        // Parse syntax into AST
        let syntax_nodes = self.syntax_parser.parse(input)?;
        debug!(
            syntax_node_count = syntax_nodes.len(),
            "Parsed syntax nodes"
        );

        let mut node_count = 0;
        let mut edge_count = 0;

        // Convert syntax nodes to database operations
        for syntax_node in syntax_nodes {
            match syntax_node {
                crate::core::SyntaxNode::Node {
                    id,
                    label,
                    metadata,
                } => {
                    // Create commit node
                    let shape = NodeShape::Circle; // Commits are circles

                    let node = NodeData::with_shape(&id, label.as_deref().unwrap_or(&id), shape);
                    database.add_node(node)?;

                    // Plumb commit metadata (type, tags, message, branch)
                    // through to the database for layout and rendering
                    let meta = CommitMeta {
                        commit_type: metadata
                            .get("commit_type")
                            .map(|t| CommitType::from_metadata(t))
                            .unwrap_or_default(),
                        tags: metadata
                            .get("tags")
                            .map(|tags| tags.split(TAG_SEPARATOR).map(str::to_string).collect())
                            .unwrap_or_default(),
                        message: metadata.get("message").cloned(),
                        branch: metadata.get("branch").cloned(),
                    };
                    database.set_commit_meta(&id, meta);
                    node_count += 1;
                }
                crate::core::SyntaxNode::Edge {
                    from,
                    to,
                    label,
                    metadata,
                } => {
                    // Create parent edge (edges point parent -> child in
                    // statement order)
                    let edge = if let Some(label) = label {
                        EdgeData::with_label(&from, &to, crate::core::EdgeType::Arrow, label)
                    } else {
                        EdgeData::new(&from, &to)
                    };
                    database.add_edge(edge)?;
                    // Record the edge's topological role so layout can route
                    // fork elbows differently from merge/cherry-pick joins
                    let kind = match metadata.get("type").map(String::as_str) {
                        Some("merge") => EdgeKind::Merge,
                        Some("cherry-pick") => EdgeKind::CherryPick,
                        _ => EdgeKind::Parent,
                    };
                    database.set_edge_kind(&from, &to, kind);
                    edge_count += 1;
                }
                crate::core::SyntaxNode::Group { id, metadata, .. } => {
                    // Branch declarations arrive as groups: register the lane
                    if metadata.get("type").map(String::as_str) == Some("branch") {
                        let order = metadata.get("order").and_then(|o| o.parse::<f64>().ok());
                        database.register_branch(&id, order);
                        debug!(branch = %id, ?order, "Registered branch lane");
                    } else {
                        debug!("Skipping unknown group node");
                    }
                }
            }
        }

        info!(
            node_count,
            edge_count, "Git graph parsing completed successfully"
        );

        Ok(())
    }

    fn name(&self) -> &'static str {
        "gitgraph"
    }

    fn version(&self) -> &'static str {
        "0.2.0"
    }

    fn can_parse(&self, input: &str) -> bool {
        self.syntax_parser.can_parse(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Direction;

    #[test]
    fn test_parse_linear_graph() {
        let parser = GitGraphParser::new();
        let mut database = GitGraphDatabase::new();

        let input = "gitGraph\n   commit\n   commit\n   commit";
        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.node_count(), 3);
        assert_eq!(database.edge_count(), 2);
    }

    #[test]
    fn test_parse_with_branches() {
        let parser = GitGraphParser::new();
        let mut database = GitGraphDatabase::new();

        let input = r#"gitGraph
   commit
   branch develop
   checkout develop
   commit"#;
        parser.parse(input, &mut database).unwrap();
        // 2 commits; branch statements no longer create pseudo-nodes
        assert_eq!(database.node_count(), 2);
    }

    #[test]
    fn test_parse_orientation_suffix() {
        for (header, expected) in [
            ("gitGraph LR:", Direction::LeftRight),
            ("gitGraph TB:", Direction::TopDown),
            ("gitGraph BT:", Direction::BottomUp),
        ] {
            let parser = GitGraphParser::new();
            let mut database = GitGraphDatabase::new();
            let input = format!("{}\n   commit", header);
            parser.parse(&input, &mut database).unwrap();
            assert_eq!(database.direction(), expected, "header {header}");
        }
    }

    #[test]
    fn test_parse_default_orientation_is_lr() {
        let parser = GitGraphParser::new();
        let mut database = GitGraphDatabase::new();
        parser.parse("gitGraph\n   commit", &mut database).unwrap();
        assert_eq!(database.direction(), Direction::LeftRight);
    }

    #[test]
    fn test_parse_commit_metadata_plumbed() {
        let parser = GitGraphParser::new();
        let mut database = GitGraphDatabase::new();
        let input = r#"gitGraph
   commit id: "Normal" tag: "v1.0.0"
   commit id: "Reverse" type: REVERSE
   commit id: "Highlight" type: HIGHLIGHT"#;
        parser.parse(input, &mut database).unwrap();

        let normal = database.commit_meta("Normal").unwrap();
        assert_eq!(normal.commit_type, CommitType::Normal);
        assert_eq!(normal.tags, vec!["v1.0.0".to_string()]);

        let reverse = database.commit_meta("Reverse").unwrap();
        assert_eq!(reverse.commit_type, CommitType::Reverse);

        let highlight = database.commit_meta("Highlight").unwrap();
        assert_eq!(highlight.commit_type, CommitType::Highlight);
    }
}
