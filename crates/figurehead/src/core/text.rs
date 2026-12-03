//! Shared text utilities for diagram processing
//!
//! This module contains common text manipulation functions used across plugins.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Ranges of characters that use a cell but belong to the character before
/// them. They are the marks (Unicode 16 category M) with a width, the Thai and
/// Lao vowels U+0E33 and U+0EB3, and the emoji skin tones. A range can include
/// characters with no width, and unassigned characters.
#[rustfmt::skip]
const SPACING_MARKS: &[(char, char)] = &[
    ('\u{897}', '\u{897}'), ('\u{903}', '\u{903}'), ('\u{93b}', '\u{93b}'), ('\u{93e}', '\u{94f}'),
    ('\u{982}', '\u{983}'), ('\u{9bf}', '\u{9cc}'), ('\u{a03}', '\u{a03}'), ('\u{a3e}', '\u{a40}'),
    ('\u{a83}', '\u{a83}'), ('\u{abe}', '\u{acc}'), ('\u{b02}', '\u{b03}'), ('\u{b40}', '\u{b4c}'),
    ('\u{bbf}', '\u{bcc}'), ('\u{c01}', '\u{c03}'), ('\u{c41}', '\u{c44}'), ('\u{c82}', '\u{c83}'),
    ('\u{cbe}', '\u{cc4}'), ('\u{cf3}', '\u{cf3}'), ('\u{d02}', '\u{d03}'), ('\u{d3f}', '\u{d4c}'),
    ('\u{d82}', '\u{d83}'), ('\u{dd0}', '\u{dde}'), ('\u{df2}', '\u{df3}'), ('\u{e33}', '\u{e33}'),
    ('\u{eb3}', '\u{eb3}'), ('\u{f3e}', '\u{f3f}'), ('\u{f7f}', '\u{f7f}'), ('\u{102b}', '\u{103c}'),
    ('\u{1056}', '\u{1057}'), ('\u{1062}', '\u{1064}'), ('\u{1067}', '\u{106d}'), ('\u{1083}', '\u{108c}'),
    ('\u{108f}', '\u{108f}'), ('\u{109a}', '\u{109c}'), ('\u{1715}', '\u{1715}'), ('\u{1734}', '\u{1734}'),
    ('\u{17b6}', '\u{17c8}'), ('\u{1923}', '\u{1938}'), ('\u{1a19}', '\u{1a1a}'), ('\u{1a55}', '\u{1a72}'),
    ('\u{1b04}', '\u{1b04}'), ('\u{1b3e}', '\u{1b44}'), ('\u{1b82}', '\u{1b82}'), ('\u{1ba1}', '\u{1baa}'),
    ('\u{1be7}', '\u{1bf3}'), ('\u{1c24}', '\u{1c35}'), ('\u{1ce1}', '\u{1ce1}'), ('\u{1cf7}', '\u{1cf7}'),
    ('\u{2d7f}', '\u{2d7f}'), ('\u{a823}', '\u{a827}'), ('\u{a880}', '\u{a881}'), ('\u{a8b4}', '\u{a8c3}'),
    ('\u{a952}', '\u{a953}'), ('\u{a983}', '\u{a983}'), ('\u{a9b4}', '\u{a9c0}'), ('\u{aa2f}', '\u{aa34}'),
    ('\u{aa4d}', '\u{aa4d}'), ('\u{aa7b}', '\u{aa7d}'), ('\u{aaeb}', '\u{aaef}'), ('\u{aaf5}', '\u{aaf5}'),
    ('\u{abe3}', '\u{abea}'), ('\u{abec}', '\u{abec}'), ('\u{10d69}', '\u{10d6d}'), ('\u{10efc}', '\u{10efc}'),
    ('\u{11000}', '\u{11002}'), ('\u{11082}', '\u{11082}'), ('\u{110b0}', '\u{110b8}'), ('\u{1112c}', '\u{1112c}'),
    ('\u{11145}', '\u{11146}'), ('\u{11182}', '\u{11182}'), ('\u{111b3}', '\u{111c0}'), ('\u{111ce}', '\u{111ce}'),
    ('\u{1122c}', '\u{11235}'), ('\u{112e0}', '\u{112e2}'), ('\u{11302}', '\u{11303}'), ('\u{1133f}', '\u{1134d}'),
    ('\u{11362}', '\u{11363}'), ('\u{113b8}', '\u{113d0}'), ('\u{113d2}', '\u{113d2}'), ('\u{113e1}', '\u{113e2}'),
    ('\u{11435}', '\u{11445}'), ('\u{114b1}', '\u{114c1}'), ('\u{115b0}', '\u{115be}'), ('\u{11630}', '\u{1163e}'),
    ('\u{116ac}', '\u{116b6}'), ('\u{11720}', '\u{11726}'), ('\u{1182c}', '\u{11838}'), ('\u{11931}', '\u{11942}'),
    ('\u{119d1}', '\u{119df}'), ('\u{119e4}', '\u{119e4}'), ('\u{11a39}', '\u{11a39}'), ('\u{11a57}', '\u{11a58}'),
    ('\u{11a97}', '\u{11a97}'), ('\u{11c2f}', '\u{11c2f}'), ('\u{11c3e}', '\u{11c3e}'), ('\u{11ca9}', '\u{11cb4}'),
    ('\u{11d8a}', '\u{11d96}'), ('\u{11ef5}', '\u{11ef6}'), ('\u{11f03}', '\u{11f03}'), ('\u{11f34}', '\u{11f41}'),
    ('\u{11f5a}', '\u{11f5a}'), ('\u{1611e}', '\u{1612f}'), ('\u{16f51}', '\u{16f87}'), ('\u{16ff0}', '\u{16ff1}'),
    ('\u{1d166}', '\u{1d166}'), ('\u{1d16d}', '\u{1d16d}'), ('\u{1e5ee}', '\u{1e5ef}'), ('\u{1f3fb}', '\u{1f3ff}'),
];

