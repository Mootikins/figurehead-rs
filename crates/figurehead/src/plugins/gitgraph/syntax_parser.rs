//! Git graph syntax parser
//!
//! Parses Mermaid.js git graph syntax into syntax nodes.
//!
//! Supported syntax (mirrors mermaid's gitGraph.langium grammar):
//! - `gitGraph` header (bare, `gitGraph:`, or with `LR:`/`TB:`/`BT:` suffix)
//! - `commit` with `id: "..."`, `msg: "..."` (or a bare quoted message),
//!   repeated `tag: "..."`, and `type: NORMAL|REVERSE|HIGHLIGHT`
//! - `branch <name> [order: N]` — creates and checks out a new branch
//! - `checkout <name>` / `switch <name>` for existing branches
//! - `merge <branch> [id: "..."] [tag: "..."]* [type: ...]`
//! - `cherry-pick id: "..." [parent: "..."] [tag: "..."]*`
//! - YAML frontmatter (`--- ... ---`), `%%` comments, `%%{init}%%` directives,
//!   blank lines, `\r\n` line endings, and leading indentation are tolerated
//!
//! Error semantics follow mermaid's gitGraphAst.ts: unknown checkout targets,
//! duplicate branches, self-merges and invalid cherry-picks produce
//! descriptive errors instead of silently wrong output.

use super::config::GitGraphConfig;
use super::errors::GitGraphError;
use crate::core::{strip_prefix_ignore_case, SyntaxMetadata, SyntaxNode, SyntaxParser};
use anyhow::Result;
use std::collections::HashMap;
use tracing::{debug, trace, warn};

/// Separator used to join multiple tags into a single metadata attribute
pub const TAG_SEPARATOR: char = '\u{1F}';

/// Git graph syntax parser
pub struct GitGraphSyntaxParser;

/// A `key: value` or bare-value token scanned from a statement tail
#[derive(Debug, PartialEq)]
struct Attr {
    key: Option<String>,
    value: String,
}

/// What the parser knows about a commit it has emitted
struct CommitRecord {
    branch: String,
    is_merge: bool,
    parents: Vec<String>,
}

/// Mutable interpreter state threaded through statement handling
struct State {
    nodes: Vec<SyntaxNode>,
    /// branch name -> id of its head commit (None until first commit)
    branches: HashMap<String, Option<String>>,
    current_branch: String,
    /// id of the commit HEAD points at
    head: Option<String>,
    commits: HashMap<String, CommitRecord>,
    counter: usize,
}

impl State {
    fn new(main_branch: &str) -> Self {
        let mut branches = HashMap::new();
        branches.insert(main_branch.to_string(), None);
        Self {
            nodes: Vec::new(),
            branches,
            current_branch: main_branch.to_string(),
            head: None,
            commits: HashMap::new(),
            counter: 0,
        }
    }

    /// Generate the next unused auto id (c1, c2, ...)
    fn next_auto_id(&mut self) -> String {
        loop {
            self.counter += 1;
            let candidate = format!("c{}", self.counter);
            if !self.commits.contains_key(&candidate) {
                return candidate;
            }
        }
    }

