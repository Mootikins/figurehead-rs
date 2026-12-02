# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

The next version is 0.5.0, because the public API has breaking changes since
0.4.3. For example, `RelationshipKind` is now a struct, and some public enums and
structs have new variants or fields.

### Added — Full Mermaid diagram-type coverage

Figurehead now detects and renders **all 23 core mermaid diagram types**
(zenuml excluded — it is an external mermaid plugin package). 370/389
examples from the official mermaid syntax docs render successfully.

- **18 new diagram types**: pie, packet, info, timeline, kanban, mindmap,
  quadrantChart, xychart, user-journey, er (entity-relationship),
  requirementDiagram, gantt, block (block-beta), architecture
  (architecture-beta), treemap, sankey, radar, C4 (all five variants:
  Context/Container/Component/Dynamic/Deployment)
- **`DiagramPipeline` registry**: each diagram type implements one trait
  (`name`, `description`, `headers`, `confidence`, `process`) and is in
  `plugins::default_pipelines()`. A new type does not change the orchestrator
  or the CLI. `description`, `headers` and `confidence` have defaults.
- **Central preprocessing** mirroring mermaid's `preprocessDiagram`:
  YAML frontmatter (with `title:` rendered above output), `%%{init}%%`
  directive extraction, `%%` comment stripping, CRLF normalization
- **Flowchart parity**: quoted labels, stadium/double-circle/inverse-trapezoid
  shapes, `@{ shape: ... }` metadata (~45 shape aliases), `&` multi-node
  edges, mid-link text (`A-- text -->B`), extended-length links, bidirectional
  and circle/cross arrowheads, kebab-case/digit-first node ids, unquoted and
  multi-word subgraph titles, nested subgraph boxes, edges to/from subgraphs,
  per-subgraph direction, `<br>` line breaks, bare node statements
- **Sequence parity**: notes (left/right/over spanning), loop/alt/opt/par/
  critical/break frames with nesting, activations, autonumber, self-messages,
  create/destroy participant lifecycle, box grouping, `-x`/`<<->>` arrows,
  `--style` respected
- **Class parity**: generics `~T~`, `<<annotations>>`, cardinality labels,
  colon member statements, reversed relations, notes, namespaces, backtick
  names, duplicate-class merging
- **State parity**: composite/nested states, `<<choice>>`/`<<fork>>`/`<<join>>`,
  side-attached note boxes, direction LR/RL/BT honored, concurrency regions
  (`--`), classDef/class statements
- **GitGraph parity**: true branch-lane topology rendering (per-branch lanes,
  fork/merge elbows, `order:`/`mainBranchOrder`), commit types
  (NORMAL/REVERSE/HIGHLIGHT), tags, cherry-pick, merge attributes,
  LR/TB/BT orientations, frontmatter config, mermaid error semantics

### Added
- **WebAssembly Support**: Full WASM compatibility with browser-friendly APIs
  - WASM module with `render_flowchart()` and `render_flowchart_with_style()` functions
  - `parse_flowchart()` function to inspect diagram structure without rendering
  - **Interactive Editor** (`index.html`): Full-featured editor with examples and controls
  - Rust-based HTTP server for serving web examples
  - Justfile commands: `just wasm-build`, `just web-server`, `just web`
  - Conditional compilation for WASM logging (WARN and ERROR events go to the browser console)
  - Comprehensive documentation
  - A CI job that checks the WASM build
- **Structured Logging**: Comprehensive logging infrastructure using the `tracing` crate
  - Configurable log levels (trace, debug, info, warn, error)
  - Multiple log formats (compact, pretty, json)
  - CLI flags `--log-level` and `--log-format` for controlling logging
  - Environment variable support (`FIGUREHEAD_LOG_LEVEL`, `FIGUREHEAD_LOG_FORMAT`)
  - Detailed tracing spans and events throughout the processing pipeline:
    - Detection: Diagram type detection with confidence scores
    - Parsing: Parsing stages, node/edge counts, error tracking
    - Layout: Layer assignment, positioning, edge routing, canvas dimensions
    - Rendering: Canvas creation, node/edge drawing, output metrics
  - Performance tracking: Automatic duration measurement for parse, layout, and render operations
  - Structured fields: Rich metadata in log events (node_id, edge_type, shape_type, etc.)
  - Component filtering: Ability to filter logs by specific components using RUST_LOG syntax

### Changed
- A packet diagram shows a legend below the diagram when a box cuts a label.
  The legend gives the bit range and the full text of each such label, for
  example `110: SYN`.
- The WASM build does not use `tracing-wasm` now. That crate brought in
  `tracing-subscriber` 0.2.25, which has a known vulnerability. The browser
  console shows only WARN and ERROR events, and the editor makes no
  performance marks.
- `figurehead validate` fails if a plugin drops or ignores a part of the
  input, for example a bad statement, an unknown attribute or a stray `end`.
  It shows the warnings about the dropped input. A warning about input that
  Mermaid accepts, for example a duplicate commit ID, does not make it fail.
  `convert` continues to skip a bad statement. The user's log output does
  not change during `validate`. `validate` prints each error one time, on
  stdout, not again on stderr.
