//! Shared text utilities for diagram processing
//!
//! This module contains common text manipulation functions used across plugins.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Remove an ASCII prefix, in any letter case. The caller checks what follows.
pub(crate) fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    // `get` returns `None` if the prefix length is inside a character.
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// Split text at `<br>`, `<br/>` and `<br />`, with any whitespace before the
/// slash and in any letter case. This is the `lineBreakRegex` rule of Mermaid.
pub(crate) fn split_breaks(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let found = text.match_indices('<').find_map(|(start, _)| {
            let tag = strip_prefix_ignore_case(&text[start..], "<br")?.trim_start();
            let after = tag.strip_prefix('/').unwrap_or(tag).strip_prefix('>')?;
            Some((&text[..start], after))
        });
        rest = found.map(|(_, after)| after);
        Some(found.map_or(text, |(part, _)| part))
    })
}

/// Decode `#35;`, `#x23;`, `#quot;`, `&#35;` and `&quot;` one time. Keep unknown names.
pub(crate) fn decode_entities(text: &str) -> String {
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
        "colon" => ':',
        "comma" => ',',
        "hash" | "num" => '#',
        "apos" => '\'',
        // A normal space keeps the output of `--style ascii` in ASCII.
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
        "hearts" => '♥',
        "diams" => '♦',
        "clubs" => '♣',
        "spades" => '♠',
        "infin" => '∞',
        "larr" => '←',
        "rarr" => '→',
        "uarr" => '↑',
        "darr" => '↓',
        "harr" => '↔',
        _ => return None,
    })
}

/// If `str::width` of the text is more than `max` columns, cut the text and add
/// `end`. After a cut, `str::width` and the sum of the character widths are both
/// at most `max`. If `end` is too wide, it is cut too.
pub(crate) fn truncate_to_width(text: &str, max: usize, end: &str) -> String {
    if text.width() <= max {
        return text.to_string();
    }
    let end = truncate_to_width(end, max, "");
    let cut = |len: usize| format!("{}{end}", &text[..len]);
    let lengths: Vec<usize> = text.char_indices().map(|(i, _)| i).skip(1).collect();
    // `str::width` reads the full text, so a check of each length is too slow.
    let count = lengths.partition_point(|&len| {
        let result = cut(len);
        // `str::width` also counts a control character as 1.
        let sum: usize = result.chars().map(|c| c.width().unwrap_or(1)).sum();
        sum.max(result.width()) <= max
    });
    cut(if count == 0 { 0 } else { lengths[count - 1] })
}

