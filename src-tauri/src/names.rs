//! Text helpers: guessing title and author from a filename, natural sort,
//! script detection and simple glob matching for exclude rules.

use std::cmp::Ordering;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Guess {
    pub title: String,
    pub authors: Vec<String>,
    pub series: Option<String>,
    pub series_index: Option<String>,
}

/// Guess metadata from a file stem such as `Kalki - Ponniyin Selvan (Ponniyin Selvan 1)`.
/// Real metadata from the file wins over this; it is only the fallback.
pub fn guess_from_stem(stem: &str) -> Guess {
    let cleaned = stem.replace('_', " ");
    let mut s = cleaned.trim().to_string();
    let mut g = Guess::default();

    // Trailing "(Series 3)" or "[Series 3]".
    if let Some(open) = s.rfind(['(', '[']) {
        if s.ends_with(')') || s.ends_with(']') {
            let inner = s[open + 1..s.len() - 1].trim().to_string();
            if let Some((name, idx)) = split_trailing_number(&inner) {
                g.series = Some(name);
                g.series_index = Some(idx);
                s = s[..open].trim().to_string();
            }
        }
    }

    // "Author - Title".
    if let Some((a, t)) = s.split_once(" - ") {
        let (a, t) = (a.trim(), t.trim());
        if !a.is_empty() && !t.is_empty() {
            g.authors = a
                .split(['&', ';'])
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect();
            s = t.to_string();
        }
    }

    g.title = collapse_spaces(&s);
    if g.title.is_empty() {
        g.title = stem.to_string();
    }
    g
}

/// "Harry Potter 3" -> ("Harry Potter", "3"); "Vol. 12" style suffixes too.
fn split_trailing_number(s: &str) -> Option<(String, String)> {
    let trimmed = s.trim_end();
    let digits_start = trimmed
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_digit() || *c == '.')
        .last()
        .map(|(i, _)| i)?;
    let num = &trimmed[digits_start..];
    if !num.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let name = trimmed[..digits_start]
        .trim_end_matches(|c: char| c == '#' || c == ',' || c.is_whitespace())
        .trim_end_matches("Vol.")
        .trim_end_matches("Book")
        .trim()
        .to_string();
    if name.is_empty() {
        return None;
    }
    Some((name, num.trim_matches('.').to_string()))
}

fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Title used for sorting: lower case, leading English articles dropped.
pub fn sort_title(title: &str) -> String {
    let t = title.trim();
    let lower = t.to_lowercase();
    for art in ["the ", "a ", "an "] {
        if lower.starts_with(art) && lower.len() > art.len() {
            return lower[art.len()..].to_string();
        }
    }
    lower
}

/// "Kalki Krishnamurthy" -> "Krishnamurthy, Kalki".
pub fn sort_name(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().collect();
    match parts.as_slice() {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{}, {}", last, rest.join(" ")),
    }
}

/// True if the text contains Tamil script (U+0B80..U+0BFF).
pub fn has_tamil(s: &str) -> bool {
    s.chars().any(|c| ('\u{0B80}'..='\u{0BFF}').contains(&c))
}

/// Natural order: "track 2" before "track 10".
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let na: String = std::iter::from_fn(|| ai.next_if(|c| c.is_ascii_digit())).collect();
                let nb: String = std::iter::from_fn(|| bi.next_if(|c| c.is_ascii_digit())).collect();
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// Case-insensitive glob with `*` (any run, including separators) and `?`.
/// Paths are compared with forward slashes so `*/Downloads/tmp/*` works on Windows.
pub fn glob_match(pattern: &str, path: &str) -> bool {
    let p: Vec<char> = pattern.replace('\\', "/").to_lowercase().chars().collect();
    let s: Vec<char> = path.replace('\\', "/").to_lowercase().chars().collect();
    let (mut pi, mut si) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(sp) = star {
            pi = sp + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_author_title_series() {
        let g = guess_from_stem("Kalki - Ponniyin Selvan (Ponniyin Selvan 3)");
        assert_eq!(g.title, "Ponniyin Selvan");
        assert_eq!(g.authors, vec!["Kalki"]);
        assert_eq!(g.series.as_deref(), Some("Ponniyin Selvan"));
        assert_eq!(g.series_index.as_deref(), Some("3"));
    }

    #[test]
    fn plain_stem_is_title() {
        let g = guess_from_stem("Moby_Dick");
        assert_eq!(g.title, "Moby Dick");
        assert!(g.authors.is_empty());
    }

    #[test]
    fn natural_sort() {
        let mut v = vec!["Track 10.mp3", "Track 2.mp3", "track 1.mp3"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["track 1.mp3", "Track 2.mp3", "Track 10.mp3"]);
    }

    #[test]
    fn globbing() {
        assert!(glob_match("*/Downloads/tmp/*", r"E:\Users\Downloads\tmp\a.pdf"));
        assert!(!glob_match("*/Downloads/tmp/*", r"E:\Books\a.pdf"));
        assert!(glob_match("*.part", "x/y.PART"));
    }

    #[test]
    fn tamil_and_sorting() {
        assert!(has_tamil("பொன்னியின் செல்வன்"));
        assert!(!has_tamil("Moby Dick"));
        assert_eq!(sort_title("The Hobbit"), "hobbit");
        assert_eq!(sort_name("Kalki Krishnamurthy"), "Krishnamurthy, Kalki");
    }
}
