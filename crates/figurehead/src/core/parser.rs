//! Core parser trait for diagram markup
//!
//! This trait defines the interface for parsing diagram markup language
//! into structured data that can be stored in a database.

use anyhow::Result;

use super::{Database, Diagnostics};

/// Core trait for diagram parsers
///
/// This trait represents the parsing layer that converts diagram markup
/// into structured data. Each diagram type has its own parser implementation.
///
/// # Example
/// ```
/// use figurehead::core::{Parser, Database};
/// use figurehead::plugins::flowchart::{FlowchartParser, FlowchartDatabase};
///
/// let parser = FlowchartParser::new();
/// let mut db = FlowchartDatabase::new();
/// parser.parse("A --> B", &mut db).unwrap();
/// ```
pub trait Parser<D: Database>: Send + Sync {
    /// Parse diagram markup into the provided database
    ///
    /// The parser records each statement that it skips in `diagnostics`.
    fn parse_with(
        &self,
        input: &str,
        database: &mut D,
        diagnostics: &mut Diagnostics,
    ) -> Result<()>;

    /// Parse diagram markup into the provided database
    ///
    /// Only the log shows the skipped statements.
    fn parse(&self, input: &str, database: &mut D) -> Result<()> {
        self.parse_with(input, database, &mut Diagnostics::default())
    }

    /// Get the name of this parser
    fn name(&self) -> &'static str;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::flowchart::*;

    #[test]
    fn test_diagram_parser_trait_exists() {
        // This test ensures we have the DiagramParser trait
        let parser = FlowchartParser::new();
        assert_eq!(parser.name(), "flowchart");
    }

    #[test]
    fn test_basic_parsing() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser.parse("A --> B", &mut database).unwrap();
        assert_eq!(database.node_count(), 2);
        assert_eq!(database.edge_count(), 1);
    }
}
