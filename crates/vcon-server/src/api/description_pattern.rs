// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! A matcher for the `pattern`s of openapi.json, so a test can hold a
//! pattern to the rule the server applies (the crate has no regex
//! dependency, and one is not added for tests). It reads the part of
//! ECMA-262 those patterns use: `^` and `$` around the whole, literals,
//! `[...]` classes with ranges, `(...|...)` groups, and the quantifiers
//! `?`, `*`, `+`, `{n}` and `{m,n}`. Anything else is None, so a pattern
//! the tests cannot read fails them rather than passing.

/// Whether `text` is one of `pattern`'s strings; None when the pattern is
/// not of the form this reads.
pub(crate) fn matches(pattern: &str, text: &str) -> Option<bool> {
    let inner = pattern.strip_prefix('^')?.strip_suffix('$')?;
    let chars: Vec<char> = inner.chars().collect();
    let (node, used) = alternatives(&chars, 0)?;
    if used != chars.len() {
        return None;
    }
    let text: Vec<char> = text.chars().collect();
    Some(ends(&node, &text, 0).contains(&text.len()))
}

#[derive(Debug)]
enum Node {
    Class(Vec<(char, char)>),
    Any(Vec<Vec<Node>>),
    Repeat(Box<Node>, usize, usize),
}

fn alternatives(p: &[char], mut at: usize) -> Option<(Node, usize)> {
    let mut all = vec![Vec::new()];
    while at < p.len() && p[at] != ')' {
        if p[at] == '|' {
            all.push(Vec::new());
            at += 1;
            continue;
        }
        let (atom, next) = atom(p, at)?;
        let (node, next) = quantified(p, next, atom)?;
        all.last_mut()?.push(node);
        at = next;
    }
    Some((Node::Any(all), at))
}

fn atom(p: &[char], at: usize) -> Option<(Node, usize)> {
    match p[at] {
        '(' => {
            let (inner, end) = alternatives(p, at + 1)?;
            (p.get(end) == Some(&')')).then_some((inner, end + 1))
        }
        '[' => {
            let mut ranges = Vec::new();
            let mut i = at + 1;
            while *p.get(i)? != ']' {
                let low = p[i];
                if p.get(i + 1) == Some(&'-') && p.get(i + 2).is_some_and(|c| *c != ']') {
                    ranges.push((low, p[i + 2]));
                    i += 3;
                } else {
                    ranges.push((low, low));
                    i += 1;
                }
            }
            Some((Node::Class(ranges), i + 1))
        }
        '\\' => {
            let c = *p.get(at + 1)?;
            (!c.is_ascii_alphanumeric()).then_some((Node::Class(vec![(c, c)]), at + 2))
        }
        '.' | '{' | '}' | '?' | '*' | '+' | '^' | '$' | ']' => None,
        c => Some((Node::Class(vec![(c, c)]), at + 1)),
    }
}

fn quantified(p: &[char], at: usize, node: Node) -> Option<(Node, usize)> {
    let (low, high, next) = match p.get(at) {
        Some('?') => (0, 1, at + 1),
        Some('*') => (0, usize::MAX, at + 1),
        Some('+') => (1, usize::MAX, at + 1),
        Some('{') => {
            let close = at + p[at..].iter().position(|c| *c == '}')?;
            let body: String = p[at + 1..close].iter().collect();
            let (low, high) = match body.split_once(',') {
                Some((l, h)) => (l.parse().ok()?, h.parse().ok()?),
                None => {
                    let n = body.parse().ok()?;
                    (n, n)
                }
            };
            (low, high, close + 1)
        }
        _ => return Some((node, at)),
    };
    (low <= high).then_some((Node::Repeat(Box::new(node), low, high), next))
}

/// Every place in `text` where `node` can end when it starts at `from`.
fn ends(node: &Node, text: &[char], from: usize) -> Vec<usize> {
    match node {
        Node::Class(ranges) => match text.get(from) {
            Some(c) if ranges.iter().any(|(l, h)| (l..=h).contains(&c)) => vec![from + 1],
            _ => vec![],
        },
        Node::Any(branches) => {
            let mut out = Vec::new();
            for branch in branches {
                let mut at = vec![from];
                for part in branch {
                    let mut next: Vec<usize> =
                        at.iter().flat_map(|a| ends(part, text, *a)).collect();
                    next.sort_unstable();
                    next.dedup();
                    at = next;
                }
                out.extend(at);
            }
            out.sort_unstable();
            out.dedup();
            out
        }
        Node::Repeat(inner, low, high) => {
            let mut out = Vec::new();
            let mut at = vec![from];
            for count in 0..=*high {
                if count >= *low {
                    out.extend(at.iter().copied());
                }
                if count == *high || at.is_empty() {
                    break;
                }
                let mut next: Vec<usize> = at.iter().flat_map(|a| ends(inner, text, *a)).collect();
                next.sort_unstable();
                next.dedup();
                if next == at {
                    break;
                }
                at = next;
            }
            out.sort_unstable();
            out.dedup();
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn reads_classes_counts_and_literals() {
        assert_eq!(
            matches("^[0-9a-f]{4}$", "0a9f"),
            Some(true),
            "four hex digits"
        );
        assert_eq!(matches("^[0-9a-f]{4}$", "0a9"), Some(false), "three");
        assert_eq!(
            matches("^[0-9a-f]{4}$", "0a9F"),
            Some(false),
            "upper case is another class"
        );
        assert_eq!(
            matches("^\"[a-z]{2}\"$", "\"ab\""),
            Some(true),
            "literal quotes"
        );
        assert_eq!(
            matches("^[A-Za-z0-9_-]{2}$", "_-"),
            Some(true),
            "a dash at the end of a class"
        );
    }

    #[test]
    fn reads_groups_alternatives_and_ranges_of_counts() {
        let p = "^(0|[1-9][0-9]{0,2})[ymd]$";
        for (text, want) in [
            ("0d", true),
            ("7y", true),
            ("999m", true),
            ("1000m", false),
            ("07y", false),
            ("d", false),
        ] {
            assert_eq!(matches(p, text), Some(want), "{text}");
        }
        assert_eq!(
            matches("^a?b+c*$", "bbc"),
            Some(true),
            "the short quantifiers"
        );
        assert_eq!(matches("^a?b+c*$", "ac"), Some(false), "b+ needs one");
    }

    #[test]
    fn a_pattern_of_another_form_is_not_read() {
        for p in ["[a-z]", "^a.b$", "^\\d$", "^[a-z$", "^a{2,1}$", "^(a$"] {
            assert_eq!(matches(p, "a"), None, "{p}");
        }
    }
}
