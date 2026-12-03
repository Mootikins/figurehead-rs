# Plan: fix the known limits of 0.5.0 (revision 2)

Date: 2026-12-02. Branch: `fix/known-limits`. Target release: 0.6.0.

Paths are relative to `crates/figurehead/src/`. `cli/` means `crates/figurehead-cli/`.

## 1. Decision on the graph core

The earlier recommendation is correct. This plan adds four points.

### 1.1 Shape

1. **Two stages, one module.** `core::graph` has a placement stage and a route stage. `layout()` runs both. `route()` is also visible in the crate, because C4 uses a row flow and needs only routes. `class/router.rs` already serves class and C4.
2. **Groups are a flat list with a parent index.** The core uses a work list, not recursion. Each group gets absolute coordinates. Each plugin draws one time on one canvas. This removes the O(N^3) copies and the layout recursion (limit 5).
3. **The core does not know text or glyphs.** Callers give sizes in cells. The core returns rectangles and cells.
4. **The core is built beside the old code.** No plugin uses it until it passes its own tests. Then one type moves at a time, and each move accepts a layout change.

### 1.2 The retry (fixes limits 2 and 3 as one class)

Ranks and order are fixed before routes. Only gaps grow, so each round makes the drawing larger and the loop ends.

1. Route all edges. Place all labels. Collect each failure.
2. For each failure, grow one gap:
   - **Label does not fit:** grow the rank gap of its segment (the middle segment, or the first or last segment for a start or end label) by the label size along the ranks plus 2. If the segment has no rank gap of its own, or the label failed in the round before too, also grow the room beside the end nodes of the edge, across the ranks, by the label size on that axis plus 2.
   - **No free route:** grow the rank gap where the search failed by 2. The route stage gives this place as `Stuck::segment`: segment `k` goes from terminal `k` to terminal `k + 1` (the start end, each lane run, the end). The conflict is often in the gap before the end, not in the first gap. A segment with no rank gap (a self loop, an edge to a note), and an edge that is stuck again, also grow the margin and the room beside the end nodes by 2.
   - The room beside a node is the node gap next to that node only. It moves the boxes across the ranks, so all edges route again after it.
   - **A route enters through a group title:** grow the title side of the group by the title width plus 2, so that a port is free beside the title.
3. Compute coordinates again. Route again only the edges whose gaps grew. Go to step 1.
4. Stop when nothing fails, when a round grows nothing, when the number of failures does not fall in 2 rounds, when the total growth would pass the width plus the height of the first layout, or after `edges + labels` rounds. Keep the round with the fewest failures. Give each failed edge of that round a straight route, and put one `Violation` for each failure in `Layout::violations`.

An `Own` group (see 2.1) runs this loop alone, before its parent sees its size. A parent edge never routes inside an `Own` group, so a parent round never opens a child again.

The plugin sends each `Violation` to `Diagnostics`. A debug build asserts that the list is empty.

## 2. Target architecture

### 2.1 `core/graph/` (new)

```rust
pub struct Graph {
    pub direction: Direction,
    pub nodes: Vec<Node>,
    pub groups: Vec<Group>,
    pub edges: Vec<Edge>,
    pub spacing: Spacing,                 // node gap, rank gap, padding
}
pub struct Node {
    pub size: Size,
    pub group: Option<GroupId>,
    pub ports: Sides<Span>,               // per side: the cells where a route can attach
    pub beside: Option<(NodeId, Side)>,   // a note: placed next to its target
}
pub struct Group { pub parent: Option<GroupId>, pub title: Size, pub flow: GroupFlow }
pub enum GroupFlow {
    Shared,            // members take part in the layout of the parent
    Own(Direction),    // laid out alone, then one box in its parent
    Row,               // child groups side by side with a divider column (concurrent regions)
}
pub enum End { Node(NodeId), Group(GroupId) }
pub struct Edge {
    pub from: End,
    pub to: End,
    pub labels: EdgeLabels<Size>,         // start, middle, end
    pub style: StyleClass,                // opaque key; the core only compares it
    pub marks: (bool, bool),              // true: the end cell holds a mark, not a line
    pub visible: bool,                    // false: affects placement, gets no route
}

pub struct Layout {
    pub size: Size,
    pub nodes: Vec<Rect>,
    pub groups: Vec<GroupBox>,            // rect, title rect, divider columns
    pub edges: Vec<Option<Route>>,        // None for an invisible edge
    pub violations: Vec<Violation>,
}
pub struct Route { pub cells: Vec<(usize, usize)>, pub labels: EdgeLabels<Rect>, pub reversed: bool }

pub fn layout(graph: &Graph) -> Layout;
pub(crate) fn route(boxes: &Boxes, edges: &[Edge], spacing: &Spacing) -> Routed;
pub fn draw_routes(canvas: &mut AsciiCanvas, routes: &[Option<Route>], glyphs: impl Fn(usize) -> EdgeGlyphs);
pub(crate) fn check(graph: &Graph, layout: &Layout) -> Vec<Violation>;
```

