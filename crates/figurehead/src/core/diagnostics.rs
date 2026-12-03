//! The parts of the input that a pipeline skips, and the layout failures
//!
//! A pipeline does not stop at each statement that it cannot use. It skips the
//! statement and records a [`Diagnostic`] in a [`Diagnostics`] list. A layout
//! that breaks a rule (for example, a label without room) also records a
//! `Diagnostic`, of the kind [`DiagnosticKind::Layout`]. The caller
//! owns the list, thus it keeps the skips that came before an error.
//! `figurehead validate` and the WASM function `render_diagram_json` read it.

use std::fmt;

/// The kind of a [`Diagnostic`]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticKind {
    /// The pipeline skipped a part of the input. `figurehead validate` fails.
    Skipped,
    /// The layout breaks a rule, for example a label without room. The
    /// drawing shows all of the input, so `figurehead validate` passes.
    Layout,
}

/// One part of the input that a pipeline skipped, or one layout failure
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    /// The line number in the input (from 1), if the pipeline knows it
    pub line: Option<usize>,
    /// The skipped text. It can be empty.
    pub text: String,
    /// Why the pipeline skipped the text
    pub reason: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "Line {line}: ")?;
        }
        if !self.text.is_empty() {
            write!(f, "'{}': ", self.text)?;
        }
        f.write_str(&self.reason)
    }
}

/// The skips of one pipeline run, in the order that they occurred
///
/// # Example
/// ```
/// use figurehead::core::Diagnostics;
/// use figurehead::plugins::Orchestrator;
///
/// let mut diagnostics = Diagnostics::default();
/// let output = Orchestrator::with_all_plugins()
///     .process_with("classDiagram\nclass A\n@@@ x\n", &mut diagnostics)
///     .unwrap();
/// assert!(output.contains('A'));
/// assert_eq!(diagnostics.items().len(), 1);
/// assert_eq!(diagnostics.items()[0].text, "@@@ x");
/// ```
#[derive(Debug, Default)]
pub struct Diagnostics {
    items: Vec<Diagnostic>,
}

impl Diagnostics {
    /// The skips, in the order that they occurred
    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    /// Add a skip. This writes no log event.
    ///
    /// A pipeline outside this crate uses this method. A plugin in this crate
    /// uses the `skip!` macro, which also writes the log event.
    ///
    /// # Example
    /// ```
    /// use figurehead::core::{Diagnostic, DiagnosticKind, Diagnostics};
    ///
    /// let mut diagnostics = Diagnostics::default();
    /// diagnostics.push(Diagnostic {
    ///     kind: DiagnosticKind::Skipped,
    ///     line: Some(2),
    ///     text: "bad".to_string(),
    ///     reason: "not valid".to_string(),
    /// });
    /// assert_eq!(diagnostics.items()[0].to_string(), "Line 2: 'bad': not valid");
    /// ```
    pub fn push(&mut self, diagnostic: Diagnostic) {
        self.items.push(diagnostic);
    }

    /// Add the layout failures of one diagram: `(text, reason)` for each.
    /// Writes one `warn!` event for the diagram, without `skipped = true`.
    pub(crate) fn layout(&mut self, failures: impl IntoIterator<Item = (String, String)>) {
        let before = self.items.len();
        self.items
            .extend(failures.into_iter().map(|(text, reason)| Diagnostic {
                kind: DiagnosticKind::Layout,
                line: None,
                text,
                reason,
            }));
        let added = &self.items[before..];
        if !added.is_empty() {
            let list: Vec<String> = added.iter().map(ToString::to_string).collect();
            tracing::warn!(
                layout_failures = added.len(),
                "the layout has {} failures: {}",
                added.len(),
                list.join("; ")
            );
        }
    }
}

/// The reason for a statement that the parser of `kind` cannot read
pub(crate) fn invalid_statement(kind: &str) -> String {
    format!("not a valid {kind} statement")
}

/// Record a skipped part of the input, and write one `warn!` event for it.
///
/// `skip!(diagnostics, line, text, reason)`: `line` is an `Option<usize>`,
/// `text` and `reason` are `Display` values. The event has the field
/// `skipped = true` and the module of the caller as its target, thus a log
/// filter for a plugin module also shows its skips.
macro_rules! skip {
    ($diagnostics:expr, $line:expr, $text:expr, $reason:expr $(,)?) => {{
        let diagnostic = $crate::core::Diagnostic {
            kind: $crate::core::DiagnosticKind::Skipped,
            line: $line,
            text: ::std::string::ToString::to_string(&$text),
            reason: ::std::string::ToString::to_string(&$reason),
        };
        ::tracing::warn!(
            skipped = true,
            line = diagnostic.line,
            statement = %diagnostic.text,
            "{}",
            diagnostic.reason
        );
        $diagnostics.push(diagnostic);
    }};
}
pub(crate) use skip;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_shows_the_known_parts() {
        let mut diagnostics = Diagnostics::default();
        skip!(diagnostics, Some(3), "a b", "bad statement");
        skip!(diagnostics, None, "", "stray '}'");
        let text: Vec<String> = diagnostics.items().iter().map(|d| d.to_string()).collect();
        assert_eq!(text, ["Line 3: 'a b': bad statement", "stray '}'"]);
    }

    #[test]
    fn layout_failures_have_their_own_kind() {
        let mut diagnostics = Diagnostics::default();
        skip!(diagnostics, None, "x", "bad");
        diagnostics.layout([("A to B".to_string(), "no room".to_string())]);
        let kinds: Vec<DiagnosticKind> = diagnostics.items().iter().map(|d| d.kind).collect();
        assert_eq!(kinds, [DiagnosticKind::Skipped, DiagnosticKind::Layout]);
    }
}
