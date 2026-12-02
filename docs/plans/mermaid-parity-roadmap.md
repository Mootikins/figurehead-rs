# Mermaid Parity Roadmap

> Historical. This file shows the state on 2026-07-31. Figurehead now has many
> of these features. Do not use this list as current work.

Generated 2026-07-31 from an 8-agent audit of figurehead vs the vendored
mermaid.js source (`mermaid/packages/mermaid/src/docs/syntax` + grammars).

Legend: importance H/M/L; effort S=hours, M=~a day, L=days, XL=week+.

## Part 1: Gaps in existing plugins


### flowchart (36 gaps)

Supported today: graph/flowchart header with TB/TD/LR/RL/BT directions; all four layout orientations rendered; Basic node shapes: rectangle A[x], rounded A(x), diamond A{x}, circle A((x)), subroutine A[[x]], hexagon A{{x}}, cylinder A[(x)], lean-right/parallelogram A[/x/], trapezoid A[/x\], asymmetric A>x]; Edge types parsed and rendered: --> --- -.- -.-> ==> === ~~~ (invisible renders as spacing), --o and --x parsed (see gap: heads not distinct); Edge labels via A-->|label|B and A--|label|--> normalization; labels drawn along edges; Chained edges A-->B-->C split into pairwise edges; Semicolon-separated statements and header+statements on one line (graph LR; A-->B); %% comments on their own line (incl. %%{init:...}%% directives, ignored gracefully); Subgraphs with QUOTED titles: parsed, membership tracked, rendered as double-line box with title; multiple subgraphs per diagram; classDef name style / class ids name / A:::class / style id ... / linkStyle 0,1 ... all parsed into StyleDefinition (fill, stroke, color, stroke-width, stroke-dasharray) and stored in database; Node fill color rendered as ANSI color in CLI when color output enabled; Unicode text in labels and unicode node ids; Whitespace variations: A-->B, A --> B, tabs; Graceful degradation: unknown statements are skipped with warnings instead of aborting (fatal only if zero valid statements); YAML frontmatter block tolerated without fatal error (content ignored); Node text redefinition (last label wins) via edge references; shape info


#### [high/M] Quoted node/edge labels for special characters

```
id1["This is the (text) in the box"]  /  A -->|"quoted"| B
```

Hard parse error: label_parser in chumsky_parser.rs excludes '"' and the bracket chars, so any quoted string fails and the whole statement (often the whole diagram) errors. This is one of the most common mermaid idioms (needed for parentheses, brackets, commas in labels). Fix in label_suffix/label_parser with a quoted-string alternative.


#### [high/S] Stadium shape

```
id1([This is the text])
```

Hard parse error: '([' not in shape table; jison STADIUMSTART/STADIUMEND. Very common for start/end terminals. Add '([' ... '])' alternative + NodeShape::Stadium rendering (rounded ends).


#### [high/M] Ampersand multi-node edges

```
a --> b & c --> d  /  A & B --> C & D
```

Hard parse error ('no valid statements found'). Requires node-list support in edge_parser plus cartesian expansion in apply_statement, and split_chained_edges in parser.rs must not break these lines.


#### [high/M] Mid-link text labels

```
A-- This is the text ---B  /  A-- text -->B  /  A-. text .-> B  /  A== text ==>B
```

Hard parse error. Jison handles these via START_LINK/edgeText states. figurehead only supports |pipe| labels. Docs use this form heavily. Needs new connector-with-text handling in extract_statements/normalize_inline_labels or proper chumsky support.


#### [high/M] Extended-length links (rank stretching)

```
B ---->|No| E[End]  /  A -----> B  /  -..-  /  ====>
```

Statement silently dropped (edge disappears from output). CONNECTORS table only matches exact 3-4 char forms; test suite even asserts 'A ----> B' is invalid. Should at minimum parse extra dashes/dots/equals as the base edge type; honoring the rank-span hint in layout is optional extra.


#### [high/M] Bidirectional and left-headed arrows

```
A <--> B  /  B o--o C  /  C x--x D  /  A <-- B
```

Hard parse error. Jison lexer accepts [xo<] prefix heads on all link types. Needs new EdgeType variants (or head-pair fields on EdgeData) plus arrowheads at both ends in renderer.


#### [high/M] Node IDs with leading digits, dashes, dots and other NODE_STRING chars

```
1a[One] --> b  /  my-node[Test] --> other  /  a.b --> c
```

Hard parse error: parser uses chumsky text::ident() (identifier rules). Mermaid NODE_STRING allows digits-first, '-', '.', '/', '*', '!', etc. Kebab-case ids are extremely common in real diagrams. Needs custom id lexer careful about connector ambiguity (dashes).


#### [high/M] Unquoted subgraph titles (and multi-word titles) via full pipeline

```
subgraph one\n  a1-->a2\nend
```

Hard parse error in real pipeline: extract_statements (parser.rs) joins subgraph lines with spaces; the greedy title label_parser then swallows the whole body so the subgraph never parses (unit tests pass only because they feed raw newline-preserving input to parse_statement). The docs' canonical subgraph example fails. Also: quoted titles get truncated in narrow boxes ('My Gro').


#### [high/L] @{ shape: ... } node metadata + 30 expanded shapes (v11.3.0+)

```
A@{ shape: manual-file, label: "File Handling" }  /  A@{ shape: cyl }
```

Statement silently dropped: node keeps default rect shape and loses its label. Requires parsing the YAML-ish inline map and mapping ~45 shape names/aliases to existing or approximate ASCII drawings (many can alias to rect/rounded/cylinder/etc.). Growing rapidly in real-world usage.


#### [high/S] <br> line breaks in labels

```
A[Line1<br>Line2]
```

Parses, but renders '<br>' literally inside the box. Very common in legacy mermaid. Convert <br>, <br/>, <br /> to newline before wrap_label in layout size calc + renderer.


#### [medium/S] Bare node statement (id only)

```
flowchart LR\n    id1
```

Skipped with warning; a diagram consisting only of bare nodes hard-errors ('no valid statements'). Node still appears if referenced by an edge. Jison vertex rule allows plain idString. Add ident-only alternative to node_parser (mind 'end'/keyword conflicts).


#### [medium/S] Double circle shape

```
id1(((This is the text)))
```

Hard parse error. Add '(((' shape alternative; can render like circle with doubled border chars.


#### [medium/S] Parallelogram-alt and trapezoid-alt shapes

```
A[\Go shopping\]  /  B[\Go shopping/]
```