- Each WARN log line about dropped input now has the field `skipped=true`.
- Known limit: `validate` cannot find a dropped line in sequence, gitGraph,
  timeline, journey, kanban and info diagrams.
- Large diagrams render faster. The output does not change. Examples with the
  release build: a chain of 2000 classes takes 0.20 s (was 3.4 s), a C4
  diagram with 2000 relations takes 0.64 s (was 12.7 s), 500 nested composite
  states take 0.5 s (was 3.8 to 5.6 s), and 2000 nested subgraphs take 0.4 s
  (was 7.4 s). Sankey diagrams and long state chains are also faster. Many
  copies of one state transition do not use gigabytes of memory now.
- `PreprocessResult::text` keeps one blank line for each line that `preprocess`
  removes, and it keeps the blank lines at the start. Thus the line numbers in
  error messages agree with the input.
- Frontmatter delimiters can have indentation. If there is no closing `---`,
  a `...` line closes the block. The block can follow a byte order mark.
  Figurehead now shows the title of such a block for all diagram types.
- A flowchart Markdown string ("`...`") can continue on more lines, as in
  Mermaid. Each line of the string is a line of the label. Figurehead removes
  the indentation and the blank lines in a Markdown string.
- A kanban `@{ ... }` block can continue on more lines. A line end separates
  two keys, as a comma does. A line with more indentation, or a line that
  starts with `}`, continues the block. Before, each line of the block became
  a card or a column. An `@{` in a label is text, not a block.
- A state transition that the diagram gives two times draws one straight
  line. Before, the renderer drew it as a split or a merge with a broken
  corner.
  Known limit: if the copies have different labels, only the last label shows.
- Known limit: for a repeated gitGraph commit ID, Figurehead warns as Mermaid
  does, but it draws the commit at another place than Mermaid.
- A byte order mark at the start of the input has no effect. Before, it could
  stop the detection of some types, such as pie, and a flowchart ignored `LR`.
- All parsers read frontmatter, directives and comment lines with the same
  rules, also when you call them directly with raw text.
- Timeline does not accept a `#` comment line before frontmatter.
- If frontmatter has no end delimiter, sequence and class parse the text that
  follows it. Before, they drew nothing.
- Frontmatter keys can all have the same indentation, and a space can come
  before the colon (`title : Text`).
- In pie, packet, treemap, block and C4 diagrams, only `accDescr {` opens a
  block that the parser skips. It can have any letter case. An `accTitle {` or
  `accDescription {` block is not skipped.
- gitGraph, like the other types, removes each `%%{ ... }%%` directive from the
  text, also in a commit id or message. It reads the options from all
  directives, also those on more than one line or after the header.
- gitGraph reads frontmatter like Mermaid. Options must be in `config:`, and
  the title must be a top-level `title:` key with a space after the colon.
- `<br>`, `<br/>` and `<br />` are line breaks in any letter case, and with any
  whitespace before the slash, as in Mermaid. This applies to flowchart,
  sequence, class, mindmap, timeline, block and C4 text. Flowchart, mindmap and
  timeline do not accept other forms, such as `<br/ >`. Timeline keeps text
  such as `<broken>`.
- Flowchart, sequence and block decode the same entity names and numbers,
  including `#x23;`. Block also decodes the `#...;` form. It decodes an entity
  one time, so `&amp;lt;` becomes `&lt;`. A decoded line break in a block label
  becomes a space. Sequence decodes only the `#...;`
  form, as in Mermaid.
- State notes, quadrant charts and C4 diagrams measure text by the number of
  cells that the canvas uses. Thus wide characters, joined emoji and Arabic
  text do not move or cover the borders of state notes at the top level, the
  quadrant frame, or C4 boxes.
- Flowchart subgraph titles show wide characters, and long titles do not cover
  the corners. A `<br>` in a title becomes a space.
- Text keeps its marks: Thai and Hindi vowel signs, accents, joined emoji and
  flags stay complete. A cut or an overwrite keeps or removes a character with
  all its marks. A mark without a base, also a vowel sign that has a width,
  gets a no-break space as its base.
- Layout, drawing and cuts use one width rule: the sum of the character widths
  (`wcwidth`). Terminals that show a joined emoji in 2 cells, or a VS16 emoji
  such as ❤️ in 2 cells, can show the border after it in a different column.
- In all diagram types, a tab in a title or label is one space. Other control
  characters, line separators (U+2028, U+2029), and format characters such as
  direction controls, are not drawn. The library error messages can still
  contain them. The CLI shows each of them in an error message as an escape,
  such as `\u{1b}`. The new function `core::escape_controls` does this.
- The compact and pretty log formats show these characters as escapes. The
  pretty format has no colors now. The JSON format escapes only the control
  characters, and keeps direction controls. tracing-subscriber 0.3.22 escapes
  only the message field. In WASM, the logs go to the browser console.
