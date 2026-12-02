//! Parity tests for the pie, packet, and info diagram plugins
//!
//! Uses real examples from the mermaid documentation
//! (mermaid/packages/mermaid/src/docs/syntax/pie.md and packet.md).

use figurehead::core::{CharacterSet, RenderConfig};
use figurehead::plugins::orchestrator::Orchestrator;

fn convert(input: &str) -> anyhow::Result<String> {
    Orchestrator::with_all_plugins().process(input)
}

fn convert_with_style(input: &str, style: CharacterSet) -> anyhow::Result<String> {
    let config = RenderConfig {
        style,
        ..Default::default()
    };
    Orchestrator::all_plugins(config).process(input)
}

// ---------------------------------------------------------------------------
// pie
// ---------------------------------------------------------------------------

const PIE_PETS: &str = r#"pie title Pets adopted by volunteers
    "Dogs" : 386
    "Cats" : 85
    "Rats" : 15
"#;

#[test]
fn pie_doc_example_renders_title_and_slices() {
    let out = convert(PIE_PETS).unwrap();
    assert!(out.contains("Pets adopted by volunteers"), "{out}");
    assert!(out.contains("Dogs"), "{out}");
    assert!(out.contains("Cats"), "{out}");
    assert!(out.contains("Rats"), "{out}");
    // percentages: 386/486 = 79.4%, 85/486 = 17.5%, 15/486 = 3.1%
    assert!(out.contains("79.4%"), "{out}");
    assert!(out.contains("17.5%"), "{out}");
    assert!(out.contains("3.1%"), "{out}");
}

#[test]
fn pie_slices_sorted_descending_by_value() {
    let input = "pie\n    \"Small\" : 10\n    \"Big\" : 90\n";
    let out = convert(input).unwrap();
    let big = out.find("Big").expect("Big missing");
    let small = out.find("Small").expect("Small missing");
    assert!(big < small, "Big should be rendered before Small:\n{out}");
}

#[test]
fn pie_show_data_appends_raw_values() {
    let input = r#"pie showData
    title Key elements in Product X
    "Calcium" : 42.96
    "Potassium" : 50.05
    "Magnesium" : 10.01
    "Iron" :  5
"#;
    let out = convert(input).unwrap();
    assert!(out.contains("Key elements in Product X"), "{out}");
    assert!(out.contains("42.96"), "{out}");
    assert!(out.contains("50.05"), "{out}");
    assert!(out.contains("10.01"), "{out}");
    // integer values print without trailing decimals
    assert!(out.contains(" 5"), "{out}");
    // Potassium is the largest slice, so it comes first
    let potassium = out.find("Potassium").unwrap();
    let calcium = out.find("Calcium").unwrap();
    assert!(potassium < calcium, "{out}");
}

#[test]
fn pie_without_show_data_hides_raw_values() {
    let out = convert(PIE_PETS).unwrap();
    assert!(!out.contains("386"), "{out}");
}

#[test]
fn pie_unicode_uses_block_bars() {
    let out = convert_with_style(PIE_PETS, CharacterSet::Unicode).unwrap();
    assert!(out.contains('█'), "{out}");
}

#[test]
fn pie_ascii_uses_hash_bars() {
    let out = convert_with_style(PIE_PETS, CharacterSet::Ascii).unwrap();
    assert!(out.contains('#'), "{out}");
    assert!(!out.contains('█'), "{out}");
}

#[test]
fn pie_tolerates_comments_blank_lines_crlf_and_indentation() {
    let input =
        "pie\r\n\r\n%% a comment\r\n    \"A\" : 30 %% trailing comment\r\n\r\n    \"B\" : 70\r\n";
    let out = convert(input).unwrap();
    assert!(out.contains('A'), "{out}");
    assert!(out.contains('B'), "{out}");
    assert!(out.contains("70.0%"), "{out}");
}

