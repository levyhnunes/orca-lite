//! Port of `src/lib/gitDiff.ts`: unified diff rows and relative dates.

use gpui::SharedString;
use jiff::{tz::TimeZone, Timestamp, Zoned};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Hunk,
    Context,
    Add,
    Del,
    Meta,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: SharedString,
}

/// Painting cost grows with line length; nobody reads a minified bundle in a diff.
const MAX_LINE_CHARS: usize = 2000;

fn hunk_start(line: &str) -> Option<(u32, u32)> {
    let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let start = |range: &str| range.split(',').next()?.parse().ok();
    Some((start(old)?, start(new)?))
}

pub fn parse(raw: &str, full_file: bool) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let (mut in_hunk, mut old, mut new) = (false, 0, 0);
    let mut hunks = Vec::new();
    for line in raw.split('\n') {
        if let Some(start) = hunk_start(line) {
            in_hunk = true;
            (old, new) = start;
            hunks.push(start);
            lines.push(Line {
                kind: Kind::Hunk,
                old: None,
                new: None,
                text: line.to_string().into(),
            });
            continue;
        }
        if !in_hunk {
            continue;
        }
        let (kind, text) = match line.as_bytes().first() {
            Some(b'+') => (Kind::Add, &line[1..]),
            Some(b'-') => (Kind::Del, &line[1..]),
            Some(b' ') => (Kind::Context, &line[1..]),
            Some(b'\\') => (Kind::Meta, line),
            _ => {
                in_hunk = !line.starts_with("diff --git ");
                continue;
            }
        };
        let take = |counts: bool, counter: &mut u32| {
            counts.then(|| {
                *counter += 1;
                *counter - 1
            })
        };
        lines.push(Line {
            kind,
            old: take(matches!(kind, Kind::Del | Kind::Context), &mut old),
            new: take(matches!(kind, Kind::Add | Kind::Context), &mut new),
            text: clean(text),
        });
    }
    // A single hunk from line 1 is the whole file: its header says nothing.
    if full_file && matches!(hunks[..], [(0 | 1, 0 | 1)]) {
        lines.remove(0);
    }
    lines
}

fn clean(text: &str) -> SharedString {
    let text = text.trim_end_matches('\r').replace('\t', "        ");
    match text.char_indices().nth(MAX_LINE_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]).into(),
        None => text.into(),
    }
}

/// Finds its way back to a line when a diff switches between hunks and the whole file.
#[derive(Clone, Copy, Debug)]
pub enum Anchor {
    FirstChange,
    /// The line at the top of the view, and how far below the edge it was.
    Line {
        old: Option<u32>,
        new: Option<u32>,
        below: f32,
    },
}

pub const ROW: f32 = 20.;

impl Anchor {
    /// The row to show and how far below the top, in the other version of the diff.
    pub fn resolve(self, lines: &[Line]) -> Option<(usize, f32)> {
        let (old, new, below) = match self {
            Self::FirstChange => {
                let change = |line: &Line| matches!(line.kind, Kind::Add | Kind::Del);
                return Some((lines.iter().position(change)?, 5. * ROW));
            }
            Self::Line { old, new, below } => (old, new, below),
        };
        let same = |line: &Line| new.is_some() && line.new == new;
        let same_old = |line: &Line| old.is_some() && line.old == old;
        let found = lines.iter().position(same);
        if let Some(ix) = found.or_else(|| lines.iter().position(same_old)) {
            return Some((ix, below));
        }
        // An unchanged region that the hunks leave out: the closest line they have.
        let target = new.or(old)?;
        let distance = |line: &Line| {
            let number = if new.is_some() {
                line.new.or(line.old)
            } else {
                line.old.or(line.new)
            };
            number.map(|n| n.abs_diff(target))
        };
        let numbered = lines.iter().enumerate();
        let closest = numbered
            .filter_map(|(ix, line)| Some((distance(line)?, ix)))
            .min()?;
        Some((closest.1, 3. * ROW))
    }
}

/// One row of the side-by-side view: indexes into the lines, old on the left and new on
/// the right. Context, hunk headers and notes have the same line on both sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub left: Option<usize>,
    pub right: Option<usize>,
}

/// Each run of removed lines faces the run of added lines that follows it.
pub fn pairs(lines: &[Line]) -> Vec<Pair> {
    let mut rows = Vec::with_capacity(lines.len());
    let mut ix = 0;
    while ix < lines.len() {
        if lines[ix].kind != Kind::Del && lines[ix].kind != Kind::Add {
            rows.push(Pair {
                left: Some(ix),
                right: Some(ix),
            });
            ix += 1;
            continue;
        }
        let run =
            |from: usize, kind| from + lines[from..].iter().take_while(|l| l.kind == kind).count();
        let dels = ix..run(ix, Kind::Del);
        let adds = dels.end..run(dels.end, Kind::Add);
        for n in 0..dels.len().max(adds.len()) {
            rows.push(Pair {
                left: (n < dels.len()).then(|| dels.start + n),
                right: (n < adds.len()).then(|| adds.start + n),
            });
        }
        ix = adds.end;
    }
    rows
}

