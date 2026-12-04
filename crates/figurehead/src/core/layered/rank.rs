//! Stage 2: the rank of each node, by network simplex (Gansner et al.
//! 1993, as dagre does it).
//!
//! Network simplex finds the ranks with the least total edge length. Each
//! edge must span at least its `minlen` ranks. The algorithm keeps a
//! spanning tree of tight edges (edges with exactly `minlen` ranks) and
//! exchanges a tree edge for a non-tree edge while that lowers the total
//! length. Each connected part of the graph gets its own tree, and its
//! first rank is 0.

use super::acyclic::Dag;

/// The output of stage 2
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ranked {
    pub dag: Dag,
    /// The rank of each node
    pub rank: Vec<usize>,
}

/// An edge of the simplex graph: the parallel edges of the dag become one
/// edge, with the sum of their weights and the largest `minlen`.
#[derive(Debug, Clone, Copy)]
struct Arc {
    tail: usize,
    head: usize,
    weight: i64,
    minlen: i64,
}

/// The most work for the exchanges: each exchange walks the nodes and
/// the arcs about 4 times. The tree stays feasible after each exchange, so a
/// stop gives valid ranks, with longer edges.
const WORK: usize = 50_000_000;

pub(crate) fn rank(dag: Dag) -> Ranked {
    let n = dag.width.len();
    let mut arcs: Vec<Arc> = dag
        .edges
        .iter()
        .map(|e| Arc {
            tail: e.from,
            head: e.to,
            weight: 1,
            minlen: e.minlen as i64,
        })
        .chain(dag.nest.links.iter().map(|&(tail, head)| Arc {
            tail,
            head,
            weight: 1,
            minlen: 1,
        }))
        .collect();
    arcs.sort_unstable_by_key(|a| (a.tail, a.head));
    arcs.dedup_by(|later, kept| {
        let same = (later.tail, later.head) == (kept.tail, kept.head);
        if same {
            kept.weight += later.weight;
            kept.minlen = kept.minlen.max(later.minlen);
        }
        same
    });
    // A cycle gives ranks that break the edges, and the frames and the
    // rows that come from them get sizes below zero.
    assert!(
        has_no_cycle(n, arcs.iter().map(|a| (a.tail, a.head))),
        "the rank stage got a graph with a cycle"
    );
    let mut simplex = Simplex::new(n, arcs);
    simplex.solve();
    simplex.pull_up();
    let mut rank = simplex.normalized();
    // The regions of a `Row` group get the least first rank and the
    // greatest last rank of them. A nesting link holds each region between
    // the borders of the group, and no other line ends at a region.
    let nest = &dag.nest;
    for (g, _) in nest.row.iter().enumerate().filter(|r| *r.1) {
        let regions: Vec<usize> = (0..nest.parent.len())
            .filter(|&h| nest.parent[h] == Some(g))
            .collect();
        let first = regions.iter().map(|&h| rank[nest.top(h)]).min();
        let last = regions.iter().map(|&h| rank[nest.bottom(h)]).max();
        if let (Some(first), Some(last)) = (first, last) {
            for &h in &regions {
                rank[nest.top(h)] = first;
                rank[nest.bottom(h)] = last;
            }
        }
    }
    // A note stands in the rank of its target; a note beside a group, in
    // the last rank inside the group.
    for note in &dag.notes {
        let inside = usize::from(note.group.is_some());
        rank[note.node] = rank[note.target] - inside;
    }
    Ranked { dag, rank }
}

/// True if the arcs on `n` units have no cycle (Kahn's method)
pub(super) fn has_no_cycle(n: usize, arcs: impl Iterator<Item = (usize, usize)>) -> bool {
    let mut next = vec![Vec::new(); n];
    let mut into = vec![0usize; n];
    for (a, b) in arcs {
        next[a].push(b);
        into[b] += 1;
    }
    let mut ready: Vec<usize> = (0..n).filter(|&u| into[u] == 0).collect();
    let mut done = 0;
    while let Some(u) = ready.pop() {
        done += 1;
        for &w in &next[u] {
            into[w] -= 1;
            if into[w] == 0 {
                ready.push(w);
            }
        }
    }
    done == n
}

