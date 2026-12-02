//! C4 diagram plugin
//!
//! Implements the mermaid C4 diagram family (`C4Context`, `C4Container`,
//! `C4Component`, `C4Dynamic`, `C4Deployment`) as a [`DiagramPipeline`].
//!
//! Syntax (PlantUML-compatible calls):
//!
//! ```text
//! C4Context
//!   title System Context diagram
//!   Enterprise_Boundary(b0, "Bank") {
//!     Person(customer, "Customer", "A customer of the bank.")
//!     System(banking, "Internet Banking System")
//!   }
//!   Rel(customer, banking, "Uses")
//! ```
//!
//! Elements render as boxes with label, `<<type>>` marker and wrapped
//! description; boundaries as captioned enclosing frames; relationships as
//! labeled orthogonal arrows. Layout follows mermaid's own row-flow model
//! (statement order, four shapes per row, boundaries stacked).

mod database;
mod layout;
mod parser;
mod renderer;

pub use database::{
    BoundaryKind, C4Boundary, C4Diagram, C4Element, C4Item, C4Rel, C4Type, ElementClass,
    ElementVariant,
};
pub use parser::C4Parser;
pub use renderer::C4Renderer;

use crate::core::{Diagnostics, DiagramPipeline, RenderConfig};
use anyhow::Result;

/// Pipeline for the `C4Context` diagram type
pub struct C4Pipeline;

impl DiagramPipeline for C4Pipeline {
    fn name(&self) -> &'static str {
        "c4"
    }

    fn description(&self) -> &'static str {
        "C4 diagrams (Context/Container/Component/Dynamic/Deployment)"
    }

    fn headers(&self) -> &'static [&'static str] {
        &[
            "C4Context",
            "C4Container",
            "C4Component",
            "C4Dynamic",
            "C4Deployment",
        ]
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let diagram = C4Parser::new().parse(input, diagnostics)?;
        Ok(C4Renderer::new(*config).render(&diagram, diagnostics))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_all_c4_headers() {
        for header in C4Pipeline.headers() {
            assert!(
                C4Pipeline.confidence(&format!("{}\n  Person(a, \"A\")", header)) > 0.5,
                "should detect {}",
                header
            );
        }
    }

    #[test]
    fn does_not_detect_other_diagrams() {
        assert_eq!(C4Pipeline.confidence("graph LR; A-->B"), 0.0);
        assert_eq!(C4Pipeline.confidence("C4Contexts\n"), 0.0);
        assert_eq!(C4Pipeline.confidence(""), 0.0);
    }

    #[test]
    fn full_pipeline() {
        let input = r#"C4Context
  title Small bank
  Person(customer, "Customer", "A bank customer")
  System(bank, "Banking System")
  Rel(customer, bank, "Uses")
"#;
        let out = C4Pipeline
            .render(input, &RenderConfig::default(), &mut Diagnostics::default())
            .unwrap();
        assert!(out.contains("Small bank"));
        assert!(out.contains("Customer"));
        assert!(out.contains("Banking System"));
        assert!(out.contains("<<person>>"));
        assert!(out.contains("Uses"));
    }
}