Rules that live only in the core:

- **Shared cells.** Two routes share cells only if they have the same end and the same `style`. Thus a dotted edge and a thick edge never share a trunk.
- **Ports.** A route attaches only inside the port span of a side. A slanted flowchart shape gives a span one cell in (today `flowchart/layout.rs:1295`). A fork or join bar gives its full width.
- **An edge that crosses a group border.** The core uses the Mermaid rule (`mermaid-graphlib.js`, `externalConnections`): if an edge connects a member of an `Own` group to a node outside it, the core treats the group as `Shared` and ignores its direction. An edge to the group itself ends at the border. This one rule replaces the flowchart rule (`layout.rs:303`) and the state rule (`state/database.rs:446`). State output changes: such a transition reaches the inner state.
- **Notes.** A class note and a state note are nodes with `beside`. The connector is an edge with a dashed `style` and no marks. Routes thus avoid notes, and R1 and R2 check them.
- **`Row`.** The core puts the child groups side by side. It returns the divider columns. The plugin draws the divider.

Files: `mod.rs`, `rank.rs`, `order.rs`, `place.rs`, `router.rs` (from `class/router.rs`), `route.rs`, `labels.rs`, `draw.rs`, `check.rs`.

**The module hides:** cycle removal, ranks, order, coordinates, group boxes, the cell grid, port choice, label cells, the retry, corners and junctions.

**It replaces:**

| Current code | Replacement |
|---|---|
| `flowchart/layout.rs` (one function of 1200 lines), `flowchart/ordering.rs` | `rank.rs`, `order.rs`, `place.rs` |
| `flowchart/renderer.rs` `draw_edge` to `draw_vertical_line` (about 950 lines), `EdgeChars` | `route.rs`, `draw.rs` |
| `class/router.rs` | `router.rs` |
| `er/layout.rs` routes, `JunctionSide`, `er/renderer.rs` `Dir` | `layout()` |
| `state/layout.rs`, the edge and note functions of `state/renderer.rs`, `Body`, `render_db` | `layout()` |
| `c4/renderer.rs` `route_rel` to `region_is_free` | `route()` |
| `requirement/layout.rs` routes, `Segment`, `CornerKind` | `layout()` |

`core/layout.rs` stays: gitGraph uses `LayoutAlgorithm`.

### 2.2 Tests of the core on its own

`check()` reads only `Graph` and `Layout`:

- R1. No route cell is inside a node that the edge does not connect.
- R2. Each label rectangle has the requested size. It shares no cell with a node, a group border, a different label, or a route.
- R3. No group rectangle shares a cell with a node or a group outside it. Each member is inside.
- R4. Each route is a connected orthogonal path. Its ends are inside the port spans.
- R5. No group title shares a cell with a route.
- R6. Routes share cells only by the shared-cells rule.
- R7. Two calls with the same graph give the same layout.

Tests:

- Unit tests give `check()` bad layouts made by hand. Each must report its rule.
- A `proptest` test (the crate is in the dev dependencies) makes random graphs: nested groups of the three flows, parallel edges, self loops, cycles, labels, notes. `check(layout(g))` must be empty.
- `layout()` asserts in debug builds that `check()` and `violations` are empty.
- `tests/layout_invariants.rs` stays independent. It reads the text only.

