# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.6.0] - 2026-12-11

### Breaking changes

- `StateDatabase` is one list of scopes (the top level, each composite
  body and each concurrent region), not a tree of nested databases.
  `composite(id)`, `composites()` and `regions()` return `StateScope`
  views; `composite_mut(id)` and `add_region()` return `StateScopeMut`
  views. A walk of the tree is a loop, so a deep nest needs no deep stack.

- `state::StateLayoutAlgorithm`, `state::StateLayoutResult` and
  `state::Orientation` are removed: state diagrams use the graph core.

- `DiagramPipeline::process` is replaced by `render`. `render` also takes a
  `&mut Diagnostics`, and records each part of the input that it skips. To
  run a pipeline, use `Orchestrator::process` or `Orchestrator::process_with`.
- The `Parser` trait: implement `parse_with`, which also takes a
  `&mut Diagnostics`. `parse` is now a provided method.
- These methods take a `&mut Diagnostics` as a new last parameter:
  `ErParser::parse_body`, `ArchParser::parse_body`, `BlockParser::parse`,
  `BlockRenderer::render`, `C4Parser::parse`, `C4Renderer::render`,
  `TimelineParser::parse`, `ChumskyClassParser::parse_diagram`,
  `GitGraphConfig::from_input`, `KanbanParser::parse` and
  `journey::parse_journey`.
- The class `Statement::Direction` holds a `ClassDirection`, not a string.
- `figurehead::plugins::flowchart::take_warnings` and `clear_warnings` are
  removed. Use `Orchestrator::process_with` and `Diagnostics::items`.
- `ErLayoutAlgorithm`, `ErLayoutResult`, `PlacedEntity`, `PlacedEdge` and
  `ErRenderer` are no longer public. Use `ErPipeline`.
- `RequirementLayoutAlgorithm`, `RequirementLayoutResult`, `PositionedNode`,
  `PositionedRelationship`, `ArrowDirection` and `RequirementRenderer` are
  no longer public. Use `RequirementPipeline`.
- `ClassLayoutAlgorithm`, `ClassLayoutResult`, `PositionedClass`,
  `PositionedNamespace`, `PositionedNote` and `PositionedRelationship` are
  no longer public. `ClassRenderer::render` is no longer public; use
  `ClassRenderer::render_database` or `ClassPipeline`.
- `Diagnostic` has a new field `kind`: `DiagnosticKind::Skipped` for a
  skipped part of the input, or `DiagnosticKind::Layout` for a layout
  failure. `figurehead validate` fails only for `Skipped`.

### Added

- CLI `--width <auto|COLS>` (`-w`) and `--compact` options on `figurehead convert`,
  backed by `RenderConfig::max_width` and `RenderConfig::compact` (`with_max_width`,
  `with_compact`). `--width auto` (the default) fits TTY output to the current
  terminal width and stays unlimited when piped or writing to a file (`--width 0`
  disables capping everywhere).
  - Flowcharts tighten label wrapping and rank spacing before auto-flipping
    `LR`/`RL` to `TD` when wider than `max_width`; state, class, ER, and
    requirement diagrams auto-flip `LR`/`RL` to `TB`.
  - Gantt, kanban, timeline, C4, and sequence diagrams respect `max_width` via
    timeline scaling, row/band wrapping, and message label wrapping.
  - `--compact` reduces straight box-to-box `TD` arrows to 1 row (keeping 2 rows
    for bidirectional arrows) and trims middle-label padding to 1 cell on each side.
- `Orchestrator::process_with_type` to return both rendered output and detected
  diagram type without re-running detection.
- `tools/compare.py` and `just compare OLD NEW` compare the output of two
  binaries on the Mermaid docs, the Mermaid demos and `samples/`, in 4
  styles. The report gives the changed drawings and the canvas area for each
  diagram type, and it counts differences only in stderr separately. The
  option `--stable RUNS` also finds output that changes between runs.
- `core::Diagnostic` and `core::Diagnostics`: the parts of the input that a
  pipeline skipped, with the line (if known), the text and the reason.
  `Orchestrator::process_with` gives them to the caller, also after an error.
  A pipeline outside the crate records a skip with `Diagnostics::push`.

