# Graph layout redesign

Status: approved on 2026-12-03. The owner accepted the recommendation of each decision R-D1 to R-D5.
Branch: `fix/graph-core` at 6f8ba88.
Sources:
- `scratchpad/redesign/diagnosis-current-core.md` (the diagnosis of the current core, with probes)
- `scratchpad/redesign/research-mermaid-layout.md` (Mermaid, dagre and text renderers, with source links)
- `scratchpad/real-graphs/` (the real-world corpus)

## 1. Why a redesign

The current core places the boxes first. Then it searches a path for each edge, one at a time, through
the cells that are still free. Three choices that come before the search fix the room of each edge:

- Each gap between two ranks has a fixed height of 4 rows.
- Each long edge goes in a lane at the outer side of each rank.
- Each box has a fixed list of port cells.

The search cannot change these choices. Thus the core has many parts that repair them after the
search: the retry loop, gap growth, room, pads, trims, the best round, fallback routes, the work budget,
the window search, trunk preference, and the second full layout in `layout_widened`. These parts have
about 2 000 lines. They interact, and the retry does not converge.

The real graphs show the size of the problem (release build, 6f8ba88):

| Input | Edges | Failed edges | Time | Memory |
|---|---|---|---|---|
| figurehead-crates | 262 | 182 | 0.24 s | 35 MB |
| figurehead.modules | 360 | 254 | 0.38 s | 41 MB |
| syn types | 608 | 409 | 3.0 s | 117 MB |
| tokio modules | 864 | 595 | 4.6 s | 255 MB |
| yocto-task-medium | 1044 | 350 | 9.8 s | 408 MB |
| yocto-recipe | 2420 | 2081 | 5.3 s | 532 MB |

The diagnosis found these root causes:

1. **The gap height is fixed before the demand is known.** The worst gap needs 16 tracks on
   figurehead-crates and 754 on yocto-recipe. It has 2 free rows.
2. **The lanes stand at the outer sides of the ranks.** Each long edge goes out to the side and back.
   These runs are 89 % to 99 % of all horizontal line length. They also double the crossings after the
   crossing sweeps.
3. **The router is greedy, and it applies the shared-cell rule (R6) cell by cell.** A long run in the
   row next to a box closes every port that it passes. With R6 off, all 262 edges of figurehead-crates
   route in round 1.
4. **The memory goes into the route grid.** It is a hash map of cell lists, about 400 bytes for each
   cell that a line uses. A second grid for the fallback routes doubles it. The peak is 460 MB on
   yocto-recipe, for a drawing of 1.36 M cells.

## 2. The idea

Use the layered method of dagre (Sugiyama), as Mermaid did up to version 11. Plan the room for each
edge **during** the layout, not after it. Work in cell units from the start. Do not scale a vector
layout down to cells.

In this design, the router has no search. The layout gives each edge its columns and its rows before the
drawing. Thus a valid route exists by construction. The check rules (R1-R8) stay as a test oracle.
They are not a repair tool.

## 3. The pipeline

Each stage has one input type and one output type. No stage goes back to an earlier stage.

| # | Stage | What it does | Source of the idea |
|---|---|---|---|
| 1 | Acyclic | Reverse the back edges of a DFS. Keep a flag on each reversed edge. | dagre `acyclic`; current `rank.rs` |
| 2 | Rank | Network simplex with `minlen`. Fall back to longest path if the graph is too large for it. | dagre `rank` (Mermaid default) |
| 3 | Normalize | Each edge that spans more than one rank becomes a chain of dummy nodes, one in each rank between its ends. | dagre `normalize` |
| 4 | Label ranks | Double the ranks. A middle label of an edge is a dummy node with the size of its text. A label rank with no label gets a height of 0. | dagre `makeSpaceForEdgeLabels` |
| 5 | Order | Barycenter sweeps until 4 sweeps give no gain, then a transpose pass. Dummies stand between the nodes, not at the sides. A group stays in one block. | dagre `order`; current `order.rs` without the lane slots |
| 6 | Ports | For each side of each box, sort the edges by the position of their far end. Give each edge its own cell, spread along the side, off the corners. Room for a start label or an end label is part of the cell spacing. | mmdflux R-PORT-4/7; ascii-dag `Spread` |
| 7 | Position X | Brandes-Köpf on integer widths. A port column is a fixed point of its node. Dummies keep at least 2 cells apart, so that two lines never touch. | dagre `position/bk` |
| 8 | Channels | In each gap, each horizontal run gets its own row by a left-edge channel router with a vertical constraint graph. A cycle in that graph gets a dogleg. The gap height is the number of tracks. | mmdflux R-ORTH-6; channel routing |
| 9 | Position Y | Each rank gets the height of its tallest box. Each gap gets the height that stage 8 needs. | dagre `position` |
| 10 | Paths | Join the port, the dummy columns and the track rows of each edge into one cell path. | dagre `normalize.undo` |
| 11 | Draw | The current glyph table and `draw_routes`. A crossing shows the vertical line (a bridge). | current `draw.rs`, `box_drawing.rs` |

