//! Temporary debug harness for state round 2 (prints renders with --nocapture)
use figurehead::core::Parser;
use figurehead::plugins::state::{StateDatabase, StateParser, StateRenderer};

fn render(input: &str) -> String {
    let mut db = StateDatabase::new();
    StateParser::new().parse(input, &mut db).unwrap();
    StateRenderer::new().render(&db).unwrap()
}

#[test]
fn debug_render() {
    if let Ok(path) = std::env::var("STATE_DEBUG_FILE") {
        let input = std::fs::read_to_string(path).unwrap();
        println!("{}", render(&input));
    }
}