MIS-PARSED (worse than skip): matches the plain rectangle branch, rendering a rect whose label includes the backslashes. Jison: INVTRAPSTART -> inv_trapezoid ([\...\]) and lean_left ([\.../]). Add '[\' alternatives before '[' in shape table.


#### [medium/S] Subgraph with explicit id

```
subgraph ide1 [one]
```

Hard parse error (title parser excludes '['). Should parse id + bracketed display title; id is also needed for edges-to-subgraphs.


#### [medium/M] direction statement inside subgraphs

```
subgraph TOP\n  direction TB\n  i1-->f1\nend
```

The direction line makes the entire subgraph fail to parse — all member nodes vanish from output. Minimum fix: parse and ignore (S). Honoring per-subgraph layout direction is a larger layout change (L).


#### [medium/L] Edges to/from subgraph ids

```
one --> two  (where one/two are subgraphs)
```

Mis-rendered: creates brand-new plain nodes named 'one'/'two' instead of connecting the subgraph boxes; combined with the unquoted-title bug the member nodes disappear entirely. Needs subgraph-aware edge resolution in layout/renderer.


#### [medium/L] Nested subgraphs rendered as nested boxes

```
subgraph outer\n subgraph inner\n A-->B\n end\nend
```

Parser AST supports nesting and flattens membership (parser.rs comment: 'not supported visually yet'); via the CLI pipeline unquoted nested subgraphs currently fail entirely. Layout/renderer must compute hierarchical bounds.


#### [medium/S] classDef default special class

```
classDef default fill:#f9f,stroke:#333
```

Parses as an ordinary class named 'default' but is never applied to unclassed nodes. resolve_node_style in database.rs needs a default-class fallback.


#### [medium/M] Full style rendering beyond fill (stroke, color, stroke-width, stroke-dasharray)

```
style id2 stroke:#f66,color:#fff,stroke-dasharray: 5 5
```

Parsed but not rendered: StyleDefinition captures these but figurehead-cli/src/colorizer.rs only maps fill -> ANSI color on node text. stroke could color borders, color could color text, dasharray could use dotted box chars. Partial graceful-ignore acceptable.


#### [medium/M] Edge IDs and edge metadata

```
A e1@--> B\ne1@{ animate: true }  /  e1@{ curve: linear }
```

Hard parse error on 'A e1@--> B' (kills the edge). Minimum parity: parse LINK_ID prefix and @{...} edge property statements, storing the id; animate/curve are graceful-ignore candidates in ASCII.


#### [low/S] classDef with multiple class names

```
classDef firstClass,secondClass font-size:12pt
```

Mis-parsed: only 'firstClass' is defined and the style string is corrupted (',secondClass ...' treated as style). Change classdef_parser to accept an id list.


#### [low/S] linkStyle default

```
linkStyle default stroke:red
```

Statement dropped with warning (index list requires digits). Should apply style to all edges.


#### [low/M] linkStyle rendered on edges (edge colors)

```
linkStyle 0 stroke:#ff3,stroke-width:4px
```

Parsed but not rendered: apply_edge_style stores the style on EdgeData but neither renderer nor colorizer uses it. Could color edge glyphs via ANSI or use dashed chars for dasharray.


#### [low/S] linkStyle interpolate / curve config

```
linkStyle 0 interpolate basis  /  config: flowchart: curve: stepBefore
```

Statement dropped with warning. Curves are meaningless in ASCII — graceful-ignore candidate; just parse and discard.


#### [low/S] click interaction statements

```
click A callback "Tooltip"  /  click B href "https://..." _blank  /  click C call callback()
```

Skipped with warning (non-fatal). Interactivity makes no sense in ASCII — graceful-ignore candidate; parity means parsing all clickStatement grammar forms cleanly without warnings.


#### [low/S] Accessibility title/description

```
accTitle: Big Decisions\naccDescr: Flow chart of decisions\naccDescr { multiline }
```

Skipped with warning. Graceful-ignore candidate (or emit as a comment header line above the diagram).


#### [low/M] YAML frontmatter title/config honored

```
---\ntitle: Node\nconfig:\n  flowchart:\n    htmlLabels: false\n---
```

Currently tolerated but every frontmatter line generates a skipped-statement warning and title is not displayed. Rendering the title above the diagram is cheap; config keys (curve, defaultRenderer, markdownAutoWrap, width) are mostly graceful-ignore in ASCII.


#### [low/M] Markdown strings

```
a("`The **cat** in the hat`") -- "`Bold **edge label**`" --> b
```

Hard parse error (quote handling). Minimum parity: parse backtick strings, strip ** and * markers, honor embedded newlines. Bold/italic styling itself is a graceful-ignore candidate in ASCII.


#### [low/S] HTML entity codes in labels

```
A["A #quot;quote#quot;"]  /  B["#9829;"]
```

Not decoded; worse, an unquoted '#35;' label is split at ';' by the statement splitter, breaking the statement. Decode #NNN; and named entities after quoted-label support lands.


#### [low/S] FontAwesome icons in labels

```
B["fa:fa-twitter for peace"]  /  E(fak:fa-custom-icon)
```

Graceful-ignore candidate: cannot render icons in ASCII. Once quoted labels work these parse as plain text; parity is stripping or leaving the fa:/fab:/fak: tokens without error.


#### [low/S] Ellipse shape

```
id1(-This is an ellipse-)
```

MIS-PARSED as rounded rect with literal dashes in the label ('-ellipse-'). Jison '(-' ... '-)' rule. Rarely used; add shape alternative or at least strip the dashes.


#### [low/S] Distinct circle/cross arrowheads for --o / --x

```
A --o B  /  A --x B
```

Parsed but not rendered distinctly: EdgeChars::for_type in renderer.rs gives OpenArrow/CrossArrow the same heads as a normal arrow. Use 'o'/'x' (or ○/✕) as terminal glyphs.


#### [low/S] Vertex with properties (undocumented)

```
A[|borders:no|text]
```

Hard parse error. Jison VERTEX_WITH_PROPS_START rule. Obscure; parse and ignore the props, keep the text — graceful-ignore candidate.


#### [low/S] flowchart-elk header and legacy direction tokens

```
flowchart-elk TD  /  graph >  /  graph v  /  graph BR
```

'flowchart-elk' is not recognized as a header (line becomes a skipped statement); single-char directions (<, >, ^, v) and BR from the jison dir state are unsupported. Accept and map to existing Directions (elk renderer choice itself is graceful-ignore).


#### [low/S] Icon/image special shapes (v11.3.0+)

```
A@{ icon: "fa:user", form: "square", pos: "t" }  /  A@{ img: "https://...", w: 60 }
```

Currently dropped (same @{...} gap). Graceful-ignore candidate: once @{} parsing exists, render as a labeled box; icons/images cannot be shown in ASCII.


#### [low/S] Statement-order independence for class/style targets

```
class A red  (before A is defined)  /  style Z fill:#f00 (Z not yet defined)
```

apply_class/apply_node_style in database.rs silently no-op when the node does not exist yet; mermaid's styleStatement creates the vertex (yy.addVertex). Defer application or auto-create the node.


### sequence (33 gaps)

Supported today: sequenceDiagram header line (case-insensitive, skipped); participant declaration: participant Alice; actor declaration: actor Alice (parsed, but rendered identically to participant - type distinction discarded); alias syntax: participant A as Alice / actor A as Alice; implicit participant creation from message endpoints, order preserved, duplicates deduped; solid arrow ->> (line+filled head); dotted arrow -->> ; solid open line -> (no head); dotted open line --> (no head); async arrows -) and --); message label text after colon; label-width-aware participant spacing (unicode-width); ASCII and Unicode box/lifeline/arrow rendering (participant header boxes, vertical lifelines, directional arrowheads)


#### [high/L] Notes (Note left of / right of / over A[,B]: text)

```
Note over Alice,John: A typical interaction
```

Not parsed at all; lines silently dropped. Extremely common in real diagrams. Needs parser support, database item type, and ASCII note-box rendering beside/spanning lifelines (spanning-note layout is the hard part).


#### [high/L] loop block

```
loop Every minute
  John-->Alice: Great!
end
```

Database already has BlockKind::Loop and SequenceItem::BlockStart/BlockEnd scaffolding, but parser never emits them and renderer/layout ignore them. First block type should build the shared labeled-frame rendering infra (nested frames, extra canvas margin); subsequent block types become S each.


#### [high/M] alt / else block

```
alt is sick
  Bob->>Alice: Not so good
else is well
  Bob->>Alice: Fresh like a daisy
end
```

Not parsed. Needs section-divider rendering (dashed separator with else label) on top of the loop frame infra.


#### [high/M] Activations: +/- arrow suffix and activate/deactivate statements

```
Alice->>+John: Hello
John-->>-Alice: Great!
activate John
deactivate John
```

Not parsed. A message like 'Alice->>+John: Hi' currently parses with '+John' as the participant id, creating a bogus participant - actively wrong output, not just missing. Rendering needs activation bars (stacked) on lifelines.


#### [high/S] Comments (%%)

```
%% this is a comment
Alice->>John: Hello
```

No explicit handling. Most comment lines are dropped by the unknown-line fallthrough, but a comment containing an arrow (e.g. '%% Alice->>Bob: old') is parsed as a real message with from='%% Alice' - a correctness bug. Strip %% lines before matching.


#### [high/M] Self-messages (A to A)

```
John->>John: Fight against hypochondria
```

Parsed but renders degenerately (from_x == to_x collapses the line; label overwrites lifeline). Mermaid draws a self-loop. Layout/renderer in layout.rs/renderer.rs need a loop-back arrow shape and extra vertical space.


#### [high/S] opt block

```
opt Extra response
  Bob->>Alice: Thanks for asking
end
```

Trivial once loop frame infra exists (same frame, different label).


#### [medium/S] Cross arrows -x and --x

```
Alice-xCarl: We are too many
```

Inconsistency: detector.rs lists -x/--x as sequence signals but parser.rs cannot parse them, so detected input renders with those lines dropped. Add ArrowHead::Cross and 'x'/'✗' rendering.


#### [medium/S] autonumber (incl. start/step numbers and 'autonumber off')

```
autonumber
autonumber 10 10
autonumber off
```

Not parsed. Rendering is easy in ASCII: prefix message labels with sequence numbers.


#### [medium/M] par / and blocks (and par_over)

```
par Alice to Bob
  Alice->>Bob: Hello!
and Alice to John
  Alice->>John: Hello!
end
```

Not parsed. Same frame+divider mechanism as alt/else. par_over is a rarer variant (overlapping) - acceptable to render like par.


#### [medium/S] break block

```
break when the booking process fails
  API-->Consumer: show failure
end
```

Not parsed. Reuses frame infra.


#### [medium/S] critical / option blocks

```
critical Establish connection
  Service-->DB: connect
option Network timeout
  Service-->Service: Log error
end
```

Not parsed. Reuses frame + divider infra (option divider like else).


#### [medium/M] rect background highlighting

```
rect rgb(191, 223, 255)
  Alice->>John: Hello
end
```

Not parsed. In ASCII, render as an unlabeled frame; color could map to the existing colorizer module (project has ANSI color support). Must at least parse rgb()/rgba() args without error since nesting is common.


#### [medium/M] box participant grouping

```
box Purple Alice & John
  participant A
  participant J
end
box transparent Aqua
  participant B
end
```

Not parsed. Renders as a box around participant headers. Note color-word parsing quirks (first word may be a color; 'transparent' prefix).


#### [medium/L] create / destroy participant lifecycle

```
create participant Carl
Alice->>Carl: Hi Carl!
create actor D as Donald
destroy Carl
Alice-xCarl: We are too many
```

