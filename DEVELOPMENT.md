# Development Guide

This document covers Figurehead's architecture, local development, testing, logging, and WASM builds. For AI-agent guidelines, see [AGENTS.md](AGENTS.md).

## Architecture

Figurehead follows a modular pipeline architecture inspired by mermaid.js:

```
Input → Detector → Parser → Database → Layout → Renderer → Output
```

### Core Components

- **Detector**: Identifies diagram types from markup headers and patterns
- **Parser**: Parses markup into structured data using [chumsky](https://github.com/zesterer/chumsky)
- **Database**: Stores diagram nodes, edges, and groups
- **Layout**: Arranges elements in ASCII coordinate space (layered Sugiyama-style layout for graph diagrams; specialized layouts for charts/timelines/C4)
- **Renderer**: Draws onto `AsciiCanvas` and emits Unicode/ASCII output

## Building & Testing

```bash
# Build workspace
cargo build

# Run all tests
cargo test

# Run tests with stdout visible
cargo test -- --nocapture

# Run tests with debug logging
RUST_LOG=debug cargo test
```

For layout/rendering review targets, see `docs/ideal-output/`.

## Project Structure

```
crates/
├── figurehead/              # Core library (WASM-compatible)
│   ├── src/core/            # Shared traits, layered layout, canvas, text width, preprocessing
│   ├── src/plugins/         # One module per diagram type, plus the orchestrator
│   ├── src/wasm.rs          # WASM bindings
│   └── tests/               # Integration tests and snapshot fixtures
└── figurehead-cli/src/      # CLI binary and terminal colorizer
samples/                     # One sample diagram for each of the 23 types
examples/web-editor/         # Browser editor and its development server
docs/                        # Layout review targets and plans
```

## Logging & Debugging

Figurehead uses the `tracing` crate for structured logging.

### Log Levels

- `trace`: Very detailed information for deep debugging
- `debug`: Detailed information for development
- `info`: General informational messages
- `warn`: Warning messages (CLI default)
- `error`: Error messages only

### Log Formats

- `compact`: Single-line format (default)
- `pretty`: Multi-line format for local development
- `json`: JSON format for log aggregation

### Usage Examples

```bash
# Enable debug logging with pretty format
figurehead convert --log-level debug --log-format pretty -i input.mmd

# Use environment variables (overrides CLI flags)
FIGUREHEAD_LOG_LEVEL=trace FIGUREHEAD_LOG_FORMAT=json figurehead convert -i input.mmd

# Filter logs by component
RUST_LOG="figurehead::plugins::flowchart::parser=debug" figurehead convert -i input.mmd
```

When debugging diagram processing issues, `debug` / `trace` logs expose:

- **Detection**: Detected diagram type and confidence scores
- **Parsing**: Parsing stages, node/edge counts, and skipped statements
- **Layout**: Layer assignment, node positioning, edge routing, and canvas dimensions
- **Rendering**: Canvas creation, drawn elements, and final output size

## WASM & Web Editor

The core library is WASM-compatible and includes an interactive browser editor in `examples/web-editor/`. See [WASM.md](WASM.md) and [examples/web-editor/README.md](examples/web-editor/README.md) for details.

```bash
# Install wasm-pack if needed
cargo install wasm-pack

# Build the WASM module
just wasm-build

# Serve the web editor at http://localhost:8000/
cargo run --manifest-path examples/web-editor/Cargo.toml
```

## Dependencies

- [chumsky](https://github.com/zesterer/chumsky) - Parsing library
- [clap](https://github.com/clap-rs/clap) - CLI framework
- [crossterm](https://github.com/crossterm-rs/crossterm) - Terminal handling
- [anyhow](https://github.com/dtolnay/anyhow) - Error handling
- [thiserror](https://github.com/dtolnay/thiserror) - Error types
- [unicode-width](https://github.com/unicode-width/unicode-width) - Display width calculation
- [tracing](https://github.com/tokio-rs/tracing) - Structured logging

## Contributing

1. Fork the repository
2. Create a feature branch
3. Add tests for new functionality
4. Ensure `cargo test` passes
5. Submit a pull request
