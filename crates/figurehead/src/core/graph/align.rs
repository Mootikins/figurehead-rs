//! The pack and the alignment of the members of one container across.

/// A member of a container
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Item {
    /// Room for the title of the group, in the rank where lanes cross the
    /// title border. It stands first in its rank.
    Title,
    Node(usize),
    /// A lane cell: the index of a dummy
    Lane(usize),
    Group(usize),
}

/// A member of a container, for the pack across
pub(super) struct Entry {
    pub(super) item: Item,
    /// The unit of a node or a lane cell
    pub(super) unit: Option<usize>,
    /// The first and the last rank of the member
    pub(super) ranks: (usize, usize),
    pub(super) width: usize,
    /// The mean position of the units in their ranks, as `(sum, count)`.
    /// `None` for an empty group: it goes after the other members.
    pub(super) key: Option<(usize, usize)>,
}

pub(super) fn compare_keys(
    a: Option<(usize, usize)>,
    b: Option<(usize, usize)>,
) -> std::cmp::Ordering {
    match (a, b) {
        // Compare two fractions with integers; u128 cannot overflow here.
        (Some(a), Some(b)) => (a.0 as u128 * b.1 as u128).cmp(&(b.0 as u128 * a.1 as u128)),
        (a, b) => a.is_none().cmp(&b.is_none()),
    }
}

/// Give each entry an x position, and return the positions and the width.
///
/// The entries go across in the order of their keys. In each rank, two
/// entries that follow each other have `gap` cells between them. `links`
/// are pairs of units in adjacent ranks (an edge or a lane step).
///
/// The method is a short form of the Brandes-Köpf method:
///
/// 1. Alignment: each node joins the block of a median node in the rank
///    above, if it is also a median neighbour of that node in the rank
///    below, and if the blocks do not cross. Thus a node with three
///    children stands over the middle child. A lane cell joins the block of
///    the lane cell of its edge in the rank above, so a lane keeps one
///    column (the order stage puts the lanes in slots beside the nodes). A
///    group that spans more ranks is a block of its own, and no block
///    crosses it.
/// 2. Compaction: each block takes the leftmost center that keeps the gaps.
///    The members of a block share one center line.
/// 3. The method runs two times: with the left median and a pack to the
///    left, and with the right median and a pack to the right. The result is
///    the mean of the two runs. Both runs obey the gaps, and each gap rule is
///    linear, so the mean obeys the gaps too.
pub(super) fn pack(
    entries: &mut [Entry],
    links: &[(usize, usize)],
    gap: usize,
) -> (Vec<usize>, usize) {
    entries.sort_by(|a, b| compare_keys(a.key, b.key).then(a.item.cmp(&b.item)));
    if entries.is_empty() {
        return (Vec::new(), 0);
    }
    // One row for each rank where an entry starts or the rank after an
    // entry ends: between two such ranks, the same entries are active. A
    // deep nest of groups thus has few rows in each group.
    let mut starts: Vec<usize> = entries
        .iter()
        .flat_map(|e| [e.ranks.0, e.ranks.1 + 1])
        .collect();
    starts.sort_unstable();
    starts.dedup();
    starts.pop(); // The rank after the last entry starts no row.
    let mut lists = vec![Vec::new(); starts.len()];
    for (e, entry) in entries.iter().enumerate() {
        let first = starts.partition_point(|&r| r < entry.ranks.0);
        let end = starts.partition_point(|&r| r <= entry.ranks.1);
        for row in &mut lists[first..end] {
            row.push(e);
        }
    }
    let rows = Bands {
        rank: starts,
        entries: lists,
    };
    // The neighbours of each entry in the rank above
    let mut by_unit: Vec<(usize, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(e, entry)| entry.unit.map(|u| (u, e)))
        .collect();
    by_unit.sort_unstable();
    let find = |u: usize| {
        by_unit
            .binary_search_by_key(&u, |p| p.0)
            .ok()
            .map(|i| by_unit[i].1)
    };
    let mut near = Near {
        above: vec![Vec::new(); entries.len()],
        below: vec![Vec::new(); entries.len()],
    };
    for &(a, b) in links {
        if let (Some(a), Some(b)) = (find(a), find(b)) {
            near.above[b].push(a);
            near.below[a].push(b);
        }
    }

    let left = align_and_compact(entries, &rows, &near, gap, false);
    let right = align_and_compact(entries, &rows, &near, gap, true);
    let x: Vec<usize> = left.iter().zip(&right).map(|(a, b)| (a + b) / 2).collect();
    let width = entries
        .iter()
        .zip(&x)
        .map(|(e, x)| x + e.width)
        .max()
        .unwrap_or(0);
    (x, width)
}

/// The active entries of a container, one row for each group of ranks
/// with the same active entries
pub(super) struct Bands {
    /// The first rank of each row
    pub(super) rank: Vec<usize>,
    /// The entries of each row, in increasing index order
    pub(super) entries: Vec<Vec<usize>>,
}

/// The linked entries of each entry, in the ranks above and below
pub(super) struct Near {
    pub(super) above: Vec<Vec<usize>>,
    pub(super) below: Vec<Vec<usize>>,
}

