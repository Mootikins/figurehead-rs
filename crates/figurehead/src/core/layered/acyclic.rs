//! Stage 1: remove the cycles.

use super::frame::Frame;
use crate::core::graph::{
    turned, Edge, EdgeId, EdgeLabels, End, Graph, GroupFlow, GroupId, MarkKind, NodeId, Side, Size,
    NEAR_END,
};

/// An edge of the graph without cycles. `from` and `to` are node indices.
/// A reversed edge goes from the `to` end of its graph edge to the `from` end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DagEdge {
    pub from: usize,
    pub to: usize,
    pub edge: EdgeId,
    pub reversed: bool,
    /// The least number of ranks from `from` to `to`: 2 for an edge with
    /// a middle label, so that the label has a rank between the ends
    pub minlen: usize,
    /// The size of each label across the ranks and along the ranks. The
    /// start and the end are those of the graph edge, also when the edge
    /// is reversed.
    pub labels: EdgeLabels<(usize, usize)>,
    /// False: the edge takes part in the ranks and the order, but it has no line
    pub visible: bool,
    /// The look of the line, if it may share cells with another line of
    /// the same look and the same end (see `Edge::shares`). A second edge
    /// with the same two ends never shares: the reader must see both.
    pub share: Option<Look>,
    /// True for an edge between a group and a part of it: it meets the
    /// border of the group from inside
    pub inner: bool,
    /// The group of an edge to a group that goes to a member of the group
    /// in the ranks: its route stops where it meets the frame
    pub cut: Option<usize>,
}

/// The style, the start mark and the end mark of a line
pub(crate) type Look = (u8, Option<MarkKind>, Option<MarkKind>);

impl DagEdge {
    /// The start or end label at the upper end of the edge (`upper`) or at
    /// its lower end, as (across, along)
    pub fn label_at(&self, upper: bool) -> Option<(usize, usize)> {
        if upper != self.reversed {
            self.labels.start
        } else {
            self.labels.end
        }
    }

    /// The node at the `to` end of the graph edge
    pub fn target(&self) -> usize {
        if self.reversed {
            self.from
        } else {
            self.to
        }
    }
}

/// The groups of the graph. The rank nodes are the graph nodes, then a
/// top unit and a bottom unit for each group: the top border and the
/// bottom border of its frame stand in their ranks. Nesting links keep the
/// top unit of a group before its members, and its bottom unit after them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Nest {
    /// The number of graph nodes
    pub nodes: usize,
    /// The parent group of each group
    pub parent: Vec<Option<usize>>,
    /// The container of each rank node: a group, or `parent.len()` for the
    /// top level. A top or bottom unit is in its own group.
    pub home: Vec<usize>,
    /// The title size of each group, in the drawing
    pub title: Vec<Size>,
    /// The (from, to) rank nodes of each nesting link
    pub links: Vec<(usize, usize)>,
    /// The gap between a wall and the members of its group
    pub padding: usize,
    /// True: the title stands on the left wall (a left-right layout), not
    /// on the border of the top unit
    pub title_on_wall: bool,
    /// True: the title is at the bottom unit, not at the top unit (the
    /// rank order goes up or left in the drawing)
    pub title_at_bottom: bool,
    /// True for a `Row` group: its child groups (the regions) stand side
    /// by side, with the same first and last rank
    pub row: Vec<bool>,
}

impl Nest {
    pub fn top(&self, g: usize) -> usize {
        self.nodes + 2 * g
    }

    pub fn bottom(&self, g: usize) -> usize {
        self.nodes + 2 * g + 1
    }

    /// The group of a top or bottom unit, and true for a top unit
    pub fn border(&self, u: usize) -> Option<(usize, bool)> {
        let k = u.checked_sub(self.nodes)?;
        (k < 2 * self.parent.len()).then_some((k / 2, k % 2 == 0))
    }

    /// True if unit container `c` is group `g` or inside it
    pub fn within(&self, c: usize, g: usize) -> bool {
        self.up(c).any(|d| d == g)
    }

    /// The unit at whose border the title of group `g` stands
    pub fn title_unit(&self, g: usize) -> usize {
        if self.title_at_bottom {
            self.bottom(g)
        } else {
            self.top(g)
        }
    }

    /// The containers from `c` up to the top level, `c` first
    pub fn up(&self, c: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(c), |&c| self.parent.get(c).copied().flatten())
    }
}

