//! The layered graph layout: the method of Sugiyama, as dagre does it, in
//! whole cells. See `docs/plans/2026-12-03-graph-layout-redesign.md`.
//!
//! Each stage takes the output of the stage before and gives one output
//! type. No stage goes back to an earlier stage:
//!
//! 1. [`acyclic`]: reverse the edges that close a cycle.
//! 2. [`rank`]: the rank of each node, by network simplex.
//! 3. [`normalize`]: a dummy node in each rank that a long edge crosses.
//! 5. [`order`]: the order of the units in each rank.
//! 7. [`position`]: the column of each unit.
//! 6. [`ports`]: the port cell of each edge end.
//! 8. [`channels`]: the tracks of the horizontal runs in each gap.
//! 9. and 10. [`paths`]: the rows, and the cells of each route.
//!
//! The numbers are the stages of the plan. The ports come after the
//! columns here: a port goes to the side of its far end, so it needs the
//! columns. Labels and groups come in later phases.

mod acyclic;
mod channels;
mod frame;
mod normalize;
mod order;
mod paths;
mod ports;
mod position;
mod rank;
#[cfg(test)]
mod testing;

use acyclic::acyclic;
use channels::channels;
use normalize::normalize;
use order::order;
use paths::paths;
use ports::ports;
use position::{position, Positioned};
use rank::rank;

use crate::core::graph::{own_layout, reported, End, Graph, Layout, Node, Sides, Size, Span};
use frame::Frame;

/// True if the layered layout can lay out `graph`: no group, no note, no
/// self loop, no edge to a group, and no label on an invisible edge.
// shortcut: phase P4 adds the groups, the notes and the self loops.
pub(crate) fn supports(graph: &Graph) -> bool {
    graph.groups.is_empty()
        && graph.nodes.iter().all(|n| n.beside.is_none())
        && graph.edges.iter().all(|e| {
            matches!((e.from, e.to), (End::Node(a), End::Node(b)) if a != b)
                && (e.visible || e.labels.places().iter().all(Option::is_none))
        })
}

/// Lay out a graph that the layered layout `supports`. Each broken rule
/// of the result is in its violations. A group with its own direction
/// gets its own layout first (`own_layout`), as in the current core.
pub(crate) fn layout(graph: &Graph) -> Layout {
    let flat = |g: &Graph, _notes: usize| paths(channels(ports(positioned(g), g)), g);
    reported(own_layout(graph, &flat).unwrap_or_else(|| flat(graph, 0)))
}

/// The layout of a plugin graph with the layered layout, if the plugins
/// use it (`wanted`) and it `supports` the graph. It grows the boxes first
/// (`widen`); `ports` gives the ports of a node with a new size.
// shortcut: the layered layout is a test switch until phase P5 of the
// layout redesign.
pub(crate) fn try_layout(
    graph: &mut Graph,
    ports: impl Fn(usize, Size) -> Sides<Span>,
) -> Option<Layout> {
    if !wanted() || !supports(graph) {
        return None;
    }
    widen(graph, ports);
    #[cfg(test)]
    USED.with(|used| used.set(used.get() + 1));
    Some(layout(graph))
}

/// True if the plugins use the layered layout: the environment variable
/// `FIGUREHEAD_LAYERED` is set, or a test asks for it (`TEST`)
fn wanted() -> bool {
    #[cfg(test)]
    if TEST.with(std::cell::Cell::get) {
        return true;
    }
    std::env::var_os("FIGUREHEAD_LAYERED").is_some()
}