### Changed

- Graph core: flowchart, class, ER, requirement and state diagrams use a
  new layered layout (the method of Sugiyama, as dagre does it, in whole
  cells): network simplex ranks, a crossing sort, ports, channels and
  routes, with the labels, groups, notes and self loops in the same
  stages. It replaces the placement, the retry and the trim of the old
  core, which are gone. C4 keeps its own placement and the route search.
  The layout uses 6 to 7 bytes for each cell of the drawing on the large
  corpus graphs.
- Graph core: a self loop with an end label (a class self-association
  with multiplicities) goes under its box, with its labels between its
  two ports. The loops of a box with a note on each side also go under
  it.
- Graph core: a part of a graph that the layered layout has no place for
  keeps its text: a start or end label at the frame of a group (and a
  label on an invisible line) is a footnote, a note without a place
  beside its target is an ordinary box, and a group deeper than 48
  levels stands in the group at level 47, with a warning.
- Performance and memory: gated debug crossing counts behind
  `tracing::enabled!(DEBUG)`, added O(corners) `Path::segments` and
  `Path::translate`, streamed `AsciiCanvas::fmt` row-by-row, cached default
  pipeline headers in `OnceLock`, released oversized thread-local A* `SCRATCH`
  buffers on `Budget::drop`, and tuned canvas/simplex/routing caps for
  terminal workloads (soft warning at 16 MiB canvas, hard guard at 256 MiB).
- Graph core: a box with no line into it stands one rank before its
  nearest target, not in the first rank. Its lines are short and cross
  fewer lines (flowchart demo 6 and 7: 17 crossings to 8).
- Graph core: where two lines cross, the cell shows the vertical line
  going over the other (`│`, or `|` in ASCII), not `┼`. Thus `┼` only
  marks a join of lines. The debug event "graph layout" gives the number
  of crossings.
- Graph core: a line with a label (a middle, start or end label) shares no
  cell with another line, so that its label reads as the label of that
  line only. A box grows for its labelled lines.
- Graph core: lines from sibling boxes into one box (or out of one box)
  with the same style and the same mark join one trunk and one mark. The
  inheritance lines of a class diagram draw as one UML tree, and the lines
  into a flowchart node or a state join bar share one arrow.
- Graph core: two labels in one row keep at least 3 columns between
  their texts (1 free cell between the padded labels). Before, two texts
  could stand 2 columns apart (`1  0..N`).
- Requirement: in LR and RL a line no longer meets a box on its divider
  row (the divider became `├`).
- State diagrams: a line crosses the title row and the divider row of a
  composite state only straight down or up, and never covers the title
  text. A composite state has one empty row below its divider, where the
  arrow of a line from above stands.
- State diagrams: a transition between two concurrent regions of one
  composite state is drawn across the divider, and the regions stay side
  by side. Before, it was not drawn, with no warning. A
  state or a transition that the layout cannot place gives a layout
  warning.
- State diagrams: a `<br>` or the text `\n` in a transition label starts
  a new line of the label, as in Mermaid. Before, the label showed them as
  text on one long row.
- State diagrams: each line of a choice state meets its glyph, on any
  side, and no arrow lands on the start of another line. The choice is as
  wide as its glyph. A choice with more lines on a side than its glyph has
  cells (or a note on each side) is a box with the glyph as its text.
- State diagrams: a transition between a state inside a composite state
  and a state outside it reaches the inner state (as in Mermaid); before,
  it ended at the composite. `StateDatabase::transitions` keeps the inner
  id, and the composite then has the layout of its parent.
- State diagrams use the graph core (plan item B14). The lines do not go
  through states, a split or two transitions between the same states show
  each label, and a composite state with its own `direction` gets its own
  layout. A note stands beside its state with a dotted connector. A deep
  nest of composite states renders without a deep stack (2000 levels in
  0.5 s). Concurrent regions stand side by side with a dashed divider
  between them, and a floating note stands below the diagram.

- Flowchart: a subgraph with a `direction` of its own gets its own layout
  in that direction, as in Mermaid. If a link joins a node in the subgraph
  to a node outside it, the subgraph uses the direction of its parent; a
  link to the subgraph itself keeps its direction. Before, the core placed
  each subgraph in the direction of the chart.

