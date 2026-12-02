//! Integration tests for the architecture diagram plugin
//!
//! Exercises real examples from the mermaid documentation
//! (packages/mermaid/src/docs/syntax/architecture.md) through the full
//! DiagramPipeline (parse → layout → render).

use figurehead::core::{CharacterSet, Diagnostics, DiagramPipeline, RenderConfig};
use figurehead::plugins::architecture::ArchitecturePipeline;

fn render(input: &str) -> String {
    ArchitecturePipeline
        .render(input, &RenderConfig::default(), &mut Diagnostics::default())
        .unwrap_or_else(|e| panic!("failed to render:\n{}\nerror: {}", input, e))
}

fn render_with_style(input: &str, style: CharacterSet) -> String {
    let config = RenderConfig {
        style,
        ..Default::default()
    };
    ArchitecturePipeline
        .render(input, &config, &mut Diagnostics::default())
        .unwrap_or_else(|e| panic!("failed to render:\n{}\nerror: {}", input, e))
}

// ---------------------------------------------------------------------------
// Detection
// ---------------------------------------------------------------------------

#[test]
fn detects_architecture_header() {
    assert!(ArchitecturePipeline.confidence("architecture-beta\n  service db") > 0.5);
    assert!(ArchitecturePipeline.confidence("  architecture-beta") > 0.5);
    assert_eq!(ArchitecturePipeline.confidence("flowchart LR\n A-->B"), 0.0);
    assert_eq!(ArchitecturePipeline.confidence("erDiagram\n A"), 0.0);
}

// ---------------------------------------------------------------------------
// Doc examples
// ---------------------------------------------------------------------------

/// First example in the mermaid docs: a cloud group with four services
#[test]
fn doc_example_api_group() {
    let input = r#"architecture-beta
    group api(cloud)[API]

    service db(database)[Database] in api
    service disk1(disk)[Storage] in api
    service disk2(disk)[Storage] in api
    service server(server)[Server] in api

    db:L -- R:server
    disk1:T -- B:server
    disk2:T -- B:db
"#;
    let out = render(input);
    for needle in [
        "(cloud) API",
        "(db) Database",
        "(srv) Server",
        "(disk) Storage",
    ] {
        assert!(out.contains(needle), "missing {:?} in:\n{}", needle, out);
    }
    // Group frame uses double-line borders with the label embedded
    assert!(out.contains('╔'), "missing group frame in:\n{}", out);
    assert!(out.contains('╚'), "missing group frame in:\n{}", out);
    // Edges exist
    assert!(out.contains('─'), "missing horizontal edge in:\n{}", out);
    assert!(out.contains('│'), "missing vertical edge in:\n{}", out);
}

/// Junction example from the docs: 4-way splits between edges
#[test]
fn doc_example_junctions() {
    let input = r#"architecture-beta
    service left_disk(disk)[Disk]
    service top_disk(disk)[Disk]
    service bottom_disk(disk)[Disk]
    service top_gateway(internet)[Gateway]
    service bottom_gateway(internet)[Gateway]
    junction junctionCenter
    junction junctionRight

    left_disk:R -- L:junctionCenter
    top_disk:B -- T:junctionCenter
    bottom_disk:T -- B:junctionCenter
    junctionCenter:R -- L:junctionRight
    top_gateway:B -- T:junctionRight
    bottom_gateway:T -- B:junctionRight
"#;
    let out = render(input);
    assert!(out.contains("(disk) Disk"), "missing disk in:\n{}", out);
    assert!(
        out.contains("(net) Gateway"),
        "missing gateway in:\n{}",
        out
    );
    // Junctions render as cross points
    assert!(out.contains('┼'), "missing junction cross in:\n{}", out);
}

/// Icon-pack example from the docs: unknown icons are omitted, not errors
#[test]
fn doc_example_icon_packs() {
    let input = r#"architecture-beta
    group api(logos:aws-lambda)[API]

    service db(logos:aws-aurora)[Database] in api
    service disk1(logos:aws-glacier)[Storage] in api
    service disk2(logos:aws-s3)[Storage] in api
    service server(logos:aws-ec2)[Server] in api

    db:L -- R:server
    disk1:T -- B:server
    disk2:T -- B:db
"#;
    let out = render(input);
    for needle in ["API", "Database", "Storage", "Server"] {
        assert!(out.contains(needle), "missing {:?} in:\n{}", needle, out);
    }
    assert!(!out.contains("logos"), "icon pack leaked into:\n{}", out);
}

/// `{group}` edge modifier example from the docs
#[test]
fn doc_example_edge_out_of_group() {
    let input = r#"architecture-beta
    group groupOne[Group One]
    group groupTwo[Group Two]
    service server(server)[Server] in groupOne
    service subnet(internet)[Subnet] in groupTwo

    server{group}:B --> T:subnet{group}
"#;
    let out = render(input);
    assert!(out.contains("Group One"), "missing group one in:\n{}", out);
    assert!(out.contains("Group Two"), "missing group two in:\n{}", out);
    assert!(out.contains('▼'), "missing arrowhead in:\n{}", out);
}

// ---------------------------------------------------------------------------
// Syntax variations
// ---------------------------------------------------------------------------