Special cases:

- **Self loops.** A fixed small shape on a fixed side, as Mermaid does (TB: right side). The order stage
  keeps a dummy of the loop size beside the node, so the loop has room.
- **Groups (Shared).** Border dummies in each rank of the group, as dagre `addBorderSegments` does. The
  order stage keeps them at the ends of the block. They become the `│` walls of the frame. Each wall has
  one free column outside it.
- **Groups (Own).** Keep `own.rs`: lay out the group alone in its own direction, then use it as one box.
- **Groups (Row).** The state regions. The children stand side by side in one rank block.
- **Notes (`beside`).** A note is a node in the rank of its target, next to it in the order.
- **An edge to a group.** It ends on the frame cell of the group.
- **C4.** The plugin places the boxes itself (`layout_placed`). Keep the current A* router for this one
  entry point only.

## 4. What stays, and what goes

Stays:
- The plugin interface: `Graph`, `Node`, `Group`, `Edge`, `End`, `Spacing`, `Layout`.
- `check.rs` (R1-R8), `debug_assert_sound`, and the property tests, as the oracle.
- The glyph table and `draw_routes`.
- `texts.rs`, the label sizes and the warnings.
- `own.rs`.
- The rank stage code (it gets network simplex), and the sweeps with the Fenwick crossing count.
- All the plugin work on `fix/graph-core` (B7 to B16): the six plugins already use the interface.

Goes (about 2 000 lines):
- The retry loop and `retry.rs`.
- `keep`, `fits`, `agrees`.
- `trim_pads` and its helpers.
- `Best`.
- The margin trim.
- The room and the pads.
- The fallback route stage.
- The work budget.
- The window search and the cheap path. These stay only for C4.
- The trunk preference.
- `spread`.
- `bridged`.
- `layout_widened`.
- The lane slots.
- The label fallback rows and the footnotes for middle labels.

Memory: the paths are vectors of cells, and the occupied cells are one dense grid of small integers.
Nothing is copied for a retry. The target is a few bytes for each cell of the drawing.

## 5. Decisions for the owner

**R-D1. Many edges into one side.** A box side of width W has about W-2 cells. With more edges, the
layout must do one of these:
- (a) Make the box wider. This is honest, but a hub with 115 inputs becomes 230 cells wide.
- (b) Merge all the unlabelled edges into one node into one trunk and one arrow, as Graphviz
  `concentrate` does. Edges with a label never merge.
- (c) Do (b) only when the side has too few cells. Otherwise, do (a).

Recommendation: (c). Small graphs keep one arrow for each edge, as Mermaid shows them. Hubs stay readable.

**R-D2. Label place.** dagre puts a middle label at the middle rank of the edge. Thus a long edge has
its label far from both ends. Recommendation: keep dagre's rule. It is simple, and it gives the label
real room.

**R-D3. Very wide graphs.** yocto-recipe has a rank with more than 100 nodes. Network simplex does not
limit the width of a rank. A width limit (Coffman-Graham) makes the drawing taller and narrower.
Recommendation: no width limit now. Measure first.

Changed on 2026-12-03: the owner wants a target width, because the output is for terminals. See phase P7.

**R-D4. The order of work.** Recommendation: build the new pipeline in a new module
(`core/layered/`) behind the same `Graph` and `Layout` types. Move one plugin at a time. Delete the old
stages when no plugin uses them. `fix/graph-core` stays the base. It goes to master only after the
switch.

**R-D5. Mermaid version.** Mermaid 12 uses ELK by default, and Mermaid 11 used dagre. The owner said
that the layout does not need to match Mermaid. Recommendation: follow dagre, because it is simpler,
and the text renderers that work best (ascii-dag, mmdflux) use the same method.

