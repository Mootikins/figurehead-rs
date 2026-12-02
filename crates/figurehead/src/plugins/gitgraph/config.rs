//! Git graph configuration extraction
//!
//! Pulls diagram-level options from three sources, mirroring mermaid.js:
//! - the `gitGraph LR:` / `TB:` / `BT:` header orientation suffix
//! - a YAML frontmatter block (`--- ... ---`) with `title:` and
//!   `config.gitGraph.*` options
//! - `%%{init: {...}}%%` directives with `gitGraph.*` options
//!
//! Only options meaningful for terminal output are honored
//! (`mainBranchName`, `showCommitLabel`, `title`, orientation). Everything
//! else (themes, `rotateCommitLabel`, `parallelCommits`, ...) is tolerated
//! and ignored so real-world diagrams never fail to parse.

use super::syntax_parser::strip_keyword;
use crate::core::{preprocess, skip, Diagnostics, Direction};
use tracing::{debug, warn};

/// Diagram-level configuration for a git graph
#[derive(Debug, Clone, PartialEq)]
pub struct GitGraphConfig {
    /// Orientation from the header suffix (`gitGraph TB:`), if any.
    /// Mermaid's default orientation is LR.
    pub direction: Option<Direction>,
    /// Name of the default branch (mermaid `mainBranchName`, default "main")
    pub main_branch_name: String,
    /// Whether commit id labels are drawn (mermaid `showCommitLabel`)
    pub show_commit_label: bool,
    /// Whether branch name labels are drawn (mermaid `showBranches`)
    pub show_branches: bool,
    /// Lane sort position of the main branch (mermaid `mainBranchOrder`)
    pub main_branch_order: f64,
    /// Diagram title from frontmatter
    pub title: Option<String>,
    /// Tolerated but not honored (mermaid packs commits of equal depth into
    /// the same column; figurehead keeps one sequence column per commit)
    pub parallel_commits: bool,
}

impl Default for GitGraphConfig {
    fn default() -> Self {
        Self {
            direction: None,
            main_branch_name: "main".to_string(),
            show_commit_label: true,
            show_branches: true,
            main_branch_order: 0.0,
            title: None,
            parallel_commits: false,
        }
    }
}

/// Strip surrounding single or double quotes and whitespace from a value
fn clean_value(value: &str) -> String {
    value
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string()
}

/// Extract `key: value` from a simple YAML-ish line, returning the value
fn yaml_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix(key)?;
    let rest = rest.trim_start();
    rest.strip_prefix(':')
}

/// Extract a value for `key` from a JSON-ish directive payload like
/// `%%{init: {'gitGraph': {'mainBranchName': 'trunk'}}}%%`
fn directive_value(payload: &str, key: &str) -> Option<String> {
    let idx = payload.find(key)?;
    let after = &payload[idx + key.len()..];
    // Skip closing quote of the key, whitespace and the colon
    let after = after.trim_start_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace());
    let after = after.strip_prefix(':')?;
    let after = after.trim_start();
    let value: String =
        if let Some(stripped) = after.strip_prefix('\'').or_else(|| after.strip_prefix('"')) {
            let quote = after.chars().next().unwrap();
            stripped.chars().take_while(|&c| c != quote).collect()
        } else {
            after
                .chars()
                .take_while(|&c| c != ',' && c != '}' && !c.is_whitespace())
                .collect()
        };
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

impl GitGraphConfig {
    /// Parse configuration from raw diagram input
    pub fn from_input(input: &str, diagnostics: &mut Diagnostics) -> Self {
        let preprocessed = preprocess(input);
        let mut config = Self {
            title: preprocessed.title,
            ..Self::default()
        };

        for line in preprocessed.raw_config.iter().flat_map(|raw| raw.lines()) {
            config.apply_frontmatter_line(line);
        }
        for directive in &preprocessed.raw_directives {
            config.apply_directive(directive);
        }
        let header = preprocessed
            .text
            .lines()
            .map(str::trim)
            .enumerate()
            .find(|(_, text)| text.to_lowercase().starts_with("gitgraph"));
        if let Some((index, header)) = header {
            config.apply_header(header, index + 1, diagnostics);
        }
        // A `title` statement replaces the title of the frontmatter, as in Mermaid.
        let statement_title = preprocessed
            .text
            .lines()
            .filter_map(|line| strip_keyword(line.trim(), "title"))
            .next_back();
        if let Some(title) = statement_title {
            config.title = Some(title.trim().to_string()).filter(|title| !title.is_empty());
        }

        debug!(?config, "Extracted git graph config");
        config
    }