- The C4 layout has a work budget
  as a guard: the route searches of one layout visit at most 16 search
  states for each cell of the first layout plus 1000 for each edge. A normal
  input does not spend it. When it is spent, each failed line keeps its
  fallback route and a Layout warning.
- A route search starts in a small window and doubles it up to the full
  layout, so a line fails only if the full layout has no path for it. A
  route tries a straight, L or Z path before the search, so some lines take
  another path.

- Flowcharts use the graph core for the layout. Edges do not go through
  nodes, a dotted and a thick edge do not share a line, and an edge label
  does not cover another label or a line. A quoted link text on two lines
  shows as two lines. A subgraph with its own `direction` is laid out in
  the direction of the diagram until item B12. `FlowchartLayoutResult`
  has no junction data in `PositionedEdge` now: `waypoints` holds the
  cells of the route. `FlowchartRenderer::render_with` records the layout
  failures in a `Diagnostics`. Most drawings change. The nodes of one rank
  in an LR flowchart no longer get one common width.
- C4 diagrams keep their row flow, and the graph core routes the
  relationships between the boxes. Lines do not overlap, and a label does
  not cover another label or a line. A gap between two boxes of a row is
  wide enough for the longest label of the relationships between them, so
  some drawings are wider.
  Layout failures give diagnostics of the kind `Layout`.
- Class diagrams use the graph core for the layout. The classes stand in
  ranks in the direction of the diagram (top to bottom by default), not
  in a grid of three. Namespaces are frames around their classes. A note
  stands beside its class. Multiplicities stand near their ends, and a
  box grows for the lines at one side. Edges into one parent can share a
  line. Layout failures give diagnostics of the kind `Layout`. Most
  drawings change.
- Requirement diagrams use the graph core for the layout, as ER diagrams
  do. The boxes stand in ranks in the direction of the diagram, not in a
  grid of three. Lines do not overlap, and a label does not cover another
  label or a line. A relationship of a box to itself now has a line.
  Layout failures give diagnostics of the kind `Layout`. Most drawings
  change.
- ER diagrams use the graph core for the layout. Lines do not overlap, and
  a label does not cover another label or a line. The cardinalities stand
  near their ends. A relationship of an entity to itself now has a line.
  The core adds a diagnostic of the kind `Layout` for each label without
  room and for each relationship without a free route, and writes one
  warning for the diagram, which names each relationship and label. A
  label without room stands beside its line in a row of its own; if no
  such row is free, a marker `[n]` stands beside the line, and the label
  is in a list below the drawing. Two relationships do not share a line. A box
  gets wider when its lines and cardinalities need the room. Most
  drawings change.
- The WASM function `render_diagram_json` gives `warnings` for all diagram
  types, not only for flowchart. It also gives the warnings together with an
  error.
- `render_diagram_json` also gives `diagnostics`: the same items as
  `warnings`, as objects with a `kind` (`skipped` or `layout`) and a
  `text`. The `warnings` field stays.
- `figurehead validate` shows each skip as `Line N: 'text': reason`. If the
  pipeline also fails, `validate` shows the error and then the skips. For a
  statement that a parser cannot read, the reason is short, for example
  `not a valid c4 statement`. Most skips show the line number.
- The log event of a skip has the reason as its message and the fields
  `skipped = true`, `line` (if known) and `statement`. Its target is the
  plugin module, as before. The other fields of these events are removed.
- Architecture: the database stage, not the layout, reports an edge to an
  undeclared node, and it does not add the edge to the database.
- Quadrant charts: an unrecognized statement gives only the error, not also
  a warning with `skipped = true`.
- Sequence, gitGraph, timeline, journey, kanban and info diagrams report
  each line that they drop, with its line number. `figurehead validate`
  fails for such a line (a 0.5.0 known limit). In the Mermaid docs, no
  example changes its `validate` result.