## 6. Phases

Each phase ends with a measurement on the corpus and on cmp.py, and with one correctness review. A
correctness review looks only for these defects:
- lost or hidden text
- a line into a box
- a failure with no warning
- output that changes between runs
- a large time or memory cost

| Phase | Content | Done when |
|---|---|---|
| P0 | One metrics script: failed edges, crossings, size, time, peak memory, for the corpus and cmp.py. | It prints one table for both builds. |
| P1 | Stages 1-5 and 7 for nodes and plain edges, with no labels and no groups. One port in the middle of each side. | Ranks and order on the corpus. Crossings after the order stage are lower than the current core's numbers. |
| P2 | Stage 6 (ports), stage 8 (channels), stages 9-11. Decision R-D1. | 0 failed edges on each corpus file. The check rules pass on the corpus and in the property tests. |
| P3 | Labels: middle labels as dummies, and start and end labels in the port spacing. | No label is a footnote on the corpus and on cmp.py. |
| P4 | Groups: Shared walls, Own, Row, notes, edges to a group, self loops. | The flowchart, state and class samples pass the check rules. |
| P5 | Move the plugins: flowchart, then class, ER, requirement, state. C4 keeps `layout_placed`. | All tests pass. The snapshots are read and accepted. Done on 2026-12-04. |
| P7 | Target width, and the P5 layout regressions (see below). | `--width N` and `--width auto` work on the corpus. A drawing that cannot fit gives one warning with the width it needs. The 3 tests that P5 ignored pass. |
| P6 | Delete the old stages. Update `AGENTS.md`, the plan and the CHANGELOG. | No plugin uses the old code. The memory target is met. Done on 2026-12-04 (see 6c). |

## 6b. Cases that use the current core after P4

`layered::supports` sends these graphs to the current core. Only C4 may use the current core
after P6, so each case must work before P6. On cmp.py, three inputs use this fallback after
P4: docs/stateDiagram.md#14 (a Row group), demo/classchart.html#12 (two notes on one side) and
docs/stateDiagram.md#11 (a choice glyph). The corpus has none.

