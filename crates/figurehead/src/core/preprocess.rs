//! Central mermaid text preprocessing stage
//!
//! Mirrors mermaid.js `preprocessDiagram` (packages/mermaid/src/preprocess.ts):
//!
//! 1. Normalize line endings (`\r\n` / `\r` → `\n`)
//! 2. Extract a YAML frontmatter block (`---` delimited, at the top) capturing
//!    `title:`, `displayMode:` and the raw `config:` sub-block
//! 3. Extract `%%{init: ...}%%` directives (captured raw, stripped from text)
//! 4. Strip `%%` comment lines (except directive lines containing `%%{`)
//! 5. Trim trailing whitespace on each line
//!
//! Each removed line stays as a blank line. Thus the line numbers of the
//! cleaned text and of the input are the same.
//!
//! The cleaned text is what detectors and parsers should receive. Inputs
//! without frontmatter, directives, comments or CRLF pass through with their
//! line content unchanged, so existing plugin behavior is preserved.

use super::{pad_text, text_cells};
use tracing::{debug, span, trace, Level};

/// Result of preprocessing mermaid markup
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreprocessResult {
    /// Cleaned diagram text. Frontmatter, directives and comments are blank lines.
    pub text: String,
    /// Diagram title from frontmatter (`title:`), if present
    pub title: Option<String>,
    /// `displayMode:` scalar from frontmatter, if present (legacy gantt compact mode)
    pub display_mode: Option<String>,
    /// Raw text of the frontmatter `config:` block, if present (not interpreted yet)
    pub raw_config: Option<String>,
    /// Raw contents of `%%{ ... }%%` directives, in source order
    pub raw_directives: Vec<String>,
}

/// Preprocess mermaid markup before detection and parsing.
///
/// See the module docs for the exact pipeline. This function never fails:
/// malformed frontmatter or directives degrade gracefully (frontmatter without
/// an end delimiter is left in place; an unterminated `%%{` directive consumes
/// to the end of input, matching mermaid's `directiveRegex`).
///
/// # Example
/// ```
/// use figurehead::core::preprocess;
///
/// let input = "---\ntitle: My Chart\n---\n%%{init: {\"theme\":\"dark\"}}%%\nflowchart TD\n  %% comment\n  A --> B\n";
/// let result = preprocess(input);
/// assert_eq!(result.title.as_deref(), Some("My Chart"));
/// assert_eq!(result.raw_directives.len(), 1);
/// assert_eq!(result.text, "\n\n\n\nflowchart TD\n\n  A --> B\n");
/// ```
pub fn preprocess(input: &str) -> PreprocessResult {
    let preprocess_span = span!(Level::DEBUG, "preprocess", input_len = input.len());
    let _enter = preprocess_span.enter();

    trace!("Starting preprocessing");

    // Step 1: remove a byte order mark, then normalize line endings
    // (mermaid cleanupText: /\r\n?/g -> '\n')
    let normalized = normalize_line_endings(input.trim_start_matches('\u{feff}'));

    // Step 2: frontmatter
    let (text, frontmatter) = extract_frontmatter(&normalized);

    // Step 3: directives
    let (text, raw_directives) = extract_directives(&text);

    // Steps 4 and 5: comment lines (mermaid cleanupComments) and trailing whitespace
    let text = clean_lines(&text);

    let (title, display_mode, raw_config) = match frontmatter {
        Some(fm) => (fm.title, fm.display_mode, fm.raw_config),
        None => (None, None, None),
    };

    debug!(
        output_len = text.len(),
        has_title = title.is_some(),
        directive_count = raw_directives.len(),
        "Preprocessing completed"
    );

    PreprocessResult {
        text,
        title,
        display_mode,
        raw_config,
        raw_directives,
    }
}

/// Prepend a centered title line (plus a blank separator line) above rendered
/// diagram output.
///
/// The title is centered over the widest output line (measured with
/// `unicode-width`). A `None` or blank title returns the output unchanged.
pub fn prepend_title(output: &str, title: Option<&str>) -> String {
    let title = match title.map(str::trim) {
        Some(t) if !t.is_empty() => t,
        _ => return output.to_string(),
    };

    let title_width = text_cells(title);
    let max_line_width = output
        .lines()
        .map(|line| text_cells(line.trim_end()))
        .max()
        .unwrap_or(0);
    let padding = max_line_width.saturating_sub(title_width) / 2;

    format!(
        "{}{}\n\n{}",
        " ".repeat(padding),
        pad_text(title, 0),
        output
    )
}

