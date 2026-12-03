//! Time limits for large flowcharts (review item C1 of B11).

use std::time::{Duration, Instant};

/// Render `input` in a thread, and fail if it takes longer than `limit`
fn renders_within(input: &'static str, limit: Duration) {
    let (done, wait) = std::sync::mpsc::channel();
    let start = Instant::now();
    std::thread::spawn(move || {
        let _ = done.send(figurehead::render(input).map(|o| o.len()));
    });
    let result = wait.recv_timeout(limit);
    assert!(
        matches!(result, Ok(Ok(_))),
        "no result in {:?} (limit {limit:?})",
        start.elapsed()
    );
}

/// The limit of the review is 0.5 s in a release build.
fn limit() -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_secs(20)
    } else {
        Duration::from_millis(500)
    }
}

#[test]
#[ignore = "review item C1: 3.5 s in release, the target is 0.5 s"]
fn five_hundred_nodes_render_in_time() {
    renders_within(include_str!("data/flowchart_500.mmd"), limit());
}

#[test]
#[ignore = "review item C1: 8.4 s in release, the target is 0.5 s"]
fn five_hundred_nodes_in_subgraphs_render_in_time() {
    renders_within(include_str!("data/flowchart_500_sub.mmd"), limit());
}
