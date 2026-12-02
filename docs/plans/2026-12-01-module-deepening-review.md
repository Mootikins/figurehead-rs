# Deepening review: figurehead-rs (2026-12-01)

> **Status on 2026-12-01:** candidates 1, 4, 3, 2 and 5 are done, and so are the six panic fixes
> and the gitGraph `accDescr { }` fix. Candidate 5 removed the items directly in 0.5.0, with no
> deprecation release. Candidate 6 and the graph core are open. Interface
> parts without a user were left out. The text below is the original report: its line numbers
> are from before this work. Line savings are estimates unless the text says "measured".

Paths are relative to `crates/figurehead/src/`, and plugin paths omit `plugins/`. `cli/` means `crates/figurehead-cli/src/`.
"Measured" means that I counted or ran it. All other line numbers for savings are estimates.
I ran experiments only in a temporary copy. I did not change the repository.

## Defects that the copies cause (all reproduced with the CLI)

| Input | Result | Candidate |
|---|---|---|
| A first statement such as `日本語日本語` (gitgraph, xychart), `日本語タスク :2024-01-01, 3d` (gantt), `日本語 : x` (timeline), `日本語: 3: Me` (journey) | **Panic**, 5 plugins: a byte slice cuts a character | 1 |
| Flowchart `A["İİİİİİ<br>日本"]` | **Panic** at `flowchart/parser.rs:361`: it uses an offset from the lowercase copy on the original text | 4 |
| gitGraph with the line `commit to this` inside `accDescr { }` | The text becomes a real commit | 1 |
| A removed comment, frontmatter or directive before an error | Wrong line number, 9 of 9 cases | 1 |
| Timeline `see <broken> tag` | `<broken>` is removed as if it were `<br>` | 4 |
| Block `&amp;lt;` / `<BR>` | It decodes `&amp;lt;` twice, to `<`. It does not treat `<BR>` as a break. | 4 |
| State note with wide characters; flowchart subgraph title with wide characters | Text goes over the note border; title characters disappear | 4, 3 |
| `--color always`: quoted label, node without a label, `([Start])`, `style` after `;` on one line, `fill:orange` | No colour | 6 |
| `--skip-detection` with a frontmatter title | The title is lost | 2 |

---

## 1. One source-text module

**Result:** each parser gets clean lines with their original numbers, and no parser handles frontmatter itself.

**Current ritual**
- `core/preprocess.rs:51` already removes frontmatter, directives and comment lines. The orchestrator calls it for every type (`orchestrator.rs:252`), but gitgraph still parses the raw input (`:266`).
- 17 plugins also contain their own frontmatter scan, at 19 places. Gitgraph has three: `gitgraph/config.rs:112`, `gitgraph/syntax_parser.rs:485`, `gitgraph/detector.rs:86`. Other examples are `gantt/parser.rs:138`, `xychart/parser.rs:71`, `er/mod.rs:106`, `architecture/mod.rs:109`, `state/parser.rs:707` and `class/chumsky_parser.rs:149`. The scans in er and architecture are nearly identical.
- The best helper is private to another plugin: `pie/parser.rs:178 content_lines`. Pie and 6 others use it: packet, info, sankey, block, c4 and radar. Kanban and timeline each have their own `meaningful_lines` (`kanban/parser.rs:70`, `timeline/parser.rs:60`).
- Why they exist: the parsers are public, and direct callers pass raw text. `lib.rs::parse` and the WASM `render_flowchart` do this. Comments in er and architecture say so. So the module must also work without the orchestrator.
- 13 line-based parsers skip `accDescr { }` by hand. 12 use a flag, for example `pie/parser.rs:69`, `packet/parser.rs:64`, `block/parser.rs:96` and `gantt/parser.rs:115`. State uses a loop (`state/parser.rs:538`). Gitgraph does not skip the block.
- 7 plugins match a keyword prefix without regard to case. Five can panic: `gantt/parser.rs:707`, `xychart/parser.rs:172`, `journey/parser.rs:39`, `timeline/parser.rs:117` and `gitgraph/syntax_parser.rs:557`. Two are safe: `sequence/parser.rs:107` and `quadrant/parser.rs:255` (which has two functions).