struct Simplex {
    arcs: Vec<Arc>,
    /// The arcs at each node
    incident: Vec<Vec<usize>>,
    rank: Vec<i64>,
    /// The first node of each connected part: the root of its tree
    roots: Vec<usize>,
    /// The connected part of each node
    part: Vec<usize>,
    tree: Vec<bool>,
    /// The tree arc to the parent of each node
    parent: Vec<Option<usize>>,
    /// The postorder number of each node, and the least number in its subtree
    lim: Vec<usize>,
    low: Vec<usize>,
    /// The nodes in preorder and in postorder
    pre: Vec<usize>,
    post: Vec<usize>,
    /// The cut value of each tree arc
    cut: Vec<i64>,
}

impl Simplex {
    fn new(n: usize, arcs: Vec<Arc>) -> Self {
        let mut incident = vec![Vec::new(); n];
        for (k, a) in arcs.iter().enumerate() {
            incident[a.tail].push(k);
            incident[a.head].push(k);
        }
        let mut part = vec![usize::MAX; n];
        let mut roots = Vec::new();
        let mut stack = Vec::new();
        for start in 0..n {
            if part[start] != usize::MAX {
                continue;
            }
            part[start] = roots.len();
            stack.push(start);
            while let Some(v) = stack.pop() {
                for &k in &incident[v] {
                    let w = arcs[k].tail ^ arcs[k].head ^ v;
                    if part[w] == usize::MAX {
                        part[w] = roots.len();
                        stack.push(w);
                    }
                }
            }
            roots.push(start);
        }
        let m = arcs.len();
        Self {
            arcs,
            incident,
            rank: vec![0; n],
            roots,
            part,
            tree: vec![false; m],
            parent: vec![None; n],
            lim: vec![0; n],
            low: vec![0; n],
            pre: Vec::with_capacity(n),
            post: Vec::with_capacity(n),
            cut: vec![0; m],
        }
    }

    fn other(&self, k: usize, v: usize) -> usize {
        self.arcs[k].tail ^ self.arcs[k].head ^ v
    }

    fn slack(&self, k: usize) -> i64 {
        let a = self.arcs[k];
        self.rank[a.head] - self.rank[a.tail] - a.minlen
    }

    fn solve(&mut self) {
        self.longest_path();
        self.feasible_tree();
        self.number();
        self.cut_values();
        let cost = 4 * (self.rank.len() + self.arcs.len());
        for _ in 0..WORK / cost.max(1) {
            let Some(leave) = (0..self.arcs.len()).find(|&k| self.tree[k] && self.cut[k] < 0)
            else {
                return;
            };
            let enter = self.entering(leave);
            self.tree[leave] = false;
            self.tree[enter] = true;
            self.number();
            self.cut_values();
            self.update_ranks();
        }
        tracing::debug!(
            arcs = self.arcs.len(),
            "network simplex stopped at its work limit"
        );
    }

    /// The first valid ranks: each node as low as its edges allow, the
    /// sinks at rank 0
    fn longest_path(&mut self) {
        let n = self.rank.len();
        let mut waiting: Vec<usize> = (0..n)
            .map(|v| {
                self.incident[v]
                    .iter()
                    .filter(|&&k| self.arcs[k].tail == v)
                    .count()
            })
            .collect();
        let mut ready: Vec<usize> = (0..n).filter(|&v| waiting[v] == 0).collect();
        while let Some(v) = ready.pop() {
            for &k in &self.incident[v] {
                let a = self.arcs[k];
                if a.head == v {
                    self.rank[a.tail] = self.rank[a.tail].min(self.rank[v] - a.minlen);
                    waiting[a.tail] -= 1;
                    if waiting[a.tail] == 0 {
                        ready.push(a.tail);
                    }
                }
            }
        }
    }

