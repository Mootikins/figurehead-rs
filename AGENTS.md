# AI Development Guidelines

This document provides guidelines for AI agents working on the Figurehead project.

## Architecture Overview

Figurehead follows a modular, plugin-based architecture inspired by mermaid.js:

```
Input → Detector → Parser → Database → Layout → Renderer → Output
```

### Core Components

1. **Core** (`src/core/`): the shared parts
   - `DiagramPipeline`: the entry point for each diagram type
   - `Source`, `AsciiCanvas`, `Rect` and the text functions: shared tools for parsers and renderers
   - `Detector`, `Parser`, `Database`, `LayoutAlgorithm`, `Renderer`: older traits.
     Some plugins use them. A new plugin does not need them.

2. **Plugins** (`src/plugins/`): one module for each diagram type
   - Each plugin implements `DiagramPipeline`
   - `default_pipelines()` in `src/plugins/mod.rs` lists the 23 diagram types

3. **Orchestrator** (`src/plugins/orchestrator.rs`): finds the type of the input,
   and sends the input to the pipeline of that type

## Development Principles

### SOLID Principles
- **Single Responsibility**: Each trait/component has one purpose
- **Open/Closed**: Extensible through plugins, closed for modification
- **Liskov Substitution**: All implementations can replace their interfaces
- **Interface Segregation**: Small, focused traits
- **Dependency Inversion**: Depend on abstractions, not concretions

### Rust Idioms
- Use `match`, iterators, and `&[Type]` instead of `Vec` where possible
- Prefer `Result<T, E>` over exceptions
- Use trait objects (`dyn Trait`) for runtime polymorphism
- Leverage zero-cost abstractions and compile-time guarantees

### Test-Driven Development (TDD)
1. Write failing tests first
2. Implement minimal code to make tests pass
3. Refactor while maintaining test coverage
4. Use property-based testing for complex logic

## Implementation Guidelines

### When Adding New Diagram Types

1. **Create the plugin** in `src/plugins/newtype/`, and implement `DiagramPipeline`:
   ```rust
   // src/plugins/newtype/mod.rs
   pub struct NewTypePipeline;

   impl DiagramPipeline for NewTypePipeline {
       fn name(&self) -> &'static str {
           "newtype"
       }

       fn description(&self) -> &'static str {
           "New type diagrams"
       }

       fn headers(&self) -> &'static [&'static str] {
           &["newtype"]
       }

       fn render(
           &self,
           input: &str,
           config: &RenderConfig,
           diagnostics: &mut Diagnostics,
       ) -> Result<String> {
           // parse, lay out and render
       }
   }
   ```
   The default `confidence` uses `headers()`. Write your own only if the type needs other rules.
   The older core traits (`Detector`, `Database`...) are not necessary.

2. **Register it**: add a `pub mod` line and an entry in `default_pipelines()` in `src/plugins/mod.rs`
3. **Parser**: read the text through `core::Source`. Use chumsky for the grammar.
   To skip a part of the input that is not valid, call `skip!(diagnostics, line, text, reason)`.
   The macro records a `Diagnostic` and writes one `warn!` event with `skipped = true`.
   `figurehead validate` fails for each skip. Do not write `skipped = true` yourself
   To report a layout failure (for example, a label without room), call
   `diagnostics.layout(failures)` one time for each diagram. It records a `Diagnostic` of the kind
   `DiagnosticKind::Layout` for each failure, and writes one `warn!` event without `skipped = true`.
   `figurehead validate` does not fail for a layout failure
4. **Renderer**: draw on `AsciiCanvas`. Use `Rect` and `draw_frame` for boxes, and `text_cells` for text width
5. **Tests**: add the headers to the detection tests, a `newtype_parity.rs` file, and a diagram in `samples/`
   with its snapshots (`UPDATE_FIXTURES=1 cargo test`)

### Parser Implementation
- Use chumsky for all parsing (not nom, pest)
- Handle errors gracefully with clear messages
- Support incremental parsing where possible
- Provide line/column information for errors

### Layout Algorithm
- Use ASCII coordinate system (not pixels)
- Implement basic grid layout, then optimize
- Consider edge routing and node spacing
- Handle text width with unicode-width crate

### Graph Diagrams
Flowchart, class, ER, state, C4 and requirement diagrams are graph diagrams.
They use the graph types in `src/core/graph/` and the layered layout in
`src/core/layered/`. Use them for a new diagram of boxes and lines too.
C4 places its boxes itself and calls `graph::layout_placed`.

1. **Build a `Graph`**: a `Node` for each box (its `Size` and its ports), a
   `Group` for each frame, and an `Edge` for each line (its ends, its label
   sizes, its style and its marks). Measure each label with `padded_size`.
2. **Choose the ports** with a `Sides` helper: `off_corners`, `rank_sides`,
   `inside_corners`, or `off_dividers` for a box with divider rows. A line
   meets a box only at a port.
3. **Choose the flow of each group**: `Shared` (the members are part of the
   parent layout), `Own(direction)` (the core lays out the members alone),
   or `Row` (the child groups stand side by side, with dividers). A line
   across the border of an `Own` group makes the group `Shared`.
4. **A note** is a node with `beside: Some((target, side))`, and an edge to
   its target.
5. **Lay out**: call `layered::try_layout(&mut graph, ports, small)`.
   `ports` gives the ports of a node for a new size: the layout grows each
   box for its lines. `small` changes the boxes that cannot grow enough
   (the state plugin makes a crowded choice a box); most plugins pass
   `|_, _| {}`. Then call `debug_assert_sound(&graph, &layout)`.
