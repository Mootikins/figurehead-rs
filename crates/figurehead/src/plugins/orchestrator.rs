//! Plugin orchestrator for coordinating the diagram processing pipeline
//!
//! The orchestrator manages the flow of data through all plugins:
//! Detector → Parser → Database → Layout → Renderer

use anyhow::Result;
use std::collections::BTreeMap;
use tracing::span::EnteredSpan;
use tracing::{debug, info, info_span, span, trace, warn, Level};

use crate::core::{
    first_word, prepend_title, preprocess, Detector, Diagnostics, DiagramPipeline, RenderConfig,
};
use crate::plugins::flowchart::{FlowchartDatabase, FlowchartPipeline};

/// Types whose own detection a registered detector of the same name replaces.
/// For all other types, the detector and the pipeline both count.
const DETECTOR_TYPES: [&str; 5] = ["class", "flowchart", "gitgraph", "sequence", "state"];

/// Plugin orchestrator that coordinates the entire pipeline
///
/// The orchestrator finds the diagram type of the input and runs the
/// [`DiagramPipeline`] with that name.
#[derive(Default)]
pub struct Orchestrator {
    // If two confidence values are equal, the first detector or pipeline wins.
    detectors: BTreeMap<String, Box<dyn Detector>>,
    pipelines: Vec<Box<dyn DiagramPipeline>>,
    render_config: RenderConfig,
}

impl Orchestrator {
    /// Create a new empty orchestrator
    pub fn new() -> Self {
        Self::default()
    }

    /// Create orchestrator with flowchart plugins using default config
    pub fn with_flowchart_plugins() -> Self {
        Self::flowchart(RenderConfig::default())
    }

    /// Create orchestrator with flowchart plugins and render config
    pub fn flowchart(config: RenderConfig) -> Self {
        Self {
            pipelines: vec![Box::new(FlowchartPipeline)],
            render_config: config,
            ..Self::default()
        }
    }

    /// Create orchestrator with all plugins using default config
    pub fn with_all_plugins() -> Self {
        Self::all_plugins(RenderConfig::default())
    }

    /// Create orchestrator with all plugins and render config
    pub fn all_plugins(config: RenderConfig) -> Self {
        Self {
            pipelines: crate::plugins::default_pipelines(),
            render_config: config,
            ..Self::default()
        }
    }

    /// Register a self-contained diagram pipeline
    ///
    /// Pipelines participate in detection alongside registered detectors and
    /// are dispatched by name from [`Orchestrator::process`].
    pub fn register_pipeline(&mut self, pipeline: Box<dyn DiagramPipeline>) {
        self.pipelines.push(pipeline);
    }

    /// Register a detector plugin
    ///
    /// This replaces a detector that already has this name.
    pub fn register_detector(&mut self, name: String, detector: Box<dyn Detector>) {
        self.detectors.insert(name, detector);
    }

    /// Register the default set of detectors (flowchart, gitgraph, sequence, class, state)
    ///
    /// The pipelines of these types already use these detectors. Thus this is
    /// necessary only to detect these types without their pipelines.
    pub fn register_default_detectors(&mut self) -> &mut Self {
        use crate::plugins::class::ClassDetector;
        use crate::plugins::flowchart::FlowchartDetector;
        use crate::plugins::gitgraph::GitGraphDetector;
        use crate::plugins::sequence::SequenceDetector;
        use crate::plugins::state::StateDetector;
        self.register_detector("flowchart".to_string(), Box::new(FlowchartDetector::new()));
        self.register_detector("gitgraph".to_string(), Box::new(GitGraphDetector::new()));
        self.register_detector("sequence".to_string(), Box::new(SequenceDetector::new()));
        self.register_detector("class".to_string(), Box::new(ClassDetector::new()));
        self.register_detector("state".to_string(), Box::new(StateDetector::new()));
        self
    }

    /// Get available detector names
    pub fn get_detectors(&self) -> Vec<String> {
        self.detectors.keys().cloned().collect()
    }

    /// Check if flowchart plugins are available
    pub fn has_flowchart_plugins(&self) -> bool {
        self.pipeline("flowchart").is_ok()
    }

    /// Detect diagram type from input text
    ///
    /// The input is preprocessed first (frontmatter, `%%{...}%%` directives,
    /// and `%%` comments stripped) so detectors see clean diagram text.
    /// Finds the detector with highest confidence score.
    pub fn detect_diagram_type(&self, input: &str) -> Result<String> {
        let preprocessed = preprocess(input);
        self.detect_diagram_type_preprocessed(&preprocessed.text)
    }