**Interface** (`pub(crate)`)
```rust
pub(crate) struct SourceLine<'a> {
    pub number: usize,    // 1-based line in the original input
    pub text: &'a str,    // keeps its indentation
}
pub(crate) struct Source { /* preprocessed text */ }
impl Source {
    pub fn new(input: &str) -> Self;          // safe on raw or clean input
    pub fn text(&self) -> &str;               // for whole-text chumsky parsers
    pub fn lines(&self) -> impl Iterator<Item = SourceLine<'_>>;  // no blank lines
}
pub(crate) fn skip_accessibility<'a>(lines: impl Iterator<Item = SourceLine<'a>>)
    -> impl Iterator<Item = SourceLine<'a>>;  // opt-in
pub(crate) fn strip_prefix_ignore_case<'a>(line: &'a str, word: &str) -> Option<&'a str>;
```
It hides line endings, frontmatter, directives, comment lines, numbering and character boundaries. Mindmap also needs the blank lines inside markdown strings, so it uses `text()`.

**How it fixes the line numbers:** `preprocess` keeps a blank line for each removed line. For a directive, it keeps the newlines inside it. It also stops removing the blank lines at the start. This needs no line map and no new field. I tried this small change in four functions on the copy:
- All 9 wrong numbers became correct: pie (2 cases), packet, treemap, mindmap, gantt, xychart, quadrant and sankey.
- I compared 369 inputs, and the exit code, stdout and stderr were all identical. The inputs were the 23 samples, each also with frontmatter, with a directive, with a comment at the top, and with a comment after each line.
- 16 tests failed: 14 unit tests in `preprocess.rs`, `preprocess_api_exposes_metadata`, and the `preprocess` doc test. All of them check the text that `preprocess` returns. No other library or CLI test failed, and the idempotence test passed.
- Limit: er, architecture and requirement errors have no line number, so this change does not add one. Gitgraph does not use the cleaned text.

**What disappears:** 19 frontmatter scans, 2 copies of `meaningful_lines`, the import from pie, and up to 12 flags. An estimated 350 to 450 lines go, and about 80 are added. Each parser loses three or four steps.

**Keep these differences**
- `#` comments: timeline and requirement use them for whole lines. Journey cuts at any `#`. Other types do not have them.
- Inline `%%`: pie (and the users of `content_lines`), xychart and state respect `"`. Treemap also respects `'`. Gantt does not respect quotes. The line-based parsers for sequence, class, quadrant, mindmap, kanban, timeline and journey remove only whole-line comments. Keep inline rules in the plugins. The users of `content_lines` can share its rule.
- What can follow a keyword: gantt and timeline need whitespace. Xychart also allows `"` and `[`. Sequence allows `:`. Journey allows any character that is not alphanumeric. So the shared function matches only the prefix, and the plugin checks the next character.
- Sankey must not skip accessibility lines, because any line can be CSV data. Kanban and mindmap do not skip them today. Class, er, requirement, architecture and radar handle them in their grammar or by joining braces, so they can stay as they are.
- Gitgraph reads its settings from the raw input. It needs the raw input for `GitGraphConfig` and can use `Source` for its statements. The state parser reads a frontmatter `title:` when a caller uses it directly, so it must take the title from `preprocess`.
- For direct parser calls only: core needs `---` at column 0, but most plugins trim the line first. Kanban and timeline also accept `...` as the end. If the end is missing, core keeps the text, but `content_lines` drops the rest. Choose one rule and test it.
- A second `preprocess` call could treat a second `---` block as frontmatter. Add a test for this.

**API:** no signature changes. The text in the public `PreprocessResult::text` changes, so add it to the changelog.
**Size:** M. **First step:** add `strip_prefix_ignore_case`, use it in the 5 plugins that panic, and add one non-ASCII test for each. Next, make the `preprocess` change with the 9 line-number tests. Then move one plugin at a time, pie and packet first.
**Tests:** `preprocess_parity.rs`, the parity tests for each type, and `snapshots.rs`.
**Graph core:** independent, but useful before it.

## 2. One registry of diagram pipelines

**Result:** each type is defined in one place, and every type runs in the same way.