#[cfg(test)]
thread_local! {
    /// True: the plugins of this test thread use the layered layout.
    static TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The number of layered layouts in this test thread
    static USED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Grow each box whose rank side has fewer port cells than its edges
/// need (see `ports::need`), as `graph::layout_widened` does. `ports`
/// gives the ports of node `v` with a new size. The ranks and the dummies
/// do not depend on the sizes, so one pass is enough.
pub(crate) fn widen(graph: &mut Graph, ports: impl Fn(usize, Size) -> Sides<Span>) {
    let frame = Frame::of(graph.direction);
    let need = ports::need(&normalize(rank(acyclic(graph))));
    for (v, need) in need.into_iter().enumerate() {
        let node = &mut graph.nodes[v];
        let short = |node: &Node| {
            [frame.lower, frame.upper]
                .into_iter()
                .zip(need)
                .any(|(side, n)| {
                    let span = node.ports.get(side);
                    span.end.saturating_sub(span.start) < n
                })
        };
        while short(node) {
            if frame.size(Size::new(1, 0)).0 == 1 {
                node.size.w += 1;
            } else {
                node.size.h += 1;
            }
            node.ports = ports(v, node.size);
        }
    }
}

/// Stages 1 to 7
fn positioned(graph: &Graph) -> Positioned {
    position(order(normalize(rank(acyclic(graph)))))
}

#[cfg(test)]
mod tests {
    use super::testing::{graph, sized};
    use super::*;
    use crate::core::graph::{check, order_crossings, EdgeLabels, MarkKind, StyleClass};
    use crate::core::Direction;
    use proptest::prelude::*;
    use std::time::Instant;

    proptest! {
        /// Each edge goes down by at least its `minlen`, each rank holds
        /// its units one time, and the columns keep the gaps.
        #[test]
        fn the_stages_keep_their_rules(
            n in 1usize..25,
            edges in prop::collection::vec((0usize..25, 0usize..25), 0..60),
        ) {
            let edges: Vec<_> = edges.into_iter().map(|(a, b)| (a % n, b % n)).collect();
            let p = positioned(&graph(n, &edges));
            let o = &p.ordered;
            let l = &o.layered;
            for e in &l.edges {
                prop_assert!(l.rank[e.to] >= l.rank[e.from] + e.minlen);
            }
            for chain in &l.chains {
                for w in chain.windows(2) {
                    prop_assert_eq!(l.rank[w[1]], l.rank[w[0]] + 1);
                }
            }
            let mut seen = vec![0; l.rank.len()];
            for (r, layer) in o.layers.iter().enumerate() {
                for w in layer.windows(2) {
                    let gap = if w[0] < l.nodes && w[1] < l.nodes { l.gap } else { 1 };
                    let left_end = p.x[w[0]] - l.width[w[0]] / 2 + l.width[w[0]];
                    prop_assert!(p.x[w[1]] - l.width[w[1]] / 2 >= left_end + gap);
                }
                for &u in layer {
                    prop_assert_eq!(l.rank[u], r);
                    seen[u] += 1;
                }
            }
            prop_assert!(seen.iter().all(|&s| s == 1));
        }
    }

    /// A random graph without groups, in each direction, with boxes of
    /// several sizes, invisible edges, several looks and labels
    fn any_graph() -> impl Strategy<Value = Graph> {
        let node = (3usize..12, 3usize..6).prop_map(|(w, h)| Size::new(w, h));
        let edge = (0usize..20, 0usize..20, 0u8..2, any::<bool>(), 0u8..5);
        let label = (0u8..8, 1usize..8, 1usize..3);
        (
            prop::collection::vec(node, 1..20),
            prop::collection::vec((edge, label), 0..50),
            0usize..4,
        )
            .prop_map(|(sizes, edges, d)| {
                let (edges, labels): (Vec<_>, Vec<_>) = edges.into_iter().unzip();
                let n = sizes.len();
                let pairs: Vec<_> = edges.iter().map(|e| (e.0 % n, e.1 % n)).collect();
                let mut g = sized(&sizes, &pairs);
                g.direction = [
                    Direction::TopDown,
                    Direction::BottomUp,
                    Direction::LeftRight,
                    Direction::RightLeft,
                ][d];
                for node in &mut g.nodes {
                    node.ports = Sides::rank_sides(node.size, g.direction);
                }
                for ((e, &(_, _, style, arrow, seen)), &(places, w, h)) in
                    g.edges.iter_mut().zip(&edges).zip(&labels)
                {
                    e.style = StyleClass(style);
                    e.marks.end = arrow.then_some(MarkKind(1));
                    e.visible = seen > 0;
                    // The bits 1, 2 and 4: a start, a middle and an end label
                    let size =
                        |bit: u8| (e.visible && places & bit != 0).then_some(Size::new(w, h));
                    e.labels = EdgeLabels {
                        start: size(1),
                        middle: size(2),
                        end: size(4),
                    };
                }
                g.edges.retain(|e| e.from != e.to);
                g
            })
    }

    proptest! {
        /// The layout of each graph that the layered layout supports
        /// obeys the rules R1 to R8.
        #[test]
        fn the_layout_obeys_the_rules(graph in any_graph()) {
            prop_assert!(supports(&graph));
            let mut graph = graph;
            let direction = graph.direction;
            widen(&mut graph, |_, size| Sides::rank_sides(size, direction));
            let out = layout(&graph);
            prop_assert_eq!(&out.violations, &Vec::new());
            prop_assert_eq!(check(&graph, &out), Vec::new());
            prop_assert_eq!(&out, &layout(&graph));
        }
    }

    /// The samples of the graph plugins through the layered layout.
    /// A debug build checks each layout (`debug_assert_sound`).
    #[test]
    fn the_samples_obey_the_rules() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/");
        TEST.with(|t| t.set(true));
        // shortcut: phase P4 adds the flowchart and state samples when their
        // groups and notes have a layered layout.
        const SAMPLES: &[&str] = &["03_class.mmd"];
        for name in SAMPLES {
            let text = std::fs::read_to_string(format!("{root}{name}")).unwrap();
            let before = USED.with(std::cell::Cell::get);
            crate::render(&text).unwrap();
            let used = USED.with(std::cell::Cell::get) > before;
            assert!(used, "{name} does not use the layered layout");
        }
    }

    /// A graph of a corpus file: each node `id["label"]` or `class id`, each
    /// edge `a --> b` or `a *-- b`. A box is its longest label line plus 4
    /// cells wide.
    fn corpus_graph(text: &str) -> crate::core::graph::Graph {
        let mut ids: Vec<String> = Vec::new();
        let mut sizes: Vec<Size> = Vec::new();
        let mut node = |id: &str, label: &str, sizes: &mut Vec<Size>| {
            let at = ids.iter().position(|i| i == id).unwrap_or_else(|| {
                ids.push(id.to_string());
                sizes.push(Size::new(id.chars().count() + 4, 3));
                ids.len() - 1
            });
            if !label.is_empty() {
                let lines: Vec<&str> = label.split("<br/>").collect();
                let w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
                sizes[at] = Size::new(w + 4, lines.len() + 2);
            }
            at
        };
        let mut edges = Vec::new();
        for line in text.lines().skip(1).map(str::trim) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            match parts.as_slice() {
                [a, "-->" | "*--", b] => {
                    let a = node(a, "", &mut sizes);
                    edges.push((a, node(b, "", &mut sizes)));
                }
                ["class", id] => {
                    node(id, id, &mut sizes);
                }
                _ => {
                    if let Some((id, rest)) = line.split_once("[\"") {
                        node(id, rest.trim_end_matches("\"]"), &mut sizes);
                    }
                }
            }
        }
        sized(&sizes, &edges)
    }

    /// Print the crossings after the order stage and the stage times for
    /// each file of a corpus, and the crossings of the order stage of the
    /// current core. Run it with
    /// `FIGUREHEAD_CORPUS=DIR cargo test --release -p figurehead layered::tests::corpus -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement: set FIGUREHEAD_CORPUS"]
    fn corpus() {
        let dir = std::env::var("FIGUREHEAD_CORPUS").expect("FIGUREHEAD_CORPUS is a directory");
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "mmd"))
            .collect();
        files.sort();
        println!("| file | nodes | edges | units | crossings | old crossings | broken rules | size | simplex ms | order ms | P1 ms | P2 ms | check ms |");
        println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
        for f in files {
            let mut graph = corpus_graph(&std::fs::read_to_string(&f).unwrap());
            for node in &mut graph.nodes {
                node.ports = Sides::rank_sides(node.size, graph.direction);
            }
            let old = order_crossings(&graph);
            let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
            let start = Instant::now();
            let dag = acyclic(&graph);
            let t = Instant::now();
            let ranked = rank(dag);
            let simplex = ms(t);
            let layered = normalize(ranked);
            let t = Instant::now();
            let ordered = order(layered);
            let order_ms = ms(t);
            let p = position(ordered);
            let p1 = ms(start);
            let (crossings, units) = (p.ordered.crossings, p.x.len());
            let t = Instant::now();
            let pp = ports(p, &graph);
            let t6 = ms(t);
            let t = Instant::now();
            let ch = channels(pp);
            let t8 = ms(t);
            let t = Instant::now();
            let out = paths(ch, &graph);
            let t10 = ms(t);
            let t = Instant::now();
            let broken = check(&graph, &out);
            let check_ms = ms(t);
            let p2 = t6 + t8 + t10;
            println!(
                "| {} | {} | {} | {} | {} | {} | {} | {}x{} | {:.1} | {:.1} | {:.1} | {:.1} | {:.0} |",
                f.file_stem().unwrap().to_string_lossy(),
                graph.nodes.len(),
                graph.edges.len(),
                units,
                crossings,
                old,
                broken.len() + out.violations.len(),
                out.size.w,
                out.size.h,
                simplex,
                order_ms,
                p1,
                p2,
                check_ms
            );
        }
    }
}
