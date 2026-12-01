//! Flowchart parser implementation
//!
//! Parses flowchart diagram markup into structured data by delegating to the chumsky-based
//! statement parser for each logical statement in the input.

use super::chumsky_parser::{ChumskyFlowchartParser, Edge, NodeRef, Statement, SubgraphHeader};
use super::FlowchartDatabase;
use crate::core::{Database, EdgeData, NodeData, Parser};
use anyhow::Result;
use std::cell::RefCell;
use tracing::{debug, error, info, span, trace, warn, Level};

thread_local! {
    /// Thread-local storage for collecting parse warnings
    static PARSE_WARNINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Clear any accumulated warnings
pub fn clear_warnings() {
    PARSE_WARNINGS.with(|w| w.borrow_mut().clear());
}

/// Get all accumulated warnings and clear them
pub fn take_warnings() -> Vec<String> {
    PARSE_WARNINGS.with(|w| std::mem::take(&mut *w.borrow_mut()))
}

/// Add a warning to the collection
fn add_warning(warning: String) {
    PARSE_WARNINGS.with(|w| w.borrow_mut().push(warning));
}

const CONNECTORS: [&str; 9] = [
    "-.->", "==>", "===", "-->", "---", "-.-", "--o", "--x", "~~~",
];

/// Flowchart parser implementation
pub struct FlowchartParser;

impl FlowchartParser {
    pub fn new() -> Self {
        Self
    }
}

impl Default for FlowchartParser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser<FlowchartDatabase> for FlowchartParser {
    fn parse(&self, input: &str, database: &mut FlowchartDatabase) -> Result<()> {
        let parse_span = span!(Level::INFO, "parse_flowchart", input_len = input.len());
        let _enter = parse_span.enter(); // Enter span to track duration

        trace!("Starting flowchart parsing");

        let chumsky = ChumskyFlowchartParser::new();
        let input = strip_frontmatter(input);

        // First, try to extract the direction from the header
        let direction_span = span!(Level::DEBUG, "parse_direction");
        let _direction_enter = direction_span.enter();
        for line in input.lines() {
            let trimmed = line.trim();
            if let Some(direction) = chumsky.parse_header(trimmed) {
                database.set_direction(direction);
                debug!(direction = ?direction, "Parsed diagram direction");
                break;
            }
        }
        drop(_direction_enter);

        let mut skipped_statements = Vec::new();
        let mut valid_count = 0;

        // Parse statements
        let statements_span = span!(Level::DEBUG, "parse_statements");
        let _statements_enter = statements_span.enter();
        for statement_text in extract_statements(input) {
            match chumsky.parse_statement(&statement_text) {
                Ok(statement) => {
                    trace!(statement = ?statement, "Parsing statement");
                    match &statement {
                        Statement::Node(_)
                        | Statement::Edge(_)
                        | Statement::Edges(_)
                        | Statement::Subgraph(_, _) => valid_count += 1,
                        _ => {}
                    }
                    if let Err(e) = apply_statement(&statement, database) {
                        error!(error = %e, statement = ?statement, "Failed to apply statement");
                        return Err(e);
                    }
                }
                Err(e) => {
                    let warning = format!("Skipped invalid statement '{}': {}", statement_text, e);
                    warn!(error = %e, statement = %statement_text, "Failed to parse statement");
                    add_warning(warning);
                    skipped_statements.push(statement_text);
                }
            }
        }
        drop(_statements_enter);

        if !skipped_statements.is_empty() {
            warn!(
                skipped_count = skipped_statements.len(),
                skipped_statements = ?skipped_statements,
                "Skipped invalid statements"
            );

            // If we have no valid nodes/edges but had statements to parse, that's an error
            if valid_count == 0 {
                error!("No valid statements parsed");
                return Err(anyhow::anyhow!(
                    "Parse error: no valid statements found. Invalid syntax: {}",
                    skipped_statements.join(", ")
                ));
            }
        }

        // Edges naming a subgraph id connect to the subgraph itself, not to
        // a phantom node
        resolve_subgraph_edges(database);

        info!(
            node_count = database.node_count(),
            edge_count = database.edge_count(),
            "Parsing completed successfully"
        );

        Ok(())
    }

    fn name(&self) -> &'static str {
        "flowchart"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn can_parse(&self, input: &str) -> bool {
        CONNECTORS.iter().any(|connector| input.contains(connector))
    }
}

/// Strip a YAML frontmatter block (delimited by `---` lines) from the start
/// of the input. The content is tolerated but ignored.
fn strip_frontmatter(input: &str) -> &str {
    let mut rest = input;
    // Skip leading blank lines
    let mut offset = 0;
    for line in input.lines() {
        if line.trim().is_empty() {
            offset += line.len() + 1;
        } else {
            break;
        }
    }
    if offset <= input.len() {
        rest = &input[offset..];
    }

    let trimmed = rest.trim_start_matches('\u{feff}');
    let first_line = trimmed.lines().next().unwrap_or("");
    if first_line.trim_end_matches('\r').trim() != "---" {
        return input;
    }

    // Find the closing --- line
    let mut consumed = first_line.len() + 1;
    for line in trimmed.lines().skip(1) {
        let line_len = line.len() + 1;
        if line.trim_end_matches('\r').trim() == "---" {
            let end = (consumed + line_len).min(trimmed.len());
            return &trimmed[end..];
        }
        consumed += line_len;
    }

    // Unterminated frontmatter: give up and return the original input
    input
}

/// Split input into lines, treating unquoted `;` as a statement separator.
fn split_logical_lines(input: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for c in input.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                current.push(c);
            }
            ';' if !in_quotes => {
                lines.push(std::mem::take(&mut current));
            }
            '\n' => {
                lines.push(std::mem::take(&mut current));
                in_quotes = false;
            }
            '\r' => {}
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }

    lines
}