- A text unit of more than one character, such as a joined emoji, an emoji
  with VS16 (`❤️`) or a skin tone, a keycap, a flag or a tag sequence, uses
  the width that `UnicodeWidthStr::width` gives for the full unit: 2 cells
  for an emoji (decision D2). Before, the width was the sum of the character
  widths. A terminal that uses the same rule shows the borders after such an
  emoji in the correct column (a 0.5.0 known limit). VTE terminals, xterm,
  Alacritty and Apple Terminal can show a later border in another column,
  because they do not agree on these widths.
### Fixed

- Flowchart: a circle, a double circle, a box diamond, a hexagon, a
  cylinder, a parallelogram and a trapezoid show each line of a `<br>`
  label on its own row inside the shape. Before, these shapes joined the
  lines on one row that was wider than the shape. A tall or inline
  diamond still joins the lines, and its size now holds the joined text.

- Graph layout: a line from outside a group to a member in its first rank
  no longer goes around the member to avoid the group title: the member
  stands beside the title, and the line meets it straight (plan rule 1.2).
  A line to a subgraph with its own direction meets the border on the side
  that faces the ranks, and a long title leaves free cells beside it.

- Graph layout: a line between two members of a group (a subgraph, a
  namespace) and its labels stay inside the group. Before, a self loop or a
  label could go out over the border and come back. A group now grows
  inside when such a line or label has no room.

- ER: in LR and RL, a line met an entity box on the divider row below its
  name, and the divider became `┼`. The side ports of an entity are now the
  attribute rows, as for a class box.

- A JSON log shows each skipped flowchart statement one time. The event
  `Skipped invalid statements` is removed. Before, it showed the statements
  again as escaped Debug text.
- A gitGraph header with an unknown orientation gives one warning, not two.
- These lines are now read as Mermaid reads them, not dropped: text after
  the `timeline`, `journey` and `sequenceDiagram` header keyword; a timeline
  or journey line that starts with `accTitle` or `accDescr` without `:` (a
  period or a task); a gitGraph `title` statement (the diagram title). Text
  in an `accDescr { }` block is not a title.
- These lines are now reported, because Mermaid rejects them: a second
  gitGraph header; a sequence `accTitle` or `accDescr` without `:` or `{`;
  `autonumber` with a value that is not `off` or one or two numbers; an info
  `showInfo` after the title or an accessibility statement.
- State diagrams show a note on a state inside a composite state, also if
  the `note` line is outside the composite block (a 0.5.0 known limit).
- gitGraph: a repeated commit ID replaces the first commit, as in Mermaid.
  The commit takes the new parent, the new branch and the last position.
  Its children keep their link to it. A repeat directly after the first
  copy gets no edge to itself. The new `GitGraphDatabase::replace_commit`
  does this (a 0.5.0 known limit).
- gitGraph: a link from a later commit to an earlier commit, for example to
  a merge from a repeated commit ID, leaves the branch line of the later
  commit, as the backward arrow in Mermaid does. Before, the link ran on a
  branch line, through other commits or out of sight.
- Flowchart: a quoted label can continue on more lines, as in Mermaid. Each
  line is a text row without its indentation. A quoted `click` tooltip can
  also continue on more lines. A quote without a closing quote ends at the
  line end, as before (a 0.5.0 known limit). If a quote takes lines up to a
  later quote and the statement is then not valid, Figurehead reads each
  line alone. Thus it reports the line with the quote and keeps the other
  statements. Mermaid rejects such a diagram.
- Class: a class name can have nested generics, for example
  `class Box~List~T~~`, which shows `Box<List<T>>`. This is an extension:
  the Mermaid grammar has no rule for it (a 0.5.0 known limit).
- Flowchart: the parser reads nested subgraphs with a list, not with
  recursion. A flowchart with 10000 nested subgraphs now parses on a thread
  with a 1 MiB stack, and one with 1000 nested subgraphs renders (part of a
  0.5.0 known limit). A
  subgraph without `end` is now reported, and its members stay in the
  diagram. Before, the parser dropped the full subgraph.
- Flowchart: a node ID that starts with `accTitle` or `accDescr`, such as
  `accTitleNode`, is a node. Before, the parser ignored the statement.
- Flowchart: a quoted text in a link, such as `A -- "text" --> B`, shows
  without its quotes, as in Mermaid, and it can continue on more lines.
