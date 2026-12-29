//! Plain-text URL detection over one logical (unwrapped) line.

use std::ops::Range;

/// Char-index ranges of every http(s) URL in `line`.
pub fn find_urls(line: &[char]) -> Vec<Range<usize>> {
    let starts_with = |at: usize, prefix: &str| {
        prefix
            .chars()
            .enumerate()
            .all(|(i, c)| line.get(at + i).is_some_and(|l| l.eq_ignore_ascii_case(&c)))
    };
    let mut urls = Vec::new();
    let mut i = 0;
    while i < line.len() {
        let scheme = ["https://", "http://"]
            .into_iter()
            .find(|scheme| starts_with(i, scheme));
        let Some(scheme) = scheme else {
            i += 1;
            continue;
        };
        let body = i + scheme.len();
        let mut end = body;
        while line
            .get(end)
            .is_some_and(|c| !c.is_whitespace() && !c.is_control() && !"<>\"'`{}|\\^│".contains(*c))
        {
            end += 1;
        }
        // Sentence punctuation and unbalanced closing brackets are not part of the URL.
        while end > body {
            let last = line[end - 1];
            let count = |c: char| line[i..end].iter().filter(|l| **l == c).count();
            let trailing = match last {
                '.' | ',' | ';' | ':' | '!' | '?' => true,
                ')' => count(')') > count('('),
                ']' => count(']') > count('['),
                _ => false,
            };
            if !trailing {
                break;
            }
            end -= 1;
        }
        if end > body {
            urls.push(i..end);
        }
        i = end.max(i + 1);
    }
    urls
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        find_urls(&chars)
            .into_iter()
            .map(|r| chars[r].iter().collect())
            .collect()
    }

    #[test]
    fn trims_punctuation_but_keeps_balanced_parens() {
        assert_eq!(
            urls("veja (https://a.dev/x), http://b.io/w_(c). fim"),
            ["https://a.dev/x", "http://b.io/w_(c)"]
        );
        assert!(urls("https:// nada, ftp://x.y").is_empty());
    }
}