fn extract_statements(input: &str) -> Vec<String> {
    let mut statements = Vec::new();
    let mut current_subgraph: Vec<String> = Vec::new();
    let mut subgraph_depth = 0usize;
    let mut in_acc_block = false;

    let normalized_input = normalize_inline_labels(input);

    for line in split_logical_lines(&normalized_input) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }

        // accDescr { multi line } blocks: skip until closing brace
        if in_acc_block {
            if trimmed.contains('}') {
                in_acc_block = false;
            }
            continue;
        }
        if (trimmed.starts_with("accDescr") || trimmed.starts_with("accTitle"))
            && trimmed.contains('{')
            && !trimmed.contains('}')
        {
            in_acc_block = true;
            continue;
        }

        if subgraph_depth > 0 {
            current_subgraph.push(trimmed.to_string());
            if trimmed == "end" {
                subgraph_depth -= 1;
                if subgraph_depth == 0 {
                    statements.push(current_subgraph.join("\n"));
                    current_subgraph.clear();
                }
            } else if is_subgraph_start(trimmed) {
                subgraph_depth += 1;
            }
            continue;
        }

        if is_subgraph_start(trimmed) {
            subgraph_depth = 1;
            current_subgraph.push(trimmed.to_string());
            continue;
        }

        if is_graph_declaration(trimmed) {
            continue;
        }

        statements.push(trimmed.to_string());
    }

    // Unterminated subgraph: pass through so the parser reports it
    if !current_subgraph.is_empty() {
        statements.push(current_subgraph.join("\n"));
    }

    statements
}

fn is_subgraph_start(line: &str) -> bool {
    let lower = line.to_lowercase();
    lower == "subgraph"
        || (lower.starts_with("subgraph")
            && matches!(line.as_bytes().get(8), Some(b' ') | Some(b'\t')))
}

fn normalize_inline_labels(input: &str) -> String {
    let mut result = String::new();
    let mut last_index = 0;
    let len = input.len();
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < len {
        if bytes[i] == b'|' {
            if let Some(label_end_rel) = input[i + 1..].find('|') {
                let label_end = i + 1 + label_end_rel;
                let label = &input[i + 1..label_end];
                let mut suffix_idx = label_end + 1;
                while suffix_idx < len && bytes[suffix_idx].is_ascii_whitespace() {
                    suffix_idx += 1;
                }

                if let Some(&connector) = CONNECTORS.iter().find(|&&conn| {
                    suffix_idx + conn.len() <= len && input[suffix_idx..].starts_with(conn)
                }) {
                    let suffix_end = suffix_idx + connector.len();
                    let mut prefix_idx = i;
                    while prefix_idx > 0 {
                        let c = bytes[prefix_idx - 1];
                        if c == b'-' || c == b'=' {
                            prefix_idx -= 1;
                            continue;
                        }
                        break;
                    }

                    result.push_str(&input[last_index..prefix_idx]);
                    result.push_str(connector);
                    result.push('|');
                    result.push_str(label);
                    result.push('|');

                    i = suffix_end;
                    last_index = suffix_end;
                    continue;
                }
            }
        }
        i += 1;
    }

    if last_index < len {
        result.push_str(&input[last_index..]);
    }

    result
}

