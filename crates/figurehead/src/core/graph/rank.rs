//! Ranks: cycle removal and the longest path.
//!
//! The functions read pairs of node indices. A pair is one edge of the rank
//! stage: an edge to a group gives one pair for each node in the group.
//! Both functions use a work list, not recursion, so a long chain does not
//! use the call stack.

/// Find the pairs to turn, so that the graph has no cycle.
///
/// A depth-first search starts at each node in index order and follows the
/// pairs in their order. A pair that goes back to a node on the open path
/// closes a cycle, and the function turns it. A self loop is never turned.
pub(super) fn turned(nodes: usize, pairs: &[(usize, usize)]) -> Vec<bool> {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    for (k, &(a, b)) in pairs.iter().enumerate() {
        if a != b {
            out[a].push(k);
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum State {
        New,
        Open,
        Done,
    }
    let mut state = vec![State::New; nodes];
    let mut turned = vec![false; pairs.len()];
    // Each entry is a node on the open path and the next pair to follow.
    let mut path: Vec<(usize, usize)> = Vec::new();
    for start in 0..nodes {
        if state[start] != State::New {
            continue;
        }
        state[start] = State::Open;
        path.push((start, 0));
        while let Some((node, next)) = path.last_mut() {
            let Some(&k) = out[*node].get(*next) else {
                state[*node] = State::Done;
                path.pop();
                continue;
            };
            *next += 1;
            let to = pairs[k].1;
            match state[to] {
                State::New => {
                    state[to] = State::Open;
                    path.push((to, 0));
                }
                State::Open => turned[k] = true,
                State::Done => {}
            }
        }
    }
    turned
}

/// The rank of each node: the length of the longest path that ends at it.
///
/// `pairs` must have no cycle, except self loops, which the function
/// ignores.
pub(super) fn ranks(nodes: usize, pairs: &[(usize, usize)]) -> Vec<usize> {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    let mut waiting = vec![0usize; nodes];
    for &(a, b) in pairs.iter().filter(|(a, b)| a != b) {
        out[a].push(b);
        waiting[b] += 1;
    }
    let mut rank = vec![0; nodes];
    // Kahn's algorithm: a node is ready when all its sources have a rank.
    let mut ready: Vec<usize> = (0..nodes).filter(|&v| waiting[v] == 0).collect();
    while let Some(v) = ready.pop() {
        for &w in &out[v] {
            rank[w] = rank[w].max(rank[v] + 1);
            waiting[w] -= 1;
            if waiting[w] == 0 {
                ready.push(w);
            }
        }
    }
    debug_assert!(waiting.iter().all(|&w| w == 0), "the pairs have a cycle");
    rank
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oriented(pairs: &[(usize, usize)], turned: &[bool]) -> Vec<(usize, usize)> {
        pairs
            .iter()
            .zip(turned)
            .map(|(&(a, b), &t)| if t { (b, a) } else { (a, b) })
            .collect()
    }

    #[test]
    fn a_chain_has_one_rank_for_each_node() {
        let pairs = [(0, 1), (1, 2)];
        assert_eq!(turned(3, &pairs), [false, false]);
        assert_eq!(ranks(3, &pairs), [0, 1, 2]);
    }

    #[test]
    fn the_longest_path_sets_the_rank() {
        let pairs = [(0, 2), (0, 1), (1, 2)];
        assert_eq!(ranks(3, &pairs), [0, 1, 2]);
    }

    #[test]
    fn a_cycle_turns_the_pair_that_closes_it() {
        let pairs = [(0, 1), (1, 2), (2, 0)];
        let turned = turned(3, &pairs);
        assert_eq!(turned, [false, false, true]);
        assert_eq!(ranks(3, &oriented(&pairs, &turned)), [0, 1, 2]);
    }

    #[test]
    fn a_self_loop_is_not_turned_and_has_no_effect() {
        let pairs = [(0, 0), (0, 1)];
        assert_eq!(turned(2, &pairs), [false, false]);
        assert_eq!(ranks(2, &pairs), [0, 1]);
    }

    #[test]
    fn two_opposite_pairs_turn_the_second() {
        let pairs = [(0, 1), (1, 0)];
        assert_eq!(turned(2, &pairs), [false, true]);
    }

    #[test]
    fn a_long_chain_uses_no_call_stack() {
        let n = 200_000;
        let pairs: Vec<_> = (1..n).map(|i| (i - 1, i)).chain([(n - 1, 0)]).collect();
        let turned = turned(n, &pairs);
        assert_eq!(turned.iter().filter(|&&t| t).count(), 1);
        assert_eq!(ranks(n, &oriented(&pairs, &turned))[n - 1], n - 1);
    }
}