    /// Detect diagram type on already-preprocessed text
    fn detect_diagram_type_preprocessed(&self, input: &str) -> Result<String> {
        // Fast path: an explicit mermaid header keyword on the first content
        // line is authoritative (mirrors mermaid's anchored detector regexes)
        // and immune to keyword substrings elsewhere in the document.
        if let Some(name) = self.route_by_header(input) {
            info!(detector = name, "Detected diagram type via header keyword");
            return Ok(name.to_string());
        }
        self.detect_by_confidence(input)
    }

    /// Find the registered type that has the first word as a header
    fn route_by_header(&self, input: &str) -> Option<&'static str> {
        static DEFAULT_HEADERS: std::sync::OnceLock<Vec<(&'static str, &'static [&'static str])>> =
            std::sync::OnceLock::new();
        let defaults = DEFAULT_HEADERS.get_or_init(|| {
            crate::plugins::default_pipelines()
                .iter()
                .map(|p| (p.name(), p.headers()))
                .collect()
        });
        let word = first_word(input).trim_end_matches([';', ':']);
        let registered = |name| {
            self.detectors.contains_key(name) || self.pipelines.iter().any(|p| p.name() == name)
        };
        // A default type can have only a detector, so also look at its headers.
        defaults
            .iter()
            .copied()
            .chain(self.pipelines.iter().map(|p| (p.name(), p.headers())))
            .find(|&(name, headers)| {
                let ignore_case = matches!(name, "flowchart" | "gitgraph");
                registered(name)
                    && headers.iter().any(|header| {
                        word == *header || ignore_case && word.eq_ignore_ascii_case(header)
                    })
            })
            .map(|(name, _)| name)
    }

    /// Heuristic detection for inputs without an explicit header keyword
    fn detect_by_confidence(&self, input: &str) -> Result<String> {
        let detect_span = span!(Level::INFO, "detect_diagram_type", input_len = input.len());
        let _enter = detect_span.enter();

        trace!("Starting diagram type detection");

        // Find detector or pipeline with highest confidence
        let mut best_match: Option<(&str, f64)> = None;

        let candidates = self
            .detectors
            .iter()
            .map(|(name, detector)| (name.as_str(), detector.confidence(input)))
            .chain(
                self.pipelines
                    .iter()
                    .filter(|pipeline| {
                        !DETECTOR_TYPES.contains(&pipeline.name())
                            || !self.detectors.contains_key(pipeline.name())
                    })
                    .map(|pipeline| (pipeline.name(), pipeline.confidence(input))),
            );

        for (name, confidence) in candidates {
            trace!(detector = name, confidence, "Checking detector");

            if confidence > 0.5 {
                if let Some((_, best_conf)) = best_match {
                    if confidence > best_conf {
                        best_match = Some((name, confidence));
                    }
                } else {
                    best_match = Some((name, confidence));
                }
            }
        }

        if let Some((name, confidence)) = best_match {
            info!(detector = name, confidence, "Detected diagram type");
            return Ok(name.to_string());
        }

        warn!("No suitable detector found for input");
        Err(anyhow::anyhow!("No suitable detector found for input"))
    }

    /// Process input through the complete pipeline
    ///
    /// The input is preprocessed first (frontmatter, `%%{...}%%` directives,
    /// and `%%` comments stripped), then the pipeline of the detected type
    /// runs. A frontmatter `title:` is rendered as a centered line above the
    /// diagram output.
    ///
    /// Only the log shows the parts of the input that the pipeline skips. To
    /// get them, use [`process_with`](Self::process_with).
    pub fn process(&self, input: &str) -> Result<String> {
        self.process_with(input, &mut Diagnostics::default())
    }

    /// Process input as [`process`](Self::process) does, and return both the
    /// rendered output and the detected diagram type.
    pub fn process_with_type(&self, input: &str) -> Result<(String, String)> {
        self.process_with_type_and_diagnostics(input, &mut Diagnostics::default())
    }

    /// Process input as [`process`](Self::process) does, and record each
    /// skipped part of the input in `diagnostics`
    ///
    /// The skips that came before an error stay in `diagnostics`.
    pub fn process_with(&self, input: &str, diagnostics: &mut Diagnostics) -> Result<String> {
        self.process_with_type_and_diagnostics(input, diagnostics)
            .map(|(output, _)| output)
    }

    fn process_with_type_and_diagnostics(
        &self,
        input: &str,
        diagnostics: &mut Diagnostics,
    ) -> Result<(String, String)> {
        let process_span = span!(Level::INFO, "process_diagram", input_len = input.len());
        let _enter = process_span.enter();

        info!("Starting diagram processing pipeline");

        // Step 0: Preprocess (frontmatter / directives / comments / line endings)
        let preprocessed = preprocess(input);
        let clean = preprocessed.text.as_str();

        // Step 1: Detect diagram type
        let detect_span = span!(Level::DEBUG, "pipeline_detect");
        let _detect_enter = detect_span.enter();
        let diagram_type = self.detect_diagram_type_preprocessed(clean)?;
        debug!(diagram_type, "Diagram type detected");
        drop(_detect_enter);

        // The gitgraph plugin reads frontmatter itself (gitGraph config +
        // title), so it gets the original input and handles its own title.
        if diagram_type == "gitgraph" {
            let output = self.run(&diagram_type, input, diagnostics)?;
            return Ok((output, diagram_type));
        }
        let output = self.run(&diagram_type, clean, diagnostics)?;

        // Step 2: Render frontmatter title (if any) above the diagram
        Ok((
            prepend_title(&output, preprocessed.title.as_deref()),
            diagram_type,
        ))
    }

    /// Find the pipeline with this name
    fn pipeline(&self, name: &str) -> Result<&dyn DiagramPipeline> {
        self.pipelines
            .iter()
            .find(|pipeline| pipeline.name() == name)
            .map(|pipeline| pipeline.as_ref())
            .ok_or_else(|| anyhow::anyhow!("Unsupported diagram type: {}", name))
    }

    /// Run the pipeline with this name. This does not add a title.
    fn run(&self, name: &str, input: &str, diagnostics: &mut Diagnostics) -> Result<String> {
        let _span = run_span(name, input);
        let output = self
            .pipeline(name)?
            .render(input, &self.render_config, diagnostics)?;
        info!(output_len = output.len(), "Pipeline completed successfully");
        Ok(output)
    }

    /// Process flowchart input directly (skip detection)
    ///
    /// Useful when the caller already knows the diagram type.
    pub fn process_flowchart(&self, input: &str) -> Result<String> {
        self.run("flowchart", input, &mut Diagnostics::default())
    }

    /// Process flowchart input and return both output and the parsed database
    ///
    /// This method is useful when callers need access to the parsed data structure
    /// (e.g., for applying style-based colorization to the output).
    pub fn process_flowchart_with_database(
        &self,
        input: &str,
    ) -> Result<(String, FlowchartDatabase)> {
        let _span = run_span("flowchart", input);
        self.pipeline("flowchart")?;
        FlowchartPipeline::process_with_database(
            input,
            &self.render_config,
            &mut Diagnostics::default(),
        )
    }

    /// Process git graph input directly (skip detection)
    ///
    /// Useful when the caller already knows the diagram type.
    pub fn process_gitgraph(&self, input: &str) -> Result<String> {
        self.run("gitgraph", input, &mut Diagnostics::default())
    }

    /// Process sequence diagram input directly (skip detection)
    ///
    /// Useful when the caller already knows the diagram type.
    pub fn process_sequence(&self, input: &str) -> Result<String> {
        self.run("sequence", input, &mut Diagnostics::default())
    }

    /// Process class diagram input directly (skip detection)
    ///
    /// Useful when the caller already knows the diagram type.
    pub fn process_class(&self, input: &str) -> Result<String> {
        self.run("class", input, &mut Diagnostics::default())
    }

    /// Process state diagram input directly (skip detection)
    ///
    /// Useful when the caller already knows the diagram type.
    pub fn process_state(&self, input: &str) -> Result<String> {
        self.run("state", input, &mut Diagnostics::default())
    }
}

fn run_span(name: &str, input: &str) -> EnteredSpan {
    info_span!("run_pipeline", diagram_type = name, input_len = input.len()).entered()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::flowchart::FlowchartDetector;

    #[test]
    fn test_orchestrator_creation() {
        let orchestrator = Orchestrator::new();
        assert_eq!(orchestrator.get_detectors().len(), 0);
        assert!(!orchestrator.has_flowchart_plugins());
    }

    #[test]
    fn test_orchestrator_default() {
        let orchestrator = Orchestrator::default();
        assert_eq!(orchestrator.get_detectors().len(), 0);
        assert!(!orchestrator.has_flowchart_plugins());
    }

    #[test]
    fn test_orchestrator_with_flowchart_plugins() {
        let orchestrator = Orchestrator::with_flowchart_plugins();
        assert_eq!(orchestrator.get_detectors().len(), 0);
        assert!(orchestrator.has_flowchart_plugins());
    }

    #[test]
    fn test_register_detector() {
        let mut orchestrator = Orchestrator::new();
        assert!(!orchestrator.has_flowchart_plugins());

        // Register a detector
        let detector = Box::new(FlowchartDetector::new());
        orchestrator.register_detector("flowchart".to_string(), detector);

        assert_eq!(orchestrator.get_detectors(), vec!["flowchart"]);
        assert!(!orchestrator.has_flowchart_plugins());
    }

    #[test]
    fn test_detect_diagram_type_with_no_detectors() {
        let orchestrator = Orchestrator::new();
        let input = "graph TD; A-->B;";

        let result = orchestrator.detect_diagram_type(input);
        assert!(result.is_err());
        assert_eq!(
            result.unwrap_err().to_string(),
            "No suitable detector found for input"
        );
    }

    #[test]
    fn test_detect_diagram_type_with_flowchart() {
        let mut orchestrator = Orchestrator::new();
        let detector = Box::new(FlowchartDetector::new());
        orchestrator.register_detector("flowchart".to_string(), detector);

        let input = "graph TD; A-->B;";
        let result = orchestrator.detect_diagram_type(input);

        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "flowchart");
    }