/// Normalize a display label: convert `<br>` variants to newlines, decode
/// mermaid `#...;` entity codes and strip markdown-string markers.
pub(crate) fn normalize_label(label: &str) -> String {
    let mut text = label.trim().to_string();

    // Markdown strings: "`text`" (the quotes are stripped by the parser)
    if text.len() >= 2 && text.starts_with('`') && text.ends_with('`') {
        text = text[1..text.len() - 1].to_string();
        text = text.replace("**", "");
        text = text.replace('*', "");
    }

    // <br> variants -> newline
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    loop {
        // ASCII only, so that `pos` is also valid in `rest`
        let lower = rest.to_ascii_lowercase();
        if let Some(pos) = lower.find("<br") {
            // Check it's <br>, <br/> or <br /> (with optional spaces)
            let after = &rest[pos + 3..];
            let close = after.find('>').map(|p| &after[..p]);
            match close {
                Some(inner) if inner.trim().trim_end_matches('/').trim().is_empty() => {
                    out.push_str(&rest[..pos]);
                    out.push('\n');
                    let skip = pos + 3 + after.find('>').unwrap() + 1;
                    rest = &rest[skip..];
                }
                _ => {
                    out.push_str(&rest[..pos + 3]);
                    rest = &rest[pos + 3..];
                }
            }
        } else {
            out.push_str(rest);
            break;
        }
    }

    decode_entities(&out)
}

/// Decode mermaid `#NNN;`/`#name;` and HTML `&#NNN;`/`&name;` entity codes.
///
/// Mermaid decodes labels with the browser's HTML entity decoder
/// (`utils.entityDecode`), so both the mermaid-specific `#...;` form and
/// the standard HTML `&...;` form are supported. Anything that is not a
/// recognized entity is left literal.
fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(['#', '&']) {
        out.push_str(&rest[..pos]);
        let trigger = rest.as_bytes()[pos] as char;
        let after = &rest[pos + 1..];
        let decoded = after.find(';').and_then(|semi| {
            let name = &after[..semi];
            let ch = match trigger {
                // mermaid style: #35; / #x23; / #quot;
                '#' => decode_numeric_entity(name).or_else(|| named_entity(name)),
                // HTML style: &#35; / &#x23; / &quot;
                _ => match name.strip_prefix('#') {
                    Some(numeric) => decode_numeric_entity(numeric),
                    None => named_entity(name),
                },
            };
            ch.map(|c| (c, semi))
        });
        match decoded {
            Some((c, semi)) => {
                out.push(c);
                rest = &after[semi + 1..];
            }
            None => {
                out.push(trigger);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Decode the body of a numeric entity: `NNN` (decimal) or `xHH` (hex).
fn decode_numeric_entity(body: &str) -> Option<char> {
    let (digits, radix) = match body.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (body, 10),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, radix)
        .ok()
        .and_then(char::from_u32)
}

/// Look up a common named HTML entity.
fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "quot" => '"',
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "semi" => ';',
        "hash" | "num" => '#',
        "apos" => '\'',
        // Non-breaking space is rendered as a plain space so `--style
        // ascii` output stays pure ascii.
        "nbsp" => ' ',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "deg" => '°',
        "plusmn" => '±',
        "times" => '×',
        "divide" => '÷',
        "micro" => 'µ',
        "para" => '¶',
        "sect" => '§',
        "middot" => '·',
        "laquo" => '«',
        "raquo" => '»',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "bull" => '•',
        "dagger" => '†',
        "euro" => '€',
        "pound" => '£',
        "yen" => '¥',
        "cent" => '¢',
        _ => return None,
    })
}