Not parsed ('create participant X' happens to hit the participant branch via prefix scan? No - 'create participant' doesn't start with 'participant ', so line is dropped, then message auto-creates the actor at top). Rendering needs mid-diagram lifeline start (box at message row) and X termination.


#### [medium/S] Bidirectional arrows <<->> and <<-->>

```
Alice<<->>John: Hi (v11.0.0+)
```

Not parsed. Worse: '<<->>' contains '->>' so parse_message_line splits it, producing from='Alice<<' - corrupt participant. Add ArrowHead::Bidirectional with heads at both ends.


#### [medium/S] title statement (and legacy 'title:' form)

```
title Animal Sounds
title: Animal Sounds
```

Not parsed. Render centered above the diagram.


#### [medium/M] Line breaks in labels (<br/>)

```
Alice->John: Hello John,<br/>how are you?
participant Alice as Alice<br/>Johnson
```

Currently rendered literally as the text '<br/>'. Needs multi-line label support in layout (row height per message) and renderer.


#### [low/S] Semicolon as statement separator

```
sequenceDiagram;Alice->>Bob: Hi#59; there;Bob-->>Alice: Yo
```

Mermaid lexer treats ';' as NEWLINE. figurehead only splits on \n, so semicolon-joined statements parse as one garbage line.


#### [low/S] Entity code escapes (#9829;, #59;, HTML names)

```
A->>B: I #9829; you!
```

Rendered literally. Decode base-10 numeric and named HTML entities in labels.


#### [medium/S] Actor stick-figure distinction (actor vs participant)

```
actor Alice
participant Bob
```

Parsed but not rendered: parser.rs treats 'actor' identically to 'participant' and Participant struct has no kind field, so the distinction is lost. Store the kind; ASCII could render a small stick figure or label decoration over the box.


#### [low/M] Participant shape/type config @{ "type": ... } (boundary, control, entity, database, collections, queue) with inline alias

```
participant Alice@{ "type": "database" }
participant API@{ "type": "boundary", "alias": "Public API" } as External Name
```

Not parsed - '@{...}' becomes part of the participant id, corrupting message matching. Minimum parity: parse and strip config, honor 'alias' field and external-as precedence. Distinct ASCII glyphs per type can come later.


#### [medium/L] Syntax error reporting / strict parsing

```
Alice->>: (mermaid: parse error with line info; figurehead: silently dropped)
```

Parser silently skips any unrecognized line, so broken diagrams render partial output with no diagnostics. Project guidelines mandate chumsky with line/column errors; the current parser is hand-rolled string matching. A chumsky rewrite is the natural vehicle for most gaps above.


#### [low/S] Keyword case-insensitivity

```
SequenceDiagram
Participant Alice
Loop every minute
```

Mermaid's lexer is fully case-insensitive; figurehead only lowercases the 'sequencediagram' check - 'Participant Alice' is dropped.


#### [low/S] Actor menus: link / links statements

```
link Alice: Dashboard @ https://dashboard.contoso.com/alice
links John: {"Dashboard": "https://d.contoso.com/john"}
```

Graceful-ignore candidate (popup menus are meaningless in ASCII), but must parse without corrupting output; today a 'link' line containing '->' could false-match as a message.


#### [low/S] properties / details statements (undocumented, in jison grammar)

```
properties Alice: {"class":"internal"}
details Alice: some text
```

Graceful-ignore candidate; parse-and-discard for parity.


#### [low/S] accTitle / accDescr accessibility statements (single-line and multiline)

```
accTitle: My diagram
accDescr: description
accDescr {
  multiline
}
```

Graceful-ignore candidate in ASCII; parse-and-discard (multiline form spans lines, so line-dropping alone leaves '}' garbage).


#### [low/S] wrap/nowrap message prefix and wrap config

```
Alice->>Bob:wrap:This is a long message
A->>B:nowrap: text
```

Currently the literal 'wrap:' text ends up in the rendered label. Minimum: strip the prefix; full support means label word-wrapping in layout.


#### [low/M] Central connection arrows () (vendored-fork extension)

```
Alice->>()John: Hello
Alice()->>John: How are you?
John()->>()Alice: Great!
```

Present in the vendored jison (CENTRAL_CONNECTION) and docs but appears to be a fork extension over upstream mermaid. Parse-and-degrade to normal arrow is acceptable minimum; currently '()' corrupts the participant id.


#### [low/M] Half-arrow variants (-|\, -|/, -\\, -//, reverse and dotted forms - 16 total; vendored-fork extension)

```
Alice-|\Bob: top half arrowhead
Alice--//Bob: dotted bottom stick
```

In the vendored jison lexer but not upstream mermaid. ASCII can approximate with single-sided head glyphs; minimum parity is parsing them to a normal arrow instead of dropping/corrupting the line.


#### [low/M] %%{init}%% directives and YAML frontmatter (title, sequence config)

```
---
title: Order flow
config:
  sequence:
    mirrorActors: true
---
sequenceDiagram
```

Pipeline-level concern (nothing in figurehead strips frontmatter/directives for sequence). Minimum: strip without error; honoring title is cheap alongside the title statement.


#### [low/M] mirrorActors and sequence config parameters (margins, showSequenceNumbers, etc.)

```
mermaid.initialize({ sequence: { mirrorActors: true, showSequenceNumbers: true } })
```

Site-config rather than diagram syntax; mirrorActors (repeat participant boxes at bottom) is the only one that meaningfully translates to ASCII. Graceful-ignore candidate for font/margin params.


#### [low/S] CSS styling classes (actor, messageLine0/1, note, loopLine, ...)

```
.actor { fill: #ececff; }
```

Graceful-ignore candidate: SVG-only theming with no in-diagram syntax; nothing to parse. Listed for completeness only.


### class (25 gaps)

Supported today: classDiagram header keyword (plus lowercase 'classdiagram' variant); class Name declaration (simple identifier names: [A-Za-z_][A-Za-z0-9_]*); class Name { ... } curly-brace member body; Implicit class creation from relationship statements (get_or_create); Attributes with visibility prefixes + - # ~; Methods with () and visibility prefixes; Member classifiers: * abstract, $ static (on methods and attributes); Return type via '): type' colon form (note: this is NOT mermaid's actual syntax, see gap on space-form return types); Attribute type via 'name: type' colon form (mermaid treats member text verbatim, so this is compatible); 8 relationship operators in canonical forward direction: <|-- , *-- , o-- , --> , -- , ..> , ..|> , ..; Relationship label via ': text'; ASCII rendering: 3-compartment class boxes (name/attributes/methods) with Unicode borders; Distinct arrowheads per relation kind (◁ inheritance/realization, ◆ composition, ◇ aggregation, ▷ association/dependency) and dashed vs solid line chars; Grid layout (max 3 classes per row) with straight horizontal/vertical edges; Relationship labels rendered above horizontal edges; Empty class body 'class X { }'; Detection via classDiagram keyword or class-specific relationship operators


#### [high/S] Member definition via colon statement (memberStatement)

```
Animal : +int age
Animal: +isMammal()
```

Parse error today. This is the syntax used in the flagship doc example and is extremely common. Grammar: 'className LABEL' -> yy.addMember. Fix: add a statement alternative 'ident : member-text', reuse existing member parser, attach via get_or_create_class.


#### [high/M] Reversed-direction relationship operators

```
classA --|> classB
classC --* classD
classE --o classF
classG <-- classH
classK <.. classL
classM <|.. classN
```

Parse error today (e.g. '--|>' matches '--' as Link then chokes on '|>'). Mermaid grammar composes relations as [relationType] lineType [relationType], so any head can appear on either end. Requires reworking RelationshipKind from 8 fixed enums into {from_head, to_head, line_style} and updating renderer arrowhead placement for the direction.


#### [low/S] Two-way / N:M relations

```
Animal <|--|> Zebra
A <--> B
```

Parse error today. Falls out nearly for free once the relation model above is refactored to heads-on-both-ends; renderer must draw arrowheads at both ends.


#### [high/M] Cardinality / multiplicity on relations

```
Customer "1" --> "*" Ticket
Student "1" --> "1..*" Course : enrolls
```

Parse error today (quoted strings not handled in relationship parser). Database fields from_cardinality/to_cardinality already exist but are never set and never rendered. Needs parser support for optional STR on each side of the arrow plus renderer placement near line endpoints.


#### [high/S] Generic types with tilde syntax

```
class Square~Shape~ {
  List~int~ position
  getPoints() List~int~
}
Square : +getDistanceMatrix() List~List~int~~
```

Class-name generics ('class Square~Shape~') are a hard parse error. Inside member bodies the tildes happen to pass through as literal name text, but mermaid renders ~T~ as <T>. Fix: accept optional ~...~ after class names (stripped from the id per mermaid semantics) and translate ~...~ to <...> when formatting members, including nested generics.


#### [medium/S] Class labels

```
class Animal["Animal with a label"]
```

Parse error today. Grammar: CLASS className SQS STR SQE. Store display label separate from id; renderer shows label, relationships reference id.


#### [medium/S] Backtick-quoted class names

```
class `Animal Class!`
`Animal Class!` --> `Car Class`
```

Parse error today. BQUOTE_STR in grammar (classLiteralName). Allows spaces/special chars in names; must work in both class statements and relationship endpoints.


#### [medium/S] Extended class-name character set (dots, dashes, digits, unicode)

```
namespaceA.ClassB --> Class-C
foo.bar.Baz : +method()
```

chumsky ident() only accepts ASCII [A-Za-z_][A-Za-z0-9_]*. Mermaid className allows dotted paths, dashes, leading digits and a large unicode range. Names like 'Order-Item' or 'a.b.C' fail to parse.


#### [high/M] Annotations <<Interface>> / <<Abstract>> etc.

```
class Shape {
  <<interface>>
  draw()
}
class Shape2
<<enumeration>> Shape2
class Shape3 <<service>>
```

Three syntaxes: inside body, standalone line, inline after class name. Standalone and inline forms are parse errors; the in-body form silently mis-parses as a literal attribute named '<<interface>>'. Database Class.annotation field and layout PositionedClass.annotation already exist but the parser never sets them and the renderer never draws them (should render centered above/below the class name).


#### [medium/M] Notes

```
note "This is a general note"
note for MyClass "can fly<br>can swim"
```

Parse error today. Needs parser support (NOTE / NOTE_FOR + string, including <br> line splitting), a note entity in the database, and layout/renderer support for free-standing and class-attached note boxes.


#### [high/S] Comments (%%)

```
classDiagram
%% this is a comment
class Shape
```

Parse error today: the class parser uses whitespace_required()/optional_whitespace() instead of the comment-aware whitespace_or_comment() helpers that already exist in core/chumsky_utils.rs and are used by other plugins. One-line fix per call site.


#### [medium/L] direction statement

```
classDiagram
  direction RL
```

Parse error today, and the layout is a fixed 3-per-row grid with no direction concept. Parsing-and-ignoring is S; honoring TB/BT/LR/RL in the grid/edge layout is the L part. Recommend parse+ignore first, layout support later.


#### [medium/L] namespace grouping

```
namespace BaseShapes {
  class Triangle
  class Rectangle {
    double width
  }
}
```

Parse error today. Needs nested statement parsing, namespace membership in the database, and layout/renderer work to draw an enclosing labeled frame around member classes.


#### [high/S] Method parameters dropped in output

```
+deposit(amount)  %% renders as +deposit()
```

Parsed but not rendered: chumsky_parser.rs:171 captures parens content as _args and discards it; layout.rs format_member always emits 'name()'. Silent data loss on nearly every real diagram with methods. Fix: keep args string in ParsedMember/Member and include in format_member.


#### [high/S] Mermaid-style return types (space-separated)

```
+deposit(amount) bool
+getPoints() List~int~
```

Mermaid's documented form is ') returnType' with a space; figurehead only accepts a nonstandard '): type'. Worse than ignored: the trailing ' bool' currently parses as a phantom *attribute* named 'bool' on the class, corrupting output. Fix the member parser to take optional trailing text after ')' as the return type.


