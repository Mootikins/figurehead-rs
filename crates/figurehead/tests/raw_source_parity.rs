//! Direct calls on raw text must give the same result as calls on clean text.
//! The orchestrator cleans the text first, so its tests cannot check this.

use figurehead::core::{prepend_title, Diagnostics};
use figurehead::plugins::{default_pipelines, Orchestrator};
use figurehead::RenderConfig;
use std::path::Path;

/// Read all the samples as (diagram type, text)
fn samples() -> Vec<(String, String)> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let mut samples: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "mmd"))
        .map(|path| {
            let name = path.file_stem().unwrap().to_str().unwrap();
            let name = name.split_once('_').unwrap().1.to_string();
            (name, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    samples.sort();
    samples
}

fn process(name: &str, input: &str) -> String {
    let orchestrator = Orchestrator::all_plugins(RenderConfig::default());
    match name {
        "flowchart" => orchestrator.process_flowchart(input),
        "sequence" => orchestrator.process_sequence(input),
        "class" => orchestrator.process_class(input),
        "state" => orchestrator.process_state(input),
        "gitgraph" => orchestrator.process_gitgraph(input),
        _ => default_pipelines()
            .iter()
            .find(|pipeline| pipeline.name() == name)
            .unwrap_or_else(|| panic!("no pipeline for {name}"))
            .render(input, &RenderConfig::default(), &mut Diagnostics::default()),
    }
    .unwrap_or_else(|error| panic!("{name}: {error}\n{input}"))
}

#[test]
fn raw_text_gives_the_same_result_as_clean_text() {
    let samples = samples();
    assert_eq!(samples.len(), 23);
    for (name, clean) in samples {
        let expected = process(&name, &clean);
        let header = "---\nconfig:\n  theme: dark\n---\n";
        let commented = clean.replace('\n', "\n  %% comment\n");
        for raw in [
            format!("{header}{clean}"),
            format!("\n\n  ---\n  config:\n    theme: dark\n  ---\n{clean}"),
            format!("%% comment\n\n%%{{init: {{\"theme\": \"dark\"}}}}%%\n{clean}"),
            commented.clone(),
            format!("{header}%% comment\n{commented}").replace('\n', "\r\n"),
        ] {
            assert_eq!(process(&name, &raw), expected, "{name}:\n{raw}");
        }
    }
}

#[test]
fn second_frontmatter_block_is_ignored_rejected_or_adds_a_state_title() {
    let mut orchestrator = Orchestrator::all_plugins(RenderConfig::default());
    orchestrator.register_default_detectors();
    for (name, clean) in samples() {
        let one = format!("---\ntitle: One\n---\n{clean}");
        let two = format!("---\ntitle: One\n---\n---\ntitle: Two\n---\n{clean}");
        match name.as_str() {
            "flowchart" | "sequence" | "class" | "gitgraph" | "pie" | "timeline" | "sankey"
            | "block" | "packet" | "kanban" | "info" => assert_eq!(
                orchestrator.process(&two).unwrap(),
                orchestrator.process(&one).unwrap(),
                "{name}"
            ),
            // These detectors do not accept a second block.
            "er" | "gantt" | "mindmap" | "journey" | "architecture" | "treemap" | "requirement"
            | "c4" => assert!(orchestrator.process(&two).is_err(), "{name}"),
            "state" => {
                let second = process("state", &format!("---\ntitle: Two\n---\n{clean}"));
                assert_eq!(
                    orchestrator.process(&two).unwrap(),
                    prepend_title(&second, Some("One"))
                );
            }
            // No check for quadrant, xychart and radar: the detector selects flowchart.
            _ => {}
        }
    }
}

#[test]
fn direct_calls_show_the_frontmatter_title() {
    for (name, body) in [
        ("state", "stateDiagram-v2\nA --> B\n"),
        ("gitgraph", "gitGraph\ncommit\n"),
    ] {
        for raw in [
            format!("---\ntitle: My title\n---\n{body}"),
            format!("  ---\r\n  title: My title\r\n  ---\r\n{body}"),
        ] {
            let output = process(name, &raw);
            assert_eq!(output.lines().next().unwrap().trim(), "My title", "{name}");
        }
    }
}

#[test]
fn accessibility_text_is_ignored() {
    let block = "accTitle: A title\naccDescr: One line\naccDescr {\n  bogus {\n  commit more }\n";
    // These parsers also accept other letter case, and a keyword without `:` or `{`.
    let loose = "ACCTITLE A title\naccdescr One line\naccdescr{\n  bogus\n}\n";
    for (name, clean) in samples() {
        let ignores_loose = match name.as_str() {
            "gantt" | "xychart" | "quadrant" | "gitgraph" => true,
            // Mermaid reads a timeline or journey keyword without `:` as text.
            "pie" | "packet" | "treemap" | "block" | "c4" | "timeline" | "journey" => false,
            _ => continue,
        };
        let expected = process(&name, &clean);
        let end = clean.trim_end();
        assert_eq!(process(&name, &format!("{end}\n{block}")), expected);
        if ignores_loose {
            assert_eq!(process(&name, &format!("{end}\n{loose}")), expected);
        }
    }
}