#[test]
fn pie_tolerates_yaml_frontmatter() {
    let input = "---\nconfig:\n  pie:\n    textPosition: 0.5\n---\npie\n  \"X\" : 1\n  \"Y\" : 3\n";
    let out = convert(input).unwrap();
    assert!(out.contains('X'), "{out}");
    assert!(out.contains("75.0%"), "{out}");
}

#[test]
fn pie_title_on_separate_line() {
    let input = "pie\n  title My Chart\n  \"A\" : 1\n";
    let out = convert(input).unwrap();
    assert!(out.contains("My Chart"), "{out}");
}

#[test]
fn pie_ignores_accessibility_statements() {
    let input = "pie\n  accTitle: Accessible title\n  accDescr: Accessible description\n  \"A\" : 5\n  \"B\" : 5\n";
    let out = convert(input).unwrap();
    assert!(!out.contains("Accessible"), "{out}");
    assert!(out.contains("50.0%"), "{out}");
}

#[test]
fn pie_ignores_multiline_acc_descr() {
    let input = "pie\n  accDescr {\n    multi line\n    description\n  }\n  \"A\" : 5\n";
    let out = convert(input).unwrap();
    assert!(!out.contains("multi line"), "{out}");
    assert!(out.contains('A'), "{out}");
}

#[test]
fn pie_rejects_negative_values() {
    let input = "pie\n  \"A\" : -5\n";
    assert!(convert(input).is_err());
}

#[test]
fn pie_rejects_unknown_statements() {
    let input = "pie\n  this is not valid\n";
    assert!(convert(input).is_err());
}

#[test]
fn pie_empty_dataset_is_not_an_error() {
    let out = convert("pie title Empty\n").unwrap();
    assert!(out.contains("Empty"), "{out}");
}

#[test]
fn pie_duplicate_labels_keep_first_value() {
    let input = "pie showData\n  \"A\" : 10\n  \"A\" : 99\n  \"B\" : 10\n";
    let out = convert(input).unwrap();
    assert!(out.contains("50.0%"), "{out}");
    assert!(!out.contains("99"), "{out}");
}

// ---------------------------------------------------------------------------
// packet
// ---------------------------------------------------------------------------

const PACKET_TCP: &str = r#"packet
0-15: "Source Port"
16-31: "Destination Port"
32-63: "Sequence Number"
64-95: "Acknowledgment Number"
96-99: "Data Offset"
100-105: "Reserved"
106: "URG"
107: "ACK"
108: "PSH"
109: "RST"
110: "SYN"
111: "FIN"
112-127: "Window"
128-143: "Checksum"
144-159: "Urgent Pointer"
160-191: "(Options and Padding)"
192-255: "Data (variable length)"
"#;

const PACKET_UDP: &str = r#"packet
title UDP Packet
+16: "Source Port"
+16: "Destination Port"
32-47: "Length"
48-63: "Checksum"
64-95: "Data (variable length)"
"#;

#[test]
fn packet_tcp_doc_example_renders() {
    let out = convert_with_style(PACKET_TCP, CharacterSet::Ascii).unwrap();
    assert!(out.contains("Source Port"), "{out}");
    assert!(out.contains("Destination Port"), "{out}");
    assert!(out.contains("Sequence Number"), "{out}");
    assert!(out.contains("Window"), "{out}");
    // Classic RFC-style box drawing
    assert!(out.contains("+-+-+"), "{out}");
    // Bit ruler
    assert!(out.contains("0 1 2 3 4 5 6 7 8 9 0 1"), "{out}");
    // Single-bit fields are truncated to their first letter
    assert!(out.contains("|U|A|P|R|S|F|"), "{out}");
}

#[test]
fn packet_udp_doc_example_uses_plus_bits_syntax() {
    let out = convert_with_style(PACKET_UDP, CharacterSet::Ascii).unwrap();
    assert!(out.contains("UDP Packet"), "{out}");
    assert!(out.contains("Source Port"), "{out}");
    assert!(out.contains("Length"), "{out}");
    assert!(out.contains("Checksum"), "{out}");
}