    #[test]
    fn test_process_with_missing_plugins() {
        let orchestrator = Orchestrator::new();
        let input = "graph TD; A-->B;";

        let result = orchestrator.process(input);
        assert!(result.is_err());
        assert_eq!(
            result.unwrap_err().to_string(),
            "No suitable detector found for input"
        );
    }

    #[test]
    fn test_process_with_no_flowchart_plugins() {
        let mut orchestrator = Orchestrator::new();
        let detector = Box::new(FlowchartDetector::new());
        orchestrator.register_detector("flowchart".to_string(), detector);

        let input = "graph TD; A-->B;";
        let result = orchestrator.process(input);

        assert!(result.is_err());
        assert_eq!(
            result.unwrap_err().to_string(),
            "Unsupported diagram type: flowchart"
        );
        assert!(orchestrator.process_flowchart(input).is_err());
        assert!(orchestrator.process_flowchart_with_database(input).is_err());
    }

    #[test]
    fn test_process_flowchart_success() {
        let orchestrator = Orchestrator::with_flowchart_plugins();
        let input = "graph TD; A-->B;";
        let result = orchestrator.process_flowchart(input);

        assert!(result.is_ok());
        let output = result.unwrap();
        assert!(!output.is_empty());
        // The output should contain ASCII diagram content
        assert!(output.contains("A") || output.contains("B") || output.contains("┌"));
    }