### 2.3 `core/diagnostics.rs` (new)

```rust
pub enum DiagnosticKind { Skipped, Layout }   // validate fails only on Skipped
pub struct Diagnostic { pub kind: DiagnosticKind, pub line: Option<usize>, pub text: String, pub reason: String }
#[derive(Default)] pub struct Diagnostics { /* private */ }
impl Diagnostics {
    pub fn skip(&mut self, line: Option<usize>, text: &str, reason: impl Display); // also writes one warn! event
    pub fn items(&self) -> &[Diagnostic];
    pub(crate) fn layout(&mut self, failures: impl IntoIterator<Item = (String, String)>); // one warn! event for each diagram, without skipped = true
}
// DiagramPipeline: `render` replaces `process`. The trait has no provided `process`.
fn render(&self, input: &str, config: &RenderConfig, diagnostics: &mut Diagnostics) -> Result<String>;
// Orchestrator:
pub fn process(&self, input: &str) -> Result<String>;                       // local Diagnostics
pub fn process_with(&self, input: &str, diagnostics: &mut Diagnostics) -> Result<String>;
```

`&mut Diagnostics` keeps the skips that came before an `Err`. `validate` and the WASM JSON need both. The channel removes `WarnCollector` (`cli/src/cli.rs`) and the thread-local list in `flowchart/parser.rs`. The WASM `warnings` field then works for all types, not only for flowchart.

## 3. Keep output stable

1. Item B0 puts the team script (`scratchpad/cmp.py`) in the repository. It compares two binaries on the Mermaid docs, the demos and `samples/` in 4 styles.
2. Each item declares its class: **no change**, or **layout change for type X**.
3. "No change" stops at zero diffs.
4. "Layout change for type X": all other types have zero diffs. The report for X shows the number of changed drawings, the total canvas area before and after, each drawing that grew more than 25 %, and zero violations in a debug build on the full set.
5. The reviewer reads all diffs if there are fewer than 30. If not: the largest 10, and 20 random ones with a fixed seed.
6. Accept snapshots in a separate commit (`UPDATE_FIXTURES=1 cargo test`).

## 4. Work items

Track A is independent of the core. Track B is in order.

### Track A

**A1. Diagnostics channel (M).** Limits 6 (base) and 10.
Tests first: `cli/tests/validate.rs` expects the messages of today for flowchart, class, er, state, and the skips together with an error. `cli/tests/log_stream.rs` expects each skipped statement escaped one time in JSON. A WASM test expects a `warnings` entry for a class diagram.
Change: add `core/diagnostics.rs`. Change the trait, the 24 pipelines and the orchestrator. Replace each `warn!(skipped = true, …)` with `skip()`, also in renderers and layouts (block, c4, architecture). Remove the `skipped_statements = ?list` event (`flowchart/parser.rs:108`). Remove `WarnCollector`, `take_warnings`, `clear_warnings`. `wasm.rs::render_diagram_json` keeps the JSON shape `{output, warnings: [string], error}` that `examples/web-editor/index.html:605` reads.
Class: no change. Stop: zero diffs; `skipped = true` occurs only in `diagnostics.rs`.

**A2. Report each dropped line (M).** Limit 6.
Tests first: one `validate` test for each of sequence, gitGraph, timeline, journey, kanban, info, with one bad line. Each fails and names the line.
Change: the 6 parsers call `skip()` in each branch that ignores a line.
Stop: the item lists each Mermaid doc whose `validate` result changes, with the reason.

**A3. State note outside its composite (S).** Limit 4.
Test first in `tests/state_nested_resolution.rs`. Change: `state/database.rs::add_note` finds its target with `locate_endpoint`, as `add_transition` does.

