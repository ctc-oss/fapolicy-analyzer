/*
 * Copyright Concurrent Technologies Corporation 2024
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
use std::fmt::{Display, Formatter};
use std::slice::Iter;

#[derive(Clone, Debug)]
pub enum Line {
    Valid(String),
    ValidWithWarning(String, String),
    Invalid(String),
    Malformed(String),
    Duplicate(String),
    Comment(String),
    BlankLine,
}

#[derive(Clone, Debug)]
pub struct DB {
    lines: Vec<Line>,
    text: String,
    diagnostics: Vec<Diagnostic>,
}

impl Default for DB {
    fn default() -> Self {
        Self::from_text(String::new())
    }
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub warning: bool,
    pub message: String,
}

impl DB {
    pub(super) fn from_text(text: String) -> Self {
        let (lines, diagnostics) = super::parse::parse_lines(text.lines());
        Self {
            lines,
            text,
            diagnostics,
        }
    }

    /// Original text, including invalid lines, comments and line endings.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn first_error(&self) -> Option<String> {
        self.diagnostics
            .iter()
            .find(|d| !d.warning)
            .map(|d| d.message.clone())
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn iter(&self) -> Iter<'_, Line> {
        self.lines.iter()
    }

    pub fn is_valid(&self) -> bool {
        self.first_error().is_none()
    }
}

impl From<Vec<Line>> for DB {
    fn from(lines: Vec<Line>) -> Self {
        // Hand-built lines have no original delimiters. Validate their contents
        // too, so callers cannot label arbitrary text as a valid filter.
        let mut text = String::new();
        for line in &lines {
            text.push_str(&line.to_string());
            text.push('\n');
        }
        let mut db = Self::from_text(text);
        for (index, line) in lines.iter().enumerate() {
            if matches!(
                line,
                Line::Invalid(_) | Line::Malformed(_) | Line::Duplicate(_)
            ) && db.is_valid()
            {
                db.diagnostics.push(Diagnostic {
                    warning: false,
                    message: format!("Line {}: Invalid filter entry", index + 1),
                });
                break;
            }
        }
        db
    }
}

impl Display for Line {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        use Line::*;

        match self {
            Valid(tok) | ValidWithWarning(tok, _) => f.write_fmt(format_args!("{tok}")),
            Invalid(tok) => f.write_fmt(format_args!("{tok}")),
            Malformed(txt) => f.write_str(txt),
            Duplicate(tok) => f.write_fmt(format_args!("{tok}")),
            Comment(txt) => f.write_str(txt),
            BlankLine => f.write_str(""),
        }
    }
}
