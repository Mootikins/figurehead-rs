# Figurehead ![CI](https://github.com/Mootikins/figurehead-rs/actions/workflows/ci.yml/badge.svg?branch=master) [![crates.io](https://img.shields.io/crates/v/figurehead.svg)](https://crates.io/crates/figurehead) [![docs.rs](https://docs.rs/figurehead/badge.svg)](https://docs.rs/figurehead)

Convert Mermaid.js diagrams into clean ASCII/Unicode art for terminals, TUI tools, and plain-text docs.

```text
┌───────┐    ┌─────────┐    ┌──────┐
│ Start ├───▶│ Process ├───▶│ Done │
└───────┘    └─────────┘    └──────┘
```

## Installation

Install the CLI:

```bash
cargo install figurehead-cli
```

Or add the library to your `Cargo.toml`:

```toml
[dependencies]
figurehead = "0.5"
```

## CLI Usage

```bash
# Convert a file
figurehead convert -i diagram.mmd

# Read from stdin
printf 'flowchart LR\n    Start --> Process --> Done\n' | figurehead convert -i -

# Fit output to terminal width ('auto' detects TTY width by default; '0' = unlimited)
figurehead convert --width 80 -i diagram.mmd
figurehead convert --width 0 -i diagram.mmd

# Compact spacing (1-row vertical arrows in TD flowcharts, tighter gaps)
figurehead convert --compact -i diagram.mmd

# Choose character set (unicode|ascii|unicode-math|compact)
figurehead convert --style ascii -i diagram.mmd

# Write to a file
figurehead convert -i diagram.mmd -o output.txt

# Other commands
figurehead types                   # List supported diagram types
figurehead detect -i diagram.mmd   # Print detected diagram type
figurehead validate -i diagram.mmd # Validate syntax
```

### Subgraph Example

```bash
printf 'graph LR
    subgraph "Backend"
        API --> DB
    end
    Client --> API\n' | figurehead convert --width 0 -i -
```

```text
             ╔ Backend ════════════════════════╗
             ║                                 ║
             ║                                 ║
┌────────┐   ║             ┌─────┐    ┌────┐   ║
│ Client ├───╬────────────▶│ API ├───▶│ DB │   ║
└────────┘   ║             └─────┘    └────┘   ║
             ║                                 ║
             ╚═════════════════════════════════╝
```

## Library Usage

```rust
// Render any supported Mermaid diagram (auto-detects type)
let output = figurehead::render("graph TD\n    A --> B")?;
println!("{output}");

// Choose a character set
use figurehead::CharacterSet;
let ascii = figurehead::render_with_style("graph LR; A-->B", CharacterSet::Ascii)?;

// Cap width and enable compact spacing for terminal/TUI output
use figurehead::core::RenderConfig;
use figurehead::plugins::Orchestrator;

let config = RenderConfig::default()
    .with_max_width(Some(80))
    .with_compact(true);
let fitted = Orchestrator::all_plugins(config).process("flowchart LR\n    A --> B --> C")?;
```

## Supported Diagram Types

All 23 core Mermaid diagram types are supported (YAML frontmatter `title:`/`config:`, `%%{init}%%` directives, and `%%` comments are handled across every type):

| Category | Types |
|---|---|
| Graphs | flowchart/graph (nested subgraphs, 45+ shapes), state (composites, concurrency), class, er, requirement, mindmap |
| Timelines | sequence (frames, activations, lifecycle), gitGraph (branch lanes), gantt, timeline, journey |
| Charts | pie, xychart, quadrantChart, radar, sankey |
| Layout | block, architecture, C4 (Context/Container/Component/Dynamic/Deployment), treemap, kanban, packet |
| Misc | info |

See [CHANGELOG.md](CHANGELOG.md) for release notes and known limits.

## Development & Contributing

Architecture, testing, logging, WASM builds, and contribution guidelines live in [DEVELOPMENT.md](DEVELOPMENT.md).

## License

MIT License — see [LICENSE](LICENSE).

## Acknowledgments

Inspired by [mermaid-ascii](https://github.com/AlexanderGrooff/mermaid-ascii) and [mermaid.js](https://github.com/mermaid-js/mermaid).