**Current ritual**
- `DiagramPipeline` (`core/pipeline.rs:15`) is already a deep interface with 18 real users. The 5 older types do not use it. The orchestrator gives them 11 optional fields (`orchestrator.rs:26-36`), three constructors, detector registration (`:144`), a match (`:262`) and 6 nearly identical `process_*` functions (`:294-555`). `flowchart_layout` is set up, but only `has_flowchart_plugins` reads it.
- Each header name is in `route_by_header` (`orchestrator.rs:562`) and in the plugin, as `KEYWORDS` or in its detector. The CLI has another list of the 23 types (`cli/cli.rs:404`). `default_pipelines` lists 18.
- All 18 `confidence` functions only check a header, in 235 lines (measured). Compare `er/mod.rs:33`, `c4/mod.rs:55` and `journey/mod.rs:30`. The router usually decides first.
- The rules differ. `GANTT` and `XYCHART` are detected, but `PIE`, `JOURNEY` and `MINDMAP` are not (tested). Timeline and kanban also ignore case.
- Six product call sites must call `register_default_detectors` after the constructor: `lib.rs:108`, `wasm.rs:129,154,190` and `cli/cli.rs:210,284`. Without this call, the 5 older types are not detected. The CLI builds an orchestrator and replaces it on each `convert`.
- `--skip-detection` calls `process_flowchart_with_database` with raw text (`cli/cli.rs:300`). This bypasses the title step.

**Interface**
```rust
pub trait DiagramPipeline: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str { "" }
    fn headers(&self) -> &'static [&'static str] { &[] }
    fn confidence(&self, input: &str) -> f64 { header_confidence(input, self.headers()) }
    fn process(&self, input: &str, config: &RenderConfig) -> Result<String>;
}
pub fn render_with_config(input: &str, config: RenderConfig) -> Result<String>;
impl Orchestrator {
    pub fn diagram_types(&self) -> impl Iterator<Item = &dyn DiagramPipeline>;
    pub fn process_as(&self, name: &str, input: &str) -> Result<String>; // includes the title
}
```
Routing reads `headers()`. The CLI `types` command reads `diagram_types()`. The existing `process_*` methods become short wrappers. They must not add a title, because they do not add one today. The orchestrator opens one span with a `diagram_type` field, so the 18 process spans in the plugins can go. Keep the parser and layout spans, because users filter on them.

**What disappears:** 11 fields, the per-type fields in three constructors, the match except gitgraph, the header table, the CLI list, most `confidence` functions, and the second setup call. An estimated 500 to 600 lines go, and about 150 are added. The non-test part of `orchestrator.rs` has 607 lines (measured).

**Keep these differences**
- Flowchart, gitgraph, sequence, class and state keep their detectors in `confidence`. Some of them also recognise input without a header.
- Flowchart and gitgraph headers ignore case. Gantt, xychart, kanban and timeline ignore case only in `confidence`. Do not make every header ignore case: a flowchart without a header that starts with `Block --> B` could become a block diagram. `requirement` returns 0.8, not 0.9. The router also removes a final `;` or `:`.
- Keep one explicit gitgraph branch for raw input and its own title. A trait method for one user is not worth it.
- Detectors are in a `HashMap`, so its order can decide a tie. A `Vec` gives a fixed order. I did not look for real input that ties.

**API:** new default methods and the private fields do not break normal callers. Keep the public constructors, `register_*`, `get_detectors` and `process_*`. Two behaviours change: `all_plugins` detects all types at once, and `register_default_detectors` is no longer needed. The test that expects `No flowchart parser available` (`orchestrator.rs`, unit tests) needs a decision. The WASM `render_flowchart*` functions are public and force flowchart parsing, so do not send them through detection. The web editor calls only `render_diagram_json`.
**Size:** M. **First step:** add a test that every CLI type and every header reaches the same name as today. Then add `headers()` to the 18 pipelines and compare it with the router table. Move the 5 older types one at a time.
**Tests:** orchestrator unit tests, `preprocess_parity.rs`, CLI tests, snapshots and a WASM build.
**Graph core:** independent. It is easier to do before the core, because flowchart, class and state then have one entry point each.

## 3. `Rect` and frame drawing on the canvas

**Result:** one rectangle type and one set of frame functions replace the repeated `x + w - 1` arithmetic.

