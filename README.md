# Figurehead ![CI](https://github.com/Mootikins/figurehead-rs/actions/workflows/ci.yml/badge.svg?branch=master) [![crates.io](https://img.shields.io/crates/v/figurehead.svg)](https://crates.io/crates/figurehead) [![docs.rs](https://docs.rs/figurehead/badge.svg)](https://docs.rs/figurehead)

A Rust utility to convert Mermaid.js diagram markup into ASCII diagrams, inspired by [mermaid-ascii](https://github.com/AlexanderGrooff/mermaid-ascii).

_Ideas:_ add a small banner/screenshot of a rendered flowchart once we have more diagram types; a light/dark pair of ASCII captures would fit the theme. Swap the crates.io/docs.rs badges to live ones after publishing.

## Features

- 🎨 Convert 23 Mermaid.js diagram types to ASCII art
- 📐 Terminal-aware width fitting (`--width`) and compact spacing (`--compact`)
- 🔧 Modular, plugin-based architecture inspired by mermaid.js
- 🚀 Fast parsing using [chumsky](https://github.com/zesterer/chumsky)
- 🧪 Test-Driven Development approach
- 🌐 WASM-compatible core library, with a browser editor
- 🎯 SOLID principles and Rust idioms

## Architecture

Figurehead follows a modular pipeline architecture:

```
Input → Detector → Parser → Database → Layout → Renderer → Output
```

### Core Components

- **Detector**: Identifies diagram types from markup patterns
- **Parser**: Parses markup into structured data using chumsky
- **Database**: Stores diagram nodes and edges
- **Layout**: Arranges elements in coordinate space (Dagre-inspired)
- **Renderer**: Generates ASCII output

### Diagram Types

All 23 core mermaid diagram types are supported (zenuml excluded — it is an
external mermaid plugin package):

| Category | Types |
|---|---|
| Graphs | flowchart/graph (nested subgraphs, 45+ shapes), state (composites, concurrency), class, er, requirement, mindmap |
| Timelines | sequence (frames, activations, lifecycle), gitGraph (branch lanes), gantt, timeline, journey |
| Charts | pie, xychart, quadrantChart, radar, sankey |
| Layout | block, architecture, C4 (Context/Container/Component/Dynamic/Deployment), treemap, kanban, packet |
| Misc | info |

370 of the 387 examples in the Mermaid syntax documentation render without an
error. 16 of the other 17 are ZenUML. Dense graphs can show wrong routes or
text that covers other text. See the known limits in [CHANGELOG.md](CHANGELOG.md).
YAML frontmatter (`title:`, `config:`), `%%{init}%%` directives,
and `%%` comments are handled centrally for every type.

## Quick Start

### Installation

```bash
# Install the `figurehead` command
cargo install figurehead-cli
```

To use the library, add it to `Cargo.toml`:

```toml
[dependencies]
figurehead = "0.5"
```

For layout/rendering review targets, see `docs/ideal-output/`.

### CLI Usage

```bash
# Basic conversion (reads stdin with `-i -`)
printf 'graph TD\n    A --> B\n' | figurehead convert -i -

# Choose output character set (ascii|unicode|unicode-math|compact)
figurehead convert --style ascii -i input.mmd

# Fit output to terminal width (default 'auto' detects TTY width; '0' = unlimited)
figurehead convert --width 80 -i input.mmd
figurehead convert --width 0 -i input.mmd

# Compact spacing (1-row vertical arrows in TD flowcharts, tighter gaps)
figurehead convert --compact -i input.mmd

# Output to file
figurehead convert -i input.mmd -o output.txt

# List all supported diagram types
figurehead types

# Show the diagram type
figurehead detect -i input.mmd

# Check the syntax (the result and the errors go to stdout)
figurehead validate -i input.mmd

# Enable debug logging
figurehead convert --log-level debug --log-format pretty -i input.mmd

# Use environment variables for logging
FIGUREHEAD_LOG_LEVEL=debug FIGUREHEAD_LOG_FORMAT=json figurehead convert -i input.mmd
```

### Library Usage

```rust
// One call, any diagram type — detection included
let output = figurehead::render("graph TD\n    A --> B")?;
println!("{}", output);

// Control the character set
use figurehead::CharacterSet;
let ascii = figurehead::render_with_style("graph LR; A-->B", CharacterSet::Ascii)?;

// Cap output width and enable compact spacing for terminal/TUI rendering
use figurehead::core::RenderConfig;
use figurehead::plugins::Orchestrator;
let config = RenderConfig::default()
    .with_max_width(Some(80))
    .with_compact(true);
let fitted = Orchestrator::all_plugins(config).process("flowchart LR\n A --> B --> C")?;
```

### Subgraph Support

Figurehead supports subgraphs (including nested ones) to group related nodes:

```bash
echo 'graph LR
    subgraph "Backend"
        API --> DB
    end
    Client --> API' | figurehead convert -i -
```

Output:
```
            ╔═════ Backend ═════╗
            ║                   ║
┌────────┐  ║ ┌─────┐    ┌────┐ ║
│ Client │──┼▶│ API │───▶│ DB │ ║
└────────┘  ║ └─────┘    └────┘ ║
            ║                   ║
            ╚═══════════════════╝
```

Nested subgraphs render as nested boxes, and edges may target subgraph ids
to connect to the subgraph border.

## Logging

Figurehead includes comprehensive structured logging using the `tracing` crate.
This helps with debugging diagram processing and understanding performance.

### Log Levels

- `trace`: Very detailed information for deep debugging
- `debug`: Detailed information for debugging (recommended for development)
- `info`: General informational messages
- `warn`: Warning messages (CLI default)
- `error`: Error messages only

### Log Formats

- `compact`: Single-line format, good for production (default)
- `pretty`: Multi-line format, good for development
- `json`: JSON format, good for log aggregation systems

### Usage Examples

```bash
# Enable debug logging with pretty format
figurehead convert --log-level debug --log-format pretty -i input.mmd

# Use environment variables (overrides CLI flags)
FIGUREHEAD_LOG_LEVEL=trace FIGUREHEAD_LOG_FORMAT=json figurehead convert -i input.mmd

# Filter logs by component
RUST_LOG="figurehead::plugins::flowchart::parser=debug" figurehead convert -i input.mmd
```

### Debugging with Logs

When debugging diagram processing issues, enable debug logging to see:

- **Detection**: Which diagram type was detected and confidence scores
- **Parsing**: Parsing stages, node/edge counts, and any skipped statements
- **Layout**: Layer assignment, node positioning, edge routing, and canvas dimensions
- **Rendering**: Canvas creation, nodes/edges drawn, and final output size

## Development

### Building

```bash
cargo build
cargo test
```

### Running Tests

```bash
# All tests
cargo test

# Run with colors
cargo test -- --nocapture

# Run with logging enabled
RUST_LOG=debug cargo test
```

### Project Structure

```
crates/
├── figurehead/              # Library
│   ├── src/core/            # Shared traits, canvas, text width, preprocessing
│   ├── src/plugins/         # One folder for each diagram type, and the orchestrator
│   ├── src/wasm.rs          # WASM functions
│   └── tests/               # Integration tests and snapshot fixtures
└── figurehead-cli/src/      # CLI and output colors
samples/                     # One sample diagram for each type
examples/web-editor/         # Browser editor and its development server
docs/                        # Layout review targets and plans
```

## WASM Support

The core library is fully WASM-compatible and includes a web example:

### Building WASM Module

```bash
# Install wasm-pack if needed
cargo install wasm-pack

# Build for web
just wasm-build
```

### Running Web Example

```bash
# Build WASM module
just wasm-build

# Serve with Rust HTTP server
cargo run --manifest-path examples/web-editor/Cargo.toml
# Then visit http://localhost:8000/
```

The web examples provide:
- **Interactive Editor** (`index.html`): Full-featured editor with examples
- Multiple character set styles
- All diagram types, with live updates

See `examples/web-editor/README.md` for more details.

## Dependencies

- [chumsky](https://github.com/zesterer/chumsky) - Parsing library
- [clap](https://github.com/clap-rs/clap) - CLI framework
- [crossterm](https://github.com/crossterm-rs/crossterm) - Terminal handling
- [anyhow](https://github.com/dtolnay/anyhow) - Error handling
- [thiserror](https://github.com/dtolnay/thiserror) - Error types
- [unicode-width](https://github.com/unicode-rs/unicode-width) - Text width calculation

## Contributing

1. Fork the repository
2. Create a feature branch
3. Add tests for new functionality
4. Ensure all tests pass
5. Submit a pull request

See [AGENTS.md](AGENTS.md) for development guidelines.

## License

MIT License - see [LICENSE](LICENSE) file for details.

## Acknowledgments

- Inspired by [mermaid-ascii](https://github.com/AlexanderGrooff/mermaid-ascii)
- Architecture inspired by [mermaid.js](https://github.com/mermaid-js/mermaid)
- Built with the Rust ecosystem