- A character that is not drawn, such as a control or a bidi control, does
  not end a text unit. Before, a joiner before such a character gave a
  different width when the drawn text was read again, so a border could
  move.

### Fixed known limits of 0.5.0

Each line names a known limit of 0.5.0 that this version fixes. An input
of each kind was tested.

- Dense flowchart, class, ER and C4 graphs: the graph core places each
  route and each label by the layout rules, and it gives a layout warning
  for each label without room. A label without room still covers other
  lines, or it is a footnote below the drawing (see "Known limits").
- `tests/layout_invariants.rs` has no ignored test.
- A subgraph title no longer covers an edge that enters through the top
  border.
- The labels of a state split no longer overlap.
- A state note is kept if its state is in a composite state and the
  `note` line is outside the composite block.
- Deep nests are fast: 1000 levels of composite states take 0.15 s, and
  2000 levels take 0.6 s (release).
- Flowchart supports a quoted label on more than one line. Class supports
  nested generics in a class name, such as `class Box~List~T~~`.
- If copies of one state transition have different labels, each label
  shows.

### Known limits

- Graph layout: when three groups each join the other two in one gap, a
  line can cross the third group straight through its walls. The layout
  gives a warning for it (rule GroupFrame). Of 6014 generated test inputs,
  4 have it.
- In a dense graph, a label without room covers other lines, or it is a
  footnote below the drawing. Each such label gives a layout warning.
- Large flowcharts are slow (release build): 500 nodes take 1.2 s, 500
  nodes in subgraphs take 2.7 s, and 2000 nodes take 18 s and 850 MB of
  memory. 2000 levels of composite states use 760 MB. A program that
  renders untrusted input must limit the input size.
- `validate` cannot find a dropped line in sequence, gitGraph, timeline,
  journey, kanban and info diagrams.
- For a repeated gitGraph commit ID, Figurehead warns as Mermaid does, but
  it draws the commit at a different place.
- A terminal that shows a joined emoji or a VS16 emoji (such as ❤️) in 2
  cells can show the border after it in a different column.

## [0.5.0] - 2026-12-02

This version adds 18 diagram types and changes the public API. Figurehead
now renders all 23 core Mermaid diagram types. ZenUML is not included,
because it is an external Mermaid plugin.

### Breaking changes

- The core API that the product did not use is removed: the `Diagram` trait
  and its implementations (`FlowchartDiagram`, `GitGraphDiagram`,
  `SequenceDiagram`, `StateDiagram`), `EdgeRouter`, the core `EdgeChars`,
  `DiagramError`, `SyntaxParser`, `SyntaxNode` and `SyntaxMetadata`. To add a
  diagram type, implement `DiagramPipeline`.
- These trait methods are removed: `Parser::version`, `Parser::can_parse`,
  `Renderer::version`, `Renderer::format`, `LayoutAlgorithm::version`,
  `Detector::diagram_type` and `Detector::patterns`.
- `figurehead::plugins` does not re-export the items of each plugin module.
  Use the module path, for example `figurehead::plugins::class::ClassParser`
  or `figurehead::plugins::flowchart::take_warnings`. Some names, such as
  `Relationship` and `PositionedEdge`, are now in more than one module.
- The fields of `AsciiCanvas` are private. Use `width()`, `height()`,
  `get_char` and `set_char`. `set_char` does not draw a character that has no
  width.
- `StateDatabase::composites` gives a slice of IDs and databases in
  declaration order, not a `HashMap`. To find one composite state, use
  `composite`.
- Class diagrams: `RelationshipKind` is a struct, not an enum. It gives the
  line style and the end marker at each end. `ClassRenderer` has a field, so
  use `ClassRenderer::new`.
- gitGraph: `GitGraphDatabase::push_commit` takes a `CommitType`, not a
  string. `CommitType::from_metadata` is removed. `GitGraphSyntaxParser` is
  private.
- Some public structs have new public fields, for example
  `SequenceLayoutResult`, `ClassLayoutResult`, `StateLayoutResult`, the
  flowchart `Subgraph` and the class `Member`. A struct literal of these types
  does not compile now.
