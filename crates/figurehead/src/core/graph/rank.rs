//! Cycle removal. The function reads pairs of node indices, and uses a
//! work list, not recursion, so a long chain does not use the call stack.

/// Find the pairs to turn, so that the graph has no cycle.
///
/// A depth-first search starts at each node in index order and follows the
/// pairs in their order. A pair that goes back to a node on the open path
/// closes a cycle, and the function turns it. A self loop is never turned.
pub(crate) fn turned(nodes: usize, pairs: &[(usize, usize)]) -> Vec<bool> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_opposite_pairs_turn_the_second() {
        let pairs = [(0, 1), (1, 0)];
        assert_eq!(turned(2, &pairs), [false, true]);
    }
}