    /// Emit a commit node plus its parent edges and update HEAD
    #[allow(clippy::too_many_arguments)]
    fn push_commit(
        &mut self,
        id: String,
        label: Option<String>,
        commit_type: &str,
        tags: &[String],
        message: Option<String>,
        extra_parent: Option<(String, &str)>,
    ) {
        let mut metadata = SyntaxMetadata::new()
            .with_attr("type", "commit")
            .with_attr("commit_type", commit_type)
            .with_attr("branch", &self.current_branch);
        if !tags.is_empty() {
            metadata = metadata.with_attr(
                "tags",
                tags.iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(&TAG_SEPARATOR.to_string()),
            );
        }
        if let Some(msg) = &message {
            metadata = metadata.with_attr("message", msg);
        }

        if self.commits.contains_key(&id) {
            warn!(commit_id = %id, "Commit ID already exists");
        }

        let mut parents = Vec::new();
        if let Some(head) = self.head.clone() {
            parents.push(head);
        }
        if let Some((parent_id, _)) = &extra_parent {
            parents.push(parent_id.clone());
        }

        self.nodes.push(SyntaxNode::Node {
            id: id.clone(),
            label,
            metadata,
        });

        // Edge from previous HEAD (first parent)
        if let Some(head) = self.head.clone() {
            self.nodes.push(SyntaxNode::Edge {
                from: head,
                to: id.clone(),
                label: None,
                metadata: SyntaxMetadata::new().with_attr("type", "parent"),
            });
        }
        // Edge from the second parent (merge source / cherry-pick source)
        if let Some((parent_id, edge_type)) = extra_parent {
            self.nodes.push(SyntaxNode::Edge {
                from: parent_id,
                to: id.clone(),
                label: None,
                metadata: SyntaxMetadata::new().with_attr("type", edge_type),
            });
        }

        self.commits.insert(
            id.clone(),
            CommitRecord {
                branch: self.current_branch.clone(),
                is_merge: commit_type == "MERGE",
                parents,
            },
        );
        self.branches
            .insert(self.current_branch.clone(), Some(id.clone()));
        self.head = Some(id);
    }
}

impl GitGraphSyntaxParser {
    pub fn new() -> Self {
        Self
    }

    /// Read a quoted string starting at `s` (which begins with `"`)
    /// Returns the string contents and the remainder after the closing quote.
    fn read_quoted(s: &str) -> (String, &str) {
        let inner = &s[1..];
        match inner.find('"') {
            Some(end) => (inner[..end].to_string(), &inner[end + 1..]),
            None => (inner.to_string(), ""),
        }
    }

    /// Read a branch name (quoted or bare word) from the start of `s`
    fn read_name(s: &str) -> (String, &str) {
        let s = s.trim_start();
        if s.starts_with('"') {
            Self::read_quoted(s)
        } else {
            let end = s.find(|c: char| c.is_whitespace()).unwrap_or(s.len());
            (s[..end].to_string(), &s[end..])
        }
    }

    /// Scan `key: value` attributes and bare quoted strings from a statement
    /// tail. Quote-aware, so a message like `"not a tag: really"` cannot be
    /// mistaken for an attribute.
    fn scan_attributes(rest: &str) -> Vec<Attr> {
        let mut attrs = Vec::new();
        let mut s = rest.trim_start();
        while !s.is_empty() {
            if s.starts_with('"') {
                // Bare quoted string (commit message shorthand)
                let (value, remainder) = Self::read_quoted(s);
                attrs.push(Attr { key: None, value });
                s = remainder.trim_start();
            } else {
                let end = s
                    .find(|c: char| c == ':' || c.is_whitespace())
                    .unwrap_or(s.len());
                let word = &s[..end];
                let after = &s[end..];
                if let Some(after_colon) = after.strip_prefix(':') {
                    let value_part = after_colon.trim_start();
                    if value_part.starts_with('"') {
                        let (value, remainder) = Self::read_quoted(value_part);
                        attrs.push(Attr {
                            key: Some(word.to_string()),
                            value,
                        });
                        s = remainder.trim_start();
                    } else {
                        let vend = value_part
                            .find(|c: char| c.is_whitespace())
                            .unwrap_or(value_part.len());
                        attrs.push(Attr {
                            key: Some(word.to_string()),
                            value: value_part[..vend].to_string(),
                        });
                        s = value_part[vend..].trim_start();
                    }
                } else {
                    attrs.push(Attr {
                        key: None,
                        value: word.to_string(),
                    });
                    s = after.trim_start();
                }
            }
        }
        attrs
    }

