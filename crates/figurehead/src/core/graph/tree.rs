//! The group tree of a graph, for the placement stage.

use super::{Graph, NodeId};

/// The group tree. The index `groups.len()` of the graph is the top level.
/// A container is a group or the top level.
pub(super) struct Tree {
    /// The child groups of each container
    pub(super) groups: Vec<Vec<usize>>,
    /// The member nodes of each container, without the notes
    pub(super) nodes: Vec<Vec<usize>>,
    /// The parent container of each group
    pub(super) parent: Vec<usize>,
    /// The depth of each container; the top level has depth 0
    pub(super) depth: Vec<usize>,
    /// The container of each node
    pub(super) home: Vec<usize>,
    /// All groups, each parent before its children
    pub(super) down: Vec<usize>,
}

impl Tree {
    /// A group in a cycle of parents goes to the top level, so the tree
    /// holds each group one time. The checker reports such a group.
    pub(super) fn new(graph: &Graph) -> Self {
        let top = graph.groups.len();
        let mut parent: Vec<usize> = graph
            .groups
            .iter()
            .map(|g| g.parent.map_or(top, |p| p.0))
            .collect();
        let mut groups = vec![Vec::new(); top + 1];
        for (g, &p) in parent.iter().enumerate() {
            groups[p].push(g);
        }
        let mut depth = vec![0; top + 1];
        let mut reached = vec![false; top];
        let mut down = Vec::with_capacity(top);
        for &g in &groups[top] {
            reached[g] = true;
            down.push(g);
        }
        let (mut next, mut scan) = (0, 0);
        loop {
            while let Some(&g) = down.get(next) {
                next += 1;
                depth[g] = depth[parent[g]] + 1;
                for &c in &groups[g] {
                    if !reached[c] {
                        reached[c] = true;
                        down.push(c);
                    }
                }
            }
            while scan < top && reached[scan] {
                scan += 1;
            }
            if scan == top {
                break;
            }
            let g = scan;
            groups[parent[g]].retain(|&c| c != g);
            parent[g] = top;
            groups[top].push(g);
            reached[g] = true;
            down.push(g);
        }

        let mut nodes = vec![Vec::new(); top + 1];
        let mut home = vec![top; graph.nodes.len()];
        for (v, node) in graph.nodes.iter().enumerate() {
            if graph.note(NodeId(v)).is_none() {
                home[v] = node.group.map_or(top, |g| g.0);
                nodes[home[v]].push(v);
            }
        }
        Self {
            groups,
            nodes,
            parent,
            depth,
            home,
            down,
        }
    }

    pub(super) fn top(&self) -> usize {
        self.parent.len()
    }

    /// Container `c` and its ancestors, up to the top level
    pub(super) fn up(&self, c: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(c), |&c| (c != self.top()).then(|| self.parent[c]))
    }

    /// The innermost container that holds containers `a` and `b`
    pub(super) fn common(&self, mut a: usize, mut b: usize) -> usize {
        let step = |c: usize| if c == self.top() { c } else { self.parent[c] };
        while self.depth[a] > self.depth[b] {
            a = step(a);
        }
        while self.depth[b] > self.depth[a] {
            b = step(b);
        }
        while a != b {
            a = step(a);
            b = step(b);
        }
        a
    }

    /// The nodes inside group `g` and its child groups
    pub(super) fn members(&self, g: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut open = vec![g];
        while let Some(g) = open.pop() {
            out.extend_from_slice(&self.nodes[g]);
            open.extend_from_slice(&self.groups[g]);
        }
        out
    }
}