- `NodeShape` has the new variants `Stadium`, `DoubleCircle`,
  `ParallelogramAlt` and `TrapezoidAlt`. `EdgeType` has the new variants
  `BiArrow`, `BiDottedArrow`, `BiThickArrow`, `BiOpenArrow` and
  `BiCrossArrow`. A `match` without a wildcard arm does not compile now.
- The `flowchart`, `sequence` and `class` features of the `figurehead` crate
  are removed. They controlled no code. All diagram types are always
  available.
- The WASM build does not use `tracing-wasm`. That crate brought in
  `tracing-subscriber` 0.2.25, which has a known vulnerability. The browser
  console shows only WARN and ERROR events. The web editor makes no
  performance marks.

### Added

- 18 diagram types: pie, packet, info, timeline, kanban, mindmap,
  quadrantChart, xychart, user journey, ER, requirementDiagram, gantt, block,
  architecture, treemap, sankey, radar and C4. C4 supports the Context,
  Container, Component, Dynamic and Deployment variants.
- The `DiagramPipeline` trait and `plugins::default_pipelines()`. Each
  diagram type implements one trait (`name`, `description`, `headers`,
  `confidence`, `process`). A new type does not change the orchestrator or
  the CLI.
- One preprocess stage, as in Mermaid: YAML frontmatter, `%%{init}%%`
  directives, `%%` comments and CRLF line ends. Figurehead shows the
  frontmatter title above the diagram for all types.
- Flowchart: quoted labels, more shapes, `@{ shape: ... }` metadata with
  about 45 shape names, `&` between nodes, text in a link (`A-- text -->B`),
  longer links, links with two arrowheads, circle and cross arrowheads, node
  IDs with hyphens or a first digit, subgraph titles with more words, nested
  subgraphs, edges to and from subgraphs, a direction for each subgraph,
  `<br>` line breaks and nodes without edges.
- Sequence: notes, `loop`, `alt`, `opt`, `par`, `critical` and `break`
  frames (also nested), activations, `autonumber`, messages to self,
  `create` and `destroy`, `box` groups, and the `-x` and `<<->>` arrows.
- Class: generics (`~T~`), annotations (`<<interface>>`), cardinality labels,
  member statements with a colon, reversed relations, notes, namespaces,
  names in backticks, and classes that the diagram declares more than one
  time.
- State: composite and nested states, `<<choice>>`, `<<fork>>` and
  `<<join>>`, notes beside a state, the directions LR, RL and BT, concurrency
  regions (`--`), and `classDef` and `class` statements. The CLI colors
  state diagrams.
- gitGraph: one lane for each branch, with fork and merge lines, `order:` and
  `mainBranchOrder`, the commit types NORMAL, REVERSE and HIGHLIGHT, tags,
  `cherry-pick`, merge attributes, the LR, TB and BT orientations, and
  options in frontmatter.
- A packet diagram shows a legend below the diagram when a box cuts a label.
  The legend gives the bit range and the full text of each such label, for
  example `110: SYN`.
- Gantt and packet give an error for input that is too large: a task that
  ends too late, a task with excludes that is longer than 100 years, or a
  packet with more than 320,000 bits.
- The functions `core::escape_controls` and `core::is_mark`.
- The `samples/` folder has one diagram for each type. Snapshot tests cover
  all types in the ASCII and compact styles.
- A CI job checks the WASM build. CI fails on a clippy warning.

### Changed

- `figurehead validate` fails if a parser drops or ignores a part of the
  input, for example a bad statement, an unknown attribute or a stray `end`.
  It shows the warnings about the dropped input. A warning about input that
  Mermaid accepts, for example a duplicate commit ID, does not make it fail.
  `validate` prints its result and each error one time, on stdout. Log lines
  go to stderr, and `validate` does not change them.
- `convert` continues to skip a bad statement. Each WARN log line about
  dropped input has the field `skipped=true`.
- The orchestrator selects a type from the header keyword first. Words in
  labels, such as `pie` in `copied`, do not change the type now. gitGraph
  needs the `gitGraph` header, as in Mermaid. `figurehead types` lists all 23
  types.