    /// A spanning tree of tight arcs for each connected part. When the
    /// tree cannot grow by a tight arc, the arc with the least slack from
    /// the tree to a node outside it becomes tight: the tree moves by
    /// that slack.
    fn feasible_tree(&mut self) {
        let n = self.rank.len();
        let mut sizes = vec![0; self.roots.len()];
        for &p in &self.part {
            sizes[p] += 1;
        }
        let mut in_tree = vec![false; n];
        let mut members = Vec::new();
        let mut stack = Vec::new();
        for p in 0..self.roots.len() {
            members.clear();
            in_tree[self.roots[p]] = true;
            members.push(self.roots[p]);
            loop {
                stack.extend_from_slice(&members);
                while let Some(v) = stack.pop() {
                    for i in 0..self.incident[v].len() {
                        let k = self.incident[v][i];
                        let w = self.other(k, v);
                        if !in_tree[w] && self.slack(k) == 0 {
                            in_tree[w] = true;
                            self.tree[k] = true;
                            members.push(w);
                            stack.push(w);
                        }
                    }
                }
                if members.len() == sizes[p] {
                    break;
                }
                let k = members
                    .iter()
                    .flat_map(|&v| self.incident[v].iter().copied())
                    .filter(|&k| in_tree[self.arcs[k].tail] != in_tree[self.arcs[k].head])
                    .min_by_key(|&k| (self.slack(k), k))
                    .expect("a connected part has an arc out of a partial tree");
                let delta = if in_tree[self.arcs[k].tail] {
                    self.slack(k)
                } else {
                    -self.slack(k)
                };
                for &v in &members {
                    self.rank[v] += delta;
                }
            }
        }
    }

    /// The parent arc, the preorder, the postorder, `low` and `lim` of each
    /// node, by a depth-first walk of the tree from each root
    fn number(&mut self) {
        self.pre.clear();
        self.post.clear();
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for r in 0..self.roots.len() {
            let root = self.roots[r];
            self.parent[root] = None;
            self.low[root] = self.post.len();
            self.pre.push(root);
            stack.push((root, 0));
            while let Some(&mut (v, ref mut i)) = stack.last_mut() {
                let Some(&k) = self.incident[v].get(*i) else {
                    self.lim[v] = self.post.len();
                    self.post.push(v);
                    stack.pop();
                    continue;
                };
                *i += 1;
                if !self.tree[k] || self.parent[v] == Some(k) {
                    continue;
                }
                let w = self.other(k, v);
                self.parent[w] = Some(k);
                self.low[w] = self.post.len();
                self.pre.push(w);
                stack.push((w, 0));
            }
        }
    }

    /// The cut value of each tree arc: the weight of the arcs from the
    /// tail part to the head part, less the weight of the arcs back, when
    /// the arc is removed from the tree. The children come first.
    fn cut_values(&mut self) {
        for i in 0..self.post.len() {
            let child = self.post[i];
            let Some(up) = self.parent[child] else {
                continue;
            };
            let child_is_tail = self.arcs[up].tail == child;
            let mut cut = self.arcs[up].weight;
            for &k in &self.incident[child] {
                if k == up {
                    continue;
                }
                let a = self.arcs[k];
                let to_head = (a.tail == child) == child_is_tail;
                cut += if to_head { a.weight } else { -a.weight };
                // A tree arc other than `up` goes to a child of `child`.
                if self.tree[k] {
                    cut += if to_head { -self.cut[k] } else { self.cut[k] };
                }
            }
            self.cut[up] = cut;
        }
    }

    /// True if `v` is in the subtree of `root`
    fn below(&self, v: usize, root: usize) -> bool {
        self.low[root] <= self.lim[v] && self.lim[v] <= self.lim[root]
    }

    /// The non-tree arc with the least slack that joins the two parts of
    /// the tree without `leave`, in the direction opposite to `leave`
    fn entering(&self, leave: usize) -> usize {
        let Arc { tail, head, .. } = self.arcs[leave];
        // The end of `leave` in the subtree, as the order of `lim` shows
        let (inner, flip) = if self.lim[tail] > self.lim[head] {
            (head, true)
        } else {
            (tail, false)
        };
        (0..self.arcs.len())
            .filter(|&k| {
                let a = self.arcs[k];
                flip == self.below(a.tail, inner) && flip != self.below(a.head, inner)
            })
            .min_by_key(|&k| (self.slack(k), k))
            .expect("a tree arc with a negative cut value has an arc to replace it")
    }

    /// The ranks that make each tree arc tight, from the roots down
    fn update_ranks(&mut self) {
        for i in 0..self.pre.len() {
            let v = self.pre[i];
            if let Some(k) = self.parent[v] {
                let a = self.arcs[k];
                self.rank[v] = if a.head == v {
                    self.rank[a.tail] + a.minlen
                } else {
                    self.rank[a.head] - a.minlen
                };
            }
        }
    }