6. **Draw**: draw the boxes and the frames, then `draw_routes` with the
   `EdgeGlyphs` of each line. `label_texts` gives the place of each label
   text, and `with_footnotes` adds the footnotes of the labels without room.
7. **Report**: send `problems(&out, &placed, |item| ...)` to
   `diagnostics.layout(...)`. `out` is the layout, `placed` is the result
   of `label_texts`, and the closure gives the name of an edge, a node or
   a group. A line or a label that the layout cannot
   place must give a problem. It must never go missing in silence.

`check()` tests each layout against the rules R1 to R8 (see `check::Rule`).
Do not draw a route or a corner glyph in a plugin: `draw_routes` does
that.

### Rendering
- Start with basic ASCII output
- Consider terminal colors with crossterm
- Plan for future SVG/WebGL support
- Handle different terminal sizes

## Code Quality

### Error Handling
- Use `thiserror` for custom error types
- Provide context and location information
- Handle recoverable errors gracefully
- Use `anyhow` for application-level error propagation

### Performance
- Avoid unnecessary allocations
- Use iterators and lazy evaluation
- Profile before optimizing
- Consider WASM target constraints

### Documentation
- Document all public APIs with examples
- Include architectural decision records
- Maintain this file for development guidelines
- Add inline comments for complex logic

## Testing Strategy

### Unit Tests
- Test each trait implementation independently
- Use property-based testing for complex functions
- Test error conditions and edge cases
- Mock dependencies where appropriate

### Integration Tests
- Test the full pipeline: Input → Output
- Use real Mermaid.js examples
- Test performance with large diagrams
- Verify WASM compilation when applicable

### Test Organization
- `crates/figurehead/tests/<type>_parity.rs`: Tests for one diagram type
- `crates/figurehead/tests/snapshots.rs`: Output of each file in `samples/`, compared with `tests/fixtures/`
- `crates/figurehead-cli/tests/`: CLI tests
- Use descriptive test names

## Logging Guidelines

### Adding Tracing to New Plugins

When implementing a new diagram type plugin, add structured logging using the `tracing` crate:

1. **Import tracing macros**:
   ```rust
   use tracing::{debug, info, span, trace, warn, Level};
   ```

2. **Add spans to main operations**:
   ```rust
   fn parse(&self, input: &str, database: &mut Database) -> Result<()> {
       let parse_span = span!(Level::INFO, "parse_diagram", input_len = input.len());
       let _enter = parse_span.enter(); // Automatically tracks duration
       
       trace!("Starting parsing");
       // ... parsing logic ...
       info!("Parsing completed");
       Ok(())
   }
   ```

3. **Add structured fields** for better filtering:
   ```rust
   trace!(
       node_id = %node.id,
       node_shape = ?node.shape,
       node_label = %node.label,
       "Processing node"
   );
   ```

4. **Use appropriate log levels**:
   - `trace`: Very detailed, for deep debugging
   - `debug`: Detailed information for development
   - `info`: General progress messages
   - `warn`: Warnings about recoverable issues
   - `error`: Error conditions

5. **Add spans for major stages**:
   - Detection: Diagram type identification
   - Parsing: Markup parsing stages
   - Layout: Positioning and routing
   - Rendering: Output generation

6. **Include metrics** in log events:
   - Node/edge counts
   - Canvas dimensions
   - Processing times (automatic with spans)
   - Memory usage indicators

### Log Filtering

Users can filter logs by component:
```bash
# Show only parser logs
RUST_LOG="figurehead::plugins::yourplugin::parser=debug" figurehead convert input.mmd

# Show all logs at info, but layout at trace
RUST_LOG="info,figurehead::plugins::yourplugin::layout=trace" figurehead convert input.mmd
```

## WASM Considerations

The core library should be WASM-compatible:
- Separate CLI from core logic
- Avoid terminal-specific dependencies in core
- Use `wasm-bindgen` for browser APIs
- Test with `wasm-pack build --target web`

## Tool Usage Guidelines

### When to Use Agents
- **Code Generation**: For repetitive patterns and boilerplate
- **Refactoring**: For systematic improvements
- **Testing**: For comprehensive test coverage
- **Documentation**: For consistent doc generation

### Development Workflow
1. Explore current state first
2. Plan changes before implementing
3. Use TDD for new features
4. Run tests frequently
5. Update documentation

### Best Practices
- Read existing code before modifying
- Maintain consistent style and patterns
- Ask for clarification when requirements are ambiguous
- Provide context for architectural decisions

## Dependencies

### Core Dependencies
- **chumsky**: Parsing (WASM-compatible)
- **anyhow**: Error handling (WASM-compatible)
- **thiserror**: Custom error types (WASM-compatible)
- **unicode-width**: Text width (WASM-compatible)
- **tracing**: Structured logging (WASM-compatible)
- **tracing-subscriber**: Log formatting and filtering (WASM-compatible with features)

### CLI Dependencies
- **clap**: Command-line interface (NOT WASM-compatible)
- **crossterm**: Terminal handling (NOT WASM-compatible)

### When Adding Dependencies
- Check WASM compatibility
- Prefer minimal, focused crates
- Consider maintenance status
- Update documentation

## Release Process

1. Ensure all tests pass
2. Update documentation
3. Check WASM compilation
4. Update version in Cargo.toml
5. Create git tag
6. Update CHANGELOG.md

## Future Directions

- Browser-based mermaid.js alternative
- SVG and canvas rendering
- Real-time collaborative editing
- Plugin ecosystem
- Performance optimizations
- Additional diagram types