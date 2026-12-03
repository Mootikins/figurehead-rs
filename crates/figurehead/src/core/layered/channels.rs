//! Stage 8: a track (a row) for each horizontal run in each gap between
//! two ranks.
//!
//! A segment is the part of an edge in one gap: it comes in at a column
//! on the top (`top`) and goes out at a column on the bottom (`bottom`).
//! Edges with the same two columns in a gap share the segment. A segment
//! with `top == bottom` is straight and needs no track. Each other
//! segment goes down at `top` to its track, across to `bottom`, and down.
//!
//! The left-edge channel router gives the tracks. Two runs in one track
//! keep at least one free cell between them. If the top column of `s` is
//! the bottom column of `t`, the track of `s` must be above the track of
//! `t`, or the two lines overlap in that column (the vertical constraint).
//! A cycle of these constraints has no solution, so each segment in or
//! near a cycle gets a dogleg: it goes across to a free column on one
//! track, down that column, and across to `bottom` on a lower track.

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
    for (r, gap) in gaps.iter_mut().enumerate() {
        let pins: Vec<(usize, usize)> = keys[first[r]..first[r + 1]]
            .iter()
            .map(|&(_, a, b)| (a, b))
            .collect();
        *gap = route_gap(&pins);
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
fn route_gap(pins: &[(usize, usize)]) -> Gap {
    let mut segments: Vec<Segment> = pins
        .iter()
        .map(|&(top, bottom)| Segment {
            top,
            bottom,
            runs: Vec::new(),
        })
        .collect();
    let bent: Vec<usize> = (0..pins.len())
        .filter(|&s| pins[s].0 != pins[s].1)
        .collect();
    if bent.is_empty() {
        return Gap {
            tracks: 0,
            segments,
        };
    }
    // The vertical constraints: `s` above `t` if top(s) == bottom(t)
    let mut by_bottom: Vec<(usize, usize)> = bent.iter().map(|&s| (pins[s].1, s)).collect();
    by_bottom.sort_unstable();
    let above = |s: usize| {
        let top = pins[s].0;
        let lo = by_bottom.partition_point(|&(b, _)| b < top);
        by_bottom[lo..]
            .iter()
            .take_while(move |&&(b, _)| b == top)
            .map(|&(_, t)| t)
    };
    let looped = in_cycles(pins.len(), &bent, &above);

    // The runs. A segment in a cycle has two runs: its top part stays
    // above all, its bottom part below all, so it closes no cycle.
    let mut used: Vec<usize> = pins.iter().flat_map(|&(a, b)| [a, b]).collect();
    used.sort_unstable();
    used.dedup();
    // (segment, from, to) of each run; `top_run` and `bottom_run` of each segment
    let mut runs: Vec<(usize, usize, usize)> = Vec::new();
    let mut top_run = vec![usize::MAX; pins.len()];
    let mut bottom_run = vec![usize::MAX; pins.len()];
    let mut after: Vec<Vec<usize>> = Vec::new();
    for &s in &bent {
        let (top, bottom) = pins[s];
        top_run[s] = runs.len();
        if looped[s] {
            let free = free_column(&used, top, bottom);
            let at = used.partition_point(|&c| c < free);
            used.insert(at, free);
            runs.push((s, top, free));
            runs.push((s, free, bottom));
            after.push(vec![runs.len() - 1]);
            after.push(Vec::new());
        } else {
            runs.push((s, top, bottom));
            after.push(Vec::new());
        }
        bottom_run[s] = runs.len() - 1;
    }
    for &s in &bent {
        for t in above(s).filter(|&t| t != s) {
            after[top_run[s]].push(bottom_run[t]);
        }
    }

    // The left-edge router: each track takes the ready runs from the left,
    // with a free cell between two runs. A run is ready when each run that
    // must be above it has a track before this one.
    let span = |r: usize| {
        let (_, a, b) = runs[r];
        (a.min(b), a.max(b))
    };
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
        ready.sort_unstable_by_key(|&r| (span(r), r));
        let mut later = Vec::new();
        let mut next = Vec::new();
        let mut end: Option<usize> = None;
        for r in ready {
            let (lo, hi) = span(r);
            if end.is_some_and(|e| lo <= e + 1) {
                later.push(r);
                continue;
            }
            end = Some(hi);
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
    for (r, &(s, from, to)) in runs.iter().enumerate() {
        segments[s].runs.push(Run {
            track: track_of[r],
            from,
            to,
        });
    }
    Gap { tracks, segments }
}

/// True for each segment in a cycle of the constraints, or between two
/// cycles. Kahn's method removes the segments with no constraint before
/// them, then the segments with no constraint after them. The rest is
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

    fn track(gap: &Gap, s: usize) -> Vec<usize> {
        gap.segments[s].runs.iter().map(|r| r.track).collect()
    }

    #[test]
    fn a_straight_segment_needs_no_track() {
        let gap = route_gap(&[(4, 4)]);
        assert_eq!(gap.tracks, 0);
        assert!(gap.segments[0].runs.is_empty());
    }

    #[test]
    fn runs_apart_share_a_track() {
        let gap = route_gap(&[(0, 3), (6, 9)]);
        assert_eq!(gap.tracks, 1);
    }

    #[test]
    fn runs_that_overlap_take_two_tracks() {
        let gap = route_gap(&[(0, 5), (3, 9)]);
        assert_eq!(gap.tracks, 2);
    }

    /// 2 -> 6 comes down at column 2, where 0 -> 2 goes down to the
    /// bottom: 2 -> 6 must be above.
    #[test]
    fn a_vertical_constraint_orders_the_tracks() {
        let gap = route_gap(&[(0, 2), (2, 6)]);
        assert!(track(&gap, 1)[0] < track(&gap, 0)[0]);
    }

    /// Two segments that swap their columns form a cycle: one gets a
    /// dogleg through a free column.
    #[test]
    fn a_cycle_gets_a_dogleg() {
        let gap = route_gap(&[(2, 6), (6, 2)]);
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