const ZERO_WIDTH_JOINER: char = '\u{200d}';

/// The base of a mark at the start of a text or after a space. Renderers see a
/// normal space as an empty cell, and can draw a line through it.
const EMPTY_BASE: char = '\u{a0}';

/// ASCII and box characters, which are never part of the unit before them.
/// This check is much faster than the width table.
#[inline]
fn is_plain(c: char) -> bool {
    matches!(c, ' '..='~' | '─'..='◼')
}

/// The number of cells for one character. Control characters, and marks and
/// other characters with no width, use 0 cells.
#[inline]
pub(crate) fn char_cells(c: char) -> usize {
    if is_plain(c) {
        1
    } else {
        c.width().unwrap_or(0)
    }
}

/// Characters that are not drawn: control characters, line separators, and
/// format characters that are not part of a letter. Direction controls can
/// move box borders.
fn is_ignored(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{200b}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
        )
}

/// Show each character that is not drawn, except a line end, as an escape,
/// such as `\u{1b}`. Error and log text can contain input text, and these
/// characters can change a terminal.
///
/// ```
/// use figurehead::core::escape_controls;
///
/// assert_eq!(escape_controls("a\u{1b}[1m\u{202e}\nb"), "a\\u{1b}[1m\\u{202e}\nb");
/// ```
pub fn escape_controls(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for c in text.chars() {
        if c != '\n' && is_ignored(c) {
            result.extend(c.escape_unicode());
        } else {
            result.push(c);
        }
    }
    result
}