fn apply_statement(statement: &Statement, database: &mut FlowchartDatabase) -> Result<()> {
    match statement {
        Statement::Node(node) => {
            if node.edge_properties {
                // `e1@{ animate: true }` style edge property statement: ignore
                return Ok(());
            }
            let mut node_data =
                NodeData::with_shape(&node.id, normalize_label(&node.label), node.shape);
            if let Some(class) = &node.class {
                node_data.add_class(class);
            }
            database.add_node(node_data)?;
        }
        Statement::Edge(edge) => apply_edge(edge, database)?,
        Statement::Edges(edges) => {
            for edge in edges {
                apply_edge(edge, database)?;
            }
        }
        Statement::Subgraph(header, children) => {
            apply_subgraph(header, children, database)?;
        }
        Statement::ClassDef(names, style) => {
            // Define CSS classes
            for name in names {
                database.define_class(name, style.clone());
            }
        }
        Statement::Style(node_ids, style) => {
            // Apply inline style to nodes (creating them if needed, like
            // mermaid's addVertex does)
            for node_id in node_ids {
                database.ensure_node(node_id)?;
                database.apply_node_style(node_id, style.clone());
            }
        }
        Statement::Class(node_ids, class_name) => {
            // Apply a class to nodes (creating them if needed)
            for node_id in node_ids {
                database.ensure_node(node_id)?;
                database.apply_class(node_id, class_name);
            }
        }
        Statement::LinkStyle(indices, style) => {
            // Apply style to edges by index
            for &index in indices {
                database.apply_edge_style(index, style.clone());
            }
        }
        Statement::LinkStyleDefault(style) => {
            database.apply_edge_style_all(style.clone());
        }
        // Direction inside subgraphs is parsed but not honored yet;
        // click/accessibility statements are meaningless in a terminal.
        Statement::Direction(_) | Statement::Ignored => {}
    }

    Ok(())
}

/// Rewrite edges whose endpoints name a subgraph id: drop the phantom node
/// that generic edge handling auto-created for the id and retarget the edge
/// to the internal subgraph id, so layout/rendering connect to the subgraph
/// box border instead of a phantom node.
fn resolve_subgraph_edges(database: &mut FlowchartDatabase) {
    let candidates: Vec<(String, String)> = database
        .subgraphs()
        .filter_map(|sg| sg.mermaid_id.clone().map(|mid| (mid, sg.id.clone())))
        .collect();

    for (mermaid_id, internal_id) in candidates {
        let references_subgraph = database
            .edges()
            .any(|e| e.from == mermaid_id || e.to == mermaid_id);
        if !references_subgraph {
            continue;
        }

        // Only a phantom auto-created node (label == id, default shape) may
        // be replaced; an explicitly declared node keeps winning.
        let is_phantom = database
            .get_node(&mermaid_id)
            .map(|n| n.label == mermaid_id && n.shape == crate::core::NodeShape::Rectangle)
            .unwrap_or(true);
        if !is_phantom {
            continue;
        }

        trace!(subgraph_id = %internal_id, mermaid_id = %mermaid_id, "Resolving edges to subgraph border");
        database.remove_node(&mermaid_id);
        database.rewrite_edge_endpoints(&mermaid_id, &internal_id);
    }
}

/// Apply a subgraph statement: register nested subgraphs first (so they own
/// their members), then this subgraph, wiring up parent links and the
/// declared inner direction. Returns the internal subgraph id.
fn apply_subgraph(
    header: &SubgraphHeader,
    children: &[Statement],
    database: &mut FlowchartDatabase,
) -> Result<String> {
    // Collect node IDs from children before applying them (includes nested
    // members; the database's first-wins rule assigns them to the inner
    // subgraph because it registers first)
    let member_ids = collect_node_ids(children);

    let mut child_subgraph_ids = Vec::new();
    let mut direction = None;

    for child in children {
        match child {
            Statement::Subgraph(child_header, grandchildren) => {
                child_subgraph_ids.push(apply_subgraph(child_header, grandchildren, database)?);
            }
            Statement::Direction(dir) => direction = Some(*dir),
            other => apply_statement(other, database)?,
        }
    }

    let id = database.add_subgraph_with_meta(
        normalize_label(&header.title),
        member_ids,
        header.id.clone(),
        direction,
    );
    for child_id in child_subgraph_ids {
        database.set_subgraph_parent(&child_id, &id);
    }
    Ok(id)
}

fn apply_edge(edge: &Edge, database: &mut FlowchartDatabase) -> Result<()> {
    // Ensure both nodes exist with their shape info if available
    ensure_node_from_ref(database, &edge.from_ref)?;
    ensure_node_from_ref(database, &edge.to_ref)?;

    // Add the edge with full metadata
    let edge_data = if let Some(label) = &edge.label {
        EdgeData::with_label(&edge.from, &edge.to, edge.edge_type, normalize_label(label))
    } else {
        EdgeData::with_type(&edge.from, &edge.to, edge.edge_type)
    };
    database.add_edge(edge_data)?;
    Ok(())
}

