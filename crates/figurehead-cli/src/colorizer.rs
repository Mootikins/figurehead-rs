//! Terminal colorization for ASCII diagram output
//!
//! Applies ANSI escape codes based on style definitions in the diagram.
//! Only colorizes when explicit styles (classDef, style, :::) are present.

use crossterm::style::{Color, Stylize};
use figurehead::core::is_mark;
use figurehead::plugins::flowchart::FlowchartDatabase;
use figurehead::plugins::state::{StateDatabase, StateScope};
use figurehead::Database as DatabaseTrait;
use std::collections::HashMap;

/// Style information extracted from diagram input
#[derive(Debug, Default)]
pub struct StyleInfo {
    /// Class definitions: className -> fill color
    pub class_defs: HashMap<String, String>,
    /// Node to class mappings: nodeId -> className
    pub node_classes: HashMap<String, String>,
    /// Inline styles: nodeId -> fill color
    pub node_styles: HashMap<String, String>,
}

impl StyleInfo {
    /// Check if any styles are defined
    pub fn has_styles(&self) -> bool {
        !self.class_defs.is_empty() || !self.node_classes.is_empty() || !self.node_styles.is_empty()
    }

    /// Get the fill color for a node (resolves class -> color)
    pub fn get_node_color(&self, node_id: &str) -> Option<&str> {
        // Check inline style first
        if let Some(color) = self.node_styles.get(node_id) {
            return Some(color.as_str());
        }
        // Then check class
        if let Some(class) = self.node_classes.get(node_id) {
            if let Some(color) = self.class_defs.get(class) {
                return Some(color.as_str());
            }
        }
        None
    }

    /// Create StyleInfo from a parsed FlowchartDatabase
    ///
    /// This is the preferred method as it uses the properly parsed AST
    /// instead of re-parsing the input text.
    pub fn from_database(db: &FlowchartDatabase) -> Self {
        let mut info = StyleInfo::default();

        // Extract class definitions
        for (name, style) in db.class_definitions() {
            if let Some(fill) = &style.fill {
                info.class_defs.insert(name.to_string(), fill.to_string());
            }
        }

        // Extract node classes and inline styles
        for node in DatabaseTrait::nodes(db) {
            // Get first class if any (node can have multiple classes)
            if let Some(class) = node.classes.first() {
                info.node_classes.insert(node.id.clone(), class.clone());
            }

            // Get inline style fill color
            if let Some(style) = &node.inline_style {
                if let Some(fill) = &style.fill {
                    info.node_styles.insert(node.id.clone(), fill.to_string());
                }
            }
        }

        info
    }

    /// Create StyleInfo from a parsed StateDatabase
    ///
    /// Walks the full nested tree (composites and concurrent regions) so
    /// classDef definitions and class/style applications on nested states
    /// are all visible to the colorizer.
    pub fn from_state_database(db: &StateDatabase) -> Self {
        let mut info = StyleInfo::default();
        for scope in scopes(db) {
            collect_state_styles(scope, &mut info);
        }
        info
    }
}

/// Each scope of a state database: the top level, then the regions and
/// the composite bodies of each scope, in the order of a walk of the tree
/// (a loop with a stack, not a recursion)
fn scopes(db: &StateDatabase) -> Vec<StateScope<'_>> {
    let mut out = Vec::new();
    let mut stack = vec![db.root()];
    while let Some(scope) = stack.pop() {
        out.push(scope);
        stack.extend(scope.composites().into_iter().rev().map(|(_, c)| c));
        stack.extend(scope.regions().into_iter().rev());
    }
    out
}