#[test]
fn nested_groups_render_nested_frames() {
    let input = r#"architecture-beta
    group public_api(cloud)[Public API]
    group private_api(cloud)[Private API] in public_api
    service db(database)[Database] in private_api
"#;
    let out = render(input);
    assert!(
        out.contains("Public API"),
        "missing outer group in:\n{}",
        out
    );
    assert!(
        out.contains("Private API"),
        "missing inner group in:\n{}",
        out
    );
    assert!(
        out.contains("(db) Database"),
        "missing service in:\n{}",
        out
    );
    // Two frames: at least two top-left double corners
    assert_eq!(
        out.matches('╔').count(),
        2,
        "expected 2 frames in:\n{}",
        out
    );
}

#[test]
fn bare_service_uses_id_as_label() {
    let out = render("architecture-beta\n    service db\n");
    assert!(out.contains("db"), "missing id label in:\n{}", out);
}

#[test]
fn arrows_render_on_correct_ends() {
    let out = render("architecture-beta\n service a[A]\n service b[B]\n a:R --> L:b\n");
    assert!(out.contains('▶'), "missing right arrowhead in:\n{}", out);

    let out = render("architecture-beta\n service a[A]\n service b[B]\n a:R <-- L:b\n");
    assert!(out.contains('◀'), "missing left arrowhead in:\n{}", out);

    let out = render("architecture-beta\n service a[A]\n service b[B]\n a:B <--> T:b\n");
    assert!(
        out.contains('▲') && out.contains('▼'),
        "missing bidirectional arrowheads in:\n{}",
        out
    );
}

#[test]
fn edge_title_is_rendered() {
    let out = render("architecture-beta\n service a[A]\n service b[B]\n a:R -[Queries]- L:b\n");
    assert!(out.contains("Queries"), "missing edge label in:\n{}", out);
}

#[test]
fn vertical_edge_between_stacked_services() {
    let out = render("architecture-beta\n service a[Top]\n service b[Bottom]\n a:B -- T:b\n");
    let top_line = out.lines().position(|l| l.contains("Top")).unwrap();
    let bottom_line = out.lines().position(|l| l.contains("Bottom")).unwrap();
    assert!(top_line < bottom_line, "stacking order wrong in:\n{}", out);
    assert!(out.contains('│'), "missing vertical edge in:\n{}", out);
}

#[test]
fn mixed_sides_produce_bent_edge() {
    let out = render("architecture-beta\n service a[A]\n service b[B]\n a:T -- L:b\n");
    assert!(
        out.contains('─') && out.contains('│'),
        "expected a bent edge in:\n{}",
        out
    );
}

#[test]
fn icon_text_string_is_used_as_tag() {
    let out = render("architecture-beta\n service db \"D\" [Database]\n");
    assert!(
        out.contains("(D) Database"),
        "missing icon text in:\n{}",
        out
    );
}

// ---------------------------------------------------------------------------
// Robustness
// ---------------------------------------------------------------------------

#[test]
fn tolerates_frontmatter_comments_crlf_and_indentation() {
    let input = "---\ntitle: My Arch\n---\r\narchitecture-beta\r\n%% a comment\r\n\tservice a[A]\r\n\tservice b[B]\r\n\ta:R -- L:b\r\n";
    let out = render(input);
    assert!(out.contains('A'), "missing A in:\n{}", out);
    assert!(out.contains('B'), "missing B in:\n{}", out);
}

#[test]
fn title_and_accessibility_statements_are_ignored() {
    let input = "architecture-beta\n    title Simple Architecture Diagram\n    accTitle: Acc Title\n    accDescr: Acc Description\n    service db(database)[Database]\n";
    let out = render(input);
    assert!(
        out.contains("(db) Database"),
        "missing service in:\n{}",
        out
    );
    assert!(!out.contains("Acc Title"), "accTitle leaked into:\n{}", out);
}

#[test]
fn multiline_accdescr_is_ignored() {
    let input = "architecture-beta\n    accDescr {\n        Multi line\n        description\n    }\n    service db[DB]\n";
    let out = render(input);
    assert!(out.contains("DB"), "missing service in:\n{}", out);
    assert!(
        !out.contains("Multi line"),
        "accDescr leaked into:\n{}",
        out
    );
}

#[test]
fn edge_to_undeclared_service_is_skipped_not_fatal() {
    let out = render("architecture-beta\n service a[A]\n a:R -- L:ghost\n");
    assert!(out.contains('A'), "missing service in:\n{}", out);
}

#[test]
fn empty_diagram_fails_gracefully() {
    assert!(ArchitecturePipeline
        .render(
            "architecture-beta\n",
            &RenderConfig::default(),
            &mut Diagnostics::default()
        )
        .is_err());
}

// ---------------------------------------------------------------------------
// Character sets
// ---------------------------------------------------------------------------

#[test]
fn ascii_style_has_no_unicode() {
    let input = r#"architecture-beta
    group api(cloud)[API]
    service db(database)[Database] in api
    service server(server)[Server] in api
    junction j in api
    db:R -- L:j
    j:R --> L:server
"#;
    let out = render_with_style(input, CharacterSet::Ascii);
    assert!(out.is_ascii(), "non-ascii output:\n{}", out);
    assert!(out.contains('+'), "missing ascii borders in:\n{}", out);
    assert!(out.contains('>'), "missing ascii arrowhead in:\n{}", out);
}

#[test]
fn unicode_style_uses_box_drawing() {
    let out = render("architecture-beta\n service a[A]\n service b[B]\n a:R -- L:b\n");
    assert!(
        out.contains('┌') && out.contains('└'),
        "missing box drawing in:\n{}",
        out
    );
}
