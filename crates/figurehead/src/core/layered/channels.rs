//! Stage 8: a track (a row) for each horizontal run in each gap between
//! two ranks.
//!
//! A segment is the part of an edge in one gap: it comes in at a column
//! on the top (`top`) and goes out at a column on the bottom (`bottom`).
//! Edges with the same two columns in a gap share the segment. A segment
//! with `top == bottom` is straight and needs no track. Each other
//! segment goes down at `top` to its track, across to `bottom`, and down.
//!
//! The segments with the same bottom column end in one port or one trunk
//! dummy, so they may share their line: they form a net, with one run on
//! one track. The left-edge channel router gives the tracks. Two runs in
//! one track keep at least one free cell between them. If a top column of
//! net `n` is the bottom column of net `m`, the track of `n` must be above
//! the track of `m`, or the two lines overlap in that column (the
//! vertical constraint). A cycle of these constraints has no solution, so
//! each net in or near a cycle gets a dogleg: it goes across to a free
//! column on one track, down that column, and across to its bottom on a
//! lower track.

use super::ports::Ported;

/// A horizontal run on a track, from column `from` to column `to`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Run {
    pub track: usize,
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Segment {
    pub top: usize,
    pub bottom: usize,
    /// No run for a straight segment, two runs for a dogleg
    pub runs: Vec<Run>,
}

/// The segments of the gap after one rank
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Gap {
    pub tracks: usize,
    pub segments: Vec<Segment>,
}

/// The output of stage 8
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Channeled {
    pub ported: Ported,
    /// The gap after each rank. The last rank has an empty gap.
    pub gaps: Vec<Gap>,
    /// For each dag edge, the segment of each step of its chain: step `i`
    /// goes from `chain[i]` to `chain[i + 1]`, in the gap after the rank
    /// of `chain[i]`. Empty for an invisible edge.
    pub steps: Vec<Vec<usize>>,
}

impl Ported {
    /// The column of unit `chain[i]` of dag edge `k`
    pub fn column(&self, k: usize, i: usize) -> usize {
        let chain = &self.positioned.ordered.layered.chains[k];
        match i {
            0 => self.ends[k].0,
            _ if i + 1 == chain.len() => self.ends[k].1,
            _ => self.positioned.x[chain[i]],
        }
    }
}

pub(crate) fn channels(ported: Ported) -> Channeled {
    let l = &ported.positioned.ordered.layered;
    // (gap, top, bottom) of step `i` of dag edge `k`
    let key = |k: usize, i: usize| {
        let unit = l.chains[k][i];
        (l.rank[unit], ported.column(k, i), ported.column(k, i + 1))
    };
    let steps_of = |k: usize| (0..l.chains[k].len() - 1).map(move |i| key(k, i));
    let visible = || (0..l.edges.len()).filter(|&k| l.edges[k].visible);
    // One segment for each key
    let mut keys: Vec<(usize, usize, usize)> = visible().flat_map(steps_of).collect();
    keys.sort_unstable();
    keys.dedup();
    let mut steps = vec![Vec::new(); l.edges.len()];
    for k in visible() {
        steps[k] = steps_of(k)
            .map(|key| keys.binary_search(&key).expect("each step has a segment"))
            .collect();
    }
    let mut gaps = vec![Gap::default(); l.ranks];
    // The index of the first segment of each gap
    let mut first = vec![0; l.ranks + 1];
    for &(r, _, _) in &keys {
        first[r + 1] += 1;
    }
    for r in 0..l.ranks {
        first[r + 1] += first[r];
    }
    // The walls of the groups: a dogleg does not go down a wall.
    let mut walls: Vec<Vec<usize>> = vec![Vec::new(); l.ranks];
    for u in l.walls..l.rank.len() {
        let x = ported.positioned.x[u];
        // A dogleg keeps one column away from a wall, so that a line
        // crosses a wall straight. The loops of a group go down after its
        // right wall.
        walls[l.rank[u]].extend(x.saturating_sub(1)..=x + 1 + l.looped[u]);
    }
    for (r, gap) in gaps.iter_mut().enumerate() {
        let pins: Vec<(usize, usize)> = keys[first[r]..first[r + 1]]
            .iter()
            .map(|&(_, a, b)| (a, b))
            .collect();
        let next = walls.get(r + 1).map_or(&[][..], |w| &w[..]);
        *gap = route_gap(&pins, &[&walls[r][..], next].concat());
    }
    // The segment indices count from the first segment of each gap.
    for (k, chain) in l.chains.iter().enumerate() {
        for (i, s) in steps[k].iter_mut().enumerate() {
            *s -= first[l.rank[chain[i]]];
        }
    }
    Channeled {
        ported,
        gaps,
        steps,
    }
}