/// The median positions of a list of positions. For an even count, the
/// two middle positions, the left one first.
pub(super) fn medians(mut list: Vec<usize>) -> Vec<usize> {
    list.sort_unstable();
    list.dedup();
    let k = list.len();
    match k {
        0 => Vec::new(),
        _ if k % 2 == 1 => vec![list[k / 2]],
        _ => vec![list[k / 2 - 1], list[k / 2]],
    }
}

/// One run of [`pack`]. With `mirror`, the run reads each rank from the
/// right, and packs to the right.
pub(super) fn align_and_compact(
    entries: &[Entry],
    rows: &Bands,
    near: &Near,
    gap: usize,
    mirror: bool,
) -> Vec<usize> {
    let n = entries.len();
    let order: Vec<Vec<usize>> = rows
        .entries
        .iter()
        .map(|row| {
            if mirror {
                row.iter().rev().copied().collect()
            } else {
                row.clone()
            }
        })
        .collect();
    // A row lists its entries in increasing index order, so a binary
    // search finds the position of an entry.
    let place_in = |r: usize, e: usize| {
        let row = &rows.entries[r];
        let i = row.binary_search(&e).unwrap_or(0);
        if mirror {
            row.len() - 1 - i
        } else {
            i
        }
    };
    let multi = |e: usize| entries[e].ranks.0 != entries[e].ranks.1;

    // Step 1: alignment. `root[e]` is the top entry of the block of `e`.
    let mut root: Vec<usize> = (0..n).collect();
    let mut taken = vec![false; n];
    for r in 1..order.len() {
        let row = &order[r];
        // An anchor is a group that spans this rank and the rank above. A
        // block must not cross it: `ceiling[i]` is the position, in the rank
        // above, of the next anchor after position `i`.
        // Row `r - 1` holds the rank above the first rank of row `r`.
        let anchor = |e: usize| multi(e) && entries[e].ranks.0 < rows.rank[r];
        let mut ceiling = vec![usize::MAX; row.len()];
        let mut next = usize::MAX;
        for i in (0..row.len()).rev() {
            ceiling[i] = next;
            if anchor(row[i]) {
                next = place_in(r - 1, row[i]);
            }
        }
        let mut floor: Option<usize> = None;
        for (i, &u) in row.iter().enumerate() {
            if anchor(u) {
                floor = Some(place_in(r - 1, u));
            }
            // A node aligns with a node, and a lane cell with the lane cell
            // of its edge in the rank above (the inner segment of
            // Brandes-Köpf). The lanes stand outside the nodes in each rank,
            // so the two kinds of links do not cross.
            let kind = |e: usize| match entries[e].item {
                Item::Node(_) => Some(false),
                Item::Lane(_) => Some(true),
                _ => None,
            };
            if multi(u) || kind(u).is_none() {
                continue;
            }
            let up = medians(near.above[u].iter().map(|&m| place_in(r - 1, m)).collect());
            for p in up {
                let m = order[r - 1][p];
                if kind(m) != kind(u) {
                    continue;
                }
                let down = medians(near.below[m].iter().map(|&c| place_in(r, c)).collect());
                let mutual = down.contains(&i);
                if mutual && !taken[m] && floor.is_none_or(|f| p > f) && p < ceiling[i] {
                    root[u] = root[m];
                    taken[m] = true;
                    floor = Some(p);
                    break;
                }
            }
        }
    }

    // Step 2: compaction. The center of a block is in half cells, so that
    // a block of odd and even widths has one exact center line. The edge
    // `a -> b` asks for `center[b] >= center[a] + need`.
    let mut center = vec![0usize; n];
    for (e, entry) in entries.iter().enumerate() {
        center[root[e]] = center[root[e]].max(entry.width);
    }
    let mut out: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    let mut waiting = vec![0usize; n];
    for row in &order {
        for w in row.windows(2) {
            let (a, b) = (w[0], w[1]);
            let need = entries[a].width + entries[b].width + 2 * gap;
            out[root[a]].push((root[b], need));
            waiting[root[b]] += 1;
        }
    }
    let mut ready: Vec<usize> = (0..n)
        .filter(|&e| root[e] == e && waiting[e] == 0)
        .collect();
    let mut done = 0;
    while let Some(a) = ready.pop() {
        done += 1;
        for &(b, need) in &out[a] {
            center[b] = center[b].max(center[a] + need);
            waiting[b] -= 1;
            if waiting[b] == 0 {
                ready.push(b);
            }
        }
    }
    debug_assert_eq!(
        done,
        (0..n).filter(|&e| root[e] == e).count(),
        "the blocks cross"
    );

    let mut x: Vec<usize> = (0..n)
        .map(|e| (center[root[e]] - entries[e].width) / 2)
        .collect();
    if mirror {
        let width = x
            .iter()
            .zip(entries)
            .map(|(x, e)| x + e.width)
            .max()
            .unwrap_or(0);
        for (x, e) in x.iter_mut().zip(entries) {
            *x = width - *x - e.width;
        }
    }
    x
}
