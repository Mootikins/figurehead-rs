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
//! columns. The labels, the groups and the notes go through the same
//! stages.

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

use crate::core::graph::{
    flows, foreign_frames, own_layout, reported, Edge, EdgeId, End, Fallback, Graph, GroupId,
    Layout, Node, NodeId, Place, Side, Sides, Size, Span,
};
use crate::core::Direction;
use frame::Frame;

/// True if the layered layout can lay out `graph` as it is. `supported`
/// changes these cases (`cases` names each): more than `MAX_DEPTH` nested
/// groups; a start or end label at a cut edge, on a loop of a group, or
/// on an edge between a group and a part of it; a label on an invisible
/// edge; a loop of a note; a note with more edges or without its edge.
#[cfg(test)]
pub(crate) fn supports(graph: &Graph) -> bool {
    unsupported(graph).is_ok()
}

/// The most groups around a node or a group that the layered layout
/// takes. Each group has walls in each rank of its frame: the units grow
/// with the square of the depth (1000 groups: 6 s, 840 MB).
const MAX_DEPTH: usize = 200;

/// A part of a graph that the layered layout cannot lay out, and the
/// change that `supported` makes for it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fix {
    /// The groups nest deeper than `MAX_DEPTH`.
    Deep,
    /// The start and the end label of the edge have no place.
    Ends(EdgeId),
    /// No label of the edge has a place.
    Labels(EdgeId),
    /// The note has no place beside its target.
    Note(NodeId),
}

/// `supports`, with the first case that the layered layout cannot lay out
#[cfg(test)]
fn unsupported(graph: &Graph) -> Result<(), &'static str> {
    match cases(graph).first() {
        Some(&(case, _)) => Err(case),
        None => Ok(()),
    }
}

/// Each case that the layered layout cannot lay out, with its name and
/// its fix
fn cases(graph: &Graph) -> Vec<(&'static str, Fix)> {
    let mut found = Vec::new();
    // shortcut: a group deeper than MAX_DEPTH stands in a shallower group
    // (see `supported`); give the walls of a group fewer units if a real
    // diagram nests deeper.
    let depth = |g: GroupId| {
        std::iter::successors(Some(g), |g| graph.groups[g.0].parent)
            .take(MAX_DEPTH + 1)
            .count()
    };
    if (0..graph.groups.len()).any(|g| depth(GroupId(g)) > MAX_DEPTH) {
        found.push(("deep groups", Fix::Deep));
    }
    let holds = |outer: End, inner: End| matches!(outer, End::Group(g) if graph.inside(inner, g));
    let flows = flows(graph);
    let note = |end: End| match end {
        End::Node(v) => graph.note(v).map(|n| (v, n)),
        End::Group(_) => None,
    };
    let good_note = |e: &Edge| match (note(e.from), note(e.to)) {
        (None, None) => true,
        (Some((_, (target, side))), None) => {
            // The self loops of a group go around its side after it: a
            // note on each side has no room for them.
            let looped = graph
                .edges
                .iter()
                .any(|f| f.from == target && f.to == target);
            let other = (0..graph.nodes.len())
                .filter_map(|w| graph.note(NodeId(w)))
                .any(|(t, s)| t == target && s != side);
            // A note beside a group stands in the last rank inside it: the
            // group has a member. A second note on that side has no
            // place. The loops of the group go around its side without the
            // note.
            let beside_group = |g: GroupId| {
                let member = (0..graph.nodes.len()).any(|v| graph.inside(End::Node(NodeId(v)), g))
                    || graph.groups.iter().any(|h| h.parent == Some(g));
                let notes = (0..graph.nodes.len())
                    .filter(|&w| graph.note(NodeId(w)) == Some((target, side)))
                    .count();
                member && notes == 1
            };
            // The loops of a node between two notes go under it.
            target == e.to
                && match target {
                    End::Node(_) => true,
                    End::Group(g) => !(looped && other) && beside_group(g),
                }
                && e.labels.places().iter().all(Option::is_none)
                && graph
                    .edges
                    .iter()
                    .filter(|f| f.from == e.from || f.to == e.from)
                    .count()
                    == 1
        }
        _ => false,
    };
    // An edge to a group that goes to a member (`DagEdge::cut`) has no
    // place for a start or end label at the frame.
    // shortcut: such a label is a footnote (see `supported`), plan 6b.
    // A group with its own direction is a box in its parent part, so the
    // parts can have other cuts than the whole graph: the labels of each
    // edge to a group are footnotes then.
    let ends = |e: &Edge| e.labels.start.is_some() || e.labels.end.is_some();
    if !graph.groups.is_empty() {
        let own = flows.iter().any(Option::is_some);
        let to_group = |e: &Edge| matches!(e.from, End::Group(_)) || matches!(e.to, End::Group(_));
        let mut cut: Vec<EdgeId> = graph
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| own && to_group(e) && ends(e))
            .map(|(k, _)| EdgeId(k))
            .collect();
        if graph.edges.iter().any(ends) {
            let dag = acyclic(graph);
            cut.extend(
                dag.edges
                    .iter()
                    .filter(|e| {
                        e.cut.is_some() && (e.labels.start.is_some() || e.labels.end.is_some())
                    })
                    .map(|e| e.edge),
            );
        }
        cut.sort_unstable();
        cut.dedup();
        found.extend(cut.into_iter().map(|e| ("label at a cut", Fix::Ends(e))));
    }
    for (k, e) in graph.edges.iter().enumerate() {
        let id = EdgeId(k);
        // A self loop of a node, or of a group (around its frame). The
        // label of a group loop is a middle label. A loop of a node with
        // an end label goes under it if it cannot go outermost (see
        // `acyclic::goes_under`).
        let looped = e.from == e.to;
        let ends = e.labels.start.is_some() || e.labels.end.is_some();
        let group = matches!(e.from, End::Group(_));
        if let (true, End::Node(v)) = (looped, e.from) {
            if graph.note(v).is_some() {
                found.push(("loop of a note", Fix::Note(v)));
            }
        }
        if looped && group && ends {
            found.push(("end label on a group loop", Fix::Ends(id)));
        }
        // An edge between a group and a part of it has no start or end label.
        if (holds(e.from, e.to) || holds(e.to, e.from)) && ends {
            found.push(("end label on an edge into its group", Fix::Ends(id)));
        }
        if !e.visible && e.labels.places().iter().any(Option::is_some) {
            found.push(("label on an invisible edge", Fix::Labels(id)));
        }
        if !good_note(e) {
            for end in [e.from, e.to] {
                if let Some((v, _)) = note(end) {
                    found.push(("note edge", Fix::Note(v)));
                }
            }
        }
    }
    // A note without its edge has no place.
    for v in 0..graph.nodes.len() {
        if graph.note(NodeId(v)).is_none() {
            continue;
        }
        if !graph.edges.iter().any(|e| e.from == End::Node(NodeId(v))) {
            found.push(("note without an edge", Fix::Note(NodeId(v))));
        }
    }
    found
}

/// A copy of `graph` that the layered layout supports, and the labels
/// that it takes away. Each change keeps the text of the diagram:
/// - A group deeper than `MAX_DEPTH` stands in its ancestor at depth
///   `MAX_DEPTH - 1`.
/// - A label without a place is a footnote (see `try_layout`).
/// - A note without a place beside its target is an ordinary node.
fn supported(graph: &Graph) -> (Graph, Vec<(EdgeId, Place)>) {
    let mut out = graph.clone();
    let mut dropped = Vec::new();
    // A note that becomes a node can change the cases of other notes:
    // each round takes away one case at least.
    for _ in 0..=graph.nodes.len() + graph.edges.len() + 1 {
        let found = cases(&out);
        if found.is_empty() {
            break;
        }
        for (case, fix) in found {
            tracing::debug!(case, ?fix, "the layered layout changes the graph");
            match fix {
                Fix::Deep => {
                    tracing::warn!(
                        depth = MAX_DEPTH,
                        "the groups nest too deep: the deeper groups stand in the group at this depth"
                    );
                    for g in 0..out.groups.len() {
                        let chain: Vec<GroupId> =
                            std::iter::successors(Some(GroupId(g)), |h| graph.groups[h.0].parent)
                                .collect();
                        if chain.len() > MAX_DEPTH {
                            out.groups[g].parent = Some(chain[chain.len() - MAX_DEPTH + 1]);
                        }
                    }
                }
                Fix::Ends(e) | Fix::Labels(e) => {
                    let labels = &mut out.edges[e.0].labels;
                    let mut take = |place: Place, label: &mut Option<Size>| {
                        if label.take().is_some() {
                            dropped.push((e, place));
                        }
                    };
                    take(Place::Start, &mut labels.start);
                    take(Place::End, &mut labels.end);
                    if fix == Fix::Labels(e) {
                        take(Place::Middle, &mut labels.middle);
                    }
                }
                Fix::Note(v) => out.nodes[v.0].beside = None,
            }
        }
    }
    debug_assert_eq!(cases(&out), Vec::new());
    dropped.sort_unstable_by_key(|&(e, place)| (e.0, place as usize));
    dropped.dedup();
    (out, dropped)
}