**A4. gitGraph repeated commit ID (S).** Limit 9.
Mermaid replaces the record under the same ID and gives it a new `seq`. `getCommitsArray` sorts by `seq` (`gitGraphAst.ts:128-131`, `:485`). Thus the commit has the new parents, the new branch and the last position. Children keep their link, because they refer to the ID.
Tests first in `tests/gitgraph_parity.rs`: a repeat later on a different branch, and a repeat directly after the first copy.
Change: the parser calls `Database::add_node` (`gitgraph/parser.rs:60`), which replaces the node but keeps its place and its old parent edges. Add `GitGraphDatabase::replace_commit`: move the ID to the end of `insertion_order`, remove each edge that ends at the ID, replace the metadata. `syntax_parser.rs:119` must not emit the edge `A→A` when the head is the repeated ID.

**A5. Flowchart quoted label on more than one line (M).** Limit 7.
The cause is `split_logical_lines` (`flowchart/parser.rs:144`): a line end closes a quote, except in a Markdown string. `quoted_string` already accepts a line break.
Tests first in `tests/flowchart_parity.rs`: a label on two lines gives two text rows. An unclosed quote on one line does not take the next lines; the result is the result of today.
Change: at an opening quote, look for the closing quote. If it exists, keep line ends inside. If not, end the statement at the line end. Check that the error line numbers stay correct.

**A6. Class nested generics in a class name (S).** Limit 7. See decision D8.
What Mermaid accepts: the lexer (`classDiagram.jison:105-107`) reads `~`, then text without `~`, then `~`. The grammar accepts one such part after a name. `classDb.ts:80` takes the part between the first two `~`. Thus `class Box~T~` and `class Box~List<T>~` are valid. `class Box~List~T~~` gives a second, empty generic part with no grammar rule, so Mermaid probably rejects it. Verify this with Mermaid before work starts.
`process_generic_set` is a correct port of Mermaid's `processSet`; do not change it. The defect is the `generic` rule at `class/chumsky_parser.rs:282`, which stops at the second `~`.
Test first: `class Box~List~T~~` shows `Box<List<T>>`; `class Box~T~` does not change.
Change: the `generic` rule reads to the last `~` of the name. `translate_generics` converts the result.

**A7. Emoji width (S).** Limit 11. Wait for decision D2.

**A8. Deep nests in the flowchart parser (M).** Limit 5, parser part.
Test first: a 1000-level nested flowchart parses and drops on a thread with a 256 KiB stack.
Change: replace `recursive(...)` (`flowchart/chumsky_parser.rs:204`) with a stack of open subgraphs in the statement loop. The `Statement` tree is then flat, so Rust does not drop it with recursion. The layout part is in B12, and the state part in B13.
Class: no change.

### Track B

**B0. Comparison command (S).** Copy `scratchpad/cmp.py` to `tools/compare.py`. Add `just compare <old-binary> <new-binary>`. Add the area and growth report. Stop: a binary compared with itself gives zero diffs.

**B1. Types and checker (M).** `core/graph/mod.rs` and `check.rs`. Tests: hand-made bad layouts for R1 to R6. Class: no change.

**B2. Move the router (S).** Move `class/router.rs` to `core/graph/router.rs`. Class and C4 import it from there. Class: no change. Stop: zero diffs.

**B3. Placement stage (L).** Write `rank.rs`, `order.rs`, `place.rs` on `Graph`, with `Shared` groups and `beside`. Take the algorithms from `flowchart/layout.rs` and `ordering.rs`. The flowchart copy stays until B11; no adapter joins the two.
Tests first: `proptest` on placement only: no two nodes overlap, R3, each edge points along the direction unless `reversed`.
Class: no change (no user).

**B4. Route stage (L).** `route.rs`: occupancy grid, ports, the shared-cells rule, end cells for marks, invisible edges.
Tests first: unit tests for R1, R4, R6; `proptest` for these rules without labels.
Class: no change (no user).

**B5. Labels and retry (M).** `labels.rs` and the loop of section 1.2.
Tests first: unit tests for R2 and R5; one test for each of the four growth cases; one test that reaches the round limit and gets a `Violation`. The full `proptest` of section 2.2 passes.
Class: no change (no user).

**B6. `draw_routes` (S).** `draw.rs`: lines, corners, junctions where routes share cells, end marks. Tests: canvas text for hand-made routes in the 4 styles. Class: no change (no user).