    fn apply_frontmatter_line(&mut self, line: &str) {
        // The options are only in `config.gitGraph`, so a flat scan is safe.
        if let Some(value) = yaml_value(line, "mainBranchName") {
            let value = clean_value(value);
            if !value.is_empty() {
                self.main_branch_name = value;
            }
        } else if let Some(value) = yaml_value(line, "showCommitLabel") {
            self.show_commit_label = clean_value(value) != "false";
        } else if let Some(value) = yaml_value(line, "showBranches") {
            self.show_branches = clean_value(value) != "false";
        } else if let Some(value) = yaml_value(line, "mainBranchOrder") {
            if let Ok(order) = clean_value(value).parse::<f64>() {
                self.main_branch_order = order;
            }
        } else if let Some(value) = yaml_value(line, "parallelCommits") {
            self.parallel_commits = clean_value(value) == "true";
        }
        // All other frontmatter keys (themes, rotateCommitLabel, ...) are
        // tolerated and ignored.
    }

    fn apply_directive(&mut self, line: &str) {
        if let Some(value) = directive_value(line, "mainBranchName") {
            self.main_branch_name = value;
        }
        if let Some(value) = directive_value(line, "showCommitLabel") {
            self.show_commit_label = value != "false";
        }
        if let Some(value) = directive_value(line, "showBranches") {
            self.show_branches = value != "false";
        }
        if let Some(value) = directive_value(line, "mainBranchOrder") {
            if let Ok(order) = value.parse::<f64>() {
                self.main_branch_order = order;
            }
        }
    }