/// A note: a node in the rank of its target, next to it in the order,
/// with a line across to it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Note {
    pub node: usize,
    pub target: usize,
    /// True: the note stands after its target in the order
    pub after: bool,
    /// The edge from the note to its target
    pub edge: EdgeId,
    /// The group of a note beside a group. Its target is the bottom unit
    /// of the group here, and a wall unit of the group after `normalize`:
    /// the note stands in the last rank inside the group.
    pub group: Option<usize>,
}

/// The output of stage 1: a graph with no cycle
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dag {
    /// The size of each rank node across the ranks: the width of a node in
    /// a top-down layout, its height in a left-right layout. A top or a
    /// bottom unit has one cell for each edge that ends on it.
    pub width: Vec<usize>,
    /// The port cells of each graph node on its lower side and on its
    /// upper side, and on its side before and after it across the ranks
    pub cells: Vec<[usize; 4]>,
    /// The gap between two nodes in one rank
    pub gap: usize,
    pub edges: Vec<DagEdge>,
    pub nest: Nest,
    /// The edges to a group that cannot meet its border: they have no route.
    pub unranked: Vec<EdgeId>,
    pub notes: Vec<Note>,
    /// The self loops (see `Loop`). The loops of a node with an end label
    /// come last: the last loop goes outermost, where its end label has
    /// room next to its end.
    pub loops: Vec<Loop>,
}

/// A self loop: (unit, edge, the sizes of its labels across and along the
/// ranks)
pub(crate) type Loop = (usize, EdgeId, EdgeLabels<(usize, usize)>);

/// True if a loop with an end label of a node with `ends` such loops and
/// `loops` loops goes under the node: from a port of its lower side and
/// back in at another, with its labels beside the two ports. Only the
/// outermost loop around the side has room for an end label, and only
/// near its end (see `NEAR_END`).
pub(crate) fn goes_under(ends: usize, loops: usize) -> bool {
    ends > 1 || loops > NEAR_END
}

/// The cells between the two ports of a loop under its node: its middle
/// label and a free cell, then its end label next to the second port
pub(crate) fn between(end: usize, middle: Option<usize>) -> usize {
    end + middle.map_or(0, |m| m + 1)
}

/// For each loop of `loops`: true if it goes under its node (see
/// `goes_under`). Each loop of a node with a note on each side goes
/// under it. `nodes`: the number of graph nodes.
pub(crate) fn under(loops: &[Loop], nodes: usize, notes: &[Note]) -> Vec<bool> {
    let mut counts: std::collections::HashMap<usize, (usize, usize)> = Default::default();
    for (u, _, labels) in loops {
        let c = counts.entry(*u).or_default();
        c.0 += usize::from(labels.end.is_some());
        c.1 += 1;
    }
    let mut sides: std::collections::HashMap<usize, [bool; 2]> = Default::default();
    for note in notes.iter().filter(|n| n.group.is_none()) {
        sides.entry(note.target).or_default()[usize::from(note.after)] = true;
    }
    loops
        .iter()
        .map(|(u, _, labels)| {
            let (ends, all) = counts[u];
            let boxed = sides.get(u) == Some(&[true, true]);
            *u < nodes && (boxed || (labels.end.is_some() && goes_under(ends, all)))
        })
        .collect()
}

