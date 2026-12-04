//! Splitting one of GitHub's hunks into parts.
//!
//! GitHub merges changes into one hunk whenever fewer than about seven
//! unchanged lines separate them, so an import change often shares a hunk with
//! the code below it. The pre-pass classifies each part on its own and keeps a
//! part apart only when that lets it be collapsed (see `super::analyze`).

use std::ops::Range;

/// One part: a range of the hunk's body lines (after its header), and its text
/// with a header of its own.
pub struct Part {
    pub lines: Range<usize>,
    pub text: String,
}

fn is_context(raw: &str) -> bool {
    let line = raw.trim_end_matches(['\n', '\r']);
    line.is_empty() || line.starts_with(' ')
}

/// Body line ranges, one per group of changes. Unchanged lines between two
/// groups are shared out, the first half to the group above.
pub fn groups(body: &[&str]) -> Vec<Range<usize>> {
    let mut cuts = vec![0];
    let mut i = 0;
    let mut seen_change = false;
    while i < body.len() {
        if !is_context(body[i]) {
            seen_change = true;
            i += 1;
            continue;
        }
        let start = i;
        while i < body.len() && is_context(body[i]) {
            i += 1;
        }
        // Only a gap between two changes divides them.
        if seen_change && i < body.len() {
            cuts.push(start + (i - start) / 2);
        }
    }
    cuts.push(body.len());
    cuts.dedup();
    cuts.windows(2).map(|w| w[0]..w[1]).collect()
}

/// The text of body lines `lines`, under a header for their own line numbers.
/// `old_start` and `new_start` are the hunk's.
pub fn part(body: &[&str], old_start: u32, new_start: u32, lines: Range<usize>) -> Part {
    let (mut old, mut new) = (old_start, new_start);
    let count = |raw: &str| match raw.as_bytes().first() {
        Some(b'+') => (0, 1),
        Some(b'-') => (1, 0),
        Some(b'\\') => (0, 0),
        _ => (1, 1),
    };
    for raw in &body[..lines.start] {
        let (o, n) = count(raw);
        old += o;
        new += n;
    }
    let (old_lines, new_lines) = body[lines.clone()]
        .iter()
        .map(|raw| count(raw))
        .fold((0, 0), |(o, n), (a, b)| (o + a, n + b));
    // An empty side starts at the line before it, as in any unified diff.
    let start = |first: u32, len: u32| if len == 0 { first.saturating_sub(1) } else { first };
    let mut text = format!(
        "@@ -{},{old_lines} +{},{new_lines} @@\n",
        start(old, old_lines),
        start(new, new_lines)
    );
    for raw in &body[lines.clone()] {
        text.push_str(raw);
    }
    Part { lines, text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prepass::hunks::parse_hunks;

    fn body(text: &str) -> Vec<&str> {
        text.split_inclusive('\n').collect()
    }

    #[test]
    fn splits_between_groups_of_changes() {
        let b = body(" a\n-b\n+c\n d\n e\n f\n+g\n h\n");
        assert_eq!(groups(&b), vec![0..4, 4..8]);
        // Leading and trailing context stays with its group.
        assert_eq!(groups(&body(" a\n+b\n c\n")), vec![0..3]);
        assert_eq!(groups(&body("-a\n+b\n")), vec![0..2]);
    }

    #[test]
    fn parts_get_their_own_line_numbers() {
        let b = body(" a\n-b\n+c\n d\n e\n f\n+g\n h\n");
        let first = part(&b, 10, 20, 0..4);
        assert_eq!(first.text, "@@ -10,3 +20,3 @@\n a\n-b\n+c\n d\n");
        let second = part(&b, 10, 20, 4..8);
        assert_eq!(second.text, "@@ -13,3 +23,4 @@\n e\n f\n+g\n h\n");
        let parsed = parse_hunks(&second.text);
        assert_eq!((parsed[0].new_start, parsed[0].new_lines), (23, 4));
    }

    #[test]
    fn empty_side_starts_at_the_line_before() {
        let b = body("-a\n x\n+b\n");
        assert_eq!(part(&b, 5, 5, 2..3).text, "@@ -6,0 +6,1 @@\n+b\n");
    }
}