    fn handle_commit(state: &mut State, rest: &str) {
        let mut id = None;
        let mut commit_type = None;
        let mut tags = Vec::new();
        let mut message = None;

        for attr in Self::scan_attributes(rest) {
            match attr.key.as_deref() {
                Some("id") => id = Some(attr.value),
                Some("type") => {
                    let value = attr.value.to_uppercase();
                    match value.as_str() {
                        "NORMAL" | "REVERSE" | "HIGHLIGHT" => commit_type = Some(value),
                        other => {
                            warn!(commit_type = other, "Unknown commit type; using NORMAL")
                        }
                    }
                }
                Some("tag") => tags.push(attr.value),
                Some("msg") | None => message = Some(attr.value),
                Some(other) => {
                    warn!(attribute = other, "Ignoring unknown commit attribute")
                }
            }
        }

        let commit_id = match id.clone() {
            Some(id) if !id.is_empty() => id,
            _ => state.next_auto_id(),
        };
        let commit_type = commit_type.unwrap_or_else(|| "NORMAL".to_string());
        state.push_commit(commit_id, id, &commit_type, &tags, message, None);
    }

    fn handle_branch(state: &mut State, rest: &str) -> Result<(), GitGraphError> {
        let (name, attr_rest) = Self::read_name(rest);
        if name.is_empty() {
            return Err(GitGraphError::MissingBranchName("branch"));
        }
        let mut order = None;
        for attr in Self::scan_attributes(attr_rest) {
            match attr.key.as_deref() {
                Some("order") => {
                    trace!(branch = %name, order = %attr.value, "Branch order attribute");
                    order = Some(attr.value);
                }
                _ => warn!(?attr, "Ignoring unknown branch attribute"),
            }
        }
        if state.branches.contains_key(&name) {
            return Err(GitGraphError::DuplicateBranch(name));
        }
        state.branches.insert(name.clone(), state.head.clone());
        state.current_branch = name.clone();

        // Emit the branch declaration so lane layout can honor creation
        // order and the `order:` attribute
        let mut metadata = SyntaxMetadata::new().with_attr("type", "branch");
        if let Some(order) = order {
            metadata = metadata.with_attr("order", order);
        }
        state.nodes.push(SyntaxNode::Group {
            id: name,
            label: None,
            children: Vec::new(),
            metadata,
        });
        Ok(())
    }

    fn handle_checkout(state: &mut State, rest: &str) -> Result<(), GitGraphError> {
        let (name, _) = Self::read_name(rest);
        if name.is_empty() {
            return Err(GitGraphError::MissingBranchName("checkout"));
        }
        match state.branches.get(&name) {
            Some(head) => {
                state.head = head.clone();
                state.current_branch = name;
                Ok(())
            }
            None => Err(GitGraphError::CheckoutUnknownBranch(name)),
        }
    }

    fn handle_merge(state: &mut State, rest: &str) -> Result<(), GitGraphError> {
        let (other_branch, attr_rest) = Self::read_name(rest);
        if other_branch.is_empty() {
            return Err(GitGraphError::MissingBranchName("merge"));
        }

        let mut custom_id = None;
        let mut override_type = None;
        let mut tags = Vec::new();
        for attr in Self::scan_attributes(attr_rest) {
            match attr.key.as_deref() {
                Some("id") => custom_id = Some(attr.value),
                Some("type") => {
                    let value = attr.value.to_uppercase();
                    match value.as_str() {
                        "NORMAL" | "REVERSE" | "HIGHLIGHT" => override_type = Some(value),
                        other => warn!(merge_type = other, "Unknown merge type; using MERGE"),
                    }
                }
                Some("tag") => tags.push(attr.value),
                _ => warn!(?attr, "Ignoring unknown merge attribute"),
            }
        }

        // Validation order mirrors mermaid's gitGraphAst.ts merge()
        if state.current_branch == other_branch {
            return Err(GitGraphError::MergeSelf);
        }
        let current_head = state.head.clone();
        let Some(current_head) = current_head else {
            return Err(GitGraphError::MergeCurrentNoCommits(
                state.current_branch.clone(),
            ));
        };
        let Some(other_head) = state.branches.get(&other_branch) else {
            return Err(GitGraphError::MergeUnknownBranch(other_branch));
        };
        let Some(other_head) = other_head.clone() else {
            return Err(GitGraphError::MergeBranchNoCommits(other_branch));
        };
        if current_head == other_head {
            return Err(GitGraphError::MergeSameHead);
        }
        if let Some(id) = &custom_id {
            if state.commits.contains_key(id) {
                return Err(GitGraphError::MergeDuplicateCommitId(id.clone()));
            }
        }

        let merge_id = match custom_id.clone() {
            Some(id) if !id.is_empty() => id,
            _ => state.next_auto_id(),
        };
        let commit_type = override_type.unwrap_or_else(|| "MERGE".to_string());
        let commit_type = if commit_type == "MERGE" {
            "MERGE".to_string()
        } else {
            commit_type
        };
        // Mermaid stores type MERGE with an optional customType override; the
        // override wins visually, so we record the override when present.
        state.push_commit(
            merge_id,
            custom_id,
            &commit_type,
            &tags,
            Some(format!(
                "merged branch {} into {}",
                other_branch, state.current_branch
            )),
            Some((other_head, "merge")),
        );
        // A merge commit is always a merge topologically, even with a custom
        // visual type
        if let Some(record) = state.commits.get_mut(state.head.as_ref().unwrap()) {
            record.is_merge = true;
        }
        Ok(())
    }