/// True if `c` belongs to the character before it, such as an accent or a
/// vowel sign.
///
/// ```
/// assert!(figurehead::core::is_mark('\u{301}'));
/// assert!(!figurehead::core::is_mark('e'));
/// ```
pub fn is_mark(c: char) -> bool {
    char_cells(c) == 0
        || SPACING_MARKS
            .binary_search_by(|&(first, last)| {
                if last < c {
                    std::cmp::Ordering::Less
                } else if first > c {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
}

/// Split text into units, and give the number of cells for each unit. This one
/// function decides how text becomes cells: layout, drawing and cuts all use it.
///
/// A unit is a character with its marks, a joined emoji, or a flag. A cut, or
/// an overwrite of one cell, keeps or removes the full unit. A space does not
/// take marks. A tab becomes a space. A mark that has no base gets one when
/// [`push_unit`] writes it. A character that is not drawn, such as a control
/// or a bidi control, does not end a unit, because the drawn text does not
/// have it: thus the drawn text has the same units.
///
/// A unit of one character uses the width of the character. A unit of more
/// characters uses the width that `UnicodeWidthStr::width` gives for the full
/// unit, for example 2 for an emoji sequence (decision D2). Terminals do not
/// agree on the width of emoji sequences. A mark with no base gets one more
/// cell for its base. The width of a unit does not depend on the text around
/// it, thus lines that are joined later keep their width.
pub(crate) fn text_units(text: &str) -> impl Iterator<Item = (&str, usize)> {
    let is_flag = |c| matches!(c, '\u{1f1e6}'..='\u{1f1ff}');
    let mut rest = text;
    std::iter::from_fn(move || loop {
        let mut chars = rest.chars();
        let first = chars.next()?;
        let after = chars.as_str();
        let mut len = first.len_utf8();
        // Nested state diagrams read long border rows many times.
        if is_plain(first) && chars.next().is_none_or(is_plain) {
            let unit = &rest[..len];
            rest = after;
            return Some((unit, 1));
        }
        if first == '\t' {
            rest = &rest[len..];
            return Some((" ", 1));
        }
        if is_ignored(first) {
            rest = &rest[len..];
            continue;
        }
        let mut last = first;
        let mut drawn = 1;
        for c in rest[len..].chars() {
            if first == ' ' || is_plain(c) || c == '\t' {
                break;
            }
            if is_ignored(c) {
                len += c.len_utf8();
                continue;
            }
            let second_flag_letter = drawn == 1 && is_flag(last) && is_flag(c);
            if !(is_mark(c) || last == ZERO_WIDTH_JOINER || second_flag_letter) {
                break;
            }
            len += c.len_utf8();
            last = c;
            drawn += 1;
        }
        let (unit, after) = rest.split_at(len);
        rest = after;
        let width = match drawn {
            1 => char_cells(first),
            _ if unit.chars().any(is_ignored) => drawn_text(unit).width(),
            _ => unit.width(),
        };
        // A mark with no base gets a base of one cell.
        return Some((unit, width + usize::from(is_mark(first))));
    })
}

/// Add a unit from [`text_units`] to `out`. A mark that has no base gets a
/// no-break space as its base.
pub(crate) fn push_unit(out: &mut String, unit: &str) {
    if unit.chars().next().is_some_and(is_mark) {
        out.push(EMPTY_BASE);
    }
    out.extend(unit.chars().filter(|&c| !is_ignored(c)));
}

/// The characters of `text` that are drawn
fn drawn_text(text: &str) -> String {
    text.chars().filter(|&c| !is_ignored(c)).collect()
}

/// True if [`text_units`] gives one unit of one cell for each character. Most
/// text is like this, and a check is faster than the units.
pub(crate) fn is_plain_text(text: &str) -> bool {
    text.chars().all(is_plain)
}

/// The number of cells that the canvas uses for `text`
pub(crate) fn text_cells(text: &str) -> usize {
    if is_plain_text(text) {
        text.chars().count()
    } else {
        text_units(text).map(|(_, cells)| cells).sum()
    }
}

/// Write `text` as the canvas draws it. Then add spaces until it uses `width` cells.
pub(crate) fn pad_text(text: &str, width: usize) -> String {
    let mut out = String::with_capacity(text.len().max(width));
    let mut used = 0;
    for (unit, cells) in text_units(text) {
        push_unit(&mut out, unit);
        used += cells;
    }
    out.extend(std::iter::repeat_n(' ', width.saturating_sub(used)));
    out
}

/// Remove an ASCII prefix, in any letter case. The caller checks what follows.
pub(crate) fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    // `get` returns `None` if the prefix length is inside a character.
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// Remove a keyword at the start of `text`, in any letter case. The keyword
/// must be a whole word: the text ends after it, or the next character is one
/// that `is_boundary` accepts. The rest of the text does not change.
pub(crate) fn strip_keyword<'a>(
    text: &'a str,
    keyword: &str,
    is_boundary: impl Fn(char) -> bool,
) -> Option<&'a str> {
    strip_prefix_ignore_case(text, keyword)
        .filter(|rest| rest.chars().next().is_none_or(&is_boundary))
}

/// The value after a keyword and whitespace, without leading whitespace. A
/// keyword without a value gives `None`, because Mermaid's tokens are
/// `keyword\s...` (gantt, timeline).
pub(crate) fn keyword_value<'a>(text: &'a str, keyword: &str) -> Option<&'a str> {
    strip_keyword(text, keyword, char::is_whitespace)
        .filter(|rest| !rest.is_empty())
        .map(str::trim_start)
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