    /// Move each node with the same weight of arcs in and out, and an arc
    /// in that spans 2 ranks or more (an edge with a middle label), to its
    /// first valid rank. The total length stays the same: with equal
    /// costs, network simplex can leave the node one rank low, and the
    /// labelled edge looks too long. The other nodes keep their ranks.
    fn pull_up(&mut self) {
        let mut order: Vec<usize> = (0..self.rank.len()).collect();
        order.sort_by_key(|&v| self.rank[v]);
        for v in order {
            let (mut weight, mut first, mut long) = (0, None::<i64>, false);
            for &k in &self.incident[v] {
                let a = self.arcs[k];
                if a.head == v {
                    weight += a.weight;
                    long |= a.minlen > 1;
                    let r = self.rank[a.tail] + a.minlen;
                    first = Some(first.map_or(r, |f| f.max(r)));
                } else {
                    weight -= a.weight;
                }
            }
            if let Some(first) = first.filter(|_| weight == 0 && long) {
                self.rank[v] = first;
            }
        }
    }

    /// The ranks, with rank 0 first in each connected part
    fn normalized(&self) -> Vec<usize> {
        let mut least = vec![i64::MAX; self.roots.len()];
        for (v, &p) in self.part.iter().enumerate() {
            least[p] = least[p].min(self.rank[v]);
        }
        let shifted = self.rank.iter().zip(&self.part);
        shifted.map(|(&r, &p)| (r - least[p]) as usize).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layered::acyclic::acyclic;
    use crate::core::layered::testing::graph;

    fn ranks(n: usize, edges: &[(usize, usize)]) -> Vec<usize> {
        rank(acyclic(&graph(n, edges))).rank
    }

    #[test]
    fn a_chain_has_one_rank_for_each_node() {
        assert_eq!(ranks(3, &[(0, 1), (1, 2)]), [0, 1, 2]);
    }

    /// The longest path puts each sink in the last rank. Network simplex
    /// moves the sink 3 up to its source.
    #[test]
    fn a_short_branch_stays_next_to_its_source() {
        assert_eq!(ranks(4, &[(0, 1), (1, 2), (0, 3)]), [0, 1, 2, 1]);
    }

    /// A source with one edge stands one rank before its target.
    #[test]
    fn a_late_source_stands_next_to_its_target() {
        assert_eq!(ranks(5, &[(0, 1), (1, 2), (2, 3), (4, 3)]), [0, 1, 2, 3, 2]);
    }

    #[test]
    fn each_part_starts_at_rank_0() {
        assert_eq!(ranks(4, &[(0, 1), (2, 3)]), [0, 1, 0, 1]);
    }

    #[test]
    fn minlen_sets_the_least_span() {
        let mut dag = acyclic(&graph(3, &[(0, 1), (1, 2)]));
        dag.edges[1].minlen = 3;
        assert_eq!(rank(dag).rank, [0, 1, 4]);
    }

    /// Plan risk: network simplex on a large graph must take less than
    /// 1 s. Run it in a release build.
    #[test]
    #[ignore = "a measurement: run it with --release"]
    fn a_large_random_dag_ranks_fast() {
        let (n, m) = (4000, 8000);
        let mut seed: u64 = 1;
        let mut next = |limit: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % limit
        };
        let edges: Vec<(usize, usize)> = (0..m)
            .map(|_| {
                let a = next(n - 1);
                (a, a + 1 + next(n - 1 - a))
            })
            .collect();
        let dag = acyclic(&graph(n, &edges));
        let start = std::time::Instant::now();
        let ranked = rank(dag);
        let time = start.elapsed();
        for e in &ranked.dag.edges {
            assert!(ranked.rank[e.to] >= ranked.rank[e.from] + e.minlen);
        }
        assert!(time.as_secs_f64() < 0.5, "{time:?}");
    }

    /// The labelled sample: A -> B and A -> C and C -> D have labels
    /// (minlen 2), B -> D has none. B has the same cost in ranks 2 and 3;
    /// it stands in rank 2, next to its labelled source edge.
    #[test]
    fn a_tie_puts_the_node_next_to_its_labelled_source() {
        let mut dag = acyclic(&graph(4, &[(0, 1), (0, 2), (1, 3), (2, 3)]));
        for e in &mut dag.edges {
            e.minlen = if (e.from, e.to) == (1, 3) { 1 } else { 2 };
        }
        assert_eq!(rank(dag).rank, [0, 2, 2, 4]);
    }
}
