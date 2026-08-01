//! Git graph detector implementation
//!
//! Detects git graph diagram syntax patterns.

use crate::core::Detector;
use tracing::{debug, info, trace};

/// Git graph detector implementation
pub struct GitGraphDetector;

impl Default for GitGraphDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl GitGraphDetector {
    pub fn new() -> Self {
        Self
    }
}

impl Detector for GitGraphDetector {
    fn detect(&self, input: &str) -> bool {
        let input = input.trim();
        let input_len = input.len();

        trace!(input_len, "GitGraphDetector::detect called");

        if input.is_empty() {
            debug!("Empty input, detection failed");
            return false;
        }

        // Mermaid requires the gitGraph header, so anchor detection to the
        // first content line: substring scans false-positive on prose and on
        // quoted commit messages in other diagram types.
        if first_content_word_is_gitgraph(input) {
            info!("Detected git graph via header keyword");
            return true;
        }

        trace!("No git graph header detected");
        false
    }

    fn confidence(&self, input: &str) -> f64 {
        let input = input.trim();

        if input.is_empty() {
            return 0.0;
        }

        // Header-anchored: the gitGraph keyword is mandatory in mermaid, and
        // command words like commit/branch/merge appear in prose and in other
        // diagram types' labels far too often to score on.
        if first_content_word_is_gitgraph(input) {
            0.9
        } else {
            0.0
        }
    }

    fn diagram_type(&self) -> &'static str {
        "gitgraph"
    }

    fn patterns(&self) -> Vec<&'static str> {
        vec![
            "gitGraph",
            "git graph",
            "commit",
            "branch",
            "merge",
            "checkout",
            "switch",
        ]
    }
}

/// True when the first content line (skipping blanks, comments, and a YAML
/// frontmatter block) starts with the `gitGraph` keyword.
fn first_content_word_is_gitgraph(input: &str) -> bool {
    let mut lines = input.lines().map(str::trim).peekable();
    // Skip a leading frontmatter block
    if lines.peek() == Some(&"---") {
        lines.next();
        for line in lines.by_ref() {
            if line == "---" {
                break;
            }
        }
    }
    lines
        .find(|l| !l.is_empty() && !l.starts_with("%%"))
        .and_then(|l| l.split_whitespace().next())
        .is_some_and(|w| w.trim_end_matches(':').eq_ignore_ascii_case("gitgraph"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detects_git_graph_keyword() {
        let detector = GitGraphDetector::new();
        assert!(detector.detect("gitGraph"));
        assert!(detector.detect("gitGraph LR:"));
        assert!(detector.detect("gitGraph\n   commit\n   commit"));
        assert!(detector.detect("---\ntitle: T\n---\ngitGraph\n   commit"));
    }

    #[test]
    fn test_confidence_scoring() {
        let detector = GitGraphDetector::new();
        assert!(detector.confidence("gitGraph") > 0.5);
        assert!(detector.confidence("gitGraph\n   commit\n   branch develop") > 0.5);
    }

    #[test]
    fn test_rejects_non_git_graph() {
        let detector = GitGraphDetector::new();
        assert!(!detector.detect("graph TD"));
        assert!(!detector.detect("A --> B"));
        // Header is mandatory: bare git command words are prose, not a diagram
        assert!(!detector.detect("commit\n   branch develop\n   merge main"));
        assert!(!detector.detect("Please commit this to the main branch and then merge it"));
        // gitGraph inside a quoted label elsewhere must not trigger detection
        assert_eq!(
            detector.confidence("graph TD\n  A[\"about gitGraph\"] --> B"),
            0.0
        );
    }
}