/// The tracks of one gap, for segments with these (top, bottom) columns
fn route_gap(pins: &[(usize, usize)], walls: &[usize]) -> Gap {
    let mut segments: Vec<Segment> = pins
        .iter()
        .map(|&(top, bottom)| Segment {
            top,
            bottom,
            runs: Vec::new(),
        })
        .collect();
    // The nets: the bent segments with the same bottom column. They end in
    // one port or one trunk dummy, so they have one end and one look, and
    // they share one run: one line with a join at each top.
    let mut bent: Vec<usize> = (0..pins.len())
        .filter(|&s| pins[s].0 != pins[s].1)
        .collect();
    if bent.is_empty() {
        return Gap {
            tracks: 0,
            segments,
        };
    }
    bent.sort_unstable_by_key(|&s| (pins[s].1, s));
    let nets: Vec<&[usize]> = bent.chunk_by(|&a, &b| pins[a].1 == pins[b].1).collect();
    let bottom = |n: usize| pins[nets[n][0]].1;
    // The vertical constraints: net `n` above net `m` if a top of `n` is
    // the bottom of `m`
    let above = |n: usize| {
        let mut list: Vec<usize> = nets[n]
            .iter()
            .filter_map(|&s| {
                let top = pins[s].0;
                let m = nets.partition_point(|net| pins[net[0]].1 < top);
                (m < nets.len() && bottom(m) == top).then_some(m)
            })
            .collect();
        list.sort_unstable();
        list.dedup();
        list.into_iter()
    };
    let all: Vec<usize> = (0..nets.len()).collect();
    let looped = in_cycles(nets.len(), &all, &above);

    // The runs, as (lo, hi) columns. A net in a cycle has two runs: its
    // top part stays above all, its bottom part below all, so it closes no
    // cycle. The top part goes from its tops to a free column, the bottom
    // part from the free column to its bottom.
    let mut used: Vec<usize> = pins
        .iter()
        .flat_map(|&(a, b)| [a, b])
        .chain(walls.iter().copied())
        .collect();
    used.sort_unstable();
    used.dedup();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    // The column where each run goes down to the bottom
    let mut downs: Vec<usize> = Vec::new();
    let mut after: Vec<Vec<usize>> = Vec::new();
    // The first run and the free column of each net
    let mut first = vec![0; nets.len()];
    let mut free = vec![None; nets.len()];
    let span = |columns: &mut dyn Iterator<Item = usize>| {
        columns.fold((usize::MAX, 0), |(lo, hi), c| (lo.min(c), hi.max(c)))
    };
    for n in 0..nets.len() {
        let tops = || nets[n].iter().map(|&s| pins[s].0);
        first[n] = runs.len();
        if looped[n] {
            let f = free_column(&used, pins[nets[n][0]].0, bottom(n));
            used.insert(used.partition_point(|&c| c < f), f);
            free[n] = Some(f);
            runs.push(span(&mut tops().chain([f])));
            runs.push(span(&mut [f, bottom(n)].into_iter()));
            downs.extend([f, bottom(n)]);
            after.push(vec![runs.len() - 1]);
            after.push(Vec::new());
        } else {
            runs.push(span(&mut tops().chain([bottom(n)])));
            downs.push(bottom(n));
            after.push(Vec::new());
        }
    }
    for n in 0..nets.len() {
        for m in above(n) {
            after[first[n]].push(first[m] + usize::from(looped[m]));
        }
    }

    // Of two runs that go right and overlap, the one that comes in further
    // right takes the higher track: then neither run crosses the line in
    // to the other (and the mirror for runs that go left). Each run gets
    // this order with the next run of its direction, if no constraint is
    // against it.
    let mut seen = vec![usize::MAX; runs.len()];
    for right in [true, false] {
        let mut way: Vec<usize> = (0..runs.len())
            .filter(|&r| runs[r].0 != runs[r].1 && (downs[r] == runs[r].1) == right)
            .collect();
        // From the run that must be highest
        way.sort_unstable_by_key(|&r| {
            if right {
                std::cmp::Reverse(runs[r].0)
            } else {
                std::cmp::Reverse(usize::MAX - runs[r].1)
            }
        });
        for (k, w) in way.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let overlap = runs[a].0 <= runs[b].1 + 1 && runs[b].0 <= runs[a].1 + 1;
            if overlap && !reaches(&after, b, a, &mut seen, 2 * k + usize::from(right)) {
                after[a].push(b);
            }
        }
    }

    // The router: each track takes the ready runs that fit, with a free
    // cell between two runs. A run is ready when each run that must be
    // above it has a track before this one.
    let mut waiting = vec![0usize; runs.len()];
    for list in &after {
        for &r in list {
            waiting[r] += 1;
        }
    }
    let mut ready: Vec<usize> = (0..runs.len()).filter(|&r| waiting[r] == 0).collect();
    let mut track_of = vec![0; runs.len()];
    let mut tracks = 0;
    while !ready.is_empty() {
        ready.sort_unstable_by_key(|&r| (runs[r], r));
        let mut later = Vec::new();
        let mut next = Vec::new();
        // The runs of this track, sorted by their columns
        let mut taken: Vec<(usize, usize)> = Vec::new();
        for r in ready {
            let (lo, hi) = runs[r];
            let at = taken.partition_point(|t| t.0 < lo);
            let clear = taken.get(at).is_none_or(|t| hi + 1 < t.0)
                && at.checked_sub(1).is_none_or(|p| taken[p].1 + 1 < lo);
            if !clear {
                later.push(r);
                continue;
            }
            taken.insert(at, (lo, hi));
            track_of[r] = tracks;
            for &q in &after[r] {
                waiting[q] -= 1;
                if waiting[q] == 0 {
                    next.push(q);
                }
            }
        }
        later.extend(next);
        ready = later;
        tracks += 1;
    }
    debug_assert!(
        waiting.iter().all(|&w| w == 0),
        "the constraints have a cycle"
    );
    for (n, net) in nets.iter().enumerate() {
        let track = track_of[first[n]];
        for &s in net.iter() {
            let (top, bottom) = pins[s];
            segments[s].runs = match free[n] {
                None => vec![Run {
                    track,
                    from: top,
                    to: bottom,
                }],
                Some(f) => vec![
                    Run {
                        track,
                        from: top,
                        to: f,
                    },
                    Run {
                        track: track_of[first[n] + 1],
                        from: f,
                        to: bottom,
                    },
                ],
            };
        }
    }
    Gap { tracks, segments }
}