**Current ritual**
- A search found 23 places in 13 renderers that draw a top-left corner from a set of box characters (measured). Two are not full frames: `flowchart/renderer.rs:214` redraws a title row, and `quadrant/renderer.rs:191` is a grid. The state note box (`state/renderer.rs`, `draw_note_box`) is one more. That makes about 22 frames in 12 plugins. Sequence has four, with edges stored as inclusive `x2`/`y2` values, so convert these to a `Rect` with care.
- Some are nearly identical: `journey/renderer.rs:186` and `:225`, `architecture/renderer.rs:62` and `:100`, `treemap/renderer.rs:121`, `class/renderer.rs:228`, `kanban/renderer.rs:79` and `state/renderer.rs:176`.
- Class, er and requirement also repeat the steps for a divider and for a cleared row (`class/renderer.rs:155-216`, `er/renderer.rs:106-148`, `requirement/renderer.rs:39-77`).
- There are four `Rect` types: structs in `c4/layout.rs:20` and `treemap/layout.rs:28`, and tuples in `class/renderer.rs:17` and `state/renderer.rs:92`. C4 and class both check whether a point is inside one.
- Only some copies check for a width below 2. The others calculate `w - 2` on a `usize`.
- `state/renderer.rs:52` has its own `BoxChars`, with the same glyphs as core.

**Interface** (`pub(crate)` at first)
```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect { pub x: usize, pub y: usize, pub w: usize, pub h: usize }
impl Rect {
    pub fn right(&self) -> usize;   // exclusive, as in c4
    pub fn bottom(&self) -> usize;  // exclusive
    pub fn contains_point(&self, x: usize, y: usize) -> bool;
}
impl AsciiCanvas {
    pub(crate) fn draw_frame(&mut self, r: Rect, chars: &BoxChars); // border only
    pub(crate) fn draw_divider(&mut self, r: Rect, y: usize, chars: &BoxChars);
    pub(crate) fn clear_inside(&mut self, r: Rect);
}
```
It hides the corner positions, the exclusive edges and the rule for small frames. Titles stay as a `draw_text` call on the border, and no title function is needed. This call also fixes the wide-character title in flowchart, whose two copies place text by character count (`flowchart/renderer.rs:148`, `:216`).

**What disappears:** about 20 frame drawings, three of the four `Rect` types, and the state `BoxChars`. An estimated 200 to 250 lines go, and about 50 are added.

**Keep these differences**
- `draw_frame` must not clear the inside. Groups, namespaces and subgraphs contain other drawings. Callers that hide edges also call `clear_inside`.
- The caller selects the characters. With `Compact`, `BoxChars::rectangle` gives ASCII, but state and sequence use Unicode. State must select `BoxChars::unicode()` or `ascii()` itself.
- Dashed frames pass their own `BoxChars` values. Do not include block shapes with different left and right sides, the quadrant grid, flowchart shapes, or the text blocks of c4 and mindmap.
- Keep the drawing order, because a later drawing covers an earlier one.

**API:** adding methods breaks nothing. Keep the fields of the public `Positioned*` and `Placed*` structs. `c4::layout` and `treemap::layout` are private modules. Before you replace their `Rect`, check that no public item exposes it.
**Size:** M, in small steps. **First step:** add `draw_frame` with tests for sizes 0, 1, 2 and 3. Then use it in journey, architecture and treemap, where the code is nearly the same.
**Tests:** snapshots, `unicode_width_rendering.rs` and `layout_invariants.rs`. Add ASCII and Compact snapshots for each renderer before you change it.
**Graph core:** before it. The core can use `Rect` for boxes and reserved cells. Do not move routes or positioned structs now.

## 4. Label text: breaks, entities and width

**Result:** one set of rules for label text replaces eight implementations of `<br>`.

**Current ritual**
- `<br>` has 8 implementations in 7 plugins: `sequence/parser.rs:213` and `:615`, `class/parser.rs:36`, `flowchart/parser.rs:354`, `mindmap/parser.rs:356`, `timeline/layout.rs:71`, `block/parser.rs:276` and `c4/parser.rs:290`. Four plugins accept only three lowercase forms.
- Entities have 3 decoders with different tables: `flowchart/parser.rs:390`, `sequence/parser.rs:174` and `block/parser.rs:273`.
- Cutting text to a display width has 4 versions: `gantt/renderer.rs:409`, `packet/renderer.rs:200`, `timeline/renderer.rs:120` and `treemap/renderer.rs:135`.
- `core::wrap_label` already measures display width, but `state/renderer.rs:28` is a copy that counts characters. State, class, c4, quadrant and xychart also use `chars().count()` as a width, for example at `class/layout.rs:312-323`, `c4/layout.rs:73-93` and `state/layout.rs:184`.