- Composite states keep the wide text of their titles, labels and notes. Before,
  each wide character could erase the one before it.
- Flowchart shapes center labels that are not ASCII by cells, not by bytes.
  A trapezoid with such a label does not cause a crash.
- In a sequence diagram, if the last section of a block is empty, its label is
  not drawn. Before, the end of a label wider than the block could show after
  the bottom border.
- XY charts place and cut category names and center titles by display width.
- `Orchestrator::all_plugins` and `with_all_plugins` detect all types.
  `flowchart` and `with_flowchart_plugins` detect flowcharts. A call to
  `register_default_detectors` is not necessary after these constructors, but
  it still works. A detector that you register for flowchart, gitgraph,
  sequence, class or state still replaces the default detector. It also
  replaces the `confidence` of a custom pipeline with that name.
- If two detection results have the same confidence, a fixed order selects the
  type. Before, the result could be different on each run. `get_detectors`
  gives the names in alphabetical order.
- If an orchestrator does not have the plugins for a type, each `process`
  method gives the error `Unsupported diagram type: <name>`. Before, flowchart,
  gitgraph, sequence, class and state had other messages, such as
  `No flowchart parser available`.
- One log span, `run_pipeline`, has a `diagram_type` field. It replaces the
  process spans of each type, such as `process_flowchart` and `process_pie`,
  and the spans `pipeline_parse` and `pipeline_render`. One event,
  `Pipeline completed successfully`, replaces the last event of each type.
- `figurehead convert --skip-detection` shows the frontmatter title.
- Flowchart and state diagrams, and the colors of the CLI, do not change between
  runs. Figurehead draws the edges of flowcharts, and the splits and merges of
  state diagrams, in the order of the source text. If two composite states
  declare the same state ID, the one whose block comes first gets the
  transitions and the label. If they define the same class, the last one applies.
- **Breaking:** `StateDatabase::composites` gives a slice of IDs and
  databases in declaration order, not a `HashMap`. To find one composite
  state, use `composite`.
- **Breaking:** the `width`, `height` and `grid` fields of `AsciiCanvas` are
  private. Use `width()`, `height()` and `get_char`. `set_char` does not draw a
  character that has no width.
- **Breaking:** the core API that the product did not use is removed:
  `Diagram` and its implementations (`FlowchartDiagram`, `GitGraphDiagram`,
  `SequenceDiagram`, `StateDiagram`), `EdgeRouter`, the core `EdgeChars`,
  `DiagramError`, `SyntaxParser`, `SyntaxNode` and `SyntaxMetadata`. Also
  removed are the trait methods `Parser::version`, `Parser::can_parse`,
  `Renderer::version`, `Renderer::format`, `LayoutAlgorithm::version`,
  `Detector::diagram_type`, `Detector::patterns` and
  `CommitType::from_metadata`. `GitGraphSyntaxParser` is
  private. To add a diagram type, implement `DiagramPipeline`.
- A gitGraph tag that contains the character U+001F stays one tag. Before, the
  parser divided it into two tags.
- The CLI matches color labels only against the text of the diagram. Before, a
  label such as `38` could match inside a color code and break it. A label does
  not match inside a longer label that has a color. A label matches only if no
  letter, digit or mark (`core::is_mark`) comes directly before or after it.
  Thus `Star` does not color a part of `Starter`, and `e` does not color the
  base of `é` that has a separate accent.
- `nodes`, `source_nodes` and `sink_nodes` of `GitGraphDatabase` give the
  commits in the order in which you add them.
- The web editor server ignores the query string. Thus `/?diagram=...` opens
  the editor with the diagram. Before, the server gave 404.
- The web editor does not ask for app icons and `favicon.ico`, which do not
  exist. The manifest has no icons now.
- The release profile uses `lto = true` and `codegen-units = 1`. The WASM file
  is 1.88 MB (was 2.13 MB), and release builds take more time.
- **Breaking:** the `flowchart`, `sequence` and `class` features of the
  `figurehead` crate are removed. They controlled no code. All diagram types
  are always available.
- The CLI does not depend on `serde`, `tracing-subscriber` or `text-to-png`,
  and the library does not depend on `wasm-bindgen-test`. These crates were
  not used.
- `Cargo.lock` has new versions of `anyhow`, `libm`, `linux-raw-sys`, `rand`
  and `rustix`.
- The root `tests/wasm_integration.rs` is removed. Cargo never compiled it.
- `ARCHITECTURE.md`, `COVERAGE_ANALYSIS.md`, `COVERAGE_SUMMARY.md` and `err.txt`
  are removed, because they were out of date. `AGENTS.md` describes the
  architecture.
- Enhanced error reporting with structured logging context
- Improved debugging capabilities through detailed trace information

## [0.1.0] - Initial Release

### Added
- Basic flowchart diagram support
- ASCII rendering with multiple character sets
- CLI tool for diagram conversion
- Core plugin architecture
