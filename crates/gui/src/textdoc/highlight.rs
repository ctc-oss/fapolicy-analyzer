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

//! Syntax highlighting for the config and trust filter editors, replacing
//! `fapolicyd-config.lang` and `fapolicyd-filter.lang`. Spans are char offsets
//! within one line.

use super::TextDoc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Style {
    Comment,
    /// A known fapolicyd.conf key followed by `=`
    Key,
    /// `=`
    Equals,
}

impl Style {
    pub const ALL: [Style; 3] = [Style::Comment, Style::Key, Style::Equals];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub style: Style,
}

/// Keywords of the `config-key` context in fapolicyd-config.lang.
const CONFIG_KEYS: [&str; 21] = [
    "permissive",
    "nice_val",
    "q_size",
    "decision_threads",
    "uid",
    "gid",
    "do_stat_report",
    "detailed_report",
    "db_max_size",
    "subj_cache_size",
    "obj_cache_size",
    "watch_fs",
    "ignore_mounts",
    "trust",
    "integrity",
    "syslog_format",
    "rpm_sha256_only",
    "allow_filesystem_mark",
    "report_interval",
    "reset_strategy",
    "timing_collection",
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `def:shell-like-comment`: `#` at line start or after whitespace.
fn comment_start(chars: &[char]) -> Option<usize> {
    (0..chars.len()).find(|&i| chars[i] == '#' && (i == 0 || chars[i - 1].is_whitespace()))
}

pub fn highlight_line(doc: TextDoc, line: &str) -> Vec<Span> {
    let chars: Vec<char> = line.chars().collect();
    let comment = comment_start(&chars);
    let code_end = comment.unwrap_or(chars.len());
    let mut spans = Vec::new();

    if doc == TextDoc::Config {
        let mut i = 0;
        while i < code_end {
            let c = chars[i];
            if c == '=' {
                spans.push(Span {
                    start: i,
                    end: i + 1,
                    style: Style::Equals,
                });
                i += 1;
            } else if is_word(c) && (i == 0 || !is_word(chars[i - 1])) {
                let end = (i..code_end)
                    .find(|&j| !is_word(chars[j]))
                    .unwrap_or(code_end);
                let word: String = chars[i..end].iter().collect();
                let next = (end..code_end).find(|&j| !chars[j].is_whitespace());
                let before_equals = next.is_some_and(|j| chars[j] == '=');
                if before_equals && CONFIG_KEYS.contains(&word.as_str()) {
                    spans.push(Span {
                        start: i,
                        end,
                        style: Style::Key,
                    });
                }
                i = end;
            } else {
                i += 1;
            }
        }
    }

    if let Some(start) = comment {
        spans.push(Span {
            start,
            end: chars.len(),
            style: Style::Comment,
        });
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled(doc: TextDoc, line: &str) -> Vec<(String, Style)> {
        let chars: Vec<char> = line.chars().collect();
        highlight_line(doc, line)
            .into_iter()
            .map(|s| (chars[s.start..s.end].iter().collect(), s.style))
            .collect()
    }

    #[test]
    fn config_keys_equals_comments() {
        assert_eq!(
            styled(TextDoc::Config, "permissive = 0 # off"),
            vec![
                ("permissive".into(), Style::Key),
                ("=".into(), Style::Equals),
                ("# off".into(), Style::Comment),
            ]
        );
        for key in [
            "decision_threads",
            "ignore_mounts",
            "report_interval",
            "reset_strategy",
            "timing_collection",
        ] {
            assert_eq!(
                styled(TextDoc::Config, &format!("{key} = "))[0],
                (key.into(), Style::Key)
            );
        }
        // unknown keys, and known words not used as keys, are plain
        assert_eq!(
            styled(TextDoc::Config, "bogus=trust"),
            vec![("=".into(), Style::Equals)]
        );
        assert_eq!(
            styled(TextDoc::Config, "# trust = 1"),
            vec![("# trust = 1".into(), Style::Comment)]
        );
    }

    #[test]
    fn filter_has_only_comments() {
        assert_eq!(
            styled(TextDoc::Filter, "  - /usr/share # x=1"),
            vec![("# x=1".into(), Style::Comment)]
        );
        assert!(styled(TextDoc::Filter, "/usr/lib#notacomment").is_empty());
    }
}