    fn handle_cherry_pick(state: &mut State, rest: &str) -> Result<(), GitGraphError> {
        let mut source_id = None;
        let mut parent = None;
        let mut tags = Vec::new();
        for attr in Self::scan_attributes(rest) {
            match attr.key.as_deref() {
                Some("id") => source_id = Some(attr.value),
                Some("parent") => parent = Some(attr.value),
                Some("tag") => tags.push(attr.value),
                _ => warn!(?attr, "Ignoring unknown cherry-pick attribute"),
            }
        }

        // Validation order mirrors mermaid's gitGraphAst.ts cherryPick()
        let Some(source_id) = source_id.filter(|id| !id.is_empty()) else {
            return Err(GitGraphError::CherryPickSourceMissing);
        };
        let Some(source) = state.commits.get(&source_id) else {
            return Err(GitGraphError::CherryPickSourceMissing);
        };
        if let Some(parent_id) = &parent {
            if !source.parents.contains(parent_id) {
                return Err(GitGraphError::CherryPickInvalidParent);
            }
        }
        if source.is_merge && parent.is_none() {
            return Err(GitGraphError::CherryPickMergeNeedsParent);
        }
        if source.branch == state.current_branch {
            return Err(GitGraphError::CherryPickSameBranch);
        }
        if state.head.is_none() {
            return Err(GitGraphError::CherryPickCurrentNoCommits(
                state.current_branch.clone(),
            ));
        }

        let source_is_merge = source.is_merge;
        let tags: Vec<String> = if tags.iter().any(|t| !t.is_empty()) {
            tags.into_iter().filter(|t| !t.is_empty()).collect()
        } else {
            vec![format!(
                "cherry-pick:{}{}",
                source_id,
                if source_is_merge {
                    format!("|parent:{}", parent.as_deref().unwrap_or(""))
                } else {
                    String::new()
                }
            )]
        };

        let id = state.next_auto_id();
        state.push_commit(
            id,
            None,
            "CHERRY_PICK",
            &tags,
            Some(format!(
                "cherry-picked {} into {}",
                source_id, state.current_branch
            )),
            Some((source_id, "cherry-pick")),
        );
        Ok(())
    }
}

