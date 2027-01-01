// Copyright Concurrent Technologies Corporation 2026
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Syntax highlighting for the rules editor, replacing GtkSourceView and
//! `resources/sourceview/language-specs/fapolicyd-rules.lang` (GtkSourceView 5 is
//! not available on EL9). Spans are char offsets within one line.

use super::RuleItem;

/// Highlight classes; colors live in the editor (from `styles/fapolicyd.xml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Style {
    Comment,
    Marker,
    Separator,
    Set,
    Allow,
    Deny,
    /// `perm` in `perm=open`
    Perm,
    /// `open` / `execute` in `perm=...`
    Permission,
    Wildcard,
    /// subject and object attribute names (`exe`, `path`, `trust`, ...)
    Attribute,
}

impl Style {
    pub const ALL: [Style; 10] = [
        Style::Comment,
        Style::Marker,
        Style::Separator,
        Style::Set,
        Style::Allow,
        Style::Deny,
        Style::Perm,
        Style::Permission,
        Style::Wildcard,
        Style::Attribute,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub style: Style,
}

fn keyword_style(word: &str) -> Option<Style> {
    Some(match word {
        "allow" | "allow_log" | "allow_audit" | "allow_syslog" => Style::Allow,
        "deny" | "deny_log" | "deny_audit" | "deny_syslog" => Style::Deny,
        "all" | "any" => Style::Wildcard,
        "comm" | "exe" | "uid" | "device" | "dir" | "ftype" | "path" | "trust" => Style::Attribute,
        _ => return None,
    })
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Highlight spans for one line of rules text.
pub fn highlight_line(line: &str) -> Vec<Span> {
    let chars: Vec<char> = line.chars().collect();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let at_word_start = i == 0 || !is_word(chars[i - 1]);
        match c {
            // shell-like comment: '#' at line start or after whitespace, to end of line
            '#' if i == 0 || chars[i - 1].is_whitespace() => {
                spans.push(Span {
                    start: i,
                    end: chars.len(),
                    style: Style::Comment,
                });
                break;
            }
            '[' => {
                let end = chars[i..]
                    .iter()
                    .position(|&c| c == ']')
                    .map_or(chars.len(), |p| i + p + 1);
                spans.push(Span {
                    start: i,
                    end,
                    style: Style::Marker,
                });
                i = end;
            }
            ':' => {
                spans.push(Span {
                    start: i,
                    end: i + 1,
                    style: Style::Separator,
                });
                i += 1;
            }
            '%' if i + 1 < chars.len() && chars[i + 1].is_ascii_alphabetic() => {
                let end = (i + 1..chars.len())
                    .find(|&j| !is_word(chars[j]))
                    .unwrap_or(chars.len());
                spans.push(Span {
                    start: i,
                    end,
                    style: Style::Set,
                });
                i = end;
            }
            c if is_word(c) && at_word_start => {
                let end = (i..chars.len())
                    .find(|&j| !is_word(chars[j]))
                    .unwrap_or(chars.len());
                let word: String = chars[i..end].iter().collect();
                if word == "perm" && chars.get(end) == Some(&'=') {
                    spans.push(Span {
                        start: i,
                        end,
                        style: Style::Perm,
                    });
                    let value_end = (end + 1..chars.len())
                        .find(|&j| !is_word(chars[j]))
                        .unwrap_or(chars.len());
                    let value: String = chars[end + 1..value_end].iter().collect();
                    if value == "open" || value == "execute" {
                        spans.push(Span {
                            start: end + 1,
                            end: value_end,
                            style: Style::Permission,
                        });
                    }
                    i = value_end;
                } else {
                    if let Some(style) = keyword_style(&word) {
                        spans.push(Span {
                            start: i,
                            end,
                            style,
                        });
                    }
                    i = end;
                }
            }
            _ => i += 1,
        }
    }
    spans
}

/// Lines (0-based) holding each rule's text, located by walking the editor text
/// file by file in rule order. Rules whose text cannot be found are skipped.
pub fn rule_lines(text: &str, rules: &[RuleItem]) -> Vec<(usize, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    let mut origin: Option<&str> = None;
    let mut next_rule = 0;
    for (number, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(name) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            origin = Some(name);
            continue;
        }
        let Some(rule) = rules.get(next_rule) else {
            break;
        };
        if Some(rule.origin.as_str()) == origin && trimmed == rule.text.trim() {
            found.push((rule.id, number));
            next_rule += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Parsed;

    fn styled(line: &str) -> Vec<(String, Style)> {
        let chars: Vec<char> = line.chars().collect();
        highlight_line(line)
            .into_iter()
            .map(|s| (chars[s.start..s.end].iter().collect(), s.style))
            .collect()
    }

    #[test]
    fn rule_line() {
        assert_eq!(
            styled("allow_audit perm=open exe=/usr/bin/ls : path=/tmp trust=1"),
            vec![
                ("allow_audit".into(), Style::Allow),
                ("perm".into(), Style::Perm),
                ("open".into(), Style::Permission),
                ("exe".into(), Style::Attribute),
                (":".into(), Style::Separator),
                ("path".into(), Style::Attribute),
                ("trust".into(), Style::Attribute),
            ]
        );
    }

    #[test]
    fn markers_sets_comments_wildcards() {
        assert_eq!(
            styled("[10-languages.rules]"),
            vec![("[10-languages.rules]".into(), Style::Marker)]
        );
        assert_eq!(
            styled("deny perm=any all : %languages # no"),
            vec![
                ("deny".into(), Style::Deny),
                ("perm".into(), Style::Perm),
                ("all".into(), Style::Wildcard),
                (":".into(), Style::Separator),
                ("%languages".into(), Style::Set),
                ("# no".into(), Style::Comment),
            ]
        );
        // keywords only as whole words; '#' inside a token is not a comment
        assert!(styled("path=/opt/allowed#x")
            .iter()
            .all(|(t, _)| t != "allow"));
    }

    #[test]
    fn non_ascii_offsets_are_chars() {
        let spans = highlight_line("# é : deny");
        assert_eq!(
            spans,
            vec![Span {
                start: 0,
                end: 10,
                style: Style::Comment
            }]
        );
    }

    #[test]
    fn locates_rule_lines_per_file() {
        let text = "[a.rules]\n# comment\nallow perm=open all : all\n\n[b.rules]\nallow perm=open all : all\nallow bogus";
        let parsed = Parsed::from_text(text).expect("parse");
        let lines = rule_lines(text, &parsed.rules);
        // the identical rule text in b.rules maps to its own line, not a.rules'
        assert_eq!(lines, vec![(1, 2), (2, 5), (3, 6)]);
    }
}
