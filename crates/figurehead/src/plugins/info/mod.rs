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

use crate::core::{header_confidence, Diagnostics, DiagramPipeline, RenderConfig, Source};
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
        _diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        parse(input)?;
        Ok(format!("v{}", env!("CARGO_PKG_VERSION")))
    }
}

/// Validate the info markup: `info` header plus an optional `showInfo`.
///
/// Accessibility statements and unknown trailing lines are tolerated
/// (parse-and-ignore) since they cannot affect the rendered version string.
fn parse(input: &str) -> Result<()> {
    let source = Source::new(input);
    let (header_no, header) = content_lines(&source)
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
    match words.next() {
        None | Some("showInfo") => {}
        Some(other) => bail!(
            "Line {}: unexpected token after 'info' header: '{}'",
            header_no,
            other
        ),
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