**Interface** (`core/text.rs`, `pub(crate)`)
```rust
/// Splits at <br>, <br/> and <br />, in any letter case. Never slices by a changed copy.
pub(crate) fn split_breaks(text: &str) -> impl Iterator<Item = &str>;
/// Decodes one time: #35; #x23; #quot; &#35; &quot;. Keeps unknown names.
pub(crate) fn decode_entities(text: &str) -> String;
/// The result, with `end`, is at most `max` columns wide.
pub(crate) fn truncate_to_width(text: &str, max: usize, end: &str) -> String;
```
Callers join the parts with a newline or a space. Other text uses the existing `wrap_label` and `UnicodeWidthStr`, with no new wrapper.

**What disappears:** 8 break rules become 1, 3 decoders become 1, 4 cutting functions become 1, and the state wrapper goes. An estimated 180 to 230 lines go, and about 90 are added.

**Keep these differences**
- Sequence messages, class notes, flowchart, mindmap and timeline use a new line. Sequence participants, block and c4 use a space. Decode after the split, so that an escaped `&lt;br&gt;` stays text.
- Sequence decodes only the `#...;` form today, so `&lt;` would also change there. Check Mermaid's behaviour first. Combine the two name tables. All three decoders change `nbsp` to a normal space, which keeps ASCII output. Keep that rule.
- Only flowchart and mindmap remove the Markdown markers, so leave that code there.
- Endings differ: `.` in timeline, `..` or `…` in treemap, a parameter in gantt and none in packet. Treemap also shortens its ending when the space is very small. Packet counts a control character as 1 column, but the others do not. Test these limits.
- Do not change the `chars().count()` calls that count characters, such as the one in the block scanner.

**API:** none if the functions are `pub(crate)`. Some output changes where it fixes a defect.
**Size:** S for breaks and entities, M with the width fixes. **First step:** add a test for the `İ` panic, then move the mindmap break scanner to core with that test. It uses `to_ascii_lowercase`, which keeps byte positions.
**Tests:** `unicode_width_rendering.rs`, the parity tests of the 7 plugins, and one wide-character test for each changed renderer.
**Graph core:** do breaks, entities and the state wrapper before it, because the core needs correct label sizes. Fix the width calculations in the old class and state routing only if users need the fix before the core replaces that code.

## 5. Remove the core API that the product does not use

**Result:** a new plugin implements `DiagramPipeline`, and no one has to learn unused traits.

**Evidence**
- `core/edge_routing.rs` (`EdgeRouter`, `EdgeChars`): no product code uses it. Flowchart and er have their own private `EdgeChars` (`flowchart/renderer.rs:1891`, `er/renderer.rs:14`).
- `core/error.rs` (`DiagramError`): only its own tests and `tests/error_tests.rs` use it.
- `core/diagram.rs` (`Diagram`): flowchart, gitgraph, sequence and state implement it, with 29 lines each. Only tests call its functions. Class does not implement it, and none of the 18 newer types do.
- `version`, `format`, `patterns` and `diagram_type`: I found only test callers. `can_parse` has no product caller except a forwarding call in `gitgraph/parser.rs:147`.
- `core/syntax.rs` (`SyntaxParser`, `SyntaxNode`): only gitgraph uses it. Its parser writes typed values into a string map (9 `with_attr` calls), and `gitgraph/parser.rs` parses them again. This is a seam with one adapter.
- `CLAUDE.md` says that each plugin must implement all core traits. 18 of the 23 types do not.

**Interface:** none to add. Update the rule in `CLAUDE.md` to ask for `DiagramPipeline`.

**What disappears:** the four files have 560 non-test lines, and the four `Diagram` implementations have 116 (both measured). Gitgraph needs a small private enum to replace `SyntaxNode`, so subtract an estimated 60 lines. The unused trait methods are more lines, which I did not count.