    fn apply_header(&mut self, line: &str, number: usize, diagnostics: &mut Diagnostics) {
        // Header forms: `gitGraph`, `gitGraph:`, `gitGraph LR:`, `gitGraph TB:`, `gitGraph BT:`
        let rest = line["gitgraph".len()..].trim().trim_end_matches(':').trim();
        if rest.is_empty() {
            return;
        }
        match rest.to_uppercase().as_str() {
            "LR" => self.direction = Some(Direction::LeftRight),
            "TB" => self.direction = Some(Direction::TopDown),
            "BT" => self.direction = Some(Direction::BottomUp),
            // Mermaid only accepts LR|TB|BT; tolerate TD as a TB alias for
            // backwards compatibility with earlier figurehead versions.
            "TD" => {
                warn!("gitGraph orientation 'TD' is not valid mermaid; treating as 'TB'");
                self.direction = Some(Direction::TopDown);
            }
            _ => skip!(
                diagnostics,
                Some(number),
                line,
                "Unknown gitGraph orientation; using default (LR)"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = GitGraphConfig::from_input("gitGraph\n  commit", &mut Diagnostics::default());
        assert_eq!(config.direction, None);
        assert_eq!(config.main_branch_name, "main");
        assert!(config.show_commit_label);
        assert_eq!(config.title, None);
    }

    #[test]
    fn test_orientation_suffix() {
        for (header, expected) in [
            ("gitGraph LR:", Direction::LeftRight),
            ("gitGraph TB:", Direction::TopDown),
            ("gitGraph BT:", Direction::BottomUp),
            ("gitGraph LR", Direction::LeftRight),
        ] {
            let input = format!("{}\n  commit", header);
            let config = GitGraphConfig::from_input(&input, &mut Diagnostics::default());
            assert_eq!(config.direction, Some(expected), "header {header}");
        }
    }

    #[test]
    fn test_unknown_orientation_falls_back() {
        let config =
            GitGraphConfig::from_input("gitGraph RL:\n  commit", &mut Diagnostics::default());
        assert_eq!(config.direction, None);
    }

    #[test]
    fn test_frontmatter_options() {
        let input = "---\ntitle: Example Git diagram\nconfig:\n  gitGraph:\n    mainBranchName: 'MetroLine1'\n    showCommitLabel: false\n    parallelCommits: true\n---\ngitGraph\n  commit";
        let config = GitGraphConfig::from_input(input, &mut Diagnostics::default());
        assert_eq!(config.title.as_deref(), Some("Example Git diagram"));
        assert_eq!(config.main_branch_name, "MetroLine1");
        assert!(!config.show_commit_label);
        assert!(config.parallel_commits);
    }

    #[test]
    fn test_frontmatter_show_branches_and_order() {
        let input = "---\nconfig:\n  gitGraph:\n    showBranches: false\n    mainBranchOrder: 2\n---\ngitGraph\n  commit";
        let config = GitGraphConfig::from_input(input, &mut Diagnostics::default());
        assert!(!config.show_branches);
        assert_eq!(config.main_branch_order, 2.0);
    }

    #[test]
    fn test_init_directive() {
        let input = "%%{init: {'gitGraph': {'mainBranchName': 'trunk'}}}%%\ngitGraph\n  commit";
        let config = GitGraphConfig::from_input(input, &mut Diagnostics::default());
        assert_eq!(config.main_branch_name, "trunk");
    }

    #[test]
    fn test_directive_on_the_header_line() {
        let input = "%%{init: {'gitGraph': {'mainBranchName': 'trunk'}}}%% gitGraph TB:\n  commit";
        let config = GitGraphConfig::from_input(input, &mut Diagnostics::default());
        assert_eq!(config.main_branch_name, "trunk");
        assert_eq!(config.direction, Some(Direction::TopDown));
    }

    #[test]
    fn test_directive_lines_are_not_yaml() {
        let input = "%%{init: {\n title: 'x',\n 'theme':'base'\n}}%%\ngitGraph\n  commit";
        assert_eq!(
            GitGraphConfig::from_input(input, &mut Diagnostics::default()).title,
            None
        );

        let input = "%%{init: {gitGraph: {\n mainBranchName: 'trunk',\n}}}%%\ngitGraph\n  commit";
        let config = GitGraphConfig::from_input(input, &mut Diagnostics::default());
        assert_eq!(config.main_branch_name, "trunk");
    }

    #[test]
    fn test_directive_after_the_header() {
        let input = "gitGraph\n%%{init: {'gitGraph': {'mainBranchName': 'trunk'}}}%%\n  commit";
        let config = GitGraphConfig::from_input(input, &mut Diagnostics::default());
        assert_eq!(config.main_branch_name, "trunk");
    }

    #[test]
    fn test_only_options_in_config_are_read() {
        for (frontmatter, branch) in [
            ("config:\n  gitGraph:\n    mainBranchName: trunk", "trunk"),
            (
                "  config :\n    gitGraph:\n      mainBranchName: trunk",
                "trunk",
            ),
            ("mainBranchName: trunk", "main"),
            ("gitGraph:\n  mainBranchName: trunk", "main"),
        ] {
            let input = format!("---\n{frontmatter}\n---\ngitGraph\n  commit");
            let config = GitGraphConfig::from_input(&input, &mut Diagnostics::default());
            assert_eq!(config.main_branch_name, branch, "{frontmatter:?}");
        }

        let input = "---\ntitle: Top\nconfig:\n  title: Nested\n---\ngitGraph\n  commit";
        let config = GitGraphConfig::from_input(input, &mut Diagnostics::default());
        assert_eq!(config.title.as_deref(), Some("Top"));
    }

    #[test]
    fn test_crlf_and_indent_tolerated() {
        let input = "---\r\ntitle: T\r\n---\r\n  gitGraph TB:\r\n  commit\r\n";
        let config = GitGraphConfig::from_input(input, &mut Diagnostics::default());
        assert_eq!(config.title.as_deref(), Some("T"));
        assert_eq!(config.direction, Some(Direction::TopDown));
    }

    #[test]
    fn a_title_statement_replaces_the_frontmatter_title() {
        let input = "---\ntitle: Old\n---\ngitGraph\n  title New\n  commit\n";
        let config = GitGraphConfig::from_input(input, &mut Diagnostics::default());
        assert_eq!(config.title.as_deref(), Some("New"));
    }
}