/// True if a path of `next` goes from `from` to `to`. `seen` marks the
/// visited runs with `mark`, so that one vector serves each search.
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

/// True for each net in a cycle of the constraints, or between two
/// cycles. Kahn's method removes the nets with no constraint before
/// them, then the nets with no constraint after them. The rest is
/// in a cycle or on a path between cycles.
fn in_cycles<I: Iterator<Item = usize>>(
    n: usize,
    bent: &[usize],
    above: &impl Fn(usize) -> I,
) -> Vec<bool> {
    let mut left = vec![false; n];
    bent.iter().for_each(|&s| left[s] = true);
    let mut before = vec![0usize; n];
    let mut below: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &s in bent {
        for t in above(s).filter(|&t| t != s) {
            before[t] += 1;
            below[t].push(s);
        }
    }
    let mut after: Vec<usize> = vec![0; n];
    for &s in bent {
        after[s] = above(s).filter(|&t| t != s).count();
    }
    let mut stack: Vec<usize> = bent.iter().copied().filter(|&s| before[s] == 0).collect();
    while let Some(s) = stack.pop() {
        left[s] = false;
        for t in above(s).filter(|&t| t != s) {
            before[t] -= 1;
            if before[t] == 0 {
                stack.push(t);
            }
        }
    }
    let mut stack: Vec<usize> = bent
        .iter()
        .copied()
        .filter(|&s| left[s] && after[s] == 0)
        .collect();
    while let Some(t) = stack.pop() {
        left[t] = false;
        for &s in &below[t] {
            if left[s] {
                after[s] -= 1;
                if after[s] == 0 {
                    stack.push(s);
                }
            }
        }
    }
    left
}