impl SyntaxParser for GitGraphSyntaxParser {
    fn parse(&self, input: &str) -> Result<Vec<SyntaxNode>> {
        trace!("Parsing git graph syntax");
        let config = GitGraphConfig::from_input(input);
        let mut state = State::new(&config.main_branch_name);

        // Normalize lines: strip \r, trim indentation, drop blanks
        let mut lines = input
            .lines()
            .map(|l| l.trim_end_matches('\r').trim())
            .filter(|l| !l.is_empty())
            .peekable();

        // Tolerate a YAML frontmatter block at the top
        if lines.peek() == Some(&"---") {
            lines.next();
            for line in lines.by_ref() {
                if line == "---" {
                    break;
                }
            }
        }

        while let Some(line) = lines.next() {
            let line_lower = line.to_lowercase();

            // Comments and directives: %% and %%{init}%%
            if line.starts_with("%%") {
                continue;
            }
            // Header line (with optional orientation suffix)
            if line_lower.starts_with("gitgraph") {
                continue;
            }
            // Accessibility statements: no visual output in mermaid either
            if let Some(rest) = strip_prefix_ignore_case(line, "accDescr") {
                // `accDescr { ... }` can continue on more lines
                if rest.trim_start().starts_with('{') && !rest.contains('}') {
                    lines.by_ref().find(|line| line.contains('}'));
                }
                continue;
            }
            if line_lower.starts_with("acctitle") {
                continue;
            }

            if let Some(rest) = strip_keyword(line, "cherry-pick") {
                Self::handle_cherry_pick(&mut state, rest)?;
            } else if let Some(rest) = strip_keyword(line, "commit") {
                Self::handle_commit(&mut state, rest);
            } else if let Some(rest) = strip_keyword(line, "branch") {
                Self::handle_branch(&mut state, rest)?;
            } else if let Some(rest) =
                strip_keyword(line, "checkout").or_else(|| strip_keyword(line, "switch"))
            {
                Self::handle_checkout(&mut state, rest)?;
            } else if let Some(rest) = strip_keyword(line, "merge") {
                Self::handle_merge(&mut state, rest)?;
            } else {
                trace!(line, "Ignoring unrecognized git graph line");
            }
        }

        debug!(
            commit_count = state.commits.len(),
            branch_count = state.branches.len(),
            "Parsed git graph"
        );
        Ok(state.nodes)
    }

    fn name(&self) -> &'static str {
        "gitgraph"
    }

    fn version(&self) -> &'static str {
        "0.2.0"
    }

    fn can_parse(&self, input: &str) -> bool {
        let input_lower = input.to_lowercase();
        input_lower.contains("gitgraph")
            || (input_lower.contains("commit")
                && (input_lower.contains("branch") || input_lower.contains("merge")))
    }
}

/// Strip a statement keyword from a line (case-insensitive), requiring the
/// keyword to be followed by whitespace or end-of-line
fn strip_keyword<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    strip_prefix_ignore_case(line, keyword)
        .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

impl Default for GitGraphSyntaxParser {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commits(nodes: &[SyntaxNode]) -> Vec<&SyntaxNode> {
        nodes
            .iter()
            .filter(|n| matches!(n, SyntaxNode::Node { .. }))
            .collect()
    }

    fn edges(nodes: &[SyntaxNode]) -> Vec<&SyntaxNode> {
        nodes
            .iter()
            .filter(|n| matches!(n, SyntaxNode::Edge { .. }))
            .collect()
    }

    #[test]
    fn test_parse_simple_commits() {
        let parser = GitGraphSyntaxParser::new();
        let input = "gitGraph\n   commit\n   commit\n   commit";
        let nodes = parser.parse(input).unwrap();

        assert_eq!(commits(&nodes).len(), 3);
        assert_eq!(edges(&nodes).len(), 2);
    }

    #[test]
    fn test_parse_with_branches() {
        let parser = GitGraphSyntaxParser::new();
        let input = r#"gitGraph
   commit
   commit
   branch develop
   checkout develop
   commit
   commit"#;
        let nodes = parser.parse(input).unwrap();

        // 4 commits, no branch pseudo-nodes
        assert_eq!(commits(&nodes).len(), 4);
        // 3 parent edges: c1-c2, c2-c3 (fork point), c3-c4
        assert_eq!(edges(&nodes).len(), 3);
    }

    #[test]
    fn test_parse_with_merge() {
        let parser = GitGraphSyntaxParser::new();
        let input = r#"gitGraph
   commit
   branch develop
   checkout develop
   commit
   checkout main
   merge develop"#;
        let nodes = parser.parse(input).unwrap();

        // 2 commits + 1 merge commit
        assert_eq!(commits(&nodes).len(), 3);
        // c1->c2 (fork), c1->merge (parent), c2->merge (merge)
        assert_eq!(edges(&nodes).len(), 3);
    }