/// Wrap text to fit within a maximum width, breaking on word boundaries.
///
/// Returns a vector of lines, each fitting within `max_width` display columns.
/// If `max_width` is 0, or the label fits on one line, returns a single-element vector.
///
/// # Example
/// ```
/// use figurehead::core::wrap_label;
///
/// let lines = wrap_label("This is a long label", 10);
/// assert_eq!(lines, vec!["This is a", "long label"]);
/// ```
pub fn wrap_label(label: &str, max_width: usize) -> Vec<String> {
    if max_width == 0 || UnicodeWidthStr::width(label) <= max_width {
        return vec![label.to_string()];
    }

    let mut lines = Vec::new();
    let mut current_line = String::new();
    let mut current_width = 0;

    for word in label.split_whitespace() {
        let word_width = UnicodeWidthStr::width(word);

        if current_width == 0 {
            // First word on line
            current_line = word.to_string();
            current_width = word_width;
        } else if current_width + 1 + word_width <= max_width {
            // Word fits on current line
            current_line.push(' ');
            current_line.push_str(word);
            current_width += 1 + word_width;
        } else {
            // Start new line
            lines.push(current_line);
            current_line = word.to_string();
            current_width = word_width;
        }
    }

    if !current_line.is_empty() {
        lines.push(current_line);
    }

    if lines.is_empty() {
        vec![String::new()]
    } else {
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(text: &str) -> Vec<&str> {
        split_breaks(text).collect()
    }

    #[test]
    fn split_breaks_follows_the_mermaid_rule() {
        assert_eq!(
            parts("a<br>b<br/>c<BR />d<Br\t\n/>e"),
            ["a", "b", "c", "d", "e"]
        );
        assert_eq!(parts("<br><br>"), ["", "", ""]);
        assert_eq!(parts(""), [""]);
        for text in [
            "see <broken> tag",
            "<br/ >",
            "<br",
            "<b>",
            "&lt;br&gt;",
            "<日本",
        ] {
            assert_eq!(parts(text), [text]);
        }
        assert_eq!(parts("<br <br>x"), ["<br ", "x"]);
        assert_eq!(parts("İİİİİİ<br>日本"), ["İİİİİİ", "日本"]);
    }

    #[test]
    fn decode_entities_decodes_one_time() {
        assert_eq!(
            decode_entities("#35; #x23; #quot; &#35; &#x23; &quot;"),
            "# # \" # # \""
        );
        assert_eq!(decode_entities("&amp;lt; #amp;lt;"), "&lt; &lt;");
        assert_eq!(decode_entities("a&nbsp;b#nbsp;c"), "a b c");
        // One name from each of the old tables
        assert_eq!(
            decode_entities("#hearts; #comma; #micro; #dagger;"),
            "♥ , µ †"
        );
    }

    #[test]
    fn decode_entities_keeps_unknown_text() {
        for text in [
            "#bogus; &bogus;",
            "#; &; &#;",
            "R&D #1",
            "#x110000; #99999999999;",
            "&日本;",
        ] {
            assert_eq!(decode_entities(text), text);
        }
    }

    #[test]
    fn truncate_to_width_limits() {
        let cases = [
            ("short", 5, ".", "short"),
            ("longer text", 6, ".", "longe."),
            ("Hello World", 6, "…", "Hello…"),
            ("Hello World", 6, "..", "Hell.."),
            ("Hello", 2, "..", ".."),
            ("Hello", 1, "..", "."),
            ("Hello", 1, "…", "…"),
            ("Hello", 0, "..", ""),
            ("Hello", 0, "", ""),
            ("Hello", 2, "", "He"),
            ("", 0, "..", ""),
            // A wide character does not go over the limit
            ("日本語", 6, "…", "日本語"),
            ("日本語", 5, "…", "日本…"),
            ("日本語", 4, "…", "日…"),
            ("日本語", 3, "", "日"),
            ("日本語", 1, "", ""),
            ("日本語", 1, "日", ""),
            // A control character uses 1 column
            ("a\tbc", 3, ".", "a\t."),
            // With VS16, `str::width` is more than the sum of the characters
            ("❤️❤️❤️", 6, "", "❤️❤️❤️"),
            ("❤️❤️❤️", 5, "", "❤️❤️❤"),
            ("❤️❤️❤️", 5, "…", "❤️❤️…"),
            // With ZWJ and lam-alef, the sum of the characters is more
            ("👨\u{200d}👩x", 3, "", "👨\u{200d}👩x"),
            ("👨\u{200d}👩xy", 3, "", "👨\u{200d}"),
            ("👨\u{200d}👩xyz", 4, "", "👨\u{200d}👩"),
            ("لالا", 2, "", "لالا"),
            ("لالاx", 2, "", "لا"),
            ("لالاx", 2, ".", "ل."),
        ];
        for (text, max, end, expected) in cases {
            let result = truncate_to_width(text, max, end);
            assert_eq!(result, expected, "{text:?}, {max}, {end:?}");
            assert!(result.width() <= max);
        }

        // The time must not grow with the square of the length.
        let long = format!("ab{}", "\u{301}".repeat(200_000));
        assert_eq!(truncate_to_width(&long, 1, ""), "a");
        let long = format!("{}bc", "\u{301}".repeat(200_000));
        assert_eq!(truncate_to_width(&long, 1, "").width(), 1);
    }

    #[test]
    fn test_wrap_short_label() {
        let result = wrap_label("Hello", 20);
        assert_eq!(result, vec!["Hello"]);
    }

    #[test]
    fn test_wrap_exact_fit() {
        let result = wrap_label("Hello", 5);
        assert_eq!(result, vec!["Hello"]);
    }

    #[test]
    fn test_wrap_long_label() {
        let result = wrap_label("This is a long label", 10);
        assert_eq!(result, vec!["This is a", "long label"]);
    }

    #[test]
    fn test_wrap_zero_width() {
        let result = wrap_label("Hello World", 0);
        assert_eq!(result, vec!["Hello World"]);
    }

    #[test]
    fn test_wrap_empty_label() {
        let result = wrap_label("", 10);
        assert_eq!(result, vec![""]);
    }

    #[test]
    fn test_wrap_unicode() {
        // Japanese characters are typically 2 columns wide
        // wrap_label splits on whitespace, so words without spaces don't wrap
        let result = wrap_label("日本 語テスト", 6);
        // With max_width=6, "日本" (4 cols) fits, "語テスト" (8 cols) on next line
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], "日本");
        assert_eq!(result[1], "語テスト");
    }

    #[test]
    fn test_wrap_multiple_lines() {
        let result = wrap_label("one two three four five", 8);
        assert_eq!(result, vec!["one two", "three", "four", "five"]);
    }
}