/// Frontmatter metadata extracted from the leading `---` block
#[derive(Debug, Default)]
struct Frontmatter {
    title: Option<String>,
    display_mode: Option<String>,
    raw_config: Option<String>,
}

fn normalize_line_endings(input: &str) -> String {
    if input.contains('\r') {
        input.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        input.to_string()
    }
}

/// Extract a Jekyll-style frontmatter block at the top of the text.
///
/// This rule accepts more than mermaid's `frontMatterRegex`:
/// - Blank lines can come before the block.
/// - The `---` delimiters can have indentation.
/// - A `---` with the same indentation as the opening one closes the block.
///   If there is none, a `---` with other indentation closes it.
/// - If there is no closing `---`, the first `...` line (the YAML end marker)
///   closes the block.
///
/// Without an end delimiter, the text does not change.
fn extract_frontmatter(text: &str) -> (String, Option<Frontmatter>) {
    let lines: Vec<&str> = text.split('\n').collect();
    let open = lines
        .iter()
        .position(|line| !line.trim().is_empty())
        .filter(|&open| lines[open].trim() == "---");
    let close = open.and_then(|open| {
        let mut rest = open + 1..lines.len();
        rest.clone()
            .find(|&i| lines[i].trim_end() == lines[open].trim_end())
            .or_else(|| rest.clone().find(|&i| lines[i].trim() == "---"))
            .or_else(|| rest.find(|&i| lines[i].trim() == "..."))
    });
    let (Some(open), Some(close)) = (open, close) else {
        return (text.to_string(), None);
    };

    // Top-level keys have the same indentation as the first YAML line.
    let indent = lines[open + 1..close]
        .iter()
        .find(|line| !line.trim().is_empty())
        .map_or("", |line| &line[..line.len() - line.trim_start().len()]);
    let yaml_lines: Vec<&str> = lines[open + 1..close]
        .iter()
        .map(|line| line.strip_prefix(indent).unwrap_or(line))
        .collect();
    let remainder = "\n".repeat(close + 1) + &lines[close + 1..].join("\n");

    (remainder, Some(parse_frontmatter_yaml(&yaml_lines)))
}

/// Hand-parse the tiny YAML subset mermaid supports in frontmatter:
/// top-level scalar `title:` / `displayMode:`, and a `config:` block whose
/// nested lines are kept as raw text.
fn parse_frontmatter_yaml(lines: &[&str]) -> Frontmatter {
    let mut fm = Frontmatter::default();
    let mut config_lines: Vec<String> = Vec::new();
    let mut in_config = false;

    for line in lines {
        let is_top_level = !line.starts_with(' ') && !line.starts_with('\t');

        if in_config {
            if is_top_level && !line.trim().is_empty() {
                in_config = false;
            } else {
                config_lines.push(line.trim_end().to_string());
                continue;
            }
        }

        if !is_top_level {
            // Nested line outside a config block: ignore (unknown structure)
            continue;
        }

        if let Some(value) = top_level_scalar(line, "title") {
            if !value.is_empty() {
                fm.title = Some(value);
            }
        } else if let Some(value) = top_level_scalar(line, "displayMode") {
            if !value.is_empty() {
                fm.display_mode = Some(value);
            }
        } else if let Some(inline) = top_level_value(line, "config") {
            in_config = true;
            if !inline.is_empty() {
                config_lines.push(inline.to_string());
            }
        }
    }

    // Drop trailing blank lines from the captured config block
    while config_lines.last().is_some_and(|l| l.trim().is_empty()) {
        config_lines.pop();
    }
    if !config_lines.is_empty() {
        fm.raw_config = Some(config_lines.join("\n"));
    }

    fm
}

/// Parse a top-level `key: value` scalar line, returning the unquoted value
fn top_level_scalar(line: &str, key: &str) -> Option<String> {
    top_level_value(line, key).map(unquote)
}

/// Parse a top-level `key: value` line, returning the trimmed value
fn top_level_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(key)?.trim_start().strip_prefix(':')?;
    // YAML requires a space (or end of line) after the colon
    (rest.is_empty() || rest.starts_with([' ', '\t'])).then(|| rest.trim())
}