**Keep:** `Parser`, `Renderer`, `Database`, `Detector` and `LayoutAlgorithm`. The published prelude exports them, and the public examples use `Parser` and `Renderer`. They give little depth to the product, but removing them has a high cost for outside users.
**API:** this **breaks the published API**. Mark items as deprecated in a 0.4.x release. Remove them in 0.5.0. I do not know whether outside users need them. If trait methods are removed, outside implementations of those methods stop compiling.
**Size:** S to deprecate, M to remove. **First step:** update the plugin rule in `CLAUDE.md` and deprecate `EdgeRouter`, core `EdgeChars`, `DiagramError` and `Diagram`. Change the gitgraph `SyntaxNode` code in a separate step.
**Tests:** the gitgraph parity and coverage tests, doc tests and the WASM build. Remove tests that check only the removed API.
**Graph core:** independent. Deprecate `EdgeRouter` before the core, so that no one builds on it by mistake.

## 6. Return colour information with the drawing

**Result:** the CLI chooses terminal colours, and it no longer parses Mermaid again.

**Current ritual**
- Colour information reaches the CLI in three ways (`cli/cli.rs:293-345`): a flowchart database after `--skip-detection`, a second state parse on the raw text, or `extract_styles`, which scans the text for all other cases. Normal flowcharts use the text scan. With `--skip-detection`, styles come from the database, but `colorize_output` still scans the input for labels.
- Flowchart and state already store `StyleDefinition` values. `StyleInfo` reduces them to strings (`cli/colorizer.rs:49`, `:90`).
- `parse_color` in the CLI and `core::Color::to_rgb` are two colour tables. Core knows `orange`, but the CLI does not.
- `RenderConfig::color` has no product reader.
- The branch fixes `class A,B bad` and final semicolons in this second parser. Those fixes are correct, but they show the cost of two grammars.

**Interface**
```rust
pub struct Rendered { /* private: text, label styles */ }
impl Rendered {
    pub fn text(&self) -> &str;
    /// Calls `paint` for each styled label that it finds.
    pub fn paint(&self, paint: impl Fn(&str, &StyleDefinition) -> String) -> String;
}
// DiagramPipeline: the default returns process() with no styles.
fn process_styled(&self, input: &str, config: &RenderConfig) -> Result<Rendered>;
// Orchestrator:
pub fn process_styled(&self, input: &str) -> Result<Rendered>;
```
It hides parsing, class lookup and the search for labels. The private fields matter: at first, `paint` can use the current label search. Later, it can use the label cells from the graph core, and callers do not change.

**What disappears:** the style and label scanners, `StyleInfo`, two database walks in the CLI, the second state parse, and the three CLI paths. An estimated 250 to 300 lines go, and about 120 are added to the library. The non-test part of `colorizer.rs` has 499 lines (measured).

**Keep these differences and limits**
- ER has colour today by accident: `p[Person] {` with `style p fill:#f00` is coloured (tested), although the ER parser ignores style statements. Store ER styles before you delete the text scan. Check which other types also get colour by accident.
- Core converts named colours to RGB, but the CLI uses the colours of the terminal theme. Keep the CLI names, and use core RGB only for names such as `orange`.
- The CLI uses only `fill`, and it colours the label text. Keep this unless the owner wants other styles. A node with several classes uses the first one.
- Include the frontmatter title in `text()`, but never colour it. The current label search can colour a title that has the same text.
- Until label cells exist, matching labels can still colour the wrong text, and wrapped labels may have no colour.

**API:** this adds public API, so agree on the names before the release. Keep `process_flowchart_with_database` until 0.5.0. The CLI crate has no `lib.rs`, so `StyleInfo` is not a library API.
**Size:** M. **First step:** add CLI tests for the five missing-colour cases and for the ER case. Then return flowchart and state styles, and use them in the CLI. Delete the text scan only after ER works.
**Tests:** `colorizer.rs` unit tests, `state_colorizer.rs`, `visual_output.rs` and `pty_output.rs`.
**Graph core:** design it with the core, and implement it after the core has label cells. An earlier version is possible after candidate 2, but it keeps the label search.

---

