//! Port of `src/lib/gitDiff.ts`: unified diff rows and relative dates.

use gpui::SharedString;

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

/// `now` and `then` in Unix seconds.
pub fn relative_time(then: i64, now: i64) -> String {
    let ago = |n: i64, unit: &str| match n {
        1 => format!("1 {unit} ago"),
        n => format!("{n} {unit}s ago"),
    };
    let secs = (now - then).max(0);
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86_400 => ago(secs / 3600, "hour"),
        86_400..172_800 => "yesterday".into(),
        172_800..604_800 => ago(secs / 86_400, "day"),
        604_800..3_024_000 => ago(secs / 604_800, "week"),
        _ => {
            let (year, month, day) = civil(then);
            let name = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ][month - 1];
            if year == civil(now).0 {
                format!("{name} {day:02}")
            } else {
                format!("{name} {day:02}, {year}")
            }
        }
    }
}

/// Unix seconds to (year, month, day), UTC. Howard Hinnant's `civil_from_days`.
fn civil(secs: i64) -> (i64, usize, i64) {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month as usize, day)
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
    fn formats_dates_like_the_app() {
        let now = 1_797_552_000; // 2026-12-18
        assert_eq!(relative_time(now - 30, now), "just now");
        assert_eq!(relative_time(now - 3600, now), "1 hour ago");
        assert_eq!(relative_time(now - 90_000, now), "yesterday");
        assert_eq!(relative_time(now - 14 * 86_400, now), "2 weeks ago");
        assert_eq!(relative_time(now - 60 * 86_400, now), "Oct 19");
        assert_eq!(relative_time(0, now), "Jan 01, 1970");
    }
}
