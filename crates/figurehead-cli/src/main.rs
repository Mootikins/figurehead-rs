//! Figurehead CLI - Convert Mermaid.js diagrams to ASCII art

mod cli;
mod colorizer;

use clap::Parser;

fn main() {
    // Parse CLI args first to get logging configuration
    let cli_args = cli::Cli::parse();

    let mut app = cli::FigureheadApp::new();

    if let Err(e) = app.run(cli_args) {
        if e.is::<cli::Reported>() {
            std::process::exit(1);
        }
        eprintln!(
            "Error: {}",
            figurehead::core::escape_controls(&e.to_string())
        );
        std::process::exit(1);
    }
}