#### [medium/S] Duplicate class statements should merge

```
class Animal
Animal <|-- Dog
class Animal { +age }
```

parser.rs Statement::Class path calls database.add_class() unconditionally, producing duplicate boxes when a class is declared more than once (or declared after being auto-created by a relationship). Mermaid merges into one class. Use get_or_create + merge members.


#### [low/M] Lollipop interfaces

```
bar ()-- foo
Class01 --() bar
```

Parse error today. LOLLIPOP relation type in grammar; renders as a circle-on-a-stick attached to the class. ASCII could use ○ as the head. Uncommon in real usage.


#### [low/S] Interaction: click / callback / link / href with tooltips and targets

```
click Shape2 href "https://github.com" "tooltip" _blank
callback Shape "cbFn" "tooltip"
link Shape "https://github.com"
click C call cbFn(arg)
```

Parse error today. Meaningless in ASCII output - graceful-ignore candidate: parse the full clickStatement family (CALLBACK/LINK/CLICK/HREF/CALLBACK_NAME/CALLBACK_ARGS/LINK_TARGET) and discard.


#### [low/S] style statement (per-node inline styles)

```
style Animal fill:#f9f,stroke:#333,stroke-width:4px
```

Parse error today. Graceful-ignore candidate for ASCII, though the repo has a colorizer module (used by flowchart) that could map fill/stroke to terminal colors later; parse-and-ignore is S, colorizer integration M.


#### [low/M] classDef / cssClass / ::: shorthand

```
classDef pink fill:#f96
class Animal:::pink
cssClass "nodeId1,nodeId2" pink
classDef default fill:#f9f
```

All three attachment forms are parse errors today (STYLE_SEPARATOR ':::' also breaks class statements that use it, e.g. 'class Animal:::someclass { ... }'). Minimum parity is parse-and-ignore (S); optional terminal-color mapping via the existing colorizer module is the M. Includes 'default' class semantics.


#### [low/S] Accessibility title/description

```
accTitle: My diagram
accDescr: Description
accDescr {
  multiline
}
```

Parse error today. Graceful-ignore candidate: no visual meaning in ASCII; parse and discard (or emit as a caption).


#### [medium/M] YAML frontmatter (title, config incl. hideEmptyMembersBox)

```
---
title: Animal example
config:
  class:
    hideEmptyMembersBox: true
---
classDiagram
```

No frontmatter stripping exists anywhere in the pipeline (grep of src/ finds nothing), so any doc-style example with a title block fails for every diagram type. Best fixed once at orchestrator level, not per-plugin. Title could render as a heading line. Note: figurehead already hides empty member compartments unconditionally, which is mermaid's hideEmptyMembersBox=true behavior.


#### [low/S] %%{init}%% directives

```
%%{init: {'theme':'dark'}}%%
classDiagram
```

Parse error today (also blocked by the general %% comment gap). Graceful-ignore candidate: strip/ignore directive blocks. Themes have no ASCII meaning.


#### [low/S] classDiagram-v2 header

```
classDiagram-v2
  class Animal
```

Parse error: keyword matcher stops at 'classDiagram' and chokes on '-v2'. Mermaid treats it identically to classDiagram. One-line parser fix; detector should also recognize it.


#### [medium/S] Relationship labels on vertical edges not rendered

```
A --> B : label   %% when A and B land in different grid rows
```

Parsed but not rendered: renderer.rs draw_relationship_label only draws labels when from_y == to_y (horizontal); vertically-routed relationships silently lose their labels.


### state (23 gaps)

Supported today: stateDiagram / stateDiagram-v2 header line (case-insensitive, skipped); Simple transition: A --> B (implicit state creation, deduplication); Transition with label: A --> B : label (label rendered next to edge); Start/end pseudo-state [*] (source=start, target=end; rendered as (●)/(○) or (*)/(o) in ASCII mode); State declaration with description: state "description" as id; Full-line %% comments (which also accidentally swallows %%{init}%% single-line directives harmlessly); Unicode and ASCII character-set rendering of state boxes, split (fan-out) and merge (fan-in) edges; Detection heuristics for headerless input containing [*] / state / -->


#### [high/S] Colon description statement

```
s2 : This is a state description
```

One of the three documented ways to name a state; extremely common. Currently the line fails to parse and is silently dropped (parser.rs Err(_) => continue), so the description is lost and the state may never be created. File: crates/figurehead/src/plugins/state/parser.rs


#### [high/S] Standalone state declaration

```
stateId
state Configuring
```

Grammar rules idStatement and COMPOSIT_STATE (bare `state Foo` with no braces/description). Both forms are silently dropped today; a state declared this way but never used in a transition disappears entirely.


#### [high/XL] Composite / nested states

```
state First {
    [*] --> second
    second --> [*]
}
state "desc" as Named {
    a --> b
}
```

Cornerstone of real state diagrams; supports arbitrary nesting. Verified behavior today: the `state X {` and `}` lines are dropped and inner statements are flattened to top level, and each nested [*] collapses into the single global start/end terminal - actively wrong output, not just missing. Needs recursive parsing (chumsky recursive()), hierarchy in StateDatabase, container-box layout, and nested [*] scoping. Biggest single work item.


#### [high/L] direction statement (TB/BT/RL/LR, incl. inside composites)

```
direction LR
```

Layout is hardcoded TB (layout.rs direction() returns "TB"). Parsing the statement is trivial; implementing LR/RL/BT rank layout + edge routing in the ASCII layout engine is the real work. LR is very common in real diagrams. Statement is currently silently dropped (harmless parse-wise, wrong render).


#### [high/M] Back-edge / cycle / self-loop rendering

```
Still --> Moving
Moving --> Still
A --> A
```

Not a syntax gap but a parity gap: renderer.rs draw_single_edge() returns early when from_y >= to_y, so upward transitions and self-loops parse fine but are silently omitted from output (verified: `Done --> First` drew nothing). Cycles are the essence of state machines - the first example in the mermaid docs (Still <-> Moving) renders incorrectly. Parsed but not rendered.


#### [medium/S] ::: classDef application on states in transitions

```
[*] --> Still:::notMoving
Crash:::badBadEvent --> [*]
```

Grammar STYLE_SEPARATOR. Verified corruption today: `First --> Done:::red` parses with edge label "::red" rendered onto the canvas. Minimum fix: parse and strip (graceful ignore); ideally feed the repo's colorizer module (used for flowchart styles) for terminal color output.


#### [medium/M] classDef statement

```
classDef badBadEvent fill:#f00,color:white,font-weight:bold
classDef default fill:white
```

Silently dropped today (harmless). S to parse-and-ignore; M to wire fill/color into the existing colorizer module for terminal colors like the flowchart plugin does. Includes the `classDef default` special form.


#### [medium/S] class statement (apply classDef to states)

```
class Moving, Crash movement
```

Comma-separated multi-state application. Silently dropped today. Parse and either ignore gracefully or route to colorizer alongside classDef.


#### [medium/L] Notes (block, inline, floating)

```
note right of State1
    Important information!
end note
note left of State2 : inline note
note "floating" as N1
```

Commonly used. Verified corruption today: note body lines containing `-->` are parsed as real transitions, creating phantom states (e.g. `watch --> out` inside a note produced two boxes). Multi-line block capture needs the line-based parse loop to become block-aware. Rendering as a bracketed text box beside the state requires layout support for side-attachments.


#### [medium/M] <<choice>> state modifier

```
state if_state <<choice>>
```

Silently dropped; if_state then appears as a plain rectangle via implicit creation from transitions (wrong shape, but connectivity survives). Needs a diamond-ish shape (NodeShape::Diamond exists in core) and label suppression.


#### [medium/M] <<fork>> / <<join>> state modifiers (and [[fork]]/[[join]]/[[choice]] alt syntax)

```
state fork_state <<fork>>
state join_state <<join>>
```

Same silent-drop-then-implicit-rectangle behavior as choice. Render as a horizontal/vertical bar (e.g. ════). The undocumented [[fork]]/[[join]]/[[choice]] variants exist in the jison lexer and should be accepted too.


#### [medium/S] Trailing %% comments on statement lines

```
Moving --> Still %% another comment
```

Documented in stateDiagram.md. Today the trailing comment makes the whole line unparseable, so the entire transition is silently lost (or, with a `: label`, the comment text is swallowed into the label). Strip trailing %%... before statement parsing.