/// Strip a single pair of matching surrounding quotes, if present
fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 {
        let (first, last) = (bytes[0], bytes[bytes.len() - 1]);
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return value[1..value.len() - 1].to_string();
        }
    }
    value.to_string()
}

/// Extract `%%{ ... }%%` directives, returning the text with directives
/// removed plus the raw directive contents in source order. The line breaks
/// in a directive stay in the text.
///
/// Like mermaid's `directiveRegex`, an unterminated `%%{` consumes to the end
/// of the input.
fn extract_directives(text: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut directives = Vec::new();
    let mut rest = text;

    while let Some(start) = rest.find("%%{") {
        out.push_str(&rest[..start]);
        let body = &rest[start + 3..];
        match body.find("}%%") {
            Some(end) => {
                directives.push(body[..end].trim().to_string());
                out.extend(body[..end].matches('\n'));
                rest = &body[end + 3..];
            }
            None => {
                directives.push(body.trim().to_string());
                rest = "";
            }
        }
    }
    out.push_str(rest);

    (out, directives)
}

/// Make each `%%` comment line blank, and trim trailing whitespace on the others.
///
/// Mirrors mermaid's `cleanupComments` (`/^\s*%%(?!{)[^\n]+\n?/gm`), plus one
/// tolerance: a bare `%%` line is also removed (mermaid's grammars accept it,
/// but not all figurehead parsers do).
fn clean_lines(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let trimmed = line.trim_start();
            if trimmed.starts_with("%%") && !trimmed.starts_with("%%{") {
                ""
            } else {
                line.trim_end()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- passthrough behavior ---

    #[test]
    fn plain_input_is_unchanged() {
        let input = "flowchart TD\n  A --> B\n";
        let result = preprocess(input);
        assert_eq!(result.text, input);
        assert_eq!(result.title, None);
        assert_eq!(result.display_mode, None);
        assert_eq!(result.raw_config, None);
        assert!(result.raw_directives.is_empty());
    }

    #[test]
    fn plain_input_without_trailing_newline_is_unchanged() {
        let input = "graph TD; A-->B;";
        assert_eq!(preprocess(input).text, input);
    }

    #[test]
    fn empty_input() {
        let result = preprocess("");
        assert_eq!(result.text, "");
        assert_eq!(result.title, None);
    }

    #[test]
    fn indented_input_preserves_line_indentation() {
        let input = "    graph TD\n    A --> B\n";
        assert_eq!(preprocess(input).text, input);
    }

    // --- line ending normalization ---

    #[test]
    fn crlf_is_normalized() {
        let result = preprocess("flowchart TD\r\n  A --> B\r\n");
        assert_eq!(result.text, "flowchart TD\n  A --> B\n");
    }

    #[test]
    fn lone_cr_is_normalized() {
        let result = preprocess("flowchart TD\r  A --> B\r");
        assert_eq!(result.text, "flowchart TD\n  A --> B\n");
    }

    // --- frontmatter ---

    #[test]
    fn frontmatter_title_extracted() {
        let input = "---\ntitle: My Chart\n---\nflowchart TD\n  A --> B\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("My Chart"));
        assert_eq!(result.text, "\n\n\nflowchart TD\n  A --> B\n");
    }

    #[test]
    fn frontmatter_quoted_title_unquoted() {
        let input = "---\ntitle: \"Order: Flow\"\n---\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("Order: Flow"));
    }

    #[test]
    fn frontmatter_single_quoted_title() {
        let input = "---\ntitle: 'Animal example'\n---\nclassDiagram\n  class Animal\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("Animal example"));
    }

    #[test]
    fn frontmatter_display_mode_extracted() {
        let input = "---\ndisplayMode: compact\n---\ngantt\n";
        let result = preprocess(input);
        assert_eq!(result.display_mode.as_deref(), Some("compact"));
        assert_eq!(result.title, None);
    }

    #[test]
    fn frontmatter_config_captured_raw() {
        let input =
            "---\ntitle: Animal example\nconfig:\n  theme: dark\n  fontSize: 12\n---\nclassDiagram\n  class Animal\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("Animal example"));
        assert_eq!(
            result.raw_config.as_deref(),
            Some("  theme: dark\n  fontSize: 12")
        );
        assert_eq!(result.text, "\n\n\n\n\n\nclassDiagram\n  class Animal\n");
    }

    #[test]
    fn frontmatter_config_before_title() {
        let input = "---\nconfig:\n  theme: forest\ntitle: After Config\n---\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("After Config"));
        assert_eq!(result.raw_config.as_deref(), Some("  theme: forest"));
    }

    #[test]
    fn frontmatter_delimiters_with_trailing_whitespace() {
        let input = "---  \ntitle: Padded\n---\t\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("Padded"));
        assert_eq!(result.text, "\n\n\ngraph TD\nA-->B\n");
    }

    #[test]
    fn frontmatter_after_leading_blank_lines() {
        let input = "\n\n---\ntitle: Tolerant\n---\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("Tolerant"));
        assert_eq!(result.text, "\n\n\n\n\ngraph TD\nA-->B\n");
    }

    #[test]
    fn unclosed_frontmatter_left_in_place() {
        let input = "---\ntitle: Broken\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.title, None);
        // Text preserved (modulo whitespace tidying)
        assert!(result.text.contains("title: Broken"));
        assert!(result.text.contains("graph TD"));
    }

    #[test]
    fn frontmatter_can_be_indented() {
        let input = "  ---\n  title: Yes\n  config:\n    theme: dark\n  ---\ngraph TD\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("Yes"));
        assert_eq!(result.raw_config.as_deref(), Some("  theme: dark"));
        assert_eq!(result.text, "\n\n\n\n\ngraph TD\n");

        let result = preprocess("  ---\ntitle: Mixed\n---\ngraph TD\n");
        assert_eq!(result.title.as_deref(), Some("Mixed"));
    }

    #[test]
    fn indented_frontmatter_keys_are_relative_to_the_block() {
        let input = "    ---\n    config:\n      title: Nested\n      theme: dark\n    title: Top\n    displayMode: compact\n    ---\n    graph TD\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("Top"));
        assert_eq!(result.display_mode.as_deref(), Some("compact"));
        assert_eq!(
            result.raw_config.as_deref(),
            Some("  title: Nested\n  theme: dark")
        );
        assert_eq!(result.text, "\n\n\n\n\n\n\n    graph TD\n");
    }

    #[test]
    fn only_the_first_text_line_can_open_frontmatter() {
        for input in [
            "graph LR\n---\ntitle: No\n---\nA --- B\n",
            "graph LR\n  ---\n  title: No\n  ---\n  A --- B\n",
            "graph LR\nA\n---\nB\n...\n",
            // A delimiter has no other text on its line.
            "--- text\ntitle: No\n---\ngraph LR\n",
            "  --- text\n  title: No\n  ---\ngraph LR\n",
            "----\ntitle: No\n----\ngraph LR\n",
            "A --- B\ntitle: No\n---\n",
        ] {
            let result = preprocess(input);
            assert_eq!(result.title, None, "{input:?}");
            assert_eq!(result.text, input);
        }
    }

    #[test]
    fn frontmatter_without_end_delimiter_does_not_change() {
        for input in [
            "---\ntitle: No\ngraph LR\nA --- B\n",
            "  ---\n  title: No\n  graph LR\n  A --- B\n",
            "---\ntitle: No\n--- text\n... text\ngraph LR\n",
            "---",
        ] {
            let result = preprocess(input);
            assert_eq!(result.title, None, "{input:?}");
            assert_eq!(result.text, input);
        }
    }

    #[test]
    fn frontmatter_after_byte_order_mark() {
        let result = preprocess("\u{feff}---\ntitle: BOM\n---\ngraph TD\n");
        assert_eq!(result.title.as_deref(), Some("BOM"));
        assert_eq!(result.text, "\n\n\ngraph TD\n");
    }

    #[test]
    fn dots_close_frontmatter_only_without_closing_dashes() {
        let result = preprocess("---\ntitle: Dots\n...\nkanban\n");
        assert_eq!(result.title.as_deref(), Some("Dots"));
        assert_eq!(result.text, "\n\n\nkanban\n");

        let result = preprocess("---\ntitle: Dots\n...\n---\nkanban\n");
        assert_eq!(result.text, "\n\n\n\nkanban\n");
    }

    #[test]
    fn dots_have_no_effect_on_frontmatter_with_closing_dashes() {
        // `...` after the block
        let result = preprocess("---\ntitle: T\n---\nkanban\n  a[x]\n...\n  b[y]\n");
        assert_eq!(result.title.as_deref(), Some("T"));
        assert_eq!(result.text, "\n\n\nkanban\n  a[x]\n...\n  b[y]\n");

        // `...` in the block: the keys after it are still frontmatter
        let result = preprocess("---\ndisplayMode: compact\n...\ntitle: T\n---\ngantt\n");
        assert_eq!(result.display_mode.as_deref(), Some("compact"));
        assert_eq!(result.title.as_deref(), Some("T"));
        assert_eq!(result.text, "\n\n\n\n\ngantt\n");
    }

    #[test]
    fn dashes_with_other_indentation_do_not_close_frontmatter() {
        let block = "---\ntitle: T\nconfig:\n  themeCSS: |\n    ---\n  theme: dark\n---\n";
        for (input, body) in [
            (format!("{block}pie\n"), "pie\n"),
            (format!("\u{feff}{block}pie\n"), "pie\n"),
            (
                format!("  {}\n  pie\n", block.trim_end().replace('\n', "\n  ")),
                "  pie\n",
            ),
        ] {
            let result = preprocess(&input);
            assert_eq!(result.title.as_deref(), Some("T"), "{input:?}");
            assert_eq!(
                result.raw_config.as_deref(),
                Some("  themeCSS: |\n    ---\n  theme: dark")
            );
            assert_eq!(result.text, format!("{}{body}", "\n".repeat(7)));
        }
    }

    #[test]
    fn frontmatter_accepts_indented_keys_and_a_space_before_the_colon() {
        let result = preprocess("---\n  title : T\n  config :\n    theme: dark\n---\npie\n");
        assert_eq!(result.title.as_deref(), Some("T"));
        assert_eq!(result.raw_config.as_deref(), Some("  theme: dark"));
    }

    #[test]
    fn empty_frontmatter_block() {
        let input = "---\n---\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.title, None);
        assert_eq!(result.text, "\n\ngraph TD\nA-->B\n");
    }

    #[test]
    fn frontmatter_empty_title_is_none() {
        let input = "---\ntitle:\n---\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.title, None);
    }

    #[test]
    fn frontmatter_unknown_keys_ignored() {
        let input = "---\nauthor: someone\ntitle: Known\nother: thing\n---\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("Known"));
    }

    #[test]
    fn title_prefix_key_not_confused() {
        // 'titleFoo:' must not match 'title'
        let input = "---\ntitleFoo: nope\n---\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.title, None);
    }

    #[test]
    fn frontmatter_with_crlf() {
        let input = "---\r\ntitle: CRLF Chart\r\n---\r\ngraph TD\r\nA-->B\r\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("CRLF Chart"));
        assert_eq!(result.text, "\n\n\ngraph TD\nA-->B\n");
    }

    // --- directives ---

    #[test]
    fn init_directive_extracted() {
        let input = "%%{init: {\"theme\": \"dark\"}}%%\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.raw_directives, vec!["init: {\"theme\": \"dark\"}"]);
        assert_eq!(result.text, "\ngraph TD\nA-->B\n");
    }

    #[test]
    fn multiline_directive_extracted() {
        let input = "%%{\n  init: {\n    \"theme\": \"forest\"\n  }\n}%%\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.raw_directives.len(), 1);
        assert!(result.raw_directives[0].contains("forest"));
        assert_eq!(result.text, "\n\n\n\n\ngraph TD\nA-->B\n");
    }

    #[test]
    fn multiple_directives_extracted_in_order() {
        let input =
            "%%{init: {\"theme\":\"dark\"}}%%\n%%{wrap}%%\nsequenceDiagram\nAlice->>Bob: Hi\n";
        let result = preprocess(input);
        assert_eq!(result.raw_directives.len(), 2);
        assert!(result.raw_directives[0].starts_with("init:"));
        assert_eq!(result.raw_directives[1], "wrap");
        assert_eq!(result.text, "\n\nsequenceDiagram\nAlice->>Bob: Hi\n");
    }

    #[test]
    fn directive_mid_document() {
        let input = "graph LR\n%%{init: {\"theme\":\"dark\"}}%%\na-->b\n";
        let result = preprocess(input);
        assert_eq!(result.raw_directives.len(), 1);
        assert_eq!(result.text, "graph LR\n\na-->b\n");
    }

    #[test]
    fn unterminated_directive_consumes_to_end() {
        // Matches mermaid's directiveRegex behavior
        let input = "%%{init: {\"theme\":\"dark\"}\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.raw_directives.len(), 1);
        assert_eq!(result.text, "");
    }

    // --- comments ---

    #[test]
    fn comment_lines_stripped() {
        let input = "sequenceDiagram\n  %% Alice->>Bob: old msg\n  Alice->>Bob: Hi\n";
        let result = preprocess(input);
        assert_eq!(result.text, "sequenceDiagram\n\n  Alice->>Bob: Hi\n");
    }

    #[test]
    fn bare_comment_marker_stripped() {
        let input = "graph TD\n%%\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.text, "graph TD\n\nA-->B\n");
    }

    #[test]
    fn inline_percent_not_stripped() {
        // Only lines *starting* with %% are comments
        let input = "graph TD\nA[100%% done]-->B\n";
        let result = preprocess(input);
        assert_eq!(result.text, input);
    }

    #[test]
    fn leading_comment_before_header_stripped() {
        let input = "%% top comment\nclassDiagram\n  class Animal\n";
        let result = preprocess(input);
        assert_eq!(result.text, "\nclassDiagram\n  class Animal\n");
    }

    // --- whitespace tidying ---

    #[test]
    fn trailing_whitespace_trimmed_per_line() {
        let input = "graph TD   \nA-->B\t\n";
        let result = preprocess(input);
        assert_eq!(result.text, "graph TD\nA-->B\n");
    }

    #[test]
    fn leading_blank_lines_kept() {
        let input = "\n\n\ngraph TD\nA-->B\n";
        let result = preprocess(input);
        assert_eq!(result.text, "\n\n\ngraph TD\nA-->B\n");
    }

    // --- everything combined ---

    #[test]
    fn full_roadmap_example() {
        let input = "---\ntitle: My Chart\n---\n%%{init: {\"theme\":\"dark\"}}%%\nflowchart TD\n  %% comment\n  A --> B\n";
        let result = preprocess(input);
        assert_eq!(result.title.as_deref(), Some("My Chart"));
        assert_eq!(result.raw_directives, vec!["init: {\"theme\":\"dark\"}"]);
        assert_eq!(result.text, "\n\n\n\nflowchart TD\n\n  A --> B\n");
    }

    #[test]
    fn preprocess_is_idempotent() {
        let input = "---\ntitle: Once\n---\n%%{init: {}}%%\ngraph TD\n%% c\nA-->B\n";
        let once = preprocess(input);
        let twice = preprocess(&once.text);
        assert_eq!(once.text, twice.text);
        assert_eq!(twice.title, None);
        assert!(twice.raw_directives.is_empty());
    }

    // --- prepend_title ---

    #[test]
    fn prepend_title_centers_over_widest_line() {
        let output = "+-------------------+\n|       node        |\n+-------------------+\n";
        let titled = prepend_title(output, Some("Hi"));
        let first_line = titled.lines().next().unwrap();
        // Widest line is 21 columns; "Hi" is 2 → padding (21-2)/2 = 9
        assert_eq!(first_line, "         Hi");
        // Blank separator line
        assert_eq!(titled.lines().nth(1).unwrap(), "");
        assert!(titled.ends_with(output));
    }

    #[test]
    fn prepend_title_none_is_noop() {
        let output = "diagram\n";
        assert_eq!(prepend_title(output, None), output);
    }

    #[test]
    fn prepend_title_blank_is_noop() {
        let output = "diagram\n";
        assert_eq!(prepend_title(output, Some("   ")), output);
    }

    #[test]
    fn prepend_title_wider_than_output() {
        let output = "ab\n";
        let titled = prepend_title(output, Some("A Very Long Title"));
        assert_eq!(titled, "A Very Long Title\n\nab\n");
    }

    #[test]
    fn prepend_title_unicode_width() {
        // "日本" is 4 columns wide
        let output = "----------\n";
        let titled = prepend_title(output, Some("日本"));
        let first_line = titled.lines().next().unwrap();
        assert_eq!(first_line, "   日本");
    }
}