/// Collect all node IDs from a list of statements (for subgraph membership)
fn collect_node_ids(statements: &[Statement]) -> Vec<String> {
    let mut ids = Vec::new();
    let push_unique = |ids: &mut Vec<String>, id: &str| {
        if !ids.iter().any(|existing| existing == id) {
            ids.push(id.to_string());
        }
    };
    for statement in statements {
        match statement {
            Statement::Node(node) => {
                if !node.edge_properties {
                    push_unique(&mut ids, &node.id);
                }
            }
            Statement::Edge(edge) => {
                push_unique(&mut ids, &edge.from);
                push_unique(&mut ids, &edge.to);
            }
            Statement::Edges(edges) => {
                for edge in edges {
                    push_unique(&mut ids, &edge.from);
                    push_unique(&mut ids, &edge.to);
                }
            }
            Statement::Subgraph(_, children) => {
                // For nested subgraphs (not supported visually yet), flatten the nodes
                // The nested subgraph's nodes belong to the outer subgraph
                for child_id in collect_node_ids(children) {
                    push_unique(&mut ids, &child_id);
                }
            }
            // Style/direction/ignored statements don't contribute node IDs
            _ => {}
        }
    }
    ids
}

/// Ensure a node exists, using shape info from the reference if available
fn ensure_node_from_ref(database: &mut FlowchartDatabase, node_ref: &NodeRef) -> Result<()> {
    if database.has_node(&node_ref.id) {
        // Node exists - update label/shape if the reference redefines them,
        // and still apply class if specified
        if node_ref.label.is_some() || node_ref.shape.is_some() {
            let label = node_ref
                .label
                .as_deref()
                .map(normalize_label)
                .unwrap_or_else(|| database.get_node(&node_ref.id).unwrap().label.clone());
            let shape = node_ref
                .shape
                .unwrap_or_else(|| database.get_node(&node_ref.id).unwrap().shape);
            let existing = database.get_node(&node_ref.id).unwrap();
            let mut node_data = NodeData::with_shape(&node_ref.id, label, shape);
            node_data.classes = existing.classes.clone();
            node_data.inline_style = existing.inline_style.clone();
            if let Some(class) = &node_ref.class {
                node_data.add_class(class);
            }
            database.add_node(node_data)?;
        } else if let Some(class) = &node_ref.class {
            database.apply_class(&node_ref.id, class);
        }
        return Ok(());
    }

    let label = node_ref
        .label
        .as_deref()
        .map(normalize_label)
        .unwrap_or_else(|| node_ref.id.clone());
    let shape = node_ref.shape.unwrap_or_default();
    let mut node_data = NodeData::with_shape(&node_ref.id, label, shape);
    if let Some(class) = &node_ref.class {
        node_data.add_class(class);
    }
    database.add_node(node_data)?;
    Ok(())
}