#[test]
fn packet_byte_offsets_shown_per_row() {
    // TCP packet has 256 bits = 32 bytes: rows start at bytes 0, 4, 8, ...
    let out = convert_with_style(PACKET_TCP, CharacterSet::Ascii).unwrap();
    let has_offsets = out.lines().any(|l| l.trim_start().starts_with('0'))
        && out.lines().any(|l| l.trim_start().starts_with('4'))
        && out.lines().any(|l| l.trim_start().starts_with("28"));
    assert!(has_offsets, "{out}");
}

#[test]
fn packet_field_wraps_across_rows() {
    // 0-47 spans row 0 (bits 0-31) and row 1 (bits 32-47)
    let input = "packet\n0-47: \"Long Field\"\n48-63: \"Tail\"\n";
    let out = convert_with_style(input, CharacterSet::Ascii).unwrap();
    let count = out.matches("Long Field").count();
    assert_eq!(count, 2, "wrapped field should appear in both rows:\n{out}");
}

#[test]
fn packet_beta_header_accepted() {
    let input = "packet-beta\n0-7: \"Field\"\n";
    let out = convert(input).unwrap();
    assert!(out.contains("Field"), "{out}");
}

#[test]
fn packet_unicode_style_uses_box_drawing() {
    let out = convert_with_style(PACKET_UDP, CharacterSet::Unicode).unwrap();
    assert!(out.contains('┌'), "{out}");
    assert!(out.contains('│'), "{out}");
    assert!(out.contains('┴'), "{out}");
    assert!(!out.contains("+-+"), "{out}");
}

#[test]
fn packet_rejects_non_contiguous_blocks() {
    let input = "packet\n0-7: \"A\"\n16-31: \"B\"\n";
    let err = convert(input).unwrap_err().to_string();
    assert!(err.contains("contiguous"), "{err}");
}

#[test]
fn packet_rejects_end_before_start() {
    let input = "packet\n15-0: \"Backwards\"\n";
    assert!(convert(input).is_err());
}

#[test]
fn packet_rejects_zero_bit_field() {
    let input = "packet\n+0: \"Empty\"\n";
    assert!(convert(input).is_err());
}

#[test]
fn packet_rejects_too_large_packets() {
    for (input, line) in [
        // First, because it uses little memory if the limit is broken
        ("packet\n0-320000: \"x\"\n", "Line 2:"),
        ("packet\n0-999999999: \"x\"\n", "Line 2:"),
        ("packet\n+320001: \"x\"\n", "Line 2:"),
        ("packet\n+200000: \"x\"\n+200000: \"y\"\n", "Line 3:"),
        ("packet\n0-319999: \"x\"\n320000: \"y\"\n", "Line 3:"),
        // u64 overflow
        (
            "packet\n+8: \"x\"\n+18446744073709551615: \"y\"\n",
            "Line 3:",
        ),
        ("packet\n0-18446744073709551615: \"x\"\n", "Line 2:"),
    ] {
        // `map(drop)` keeps a huge diagram out of the failure message.
        let err = convert(input).map(drop).unwrap_err().to_string();
        assert!(err.contains(line), "{input}: {err}");
        assert!(err.contains("too large"), "{input}: {err}");
    }
}

#[test]
fn packet_accepts_the_largest_size() {
    assert!(convert("packet\n0-319999: \"x\"\n").is_ok());
}

#[test]
fn packet_tolerates_inline_comments_and_blank_lines() {
    let input = "packet\n\n0: \"F\" %% Single-bit block\n%% full line comment\n1-8: \"G\"\n";
    let out = convert_with_style(input, CharacterSet::Ascii).unwrap();
    assert!(out.contains('F'), "{out}");
    assert!(out.contains('G'), "{out}");
}