    #[test]
    fn test_merge_with_attributes() {
        let parser = GitGraphSyntaxParser::new();
        let input = r#"gitGraph
   commit
   branch develop
   commit
   checkout main
   commit
   merge develop id: "customID" tag: "customTag" type: REVERSE"#;
        let nodes = parser.parse(input).unwrap();

        let merge = nodes.iter().find_map(|n| match n {
            SyntaxNode::Node { id, metadata, .. } if id == "customID" => Some(metadata),
            _ => None,
        });
        let metadata = merge.expect("merge commit with custom id should exist");
        assert_eq!(
            metadata.get("commit_type").map(String::as_str),
            Some("REVERSE")
        );
        assert_eq!(metadata.get("tags").map(String::as_str), Some("customTag"));
    }

    #[test]
    fn test_branch_order_attribute() {
        let parser = GitGraphSyntaxParser::new();
        let input = "gitGraph\n commit\n branch test1 order: 3\n commit\n checkout test1\n commit";
        let nodes = parser.parse(input).unwrap();
        assert_eq!(commits(&nodes).len(), 3);
    }

    #[test]
    fn test_error_checkout_unknown_branch() {
        let parser = GitGraphSyntaxParser::new();
        let err = parser
            .parse("gitGraph\n commit\n checkout doesNotExist")
            .unwrap_err();
        assert!(err.to_string().contains("not yet created"));
    }

    #[test]
    fn test_error_duplicate_branch() {
        let parser = GitGraphSyntaxParser::new();
        let err = parser.parse("gitGraph\n commit\n branch main").unwrap_err();
        assert!(err.to_string().contains("existing branch"));
    }

    #[test]
    fn test_error_merge_self() {
        let parser = GitGraphSyntaxParser::new();
        let err = parser.parse("gitGraph\n commit\n merge main").unwrap_err();
        assert!(err.to_string().contains("itself"));
    }

    #[test]
    fn test_cherry_pick_basic() {
        let parser = GitGraphSyntaxParser::new();
        let input = r#"gitGraph
   commit id: "A"
   branch develop
   commit id: "B"
   checkout main
   commit id: "C"
   cherry-pick id: "B""#;
        let nodes = parser.parse(input).unwrap();
        let tags: Vec<_> = nodes
            .iter()
            .filter_map(|n| match n {
                SyntaxNode::Node { metadata, .. } => metadata.get("tags").cloned(),
                _ => None,
            })
            .collect();
        assert!(tags.iter().any(|t| t == "cherry-pick:B"));
    }

    #[test]
    fn test_multiple_tags() {
        let parser = GitGraphSyntaxParser::new();
        let nodes = parser
            .parse("gitGraph\n commit tag: \"v1.0\" tag: \"rc1\"")
            .unwrap();
        let tags = nodes
            .iter()
            .find_map(|n| match n {
                SyntaxNode::Node { metadata, .. } => metadata.get("tags").cloned(),
                _ => None,
            })
            .unwrap();
        assert_eq!(tags, format!("v1.0{}rc1", TAG_SEPARATOR));
    }

    #[test]
    fn test_commit_msg_does_not_leak_into_attributes() {
        let parser = GitGraphSyntaxParser::new();
        let nodes = parser
            .parse("gitGraph\n commit msg: \"contains tag: v9 and id: x\"")
            .unwrap();
        let node_ids: Vec<_> = nodes
            .iter()
            .filter_map(|n| match n {
                SyntaxNode::Node { id, metadata, .. } => Some((id.clone(), metadata.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(node_ids.len(), 1);
        assert_eq!(node_ids[0].0, "c1");
        assert_eq!(node_ids[0].1.get("tags"), None);
        assert_eq!(
            node_ids[0].1.get("message").map(String::as_str),
            Some("contains tag: v9 and id: x")
        );
    }

    #[test]
    fn test_can_parse() {
        let parser = GitGraphSyntaxParser::new();
        assert!(parser.can_parse("gitGraph\n   commit"));
        assert!(parser.can_parse("commit\n   branch develop"));
        assert!(!parser.can_parse("A --> B"));
    }
}
