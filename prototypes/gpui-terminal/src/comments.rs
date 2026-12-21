//! Review comments on picked diff lines, and the text an agent receives for them.

use crate::diff::{Kind, Line};

/// More than this many lines of code in one comment are left out of the text.
const MAX_CODE_LINES: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub path: String,
    /// Short hash, for a comment on a commit rather than on the working tree.
    pub commit: Option<String>,
    /// "line 4", "lines 4-9" or "removed lines 4-9".
    pub lines: String,
    /// The picked lines, each with its diff sign.
    pub code: String,
    pub note: String,
    /// The old and new numbers of the last line picked: the review shows the comment under it.
    pub after: (Option<u32>, Option<u32>),
}

impl Comment {
    pub fn new(path: &str, commit: Option<&str>, picked: &[Line], note: &str) -> Self {
        let code: Vec<_> = picked
            .iter()
            .filter_map(|line| {
                let sign = match line.kind {
                    Kind::Add => '+',
                    Kind::Del => '-',
                    Kind::Context => ' ',
                    Kind::Hunk | Kind::Meta => return None,
                };
                Some(format!("{sign}{}", line.text))
            })
            .collect();
        let mut text = code[..code.len().min(MAX_CODE_LINES)].join("\n");
        if code.len() > MAX_CODE_LINES {
            text.push_str(&format!("\n… {} more lines", code.len() - MAX_CODE_LINES));
        }
        Self {
            path: path.to_string(),
            commit: commit.map(|hash| hash.chars().take(7).collect()),
            lines: describe(picked),
            code: text,
            note: note.trim().to_string(),
            after: picked
                .iter()
                .rev()
                .find(|line| line.old.is_some() || line.new.is_some())
                .map_or((None, None), |line| (line.old, line.new)),
        }
    }

    /// Where the comment points, as the queue shows it.
    pub fn place(&self) -> String {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        format!("{name}, {}", self.lines)
    }
}

/// The numbers of the new file, or of the old one when only removals were picked.
pub fn describe(picked: &[Line]) -> String {
    let span = |numbers: Vec<u32>| {
        let (first, last) = (numbers.iter().min()?, numbers.iter().max()?);
        Some(match first == last {
            true => format!("line {first}"),
            false => format!("lines {first}-{last}"),
        })
    };
    let new = picked.iter().filter_map(|line| line.new).collect();
    let old = picked.iter().filter_map(|line| line.old).collect();
    span(new)
        .or_else(|| span(old).map(|lines| format!("removed {lines}")))
        .unwrap_or_else(|| "hunk header".into())
}

/// One message for every comment, ready to paste into an agent.
pub fn prompt(comments: &[Comment]) -> String {
    let mut text = String::from("Comments from my review of these changes:\n");
    for comment in comments {
        let at = match &comment.commit {
            Some(hash) => format!("{} in commit {hash}", comment.path),
            None => comment.path.clone(),
        };
        text.push_str(&format!("\n{at}, {}:\n", comment.lines));
        if !comment.code.is_empty() {
            // A fence longer than any run of backticks in the code cannot be closed by it.
            let mut fence = "```".to_string();
            while comment.code.contains(&fence) {
                fence.push('`');
            }
            text.push_str(&format!("{fence}diff\n{}\n{fence}\n", comment.code));
        }
        if !comment.note.is_empty() {
            text.push_str(&format!("{}\n", comment.note));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(kind: Kind, old: Option<u32>, new: Option<u32>, text: &str) -> Line {
        Line {
            kind,
            old,
            new,
            text: text.to_string().into(),
        }
    }

    #[test]
    fn a_comment_names_the_new_lines_and_keeps_the_signs() {
        let picked = [
            line(Kind::Hunk, None, None, "@@ -40,2 +40,2 @@"),
            line(Kind::Context, Some(40), Some(40), "let items = list();"),
            line(Kind::Del, Some(41), None, "let x = items[0];"),
            line(Kind::Add, None, Some(41), "let x = items.first();"),
        ];
        let comment = Comment::new("src/app.rs", None, &picked, "  may be empty \n");
        assert_eq!(comment.lines, "lines 40-41");
        assert_eq!(comment.place(), "app.rs, lines 40-41");
        assert_eq!(
            comment.code,
            " let items = list();\n-let x = items[0];\n+let x = items.first();"
        );
        assert_eq!(comment.note, "may be empty");
        assert_eq!(comment.after, (None, Some(41)));
        let removed = Comment::new("a.rs", Some("abcdef123"), &picked[2..3], "");
        assert_eq!(
            (removed.lines.as_str(), removed.commit.as_deref()),
            ("removed line 41", Some("abcdef1"))
        );
    }

    #[test]
    fn the_prompt_lists_every_comment() {
        let one = Comment::new(
            "src/app.rs",
            None,
            &[line(Kind::Add, None, Some(3), "x()")],
            "why?",
        );
        let two = Comment {
            code: "+let s = \"```\";".into(),
            note: String::new(),
            ..Comment::new(
                "b.rs",
                Some("1234567"),
                &[line(Kind::Add, None, Some(9), "")],
                "",
            )
        };
        assert_eq!(
            prompt(&[one, two]),
            "Comments from my review of these changes:\n\
             \nsrc/app.rs, line 3:\n```diff\n+x()\n```\nwhy?\n\
             \nb.rs in commit 1234567, line 9:\n````diff\n+let s = \"```\";\n````\n"
        );
    }

    #[test]
    fn long_picks_are_cut() {
        let picked: Vec<_> = (1..=100)
            .map(|n| line(Kind::Add, None, Some(n), "x"))
            .collect();
        let comment = Comment::new("a.rs", None, &picked, "");
        assert_eq!(comment.code.lines().count(), MAX_CODE_LINES + 1);
        assert!(comment.code.ends_with("… 40 more lines"));
        assert_eq!(comment.lines, "lines 1-100");
    }
}
