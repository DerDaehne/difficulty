//! What `dif fix` changed (§0.3a): a line diff of the content before and after.

use std::collections::{HashMap, HashSet};

use crate::excerpt;
use crate::term::{Style, Text};

/// Neighbouring changed lines.
struct Block<'a> {
    /// The number of the first line in the new content.
    line: usize,
    old: Vec<&'a [u8]>,
    new: Vec<&'a [u8]>,
}

/// For each block of neighbouring changed lines: `name:line` (of the new content), the old
/// lines behind `  - `, then the new ones behind `  + `. Line endings are not compared.
pub fn shown(name: &str, old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for block in blocks(old, new) {
        out.extend(format!("{name}:{}\n", block.line).into_bytes());
        for l in block.old {
            out.extend([b"  - ", l, b"\n"].concat());
        }
        for l in block.new {
            out.extend([b"  + ", l, b"\n"].concat());
        }
    }
    out
}

/// `shown` for a terminal: a long line is cut around its first change.
pub fn put(text: &mut Text, name: &str, old: &[u8], new: &[u8]) {
    for block in blocks(old, new) {
        text.put(Style::Place, &format!("{name}:{}", block.line));
        text.end_line();
        for (k, l) in block.old.iter().enumerate() {
            put_line(text, (Style::Bad, "  - "), l, block.new.get(k));
        }
        for (k, l) in block.new.iter().enumerate() {
            put_line(text, (Style::Good, "  + "), l, block.old.get(k));
        }
    }
}

fn put_line(text: &mut Text, (style, sign): (Style, &str), line: &[u8], other: Option<&&[u8]>) {
    let same = |other: &&[u8]| line.iter().zip(*other).take_while(|(a, b)| a == b).count();
    let mut change = other.map_or(0, same);
    // not into the middle of a character
    while change > 0 && line.get(change).is_some_and(|b| b & 0xc0 == 0x80) {
        change -= 1;
    }
    let room = text.look.columns.saturating_sub(sign.len() + 1);
    let room = room.max(excerpt::LEAST_COLUMNS);
    let row = excerpt::row(line, (change, change), room, text.look);
    text.put(style, sign)
        .put_shown(style, &row.shown)
        .end_line();
}

fn blocks<'a>(old: &'a [u8], new: &'a [u8]) -> Vec<Block<'a>> {
    let (old, new) = (lines(old), lines(new));
    let (removed, added) = changed(&old, &new);
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        let from = (i, j);
        while i < old.len() && removed[i] {
            i += 1;
        }
        while j < new.len() && added[j] {
            j += 1;
        }
        if (i, j) == from {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        out.push(Block {
            line: from.1 + 1,
            old: old[from.0..i].to_vec(),
            new: new[from.1..j].to_vec(),
        });
    }
    out
}

fn lines(text: &[u8]) -> Vec<&[u8]> {
    text.split_inclusive(|&b| b == b'\n')
        .map(|l| match l.strip_suffix(b"\n") {
            Some(l) => l.strip_suffix(b"\r").unwrap_or(l),
            None => l,
        })
        .collect()
}

/// Which lines of `old` and of `new` are not part of their longest common subsequence.
fn changed(old: &[&[u8]], new: &[&[u8]]) -> (Vec<bool>, Vec<bool>) {
    let mut ids = HashMap::new();
    let mut number = |lines: &[&[u8]]| -> Vec<usize> {
        lines
            .iter()
            .map(|l| {
                let next = ids.len();
                *ids.entry(l.to_vec()).or_insert(next)
            })
            .collect()
    };
    let (a, b) = (number(old), number(new));
    // a line the other side does not have cannot be common: most fixed lines leave here
    let (in_a, in_b): (HashSet<usize>, HashSet<usize>) =
        (a.iter().copied().collect(), b.iter().copied().collect());
    let (at_a, a): (Vec<usize>, Vec<usize>) = (a.into_iter().enumerate())
        .filter(|(_, l)| in_b.contains(l))
        .unzip();
    let (at_b, b): (Vec<usize>, Vec<usize>) = (b.into_iter().enumerate())
        .filter(|(_, l)| in_a.contains(l))
        .unzip();
    let mut common = Vec::new();
    matches(&a, &b, (0, 0), &mut common);
    let (mut removed, mut added) = (vec![true; old.len()], vec![true; new.len()]);
    for (i, j) in common {
        removed[at_a[i]] = false;
        added[at_b[j]] = false;
    }
    (removed, added)
}

/// Myers in linear space: pushes the index pairs of a longest common subsequence, shifted by
/// `at`.
fn matches(
    mut a: &[usize],
    mut b: &[usize],
    mut at: (usize, usize),
    out: &mut Vec<(usize, usize)>,
) {
    while !a.is_empty() && !b.is_empty() && a[0] == b[0] {
        out.push(at);
        (a, b, at) = (&a[1..], &b[1..], (at.0 + 1, at.1 + 1));
    }
    while !a.is_empty() && !b.is_empty() && a[a.len() - 1] == b[b.len() - 1] {
        out.push((at.0 + a.len() - 1, at.1 + b.len() - 1));
        (a, b) = (&a[..a.len() - 1], &b[..b.len() - 1]);
    }
    if a.is_empty() || b.is_empty() {
        return;
    }
    let (x, y) = middle(a, b);
    matches(&a[..x], &b[..y], at, out);
    matches(&a[x..], &b[y..], (at.0 + x, at.1 + y), out);
}