**B7. ER on the core (M).** Limit 1. Remove `ignore` from `er_shared_entity_labels` and `er_sample_labels`. Cardinalities are start and end labels. Delete the route code of `er/layout.rs`. Class: layout change for er.

**B8. Requirement on the core (M).** Delete `Segment`, `CornerKind`, `alloc_jog_row` and the route functions. Class: layout change for requirement.

**B9. Class on the core (M).** Limit 1. Remove `ignore` from `class_sample_labels`. Namespaces are `Shared` groups. Notes are `beside` nodes. Class: layout change for class.

**B10. C4 on `route()` (M).** Limit 1. Remove `ignore` from `c4_sample_labels`. C4 keeps its row flow. Delete `route_rel` and the label search functions. Class: layout change for c4.

**B11. Flowchart on the core (L).** Limits 1 and 2.
Tests first: remove `ignore` from the 3 flowchart tests. Add a text test for limit 2. Keep the test of `┌┌┄┴══┐`-type output: a dotted and a thick edge from one node do not share a trunk.
Change: `flowchart/renderer.rs` draws node shapes, calls `draw_routes`, writes labels. Delete the old layout body, `ordering.rs`, `PositionedEdge`, the split and merge functions, `EdgeChars`. A subgraph with a different direction is `Own`; B12 adds its layout, so do B11 and B12 in one release.
Class: layout change for flowchart.

**B12. `Own` groups without recursion (M).** Limit 5, flowchart part.
Tests first: 5000 nested subgraphs with alternate directions (`TB`, `LR`), and 5000 with one direction, each render in less than 0.5 s in release on a 256 KiB stack. A unit test for the border rule of section 2.1.
Change: the work list in the core. Delete `build_cluster_database`.
Class: layout change for flowchart with a subgraph direction.

**B13. State database as one arena (M).** Limit 5, state part.
Test first: 1000 nested composites parse and drop on a 256 KiB stack.
Change (decision of 2026-12-03, option B): keep the nested databases for now. The parser reads composite bodies with a stack of frames, the subtree lookups use a loop with a stack, and the drop moves the nested databases onto a stack. Class: no change. Stop: zero diffs. The arena (one list of states with a parent index) follows as the last step of B14.

**B14. State on the core (L).** Limits 3, 5 and 8.
Tests first: a split with two long labels shows both. Two copies of `A --> B` with labels `x` and `y` show both; the test shows where the label is lost today. 2000 nested composites render in less than 1 s.
Change: one `Graph` for the state tree, built with a work list; each composite is `Own`. Delete `state/layout.rs`, `Body`, `shifted_layout`, the edge functions.
Last step of B14: replace the nested `StateDatabase` with one list of states with a parent index, with read and write views. Then only the parser, the B14 code and the CLI use it. A nested tree lets each new recursive function overflow the stack again; the arena prevents that by its structure. The public API can break; state it in CHANGELOG [Unreleased].
Class: layout change for state.

**B15. State regions and notes (M).** `GroupFlow::Row` in the core for concurrent regions. State notes are `beside` nodes with dashed connectors. Delete `hstack_regions`, `plan_notes`, `draw_dashed_connector`. Class: layout change for state with regions or notes.

**B16. Clean up and document (S).** Remove each remaining `Dir` and corner copy. Add "graph diagrams" to `AGENTS.md`. Remove the fixed limits from `CHANGELOG.md`. Stop: `tests/layout_invariants.rs` has no `ignore`.