#[test]
fn packet_tolerates_yaml_frontmatter() {
    let input = "---\ntitle: \"TCP Packet\"\n---\npacket\n0-15: \"Source Port\"\n16-31: \"Destination Port\"\n";
    let out = convert(input).unwrap();
    assert!(out.contains("Source Port"), "{out}");
}

#[test]
fn packet_ignores_accessibility_statements() {
    let input = "packet\naccTitle: acc\naccDescr: desc\n0-7: \"Field\"\n";
    let out = convert(input).unwrap();
    assert!(out.contains("Field"), "{out}");
    assert!(!out.contains("acc"), "{out}");
}

#[test]
fn packet_empty_is_not_an_error() {
    let out = convert("packet\n").unwrap();
    assert!(out.is_empty() || !out.contains('|'), "{out}");
}

#[test]
fn packet_partial_last_row_renders() {
    let input = "packet\n0-3: \"Nibble\"\n";
    let out = convert_with_style(input, CharacterSet::Ascii).unwrap();
    assert!(out.contains("Nibble"), "{out}");
    // last row only spans 4 bits => 9 columns of box
    assert!(out.contains("+-+-+-+-+"), "{out}");
}

// ---------------------------------------------------------------------------
// info
// ---------------------------------------------------------------------------

#[test]
fn info_renders_version_string() {
    let out = convert("info\n").unwrap();
    assert_eq!(out.trim(), format!("v{}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn info_show_info_renders_version_string() {
    let out = convert("info showInfo\n").unwrap();
    assert_eq!(out.trim(), format!("v{}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn info_show_info_on_next_line() {
    let out = convert("info\n  showInfo\n").unwrap();
    assert_eq!(out.trim(), format!("v{}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn info_tolerates_comments_and_frontmatter() {
    let input = "---\ntitle: hello\n---\n%% comment\ninfo\n";
    let out = convert(input).unwrap();
    // The central preprocessor renders the frontmatter title above the output
    assert!(out.contains("hello"));
    assert!(out.contains(&format!("v{}", env!("CARGO_PKG_VERSION"))));
}

// ---------------------------------------------------------------------------
// detection
// ---------------------------------------------------------------------------

#[test]
fn detection_picks_correct_plugin() {
    let orchestrator = Orchestrator::with_all_plugins();
    assert_eq!(
        orchestrator.detect_diagram_type(PIE_PETS).unwrap(),
        "pie".to_string()
    );
    assert_eq!(
        orchestrator.detect_diagram_type(PACKET_UDP).unwrap(),
        "packet".to_string()
    );
    assert_eq!(
        orchestrator.detect_diagram_type("info showInfo").unwrap(),
        "info".to_string()
    );
}

#[test]
fn detection_works_through_frontmatter() {
    let orchestrator = Orchestrator::with_all_plugins();
    let input = "---\ntitle: x\n---\npie\n  \"A\" : 1\n";
    assert_eq!(
        orchestrator.detect_diagram_type(input).unwrap(),
        "pie".to_string()
    );
}

#[test]
fn packet_legend_gives_the_full_text_of_a_cut_label() {
    let input = "packet\n0-3: \"Data Offset\"\n4: \"SYN\"\n5-7: \"Res\"\n8-71: \"Very long field name that the box cuts on two rows\"\n";
    let output = convert(input).unwrap();
    let legend: Vec<&str> = output.lines().skip_while(|l| !l.is_empty()).collect();
    assert_eq!(
        legend,
        [
            "",
            "  0-3: Data Offset",
            "  4: SYN",
            "  8-71: Very long field name that the box cuts on two rows",
        ],
        "{output}"
    );
    // No legend when each label fits. The blank line follows the title.
    let udp = convert(PACKET_UDP).unwrap();
    assert_eq!(udp.lines().filter(|l| l.is_empty()).count(), 1, "{udp}");
}
