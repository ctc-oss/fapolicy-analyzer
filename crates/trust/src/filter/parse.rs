/*
 * Copyright Concurrent Technologies Corporation 2024
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::collections::HashMap;
use std::default::Default;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::filter::parse::Dec::*;
use crate::filter::{Diagnostic, Line};

/// Errors that can occur in this module
#[derive(Error, Debug)]
pub enum Error {
    #[error("Malformed: {0}")]
    MalformedDec(String),

    #[error("Malformed: root element is not absolute")]
    NonAbsRootElement,

    #[error("Malformed: too many starting indents")]
    TooManyStartIndents,
}

type LineNum = usize;

/// Represents a filter decision about whether a path should be
/// included or excluded from the trust database
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum Dec {
    /// The default decision made due to lack of explicit config
    #[default]
    Default,
    /// Exclude, contains the source line number
    Exc(LineNum),
    /// Include, contains the source line number
    Inc(LineNum),
}

impl Dec {
    fn with_line_num(self, ln: LineNum) -> Self {
        match self {
            Default | Exc(_) => Exc(ln),
            Inc(_) => Inc(ln),
        }
    }

    fn is_explicit(&self) -> bool {
        matches!(self, Inc(_) | Exc(_))
    }
}

/// Makes filter policy decisions against a path
/// Built from a parse of a filter conf
#[derive(Debug, Default)]
pub struct Decider(Node);
impl Decider {
    pub fn check(&self, p: &str) -> bool {
        matches!(self.0.check(p), Inc(_))
    }

    pub fn dec(&self, p: &str) -> Dec {
        self.0.check(p)
    }

    pub fn add<P: AsRef<Path>>(&mut self, k: P, d: Dec) {
        self.0.add(k, d);
    }
}

enum Wild {
    // exactly once
    Single,
    // 1 or more
    Glob,
}

// A trie structure that maps filter path chars to nodes
// The end of word is marked by a decision being present
#[derive(Debug, Default)]
struct Node {
    children: HashMap<char, Node>,
    decision: Option<Dec>,
}

impl Node {
    pub fn add<P: AsRef<Path>>(&mut self, path: P, d: Dec) {
        assert!(d.is_explicit());
        let mut node = self;
        for c in path.as_ref().display().to_string().chars() {
            node = node.children.entry(c).or_default();
        }
        node.decision = Some(d);
    }

    /// Check a path against the filter
    pub fn check<P: AsRef<Path>>(&self, path: P) -> Dec {
        self.find(path.as_ref().display().to_string().as_ref(), 0, None)
            .unwrap_or(Default)
    }

    // recurse the trie with wildcard support
    fn find(&self, path: &str, idx: usize, wild: Option<Wild>) -> Option<Dec> {
        if idx == path.len() {
            return self.decision;
        }
        let c = path.chars().nth(idx).unwrap();

        // try to find a node matching the char
        if let Some(node) = self.children.get(&c) {
            if let Some(d) = node.find(path, idx + 1, None) {
                return Some(d);
            }
        }
        // if no match check for a single wildcard char
        else if let Some(wc) = self.children.get(&'?') {
            if let Some(d) = wc.find(path, idx + 1, Some(Wild::Single)) {
                return Some(d);
            }
        }
        // or a glob: leaves provide the decision, a node needs traversed
        else if let Some(star_node) = self.children.get(&'*') {
            return match star_node.decision {
                None => star_node
                    .find(path, idx, Some(Wild::Glob))
                    .or_else(|| self.find(path, idx + 1, wild)),
                leaf_decision => leaf_decision,
            };
        }

        // a match while wild defers decision to the parent
        match wild {
            Some(_) => None,
            None => self.decision,
        }
    }
}

// filter_load_file numbers root rules at level one and reserves slot zero
// for its synthetic root. Indentation uses spaces, never tab stops.
const MAX_FILTER_DEPTH: usize = 64;

struct Rule<'a> {
    level: usize,
    path: &'a str,
    decision: Dec,
}

fn parse_entry(line: &str, last_level: usize) -> Result<Option<Rule<'_>>, Error> {
    use Error::MalformedDec;

    if line.contains('\0') {
        return Err(MalformedDec("Embedded NUL in filter".into()));
    }
    let body = line.trim_start_matches(' ');
    if body.is_empty() || body.starts_with('#') {
        return Ok(None);
    }
    let level = line.len() - body.len() + 1;
    let decision = match body.as_bytes()[0] {
        b'+' => Inc(0),
        b'-' => Exc(0),
        b'\t' => return Err(MalformedDec("Indent filter rules with spaces".into())),
        _ => return Err(MalformedDec("Expected '+' or '-' before a path".into())),
    };
    let Some(rest) = body[1..].strip_prefix([' ', '\t']) else {
        return Err(MalformedDec(
            "Separate the marker and path with a space or tab".into(),
        ));
    };
    let path = rest.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\x0b');
    if path.is_empty() {
        return Err(MalformedDec("Missing filter path".into()));
    }
    if path.split('/').any(|part| part == "..") {
        return Err(MalformedDec(
            "Parent directory traversal ('..') in filter path".into(),
        ));
    }
    if level >= MAX_FILTER_DEPTH {
        return Err(MalformedDec(format!(
            "Filter nesting must be below level {MAX_FILTER_DEPTH}"
        )));
    }
    if level > last_level + 1 {
        return Err(if last_level == 0 {
            Error::TooManyStartIndents
        } else {
            MalformedDec("Indentation skips a parent level".into())
        });
    }
    Ok(Some(Rule {
        level,
        path,
        decision,
    }))
}

/// Parse a Decider from the conf lines.
pub fn decider(lines: &[&str]) -> Result<Decider, Error> {
    let mut decider = Decider::default();
    let mut stack: Vec<PathBuf> = Vec::new();
    for (ln, line) in lines.iter().enumerate() {
        if let Some(rule) = parse_entry(line, stack.len())? {
            stack.truncate(rule.level - 1);
            let mut path = stack.last().cloned().unwrap_or_default();
            path.push(rule.path);
            decider.add(&path, rule.decision.with_line_num(ln));
            stack.push(path);
        }
    }
    Ok(decider)
}

/// Keep the public line parser in sync with the editor and the decider.
pub fn lines(input: Vec<String>) -> Vec<Line> {
    parse_lines(input.iter().map(String::as_str)).0
}

pub(super) fn parse_lines<'a>(
    input: impl Iterator<Item = &'a str>,
) -> (Vec<Line>, Vec<Diagnostic>) {
    let mut lines = Vec::new();
    let mut notes = Vec::new();
    let mut previous = None;
    let mut level = 0;
    for (index, raw) in input.enumerate() {
        let line = match parse_entry(raw, level) {
            Ok(None) if raw.trim_start_matches(' ').is_empty() => Line::BlankLine,
            Ok(None) => Line::Comment(raw.into()),
            Err(e) => {
                notes.push(Diagnostic {
                    warning: false,
                    message: format!("Line {}: {e}", index + 1),
                });
                Line::Invalid(raw.into())
            }
            Ok(Some(rule)) => {
                if rule.level > level {
                    // Only the first child triggers a warning for its parent.
                    // A comment or blank line between them has no effect.
                    if let Some(index) = previous {
                        let msg = "A parent rule without a trailing '/' has no directory fallback";
                        match &mut lines[index] {
                            Line::Valid(text) => {
                                lines[index] =
                                    Line::ValidWithWarning(std::mem::take(text), msg.into());
                            }
                            Line::ValidWithWarning(_, warning) => {
                                warning.push_str(". ");
                                warning.push_str(msg);
                            }
                            _ => {}
                        }
                    }
                }
                previous = (!rule.path.ends_with('/')).then_some(lines.len());
                level = rule.level;
                if level == 1 && !rule.path.starts_with('/') {
                    Line::ValidWithWarning(raw.into(), "Top-level filter path is relative".into())
                } else {
                    Line::Valid(raw.into())
                }
            }
        };
        lines.push(line);
    }
    // Only a complete tree can supply meaningful parent warnings.
    if notes.is_empty() {
        if level == 0 {
            notes.push(Diagnostic {
                warning: false,
                message: "At least one filter rule is required for deployment".into(),
            });
        }
        for (index, line) in lines.iter().enumerate() {
            if let Line::ValidWithWarning(_, warning) = line {
                notes.push(Diagnostic {
                    warning: true,
                    message: format!("Line {}: {warning}", index + 1),
                });
            }
        }
    }
    (lines, notes)
}

#[cfg(test)]
mod tests {
    use std::default::Default;

    use assert_matches::assert_matches;

    use fapolicy_util::trimto::TrimTo;

    use crate::filter::parse::Dec::*;
    use crate::filter::parse::{decider, Decider, Error};

    // the first few tests are modeled after example config from the fapolicyd documentation

    #[test]
    fn simple_allow_list1() {
        let al = r#"
        |- /usr/bin/some_binary1
        |- /usr/bin/some_binary2
        |+ /"#
            .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert!(d.check("/"));
        assert!(!d.check("/usr/bin/some_binary1"));
        assert!(!d.check("/usr/bin/some_binary2"));
    }

    #[test]
    fn simple_allow_list2() {
        let al = r#"
        |+ /
        | + usr/bin/
        |  - some_binary1
        |  - some_binary2"#
            .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert!(d.check("/"));
        assert!(!d.check("/usr/bin/some_binary1"));
        assert!(!d.check("/usr/bin/some_binary2"));
    }

    // this one has embedded comments
    #[test]
    fn default_filter_file_for_fedora() {
        let al = r#"
        |+ /
        | - usr/include/
        | - usr/share/
        |  # Python byte code
        |  + *.py?
        |  # Python text files
        |  + *.py
        |  # Some apps have a private libexec
        |  + */libexec/*
        |  # Ruby
        |  + *.rb
        |  # Perl
        |  + *.pl
        |  # System tap
        |  + *.stp
        |  # Javascript
        |  + *.js
        |  # Java archive
        |  + *.jar
        |  # M4
        |  + *.m4
        |  # PHP
        |  + *.php
        |  # Perl Modules
        |  + *.pm
        |  # Lua
        |  + *.lua
        |  # Java
        |  + *.class
        |  # Typescript
        |  + *.ts
        |  # Typescript JSX
        |  + *.tsx
        |  # Lisp
        |  + *.el
        |  # Compiled Lisp
        |  + *.elc
        | - usr/src/kernel*/
        |  + */scripts/*
        |  + */tools/objtool/*

        |"#
        .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert!(d.check("/bin/foo"));
        assert!(!d.check("/usr/share/x.txt"));
        assert!(!d.check("/usr/include/x.h"));
        assert!(d.check("/usr/share/python/my.py"));
        assert!(d.check("/usr/share/python/my.pyc"));
        assert!(!d.check("/usr/share/python/my.foo"));
        assert!(d.check("/usr/share/myapp/libexec/anything"));
        assert!(!d.check("/usr/share/myapp2/not-libexec/anything"));
        assert!(!d.check("/usr/src/kernel/foo"));
        assert!(!d.check("/usr/src/kernel-6.5/foo"));
        assert!(d.check("/usr/src/kernels/5.13.16/scripts/foo"));
        assert!(d.check("/usr/src/kernels/5.13.16/tools/objtool/foo"));
    }

    // the remainder of the tests exercise other corners of the decision api

    #[test]
    fn meta_source_line_numbers() {
        let al = r#"
        |- /usr/bin/some_binary1
        |- /usr/bin/some_binary2
        |+ /
        | - foo
        | - bar/baz"#
            .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert_matches!(d.dec("/"), Inc(3));
        assert_matches!(d.dec("/usr/bin/some_binary1"), Exc(1));
        assert_matches!(d.dec("/usr/bin/some_binary2"), Exc(2));
        assert_matches!(d.dec("/foo"), Exc(4));
        assert_matches!(d.dec("/bar/baz"), Exc(5));
    }

    #[test]
    fn too_many_indents() {
        assert_matches!(decider(&[" + foo"]), Err(Error::TooManyStartIndents));
    }

    #[test]
    fn relative_root_is_advisory() {
        assert!(decider(&["+ x"]).is_ok());
        assert!(decider(&["+ /", " - foo", "+ bar"]).is_ok());
    }

    #[test]
    fn indentation_basic() -> Result<(), Error> {
        let d = decider(&["+ /", " - b", "  + baz"])?;
        assert!(d.check("/a"));
        assert!(!d.check("/b"));
        assert!(d.check("/b/baz"));
        assert!(!d.check("/b/bar"));
        Ok(())
    }

    #[test]
    fn indentation_mix() -> Result<(), Error> {
        assert!(decider(&["+ /", "  - foo/bar", "   + baz"]).is_err());
        let d = decider(&["+ /", " - foo/bar", "  + baz"])?;
        assert!(d.check("/"));
        assert!(d.check("/foo"));
        assert!(!d.check("/foo/bar"));
        assert!(!d.check("/foo/bar/biz"));
        assert!(d.check("/foo/bar/baz"));
        Ok(())
    }

    #[test]
    fn indentation_nested() -> Result<(), Error> {
        let d = decider(&["+ /", "- /foo/bar", "+ /foo/bar/baz"])?;
        assert!(d.check("/"));
        assert!(d.check("/foo"));
        assert!(!d.check("/foo/bar"));
        assert!(!d.check("/foo/bar/biz"));
        assert!(d.check("/foo/bar/baz"));
        Ok(())
    }

    #[test]
    fn basic() -> Result<(), Error> {
        let d = decider(&["+ /", "- /foo"])?;
        assert!(d.check("/"));
        assert!(!d.check("/foo"));
        Ok(())
    }

    #[test]
    fn wildcard_single() -> Result<(), Error> {
        let d = decider(&["+ /", " - b?"])?;
        assert!(d.check("/a"));
        assert!(d.check("/b"));
        assert!(!d.check("/bb"));
        assert!(!d.check("/bc"));
        assert!(d.check("/bcd"));
        Ok(())
    }

    #[test]
    fn wildcard_glob() -> Result<(), Error> {
        let d = decider(&["+ /", " - b", " - b*"])?;
        assert!(d.check("/a"));
        assert!(!d.check("/b"));
        assert!(!d.check("/bb"));
        assert!(!d.check("/bc"));
        assert!(!d.check("/bcd"));
        Ok(())
    }

    #[test]
    fn parse_basic() -> Result<(), Error> {
        let d = decider(&["+ /"])?;
        assert!(d.check("/"));
        assert!(d.check("/foo"));

        let d = decider(&["+ /foo"])?;
        assert!(!d.check("/"));
        assert!(d.check("/foo"));
        Ok(())
    }

    #[test]
    fn parse_unnesting() {
        let al = r#"
        |+ /
        | - usr/foo
        |  + *.py
        | - usr/bar
        |  + *.py
        | "#
        .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert!(!d.check("/usr/foo/x"));
        assert!(d.check("/usr/foo/x.py"));
        assert!(!d.check("/usr/bar/x"));
        assert!(d.check("/usr/foo/x.py"));
    }

    // an empty decider should deny everything
    #[test]
    fn no_rules() {
        let d = Decider::default();
        assert!(!d.check("/"));
        assert!(!d.check("/foo"));
    }

    #[test]
    fn simple_allow_list_wc1() {
        let al = r#"
        |- /usr/bin/some_binary?
        |+ /"#
            .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert!(d.check("/"));
        assert!(!d.check("/usr/bin/some_binary1"));
        assert!(!d.check("/usr/bin/some_binary2"));
    }

    #[test]
    fn simple_allow_list_wc2() {
        let al = r#"
        |+ /
        | - usr/bin/some_binary*"#
            .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert!(d.check("/"));
        assert!(!d.check("/usr/bin/some_binary1"));
        assert!(!d.check("/usr/bin/some_binary2"));
    }

    #[test]
    fn simple_allow_list_wc3() {
        let al = r#"
        |+ /
        | - usr/share
        |  + *.py
        |  + *.pl"#
            .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert!(d.check("/usr/bin/ls"));
        assert!(!d.check("/usr/share/something"));
        assert!(d.check("/usr/share/abcd.py"));
    }

    #[test]
    fn simple_allow_list_wc4() {
        let al = r#"
        |+ /
        | - usr/share
        |  + *.py"#
            .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert!(!d.check("/usr/share/abc"));
        // assert!(!d.check("/usr/share/abc.py"));
    }

    #[test]
    fn simple_allow_list_wc5() {
        let al = r#"
        |+ /
        | - usr/share
        |  + *.py"#
            .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert!(!d.check("/usr/share/abc"));
        assert!(!d.check("/usr/share/abc.pl"));
        assert!(d.check("/usr/share/abc.py"));
    }

    #[test]
    fn from_nested_back_to_0() {
        let al = r#"
        |+ /
        | - usr/share/
        |  + abc/def/
        |   + *.py
        |- /tmp/x
        |- /tmp/y
        |- /z"#
            .trim_to('|');

        let d = decider(&al.split('\n').collect::<Vec<&str>>()).unwrap();
        assert!(!d.check("/usr/share/xyz"));
        assert!(d.check("/usr/share/abc/def/foo.py"));
        assert!(!d.check("/tmp/x"));
        assert!(!d.check("/tmp/y"));
        assert!(!d.check("/z"));
    }
}