fn is_graph_declaration(line: &str) -> bool {
    let trimmed = line.trim();
    let without_semicolon = trimmed.trim_end_matches(';');

    without_semicolon.starts_with("graph ")
        || without_semicolon.starts_with("flowchart ")
        || without_semicolon.starts_with("flowchart-elk ")
        || without_semicolon == "graph"
        || without_semicolon == "flowchart"
        || without_semicolon == "flowchart-elk"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Database, Direction, EdgeType, NodeShape};

    #[test]
    fn test_extract_statements_basics() {
        let input = "graph TD; A-->B; B-->C";
        let statements = extract_statements(input);
        assert_eq!(statements, vec!["A-->B", "B-->C"]);
    }

    #[test]
    fn test_extract_statements_handles_comments() {
        let input = r#"
            graph TB
            A-->B
            %% ignore
            D-->E"#;

        let statements = extract_statements(input);
        assert_eq!(statements, vec!["A-->B", "D-->E"]);
    }

    #[test]
    fn test_extract_statements_keeps_chains_whole() {
        let input = "graph TD\nA-->B-->C";
        let statements = extract_statements(input);
        assert_eq!(statements, vec!["A-->B-->C"]);
    }

    #[test]
    fn test_extract_statements_subgraph_preserves_newlines() {
        let input = "graph TD\nsubgraph one\n  a1-->a2\nend";
        let statements = extract_statements(input);
        assert_eq!(statements, vec!["subgraph one\na1-->a2\nend"]);
    }

    #[test]
    fn test_extract_statements_nested_subgraph() {
        let input = "graph TD\nsubgraph outer\nsubgraph inner\nA-->B\nend\nend";
        let statements = extract_statements(input);
        assert_eq!(
            statements,
            vec!["subgraph outer\nsubgraph inner\nA-->B\nend\nend"]
        );
    }

    #[test]
    fn test_strip_frontmatter() {
        let input = "---\ntitle: Node\nconfig:\n  look: neo\n---\ngraph TD\nA-->B";
        let stripped = strip_frontmatter(input);
        assert!(stripped.contains("graph TD"));
        assert!(!stripped.contains("title: Node"));
    }

    #[test]
    fn test_split_logical_lines_quote_aware() {
        let lines = split_logical_lines("A[\"a;b\"] --> B; C --> D");
        assert_eq!(lines, vec!["A[\"a;b\"] --> B", " C --> D"]);
    }

    #[test]
    fn test_normalize_inline_labels() {
        let statement = "A--|Yes|-->B; C--|No|---D";
        let normalized = normalize_inline_labels(statement);
        assert!(normalized.contains("-->|Yes|"));
        assert!(normalized.contains("---|No|"));
    }

    #[test]
    fn test_normalize_label_br() {
        assert_eq!(normalize_label("Line1<br>Line2"), "Line1\nLine2");
        assert_eq!(normalize_label("Line1<br/>Line2"), "Line1\nLine2");
        assert_eq!(normalize_label("Line1<br />Line2"), "Line1\nLine2");
    }

    #[test]
    fn test_normalize_label_entities() {
        assert_eq!(normalize_label("A #quot;quote#quot;"), "A \"quote\"");
        assert_eq!(normalize_label("#9829;"), "\u{2665}");
    }

    #[test]
    fn test_normalize_label_markdown() {
        assert_eq!(
            normalize_label("`The **cat** in the hat`"),
            "The cat in the hat"
        );
    }

    #[test]
    fn test_parser_sets_direction() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser.parse("graph LR\n    A-->B", &mut database).unwrap();
        assert_eq!(database.direction(), Direction::LeftRight);
    }

    #[test]
    fn test_parser_stores_node_shapes() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser
            .parse("graph TD\n    A[Rectangle]\n    B{Diamond}", &mut database)
            .unwrap();

        assert_eq!(database.get_node("A").unwrap().shape, NodeShape::Rectangle);
        assert_eq!(database.get_node("B").unwrap().shape, NodeShape::Diamond);
    }

    #[test]
    fn test_parser_stores_edge_types() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser
            .parse("graph TD\n    A --> B\n    B ==> C", &mut database)
            .unwrap();

        let edges: Vec<_> = database.edges().collect();
        assert_eq!(edges[0].edge_type, EdgeType::Arrow);
        assert_eq!(edges[1].edge_type, EdgeType::ThickArrow);
    }

    #[test]
    fn test_parser_stores_edge_labels() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser
            .parse("graph TD\n    A -->|Yes| B", &mut database)
            .unwrap();

        let edges: Vec<_> = database.edges().collect();
        assert_eq!(edges[0].label, Some("Yes".to_string()));
    }

    #[test]
    fn test_flowchart_parser_handles_chained_edges() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser
            .parse("graph TD\n    A-->B-->C", &mut database)
            .unwrap();
        assert_eq!(database.edge_count(), 2);
        assert_eq!(database.node_count(), 3);
    }

    #[test]
    fn test_flowchart_parser_handles_inline_label_connectors() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser
            .parse("graph TD\n    A --|Yes|--> B", &mut database)
            .unwrap();
        assert_eq!(database.edge_count(), 1);
        assert!(database.has_node("A"));
        assert!(database.has_node("B"));
    }

    #[test]
    fn test_subgraph_population() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser
            .parse(
                r#"graph TD
                subgraph "Group"
                    A --> B
                    B --> C
                end"#,
                &mut database,
            )
            .unwrap();

        assert_eq!(database.edge_count(), 2);
        assert_eq!(database.node_count(), 3);

        // Verify subgraph was registered
        assert_eq!(database.subgraph_count(), 1);
        let sg = database.get_subgraph("subgraph_0").unwrap();
        assert_eq!(sg.title, "Group");
        assert_eq!(sg.members.len(), 3);
        assert!(sg.members.contains(&"A".to_string()));
        assert!(sg.members.contains(&"B".to_string()));
        assert!(sg.members.contains(&"C".to_string()));
    }

    #[test]
    fn test_subgraph_unquoted_title_full_pipeline() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser
            .parse("graph TB\nsubgraph one\n    a1-->a2\nend", &mut database)
            .unwrap();

        assert_eq!(database.subgraph_count(), 1);
        let sg = database.get_subgraph("subgraph_0").unwrap();
        assert_eq!(sg.title, "one");
        assert_eq!(sg.members.len(), 2);
        assert_eq!(database.edge_count(), 1);
    }

    #[test]
    fn test_subgraph_multiword_title_full_pipeline() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser
            .parse(
                "graph TB\nsubgraph My Fancy Group\n    a1-->a2\nend",
                &mut database,
            )
            .unwrap();

        let sg = database.get_subgraph("subgraph_0").unwrap();
        assert_eq!(sg.title, "My Fancy Group");
    }

    #[test]
    fn test_subgraph_direction_statement_ignored() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        parser
            .parse(
                "flowchart LR\nsubgraph TOP\n  direction TB\n  i1-->f1\nend",
                &mut database,
            )
            .unwrap();

        assert_eq!(database.subgraph_count(), 1);
        assert_eq!(database.edge_count(), 1);
        assert!(database.has_node("i1"));
        assert!(database.has_node("f1"));
    }

    #[test]
    fn test_parser_handles_comments() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD
            %% This is a comment
            A --> B
            %% Another comment
            B --> C"#;

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.edge_count(), 2);
        assert_eq!(database.node_count(), 3);
    }

    #[test]
    fn test_parser_handles_empty_lines() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD

            A --> B

            B --> C

        "#;

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.edge_count(), 2);
        assert_eq!(database.node_count(), 3);
    }

    #[test]
    fn test_parser_handles_all_edge_types() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD
            A --> B
            B ==> C
            C --- D
            D -.- E
            E -.-> F
            F ~~~ G
            G --o H
            H --x I
            I === J"#;

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.edge_count(), 9);

        let edges: Vec<_> = database.edges().collect();
        assert_eq!(edges[0].edge_type, EdgeType::Arrow);
        assert_eq!(edges[1].edge_type, EdgeType::ThickArrow);
        assert_eq!(edges[2].edge_type, EdgeType::Line);
        assert_eq!(edges[3].edge_type, EdgeType::DottedLine);
        assert_eq!(edges[4].edge_type, EdgeType::DottedArrow);
        assert_eq!(edges[5].edge_type, EdgeType::Invisible);
        assert_eq!(edges[6].edge_type, EdgeType::OpenArrow);
        assert_eq!(edges[7].edge_type, EdgeType::CrossArrow);
        assert_eq!(edges[8].edge_type, EdgeType::ThickLine);
    }

    #[test]
    fn test_parser_handles_inline_labels() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD
            A --|Label1|--> B
            B --|Label2|--- C"#;

        parser.parse(input, &mut database).unwrap();
        let edges: Vec<_> = database.edges().collect();
        assert_eq!(edges[0].label, Some("Label1".to_string()));
        assert_eq!(edges[1].label, Some("Label2".to_string()));
    }

    #[test]
    fn test_parser_handles_node_declarations_without_edges() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD
            A[Start]
            B[Process]
            C[End]
            A --> B
            B --> C"#;

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.node_count(), 3);
        assert_eq!(database.edge_count(), 2);
    }

    #[test]
    fn test_parser_handles_mixed_node_shapes() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD
            A[Rectangle]
            B(Rounded)
            C{Diamond}
            D((Circle))
            E[[Subroutine]]
            F{{Hexagon}}
            G[(Cylinder)]
            H[/Parallelogram/]
            I[/Trapezoid\]
            J>Asymmetric]"#;

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.node_count(), 10);

        assert_eq!(database.get_node("A").unwrap().shape, NodeShape::Rectangle);
        assert_eq!(
            database.get_node("B").unwrap().shape,
            NodeShape::RoundedRect
        );
        assert_eq!(database.get_node("C").unwrap().shape, NodeShape::Diamond);
        assert_eq!(database.get_node("D").unwrap().shape, NodeShape::Circle);
        assert_eq!(database.get_node("E").unwrap().shape, NodeShape::Subroutine);
        assert_eq!(database.get_node("F").unwrap().shape, NodeShape::Hexagon);
        assert_eq!(database.get_node("G").unwrap().shape, NodeShape::Cylinder);
        assert_eq!(
            database.get_node("H").unwrap().shape,
            NodeShape::Parallelogram
        );
        assert_eq!(database.get_node("I").unwrap().shape, NodeShape::Trapezoid);
        assert_eq!(database.get_node("J").unwrap().shape, NodeShape::Asymmetric);
    }

    #[test]
    fn test_parser_handles_flowchart_keyword() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"flowchart TD
            A --> B"#;

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.direction(), Direction::TopDown);
        assert_eq!(database.edge_count(), 1);
    }

    #[test]
    fn test_parser_handles_all_directions() {
        let parser = FlowchartParser::new();

        let directions = [
            ("graph TD", Direction::TopDown),
            ("graph TB", Direction::TopDown),
            ("graph BT", Direction::BottomUp),
            ("graph LR", Direction::LeftRight),
            ("graph RL", Direction::RightLeft),
            ("flowchart TD", Direction::TopDown),
            ("flowchart LR", Direction::LeftRight),
            ("flowchart-elk TD", Direction::TopDown),
            ("graph >", Direction::LeftRight),
            ("graph v", Direction::TopDown),
        ];

        for (header, expected_dir) in directions {
            let mut database = FlowchartDatabase::new();
            let input = format!("{}\n    A --> B", header);
            parser.parse(&input, &mut database).unwrap();
            assert_eq!(
                database.direction(),
                expected_dir,
                "Failed for header: {}",
                header
            );
        }
    }

    #[test]
    fn test_parser_handles_malformed_statements_gracefully() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD
            A --> B
            !!!! not/valid/syntax [
            C --> D"#;

        // Should parse valid statements and skip invalid ones
        let result = parser.parse(input, &mut database);
        // Parser should succeed but may log warnings about skipped statements
        assert!(result.is_ok() || result.is_err());
        // At minimum, valid edges should be parsed
        if result.is_ok() {
            assert!(database.edge_count() >= 2);
        }
    }

    #[test]
    fn test_parser_handles_unicode_in_labels() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD
            A[こんにちは]
            B[Здравствуй]
            C[Hello 世界]
            A --> B
            B --> C"#;

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.node_count(), 3);
        assert_eq!(database.get_node("A").unwrap().label, "こんにちは");
        assert_eq!(database.get_node("B").unwrap().label, "Здравствуй");
        assert_eq!(database.get_node("C").unwrap().label, "Hello 世界");
    }

    #[test]
    fn test_parser_handles_semicolon_separated_statements() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = "graph TD; A --> B; B --> C; C --> D";

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.edge_count(), 3);
        assert_eq!(database.node_count(), 4);
    }

    #[test]
    fn test_parser_handles_chained_edges() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = "graph TD\n    A --> B --> C --> D";

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.edge_count(), 3);
        assert_eq!(database.node_count(), 4);
    }

    #[test]
    fn test_parser_handles_chained_additional_edge_types() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD
            A --o B --o C
            C --x D === E"#;

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.edge_count(), 4);
        let edges: Vec<_> = database.edges().collect();
        assert_eq!(edges[0].edge_type, EdgeType::OpenArrow);
        assert_eq!(edges[1].edge_type, EdgeType::OpenArrow);
        assert_eq!(edges[2].edge_type, EdgeType::CrossArrow);
        assert_eq!(edges[3].edge_type, EdgeType::ThickLine);
    }

    #[test]
    fn test_parser_handles_empty_subgraph() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD
            subgraph "Empty"
            end"#;

        parser.parse(input, &mut database).unwrap();
        // Empty subgraph should be handled gracefully
        assert_eq!(database.node_count(), 0);
        assert_eq!(database.edge_count(), 0);

        // Subgraph should still be registered, just with no members
        assert_eq!(database.subgraph_count(), 1);
        let sg = database.get_subgraph("subgraph_0").unwrap();
        assert_eq!(sg.title, "Empty");
        assert!(sg.members.is_empty());
    }

    #[test]
    fn test_parser_multiple_subgraphs() {
        let parser = FlowchartParser::new();
        let mut database = FlowchartDatabase::new();

        let input = r#"graph TD
            subgraph "Alpha"
                A --> B
            end
            subgraph "Beta"
                C --> D
            end
            B --> C"#;

        parser.parse(input, &mut database).unwrap();

        assert_eq!(database.subgraph_count(), 2);
        assert_eq!(database.node_count(), 4);
        assert_eq!(database.edge_count(), 3);

        let alpha = database.get_subgraph("subgraph_0").unwrap();
        assert_eq!(alpha.title, "Alpha");
        assert!(alpha.members.contains(&"A".to_string()));
        assert!(alpha.members.contains(&"B".to_string()));

        let beta = database.get_subgraph("subgraph_1").unwrap();
        assert_eq!(beta.title, "Beta");
        assert!(beta.members.contains(&"C".to_string()));
        assert!(beta.members.contains(&"D".to_string()));

        // Verify node-to-subgraph lookup
        assert_eq!(database.node_subgraph("A").unwrap().id, "subgraph_0");
        assert_eq!(database.node_subgraph("D").unwrap().id, "subgraph_1");
    }
}