/// A point inside a shortest edit path, found from both ends at once. `a` and `b` are not empty
/// and differ in their first and in their last element.
fn middle(a: &[usize], b: &[usize]) -> (usize, usize) {
    let max = (a.len() + b.len()).div_ceil(2) as isize;
    // the furthest x on each diagonal, forwards and backwards
    let mut ends = [vec![0; slot(max, max + 2)], vec![0; slot(max, max + 2)]];
    for d in 0..=max {
        for back in [false, true] {
            if let Some(point) = step(a, b, &mut ends, d, back) {
                return point;
            }
        }
    }
    unreachable!("the two searches meet after half of the edits")
}

/// Where diagonal `k` of a search of at most `max` edits is stored.
fn slot(max: isize, k: isize) -> usize {
    (k + max + 1) as usize
}

/// Extends one of the two searches to `d` edits; the point where it meets the other one.
fn step(
    a: &[usize],
    b: &[usize],
    ends: &mut [Vec<isize>; 2],
    d: isize,
    back: bool,
) -> Option<(usize, usize)> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let (delta, max) = (n - m, (n + m + 1) / 2);
    let same = |x: isize, y: isize| match back {
        false => a[x as usize] == b[y as usize],
        true => a[(n - 1 - x) as usize] == b[(m - 1 - y) as usize],
    };
    for k in (-d..=d).step_by(2) {
        let v = &ends[back as usize];
        let down = k == -d || (k != d && v[slot(max, k - 1)] < v[slot(max, k + 1)]);
        let mut x = if down {
            v[slot(max, k + 1)]
        } else {
            v[slot(max, k - 1)] + 1
        };
        let mut y = x - k;
        while x < n && y < m && same(x, y) {
            (x, y) = (x + 1, y + 1);
        }
        ends[back as usize][slot(max, k)] = x;
        // the searches meet when the other one already reached this diagonal
        let other = delta - k;
        let reach = if back { d } else { d - 1 };
        let meets = (delta % 2 == 0) == back && other.abs() <= reach;
        if meets && x <= n && y <= m && x + ends[!back as usize][slot(max, other)] >= n {
            let (x, y) = if back { (n - x, m - y) } else { (x, y) };
            return Some((x as usize, y as usize));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every list of up to `len` elements out of three.
    fn lists(len: usize) -> Vec<Vec<usize>> {
        let mut all = vec![Vec::new()];
        let mut from = 0;
        for _ in 0..len {
            let to = all.len();
            for i in from..to {
                for e in 0..3 {
                    all.push([&all[i][..], &[e]].concat());
                }
            }
            from = to;
        }
        all
    }

    fn lcs_length(a: &[usize], b: &[usize]) -> usize {
        let mut row = vec![0; b.len() + 1];
        for x in a {
            let mut left_up = 0;
            for (j, y) in b.iter().enumerate() {
                let up = row[j + 1];
                row[j + 1] = if x == y { left_up + 1 } else { up.max(row[j]) };
                left_up = up;
            }
        }
        row[b.len()]
    }

    fn text(old: &str, new: &str) -> String {
        String::from_utf8_lossy(&shown("f", old.as_bytes(), new.as_bytes())).into_owned()
    }

    #[test]
    fn lines_only_removed_or_only_added_carry_the_number_in_the_new_content() {
        assert_eq!(text("a\nb\nc\n", "a\nc\n"), "f:2\n  - b\n");
        assert_eq!(text("a\nb\n", "a\n"), "f:2\n  - b\n");
        assert_eq!(text("a\nc\n", "a\n\tb\nc\n"), "f:2\n  + \tb\n");
        assert_eq!(text("", "a\n"), "f:1\n  + a\n");
        assert_eq!(text("a\n", ""), "f:1\n  - a\n");
    }

    #[test]
    fn line_endings_are_neither_shown_nor_compared() {
        assert_eq!(text("a;\r\nb\r\n", "a\r\nb\r\n"), "f:1\n  - a;\n  + a\n");
        assert_eq!(text("a\nb", "a\nb\n"), "");
        assert_eq!(text("a\r\nb\n", "a\nb\n"), "");
    }

    #[test]
    fn matches_form_a_longest_common_subsequence() {
        let all = lists(6);
        for a in &all {
            for b in &all {
                let mut common = Vec::new();
                matches(a, b, (0, 0), &mut common);
                common.sort();
                assert_eq!(common.len(), lcs_length(a, b), "{a:?} {b:?}");
                assert!(common.iter().all(|&(i, j)| a[i] == b[j]), "{a:?} {b:?}");
                let rising = common
                    .windows(2)
                    .all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1);
                assert!(rising, "{a:?} {b:?}");
            }
        }
    }
}
