//! Info diagram plugin
//!
//! Implements the mermaid `info` diagram type as a [`DiagramPipeline`].
//!
//! Syntax:
//!
//! ```text
//! info [showInfo]
//! ```
//!
//! Mermaid registers `info` as a real diagram that renders the version string
//! (`v11.x.x`); figurehead mirrors that with its own crate version. The
//! optional `showInfo` keyword is accepted on the header line or on a
//! following line, matching the upstream langium grammar.

use crate::core::{
    header_confidence, invalid_statement, skip, skip_accessibility, strip_keyword, Diagnostics,
    DiagramPipeline, RenderConfig, Source, SourceLine,
};
use crate::plugins::pie::{content_lines, first_content_word};
use anyhow::{anyhow, bail, Result};

/// Pipeline for the `info` diagram type
pub struct InfoPipeline;

impl DiagramPipeline for InfoPipeline {
    fn name(&self) -> &'static str {
        "info"
    }

    fn description(&self) -> &'static str {
        "Version info"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["info"]
    }

    fn confidence(&self, input: &str) -> f64 {
        header_confidence(&first_content_word(input), self.headers())
    }

    fn render(
        &self,
        input: &str,
        _config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        parse(input, diagnostics)?;
        Ok(format!("v{}", env!("CARGO_PKG_VERSION")))
    }
}

/// Validate the info markup: `info` header plus an optional `showInfo`.
///
/// A title and accessibility statements are valid, and the output does not
/// show them. Each other line goes to `diagnostics`.
fn parse(input: &str, diagnostics: &mut Diagnostics) -> Result<()> {
    let source = Source::new(input);
    let mut lines = content_lines(&source);
    let (header_no, header) = lines
        .next()
        .map(|line| (line.number, line.text))
        .ok_or_else(|| anyhow!("Empty input: expected 'info' header"))?;
    let mut words = header.split_whitespace();
    if words.next() != Some("info") {
        bail!(
            "Line {}: expected 'info' header, found '{}'",
            header_no,
            header
        );
    }
    let mut show_info = match words.next() {
        None => false,
        Some("showInfo") => true,
        Some(other) => bail!(
            "Line {}: unexpected token after 'info' header: '{}'",
            header_no,
            other
        ),
    };
    let lines: Vec<SourceLine> = lines.collect();
    let kept: Vec<usize> = skip_accessibility(lines.iter().copied())
        .map(|line| line.number)
        .collect();
    // Mermaid accepts `showInfo` only before the title and accessibility lines.
    let mut seen_title = false;
    for line in &lines {
        let text = line.text.trim();
        if !kept.contains(&line.number)
            || strip_keyword(text, "title", char::is_whitespace).is_some()
        {
            seen_title = true;
        } else if text == "showInfo" && !show_info && !seen_title {
            show_info = true;
        } else {
            skip!(
                diagnostics,
                Some(line.number),
                text,
                invalid_statement("info")
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version() -> String {
        format!("v{}", env!("CARGO_PKG_VERSION"))
    }

    #[test]
    fn renders_version() {
        let out = InfoPipeline
            .render(
                "info",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert_eq!(out, version());
    }

    #[test]
    fn show_info_accepted_inline_and_on_next_line() {
        let config = RenderConfig::default();
        assert_eq!(
            InfoPipeline
                .render("info showInfo", &config, &mut Diagnostics::default())
                .unwrap(),
            version()
        );
        assert_eq!(
            InfoPipeline
                .render("info\nshowInfo\n", &config, &mut Diagnostics::default())
                .unwrap(),
            version()
        );
    }

    #[test]
    fn rejects_unknown_header_token() {
        assert!(InfoPipeline
            .render(
                "info nonsense",
                &RenderConfig::default(),
                &mut Diagnostics::default()
            )
            .is_err());
    }

    #[test]
    fn detects_info_header() {
        assert!(InfoPipeline.confidence("info") > 0.5);
        assert!(InfoPipeline.confidence("info showInfo") > 0.5);
        assert_eq!(InfoPipeline.confidence("infographic"), 0.0);
        assert_eq!(InfoPipeline.confidence("graph LR; A-->B"), 0.0);
    }

    #[test]
    fn tolerates_comments_and_frontmatter() {
        let input = "---\ntitle: x\n---\n%% comment\ninfo\n";
        assert_eq!(
            InfoPipeline
                .render(input, &RenderConfig::default(), &mut Diagnostics::default())
                .unwrap(),
            version()
        );
    }
}
