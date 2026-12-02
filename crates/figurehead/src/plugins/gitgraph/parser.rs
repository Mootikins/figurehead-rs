//! Git graph parser implementation
//!
//! Parses git graph syntax with the git graph syntax parser.

use super::config::GitGraphConfig;
use super::syntax_parser::{GitGraphSyntaxParser, Statement};
use super::GitGraphDatabase;
use crate::core::{Database, Diagnostics, EdgeData, NodeData, NodeShape, Parser};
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
    fn parse_with(
        &self,
        input: &str,
        database: &mut GitGraphDatabase,
        diagnostics: &mut Diagnostics,
    ) -> Result<()> {
        let parse_span = span!(Level::INFO, "parse_gitgraph", input_len = input.len());
        let _enter = parse_span.enter();

        trace!("Starting git graph parsing");

        // Diagram-level configuration: orientation suffix (gitGraph LR:/TB:/BT:),
        // frontmatter title and gitGraph options, %%{init}%% directives.
        let config = GitGraphConfig::from_input(input, diagnostics);
        if let Some(direction) = config.direction {
            database.set_direction(direction);
            debug!(?direction, "Parsed git graph orientation");
        }
        database.set_title(config.title.clone());
        database.set_show_commit_label(config.show_commit_label);
        database.set_show_branches(config.show_branches);
        database.set_main_branch(&config.main_branch_name);
        database.set_main_branch_order(config.main_branch_order);

        let statements = self
            .syntax_parser
            .parse(input, &config.main_branch_name, diagnostics)?;
        debug!(statement_count = statements.len(), "Parsed statements");

        let mut node_count = 0;
        let mut edge_count = 0;

        for statement in statements {
            match statement {
                Statement::Commit { id, label, meta } => {
                    let label = label.as_deref().unwrap_or(&id);
                    let node = NodeData::with_shape(&id, label, NodeShape::Circle);
                    if database.has_node(&id) {
                        database.replace_commit(node);
                    } else {
                        database.add_node(node)?;
                    }
                    database.set_commit_meta(&id, meta);
                    node_count += 1;
                }
                Statement::Edge { from, to, kind } => {
                    // Edges point from parent to child in statement order
                    database.add_edge(EdgeData::new(&from, &to))?;
                    // Layout routes a fork elbow differently from a merge or cherry-pick join
                    database.set_edge_kind(&from, &to, kind);
                    edge_count += 1;
                }
                Statement::Title(title) => {
                    // Mermaid sets the title after the frontmatter title.
                    database.set_title(Some(title).filter(|title| !title.is_empty()));
                }
                Statement::Branch { name, order } => {
                    database.register_branch(&name, order);
                    debug!(branch = %name, ?order, "Registered branch lane");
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Direction;
    use crate::plugins::gitgraph::CommitType;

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