/// Collect the classDefs, node classes, and inline styles of one scope of
/// a state database into `info`
fn collect_state_styles(db: StateScope<'_>, info: &mut StyleInfo) {
    for (name, style) in db.class_definitions() {
        if let Some(fill) = &style.fill {
            info.class_defs.insert(name.to_string(), fill.to_string());
        }
    }
    for node in db.states() {
        if let Some(class) = node.classes.first() {
            info.node_classes.insert(node.id.clone(), class.clone());
        }
        if let Some(style) = &node.inline_style {
            if let Some(fill) = &style.fill {
                info.node_styles.insert(node.id.clone(), fill.to_string());
            }
        }
    }
}

/// Colorize state-diagram output based on styles from the parsed database
///
/// Unlike `colorize_output`, node labels come from the database itself
/// (state ids and descriptions) instead of being re-extracted from
/// flowchart-style `A[Label]` input syntax, which state diagrams lack.
/// Returns the output unchanged when no styles are present.
pub fn colorize_state_output(output: &str, db: &StateDatabase, styles: &StyleInfo) -> String {
    if !styles.has_styles() {
        return output.to_string();
    }

    let mut label_colors: HashMap<String, Color> = HashMap::new();
    for scope in scopes(db) {
        collect_state_label_colors(scope, styles, &mut label_colors);
    }

    if label_colors.is_empty() {
        return output.to_string();
    }

    colorize_by_labels(output, &label_colors)
}

/// Map the rendered state labels of one scope to their resolved colors
fn collect_state_label_colors(
    db: StateScope<'_>,
    styles: &StyleInfo,
    label_colors: &mut HashMap<String, Color>,
) {
    for node in db.states() {
        if let Some(color_str) = styles.get_node_color(&node.id) {
            if let Some(color) = parse_color(color_str) {
                label_colors.insert(node.label.clone(), color);
            }
        }
    }
}

/// Extract style information from diagram input text
///
/// Note: Prefer using `StyleInfo::from_database()` when a parsed database is available,
/// as it uses the properly parsed AST instead of re-parsing the input.
pub fn extract_styles(input: &str) -> StyleInfo {
    let mut info = StyleInfo::default();

    for line in input.lines() {
        let trimmed = line.trim().trim_end_matches(';');

        // classDef className fill:#color
        if trimmed.starts_with("classDef ") {
            if let Some((name, color)) = parse_classdef(trimmed) {
                info.class_defs.insert(name, color);
            }
        }
        // style nodeId fill:#color
        else if trimmed.starts_with("style ") {
            if let Some((node_id, color)) = parse_style(trimmed) {
                info.node_styles.insert(node_id, color);
            }
        }
        // class nodeId1,nodeId2 className
        else if trimmed.starts_with("class ") {
            if let Some((node_ids, class_name)) = parse_class(trimmed) {
                for node_id in node_ids {
                    info.node_classes.insert(node_id, class_name.clone());
                }
            }
        }
        // Inline :::className syntax
        else if trimmed.contains(":::") {
            for (node_id, class_name) in parse_inline_classes(trimmed) {
                info.node_classes.insert(node_id, class_name);
            }
        }
    }

    info
}

/// Parse `classDef className fill:#color` -> (className, color)
fn parse_classdef(line: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() >= 3 {
        let class_name = parts[1].to_string();
        let style_str = parts[2..].join(" ");
        if let Some(color) = extract_fill_color(&style_str) {
            return Some((class_name, color));
        }
    }
    None
}

/// Parse `style nodeId fill:#color` -> (nodeId, color)
fn parse_style(line: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() >= 3 {
        let node_id = parts[1].trim_matches(',').to_string();
        let style_str = parts[2..].join(" ");
        if let Some(color) = extract_fill_color(&style_str) {
            return Some((node_id, color));
        }
    }
    None
}

/// Parse `class nodeId1,nodeId2 className` -> ([nodeId1, nodeId2], className)
fn parse_class(line: &str) -> Option<(Vec<String>, String)> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() >= 3 {
        let node_ids = parts[1].split(',').map(str::to_string).collect();
        let class_name = parts[2].to_string();
        return Some((node_ids, class_name));
    }
    None
}

