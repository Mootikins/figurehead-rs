//! Diagram source text for the parsers

use super::{preprocess, strip_prefix_ignore_case};

/// One line of a [`Source`] that is not blank
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SourceLine<'a> {
    /// 1-based line number in the original input
    pub number: usize,
    /// Line text, with its indentation
    pub text: &'a str,
}

/// Text without frontmatter, directives or comment lines.
///
/// The input can be raw text or text from [`preprocess`]. The line numbers
/// are always those of the input.
pub(crate) struct Source(String);

impl Source {
    pub fn new(input: &str) -> Self {
        Self(preprocess(input).text)
    }

    /// Full text, with blank lines
    pub fn text(&self) -> &str {
        &self.0
    }

    /// Lines that are not blank
    pub fn lines(&self) -> impl Iterator<Item = SourceLine<'_>> {
        self.0
            .lines()
            .enumerate()
            .map(|(index, text)| SourceLine {
                number: index + 1,
                text,
            })
            // `preprocess` trims the end of each line, so a blank line is empty.
            .filter(|line| !line.text.is_empty())
    }
}

/// The text of a diagram without the header keyword (one of `keywords`).
///
/// Line N of the result is line N of the input. Frontmatter, directives and
/// comment lines become blank lines.
pub(crate) fn diagram_body(input: &str, keywords: &[&str]) -> String {
    let source = Source::new(input);
    let mut lines: Vec<&str> = source.text().lines().collect();
    let header = lines.iter_mut().find_map(|line| {
        let rest = keywords
            .iter()
            .filter_map(|keyword| line.trim().strip_prefix(keyword))
            .find(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))?;
        Some((line, rest))
    });
    if let Some((line, rest)) = header {
        *line = rest.trim();
    }
    lines.join("\n")
}

/// Split a diagram body into statements. A statement continues on the next
/// lines while `balance` (the net count of open braces) is above zero.
/// Each statement has the number of its first line. Blank lines are left out.
pub(crate) fn split_chunks(body: &str, balance: impl Fn(&str) -> i32) -> Vec<(usize, String)> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut first = 0;
    let mut depth: i32 = 0;

    for (index, line) in body.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if depth == 0 {
            current = line.to_string();
            first = index + 1;
        } else {
            current.push('\n');
            current.push_str(line);
        }
        depth += balance(line);
        if depth <= 0 {
            depth = 0;
            chunks.push((first, std::mem::take(&mut current)));
        }
    }
    if !current.trim().is_empty() {
        chunks.push((first, current));
    }
    chunks
}

/// Skip `accTitle: ...`, `accDescr: ...` and `accDescr { ... }` statements.
///
/// The keywords can have any letter case. Other text after a keyword is not
/// an accessibility statement. Only `accDescr {` can continue on more lines,
/// until a line that contains `}`.
pub(crate) fn skip_accessibility<'a>(
    lines: impl Iterator<Item = SourceLine<'a>>,
) -> impl Iterator<Item = SourceLine<'a>> {
    let mut in_block = false;
    lines.filter(move |line| {
        if in_block {
            in_block = !line.text.contains('}');
            return false;
        }
        let text = line.text.trim();
        let description = strip_prefix_ignore_case(text, "accDescr").map(str::trim_start);
        in_block = description.is_some_and(|rest| rest.starts_with('{') && !rest.contains('}'));
        !description
            .or_else(|| strip_prefix_ignore_case(text, "accTitle").map(str::trim_start))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '{']))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_chunks_numbers_each_statement() {
        let body = "\nA {\n\n  x\n}\nB\n";
        let balance =
            |line: &str| line.matches('{').count() as i32 - line.matches('}').count() as i32;
        let chunks = split_chunks(body, balance);
        assert_eq!(
            chunks,
            [(2, "A {\n  x\n}".to_string()), (6, "B".to_string())]
        );
    }

    #[test]
    fn lines_keep_indentation_and_original_numbers() {
        let input = "---\r\ntitle: T\r\n---\r\n%%{init:\r\n{}}%%\r\npie\r\n\r\n  %% c\r\n  a  \r\n";
        let source = Source::new(input);
        let lines: Vec<_> = source.lines().map(|l| (l.number, l.text)).collect();
        assert_eq!(lines, [(6, "pie"), (9, "  a")]);
        assert_eq!(Source::new(source.text()).text(), source.text());
    }

    #[test]
    fn lines_do_not_include_whitespace_only_lines() {
        let source = Source::new("a\n   \n\t\n \u{a0}\u{3000}\r\n  b\n");
        let lines: Vec<_> = source.lines().map(|l| (l.number, l.text)).collect();
        assert_eq!(lines, [(1, "a"), (5, "  b")]);
    }

    fn after_skip(input: &str) -> Vec<String> {
        skip_accessibility(Source::new(input).lines())
            .map(|line| line.text.to_string())
            .collect()
    }

    #[test]
    fn skips_accessibility_statements() {
        let input =
            "a\naccTitle: t\n  ACCDESCR : d {\nb\naccDescr { one }\nc\naccDescr{\n x\n y }\nd";
        assert_eq!(after_skip(input), ["a", "b", "c", "d"]);
    }

    #[test]
    fn only_an_accessibility_description_opens_a_block() {
        assert_eq!(after_skip("accTitle {\na"), ["a"]);
        let other = [
            "accTitleNode",
            "accDescr->>B: {",
            "accDescription {",
            "日本語日本語",
        ];
        assert_eq!(after_skip(&other.join("\n")), other);
    }
}