/// A column that no pin uses: between `top` and `bottom` if one is free,
/// else the nearest one outside them
fn free_column(used: &[usize], top: usize, bottom: usize) -> usize {
    let free = |c: &usize| used.binary_search(c).is_err();
    let (lo, hi) = (top.min(bottom), top.max(bottom));
    if let Some(c) = (lo + 1..hi).find(free) {
        return c;
    }
    (1..)
        .flat_map(|d| [lo.checked_sub(d), Some(hi + d)])
        .flatten()
        .find(free)
        .expect("a free column exists")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route_gap_test(pins: &[(usize, usize)]) -> Gap {
        route_gap(pins, &[])
    }

    fn track(gap: &Gap, s: usize) -> Vec<usize> {
        gap.segments[s].runs.iter().map(|r| r.track).collect()
    }

    #[test]
    fn a_straight_segment_needs_no_track() {
        let gap = route_gap_test(&[(4, 4)]);
        assert_eq!(gap.tracks, 0);
        assert!(gap.segments[0].runs.is_empty());
    }

    #[test]
    fn runs_apart_share_a_track() {
        let gap = route_gap_test(&[(0, 3), (6, 9)]);
        assert_eq!(gap.tracks, 1);
    }

    /// Two segments into one port share one track: one line with two joins.
    #[test]
    fn runs_into_one_port_share_a_track() {
        let gap = route_gap_test(&[(0, 5), (9, 5), (3, 5)]);
        assert_eq!(gap.tracks, 1);
    }

    #[test]
    fn runs_that_overlap_take_two_tracks() {
        let gap = route_gap_test(&[(0, 5), (3, 9)]);
        assert_eq!(gap.tracks, 2);
    }

    /// 2 -> 6 comes down at column 2, where 0 -> 2 goes down to the
    /// bottom: 2 -> 6 must be above.
    #[test]
    fn a_vertical_constraint_orders_the_tracks() {
        let gap = route_gap_test(&[(0, 2), (2, 6)]);
        assert!(track(&gap, 1)[0] < track(&gap, 0)[0]);
    }

    /// Two segments that swap their columns form a cycle: one gets a
    /// dogleg through a free column.
    #[test]
    fn a_cycle_gets_a_dogleg() {
        let gap = route_gap_test(&[(2, 6), (6, 2)]);
        let runs: Vec<_> = gap.segments.iter().map(|s| s.runs.len()).collect();
        assert!(runs.contains(&2), "{gap:?}");
        for s in &gap.segments {
            if let [a, b] = s.runs[..] {
                assert!(a.track < b.track);
                assert_eq!(a.to, b.from);
                assert!(![2, 6].contains(&a.to));
            }
        }
    }
}