/// Lay out a graph that the layered layout `supports`. Each broken rule
/// of the result is in its violations. A group with its own direction
/// gets its own layout first (`own_layout`), as in the current core.
#[cfg(test)]
pub(crate) fn layout(graph: &Graph) -> Layout {
    layout_grown(graph, None)
}

/// The ports of graph node `v` with a new size
type Regrow<'a> = &'a dyn Fn(usize, Size) -> Sides<Span>;
/// The new size of graph node `v`, a box that cannot grow enough, if the
/// plugin can change it (see `try_layout`)
type Small<'a> = &'a dyn Fn(usize) -> Option<Size>;

/// Give each node `(k, v)` of `nodes` (node `k` of `graph`, node `v` of the
/// plugin graph) the size that `small` gives, and its ports.
fn unfix(
    graph: &mut Graph,
    nodes: impl Iterator<Item = (usize, usize)>,
    regrow: Regrow,
    small: Small,
) {
    for (k, v) in nodes {
        if let Some(size) = small(v) {
            graph.nodes[k].size = size;
            graph.nodes[k].ports = regrow(v, size);
        }
    }
}

/// `layout`. With `regrow` (the ports of graph node `v` with a new size),
/// the boxes of each part of a graph with `Own` groups grow for the lines
/// of that part (`widen`): the ranks of a part are not those of the whole
/// graph. The box of an `Own` group does not grow.
fn layout_grown(graph: &Graph, regrow: Option<(Regrow, Small)>) -> Layout {
    let flat = |g: &Graph| paths(channels(ports(positioned(g), g)), g);
    let part = |g: &Graph, _notes: usize, map: &[Option<usize>]| match regrow {
        Some((regrow, small)) => {
            let mut grown = g.clone();
            let ports = |k: usize, size: Size| map[k].map(|v| regrow(v, size));
            let too_small = widen(&mut grown, ports);
            if !too_small.is_empty() {
                grown = g.clone();
                let graph_node = |k: usize| map[k].map(|v| (k, v));
                unfix(
                    &mut grown,
                    too_small.into_iter().filter_map(graph_node),
                    regrow,
                    small,
                );
                widen(&mut grown, ports);
            }
            flat(&grown)
        }
        None => flat(g),
    };
    let mut out = own_layout(graph, &part).unwrap_or_else(|| flat(graph));
    // A line across a group of neither end: the order could not keep the
    // line on one side (see `order::keep_sides`): rare, as three groups
    // that each pair of them joins in one gap.
    if !graph.groups.is_empty() {
        out.violations.extend(foreign_frames(graph, &out));
    }
    reported(out)
}

/// The layout of a plugin graph. The layered layout changes the parts of
/// the graph that it cannot lay out (see `supported`): a label without a
/// place is a footnote. It grows the boxes first (`widen`); `ports` gives
/// the ports of a node with a new size. `small` gives a new size to a box
/// that cannot grow enough (its ports do not grow), also in a part with
/// its own direction; then `widen` runs again. A box that stays too small
/// gets the layout that it can. The boxes of `graph` get the sizes of the
/// layout.
pub(crate) fn try_layout(
    graph: &mut Graph,
    ports: impl Fn(usize, Size) -> Sides<Span>,
    small: impl Fn(usize) -> Option<Size>,
) -> Layout {
    let (mut grown, dropped) = supported(graph);
    let before = grown.clone();
    let mut too_small = widen(&mut grown, |v, size| Some(ports(v, size)));
    if !too_small.is_empty() {
        grown = before;
        unfix(
            &mut grown,
            too_small.into_iter().map(|v| (v, v)),
            &ports,
            &small,
        );
        too_small = widen(&mut grown, |v, size| Some(ports(v, size)));
    }
    if !too_small.is_empty() {
        tracing::debug!(boxes = ?too_small, "some boxes are too small for their lines");
    }
    *graph = grown;
    #[cfg(test)]
    USED.with(|used| used.set(used.get() + 1));
    let mut out = layout_grown(graph, Some((&ports, &small)));
    // A box of a part can grow more (see `layout_grown`).
    for (v, (node, rect)) in graph.nodes.iter_mut().zip(&out.nodes).enumerate() {
        let size = Size::new(rect.w, rect.h);
        if node.size != size {
            node.size = size;
            node.ports = ports(v, size);
        }
    }
    out.fallbacks.extend(
        dropped
            .into_iter()
            .enumerate()
            .map(|(n, (edge, place))| Fallback {
                edge,
                place,
                note: Some(n + 1),
                failure: graph.edges[edge.0].visible,
            }),
    );
    out
}