/// Changes only: the same with or without the rest of the file around them.
pub fn fingerprint(lines: &[Line]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for line in lines
        .iter()
        .filter(|l| matches!(l.kind, Kind::Add | Kind::Del))
    {
        (
            line.kind == Kind::Add,
            line.old,
            line.new,
            line.text.as_ref(),
        )
            .hash(&mut hasher);
    }
    hasher.finish()
}

fn local(secs: i64, zone: &TimeZone) -> Zoned {
    let time = Timestamp::from_second(secs).unwrap_or_default();
    time.to_zoned(zone.clone())
}

/// How long before `now` something happened, in Unix seconds.
pub fn relative_time(then: i64, now: i64, zone: &TimeZone) -> String {
    let ago = |n: i64, unit: &str| match n {
        1 => format!("1 {unit} ago"),
        n => format!("{n} {unit}s ago"),
    };
    if then == 0 {
        return String::new();
    }
    let secs = (now - then).max(0);
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86_400 => ago(secs / 3600, "hour"),
        86_400..172_800 => "yesterday".into(),
        172_800..604_800 => ago(secs / 86_400, "day"),
        604_800..3_024_000 => ago(secs / 604_800, "week"),
        _ => {
            let date = local(then, zone);
            let format = if date.year() == local(now, zone).year() {
                "%b %d"
            } else {
                "%b %d, %Y"
            };
            date.strftime(format).to_string()
        }
    }
}

pub fn absolute_time(then: i64, zone: &TimeZone) -> String {
    match then {
        0 => String::new(),
        _ => local(then, zone)
            .strftime("%b %-d, %Y, %-I:%M %p")
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,3 +1,3 @@ fn\n a\n-b\n+c\n\td\n d\n\\ No newline at end of file\n";

    #[test]
    fn numbers_both_sides() {
        let lines = parse(DIFF, false);
        let rows: Vec<_> = lines.iter().map(|l| (l.kind, l.old, l.new)).collect();
        assert_eq!(
            rows,
            [
                (Kind::Hunk, None, None),
                (Kind::Context, Some(1), Some(1)),
                (Kind::Del, Some(2), None),
                (Kind::Add, None, Some(2)),
                (Kind::Context, Some(3), Some(3)),
                (Kind::Meta, None, None),
            ]
        );
    }

    #[test]
    fn full_file_drops_the_only_header() {
        assert_eq!(parse(DIFF, true)[0].kind, Kind::Context);
        let partial = DIFF.replace("-1,3 +1,3", "-9,3 +9,3");
        assert_eq!(parse(&partial, true)[0].kind, Kind::Hunk);
    }

    #[test]
    fn side_by_side_faces_removals_with_additions() {
        let raw = "@@ -1,5 +1,5 @@\n a\n-b\n-c\n+B\n d\n+e\n-f\n";
        let lines = parse(raw, false);
        let rows: Vec<_> = pairs(&lines).iter().map(|p| (p.left, p.right)).collect();
        let (s, n) = (Some, None);
        assert_eq!(
            rows,
            [
                (s(0), s(0)),
                (s(1), s(1)),
                (s(2), s(4)),
                (s(3), n),
                (s(5), s(5)),
                (n, s(6)),
                (s(7), n),
            ]
        );
    }

    #[test]
    fn the_fingerprint_ignores_the_surroundings() {
        let full = "@@ -1,4 +1,4 @@\n a\n-b\n+c\n d\n";
        let hunk = "@@ -2,1 +2,1 @@\n-b\n+c\n";
        let print = |raw, full| fingerprint(&parse(raw, full));
        assert_eq!(print(full, true), print(hunk, false));
        assert_ne!(print(hunk, false), print(&hunk.replace("+c", "+x"), false));
    }

    #[test]
    fn formats_dates_like_the_app() {
        let now = 1_797_552_000; // 2026-12-18
        let ago = |secs| relative_time(now - secs, now, &TimeZone::UTC);
        assert_eq!(ago(30), "just now");
        assert_eq!(ago(3600), "1 hour ago");
        assert_eq!(ago(90_000), "yesterday");
        assert_eq!(ago(14 * 86_400), "2 weeks ago");
        assert_eq!(ago(60 * 86_400), "Oct 19");
        assert_eq!(ago(now - 1), "Jan 01, 1970");
        assert_eq!(
            absolute_time(now + 47_040, &TimeZone::UTC),
            "Dec 18, 2026, 1:04 PM"
        );
    }

    #[test]
    fn finds_its_place_after_switching_modes() {
        let line = |old, new, kind| Line {
            kind,
            old,
            new,
            text: "".into(),
        };
        let hunks = [
            line(None, None, Kind::Hunk),
            line(Some(40), Some(40), Kind::Context),
            line(Some(41), None, Kind::Del),
            line(None, Some(41), Kind::Add),
        ];
        let at = |old, new| Anchor::Line {
            old,
            new,
            below: 7.,
        };
        assert_eq!(Anchor::FirstChange.resolve(&hunks), Some((2, 100.)));
        assert_eq!(at(None, Some(41)).resolve(&hunks), Some((3, 7.)));
        assert_eq!(at(Some(41), None).resolve(&hunks), Some((2, 7.)));
        assert_eq!(at(Some(9), Some(9)).resolve(&hunks), Some((1, 60.)));
        assert_eq!(at(Some(9), Some(9)).resolve(&hunks[..1]), None);
    }
}