    #[test]
    fn test_process_flowchart_complex() {
        let orchestrator = Orchestrator::with_flowchart_plugins();
        let input = r#"
            graph TD;
            A[Start] --> B{Decision};
            B -->|Yes| C[Process];
            B -->|No| D[End];
            C --> D;
        "#;

        let result = orchestrator.process_flowchart(input);
        assert!(result.is_ok());
        let output = result.unwrap();
        assert!(!output.is_empty());
        // Should contain multiple nodes
    }

    #[test]
    fn test_process_with_detection_and_plugins() {
        let mut orchestrator = Orchestrator::with_flowchart_plugins();

        // Add detector for the pipeline
        let detector = Box::new(FlowchartDetector::new());
        orchestrator.register_detector("flowchart".to_string(), detector);

        let input = "graph TD; A-->B;";
        let result = orchestrator.process(input);

        assert!(result.is_ok());
        let output = result.unwrap();
        assert!(!output.is_empty());
    }

    #[test]
    fn test_process_with_non_flowchart_detection() {
        let mut orchestrator = Orchestrator::with_flowchart_plugins();

        // Add detector that will not match
        let detector = Box::new(FlowchartDetector::new());
        orchestrator.register_detector("flowchart".to_string(), detector);

        let input = "This is just plain text, not a diagram";
        let result = orchestrator.process(input);

        assert!(result.is_err());
        assert_eq!(
            result.unwrap_err().to_string(),
            "No suitable detector found for input"
        );
    }