#[cfg(test)]
thread_local! {
    /// The number of layered layouts in this test thread
    static USED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Grow each box whose rank side has fewer port cells than its edges
/// need (see `ports::need`). `ports`
/// gives the ports of node `v` with a new size. The ranks and the dummies
/// do not depend on the sizes, so one pass is enough.
///
/// A node in a group with its own direction grows for all its edges on
/// each rank side of its part (see `own_need`). A node without `ports`
/// (`None`) does not grow. The result is the boxes that are still too
/// small (their ports do not grow with them), whose sides across the ranks
/// have too few cells for the other edges.
pub(crate) fn widen(
    graph: &mut Graph,
    ports: impl Fn(usize, Size) -> Option<Sides<Span>>,
) -> Vec<usize> {
    let need = ports::need(&normalize(rank(acyclic(graph))));
    let flows = flows(graph);
    // The direction of the part of node `v`: its innermost group with its
    // own direction, if any
    let part = |v: usize| {
        let group = graph.group_of(NodeId(v));
        let parents = std::iter::successors(group, |g| graph.groups[g.0].parent);
        parents.take(graph.groups.len()).find_map(|g| flows[g.0])
    };
    let parts: Vec<Option<Direction>> = (0..graph.nodes.len()).map(part).collect();
    // True if `end` is in a group with its own direction, or is one
    let in_part = |end: End| match end {
        End::Node(w) => parts[w.0].is_some(),
        End::Group(g) => std::iter::successors(Some(g), |g| graph.groups[g.0].parent)
            .take(graph.groups.len())
            .any(|g| flows[g.0].is_some()),
    };
    // A node in a group with its own direction has the ranks of its part,
    // which this graph does not give: each rank side gets a cell for each
    // of its edges and their start and end labels.
    // The sides of each node with a note beside it
    let mut noted: Vec<Vec<Side>> = vec![Vec::new(); graph.nodes.len()];
    for w in 0..graph.nodes.len() {
        if let Some((End::Node(t), side)) = graph.note(NodeId(w)) {
            noted[t.0].push(side);
        }
    }
    // True if node `v` has a note on each side across the ranks: its
    // loops go under it.
    let between_notes = |v: usize, frame: Frame| {
        [false, true]
            .iter()
            .all(|&after| noted[v].contains(&frame.across_side(after)))
    };
    // The cells of the lower side that the self loops of node `v` take:
    // each loop with its start label and a free cell before it. A loop
    // under the node takes a second port, with its middle and end labels
    // (see `goes_under`).
    let loop_cells = |v: usize, frame: Frame| -> usize {
        let end = End::Node(NodeId(v));
        let looped = || graph.edges.iter().filter(|e| e.from == end && e.to == end);
        let ends = looped().filter(|e| e.labels.end.is_some()).count();
        let under = acyclic::goes_under(ends, looped().count());
        let between_notes = between_notes(v, frame);
        looped()
            .map(|e| {
                let across = |l: Option<Size>| l.map_or(0, |l| frame.size(l).0);
                let middle = e.labels.middle.map(|m| frame.size(m).0);
                let second = match between_notes || (under && e.labels.end.is_some()) {
                    true => acyclic::between(across(e.labels.end), middle) + 2,
                    false => 0,
                };
                1 + e.labels.start.map_or(0, |l| across(Some(l)) + 1) + second
            })
            .sum()
    };
    let own_need = |v: usize, frame: Frame| {
        let end = End::Node(NodeId(v));
        let cells: usize = graph
            .edges
            .iter()
            .filter(|e| e.visible && e.from != e.to && (e.from == end || e.to == end))
            .map(|e| {
                let label = if e.from == end {
                    e.labels.start
                } else {
                    e.labels.end
                };
                1 + label.map_or(0, |l| frame.size(l).0)
            })
            .sum();
        [cells + loop_cells(v, frame), cells]
    };
    let mut small = Vec::new();
    for (v, need) in need.into_iter().enumerate().take(graph.nodes.len()) {
        let Some(_) = ports(v, graph.nodes[v].size) else {
            continue;
        };
        let frame = Frame::of(parts[v].unwrap_or(graph.direction));
        // A line to a box of a group with its own direction meets the
        // box, not the border units of the whole graph: the whole graph
        // does not give its side either.
        let boxed = graph.edges.iter().any(|e| {
            let end = End::Node(NodeId(v));
            (e.from == end && in_part(e.to)) || (e.to == end && in_part(e.from))
        });
        let estimate = parts[v].is_some() || boxed;
        let need = if estimate { own_need(v, frame) } else { need };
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
        // A side gains at least one cell for each cell of growth, after the
        // corner cells: so many steps are enough.
        let mut steps = need.iter().sum::<usize>() + 4;
        let before = (node.size, node.ports);
        while short(node) && steps > 0 {
            if frame.across_y {
                node.size.h += 1;
            } else {
                node.size.w += 1;
            }
            node.ports = ports(v, node.size).unwrap_or(node.ports);
            steps -= 1;
        }
        // A box with fixed ports (a choice glyph) keeps its size.
        if node.ports == before.1 {
            (node.size, node.ports) = before;
        }
        // The self loops come back in on the side after the box: it grows
        // along the ranks. A loop under the box does not.
        let looped = || {
            let end = End::Node(NodeId(v));
            graph
                .edges
                .iter()
                .filter(move |e| e.from == end && e.to == end)
        };
        let ends = looped().filter(|e| e.labels.end.is_some()).count();
        let loops = match acyclic::goes_under(ends, looped().count()) {
            _ if between_notes(v, frame) => 0,
            true => looped().count() - ends,
            false => looped().count(),
        };
        let noted = &noted[v];
        let node = &mut graph.nodes[v];
        let back = |node: &Node| {
            let span = node.ports.get(frame.across_side(true));
            span.end.saturating_sub(span.start) < loops
        };
        let mut steps = loops + 4;
        while back(node) && steps > 0 {
            if frame.across_y {
                node.size.w += 1;
            } else {
                node.size.h += 1;
            }
            node.ports = ports(v, node.size).unwrap_or(node.ports);
            steps -= 1;
        }
        // The edges without a cell on a rank side meet the box on its
        // sides across the ranks (see `ports::overflow`).
        let cells = |side: Side| {
            let span = node.ports.get(side);
            span.end.saturating_sub(span.start)
        };
        let over: usize = [frame.lower, frame.upper]
            .into_iter()
            .zip(need)
            .map(|(side, n)| n.saturating_sub(cells(side)))
            .sum();
        // A note takes its side across the ranks, and the self loops take
        // the side without a note after the box (see `ports`).
        let taken = |after: bool| {
            let side = frame.across_side(after);
            let looped = loops > 0 && after != noted.contains(&frame.across_side(true));
            noted.contains(&side) || looped
        };
        let across: usize = [false, true]
            .into_iter()
            .filter(|&after| !taken(after))
            .map(|after| cells(frame.across_side(after)))
            .sum();
        // The need of a node of a part is a bound: the part grows its
        // boxes again for its own ranks (see `layout_grown`).
        // The self loops do not move to the sides across the ranks.
        let lower = loop_cells(v, frame) > cells(frame.lower);
        if (over > across || back(node) || lower) && !estimate {
            tracing::debug!(node = v, over, across, "widen: a box is too small");
            small.push(v);
        }
    }
    small
}

/// Stages 1 to 7
fn positioned(graph: &Graph) -> Positioned {
    position(order(normalize(rank(acyclic(graph)))))
}

#[cfg(test)]
mod tests {
    use super::testing::{graph, sized};
    use super::*;
    use crate::core::graph::{
        check, EdgeLabels, Group, GroupFlow, Item, MarkKind, Rule, StyleClass, Violation,
    };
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
        // (parent, title width, title height, flow) of a group, and
        // (group, end) of a node and of an edge
        let group = (0usize..5, 0usize..8, 1usize..4, 0usize..6);
        (
            prop::collection::vec(node, 1..20),
            prop::collection::vec((edge, label), 0..50),
            0usize..4,
            prop::collection::vec(group, 0..4),
            prop::collection::vec(0usize..6, 20),
            prop::collection::vec(0u8..8, 50),
            (0usize..3, 0usize..20, any::<bool>(), any::<bool>()),
        )
            .prop_map(
                |(sizes, edges, d, groups, homes, group_ends, (notes, target, after, along))| {
                    let (edges, labels): (Vec<_>, Vec<_>) = edges.into_iter().unzip();
                    let n = sizes.len();
                    let pairs: Vec<_> = edges.iter().map(|e| (e.0 % n, e.1 % n)).collect();
                    let mut g = sized(&sizes, &pairs);
                    let directions = [
                        Direction::TopDown,
                        Direction::BottomUp,
                        Direction::LeftRight,
                        Direction::RightLeft,
                    ];
                    g.direction = directions[d];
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
                    // Each group has an earlier group as its parent, or none.
                    g.groups = groups
                        .iter()
                        .enumerate()
                        .map(|(k, &(parent, w, h, flow))| Group {
                            parent: (parent < k).then_some(GroupId(parent)),
                            title: if w == 0 {
                                Size::default()
                            } else {
                                Size::new(w, h)
                            },
                            flow: match flow {
                                0..=3 if flow != d => GroupFlow::Own(directions[flow]),
                                _ => GroupFlow::Shared,
                            },
                        })
                        .collect();
                    let count = g.groups.len();
                    for (node, &h) in g.nodes.iter_mut().zip(&homes) {
                        node.group = (h < count).then_some(GroupId(h));
                    }
                    for (k, (e, &end)) in g.edges.iter_mut().zip(&group_ends).enumerate() {
                        // 0: from a group, 1: to a group, 2: a loop of a group
                        if count > 0 && end < 3 {
                            let at = End::Group(GroupId(k % count));
                            if end != 1 {
                                e.from = at;
                            }
                            if end != 0 {
                                e.to = at;
                            }
                        }
                    }
                    // A node with a self loop has ports on each side, as in the
                    // plugins.
                    for e in g.edges.iter_mut().filter(|e| e.from == e.to) {
                        // A loop of a group keeps its middle label only.
                        if matches!(e.from, End::Group(_)) {
                            e.labels.start = None;
                            e.labels.end = None;
                        }
                        if let End::Node(v) = e.from {
                            g.nodes[v.0].ports = Sides::off_corners(g.nodes[v.0].size);
                        }
                    }
                    // An edge between a group and a part of it has no start or
                    // end label.
                    let holds = |o: End, i: End| matches!(o, End::Group(h) if g.inside(i, h));
                    let inner: Vec<bool> = g
                        .edges
                        .iter()
                        .map(|e| holds(e.from, e.to) || holds(e.to, e.from))
                        .collect();
                    for (e, _) in g.edges.iter_mut().zip(inner).filter(|x| x.1) {
                        e.labels.start = None;
                        e.labels.end = None;
                    }
                    // The last nodes become notes beside a node, with one edge to it.
                    let n = g.nodes.len();
                    let base = sized(&[Size::new(3, 3); 2], &[(0, 1)]).edges[0].clone();
                    for v in n.saturating_sub(notes)..n {
                        let t = target % n;
                        if t >= n.saturating_sub(notes) || g.nodes[t].beside.is_some() {
                            continue;
                        }
                        let note = End::Node(NodeId(v));
                        g.edges.retain(|e| e.from != note && e.to != note);
                        g.edges.push(Edge {
                            from: note,
                            to: End::Node(NodeId(t)),
                            ..base.clone()
                        });
                        let frame = Frame::of(g.direction);
                        let side = match (along, after) {
                            (false, _) => frame.across_side(after),
                            (true, true) => frame.lower,
                            (true, false) => frame.upper,
                        };
                        g.nodes[v].beside = Some((End::Node(NodeId(t)), side));
                        g.nodes[v].ports = Sides::inside_corners(g.nodes[v].size);
                        g.nodes[t].ports = Sides::off_corners(g.nodes[t].size);
                    }
                    g
                },
            )
    }

    proptest! {
        // Some graphs have a case that `supports` rejects.
        #![proptest_config(ProptestConfig {
            max_global_rejects: 100_000,
            ..ProptestConfig::default()
        })]

        /// The layout of each graph that the layered layout supports
        /// obeys the rules R1 to R8.
        #[test]
        fn the_layout_obeys_the_rules(graph in any_graph()) {
            prop_assume!(supports(&graph));
            let mut graph = graph;
            let direction = graph.direction;
            // A note target and a node with a self loop have ports on each
            // side, as in the plugins.
            let targets: Vec<bool> = (0..graph.nodes.len())
                .map(|v| {
                    let end = End::Node(NodeId(v));
                    graph.nodes.iter().any(|n| n.beside.is_some_and(|b| b.0 == end))
                        || graph.edges.iter().any(|e| e.from == end && e.to == end)
                })
                .collect();
            let notes: Vec<bool> = graph.nodes.iter().map(|n| n.beside.is_some()).collect();
            widen(&mut graph, |v, size| Some(match (notes[v], targets[v]) {
                (true, _) => Sides::inside_corners(size),
                (_, true) => Sides::off_corners(size),
                _ => Sides::rank_sides(size, direction),
            }));
            let out = layout(&graph);
            // Each broken rule is reported. A box of a group with its own
            // direction cannot grow for its lines, so only such a box can
            // be crowded.
            let reported: Vec<Item> = out.violations.iter().map(|v| v.item).collect();
            for v in check(&graph, &out) {
                let known = |i: Item| reported.contains(&i);
                prop_assert!(known(v.item) || v.other.is_some_and(known), "{:?}", v);
            }
            // A line across a group of neither end is reported: the order
            // keeps a line beside a group only where one unit leads it.
            let foreign = foreign_frames(&graph, &out);
            prop_assert!(foreign.iter().all(|f| out.violations.contains(f)));
            // An edge to a group whose other end stands between the ranks
            // of the group has no route (`Dag::unranked`).
            let to_group = |v: &Violation| foreign.contains(v) || match v.item {
                Item::Edge(e) => {
                    let e = &graph.edges[e.0];
                    v.rule == Rule::Path
                        && (matches!(e.from, End::Group(_)) || matches!(e.to, End::Group(_)))
                }
                _ => false,
            };
            if graph.groups.iter().all(|g| !matches!(g.flow, GroupFlow::Own(_))) {
                prop_assert!(out.violations.iter().all(to_group), "{:?}", out.violations);
            }
            prop_assert_eq!(&out, &layout(&graph));
        }
    }

    /// A graph with these groups (parent, title width) and node groups
    fn grouped(
        sizes: usize,
        edges: &[(usize, usize)],
        groups: &[(Option<usize>, usize)],
        homes: &[Option<usize>],
    ) -> Graph {
        let mut g = graph(sizes, edges);
        g.groups = groups
            .iter()
            .map(|&(parent, w)| Group {
                parent: parent.map(GroupId),
                title: if w == 0 {
                    Size::default()
                } else {
                    Size::new(w, 1)
                },
                flow: GroupFlow::Shared,
            })
            .collect();
        for (node, &h) in g.nodes.iter_mut().zip(homes) {
            node.group = h.map(GroupId);
        }
        g
    }

    // Input from a fuzz run (fz/1500): a note after a node with a self
    // loop. The loop goes around the side before the node, as in the
    // current core.
    #[test]
    fn the_loops_of_a_node_go_around_the_side_without_its_note() {
        for direction in [Direction::TopDown, Direction::LeftRight] {
            let mut g = sized(&[Size::new(8, 3), Size::new(8, 3)], &[(1, 0), (0, 0)]);
            g.direction = direction;
            g.edges[1].labels.middle = Some(Size::new(5, 1));
            let frame = Frame::of(direction);
            g.nodes[1].beside = Some((End::Node(NodeId(0)), frame.across_side(true)));
            g.nodes[1].ports = Sides::inside_corners(g.nodes[1].size);
            g.nodes[0].ports = Sides::off_corners(g.nodes[0].size);
            assert!(supports(&g));
            let out = layout(&g);
            assert_eq!(out.violations, Vec::new(), "{direction:?}");
            assert_eq!(check(&g, &out), Vec::new(), "{direction:?}");
            // The loop and its label stand before the node.
            let (node, route) = (out.nodes[0], out.edges[1].as_ref().unwrap());
            let label = route.labels.middle.unwrap();
            match direction {
                Direction::TopDown => assert!(label.right() <= node.x),
                _ => assert!(label.bottom() <= node.y),
            }
        }
    }

    // A note beside a group stands in the last rank inside the group, next
    // to its wall, for a group in the graph and for a group with its own
    // direction (a box in its parent part).
    #[test]
    fn a_note_beside_a_group_meets_its_wall() {
        // rv-p5/gen/2952: the loops of a group with a note after it go
        // around its side before it.
        let cases = [
            (false, false, 0),
            (false, true, 0),
            (true, false, 0),
            (true, true, 0),
            (false, true, 2),
            (false, false, 1),
        ];
        for (own, after, loops) in cases {
            let mut g = grouped(3, &[(0, 1)], &[(None, 4)], &[Some(0), Some(0), None]);
            g.edges.push(Edge {
                from: End::Node(NodeId(2)),
                to: End::Group(GroupId(0)),
                ..g.edges[0].clone()
            });
            for k in 0..loops {
                g.edges.push(Edge {
                    from: End::Group(GroupId(0)),
                    to: End::Group(GroupId(0)),
                    labels: EdgeLabels {
                        middle: (k == 0).then(|| Size::new(4, 1)),
                        ..EdgeLabels::default()
                    },
                    ..g.edges[0].clone()
                });
            }
            let side = Frame::of(g.direction).across_side(after);
            g.nodes[2].beside = Some((End::Group(GroupId(0)), side));
            g.nodes[2].ports = Sides::inside_corners(g.nodes[2].size);
            if own {
                g.groups[0].flow = GroupFlow::Own(Direction::LeftRight);
            }
            assert!(supports(&g), "own: {own}, after: {after}, loops: {loops}");
            let out = layout(&g);
            let case = format!("own: {own}, after: {after}, loops: {loops}");
            assert_eq!(out.violations, Vec::new(), "{case}");
            assert_eq!(check(&g, &out), Vec::new(), "{case}");
            // The note stands beside the frame.
            let (frame, note) = (out.groups[0].rect, out.nodes[2]);
            assert!(
                note.y >= frame.y && note.bottom() <= frame.bottom(),
                "{case}"
            );
        }
    }

    // Input from a fuzz run (fz/0, fz/1004): labels on more loops of a
    // node, and start and end labels on a loop. The start labels stand
    // under the box, the other labels after the outermost loop.
    #[test]
    fn the_loops_of_a_node_have_room_for_their_labels() {
        for direction in [Direction::TopDown, Direction::LeftRight] {
            for note in [false, true] {
                let sizes = [Size::new(5, 3), Size::new(5, 3), Size::new(4, 3)];
                let mut g = sized(&sizes, &[(0, 0), (0, 0), (0, 1), (2, 0)]);
                g.direction = direction;
                g.edges[0].labels = EdgeLabels {
                    start: Some(Size::new(1, 1)),
                    middle: Some(Size::new(4, 1)),
                    end: Some(Size::new(4, 1)),
                };
                g.edges[1].labels.start = Some(Size::new(2, 1));
                g.edges[1].labels.middle = Some(Size::new(6, 2));
                // A note after the node sends its loops before it.
                let frame = Frame::of(direction);
                g.nodes[2].beside = Some((End::Node(NodeId(0)), frame.across_side(true)));
                g.nodes[2].ports = Sides::inside_corners(g.nodes[2].size);
                if !note {
                    g.nodes.pop();
                    g.edges.pop();
                }
                let ports = |_: usize, size: Size| Some(Sides::off_corners(size));
                g.nodes[0].ports = Sides::off_corners(g.nodes[0].size);
                assert!(widen(&mut g, ports).is_empty());
                assert!(supports(&g));
                let out = layout(&g);
                let case = format!("{direction:?} note: {note}");
                assert_eq!(out.violations, Vec::new(), "{case}");
                assert_eq!(check(&g, &out), Vec::new(), "{case}");
            }
        }
    }

    // Self relationships with cardinalities (ER, class): each loop has a
    // start label and an end label. Two loops with end labels, or many
    // loops, go under the node (`goes_under`).
    #[test]
    fn loops_with_end_labels_go_under_the_node() {
        for direction in [
            Direction::TopDown,
            Direction::BottomUp,
            Direction::LeftRight,
            Direction::RightLeft,
        ] {
            for (loops, ends, note) in [(3, 3, false), (2, 2, true), (8, 1, false)] {
                let mut edges = vec![(0, 0); loops];
                edges.push((0, 1));
                let mut g = sized(&[Size::new(5, 3), Size::new(5, 3), Size::new(4, 3)], &edges);
                g.direction = direction;
                for (k, e) in g.edges.iter_mut().take(loops).enumerate() {
                    e.labels = EdgeLabels {
                        start: Some(Size::new(4, 1)),
                        middle: (k % 2 == 0).then(|| Size::new(9, 1)),
                        end: (k < ends).then(|| Size::new(1 + k, 1)),
                    };
                }
                // A note after the node sends its loops before it.
                let frame = Frame::of(direction);
                g.nodes[2].beside = Some((End::Node(NodeId(0)), frame.across_side(true)));
                g.nodes[2].ports = Sides::inside_corners(g.nodes[2].size);
                g.edges.push(Edge {
                    from: End::Node(NodeId(2)),
                    to: End::Node(NodeId(0)),
                    ..g.edges[loops].clone()
                });
                if !note {
                    g.nodes.pop();
                    g.edges.pop();
                }
                let ports = |_: usize, size: Size| Some(Sides::off_corners(size));
                g.nodes[0].ports = Sides::off_corners(g.nodes[0].size);
                assert!(widen(&mut g, ports).is_empty());
                let case = format!("{direction:?} loops: {loops} ends: {ends} note: {note}");
                assert!(supports(&g), "{case}");
                let out = layout(&g);
                assert_eq!(out.violations, Vec::new(), "{case}");
                assert_eq!(check(&g, &out), Vec::new(), "{case}");
            }
        }
    }

    // A note on each side of a node with self loops (rv-p5/gen/1247): the
    // loops go under the node.
    #[test]
    fn the_loops_of_a_node_between_two_notes_go_under_it() {
        for direction in [Direction::TopDown, Direction::RightLeft] {
            for labelled in [false, true] {
                let sizes = [
                    Size::new(5, 3),
                    Size::new(5, 3),
                    Size::new(4, 3),
                    Size::new(4, 3),
                ];
                let mut g = sized(&sizes, &[(1, 0), (0, 0), (0, 0), (2, 0), (3, 0)]);
                g.direction = direction;
                if labelled {
                    g.edges[1].labels.middle = Some(Size::new(6, 1));
                    g.edges[2].labels.start = Some(Size::new(2, 1));
                }
                for (v, after) in [(2, false), (3, true)] {
                    let side = Frame::of(direction).across_side(after);
                    g.nodes[v].beside = Some((End::Node(NodeId(0)), side));
                    g.nodes[v].ports = Sides::inside_corners(g.nodes[v].size);
                }
                let ports = |_: usize, size: Size| Some(Sides::off_corners(size));
                g.nodes[0].ports = Sides::off_corners(g.nodes[0].size);
                assert!(widen(&mut g, ports).is_empty());
                let case = format!("{direction:?} labels: {labelled}");
                assert!(supports(&g), "{case}");
                let out = layout(&g);
                assert_eq!(out.violations, Vec::new(), "{case}");
                assert_eq!(check(&g, &out), Vec::new(), "{case}");
            }
        }
    }

    // Two notes on one side of a node (classchart.html#12): the first
    // stands next to the node, and the line of the second goes below the
    // rank, as in the current core. The loops of the node go around the
    // other side.
    #[test]
    fn a_second_note_on_one_side_has_a_line_below_the_rank() {
        for direction in [Direction::TopDown, Direction::LeftRight] {
            for (after, loops) in [(false, 0), (true, 0), (false, 2), (true, 3)] {
                let sizes = [
                    Size::new(8, 3),
                    Size::new(8, 3),
                    Size::new(6, 3),
                    Size::new(6, 3),
                ];
                let mut edges = vec![(0, 1), (2, 0), (3, 0)];
                edges.extend(std::iter::repeat_n((0, 0), loops));
                let mut g = sized(&sizes, &edges);
                g.direction = direction;
                // The loops go around the other side, or under the node.
                for (k, e) in g.edges.iter_mut().skip(3).enumerate() {
                    e.labels.start = Some(Size::new(2, 1));
                    e.labels.middle = Some(Size::new(5, 1));
                    e.labels.end = (k > 0).then(|| Size::new(3, 1));
                }
                let side = Frame::of(direction).across_side(after);
                for v in [2, 3] {
                    g.nodes[v].beside = Some((End::Node(NodeId(0)), side));
                    g.nodes[v].ports = Sides::inside_corners(g.nodes[v].size);
                }
                g.nodes[0].ports = Sides::off_corners(g.nodes[0].size);
                let ports = |_: usize, size: Size| Some(Sides::off_corners(size));
                assert!(widen(&mut g, ports).is_empty());
                assert!(supports(&g));
                let out = layout(&g);
                let case = format!("{direction:?} after: {after} loops: {loops}");
                assert_eq!(out.violations, Vec::new(), "{case}");
                assert_eq!(check(&g, &out), Vec::new(), "{case}");
            }
        }
    }

    // A choice glyph (stateDiagram.md#11) has one port cell on each side
    // and does not grow: the lines that its lower side has no cell for
    // meet it on its sides across the ranks.
    #[test]
    fn a_box_with_fixed_ports_takes_lines_on_its_other_sides() {
        for direction in [Direction::TopDown, Direction::LeftRight] {
            let sizes = [
                Size::new(1, 1),
                Size::new(5, 3),
                Size::new(5, 3),
                Size::new(5, 3),
            ];
            let mut g = sized(&sizes, &[(0, 1), (0, 2), (0, 3)]);
            g.direction = direction;
            let one = Span { start: 0, end: 1 };
            g.nodes[0].ports = Sides {
                top: one,
                right: one,
                bottom: one,
                left: one,
            };
            for e in &mut g.edges {
                e.labels.middle = Some(Size::new(3, 1));
            }
            let fixed = g.nodes[0].ports;
            let ports = |v: usize, size: Size| match v {
                0 => Some(fixed),
                _ => Some(Sides::off_corners(size)),
            };
            assert!(widen(&mut g, ports).is_empty());
            assert_eq!(g.nodes[0].size, Size::new(1, 1));
            let out = layout(&g);
            assert_eq!(out.violations, Vec::new(), "{direction:?}");
            assert_eq!(check(&g, &out), Vec::new(), "{direction:?}");
        }
    }

    // A choice glyph with a self loop or a note (rv-p5/gen/1385, 2532):
    // the loop or the note takes one side across the ranks, and the other
    // side takes the lines that the lower side has no cell for.
    #[test]
    fn a_box_with_fixed_ports_and_a_loop_or_a_note_uses_its_free_side() {
        for direction in [Direction::TopDown, Direction::LeftRight] {
            for (looped, note) in [(true, None), (false, Some(false)), (false, Some(true))] {
                let sizes = [
                    Size::new(1, 1),
                    Size::new(5, 3),
                    Size::new(5, 3),
                    Size::new(4, 3),
                ];
                let mut g = sized(&sizes, &[(0, 1), (0, 2), (3, 0)]);
                g.direction = direction;
                let one = Span { start: 0, end: 1 };
                g.nodes[0].ports = Sides::splat(one);
                if looped {
                    g.edges[2].from = End::Node(NodeId(0));
                    g.edges[2].labels.middle = Some(Size::new(3, 1));
                    g.nodes.pop();
                }
                if let Some(after) = note {
                    let side = Frame::of(direction).across_side(after);
                    g.nodes[3].beside = Some((End::Node(NodeId(0)), side));
                    g.nodes[3].ports = Sides::inside_corners(g.nodes[3].size);
                }
                let fixed = g.nodes[0].ports;
                let ports = |v: usize, size: Size| match v {
                    0 => Some(fixed),
                    _ => Some(Sides::off_corners(size)),
                };
                let case = format!("{direction:?} loop: {looped} note: {note:?}");
                assert!(widen(&mut g, ports).is_empty(), "{case}");
                let out = layout(&g);
                assert_eq!(out.violations, Vec::new(), "{case}");
                assert_eq!(check(&g, &out), Vec::new(), "{case}");
            }
        }
    }

    // The regions of a `Row` group (stateDiagram.md#14) stand side by
    // side, with the same ranks and a divider between each two.
    #[test]
    fn the_regions_of_a_row_group_stand_side_by_side() {
        let groups = [(None, 6), (Some(0), 0), (Some(0), 0), (Some(0), 0)];
        let homes = [Some(1), Some(1), Some(2), Some(2), Some(2), Some(3)];
        let mut g = grouped(6, &[(0, 1), (2, 3), (3, 4)], &groups, &homes);
        g.groups[0].flow = GroupFlow::Row;
        assert!(supports(&g));
        let out = layout(&g);
        assert_eq!(out.violations, Vec::new());
        assert_eq!(check(&g, &out), Vec::new());
        let regions = &out.groups[1..];
        assert!(regions.windows(2).all(|w| w[0].rect.y == w[1].rect.y
            && w[0].rect.bottom() == w[1].rect.bottom()
            && w[0].rect.right() < w[1].rect.x));
        assert_eq!(out.groups[0].dividers.len(), 2);
    }

    // Input from a fuzz run (fz/10): the node before an empty group had
    // its line across the group to a node in the group after it.
    #[test]
    fn a_line_goes_around_a_group_beside_its_end() {
        let mut g = grouped(2, &[(1, 0)], &[(None, 30), (None, 0)], &[Some(1), None]);
        g.direction = Direction::BottomUp;
        let out = layout(&g);
        assert_eq!(foreign_frames(&g, &out), Vec::new());
        assert_eq!(out.violations, Vec::new());
    }

    // Input from a fuzz run (fz/10): the group G1 after G2 in the order
    // of the groups put G2 between G0 and the edge G0 -> G1.
    #[test]
    fn a_group_does_not_stand_between_two_groups_of_one_edge() {
        let mut g = grouped(1, &[], &[(None, 30), (None, 0), (None, 0)], &[Some(2)]);
        g.direction = Direction::BottomUp;
        let mut e = graph(2, &[(0, 1)]).edges[0].clone();
        (e.from, e.to) = (End::Group(GroupId(0)), End::Group(GroupId(1)));
        g.edges = vec![e];
        let out = layout(&g);
        assert_eq!(foreign_frames(&g, &out), Vec::new());
    }

    // Input from the proptest: lines to the box of a group with its own
    // direction met the node on the side of its self loop. `widen` took
    // the sides of the whole graph, not the sides of the part.
    #[test]
    fn a_node_grows_for_its_lines_to_the_box_of_a_part() {
        let mut g = grouped(2, &[], &[(None, 0)], &[None, None]);
        g.direction = Direction::BottomUp;
        g.groups[0].flow = GroupFlow::Own(Direction::TopDown);
        for (v, n) in g.nodes.iter_mut().enumerate() {
            n.size = Size::new(3, 3);
            let one = Span { start: 1, end: 2 };
            let none = Span { start: 0, end: 0 };
            n.ports = Sides {
                top: one,
                bottom: one,
                left: if v == 0 { one } else { none },
                right: if v == 0 { one } else { none },
            };
        }
        let (gr, n0, n1) = (
            End::Group(GroupId(0)),
            End::Node(NodeId(0)),
            End::Node(NodeId(1)),
        );
        let base = graph(2, &[(0, 1)]).edges[0].clone();
        for (from, to, visible) in [
            (gr, gr, false),
            (gr, gr, false),
            (gr, gr, false),
            (gr, n0, true),
            (gr, n1, false),
            (gr, n1, false),
            (n0, gr, true),
            (gr, n0, false),
            (n0, n0, true),
            (gr, n0, true),
            (gr, n1, false),
            (gr, gr, false),
            (gr, gr, false),
            (n1, gr, false),
            (n0, n0, false),
        ] {
            g.edges.push(Edge {
                from,
                to,
                visible,
                ..base.clone()
            });
        }
        g.edges[6].labels.middle = Some(Size::new(1, 1));
        g.edges[9].marks.end = Some(MarkKind(1));
        assert!(supports(&g));
        widen(&mut g, |v, size| {
            Some(if v == 0 {
                Sides::off_corners(size)
            } else {
                Sides::rank_sides(size, Direction::BottomUp)
            })
        });
        let out = layout(&g);
        assert_eq!(out.violations, Vec::new());
        assert_eq!(check(&g, &out), Vec::new());
    }

    /// Each group has walls in each rank of its frame, so deep groups
    /// give a number of units near the square of the depth. A group
    /// deeper than `MAX_DEPTH` stands in a shallower group.
    #[test]
    fn deep_groups_stand_at_the_greatest_depth() {
        let nest = |depth: usize| {
            let groups: Vec<(Option<usize>, usize)> =
                (0..depth).map(|g| (g.checked_sub(1), 0)).collect();
            grouped(2, &[(0, 1)], &groups, &[Some(depth - 1), Some(depth - 1)])
        };
        assert!(supports(&nest(MAX_DEPTH)));
        assert_eq!(unsupported(&nest(MAX_DEPTH + 1)), Err("deep groups"));
        let (g, dropped) = supported(&nest(MAX_DEPTH + 5));
        assert!(supports(&g));
        assert_eq!(dropped, Vec::new());
        assert_eq!(g.groups[MAX_DEPTH + 4].parent, Some(GroupId(MAX_DEPTH - 2)));
        assert_eq!(g.groups[MAX_DEPTH - 1].parent, Some(GroupId(MAX_DEPTH - 2)));
    }

    /// A label without a place is a footnote, and a note without a place
    /// is an ordinary node: the layout keeps each text.
    #[test]
    fn a_part_without_a_place_changes_and_keeps_its_text() {
        // A label on an invisible edge, and a loop of a note
        let mut g = sized(&[Size::new(5, 3); 3], &[(0, 1), (2, 0), (2, 2)]);
        g.edges[0].visible = false;
        g.edges[0].labels.middle = Some(Size::new(3, 1));
        g.nodes[2].beside = Some((End::Node(NodeId(0)), Side::Right));
        assert!(!supports(&g));
        let mut laid = g.clone();
        let out = try_layout(&mut laid, |_, size| Sides::off_corners(size), |_| None);
        assert_eq!(out.violations, Vec::new());
        assert_eq!(laid.nodes[2].beside, None);
        let footnotes: Vec<_> = out
            .fallbacks
            .iter()
            .map(|f| (f.edge, f.place, f.note))
            .collect();
        assert_eq!(footnotes, [(EdgeId(0), Place::Middle, Some(1))]);
    }

    // Input from a fuzz run (fz/143): the loop of an empty group had no
    // row inside the frame to come back in.
    #[test]
    fn an_empty_group_has_room_for_its_loops() {
        for labels in [false, true] {
            let mut g = grouped(1, &[], &[(None, 0)], &[None]);
            let mut e = graph(2, &[(0, 1)]).edges[0].clone();
            (e.from, e.to) = (End::Group(GroupId(0)), End::Group(GroupId(0)));
            e.labels.middle = labels.then(|| Size::new(4, 2));
            // The labels of two loops stand one over the other.
            g.edges = vec![e.clone(), e];
            for direction in [Direction::TopDown, Direction::LeftRight] {
                g.direction = direction;
                // An empty group, then a group with a member
                for member in [None, Some(0)] {
                    g.nodes[0].group = member.map(GroupId);
                    let out = layout(&g);
                    assert_eq!(out.violations, Vec::new(), "labels: {labels}");
                    assert!(out.edges.iter().all(Option::is_some));
                    assert_eq!(check(&g, &out), Vec::new());
                }
            }
            let out = layout(&g);
            assert_eq!(out.violations, Vec::new(), "labels: {labels}");
            assert!(out.edges.iter().all(Option::is_some));
            assert_eq!(check(&g, &out), Vec::new());
        }
    }

    // Input from a fuzz run (fz/102): in a right-left layout, the label of
    // the loop of a group was longer than the rank of the members.
    #[test]
    fn the_rank_of_a_group_loop_label_holds_it() {
        let mut g = grouped(1, &[], &[(None, 0)], &[Some(0)]);
        g.direction = Direction::RightLeft;
        let mut e = graph(2, &[(0, 1)]).edges[0].clone();
        (e.from, e.to) = (End::Group(GroupId(0)), End::Group(GroupId(0)));
        e.labels.middle = Some(Size::new(15, 1));
        g.edges = vec![e];
        let out = layout(&g);
        assert_eq!(out.violations, Vec::new());
        assert_eq!(check(&g, &out), Vec::new());
    }

    // Input from a fuzz run (fz/2460): the second loop of a group had no
    // row to come back in, in the one row of the rank before its bottom.
    #[test]
    fn a_group_has_a_row_for_each_loop() {
        let mut g = grouped(1, &[], &[(None, 0), (Some(0), 0)], &[None]);
        let mut e = graph(2, &[(0, 1)]).edges[0].clone();
        (e.from, e.to) = (End::Group(GroupId(0)), End::Group(GroupId(0)));
        g.edges = vec![e.clone(), e];
        let out = layout(&g);
        assert_eq!(out.violations, Vec::new());
        assert_eq!(check(&g, &out), Vec::new());
    }

    // Input from a fuzz run (fz/380): an edge between two groups, each in
    // the ranks of the other, had no route.
    #[test]
    fn an_edge_between_two_groups_in_each_others_ranks_has_a_route() {
        // 0 and 1 in group 0, 2 in group 1: 0 -> 2 -> 1
        let mut g = grouped(
            3,
            &[(0, 2), (2, 1)],
            &[(None, 0), (None, 0)],
            &[Some(0), Some(0), Some(1)],
        );
        let mut e = g.edges[0].clone();
        (e.from, e.to) = (End::Group(GroupId(1)), End::Group(GroupId(0)));
        e.labels.middle = Some(Size::new(3, 1));
        g.edges.push(e);
        let out = layout(&g);
        assert!(out.edges[2].is_some());
        assert_eq!(out.violations, Vec::new());
        assert_eq!(check(&g, &out), Vec::new());
    }

    /// The samples of the graph plugins through the layered layout.
    /// A debug build checks each layout (`debug_assert_sound`).
    #[test]
    fn the_samples_obey_the_rules() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/");
        const SAMPLES: &[&str] = &[
            "01_flowchart.mmd",
            "03_class.mmd",
            "04_state.mmd",
            "05_er.mmd",
            "21_requirement.mmd",
        ];
        for name in SAMPLES {
            let text = std::fs::read_to_string(format!("{root}{name}")).unwrap();
            let before = USED.with(std::cell::Cell::get);
            crate::render(&text).unwrap();
            let used = USED.with(std::cell::Cell::get) > before;
            assert!(used, "{name} does not use the layered layout");
        }
    }

    /// The inputs of the P5 review: a choice glyph (fixed ports) with a
    /// note, a self loop or labels. Its sides across the ranks hold the
    /// note or the loop, so they have no room for more lines. A debug
    /// build checks that each broken rule is reported (`debug_assert_sound`).
    #[test]
    fn a_choice_with_a_note_or_a_loop_breaks_no_rule_silently() {
        const INPUTS: &[&str] = &[
            // rv-p5/gen/720
            "stateDiagram-v2\n  s1 --> s0 : EvPressed\n  note right of s1 : n5\n  note left of s1 : n4\n  s1 --> [*] : a longer label\n  state s1 <<choice>>\n",
            // rv-p5/gen/2743
            "stateDiagram-v2\n  direction LR\n  s3 --> s3 : EvPressed\n  s0 --> [*] : a longer label\n  s0 --> s0\n  s0 --> s2 : go\n  state s0 <<choice>>\n",
            // rv-p5/gen/2532
            "stateDiagram-v2\n  direction TB\n  s0 --> s4 : go\n  s0 --> s3\n  s1 --> s3 : go\n  note left of s0\n    line one\n    line 2\n  end note\n  state s0 <<choice>>\n  state s2 <<fork>>\n",
        ];
        for input in INPUTS {
            crate::render(input).unwrap();
        }
    }

    /// rv-p5/gen/1493: a start glyph in a group with its own direction.
    /// `widen` takes all its lines on each rank side, a bound that the
    /// glyph cannot meet, but the part has fewer lines on a side: the
    /// layered layout lays it out.
    #[test]
    fn a_glyph_in_a_part_uses_the_layered_layout() {
        let input = "stateDiagram-v2\n  direction LR\n  state C0 {\n    direction TB\n    [*] --> [*] : EvPressed\n    state C1 {\n      C0 --> C0 : go\n      s2 --> s0\n      [*] --> s0\n      C1 --> C1 : a longer label\n    }\n    [*] --> s1 : go\n    C1 --> [*]\n  }\n  C0 --> s1 : x\\ny\n  s1 --> C0 : EvPressed\n  C1 --> [*] : EvPressed\n";
        let before = USED.with(std::cell::Cell::get);
        let mut diagnostics = crate::core::Diagnostics::default();
        let config = crate::core::RenderConfig::default();
        crate::plugins::orchestrator::Orchestrator::all_plugins(config)
            .process_with(input, &mut diagnostics)
            .unwrap();
        assert!(USED.with(std::cell::Cell::get) > before);
        assert!(diagnostics.items().is_empty(), "{diagnostics:?}");
    }

    /// A choice with more lines on a side than its glyph has cells (or a
    /// note on each side) is a box with the glyph as its text: the
    /// layered layout lays it out.
    #[test]
    fn a_crowded_choice_is_a_box() {
        let inputs = [
            // rv-p5/gen/2400
            "stateDiagram-v2\n  direction LR\n  s0 --> s0\n  s1 --> s1\n  s0 --> s0 : go\n  state s0 <<choice>>\n",
            // rv-p5/gen/2476
            "stateDiagram-v2\n  s2 --> s2 : a longer label\n  s1 --> s1 : a longer label\n  s1 --> s1 : EvPressed\n  state s1 <<choice>>\n",
            // rv-p5/gen/470
            "stateDiagram-v2\n  direction TB\n  s5 --> s5 : x\\ny\n  s0 --> s0 : a longer label\n  state C0 {\n    direction TB\n    state C1 {\n      direction LR\n      s2 --> s0\n    }\n  }\n  s0 --> s0 : x\\ny\n  state s0 <<choice>>\n  state s6 <<choice>>\n",
            // rv-p5/gen/1686
            "stateDiagram-v2\n  direction RL\n  s0 --> s0\n  s0 --> s0 : a longer label\n  s1 --> s0 : a longer label\n  s1 --> s0 : go\n  state s0 <<choice>>\n",
            // rv-p5/gen/2543
            "stateDiagram-v2\n  direction LR\n  s1 --> s1\n  note left of s1 : n4\n  s1 --> s1 : EvPressed\n  note left of s1\n    line one\n    line 2\n  end note\n  state s1 <<choice>>\n",
            // rv-p5/gen/2743
            "stateDiagram-v2\n  direction LR\n  s3 --> s3 : EvPressed\n  s0 --> [*] : a longer label\n  s0 --> s0\n  s0 --> s2 : go\n  state s0 <<choice>>\n",
            // rv-p5/gen/720
            "stateDiagram-v2\n  s1 --> s0 : EvPressed\n  note right of s1 : n5\n  note left of s1 : n4\n  s1 --> [*] : a longer label\n  state s1 <<choice>>\n",
        ];
        let styles = [
            (crate::core::CharacterSet::Unicode, "◇"),
            (crate::core::CharacterSet::Ascii, "<>"),
        ];
        for (input, (style, glyph)) in inputs
            .into_iter()
            .flat_map(|i| styles.into_iter().map(move |s| (i, s)))
        {
            let before = USED.with(std::cell::Cell::get);
            let mut diagnostics = crate::core::Diagnostics::default();
            let config = crate::core::RenderConfig {
                style,
                ..Default::default()
            };
            let output = crate::plugins::orchestrator::Orchestrator::all_plugins(config)
                .process_with(input, &mut diagnostics)
                .unwrap();
            assert!(USED.with(std::cell::Cell::get) > before, "{input}");
            assert!(diagnostics.items().is_empty(), "{diagnostics:?}\n{output}");
            assert!(output.contains(glyph), "{output}");
        }
    }

    /// rv-p6/c1, c3: a crowded choice in a part with its own direction is
    /// a box too, with each loop and its label.
    #[test]
    fn a_crowded_choice_in_a_part_is_a_box() {
        let head = "stateDiagram-v2\n  state C {\n    direction LR\n    state k <<choice>>\n    a --> k\n    k --> b\n";
        for labels in [&["one", "two"][..], &["one", "two", "three"]] {
            let loops: String = labels
                .iter()
                .map(|l| format!("    k --> k : {l}\n"))
                .collect();
            let input = format!("{head}{loops}  }}\n");
            let mut diagnostics = crate::core::Diagnostics::default();
            let config = crate::core::RenderConfig::default();
            let output = crate::plugins::orchestrator::Orchestrator::all_plugins(config)
                .process_with(&input, &mut diagnostics)
                .unwrap();
            assert!(diagnostics.items().is_empty(), "{diagnostics:?}\n{output}");
            for label in labels {
                assert!(output.contains(label), "{label}\n{output}");
            }
        }
    }

    /// rv-p6/i1: the label of an invisible link is a footnote that names
    /// the link. It is valid input: no warning.
    #[test]
    fn the_label_of_an_invisible_link_is_a_named_footnote() {
        let input = "flowchart LR\n  A ~~~|hidden text| B\n  B --> C\n";
        let mut diagnostics = crate::core::Diagnostics::default();
        let config = crate::core::RenderConfig::default();
        let output = crate::plugins::orchestrator::Orchestrator::all_plugins(config)
            .process_with(input, &mut diagnostics)
            .unwrap();
        assert!(diagnostics.items().is_empty(), "{diagnostics:?}\n{output}");
        assert!(output.contains("[1] A to B: hidden text"), "{output}");
    }

    /// The inputs of the P4 review: each edge gets a legal route, through
    /// the layered layout. The only failure may be a reported line across
    /// a group of neither end.
    #[test]
    fn the_review_inputs_have_no_failures() {
        use crate::core::{CharacterSet, Diagnostics, DiamondStyle, RenderConfig};
        use crate::plugins::orchestrator::Orchestrator;
        const INPUTS: &[&str] = &[
        // note
        "classDiagram\n  class Alpha {\n    +int x\n    +foo() void\n  }\n  Alpha --> Beta\n  note for Alpha \"note\"\n",
            // fz474
            "flowchart TD\n  n3\n  n4[\"word word \"]\n  n5((n5))\n  n7((n7))\n  subgraph G0\n    n0{n0 q}\n    n1[\"word word word word \"]\n    n2[\"word \"]\n    n6\n  end\n  n2 ==> n7\n  n6 ==> n3\n  n7 ---|lab | n0\n  n7 -.-> n6\n  n7 ==> n0\n  n6 --> n5\n  n1 --> n1\n  n4 -.->|lab lab lab | n0\n  n5 --o n6\n  G0 -.-> n7\n  n1 ==> n2\n  n5 ~~~ n4\n",
            // fz2862
            "flowchart BT\n  n1((n1))\n  n3[\"word word \"]\n  subgraph G0\n    direction TB\n    n0{n0 q}\n    n2[\"word word word \"]\n    n4((n4))\n    n5{n5 q}\n  end\n  n0 -->|lab lab lab | n3\n  n1 --> n3\n  n3 ==> n5\n  n0 ==> n0\n  n4 --o|lab lab | n0\n  n2 ==>|lab lab lab | n3\n  n4 --> n0\n  n1 ~~~ G0\n  n2 ==> n2\n  n4 --o|lab lab | n1\n",
            // fz1083
            "flowchart RL\n  n0((n0))\n  n1((n1))\n  n2{n2 q}\n  n7((n7))\n  subgraph G0\n    n4((n4))\n    n6\n    subgraph G1\n      n3\n      n5{n5 q}\n      n8((n8))\n    end\n  end\n  n4 --> n7\n  n0 --> n1\n  n5 ~~~ n6\n  n3 ~~~ n2\n  n0 --- n4\n  n7 ~~~ n5\n  n4 ~~~ n4\n  n1 ==> n8\n  n7 --> G0\n  n7 -->|lab lab lab | n6\n  n7 -.->|lab | n2\n",
            // fz2955: the ranks of a part with a group of its own
            // direction are not those of the whole graph (`layout_grown`).
            "flowchart RL\n  n3\n    subgraph G3\n      direction TB\n    end\n  G3 ~~~ n6\n  n6 ==> n3\n  n3 --> n4\n  n4 --> G3\n",
            // fz730: four lines into the box of a group of its own direction
            "stateDiagram-v2\n  s0\n    state C1 {\n    }\n  s1 --> C1 : a longer label\n  C1 --> s0 : a longer label\n  s0 --> C1\n  s1 --> C1\n",
            // fz2557: the same in a right-left graph: the frame grows its rows.
            "flowchart RL\n  subgraph G1 [Title Title Title ]\n    direction BT\n  end\n  n1 ==> G1\n  G1 --o n1\n  n1 -.-> G1\n  G0 --o G1\n",
            // fz706
            "stateDiagram-v2\n  direction LR\n  s1\n  [*] --> s1\n  state C0 {\n    s5\n    s6\n  }\n  state C1 {\n    s2\n    s3\n    s4\n    [*] --> s2\n    state C2 {\n      s0\n      [*] --> s0\n    }\n  }\n  C1 --> s6 : a longer label\n  s2 --> C2\n  s2 --> s4 : go\n",
        ];
        for input in INPUTS {
            let before = USED.with(std::cell::Cell::get);
            let mut diagnostics = Diagnostics::default();
            let config = RenderConfig::new(CharacterSet::default(), DiamondStyle::default());
            Orchestrator::all_plugins(config)
                .process_with(input, &mut diagnostics)
                .unwrap();
            assert!(USED.with(std::cell::Cell::get) > before, "{input}");
            // A line across a group of neither end is a reported failure
            // (see `foreign_frames`); each other failure is a defect.
            let defects: Vec<_> = diagnostics
                .items()
                .iter()
                .filter(|d| !d.reason.ends_with("rule GroupFrame"))
                .collect();
            assert_eq!(defects, Vec::<&crate::core::Diagnostic>::new(), "{input}");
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
        println!("| file | nodes | edges | units | crossings | broken rules | size | simplex ms | order ms | P1 ms | P2 ms | check ms |");
        println!("|---|---|---|---|---|---|---|---|---|---|---|---|");
        for f in files {
            let mut graph = corpus_graph(&std::fs::read_to_string(&f).unwrap());
            for node in &mut graph.nodes {
                node.ports = Sides::rank_sides(node.size, graph.direction);
            }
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
                "| {} | {} | {} | {} | {} | {} | {}x{} | {:.1} | {:.1} | {:.1} | {:.1} | {:.0} |",
                f.file_stem().unwrap().to_string_lossy(),
                graph.nodes.len(),
                graph.edges.len(),
                units,
                crossings,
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