/// Reverse the edges that close a cycle in a depth-first search.
///
/// The edges between nodes come first. An edge to a group ends at the top
/// unit of the group (or starts at its bottom unit); it takes the direction
/// that closes no cycle with the edges before it and the nesting links.
/// The nesting links alone have no cycle, so a cycle needs such an edge.
// shortcut: self loops, notes and an edge between a group and its own
// member take no part; phase P4 adds the self loops and the notes.
pub(crate) fn acyclic(graph: &Graph) -> Dag {
    let frame = Frame::of(graph.direction);
    let nodes = graph.nodes.len();
    let groups = graph.groups.len();
    let parent: Vec<Option<usize>> = graph.groups.iter().map(|g| g.parent.map(|p| p.0)).collect();
    let nest = {
        let mut home: Vec<usize> = (0..nodes)
            .map(|v| graph.group_of(NodeId(v)).map_or(groups, |g| g.0))
            .collect();
        home.extend((0..groups).flat_map(|g| [g, g]));
        let mut nest = Nest {
            nodes,
            parent,
            home,
            title: graph.groups.iter().map(|g| g.title).collect(),
            links: Vec::new(),
            padding: graph.spacing.padding,
            title_on_wall: frame.across_y,
            title_at_bottom: frame.flip,
            row: graph
                .groups
                .iter()
                .map(|g| g.flow == GroupFlow::Row)
                .collect(),
        };
        let mut empty = vec![true; groups];
        for u in 0..nodes {
            let c = nest.home[u];
            if c < groups {
                nest.links.push((nest.top(c), u));
                nest.links.push((u, nest.bottom(c)));
                empty[c] = false;
            }
        }
        for g in 0..groups {
            if let Some(p) = nest.parent[g] {
                nest.links.push((nest.top(p), nest.top(g)));
                nest.links.push((nest.bottom(g), nest.bottom(p)));
                empty[p] = false;
            }
        }
        for (g, _) in empty.iter().enumerate().filter(|e| *e.1) {
            nest.links.push((nest.top(g), nest.bottom(g)));
        }
        nest
    };
    let unit = |end: End, to: bool| match end {
        End::Node(v) => v.0,
        End::Group(g) if to => nest.top(g.0),
        End::Group(g) => nest.bottom(g.0),
    };
    // The rank nodes of the ends of an edge, in its own direction. An edge
    // from a group to a part of it starts at the top unit; an edge from a
    // part to its group ends at the bottom unit.
    let ends_of = |e: &Edge| match (e.from, e.to) {
        (End::Group(g), inner) if graph.inside(inner, g) => (nest.top(g.0), unit(inner, true)),
        (inner, End::Group(g)) if graph.inside(inner, g) => (unit(inner, false), nest.bottom(g.0)),
        (from, to) => (unit(from, false), unit(to, true)),
    };

    // The notes and their edges (see `supports`). A note on a side across
    // the ranks stands next to its target in the order; a note on a side
    // along the ranks is a node in the rank before or after its target,
    // with an ordinary edge.
    let across = |side: Side| (side == Side::Top || side == Side::Bottom) == frame.across_y;
    let note = |end: End| matches!(end, End::Node(v) if graph.note(v).is_some_and(|(_, side)| across(side)));
    // The note edges along the ranks, and true if the note is after its target
    let along: Vec<(EdgeId, bool)> = graph
        .edges
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let End::Node(v) = e.from else { return None };
            let (_, side) = graph.note(v).filter(|n| !across(n.1))?;
            Some((EdgeId(i), side == frame.lower))
        })
        .collect();
    let notes: Vec<Note> = graph
        .edges
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let End::Node(v) = e.from else {
                return None;
            };
            let (_, side) = graph.note(v).filter(|n| across(n.1))?;
            let (target, group) = match e.to {
                End::Node(t) => (t.0, None),
                End::Group(g) => (nest.bottom(g.0), Some(g.0)),
            };
            Some(Note {
                node: v.0,
                target,
                after: matches!(side, Side::Right | Side::Bottom),
                edge: EdgeId(i),
                group,
            })
        })
        .collect();

    // The edges between nodes, by a depth-first search
    let plain: Vec<(usize, usize, EdgeId)> = graph
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| !note(e.from) && !note(e.to))
        .filter_map(|(i, e)| match (e.from, e.to) {
            (End::Node(a), End::Node(b)) if a != b => Some((a.0, b.0, EdgeId(i))),
            _ => None,
        })
        .collect();
    let pairs: Vec<(usize, usize)> = plain.iter().map(|&(a, b, _)| (a, b)).collect();
    let mut turned = turned(nodes, &pairs);
    // A note along the ranks stands on its side: the edge from the note
    // goes back to a target before it. The note has no other edge, so this
    // closes no cycle.
    for (t, &(_, _, edge)) in turned.iter_mut().zip(&plain) {
        if let Some(&(_, after)) = along.iter().find(|a| a.0 == edge) {
            *t = after;
        }
    }
    let mut oriented: Vec<(EdgeId, bool)> =
        plain.iter().zip(turned).map(|(p, t)| (p.2, t)).collect();

    // The edges to a group, one at a time
    let units = nodes + 2 * groups;
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); units];
    for &(a, b) in pairs
        .iter()
        .zip(&oriented)
        .map(|(p, o)| if o.1 { (p.1, p.0) } else { *p })
        .collect::<Vec<_>>()
        .iter()
        .chain(&nest.links)
    {
        next[a].push(b);
    }
    let mut seen = vec![usize::MAX; units];
    let mut unranked = Vec::new();
    // The edges to a group that go to a member: (edge, dag ends, group)
    let mut cuts: Vec<(EdgeId, (usize, usize), usize)> = Vec::new();
    // The edges between a group and a part of it that run against their
    // direction: (edge, dag ends)
    let mut turns: Vec<(EdgeId, (usize, usize))> = Vec::new();
    for (i, e) in graph.edges.iter().enumerate() {
        let to_group = matches!(e.from, End::Group(_)) || matches!(e.to, End::Group(_));
        if !to_group || e.from == e.to || note(e.from) {
            continue;
        }
        // An edge between a group and a part of it goes from the top
        // border down to the part, or from the part down to the bottom
        // border, inside the frame: as the nesting links.
        if graph_holds(graph, e.from, e.to) {
            // A border with a title band below it cannot hold the end of
            // a line from inside (R5): the line meets the other border, and
            // its route runs the other way.
            let titled = |g: GroupId, top: bool| {
                let t = nest.title[g.0];
                t.h > 1 && !nest.title_on_wall && top != nest.title_at_bottom
            };
            let (a, b, reversed) = match (e.from, e.to) {
                // `g` must hold the other end: with two groups, either
                // one can be the outer one.
                (End::Group(g), inner) if graph.inside(inner, g) && titled(g, true) => {
                    (unit(inner, false), nest.bottom(g.0), true)
                }
                (inner, End::Group(g)) if graph.inside(inner, g) && titled(g, false) => {
                    (nest.top(g.0), unit(inner, true), true)
                }
                _ => {
                    let (a, b) = ends_of(e);
                    (a, b, false)
                }
            };
            next[a].push(b);
            if reversed {
                turns.push((EdgeId(i), (a, b)));
            }
            oriented.push((EdgeId(i), reversed));
            continue;
        }
        // A path from b to a would close a cycle. If both directions close
        // one, the other end stands between the ranks of the group: the
        // edge cannot meet the top or the bottom border. It goes to a member
        // of the group instead, and its route stops at the frame (`cut`).
        let (a, b) = (unit(e.from, false), unit(e.to, true));
        let (c, d) = (unit(e.to, false), unit(e.from, true));
        let reversed = reaches(&next, b, a, &mut seen, 8 * i);
        if reversed && reaches(&next, d, c, &mut seen, 8 * i + 1) {
            let member = |g: GroupId| {
                (0..nodes).find(|&v| {
                    graph.note(NodeId(v)).is_none() && graph.inside(End::Node(NodeId(v)), g)
                })
            };
            // The dag ends, the group of the member, and true if the dag
            // edge runs from the `to` end of the graph edge
            let mut ends: Vec<((usize, usize), usize, bool)> = Vec::new();
            match (e.from, e.to) {
                (End::Group(g), End::Node(v)) => {
                    if let Some(m) = member(g) {
                        ends.extend([((m, v.0), g.0, false), ((v.0, m), g.0, true)]);
                    }
                }
                (End::Node(v), End::Group(g)) => {
                    if let Some(m) = member(g) {
                        ends.extend([((v.0, m), g.0, false), ((m, v.0), g.0, true)]);
                    }
                }
                // Two groups: a member of one group and the border of the other
                (End::Group(g), End::Group(h)) => {
                    if let Some(m) = member(g) {
                        ends.push(((m, nest.top(h.0)), g.0, false));
                        ends.push(((nest.bottom(h.0), m), g.0, true));
                    }
                    if let Some(m) = member(h) {
                        ends.push(((nest.bottom(g.0), m), h.0, false));
                        ends.push(((m, nest.top(g.0)), h.0, true));
                    }
                }
                _ => {}
            }
            // With a node, one of the two directions closes no cycle: else
            // a cycle exists.
            let found = ends
                .into_iter()
                .enumerate()
                .find(|&(k, ((a, b), _, _))| !reaches(&next, b, a, &mut seen, 8 * i + 2 + k))
                .map(|(_, end)| end);
            let Some(((a, b), g, reversed)) = found else {
                unranked.push(EdgeId(i));
                continue;
            };
            next[a].push(b);
            cuts.push((EdgeId(i), (a, b), g));
            oriented.push((EdgeId(i), reversed));
            continue;
        }
        let (a, b) = if reversed { (c, d) } else { (a, b) };
        next[a].push(b);
        oriented.push((EdgeId(i), reversed));
    }
    // Stack two sibling parts (groups, or a group and a node) when the
    // edges between them go one way: the bottom of the upper part before
    // the top of the lower part. Then a line between them crosses borders,
    // not the walls, and a node does not stand beside a group that its
    // line must reach around.
    let mut stacks: Vec<(usize, usize)> = Vec::new();
    for (&(a, b, _), &(_, turned)) in plain.iter().zip(&oriented) {
        let (a, b) = if turned { (b, a) } else { (a, b) };
        let (ups, downs): (Vec<usize>, Vec<usize>) = (
            nest.up(nest.home[a]).collect(),
            nest.up(nest.home[b]).collect(),
        );
        // The two groups below the common container
        let common = ups
            .iter()
            .find(|c| downs.contains(c))
            .copied()
            .unwrap_or(groups);
        // The part below the common container: a group, or the node
        // itself (as `groups + node`)
        let below = |chain: &[usize], node: usize| {
            let at = chain
                .iter()
                .position(|&c| c == common)
                .unwrap_or(chain.len());
            at.checked_sub(1).map_or(groups + node, |i| chain[i])
        };
        let (x, y) = (below(&ups, a), below(&downs, b));
        // The regions of a `Row` group stand side by side.
        let row = common < groups && nest.row[common];
        if (x < groups || y < groups) && !row {
            stacks.push((x, y));
        }
    }
    stacks.sort_unstable();
    stacks.dedup();
    let mut links = Vec::new();
    for (k, &(x, y)) in stacks.iter().enumerate() {
        let part = |p: usize, top: bool| match p.checked_sub(groups) {
            Some(node) => node,
            None if top => nest.top(p),
            None => nest.bottom(p),
        };
        let (b, t) = (part(x, false), part(y, true));
        let mark = 8 * graph.edges.len() + k;
        if stacks.binary_search(&(y, x)).is_err() && !reaches(&next, t, b, &mut seen, mark) {
            next[b].push(t);
            links.push((b, t));
        }
    }
    oriented.sort_unstable();

    let cut_of = |edge: EdgeId| cuts.iter().find(|c| c.0 == edge);
    let mut ends: Vec<(usize, usize)> = oriented
        .iter()
        .map(|&(i, _)| ends_of(&graph.edges[i.0]))
        .collect();
    ends.sort_unstable();
    let mut taken = vec![false; ends.len()];
    let edges = oriented
        .into_iter()
        .map(|(edge, reversed)| {
            let e = &graph.edges[edge.0];
            let (a, b) = ends_of(e);
            let turn = turns.iter().find(|t| t.0 == edge).map(|t| t.1);
            let (from, to) = match cut_of(edge) {
                Some(&(_, ends, _)) => ends,
                None if turn.is_some() => turn.unwrap_or((a, b)),
                None if reversed => (unit(e.to, false), unit(e.from, true)),
                None => (a, b),
            };
            let k = ends.partition_point(|&p| p < (a, b));
            let parallel = std::mem::replace(&mut taken[k], true);
            let share = (e.visible && e.shares() && !parallel).then_some((
                e.style.0,
                e.marks.start,
                e.marks.end,
            ));
            let size = |label: Option<Size>| label.map(|s| frame.size(s));
            let labels = EdgeLabels {
                start: size(e.labels.start),
                middle: size(e.labels.middle),
                end: size(e.labels.end),
            };
            DagEdge {
                from,
                to,
                edge,
                reversed,
                minlen: 1 + usize::from(labels.middle.is_some()),
                visible: e.visible,
                share,
                labels,
                inner: graph_holds(graph, e.from, e.to),
                cut: cut_of(edge).map(|c| c.2),
            }
        })
        .collect::<Vec<_>>();
    let mut width: Vec<usize> = (0..nodes)
        .map(|v| frame.size(graph.nodes[v].size).0)
        .collect();
    width.resize(units, 0);
    // A cell for each edge on a top or bottom unit, and the cells of its
    // start or end label (see `ports`)
    for e in edges.iter().filter(|e| e.visible) {
        for (u, upper) in [(e.from, true), (e.to, false)] {
            if u >= nodes {
                width[u] += 1 + e.label_at(upper).map_or(0, |l| l.0);
            }
        }
    }
    let mut nest = nest;
    nest.links.extend(links);
    let sizes = |e: &Edge| EdgeLabels {
        start: e.labels.start.map(|s| frame.size(s)),
        middle: e.labels.middle.map(|s| frame.size(s)),
        end: e.labels.end.map(|s| frame.size(s)),
    };
    let mut loops: Vec<Loop> = graph
        .edges
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match (e.from, e.to) {
            (End::Node(a), End::Node(b)) if a == b => Some((a.0, EdgeId(i), sizes(e))),
            // A loop of a group goes around its frame, from its bottom unit.
            (End::Group(g), End::Group(h)) if g == h => {
                Some((nest.bottom(g.0), EdgeId(i), sizes(e)))
            }
            _ => None,
        })
        .collect();
    loops.sort_by_key(|l| l.2.end.is_some());
    // The loops of a group start on the last cells of its bottom unit.
    for &(u, _, _) in &loops {
        if u >= nodes {
            width[u] += 1;
        }
    }
    width.iter_mut().skip(nodes).for_each(|w| *w = (*w).max(1));
    let cells = graph
        .nodes
        .iter()
        .map(|n| {
            let len = |side: Side| {
                let span = n.ports.get(side);
                span.end.saturating_sub(span.start)
            };
            [
                len(frame.lower),
                len(frame.upper),
                len(frame.across_side(false)),
                len(frame.across_side(true)),
            ]
        })
        .collect();
    Dag {
        width,
        cells,
        gap: graph.spacing.node_gap,
        edges,
        nest,
        unranked,
        notes,
        loops,
    }
}