## What the graph core replaces
- **It replaces** the routing and label placement in flowchart, er, class and state, and perhaps c4 and requirement. This includes `Dir` in `class/router.rs:19` and `er/renderer.rs:236`, the corner rules in class, er and requirement, and the obstacle checks in class, state and c4. `class/router.rs` (277 non-test lines) already routes on a grid with costs and blocked cells, so compare the new core with it.
- **It does not replace** candidates 1 to 5. Candidate 3 keeps only `Rect` and frames, so the core does not discard that work. The core provides the label cells that candidate 6 needs.
- **Wait for the core** before you share paths, sides, ports, corners, junctions, positioned nodes, edge labels, or edge glyphs (`LineChars` and the `EdgeChars` copies).
- Architecture stays outside the core. It can still use candidates 1 to 3.

## Rejected ideas
- **A shared line-based parser framework:** the grammars differ too much, so each plugin would need many options.
- **A shared error type with line numbers:** formats differ, and `preprocess` fixes the numbers without it.
- **One inline-comment function with options for all types:** quote rules differ by grammar.
- **One parser for `title`:** rules for `:`, quotes and letter case differ. Pie, packet and treemap have the same short function, but sharing it saves little.
- **One parser for `style` and `classDef`:** flowchart and state use them, but many types ignore them. `StyleDefinition::parse` already shares the value format.
- **A generic `Pipeline<Parser, Layout, Renderer>`:** most plugins need only three calls, so it adds type parameters but removes little.
- **A macro to register plugins:** the list of pipelines is already short.
- **One `Glyphs` type for all plugins:** chart, packet and sankey glyphs have different meanings.
- **A change to `CharacterSet::is_ascii()` so that it includes Compact:** this changes output. With Compact, class and er use ASCII, state and sequence use Unicode, and the flowchart sample mixes both. The owner must first choose the rule.
- **A builder for node boxes with sections:** class, er and requirement are similar, but `draw_divider` and `clear_inside` remove most of the repetition.
- **Shared limits for gantt and packet:** they protect different calculations, and the new checks belong in those plugins.
- **No clap enums for charset and diamond style:** they repeat the core enums, but they give command-line help without adding clap to the WASM-compatible library.
- **Warnings for all types now:** only flowchart fills the thread-local list that the WASM JSON returns. A shared type would have one real user.
- **A shared core for tests and layout, based on `layout_invariants.rs`:** its test must read the text output independently. If it used production `Rect` or label positions, it could miss their defects.

## Order
1. Candidate 1, first step: fix the five panics. Candidate 4, first step: fix the sixth panic.
2. Candidate 1: make `preprocess` keep line counts, then move the parsers in small groups.
3. Candidate 4: share breaks and entities, and fix the state wrapper.
4. Candidate 3: add `Rect` and frame drawing. Add the missing snapshots first.
5. Candidate 2: build the registry and move the 5 older types.
6. Candidate 5: deprecate the unused API at any time before the core.
7. Build the graph core, flowchart first.
8. Candidate 6: use the label cells from the core. If users need better colour sooner, do the version with the label search after step 5.
9. Candidate 5: remove the deprecated API in 0.5.0.

The panic fixes do not need the larger refactors. They can go in a small release now.

## Checks and limits
- On the unchanged copy, I ran the tests for both crates, and no test failed. I ran them again with the `preprocess` experiment, with the results in candidate 1. I did not implement any other candidate.
- The 369 comparisons used default rendering, not all character sets or colour modes. They do not prove that every input is safe.
- I did not build for WASM or check Mermaid's own source. My descriptions of grammar differences come from this repository's code and comments.

## What I did not read
- I did not read any very large file in full. This includes the flowchart, state, class and c4 renderers, all the layout files for graph types, and the flowchart chumsky parser. I read the parts for frames, labels, corners and parsing, and searched the rest.
- I read only small parts of `flowchart/ordering.rs`, `class/router.rs`, the sequence layout and renderer, the gitgraph layout and renderer, and the chart layouts and renderers. I did not read most plugin databases, `gantt/date.rs`, or the non-statement parts of many parsers.
- I read `core/types.rs` only in part. For `core/edge_routing.rs` I read the start and searched for users. For `core/logging.rs` I read only the diff and function list.
- In the CLI, I did not read the end of `cli.rs`, or `main.rs`. I read `log_stream.rs` in full, but only the first 120 lines of `layout_invariants.rs`. I only searched most of the other tests.
- I did not review the README, WASM or sample documentation changes. For the web-editor server change, I only searched for its use of figurehead and for the WASM calls in the web page.