- `Orchestrator::all_plugins` and `with_all_plugins` detect all types.
  `flowchart` and `with_flowchart_plugins` detect flowcharts. A call to
  `register_default_detectors` is not necessary after these constructors.
  A detector that you register for flowchart, gitgraph, sequence, class or
  state replaces the default detector, and also the `confidence` of a custom
  pipeline with that name.
- If two detection results have the same confidence, a fixed order selects
  the type. `get_detectors` gives the names in alphabetical order.
- If an orchestrator does not have the plugins for a type, each `process`
  method gives the error `Unsupported diagram type: <name>`.
- `render_with_style` uses the same pipeline as `render`. Input without a
  header gives an error.
- The log options work before and after the subcommand. The default level is
  `warn`. Native logs go to stderr.
- One log span, `run_pipeline`, has a `diagram_type` field. It replaces the
  process span of each type and the spans `pipeline_parse` and
  `pipeline_render`. One event, `Pipeline completed successfully`, replaces
  the last event of each type.
- The compact and pretty log formats show control characters as escapes. The
  pretty format has no colors. The compact format has colors only if stderr
  is a terminal and `NO_COLOR` is not set. The JSON format escapes only the
  control characters.
- Flowchart edges, state splits and merges, and the CLI colors do not change
  between runs. Figurehead draws them in the order of the source text. If two
  composite states declare the same state ID, the first block gets the
  transitions and the label. If they define the same class, the last
  definition applies.
- `nodes`, `source_nodes` and `sink_nodes` of `GitGraphDatabase` give the
  commits in the order in which you add them.
- `PreprocessResult::text` keeps one blank line for each line that
  `preprocess` removes. Thus the line numbers in errors agree with the input.
- Frontmatter delimiters can have indentation. A `...` line closes a block
  that has no closing `---`. Keys can all have the same indentation, and a
  space can come before the colon (`title : Text`).
- All parsers read frontmatter, directives and comments with the same rules,
  also when you call them directly with raw text.
- gitGraph removes each `%%{ ... }%%` directive from the text, as the other
  types do. It reads options from all directives. Options in frontmatter must
  be in `config:`, as in Mermaid.
- `<br>`, `<br/>` and `<br />` are line breaks in any letter case. This
  applies to flowchart, sequence, class, mindmap, timeline, block and C4.
  Flowchart, mindmap and timeline do not accept other forms, such as
  `<br/ >`.
- Flowchart, sequence and block decode the same HTML entity names and
  numbers. Each entity is decoded one time, so `&amp;lt;` becomes `&lt;`.
  Sequence decodes only the `#...;` form, as in Mermaid.
- Layout, drawing and cuts use one width rule: the sum of the character
  widths (`wcwidth`). Text keeps its marks: Thai and Hindi vowel signs,
  accents, joined emoji and flags stay complete.
- A tab in a title or a label is one space. Figurehead does not draw other
  control characters, line separators or format characters. The CLI shows
  them in an error message as escapes, such as `\u{1b}`.
- The CLI matches color labels only against the text of the diagram, and
  only as whole words. Thus `Star` does not color a part of `Starter`.
- Large diagrams render faster, and the output does not change. Examples with
  the release build: a chain of 2000 classes takes 0.20 s (was 3.4 s), a C4
  diagram with 2000 relations takes 0.64 s (was 12.7 s), 500 nested composite
  states take 0.5 s (was 3.8 to 5.6 s), and 2000 nested subgraphs take 0.4 s
  (was 7.4 s).
- The release profile uses `lto = true` and `codegen-units = 1`. The WASM
  file is 1.92 MB (was 2.13 MB). Release builds take more time.
- The web editor server ignores the query string, so `/?diagram=...` opens
  the editor. The server serves only files in `pkg/`, the editor and the two
  PWA files. The manifest has no icons, because the icons did not exist.
- The service worker cache has the name `figurehead-v0.5.0`. Thus a browser
  loads the new editor files.
- The CLI does not depend on `serde`, `tracing-subscriber` or `text-to-png`.
  The library does not depend on `wasm-bindgen-test`. `Cargo.lock` has new
  versions of `anyhow`, `libm`, `linux-raw-sys`, `rand` and `rustix`.