    #[test]
    fn test_process_with_wrong_diagram_type() {
        // Create a mock detector that returns a wrong type
        let mut orchestrator = Orchestrator::with_flowchart_plugins();

        // We'll test by manually calling detect with a different result
        // since we can't easily mock the detector to return a wrong type
        let detector = Box::new(FlowchartDetector::new());
        orchestrator.register_detector("flowchart".to_string(), detector);

        let input = "graph TD; A-->B;";
        let detection_result = orchestrator.detect_diagram_type(input);
        assert!(detection_result.is_ok());
        assert_eq!(detection_result.unwrap(), "flowchart");

        // Since we detect "flowchart" and have flowchart plugins, this should work
        let result = orchestrator.process(input);
        assert!(result.is_ok());
    }

    #[test]
    fn test_process_empty_input() {
        let orchestrator = Orchestrator::with_flowchart_plugins();
        let result = orchestrator.process_flowchart("");

        assert!(result.is_ok());
        // Empty input produces empty output (no nodes to render)
        let output = result.unwrap();
        assert!(output.is_empty());
    }

    #[test]
    fn test_process_invalid_syntax() {
        let orchestrator = Orchestrator::with_flowchart_plugins();
        let input = "invalid syntax that is not mermaid";
        let result = orchestrator.process_flowchart(input);

        // Should return an error for completely invalid syntax
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("Parse error") || err.contains("no valid statements"));
    }

    struct DummyPipeline;

    impl crate::core::DiagramPipeline for DummyPipeline {
        fn name(&self) -> &'static str {
            "dummy"
        }

        fn confidence(&self, input: &str) -> f64 {
            if input.trim_start().starts_with("dummy") {
                1.0
            } else {
                0.0
            }
        }

        fn render(
            &self,
            _input: &str,
            _config: &RenderConfig,
            _diagnostics: &mut Diagnostics,
        ) -> Result<String> {
            Ok("dummy output".to_string())
        }
    }

    #[test]
    fn test_registered_pipeline_detected_and_processed() {
        let mut orchestrator = Orchestrator::with_all_plugins();
        orchestrator.register_default_detectors();
        orchestrator.register_pipeline(Box::new(DummyPipeline));

        let detected = orchestrator.detect_diagram_type("dummy\n  a b c").unwrap();
        assert_eq!(detected, "dummy");

        let output = orchestrator.process("dummy\n  a b c").unwrap();
        assert_eq!(output, "dummy output");
    }

    #[test]
    fn test_process_gitgraph() {
        use crate::plugins::gitgraph::GitGraphDetector;

        let mut orchestrator = Orchestrator::with_all_plugins();
        orchestrator.register_detector("gitgraph".to_string(), Box::new(GitGraphDetector::new()));

        let input = "gitGraph\n   commit\n   commit\n   commit";
        let result = orchestrator.process(input);

        assert!(result.is_ok());
        let output = result.unwrap();
        assert!(!output.is_empty());
    }

    #[test]
    fn test_process_gitgraph_with_branches() {
        let orchestrator = Orchestrator::with_all_plugins();

        let input = r#"gitGraph
   commit
   branch develop
   checkout develop
   commit
   checkout main
   merge develop"#;
        let result = orchestrator.process_gitgraph(input);

        assert!(result.is_ok());
        let output = result.unwrap();
        assert!(!output.is_empty());
    }

    #[test]
    fn test_process_class() {
        use crate::plugins::class::ClassDetector;

        let mut orchestrator = Orchestrator::with_all_plugins();
        orchestrator.register_detector("class".to_string(), Box::new(ClassDetector::new()));

        let input = "classDiagram\n    class Animal";
        let result = orchestrator.process(input);

        assert!(result.is_ok());
        let output = result.unwrap();
        assert!(!output.is_empty());
        assert!(output.contains("Animal"));
    }

    #[test]
    fn test_process_class_with_members() {
        let orchestrator = Orchestrator::with_all_plugins();

        let input = r#"classDiagram
    class Animal {
        +name: string
        -age: int
        +eat()
        #digest()*
    }"#;
        let result = orchestrator.process_class(input);

        assert!(result.is_ok());
        let output = result.unwrap();
        assert!(!output.is_empty());
        assert!(output.contains("Animal"));
        assert!(output.contains("+name: string"));
        assert!(output.contains("-age: int"));
        assert!(output.contains("+eat()"));
        assert!(output.contains("#digest()*"));
    }
}