Open items for B16 (recorded during B9 and B10, no work yet):
- Trunk preference: a route that joins a shared trunk (same target, style and mark) gets a lower cost, so that inheritance edges into one parent form one UML tree. The router has no step that is free with an extra cost; class and C4 used the router, and since B10 only the core uses it.
- `demo/classchart.html#11` has 3 crossings (1 before B9). The cause is not known.
- Route time (C1, measured after bbec408, release). The cause: long lines through one gap. A line of 650 to 900 cells crosses many lines, and each crossing costs more than a step, so the A* search visits 57 to 90 % of the states of its window (b11-time-500: edge 560 visits 219k states in a window of 891 x 93 cells). Each retry round searches the same long lines again: 4.4M states in 4 rounds for 500 nodes, about 13M states for each round for 2000 nodes. Times: 500 nodes 0.53 s, 500 in subgraphs 2.5 s, 2000 nodes 27 s, 2000 in subgraphs 45 s (the guard stops it). Two options: a channel router for the long lines in a gap, or fewer retry rounds. After 679729d (the cheap path on free cells, and with crossings when the guard is spent), the failed edges in release are: 500 nodes 12 (1.15 s), 500 in subgraphs 86 (2.5 s), 2000 nodes 179 (17 s), 2000 in subgraphs 714 (37 s). The guard runs out in the first route.
- Compact canvas cells (C1). The canvas and the output are about half of the time and most of the memory of a large flowchart: 2000 nodes give 10M cells and 454 MB, and 2000 nodes in subgraphs give 21M cells and 1.1 GB (with the work budget spent).

### What the core makes unnecessary

Write no separate fix for limits 2, 3 and 8, or for the layout part of limit 5. B11, B14 and B12 fix them.

## 5. Risks

- **Larger drawings.** The 25 % report shows this early. ER moves first, because it is the smallest type.
- **Route time.** Try straight and one-corner routes first. Measure in B4 and in each move; total render time of the set must not grow more than 20 %.
- **Core code without a user (B3 to B6).** The `proptest` and the checker are its users until B7. If B7 shows a wrong interface, change it then; only one plugin depends on it.
- **Two copies of the placement code** exist from B3 to B11. Do not fix placement defects in the flowchart copy in that time.
- **The border rule changes state output.** A transition to an inner state then reaches that state. Section 3 shows each case.
- **`beside` and `Row`** have two users and one user. If B15 shows that `Row` does not fit the core, keep the region stack in the state plugin and remove `Row`.

## 6. Decisions for the owner

**Status on 2026-12-02:** the owner accepted D3, D7 and D8. D1 and D4 to D6 follow the recommendation. D2: the owner chose rule 2 after research on other tools: one joined or VS16 emoji unit is 2 cells, as in the unicode-width crate (`UnicodeWidthStr::width` of the unit), Python wcwidth, go-runewidth, string-width and ratatui. A7 uses this rule. The changelog states that VTE terminals, xterm, Alacritty and Apple Terminal can show a later border in a different column.

| # | Decision | Recommendation |
|---|---|---|
| D1 | Typed diagnostics or log events | Typed, as `&mut Diagnostics`. |
| D2 | Emoji width. **(a)** Keep the sum of character widths; document the terminal difference. **(b)** Remove a zero-width joiner between emoji, and remove VS16 after a narrow base, before layout. All terminals then agree on the width; a joined emoji shows as its parts, and `❤️` shows as the text heart. | (b), with medium confidence. Terminals do not agree on these sequences (not tested here), so no width rule is correct for all. (b) is the only option that gives equal columns in all terminals, and it changes only `text_units`. Its cost: a joined emoji loses its meaning (a flag becomes two signs). Do not add a width mode: it needs a parameter in each `text_cells` call, or a global. Test two terminals before the decision. |
| D3 | Layout of all graph types changes in 0.6.0 | Accept. State it in the changelog. |
| D4 | `core::graph` public | Keep `pub(crate)` until 0.7.0. |
| D5 | `validate` fails for a dropped line in the 6 new types | Yes. |
| D6 | A depth limit for nests | No limit. Fix the cost. |
| D7 | One border rule for `Own` groups, as Mermaid | Accept, with the state output change. |
| D8 | `class Box~List~T~~` if Mermaid rejects it | Accept it as an extension. No valid Mermaid input changes. |

## 7. Out of scope

- Architecture, sequence, gitGraph, block and mindmap layout.
- Candidate 6 (colour data). The label rectangles of `Layout` prepare it.
- A minimum length for an edge (`A ---> B`). No plugin stores it today. Add `Edge::min_len` with the parser change that stores it.
- The fewest possible crossings, and positions equal to Mermaid.

## 8. Sizes

Each item title gives its size: 4 L, 13 M, 8 S.