/// If the text uses more than `max` cells, cut it between two units and add
/// `end`. If `end` is too wide, it is cut too. The result is the text as the
/// canvas draws it, and it uses at most `max` cells.
pub(crate) fn truncate_to_width(text: &str, max: usize, end: &str) -> String {
    if text_cells(text) <= max {
        return pad_text(text, 0);
    }
    let end = truncate_to_width(end, max, "");
    let mut room = max - text_cells(&end);
    let mut out = String::new();
    for (unit, cells) in text_units(text) {
        if cells > room {
            break;
        }
        room -= cells;
        push_unit(&mut out, unit);
    }
    out + &end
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
    if max_width == 0 || text_cells(label) <= max_width {
        return vec![label.to_string()];
    }

    let mut lines = Vec::new();
    let mut current_line = String::new();
    let mut current_width = 0;

    for word in label.split_whitespace() {
        let word_width = text_cells(word);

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
            // A tab is a space, and other control characters are not drawn
            ("a\tbc", 3, ".", "a ."),
            ("a\u{1b}\u{202e}b", 2, ".", "ab"),
            // The text keeps all its marks, or none of the unit
            ("e\u{301}e\u{301}x", 2, "", "e\u{301}e\u{301}"),
            ("दीदी", 3, "", "दी"),
            ("दीदी", 1, "", ""),
            ("\u{301}ab", 2, "", "\u{a0}\u{301}a"),
            ("❤️❤️❤️", 3, "", "❤️"),
            ("❤️❤️❤️", 2, "", "❤️"),
            ("❤️❤️❤️", 3, "…", "❤️…"),
            ("👨\u{200d}👩x", 3, "", "👨\u{200d}👩x"),
            ("👨\u{200d}👩xyz", 4, "", "👨\u{200d}👩xy"),
            ("👨\u{200d}👩xyz", 1, "", ""),
            ("🇫🇷🇯🇵", 3, "", "🇫🇷"),
            ("لالا", 4, "", "لالا"),
            ("لالاx", 4, ".", "لال."),
        ];
        for (text, max, end, expected) in cases {
            let result = truncate_to_width(text, max, end);
            assert_eq!(result, expected, "{text:?}, {max}, {end:?}");
            assert!(text_cells(&result) <= max);
        }

        // The time must not grow with the square of the length.
        let long = format!("ab{}", "\u{301}".repeat(200_000));
        assert_eq!(truncate_to_width(&long, 1, ""), "a");
        let long = format!("{}bc", "\u{301}".repeat(200_000));
        assert_eq!(text_cells(&truncate_to_width(&long, 1, "")), 1);
    }

    #[test]
    fn text_units_keep_marks_with_their_base() {
        let units = |text| text_units(text).collect::<Vec<_>>();
        assert_eq!(units("ที่นี่"), [("ที่", 1), ("นี่", 1)]);
        assert_eq!(units("हिन्दी"), [("हि", 2), ("न्", 1), ("दी", 2)]);
        assert_eq!(units("นำ"), [("นำ", 2)]);
        assert_eq!(
            units("e\u{301}日\u{301}─"),
            [("e\u{301}", 1), ("日\u{301}", 2), ("─", 1)]
        );
        assert_eq!(
            units("👨\u{200d}👩\u{200d}👧x"),
            [("👨\u{200d}👩\u{200d}👧", 2), ("x", 1)]
        );
        // A unit of more than one character uses `str::width` (decision D2)
        assert_eq!(units("❤️👋🏽"), [("❤️", 2), ("👋🏽", 2)]);
        assert_eq!(
            units("1\u{fe0f}\u{20e3}x"),
            [("1\u{fe0f}\u{20e3}", 2), ("x", 1)]
        );
        let england = "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
        assert_eq!(units(england), [(england, 2)]);
        assert_eq!(units("🇫🇷🇯🇵🇫"), [("🇫🇷", 2), ("🇯🇵", 2), ("🇫", 1)]);
        // Each letter of a ligature uses its own cell
        assert_eq!(units("لا"), [("ل", 1), ("ا", 1)]);
        // A joiner does not join a space or a border
        assert_eq!(units("👨\u{200d}│"), [("👨\u{200d}", 2), ("│", 1)]);
        // Text with no base, and characters that are not drawn
        assert_eq!(units("\u{301}\u{302}a"), [("\u{301}\u{302}", 1), ("a", 1)]);
        assert_eq!(units("\u{93f}x"), [("\u{93f}", 2), ("x", 1)]);
        assert_eq!(pad_text("\u{93f}", 0), "\u{a0}\u{93f}");
        assert_eq!(units(" \u{301}"), [(" ", 1), ("\u{301}", 1)]);
        assert_eq!(
            units("a\t\u{1b}\n\u{202e}\u{feff}b"),
            [("a", 1), (" ", 1), ("b", 1)]
        );
        assert!(units("").is_empty());
    }

    #[test]
    fn drawn_text_has_the_same_cells_when_it_is_read_again() {
        for text in [
            "\u{301}a \u{302}b\t\u{303}",
            "दीहिन्दी",
            "👨\u{200d}👩 ❤️ 🇫🇷🇯",
            "\u{93f}x",
        ] {
            let drawn = pad_text(text, 0);
            assert_eq!(text_cells(&drawn), text_cells(text), "{text:?}");
            assert_eq!(pad_text(&drawn, 0), drawn, "{text:?}");
            let marks = |s: &str| {
                s.chars()
                    .filter(|&c| !is_ignored(c) && is_mark(c))
                    .collect::<Vec<_>>()
            };
            assert_eq!(marks(&drawn), marks(text));
            assert_eq!(
                pad_text(text, 20)
                    .chars()
                    .rev()
                    .take_while(|c| *c == ' ')
                    .count(),
                20 - text_cells(text)
            );
        }
    }

    #[test]
    fn emoji_units_cut_overwrite_and_pad_as_one_unit() {
        let england = "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
        for emoji in [
            "日",
            "❤️",
            "👨\u{200d}👩\u{200d}👧",
            "🇫🇷",
            "👍🏽",
            "1\u{fe0f}\u{20e3}",
            england,
        ] {
            let text = format!("{emoji}{emoji}x");
            assert_eq!(text_cells(&text), 5, "{emoji}");
            assert_eq!(truncate_to_width(&text, 3, ""), emoji, "{emoji}");
            assert_eq!(pad_text(emoji, 4), format!("{emoji}  "), "{emoji}");
            let mut canvas = crate::core::AsciiCanvas::new(4, 1);
            canvas.draw_text(0, 0, &format!("{emoji}ab"));
            assert_eq!(canvas.to_string(), format!("{emoji}ab"), "{emoji}");
            // An overwrite of the second cell removes the full unit, as for 日.
            canvas.set_char(1, 0, '#');
            assert_eq!(canvas.to_string(), "#ab", "{emoji}");
        }
    }

    #[test]
    fn a_character_that_is_not_drawn_does_not_change_a_unit() {
        let controls = ('\u{202a}'..='\u{202e}')
            .chain('\u{2066}'..='\u{2069}')
            .chain(['\u{200b}', '\u{1b}', '\u{feff}', '\u{ad}', '\u{61c}']);
        for control in controls {
            for text in [
                format!("🏽\u{200d}{control}🏴"),
                format!("👨\u{200d}{control}👩"),
                format!("❤{control}\u{fe0f}"),
                format!("e{control}\u{301}x"),
                format!("{control}🏽\u{200d}"),
            ] {
                // The drawn text has no control, so it must have the same units.
                let drawn = pad_text(&text, 0);
                assert_eq!(text_cells(&drawn), text_cells(&text), "{text:?}");
                let mut canvas = crate::core::AsciiCanvas::new(1, 1);
                canvas.draw_text(0, 0, &format!("|{text}|"));
                assert_eq!(canvas.width(), text_cells(&format!("|{text}|")), "{text:?}");
            }
        }
        // A lone skin tone has a base of one cell, and the joined emoji uses 2.
        assert_eq!(text_cells("🏽\u{200d}\u{202e}🏴"), 3);
    }

    proptest::proptest! {
        #[test]
        fn cuts_wraps_and_drawing_use_the_same_cells(
            text in "[ab1 \t\u{1b}─日é\u{301}\u{e33}\u{e35}नि\u{94d}ल\u{93f}ا👨👩👍🏴❤\u{fe0f}\u{200d}\u{200b}\u{202e}\u{20e3}\u{e0067}\u{e007f}🏽🇫🇷]{0,24}",
            max in 0usize..12,
        ) {
            let drawn = pad_text(&text, 0);
            assert_eq!(text_cells(&drawn), text_cells(&text));
            assert_eq!(pad_text(&drawn, 0), drawn);
            let mut canvas = crate::core::AsciiCanvas::new(1, 1);
            canvas.draw_text(0, 0, &format!("|{text}|"));
            assert_eq!(canvas.width(), text_cells(&format!("|{text}|")));
            assert_eq!(canvas.to_string(), pad_text(&format!("|{text}|"), 0));

            let cut = truncate_to_width(&text, max, "");
            assert!(text_cells(&cut) <= max && drawn.starts_with(&cut));
            let rest = drawn[cut.len()..].chars().next();
            assert!(!rest.is_some_and(is_mark));
            for line in wrap_label(&text, max.max(1)) {
                assert!(text_cells(&line) <= max.max(1) || !line.contains(' '));
            }
        }
    }

    #[test]
    fn each_plain_character_is_one_unit() {
        let plain: String = ('\0'..=char::MAX).filter(|&c| is_plain(c)).collect();
        for c in plain.chars() {
            assert_eq!(c.width(), Some(1), "{c:?}");
            assert!(SPACING_MARKS.iter().all(|r| !(r.0..=r.1).contains(&c)));
        }
        assert!(is_plain_text(&plain));
        assert!(text_units(&plain).all(|(unit, cells)| (unit.chars().count(), cells) == (1, 1)));
        assert_eq!(text_units(&plain).count(), text_cells(&plain));
    }

    #[test]
    fn spacing_marks_are_in_order() {
        assert!(SPACING_MARKS.iter().all(|(first, last)| first <= last));
        assert!(SPACING_MARKS.windows(2).all(|pair| pair[0].1 < pair[1].0));
        // A cut must not separate these from the letter before them
        for c in ['\u{93f}', '\u{940}', '\u{e33}', '\u{1f3fd}', '\u{16f87}'] {
            assert!(is_mark(c), "{c:?}");
        }
        for c in ['a', 'क', 'น', '日', '│', '❤', '👩'] {
            assert!(!is_mark(c), "{c:?}");
        }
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