### Removed

- `ARCHITECTURE.md`, `COVERAGE_ANALYSIS.md`, `COVERAGE_SUMMARY.md`,
  `PROMPT.md`, `TASKS.md` and `err.txt`, because they were out of date.
  `AGENTS.md` describes the architecture.
- The root `tests/wasm_integration.rs`. Cargo never compiled it.
- The old debug examples `debug_lr`, `test_labels` and `test_lr` of the
  `figurehead` crate.

### Fixed

- Parsers do not panic on text that is not ASCII.
- A byte order mark at the start of the input has no effect. Before, it could
  stop the detection of a type, and a flowchart ignored `LR`.
- A flowchart Markdown string ("`...`") can continue on more lines, as in
  Mermaid.
- If frontmatter has no end delimiter, sequence and class parse the text
  after it. Before, they drew nothing.
- `convert --skip-detection` shows the frontmatter title.
- Wide characters, joined emoji and Arabic text do not move the borders of
  state notes, composite states, flowchart shapes or subgraph titles.
  Before, a wide character in a composite state could erase the character
  before it.
- Flowchart shapes center labels by cells, not by bytes. A trapezoid with a
  label that is not ASCII does not cause a crash.
- Long subgraph titles do not cover the corners. A `<br>` in a title becomes
  a space.
- In a sequence diagram, Figurehead does not draw the label of an empty last
  section of a block. Before, a long label could show below the border.
- A state transition that the diagram gives two times draws one line. Before,
  it showed as a split or a merge with a broken corner.
- State transitions find their states in all composite states.
- Flowchart back edges and class relations go around boxes. Before,
  they could go through a box.
- Flowchart edge labels and arrowheads do not cover node boxes.
- gitGraph skips an `accDescr { ... }` block. Before, it read the text in
  the block as statements.
- A gitGraph tag that contains U+001F stays one tag.
- The `figurehead` and `figurehead-cli` packages contain the `LICENSE` file.

### Known limits

- Dense flowchart, class, ER and C4 graphs can show wrong routes, or text
  that covers other text. Thus the output can show wrong information. The
  graph core of 0.6.0 will replace this layout code.
- 7 ignored tests in `tests/layout_invariants.rs` record known layout
  defects.
- A subgraph title can cover an edge that enters through the top border.
- The labels of a state split can overlap.
- Figurehead drops a state note if its state is in a composite state and the
  `note` line is outside the composite block.
- Very deep nests are slow. 1000 levels of composite states take about 5 s,
  and 2000 levels take about 40 s. A program that renders untrusted input
  must limit the input size.
- `validate` cannot find a dropped line in sequence, gitGraph, timeline,
  journey, kanban and info diagrams.
- Flowchart does not support a quoted label on more than one line, except a
  Markdown string. Class does not support nested generics in a class name,
  such as `class Box~List~T~~`.
- If copies of one state transition have different labels, only the last
  label shows.
- For a repeated gitGraph commit ID, Figurehead warns as Mermaid does, but it
  draws the commit at a different place.
- A terminal that shows a joined emoji or a VS16 emoji (such as ❤️) in 2
  cells can show the border after it in a different column.

## [0.3.0] - 2025-12-30

The changelog has no entries for 0.3.1 to 0.4.3. See the git history.

### Added
- WebAssembly support: `render_flowchart()`, `render_flowchart_with_style()`
  and `parse_flowchart()`, two web editors (`editor.html` and `index.html`),
  a Rust HTTP server for the examples, and the commands `just wasm-build`,
  `just web-server` and `just web`.
- Structured logs with the `tracing` crate: the levels trace, debug, info,
  warn and error, the formats compact, pretty and JSON, the CLI flags
  `--log-level` and `--log-format`, and the environment variables
  `FIGUREHEAD_LOG_LEVEL` and `FIGUREHEAD_LOG_FORMAT`. Spans measure the
  detection, parse, layout and render stages.

## [0.1.0] - Initial Release

### Added
- Basic flowchart diagram support
- ASCII rendering with multiple character sets
- CLI tool for diagram conversion
- Core plugin architecture