| Case | Why the fallback is acceptable now | Plan |
|---|---|---|
| A `Row` group (state regions) | Only state diagrams with concurrent regions have it. The current core draws them. | P5, with the state plugin. The regions of a Row get the same top and bottom ranks (after network simplex, the least top rank and the greatest bottom rank of the regions). The divider is the free column between the right wall of a region and the left wall of the next region. The Row has no top or bottom units of its own between its border and the regions, so no line runs on a divider. |
| A start or end label on a self loop | Class self-associations with multiplicities only. None in cmp.py. | P5, with the class plugin. The start label stands below the box, before the loop port. The end label stands after the box, below the row where the loop comes back. |
| A middle label on a node with two self loops or more | Rare. None in cmp.py. | P5. The labels stand after the outermost loop, one under the other. |
| Two notes on one side of a node, across the ranks | Rare: one cmp.py input. A note along the ranks has no such limit. | P5, with the state plugin. The second note stands next to the first one, and its line goes around the first note in the gap. |
| A note after a node with a self loop | The line of the note and the loop meet the same side. | P5. The loop comes back on the side before the box instead. |
| A note beside a group | State notes on a composite state only. None in cmp.py. | P5. The note stands in the rank of the last member row, next to the wall, and its line ends on the wall. |
| An edge from a group to a part of it, with a title band at that border | R5 lets a line cross the title rows only straight, and the end cell must touch the border. | P5. The edge meets the other border (the bottom border for an edge from the group), or a side wall. |
| A start or end label on an edge to a group whose other end stands between the ranks of the group | The edge goes to a member of the group, and its route stops at the frame: the label has no place there yet. Rare: none in cmp.py. | P5. The label stands beside the last straight run before the frame. |
| A label on an invisible edge | Such a label has no line to stand on. | P6. The label is a footnote that names its edge (`[1] A to B: text`). It is valid input, so it gives no warning. |
| A box whose ports do not grow (the choice glyph of a state diagram) | `widen` cannot give it enough cells for its lines (docs/stateDiagram.md#11). | P5. The layered layout uses the sides across the ranks of such a box, as the current core does. |

## 6c. The state after P6

Each graph plugin but C4 uses the layered layout, with no fallback. P6 deleted the old rank, order and
placement stages, the retry, the trim, `align.rs`, `notes.rs` and `layout_widened`: 5 531 lines with
their tests. C4 keeps `layout_placed`, the route search, the label stage and `Best`.

The memory target is met: the large corpus graphs use 6 to 7 bytes for each cell of the drawing
(yocto-task-full-core-image-minimal: 65852 x 5836 cells, 2 359 MB, 5.0 s).

The cases of 6b are done in P5, but for these. The layered layout changes them, and keeps each text
(`layered::supported`):
- A start or end label at a cut, on a group loop or on an edge between a group and a part of it is a
  footnote, with a warning. The label of an invisible edge is a footnote with no warning. Such a
  footnote has no marker in the drawing, so it names its edge: `[1] A to B: text`.
- A note without a place beside its target (a loop of a note, a note with more edges or without its
  edge, a note on a crowded group) is an ordinary box.
- A group deeper than `MAX_DEPTH` (200) stands in the group at depth 199, with a warning.
- A choice glyph with more lines on a side than its glyph has cells, or with a note on each side, is a
  box with the glyph as its text (rv-p5/gen 2400, 2476, 470, 1686, 2543, 2743, 720).

None of the 6 014 inputs of the rv-p4 and rv-p5 fuzz sets uses the first three changes.

Known limit, a GroupFrame warning (`foreign_frames`): a line between two groups of one parent crosses a
third group of that parent straight through its walls. The order stage cannot keep the line on one
side of each group when three groups each join the other two in one gap (the shortcut in
`order::keep_sides`). The inputs: rv-p4/fz/1927 (s4 to s1), rv-p5/gen/2332 (s4 to C5), rv-p5/gen/2772
(Group 2 to Group 5) and rv-p5/gen/513 (C3 to [*]). The cause of fz/1927 is confirmed; the other three
show the same group pattern. The fix: route such a line around the group, in a gap outside its ranks.

After the review of P6, the route stage has no lane runs, no turned edges and no ranks of the old
placement (`Placement` holds the size and the rectangles only). The C4 output did not change: the
46 C4 inputs of the tests and the samples give the same bytes as before, in Unicode and in ASCII.

## 6a. Target width (P7)

The output is for terminals. Thus the terminal width is a layout input.

- `RenderConfig` gets `max_width: Option<usize>`. The CLI gets `--width N` and `--width auto` (the terminal columns).
- The layout uses these steps, in this order, until the drawing fits:
  1. Use the smallest node and rank spacing.
  2. Wrap the labels to fewer columns, with a minimum word width.
  3. Limit the width of each rank (Coffman-Graham). A wide rank becomes more ranks. The drawing becomes taller.
- If the drawing does not fit after step 3, the layout draws it at its smallest width. It gives one warning that names the width that the drawing needs. It never cuts a line or a text.
- Later, not now: a quick estimate before the layout that tells whether a width can work.

Changed on 2026-12-04: the owner moved the P5 layout regressions to P7. P7 also fixes these:

- A middle label takes its own rows in the rank gap (labeled_edges, sample_04: 20 rows taller).
- A group keeps empty rows at its top and bottom, and empty columns (subgraph_lr: 13 columns).
- A labelled ER or class line bends twice, because the centred ports are not in one column.
- A group title starts one column nearer to the corner ("╔ G" in place of "╔═ G").
- In LR and RL, the label of a side loop stands below all the loops, not next to its own loop (rv-p5/gen/1686, 2543).

The 3 tests below are ignored since P5. P7 is done only when they pass again:
`nested_subgraphs_exact_output`, `a_group_keeps_no_unused_pad` and
`the_trim_takes_back_an_unused_rank_gap`.

The stages of P1 to P4 must not prevent this. The rank stage must accept a width limit, and the label size must be an input to the layout.

## 7. Risks

- **The drawings change a lot.** Each snapshot changes. The owner accepted layout changes (D3).
- **Network simplex time.** On 2 420 edges it must take less than 1 s. If it does not, use longest path
  plus a balance pass for large graphs.
- **Very dense gaps stay large.** With the dummies in the order, the runs get short, so the density must
  fall. But a real graph with 2 420 edges can still need many rows. The output is correct, but it is
  large.
- **Groups and Own groups.** The dagre nesting graph is the hardest part of dagre. P4 can take longer
  than the other phases.
