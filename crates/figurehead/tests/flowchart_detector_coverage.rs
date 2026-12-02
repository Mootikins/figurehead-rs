//! Tests for flowchart detector edge cases

use figurehead::core::Detector;
use figurehead::plugins::flowchart::FlowchartDetector;

#[test]
fn test_detector_empty_input() {
    let detector = FlowchartDetector::new();
    assert!(!detector.detect(""));
    assert_eq!(detector.confidence(""), 0.0);
}

#[test]
fn test_detector_whitespace_only() {
    let detector = FlowchartDetector::new();
    assert!(!detector.detect("   \n\t  "));
}