#### [medium/S] YAML frontmatter title

```
---
title: Simple sample
---
stateDiagram-v2
```

First doc example uses it. No frontmatter handling anywhere in the crate; the lines happen to be silently skipped so nothing breaks, but the title is never rendered and detection confidence relies on later lines. Should be handled pipeline-wide, then optionally rendered as a heading.


#### [low/L] Concurrency divider --

```
state Active {
    [*] --> NumLockOff
    --
    [*] --> CapsLockOff
}
```

Only meaningful inside composite states (grammar: <struct> CONCURRENT), so blocked on the composite-states item; effort shown is incremental on top of it. Currently silently dropped.


#### [low/S] Broader state-ID charset and case-insensitive keywords

```
state.one --> state.two
STATE "desc" AS s1
```

Mermaid ID lexer is [^:\n\s\-\{]+ (dots, punctuation, etc.) and all keywords are case-insensitive (%options case-insensitive). Figurehead identifiers are alphanumeric+underscore only and keywords are exact lowercase (`state`, `as`).


#### [low/S] accTitle / accDescr (single-line and multiline)

```
accTitle: Accessible title
accDescr: Accessible description
accDescr {
  multiline
}
```

Graceful-ignore candidate for ASCII. Single-line forms are already accidentally skipped; the multiline `accDescr { }` block is a hazard - body lines containing `-->` would become phantom transitions, same bug class as notes. At minimum consume the block.


#### [low/S] click interactions

```
click State1 "https://example.com" "tooltip"
click State1 href "https://example.com"
```

Graceful-ignore candidate - no meaningful ASCII equivalent. Currently silently skipped (accidental parity); make the ignore explicit so future strict-error mode doesn't break.


#### [low/S] style statement

```
style yourStateId fill:#f9f,stroke:#333
```

Newer per-state style form in the jison grammar (styleStatement, comma-separated IDs). Graceful-ignore candidate or colorizer input. Currently silently dropped.


#### [low/S] hide empty description

```
hide empty description
```

PlantUML-compat directive in grammar (HIDE_EMPTY). Graceful-ignore candidate; only becomes meaningful once composite-state description bars exist. Currently silently dropped.


#### [low/S] scale directive

```
scale 350 width
```

Graceful-ignore candidate - pixel scaling is meaningless in ASCII. Currently silently dropped.


#### [low/S] # comments

```
# this is also skipped by mermaid's lexer
```

Undocumented: the jison lexer skips #-to-EOL in INITIAL/struct states. Figurehead would silently drop the line anyway, so behavior matches by accident; one-line fix to make it intentional.


#### [low/S] %%{init}%% config directives

```
%%{init: {'theme': 'dark'}}%%
```

Graceful-ignore candidate. Single-line directives are already swallowed by the %% comment skip; multi-line directive blocks would leak body lines into the statement parser. Config itself (theme/looks) is irrelevant to ASCII.


#### [medium/M] Strict parse errors instead of silent line-skipping

```
totally not valid syntax !!!
```

Cross-cutting: parser.rs drops every unparseable line (Err(_) => continue), which is why most gaps above fail silently or corrupt output instead of erroring. Mermaid reports parse errors with location. Once the statements above are implemented, unknown lines should produce a diagnostic (the crate's flowchart plugin and thiserror infrastructure already support this). Also note: zero state-diagram integration tests exist under crates/figurehead/tests/ - add coverage alongside.


### gitgraph (19 gaps)

Supported today: gitGraph header keyword (bare form, case-insensitive; 'gitGraph:' colon variant tolerated silently); commit with auto-generated id (c1, c2, ...); commit id: "custom" (parsed and rendered as the commit label); branch <name> (creates branch and implicitly checks it out; quoted names accepted via trim_matches); checkout <name> and switch <name> for existing branches; merge <branch> in bare form only (creates merge commit node with edges from both parents); parent edges between successive commits on the same branch; %% comment lines and unknown lines ignored without error (accidental graceful-ignore); BottomUp/reversed layout machinery exists in layout.rs (though unreachable from real mermaid syntax, see orientation gap)


#### [high/XL] Branch lanes / fork-join topology rendering

```
gitGraph
  commit
  branch develop
  commit
  checkout main
  merge develop
```

The defining visual of a gitgraph. Layout (crates/figurehead/src/plugins/gitgraph/layout.rs) places ALL commits in one single lane via topological sort; branches never fork visually, merges never join, branch lines are not drawn. Mermaid renders each branch as its own row (LR) or column (TB) with connecting curves. Requires the layout to track branch membership (currently discarded: branch/commit association lives only inside syntax_parser.rs locals) and route lane-change edges. This is the roadmap centerpiece; several gaps below depend on it.


#### [high/S] merge with attributes (id:/tag:/type:) — currently breaks, not just ignored

```
merge develop id: "customID" tag: "customTag" type: REVERSE
```

CONFIRMED BUG: syntax_parser.rs line 170 takes everything after 'merge' as the branch name ('develop id: "customID"...'), branch lookup fails, and the entire merge is silently dropped — no merge commit, no edges. Grammar (gitGraph.langium Merge rule) allows id/tag/type in any order, repeated tags. Fix: split branch name from attribute tail, reuse parse_commit_attributes.


#### [high/S] Orientation suffix LR: / TB: / BT: after gitGraph

```
gitGraph TB:
  commit
  commit
```

CONFIRMED: parser.rs parses parts[1] as Direction but 'LR:'/'TB:'/'BT:' fail FromStr due to trailing colon — direction silently stays TopDown. Also mermaid's DEFAULT is LR while GitGraphDatabase::new() defaults to TopDown, so even plain 'gitGraph' renders in the wrong orientation. Note mermaid gitgraph accepts only LR|TB|BT (no TD/RL, which figurehead would wrongly accept). Fix: strip colon, restrict token set, flip default.


#### [high/S] commit type: NORMAL | REVERSE | HIGHLIGHT — parsed but not rendered

```
commit id: "Reverse" type: REVERSE
```

syntax_parser.rs captures commit_type into SyntaxMetadata, but parser.rs discards metadata (line 68: 'metadata: _metadata') and renderer.rs draws the same '*'/'○' glyph for every commit. ASCII mapping is easy: e.g. 'x'/'⊗' for REVERSE, '#'/'■' for HIGHLIGHT, '@'/'◉' for merge commits. Needs metadata plumbed through NodeData or a richer gitgraph node type.


#### [high/M] commit tag: "..." — parsed but not rendered

```
commit id: "Normal" tag: "v1.0.0"
```

Tag captured into metadata then dropped by parser.rs. Mermaid renders tags as labeled boxes next to the commit. ASCII rendering needs layout width accounting for tag text (e.g. '[v1.0.0]' beside the commit label). Also only the FIRST tag is captured — grammar allows repeated 'tag:' (tags+=STRING).


#### [high/S] Spurious branch pseudo-node rendered as a commit

```
gitGraph
  commit id: "A"
  branch develop
  commit id: "B"
```

CONFIRMED: syntax_parser.rs pushes SyntaxNode::Node{id: "branch_develop"} for each branch statement, and parser.rs converts it into a circle node, so the output shows a fake commit '○ develop' inline in the commit lane. Mermaid renders branch names as lane labels, never as commits. Short-term fix: stop emitting the node (or filter on metadata type=branch); proper fix arrives with branch-lane rendering.


#### [medium/M] cherry-pick statement (with id:/parent:/tag: attributes)

```
cherry-pick id: "MERGE" parent: "B"
```

CONFIRMED: silently ignored — no commit created. Grammar rule CherryPicking takes id (required semantically), optional parent (mandatory when picking a merge commit) and tags. Mermaid creates a new commit on the current branch tagged 'cherry-pick:<sourceId>' plus validation (source must exist, must be on a different branch, current branch non-empty). Parse + emit a normal commit with a synthetic tag is an M; full validation semantics included.


#### [medium/S] Distinct merge-commit glyph

```
merge develop
```

Merge commits get metadata commit_type=MERGE in syntax_parser.rs but render identically to normal commits. Mermaid uses a filled double circle. ASCII: '◉' / '@'. Depends on the same metadata plumbing as commit type.


#### [medium/M] branch order: attribute — currently corrupts branch name

```
branch test1 order: 3
```

CONFIRMED BUG: branch becomes literally named 'test1 order: 3' (checkout test1 then fails silently). Grammar: 'branch' name ('order:' INT)?. Parsing the attribute off is an S; honoring ordering (branch lane sort: main first, then unordered by appearance, then ordered by value — plus mainBranchOrder config) depends on branch-lane layout, making it M overall.


#### [medium/M] YAML frontmatter config: gitGraph options (mainBranchName, showBranches, showCommitLabel, mainBranchOrder, parallelCommits)

```
---
config:
  gitGraph:
    mainBranchName: 'MetroLine1'
    showBranches: false
---
gitGraph
  commit
```

Frontmatter lines are currently skipped by accident (no keyword match), so no crash, but no option takes effect. mainBranchName is the most-used option (many real diagrams rename main to master/trunk). showBranches/showCommitLabel are simple render toggles once branch rendering exists. parallelCommits changes column assignment (layout work). rotateCommitLabel is meaningless in ASCII — graceful-ignore candidate. Needs a small YAML-frontmatter reader shared across plugins.


#### [medium/S] YAML frontmatter title

```
---
title: Example Git diagram
---
gitGraph
  commit
```

Grammar includes TitleAndAccessibilities. Currently silently dropped. ASCII rendering: centered title line above the diagram. Common in real-world diagrams.


#### [medium/M] Mermaid error-semantics parity (checkout unknown branch, merge unknown/self branch, duplicate branch, cherry-pick validations)

```
gitGraph
  commit
  checkout doesNotExist
```

Mermaid throws descriptive errors (gitGraphAst.ts); figurehead silently no-ops: checkout of unknown branch keeps current branch, merge of unknown branch vanishes, 'branch main' silently re-checks-out instead of erroring, merging a branch into itself is accepted. Silent wrong output is worse than an error for users porting diagrams. Route through thiserror types per project guidelines.


#### [low/S] commit msg attribute / bare message string

```
commit msg: "fix bug"  (grammar also allows: commit "fix bug")
```

Grammar: 'msg:'? message=STRING. Currently ignored without error. Mermaid stores msg but barely uses it visually (commit label shows the id), so parse-and-store suffices for parity. Graceful-ignore already happens accidentally; explicit parse recommended so msg text can't collide with substring-based id:/tag: scanning.


#### [low/S] Multiple tags per commit/merge

```
commit tag: "v1.0" tag: "rc1"
```

Grammar uses tags+=STRING (repeatable). Substring find('tag:') captures only the first occurrence. Fold into a proper chumsky attribute parser (see structural note on last row).


#### [low/M] %%{init}%% directives (theme, gitGraph config via directive)

```
%%{init: {'gitGraph': {'mainBranchName': 'trunk'}}}%%
gitGraph
  commit
```

Older but still widespread config mechanism. Currently ignored without error (accidental graceful-ignore, acceptable minimum). Honoring at least gitGraph.* keys would share machinery with the frontmatter-config gap.


#### [low/S] accTitle / accDescr accessibility statements

```
accTitle: My access title
accDescr: Description text
```

Part of TitleAndAccessibilities in the grammar. No visual output in mermaid either — graceful-ignore candidate; currently already ignored without error. Explicit recognition avoids future false keyword collisions.


#### [low/L] Themes and themeVariables (git0-7, gitInv0-7, gitBranchLabel0-7, commitLabelColor/Background/FontSize, tagLabel*)

```
---
config:
  theme: 'forest'
  themeVariables:
    git0: '#ff0000'
---
gitGraph
  commit
```

Graceful-ignore candidate for pure ASCII. The codebase already has a colorizer module (used by flowchart) — mapping git0-7 to ANSI colors per branch lane would be a natural follow-on AFTER branch-lane layout exists, hence L if implemented; S to just parse-and-ignore.


#### [medium/M] Deterministic commit ordering / temporal placement

```
gitGraph
  commit id: "A"
  branch develop
  commit id: "B"
```

CONFIRMED: rendered output shows commits in reverse order (A at bottom in a top-down layout) because topological_sort uses queue.pop() with alphabetical tie-breaks instead of statement/insertion order. Mermaid places commits strictly by declaration sequence (seq counter in gitGraphAst.ts). Replace graph-sort with recorded insertion order; prerequisite for correct lane layout.


#### [medium/M] Structural: replace ad-hoc substring parser with chumsky

```
commit id: "has tag: inside" tag: "v1"
```

Not a mermaid feature per se, but the root cause of several bugs above: syntax_parser.rs uses find("id:")/find("tag:") substring scans, so attribute-like text inside quoted strings misparses, and merge/branch attribute handling breaks. Project CLAUDE.md mandates chumsky for all parsing; flowchart already has this pattern. Doing this first makes the S-rated attribute gaps (merge attrs, order:, multi-tag, msg) near-free.


### cross-cutting (8 gaps)

Supported today: CRLF (\r\n) line endings: verified working for flowchart, sequence, class, state (chumsky whitespace sets include \r in core/chumsky_utils.rs and class chumsky_parser none_of("\n\r"); gitgraph/sequence/state line parsers trim() each line); Leading indentation / markdown-fence whitespace: verified working (all detectors trim() input; line-based parsers trim per line; flowchart chumsky grammar accepts leading whitespace); %% comments in flowchart (plugins/flowchart/whitespace.rs and core/chumsky_utils.rs mermaid_comment) and state (plugins/state/parser.rs:140 skips lines starting with %%); Lenient unknown-line skipping in flowchart (warns and continues), sequence, state, and gitgraph parsers, which accidentally tolerates (but drops) frontmatter/init/title/acc lines without crashing


#### [high/M] Central preprocessing stage (mermaid preprocessDiagram equivalent) before detection/parsing

```
---
title: My Chart
---
%%{init: {"theme":"dark"}}%%
flowchart TD
  %% comment
  A --> B
```

mermaid/packages/mermaid/src/preprocess.ts runs cleanupText (CRLF + HTML attr quotes) -> extractFrontMatter -> detectInit/removeDirectives -> cleanupComments BEFORE detection. Figurehead's Orchestrator (crates/figurehead/src/plugins/orchestrator.rs) feeds raw input straight to detectors and parsers. A single shared preprocess module is the root fix for the frontmatter/directive/comment gaps below and would fix detection-confidence degradation (e.g. an init line before 'sequenceDiagram' drops sequence detection from 1.0 to 0.6).


#### [high/M] YAML frontmatter blocks (title, config, displayMode)

```
---
title: Animal example
config:
  theme: dark
---
classDiagram
  class Animal
```

Not extracted anywhere (no 'frontmatter' hits in crates/figurehead/src). Verified: flowchart skips '---' and 'title:' lines with warnings and drops the title; class diagram HARD-FAILS with 'Error: Parse errors: [EmptyErr(())]'; state/sequence/gitgraph silently drop it. Frontmatter '---' also matches FlowchartDetector's connector patterns, risking misdetection for inputs without strong keywords.


#### [medium/M] %%{init: ...}%% directives

```
%%{init: {"theme": "forest", "flowchart": {"curve": "linear"}}}%%
graph TD
  A --> B
```

No detectInit/removeDirectives equivalent (mermaid: src/utils.ts + preprocess.ts). Verified: flowchart/state/sequence/gitgraph tolerate the line but ignore all config; class HARD-FAILS with parse error. Stripping the directive is S; actually applying config (theme/look settings) into RenderConfig is L and mostly N/A for ASCII, so strip-and-ignore is the pragmatic first step.


#### [high/S] %% comment stripping for all plugins (mermaid cleanupComments)

```
sequenceDiagram
  %% Alice->>Bob: old msg
  Alice->>Bob: Hi
```

Only flowchart and state handle %% comments. Verified failures: class diagram HARD-FAILS on any %% comment line ('Error: Parse errors: [EmptyErr(())]', crates/figurehead/src/plugins/class/chumsky_parser.rs has no comment rule); sequence parser (plugins/sequence/parser.rs) parses comment CONTENT - '%% Alice->>Bob: old msg' rendered a bogus participant '%% Alice' and a phantom 'old msg' message. mermaid strips comment lines in diagram-api/comments.js before parsing; a shared pre-parse strip fixes all five plugins at once.


#### [medium/M] Diagram title rendering (frontmatter title: and legacy 'title' statement)

```
---
title: Order Flow
---
flowchart TD
  A --> B
```

No plugin stores or renders a diagram title; verified 'title My Title' (flowchart) is skipped with a warning and 'title My Seq' (sequence) is silently dropped. mermaid passes preprocess title metadata to the renderer. For ASCII output this means emitting a centered title line above the canvas; needs a title field in DiagramMetadata plumbed through Database/Renderer traits (crates/figurehead/src/core/).


#### [low/S] Accessibility statements accTitle / accDescr (incl. multiline accDescr { })

```
flowchart TD
  accTitle: Big Decisions
  accDescr: Flow chart of decisions
  A --> B
```

Zero hits for accTitle/accDescr in crates/figurehead/src. Verified: flowchart skips with warnings; class HARD-FAILS with parse error. Accessibility metadata has no ASCII rendering use, so minimum viable fix is tolerating/stripping these statements in all parsers (S); storing them for future SVG output is optional.


#### [low/S] 'info' diagram type

```
info showInfo
```

Verified: 'figurehead convert' on 'info' exits 1 with 'No suitable detector found'. mermaid registers info as a real diagram (mermaid/packages/mermaid/src/diagrams/info/) that renders the version string. Trivial plugin: detector matches /^\s*info/ and renderer prints figurehead version.


#### [low/S] HTML attribute quote normalization in cleanupText

```
flowchart TD
  A["<b class=\"x\">bold</b>"] --> B
```

mermaid's cleanupText rewrites double-quoted HTML attributes to single quotes because its parsers choke on them (preprocess.ts:11-16). Figurehead renders labels as plain text so this mostly matters for parity when stripping/normalizing HTML-ish labels; include in the shared preprocessing module if built. CRLF normalization from the same function is already effectively handled by figurehead's parsers.


## Part 2: Missing diagram types


### pie (keyword `pie`, value=high, feasibility=high, effort=S)

**Core syntax:** `pie [showData]` header; optional `title <text>`; then data lines `"label" : <positive number, <=2 decimals>`. Slices ordered as written. %% comments. That is the entire grammar.


**ASCII layout sketch:** Skip a true circle; render a legend-style horizontal bar chart: one row per slice with label, proportional block bar (█████), percentage, and raw value if showData. Optionally offer a block-character circle later, but bars are more readable in a terminal.


**Notes:** Trivial parser (3 statement forms). Only design decision is bar-vs-circle rendering. Smallest possible plugin — well under gitgraph's 1430 lines. High real-world usage.


### mindmap (keyword `mindmap`, value=high, feasibility=high, effort=M)

**Core syntax:** Indentation-defined tree (not a token grammar): each line is a node; deeper indent = child, with fuzzy-indent rule (if a node's indent matches no open level, attach to nearest shallower parent). Node forms: bare text, `id[square]`, `id(rounded)`, `id((circle))`, `id))bang((`, `id)cloud(`, `id{{hexagon}}`, markdown strings `id["`...`"]`. Decorator lines under a node: `::icon(fa fa-book)`, `:::class1 class2`. Single root required.


**ASCII layout sketch:** Sideways tree, root at left: root box, children fanned right connected by `├──`/`└──`/`─` branch lines, or half-split (children alternating left/right of a centered root) to mimic mermaid. Shapes map to border styles: [ ] square corners, ( ) rounded, (( )) double border. Icons/classes: ignore or append `[icon]` text.


**Notes:** Parser is line/indent-based — simpler than chumsky token grammars; the fuzzy indent-compensation algorithm is the one subtle bit. Layout is a standard tidy-tree; a left-to-right tree is easy, a true radial/bilateral one is more work. Very popular diagram type.


### xychart (keyword `xychart`, value=high, feasibility=high, effort=M)

**Core syntax:** Header `xychart` or `xychart-beta`, optional `horizontal|vertical`. Statements: `title <text|"quoted">`; `x-axis [title] min --> max` (numeric) or `x-axis [title] [cat1, "cat 2", ...]` (categorical); `y-axis title [min --> max]`; `bar [n, n, ...]`; `line [n, n, ...]` (any signed decimals, repeatable for multiple datasets). All axes optional; ranges auto-derived from data. Detector regex: /^\s*xychart(-beta)?/.


**ASCII layout sketch:** Title centered on top. Vertical mode: right-aligned y tick labels + `|` axis on left, plot area of bar columns built from block glyphs (full/half blocks or `#`), line datasets overlaid as `*`/`o` point markers with optional connecting dots, category labels (truncated) under x axis. Horizontal mode is even easier: one row per category, `label | ████████ 8200`. Multiple datasets get distinct fill chars plus a legend line.


**Notes:** Best value/effort ratio of the eight: hugely common chart type, trivial grammar (jison rules: chartConfig/title/x-axis/y-axis/plotData), classic ASCII rendering. Main design work is value->row/column scaling and overlaying line on bar. Recommend doing first.


### er (entityRelationshipDiagram) (keyword `erDiagram`, value=high, feasibility=high, effort=L)

**Core syntax:** Statements: (1) entity decl `NAME` (unicode; quoted if spaces; optional alias `id[Alias]`; optional `:::class1,class2`); (2) relationship `E1 <card><line><card> E2 : label` where card ∈ {|o, ||, }o, }|} left / {o|, ||, o{, |{} right, line ∈ {-- identifying, .. non-identifying}, plus word aliases (`one or more`, `zero or many`, `1+`, `only one`, `to`, `optionally to`, ...); (3) attribute block `NAME { type name [PK|FK|UK[,PK...]] ["comment"] }` (name may start with *, types allow () []); (4) `direction TB|BT|LR|RL`; (5) `style id[,id2] props`, `classDef name props`, `class id className`. First-entity-only statements legal.


**ASCII layout sketch:** Reuse class-diagram machinery: entities as boxes with a name header and attribute rows (key/type/name/comment columns). Edges routed between boxes with crow's-foot ends approximated in ASCII: e.g. `||--o{` drawn as a line with `1` and `0..N` end labels, or literal glyph endcaps like `|{`/`o|` at the box edge; dashed line via `- - -` for non-identifying. Grid layers per direction TB/LR.


**Notes:** Highest-value new type. Biggest cost is the cardinality token zoo (symbolic + word aliases) and edge routing with end markers; box rendering can crib heavily from the existing class plugin. Style/classDef can be ignored or reuse the colorizer.


### gantt (keyword `gantt`, value=high, feasibility=high, effort=XL)

**Core syntax:** Header stmts: `title t`, `dateFormat fmt` (dayjs tokens), `axisFormat fmt`, `tickInterval N(day|week|...)`, `excludes <dates|weekday|weekends>`, `weekend friday|saturday`, `weekday monday`, `todayMarker`, `%% comments`. `section name` groups rows. Task line: `Name : [tags,] [id,] [start,] end` where tags ∈ {active,done,crit,milestone,vert} (must come first), start ∈ {date-per-dateFormat | after id [id2...]}, end ∈ {date | duration (30d,20h,1w,2m) | until id}; 1-3 metadata items with defaulting rules (start defaults to previous task's end).


**ASCII layout sketch:** Classic terminal gantt: left column of task names (grouped under section headers), right side a time-scaled char grid with an axis ruler on top (dates at tick columns). Bars as `[========]`, done `[≡≡≡]` or dim, crit marked `!`/color, active distinct fill, milestones as `◆`, vert markers as a full-height `│` column. 1 row per task; N chars per tick unit.


**Notes:** Parser itself is medium, but semantics are the cost: dateFormat parsing (needs chrono + a dayjs-token translator), duration arithmetic, `after`/`until` dependency resolution, and excludes/weekend day-skipping which changes bar lengths. Recommend v1 scoping: default YYYY-MM-DD + durations + after/until, ignore excludes/axisFormat/tickInterval; that drops it to L.


### packet (keyword `packet`, value=medium, feasibility=high, effort=S)

**Core syntax:** `packet` (detector also accepts `packet-beta`); optional `title text` line; field lines: `start-end: "Label"` (bit range), `start: "Label"` (single bit), `+count: "Label"` (auto-start after previous field, v11.7+); `%%` comments. Fields must tile bits contiguously.


**ASCII layout sketch:** RFC 791 style — the one diagram that is *native* to ASCII: 32-bit rows, top ruler `0 1 2 ... 31` (bit numbers), fields as `+-+-+` boxed cells spanning their bit width with centered labels, fields wrapping across row boundaries exactly like the mermaid renderer. Terminal width fits 32 bits at 2 chars/bit.


**Notes:** Trivial grammar (langium-based upstream, 3 field forms). ASCII output is arguably *better* than the SVG for its audience (RFC-style diagrams in comments/docs). Niche audience but perfect product fit; cheapest win after pie.


### timeline (keyword `timeline`, value=medium, feasibility=high, effort=M)

**Core syntax:** `timeline`; optional `title text`; optional `section text` group headers; data lines `{period} : {event} [: {event}]...` where a line starting with `:` continues the previous period with more events. Period/event are free text; `<br>` forces wraps. Order = left-to-right chronology; events stack top-to-bottom per period.


**ASCII layout sketch:** Horizontal band: section names spanning their periods on a top row, then a `──●──●──` axis with a small box per period below/on it, and each period's events as stacked boxes hanging beneath its column. Wrap text to a fixed column width; page wraps to a second band if terminal is narrow (or just grow wide and let it scroll).


**Notes:** Parsing is trivial (4 line forms); effort is in column layout + text wrapping + section spans. Moderately used (roadmaps, history slides).


### user-journey (journey) (keyword `journey`, value=medium, feasibility=medium, effort=M)

**Core syntax:** `journey`; optional `title text`; `section name` groups; task lines `Task name: <score 1-5>: Actor1[, Actor2...]` (score and actor list optional in practice but canonical form has both). That's the whole grammar.


**ASCII layout sketch:** Horizontal task sequence: section names spanning column groups; one column per task with wrapped task name; a 5-row score lane where each task plots a marker at its score height (emoji faces become `:)` `:|` `:(` or the digit), optionally connected by a line to show the mood curve; actor initials/legend row beneath each column.


**Notes:** Grammar is pie-tier trivial; medium feasibility only because mermaid's charm (colored faces, actor circles) degrades in ASCII — a score curve over columns still communicates well. Usage is moderate (UX docs).


### quadrant-chart (keyword `quadrantChart`, value=medium, feasibility=high, effort=M)

**Core syntax:** `quadrantChart`; `title t`; `x-axis LeftText [--> RightText]`; `y-axis BottomText [--> TopText]`; `quadrant-1..quadrant-4 text` (1=TR, 2=TL, 3=BL, 4=BR); points `Name[:::class]: [x, y]` with x,y ∈ [0,1], optionally trailing style props `radius: N, color: #hex, stroke-color: #hex, stroke-width: Npx`; `classDef name props`.


**ASCII layout sketch:** Fixed char-grid plot (e.g. 61x21) with `┼` center cross and outer border; quadrant labels in the four corners (or centered when no points); points as `●` at scaled (x, 1-y) with name printed adjacent (nudge to avoid collisions); x-axis texts below left/right halves, y-axis texts rotated out to a left gutter or placed bottom/top-left.


**Notes:** Parser small (7 statement forms + style tail). Main work: label collision avoidance on a coarse grid and axis-text placement. Styling props can be parsed-and-ignored. Popular enough for priority/effort matrices.


### requirement (keyword `requirementDiagram`, value=medium, feasibility=high, effort=M)

**Core syntax:** Header `requirementDiagram` (detector also accepts bare `requirement`). Statements: `direction TB|BT|LR|RL`; requirement blocks `<type> name { id: v  text: v  risk: low|medium|high  verifymethod: analysis|inspection|test|demonstration }` where <type> is requirement|functionalRequirement|interfaceRequirement|performanceRequirement|physicalRequirement|designConstraint; `element name { type: v  docref: v }`; relations `src - <rel> -> dst` and `dst <- <rel> - src` with rel in contains|copies|derives|satisfies|verifies|refines|traces; styling `style names css`, `classDef names css`, `class names classes`, `name:::class`. Text quoted or bare (quotes allow markdown).


**ASCII layout sketch:** One box per node: header line `<<functionalRequirement>>` + bold name, rule, then `id: 1.2`, wrapped `text: ...`, `risk: high`, `verifyMethod: test`; elements similarly with `<<element>>`/type/docRef. Edges carry the relation label mid-edge (`--- satisfies -->`). Layered top-to-bottom (or per `direction`) layout, directly reusing class-diagram box+edge machinery.


**Notes:** Structurally a class diagram with fixed compartments — figurehead's existing class/state layout and renderer should be highly reusable, keeping effort at M despite the verbose grammar. Value medium: steady SysML/systems-engineering audience, not mass-market.


### block (keyword `block`, value=medium, feasibility=high, effort=L)

**Core syntax:** Header `block` or `block-beta`. Statements: `columns N`; node decls `id`, `id["label"]` with flowchart shape brackets — () round, ([]) stadium, [[]] subroutine, [()] cylinder, (()) circle, ((())) double circle, >] asymmetric, {} rhombus, {{}} hexagon, [/ /] and [\ \] parallelogram/trapezoid; column span `id:N`; `space` / `space:N`; nested `block[:id][:span] ... end` (with own `columns`); block arrows `id<["label"]>(right|left|up|down|x|y|x,down...)`; edges `A --> B`, `A -- "text" --> B`, `A --- B`; `style id k:v,...`; `classDef name k:v;`; `class ids name`; `%%` comments. Detector: /^\s*block(-beta)?/.


**ASCII layout sketch:** User-controlled CSS-grid semantics map directly to ASCII: compute per-column widths from widest occupant, lay boxes into the grid honoring spans, `space` leaves an empty cell, nested blocks render as an outer border containing an inner grid. Block arrows become fat ASCII arrows (=>, big-arrow glyphs) occupying a cell. Edges route between adjacent cell borders with │─ and >v arrowheads; since authors position blocks explicitly, most edges are short/adjacent.


**Notes:** No auto-layout needed (author controls the grid) which removes the hardest part; cost is the wide shape vocabulary and nesting. Can reuse the flowchart plugin's shape-bracket parsing and box rendering. Effort L (~2x gitgraph) mostly in nested-grid sizing and edge routing.


### architecture (keyword `architecture-beta`, value=medium, feasibility=medium, effort=L)

**Core syntax:** Header `architecture-beta` (detector: /^\s*architecture/; langium grammar in packages/parser). Statements: `group id(icon)[Title] (in parent)?`; `service id(icon)?[Title]? (in parent)?`; `junction id (in parent)?`; edges `id{group}?:{T|B|L|R} <?--?> {T|B|L|R}:id{group}?` e.g. `db:L -- R:server`, `subnet:R --> L:gateway`. Icons: builtin cloud|database|disk|internet|server or `pack:icon-name`. IDs must be declared before use.


**ASCII layout sketch:** The explicit port sides make ASCII layout deterministic without a force solver: treat each edge as a relative-position constraint (a:R--L:b means b is grid-right of a; T/B stack vertically), BFS-place services on an integer grid, then draw each service as a small box `(icon) Title`, junctions as `+` cross points, groups as surrounding labeled frames, edges as straight/L-shaped ─│ runs with arrowheads. Icons degrade to bracketed text tags.


**Notes:** Parser is easy (4 statement forms); the work is the constraint-based grid placement and group-frame fitting (mermaid uses fcose, but port constraints let ASCII skip it). Growing usage for cloud/CI diagrams. Conflicting side constraints need a fallback (warn + best effort). Effort L, mostly layout.


### c4 (keyword `C4Context`, value=medium, feasibility=medium, effort=XL)

**Core syntax:** Five headers: C4Context, C4Container, C4Component, C4Dynamic, C4Deployment (detector matches any). PlantUML-style calls: `title ...`; elements `Person|Person_Ext(alias, label, ?descr)`, `System[Db|Queue][_Ext](alias, label, ?descr)`, `Container[Db|Queue][_Ext](alias, label, ?techn, ?descr)`, `Component...` same, `Deployment_Node|Node|Node_L|Node_R(alias, label, ?type, ?descr)`; boundaries with nested braces `Boundary(alias,label,?type){...}`, `Enterprise_Boundary`, `System_Boundary`, `Container_Boundary`; relations `Rel|BiRel|Rel_U/D/L/R|Rel_Back|RelIndex(from, to, label, ?techn, ?descr)`; style/config `UpdateElementStyle(...)`, `UpdateRelStyle(from,to,...)`, `UpdateLayoutConfig($c4ShapeInRow, $c4BoundaryInRow)`. Args are quoted strings, positional or `$name="v"` named.


**ASCII layout sketch:** Mermaid's own C4 layout is just row-flow (default 4 shapes per row, boundaries 2 per row), not graph layout — that maps well to ASCII: nested dashed-border frames for boundaries with a `[label]` caption, elements flowed in rows inside as boxes containing label, `[techn]`, and wrapped description; Person gets a distinct header marker. Rel arrows routed orthogonally between box edges with `label / techn` text; this cross-boundary routing is the hard 30%.


**Notes:** Highest statement-count surface of the eight (dozens of call forms, named+positional args, 5 chart variants, nested boundaries). Popular in architecture docs, so real demand exists, but mermaid marks it experimental. Suggest scoping v1 to C4Context+C4Container elements, boundaries, Rel/BiRel, ignoring Update*Style. Full support is XL (3x+ gitgraph).


### kanban (keyword `kanban`, value=low, feasibility=high, effort=M)

**Core syntax:** Indentation-based like mindmap: top-level lines are columns, indented lines are tasks in the current column. Node forms: `id[Title]`, `[Title]` (auto id), or bare text. Task-only suffix: metadata `@{ key: value, ... }` with keys assigned, ticket, priority ('Very High'|'High'|'Low'|'Very Low'), values bare or quoted. Duplicate ids tolerated. Frontmatter config `kanban.ticketBaseUrl` (ignorable for ASCII).


**ASCII layout sketch:** Side-by-side fixed-width columns: each column a tall bordered box with title header, cards as inner boxes with wrapped description plus optional `MC-2037 | knsv | High` metadata footer line. If total width exceeds terminal, wrap column groups to a second row or shrink column width.


**Notes:** Parser is a simplified mindmap (indent -> column/task, one shape kind + @{} metadata map). Layout is straightforward column packing with text wrap. Feature is new (v11.1) and lightly used — lowest priority of the nine despite modest effort.


### treemap (keyword `treemap-beta`, value=low, feasibility=medium, effort=M)

**Core syntax:** Header `treemap-beta` (detector: /^\s*treemap/; langium grammar). Indentation-defined hierarchy: section node `"Name"`; leaf `"Name": value` (numeric); optional `:::className` on either; trailing `classDef name css;` lines. That is the whole grammar — parsing is an indent-stack like a mindmap.


**ASCII layout sketch:** Recursive tiling of the terminal rectangle: split width (then height, alternating, or squarified) proportionally to subtree value sums; draw each region as a bordered cell with name on first line and value on second (respect valueFormat later); parent sections get a caption row above their children's tiles; cells too small for a label collapse into a shared `…` cell. Works acceptably at >=80x24 for <~20 leaves; quantization error is visible but tolerable.


**Notes:** Very new mermaid type (2025), so low real-world usage today. Trivial parser + a classic squarify algorithm in integer cells; the min-cell-size handling is the only fiddly part. Fine candidate as a low-priority M.


### radar (keyword `radar-beta`, value=low, feasibility=low, effort=M)

**Core syntax:** Header `radar-beta` (exact; no bare `radar`). Langium grammar (packages/parser/src/language/radar). Statements: `title <text>`; `axis id["Label"], id2, ...` (repeatable, comma lists); `curve id["Label"]{v1, v2, ...}` or `curve id{axisId: v, ...}` (comma-separated, multiple curves per line); options `showLegend true|false`, `max N`, `min N`, `graticule circle|polygon`, `ticks N`. Frontmatter title also supported.


**ASCII layout sketch:** True polar plot fights character-cell aspect ratio and overlapping filled curves need color to read. Best honest attempt: axis spokes from a center (|, /, ─, \ at N angles), per-curve point markers (*, o, x) placed at scaled radial distance, faint graticule rings, legend below mapping marker->curve label. More useful degradation: grouped horizontal bars — one section per axis, one labeled bar per curve — preserves the comparison semantics perfectly in ASCII.


**Notes:** Niche chart, and the circular form is the worst fit for ASCII of all eight. Parser is small (langium grammar is ~5 rules). If implemented, ship the grouped-bar degradation as default with the polar sketch as an option. Low priority.


### sankey (keyword `sankey`, value=low, feasibility=low, effort=L)

**Core syntax:** Header `sankey` or `sankey-beta` (detector: /^\s*sankey(-beta)?/). Body is RFC4180 CSV with exactly 3 columns per row: `source,target,value` (value = positive number); quoted fields allow commas, `""` escapes a quote; blank lines permitted; `%%` comments. Nodes are implied by appearance. That is the entire grammar — parsing is an afternoon.


**ASCII layout sketch:** Layered left-to-right: assign nodes to columns via longest-path from sources; each node is a box whose height in rows is proportional to its total flow (min 1 row, label + value inside); links drawn as horizontal bands of `=`/`─` whose row-thickness is the quantized value, stair-stepping between columns. Realistic fallback: skip proportional ribbons and render value-labeled single-line connectors — honest but loses the point of a sankey.


**Notes:** Inverse of xychart: trivial grammar, brutal rendering. Proportional ribbon widths quantize badly in character cells (values spanning 0.1-800 in the canonical example) and crossing reduction is real graph-layout work. Niche diagram; recommend deferring or shipping the degraded labeled-arrow rendering.