/// Parse inline `A[Label]:::className` syntax from a line
fn parse_inline_classes(line: &str) -> Vec<(String, String)> {
    let mut results = Vec::new();
    let mut remaining = line;

    while let Some(pos) = remaining.find(":::") {
        // Find the node ID before :::
        let before = &remaining[..pos];
        if let Some(node_id) = extract_node_id_before(before) {
            // Find the class name after :::
            let after = &remaining[pos + 3..];
            if let Some(class_name) = extract_class_name_after(after) {
                results.push((node_id, class_name));
            }
        }
        remaining = &remaining[pos + 3..];
    }

    results
}

/// Extract node ID from text ending at a position (e.g., "A[Label]" -> "A")
fn extract_node_id_before(text: &str) -> Option<String> {
    // Find the last identifier before any shape delimiters
    let text = text.trim_end();

    // Skip shape suffix like [Label], (Label), {Label}
    let text = if text.ends_with(']') || text.ends_with(')') || text.ends_with('}') {
        // Find matching opener
        let closer = text.chars().last()?;
        let opener = match closer {
            ']' => '[',
            ')' => '(',
            '}' => '{',
            _ => return None,
        };
        if let Some(open_pos) = text.rfind(opener) {
            &text[..open_pos]
        } else {
            text
        }
    } else {
        text
    };

    // Extract trailing identifier
    let id: String = text
        .chars()
        .rev()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect::<String>()
        .chars()
        .rev()
        .collect();

    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

/// Extract class name after ::: (until whitespace or delimiter)
fn extract_class_name_after(text: &str) -> Option<String> {
    let name: String = text
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect();

    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

/// Extract fill color from style string like "fill:#f9f,stroke:#333"
fn extract_fill_color(style: &str) -> Option<String> {
    for part in style.split(',') {
        let part = part.trim();
        if let Some(color) = part.strip_prefix("fill:") {
            return Some(color.trim().to_string());
        }
    }
    None
}

/// Convert a color string (hex or named) to crossterm Color
pub fn parse_color(color_str: &str) -> Option<Color> {
    let color_str = color_str.trim();

    // Hex color
    if let Some(hex) = color_str.strip_prefix('#') {
        return parse_hex_color(hex);
    }

    // Named colors (basic set)
    match color_str.to_lowercase().as_str() {
        "red" => Some(Color::Red),
        "green" => Some(Color::Green),
        "blue" => Some(Color::Blue),
        "yellow" => Some(Color::Yellow),
        "cyan" => Some(Color::Cyan),
        "magenta" => Some(Color::Magenta),
        "white" => Some(Color::White),
        "black" => Some(Color::Black),
        "grey" | "gray" => Some(Color::Grey),
        "darkred" => Some(Color::DarkRed),
        "darkgreen" => Some(Color::DarkGreen),
        "darkblue" => Some(Color::DarkBlue),
        "darkyellow" => Some(Color::DarkYellow),
        "darkcyan" => Some(Color::DarkCyan),
        "darkmagenta" => Some(Color::DarkMagenta),
        "darkgrey" | "darkgray" => Some(Color::DarkGrey),
        _ => None,
    }
}

/// Parse hex color (#RGB or #RRGGBB) to crossterm RGB
fn parse_hex_color(hex: &str) -> Option<Color> {
    let hex = hex.trim_start_matches('#');

    match hex.len() {
        // #RGB -> #RRGGBB
        3 => {
            let r = u8::from_str_radix(&hex[0..1].repeat(2), 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2].repeat(2), 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3].repeat(2), 16).ok()?;
            Some(Color::Rgb { r, g, b })
        }
        // #RRGGBB
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Color::Rgb { r, g, b })
        }
        _ => None,
    }
}

