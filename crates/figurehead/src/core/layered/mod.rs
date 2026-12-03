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
//!
//! The numbers are the stages of the plan. The ports come after the
//! columns here: a port goes to the side of its far end, so it needs the
//! columns. The other stages come in later phases.

mod acyclic;
mod channels;
mod frame;
mod normalize;
mod order;
mod ports;
mod position;
mod rank;
#[cfg(test)]
mod testing;

use acyclic::acyclic;
use normalize::normalize;
use order::order;
use position::{position, Positioned};
use rank::rank;

use crate::core::graph::{Graph, Node, Sides, Size, Span};
use frame::Frame;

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

/// Stages 1 to 7 for the nodes and the plain edges of `graph`
fn positioned(graph: &Graph) -> Positioned {
    position(order(normalize(rank(acyclic(graph)))))
}

#[cfg(test)]
mod tests {
    use super::testing::{graph, sized};
    use super::*;
    use crate::core::graph::{order_crossings, Size};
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
        println!("| file | nodes | edges | units | ranks | crossings | old crossings | old ms | acyclic ms | simplex ms | normalize ms | order ms | position ms | total ms |");
        println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
        for f in files {
            let graph = corpus_graph(&std::fs::read_to_string(&f).unwrap());
            let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
            let t = Instant::now();
            let old = order_crossings(&graph);
            let old_ms = ms(t);
            let t = Instant::now();
            let dag = acyclic(&graph);
            let t1 = ms(t);
            let t = Instant::now();
            let ranked = rank(dag);
            let t2 = ms(t);
            let t = Instant::now();
            let layered = normalize(ranked);
            let t3 = ms(t);
            let t = Instant::now();
            let ordered = order(layered);
            let t4 = ms(t);
            let t = Instant::now();
            let p = position(ordered);
            let t5 = ms(t);
            let l = &p.ordered.layered;
            println!(
                "| {} | {} | {} | {} | {} | {} | {} | {:.0} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} |",
                f.file_stem().unwrap().to_string_lossy(),
                graph.nodes.len(),
                graph.edges.len(),
                l.rank.len(),
                l.ranks,
                p.ordered.crossings,
                old,
                old_ms,
                t1,
                t2,
                t3,
                t4,
                t5,
                t1 + t2 + t3 + t4 + t5
            );
        }
    }
}