/// True if one end holds the other: an edge between a group and a node or
/// group inside it
fn graph_holds(graph: &Graph, a: End, b: End) -> bool {
    let holds = |outer: End, inner: End| matches!(outer, End::Group(g) if graph.inside(inner, g));
    holds(a, b) || holds(b, a)
}

/// True if a path of `next` goes from `from` to `to`. `seen` marks the
/// visited units with `mark`, so that one vector serves each search.
fn reaches(next: &[Vec<usize>], from: usize, to: usize, seen: &mut [usize], mark: usize) -> bool {
    let mut stack = vec![from];
    seen[from] = mark;
    while let Some(u) = stack.pop() {
        if u == to {
            return true;
        }
        for &w in &next[u] {
            if seen[w] != mark {
                seen[w] = mark;
                stack.push(w);
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::graph::Group;
    use crate::core::layered::testing::graph;

    #[test]
    fn a_cycle_reverses_the_edge_that_closes_it() {
        let dag = acyclic(&graph(3, &[(0, 1), (1, 2), (2, 0)]));
        let ends: Vec<_> = dag
            .edges
            .iter()
            .map(|e| (e.from, e.to, e.reversed))
            .collect();
        assert_eq!(ends, [(0, 1, false), (1, 2, false), (0, 2, true)]);
    }

    #[test]
    fn a_self_loop_takes_no_part() {
        let dag = acyclic(&graph(2, &[(0, 0), (0, 1)]));
        assert_eq!(dag.edges.len(), 1);
        assert_eq!(dag.edges[0].edge, EdgeId(1));
    }

    /// True if the edges and the nesting links of `dag` have no cycle
    fn acyclic_units(dag: &Dag) -> bool {
        let edges = dag.edges.iter().map(|e| (e.from, e.to));
        super::super::rank::has_no_cycle(
            dag.width.len(),
            edges.chain(dag.nest.links.iter().copied()),
        )
    }

    // Input from a fuzz run: `C1 --> C0` made a cycle with the nesting
    // links, and the frame of C0 got a height below zero.
    #[test]
    fn an_edge_from_a_titled_group_to_its_parent_closes_no_cycle() {
        let mut g = graph(2, &[(1, 0)]);
        let title = Size::new(2, 3);
        g.groups = vec![
            Group {
                parent: None,
                title,
                flow: GroupFlow::Shared,
            },
            Group {
                parent: Some(GroupId(0)),
                title,
                flow: GroupFlow::Shared,
            },
        ];
        g.nodes[0].group = Some(GroupId(1));
        let mut up = g.edges[0].clone();
        (up.from, up.to) = (End::Group(GroupId(1)), End::Group(GroupId(0)));
        g.edges.push(up.clone());
        (up.from, up.to) = (End::Group(GroupId(0)), End::Group(GroupId(1)));
        g.edges.push(up);
        assert!(acyclic_units(&acyclic(&g)));
    }

    #[test]
    fn a_second_parallel_edge_does_not_share() {
        let dag = acyclic(&graph(2, &[(0, 1), (0, 1)]));
        assert!(dag.edges[0].share.is_some());
        assert!(dag.edges[1].share.is_none());
    }
}