/// Colorize output based on extracted styles
///
/// Only applies colors when styles are explicitly defined.
/// Returns input unchanged if no styles are present.
pub fn colorize_output(input: &str, output: &str, styles: &StyleInfo) -> String {
    // No styles defined - return unchanged
    if !styles.has_styles() {
        return output.to_string();
    }

    // Build a map of labels to colors for nodes with styles
    let mut label_colors: HashMap<String, Color> = HashMap::new();

    // Extract node labels from input and map to colors
    for line in input.lines() {
        for (node_id, label) in extract_node_labels(line) {
            if let Some(color_str) = styles.get_node_color(&node_id) {
                if let Some(color) = parse_color(color_str) {
                    label_colors.insert(label, color);
                }
            }
        }
    }

    // If no labels have colors, return unchanged
    if label_colors.is_empty() {
        return output.to_string();
    }

    // Apply colors to output where labels appear
    colorize_by_labels(output, &label_colors)
}

/// Extract (nodeId, label) pairs from a line
fn extract_node_labels(line: &str) -> Vec<(String, String)> {
    let mut results = Vec::new();
    let mut chars = line.chars().peekable();
    let mut current_id = String::new();

    while let Some(c) = chars.next() {
        if c.is_alphanumeric() || c == '_' {
            current_id.push(c);
        } else if (c == '[' || c == '(' || c == '{') && !current_id.is_empty() {
            // Found shape opener after ID
            let closer = match c {
                '[' => ']',
                '(' => ')',
                '{' => '}',
                _ => continue,
            };

            // Collect label until closer
            let mut label = String::new();
            let mut depth = 1;

            while let Some(&next) = chars.peek() {
                chars.next();
                if next == c {
                    depth += 1;
                } else if next == closer {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                label.push(next);
            }

            if !label.is_empty() {
                results.push((current_id.clone(), label));
            }
            current_id.clear();
        } else {
            current_id.clear();
        }
    }

    results
}

/// Apply colors to output where label text appears
///
/// Labels are sorted by length (longest first), and colored text cannot
/// overlap. For example, "Star" cannot match inside a colored "Start".
fn colorize_by_labels(output: &str, label_colors: &HashMap<String, Color>) -> String {
    let mut labels: Vec<_> = label_colors
        .iter()
        .filter(|(label, _)| !label.is_empty())
        .collect();
    if labels.is_empty() {
        return output.to_string();
    }
    // The label breaks a tie, because the map order changes between runs
    labels.sort_by_key(|&(label, _)| (std::cmp::Reverse(label.len()), label));

    output
        .lines()
        .map(|line| colorize_line(line, &labels))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Color the first free match of each label in `line`.
///
/// A match is free if it does not overlap a colored match, and if no letter,
/// digit or mark comes directly before or after it.
fn colorize_line(line: &str, labels: &[(&String, &Color)]) -> String {
    let is_word = |c: char| c.is_alphanumeric() || is_mark(c);
    let mut colored: Vec<(usize, usize, Color)> = Vec::new();
    for &(label, &color) in labels {
        let found = line
            .char_indices()
            .map(|(start, _)| (start, start + label.len()))
            .find(|&(start, end)| {
                line.get(start..end) == Some(label.as_str())
                    && !line[..start].chars().next_back().is_some_and(is_word)
                    && !line[end..].chars().next().is_some_and(is_word)
                    && colored.iter().all(|&(s, e, _)| end <= s || e <= start)
            });
        if let Some((start, end)) = found {
            colored.push((start, end, color));
        }
    }
    // Add the color codes last, so that a label cannot match them
    colored.sort_by_key(|&(start, _, _)| start);
    let mut result = String::new();
    let mut last = 0;
    for (start, end, color) in colored {
        result.push_str(&line[last..start]);
        result.push_str(&line[start..end].with(color).to_string());
        last = end;
    }
    result.push_str(&line[last..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_styles_classdef() {
        let input = "classDef red fill:#f00";
        let styles = extract_styles(input);
        assert_eq!(styles.class_defs.get("red"), Some(&"#f00".to_string()));
    }

    #[test]
    fn test_extract_styles_inline() {
        let input = "A[Start]:::highlight --> B";
        let styles = extract_styles(input);
        assert_eq!(styles.node_classes.get("A"), Some(&"highlight".to_string()));
    }

    #[test]
    fn test_class_statement_with_comma_separated_nodes() {
        let input = "graph LR\nA[Start] --> B[End]\nclassDef bad fill:#f00\nclass A,B bad";
        let styles = extract_styles(input);
        assert_eq!(styles.get_node_color("A"), Some("#f00"));
        assert_eq!(styles.get_node_color("B"), Some("#f00"));

        let result = colorize_output(input, "│Start│ │End│", &styles);
        assert!(result.contains("\x1b[38;2;255;0;0mStart"), "{result:?}");
        assert!(result.contains("\x1b[38;2;255;0;0mEnd"), "{result:?}");
    }

    #[test]
    fn test_class_statement_rejects_space_after_comma() {
        // Mermaid's flowchart grammar does not allow a space in the node list.
        let styles = extract_styles("classDef bad fill:#f00\nclass A, B bad");
        assert_eq!(styles.get_node_color("A"), None);
        assert_eq!(styles.get_node_color("B"), None);
    }

    #[test]
    fn test_style_statements_with_semicolons() {
        let styles = extract_styles("classDef bad fill:#f00;\nclass A,B bad;\nstyle C fill:#0f0;");
        assert_eq!(styles.get_node_color("A"), Some("#f00"));
        assert_eq!(styles.get_node_color("B"), Some("#f00"));
        assert_eq!(styles.get_node_color("C"), Some("#0f0"));
    }

    #[test]
    fn test_no_styles_returns_unchanged() {
        let input = "graph LR\nA --> B";
        let output = "┌─┐\n│A│\n└─┘";
        let styles = extract_styles(input);
        let result = colorize_output(input, output, &styles);
        assert_eq!(result, output);
    }

    #[test]
    fn test_parse_hex_color_short() {
        let color = parse_color("#f00").unwrap();
        assert!(matches!(color, Color::Rgb { r: 255, g: 0, b: 0 }));
    }

    #[test]
    fn test_parse_hex_color_long() {
        let color = parse_color("#ff8800").unwrap();
        assert!(matches!(
            color,
            Color::Rgb {
                r: 255,
                g: 136,
                b: 0
            }
        ));
    }

    #[test]
    fn test_parse_named_color() {
        assert!(matches!(parse_color("red"), Some(Color::Red)));
        assert!(matches!(parse_color("Blue"), Some(Color::Blue)));
    }

    const RED: &str = "\x1b[38;2;255;0;0m";
    const GREEN: &str = "\x1b[38;2;0;255;0m";
    const END: &str = "\x1b[39m";

    /// Color `output` with red `a` and green `b` labels
    fn colorize_two(a: &str, b: &str, output: &str) -> String {
        let red = Color::Rgb { r: 255, g: 0, b: 0 };
        let green = Color::Rgb { r: 0, g: 255, b: 0 };
        let label_colors = HashMap::from([(a.to_string(), red), (b.to_string(), green)]);
        colorize_by_labels(output, &label_colors)
    }

    #[test]
    fn test_labels_do_not_match_color_codes() {
        let styles = "style A fill:#f00\nstyle B fill:#0f0";
        let input = format!("flowchart LR\nA[38] --> B[25]\n{styles}");
        assert_eq!(
            colorize_output(&input, "│ 38 │ │ 25 │", &extract_styles(&input)),
            format!("│ {RED}38{END} │ │ {GREEN}25{END} │")
        );
        let input = format!("flowchart LR\nB[25] --> A[38]\n{styles}");
        assert_eq!(
            colorize_output(&input, "│ 25 │ │ 38 │", &extract_styles(&input)),
            format!("│ {GREEN}25{END} │ │ {RED}38{END} │")
        );
        for label in ["0", "m", "[", ";"] {
            assert_eq!(
                colorize_two("Start", label, &format!("Start {label}")),
                format!("{RED}Start{END} {GREEN}{label}{END}")
            );
            assert_eq!(
                colorize_two("Start", label, "Start"),
                format!("{RED}Start{END}")
            );
        }
    }

    #[test]
    fn test_longest_label_first_without_overlap() {
        for (output, expected) in [
            ("Start\nStar", format!("{RED}Start{END}\n{GREEN}Star{END}")),
            ("Start Star", format!("{RED}Start{END} {GREEN}Star{END}")),
            ("Star Start", format!("{GREEN}Star{END} {RED}Start{END}")),
        ] {
            assert_eq!(colorize_two("Start", "Star", output), expected);
        }
        // A label cannot use the text of a colored label
        assert_eq!(
            colorize_two("a-b", "b-c", "a-b-c b-c"),
            format!("{RED}a-b{END}-c {GREEN}b-c{END}")
        );
    }

    #[test]
    fn test_label_matches_only_whole_text() {
        assert_eq!(
            colorize_two("Star", "B", "│ Starter │──▶│ Star │ xStar │ é"),
            format!("│ Starter │──▶│ {RED}Star{END} │ xStar │ é")
        );
        assert_eq!(
            colorize_two("漢", "B", "漢字 漢"),
            format!("漢字 {RED}漢{END}")
        );
        // A mark belongs to the letter before it
        assert_eq!(
            colorize_two("e", "B", "ce\u{301} e\u{301}e e"),
            format!("ce\u{301} e\u{301}e {RED}e{END}")
        );
    }

    #[test]
    fn test_color_first_match_per_line() {
        assert_eq!(
            colorize_two("A", "B", "A A A\nA B"),
            format!("{RED}A{END} A A\n{RED}A{END} {GREEN}B{END}")
        );
    }

    fn parse_state(input: &str) -> StateDatabase {
        let parser = figurehead::plugins::state::StateParser::new();
        let mut db = StateDatabase::new();
        figurehead::Parser::parse(&parser, input, &mut db).expect("parse failed");
        db
    }

    #[test]
    fn test_from_state_database_extracts_classdef_and_class() {
        let db = parse_state(
            "stateDiagram-v2\n[*] --> Moving\nclassDef movement fill:#f00\nclass Moving movement\n",
        );
        let styles = StyleInfo::from_state_database(&db);
        assert!(styles.has_styles());
        assert_eq!(styles.class_defs.get("movement"), Some(&"#f00".to_string()));
        assert_eq!(
            styles.node_classes.get("Moving"),
            Some(&"movement".to_string())
        );
        assert_eq!(styles.get_node_color("Moving"), Some("#f00"));
    }

    #[test]
    fn test_from_state_database_sees_nested_states() {
        let db = parse_state(
            "stateDiagram-v2\nstate Parent {\n  Child\n}\nclassDef red fill:#f00\nclass Child red\n",
        );
        let styles = StyleInfo::from_state_database(&db);
        assert_eq!(styles.get_node_color("Child"), Some("#f00"));
    }

    #[test]
    fn test_colorize_state_output_wraps_styled_label() {
        let db = parse_state(
            "stateDiagram-v2\n[*] --> Moving\nclassDef movement fill:#f00\nclass Moving movement\n",
        );
        let styles = StyleInfo::from_state_database(&db);
        let output = "| Moving |";
        let result = colorize_state_output(output, &db, &styles);
        assert!(
            result.contains("\u{1b}[38;2;255;0;0mMoving"),
            "result: {result:?}"
        );
    }

    #[test]
    fn test_colorize_state_output_unstyled_unchanged() {
        let db = parse_state("stateDiagram-v2\n[*] --> Moving\n");
        let styles = StyleInfo::from_state_database(&db);
        let output = "| Moving |";
        assert_eq!(colorize_state_output(output, &db, &styles), output);
    }
}
