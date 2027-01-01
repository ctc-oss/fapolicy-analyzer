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

//! The text editor of the rules, config and trust filter pages, replacing
//! `editable_text_view.py` and its `rules_text_view.py` / `config_text_view.py` /
//! `trust_filter_text_view.py` subclasses (GtkSourceViews). Syntax colors follow
//! `styles/fapolicyd.xml`; after Validate, lines with errors get a red wavy
//! underline and lines with warnings an orange one.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use gtk::{glib, TextTag};

use crate::rules::highlight::{self as rules_highlight, Style};
use crate::rules::Severity;
use crate::textdoc::highlight::{self as doc_highlight, Style as DocStyle};
use crate::textdoc::TextDoc;

const ERROR_LINE: &str = "error-line";
const WARNING_LINE: &str = "warning-line";

/// The language of the text, selecting the highlighter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    Rules,
    Doc(TextDoc),
}

/// Highlight spans of one line as (start, end, tag name), in chars.
fn spans(syntax: Syntax, line: &str) -> Vec<(usize, usize, &'static str)> {
    match syntax {
        Syntax::Rules => rules_highlight::highlight_line(line)
            .into_iter()
            .map(|s| (s.start, s.end, tag_name(s.style)))
            .collect(),
        Syntax::Doc(doc) => doc_highlight::highlight_line(doc, line)
            .into_iter()
            .map(|s| (s.start, s.end, doc_tag_name(s.style)))
            .collect(),
    }
}

fn doc_tag_name(style: DocStyle) -> &'static str {
    match style {
        // same look as def:comment in the rules
        DocStyle::Comment => tag_name(Style::Comment),
        DocStyle::Key => "syn-config-key",
        DocStyle::Equals => "syn-config-eq",
    }
}

/// Every syntax tag, for clearing before a re-highlight.
fn syntax_tags() -> impl Iterator<Item = &'static str> {
    Style::ALL
        .into_iter()
        .map(tag_name)
        .chain(DocStyle::ALL.into_iter().map(doc_tag_name))
}

fn tag_name(style: Style) -> &'static str {
    match style {
        Style::Comment => "syn-comment",
        Style::Marker => "syn-marker",
        Style::Separator => "syn-separator",
        Style::Set => "syn-set",
        Style::Allow => "syn-allow",
        Style::Deny => "syn-deny",
        Style::Perm => "syn-perm",
        Style::Permission => "syn-permission",
        Style::Wildcard => "syn-wildcard",
        Style::Attribute => "syn-attribute",
    }
}

fn create_tags(buffer: &gtk::TextBuffer) {
    let table = buffer.tag_table();
    let add = |tag: TextTag| {
        table.add(&tag);
    };
    const BOLD: i32 = 700;
    // colors from resources/sourceview/styles/fapolicyd.xml
    add(TextTag::builder()
        .name(tag_name(Style::Comment))
        .foreground("#BEBEBE")
        .style(pango::Style::Italic)
        .build());
    add(TextTag::builder()
        .name(tag_name(Style::Marker))
        .foreground("#AAAA00")
        .weight(BOLD)
        .style(pango::Style::Italic)
        .build());
    add(TextTag::builder()
        .name(tag_name(Style::Separator))
        .background("#FF0000")
        .weight(BOLD)
        .build());
    add(TextTag::builder()
        .name(tag_name(Style::Set))
        .background("#BEBEBE")
        .foreground("#FFFF00")
        .build());
    add(TextTag::builder()
        .name(tag_name(Style::Allow))
        .foreground("#2E8B57")
        .build());
    add(TextTag::builder()
        .name(tag_name(Style::Deny))
        .foreground("#FF0000")
        .build());
    add(TextTag::builder().name(tag_name(Style::Perm)).build());
    add(TextTag::builder()
        .name(tag_name(Style::Permission))
        .foreground("#6A5ACD")
        .weight(BOLD)
        .build());
    add(TextTag::builder()
        .name(tag_name(Style::Wildcard))
        .foreground("#FF00FF")
        .weight(BOLD)
        .build());
    add(TextTag::builder()
        .name(tag_name(Style::Attribute))
        .foreground("#A52A2A")
        .build());
    // fapolicyd-config:config-key is black and underlined; the color is left to
    // the theme so the key stays readable on dark backgrounds
    add(TextTag::builder()
        .name(doc_tag_name(DocStyle::Key))
        .underline(pango::Underline::Single)
        .build());
    add(TextTag::builder()
        .name(doc_tag_name(DocStyle::Equals))
        .weight(BOLD)
        .build());
    add(TextTag::builder()
        .name(ERROR_LINE)
        .underline(pango::Underline::Error)
        .underline_rgba(&gtk::gdk::RGBA::new(1.0, 0.0, 0.0, 1.0))
        .build());
    add(TextTag::builder()
        .name(WARNING_LINE)
        .underline(pango::Underline::Error)
        .underline_rgba(&gtk::gdk::RGBA::new(0.9, 0.62, 0.0, 1.0))
        .build());
}

/// The editor widget and its buffer. Cheap to clone.
#[derive(Clone)]
pub struct TextEditor {
    syntax: Syntax,
    scrolled: gtk::ScrolledWindow,
    buffer: gtk::TextBuffer,
    /// Set while text is loaded programmatically, so it is not reported as an edit.
    loading: Rc<Cell<bool>>,
    highlight_pending: Rc<Cell<bool>>,
}

impl TextEditor {
    pub fn new(syntax: Syntax) -> TextEditor {
        let buffer = gtk::TextBuffer::new(None);
        create_tags(&buffer);
        let view = gtk::TextView::builder()
            .buffer(&buffer)
            .monospace(true)
            .left_margin(8)
            .top_margin(6)
            .bottom_margin(6)
            .wrap_mode(gtk::WrapMode::None)
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .hexpand(true)
            .build();
        let editor = TextEditor {
            syntax,
            scrolled,
            buffer,
            loading: Rc::default(),
            highlight_pending: Rc::default(),
        };

        let this = editor.clone_weak();
        editor.buffer.connect_changed(move |buffer| {
            // Marks describe the last validated snapshot only. Syntax tags
            // can wait for idle, but stale errors must disappear immediately.
            clear_marks(buffer);
            this.schedule_highlight();
        });
        editor
    }

    /// A handle that does not keep the buffer's own closures alive in a cycle.
    fn clone_weak(&self) -> WeakEditor {
        WeakEditor {
            syntax: self.syntax,
            buffer: self.buffer.downgrade(),
            pending: Rc::downgrade(&self.highlight_pending),
        }
    }

    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.scrolled
    }

    pub fn text(&self) -> String {
        let (start, end) = self.buffer.bounds();
        self.buffer.text(&start, &end, true).to_string()
    }

    /// Replace the text without making it undoable or reporting it as an edit.
    pub fn set_text(&self, text: &str) {
        self.loading.set(true);
        self.buffer.begin_irreversible_action();
        self.buffer.set_text(text);
        self.buffer.end_irreversible_action();
        self.loading.set(false);
        self.buffer.place_cursor(&self.buffer.start_iter());
    }

    /// Called after every user edit (not after `set_text`).
    pub fn connect_edited(&self, handler: impl Fn() + 'static) {
        let loading = Rc::clone(&self.loading);
        self.buffer.connect_changed(move |_| {
            if !loading.get() {
                handler();
            }
        });
    }

    /// Underline lines (0-based) with errors in red and warnings in orange,
    /// replacing earlier marks.
    pub fn mark_lines(&self, lines: impl IntoIterator<Item = (usize, Severity)>) {
        self.clear_marks();
        let marks = strongest_marks(lines);
        if marks.is_empty() {
            return;
        }
        for (number, (offset, line)) in source_lines(&self.text()).enumerate() {
            let tag = match marks.get(&number) {
                Some(Severity::Error) => ERROR_LINE,
                Some(Severity::Warning) => WARNING_LINE,
                _ => continue,
            };
            tag_range(&self.buffer, tag, offset, offset + line.chars().count());
        }
    }

    pub fn clear_marks(&self) {
        clear_marks(&self.buffer);
    }
}

fn clear_marks(buffer: &gtk::TextBuffer) {
    let (start, end) = buffer.bounds();
    buffer.remove_tag_by_name(ERROR_LINE, &start, &end);
    buffer.remove_tag_by_name(WARNING_LINE, &start, &end);
}

fn strongest_marks(
    lines: impl IntoIterator<Item = (usize, Severity)>,
) -> BTreeMap<usize, Severity> {
    let mut marks = BTreeMap::new();
    for (line, severity) in lines {
        if severity != Severity::Info {
            marks
                .entry(line)
                .and_modify(|prior: &mut Severity| *prior = (*prior).min(severity))
                .or_insert(severity);
        }
    }
    marks
}

/// The parser splits on LF and CRLF. GTK also treats a standalone CR and
/// paragraph separator as line breaks. Use absolute Unicode character offsets
/// in the unmodified buffer so syntax and diagnostics agree with the parser.
fn source_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split_inclusive('\n').scan(0, |offset, part| {
        let start = *offset;
        *offset += part.chars().count();
        let line = part
            .strip_suffix("\r\n")
            .or_else(|| part.strip_suffix('\n'))
            .unwrap_or(part);
        Some((start, line))
    })
}

fn tag_range(buffer: &gtk::TextBuffer, tag: &str, from: usize, to: usize) {
    if from < to {
        if let (Ok(from), Ok(to)) = (i32::try_from(from), i32::try_from(to)) {
            buffer.apply_tag_by_name(
                tag,
                &buffer.iter_at_offset(from),
                &buffer.iter_at_offset(to),
            );
        }
    }
}

#[derive(Clone)]
struct WeakEditor {
    syntax: Syntax,
    buffer: glib::WeakRef<gtk::TextBuffer>,
    pending: std::rc::Weak<Cell<bool>>,
}

impl WeakEditor {
    /// Re-highlight once the current burst of edits is over.
    fn schedule_highlight(&self) {
        let Some(pending) = self.pending.upgrade() else {
            return;
        };
        if pending.replace(true) {
            return;
        }
        let this = self.clone();
        glib::idle_add_local_once(move || {
            if let Some(pending) = this.pending.upgrade() {
                pending.set(false);
            }
            if let Some(buffer) = this.buffer.upgrade() {
                highlight(&buffer, this.syntax);
            }
        });
    }
}

/// Re-apply syntax tags to the whole buffer (these files are small).
fn highlight(buffer: &gtk::TextBuffer, syntax: Syntax) {
    let (start, end) = buffer.bounds();
    for tag in syntax_tags() {
        buffer.remove_tag_by_name(tag, &start, &end);
    }
    let text = buffer.text(&start, &end, true);
    for (offset, line) in source_lines(&text) {
        for (from, to, tag) in spans(syntax, line) {
            tag_range(buffer, tag, offset + from, offset + to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_use_parser_lines_and_buffer_character_offsets() {
        let source = "é\t中\r\n\n\r\n#\r\u{2029}x\n z\r";
        assert_eq!(
            source_lines(source).collect::<Vec<_>>(),
            [
                (0, "é\t中"),
                (5, ""),
                (6, ""),
                (8, "#\r\u{2029}x"),
                (13, " z\r")
            ]
        );
        assert_eq!(source_lines("").count(), 0);
        assert_eq!(source_lines("a\n").count(), 1);
    }

    #[test]
    fn warnings_cannot_mask_errors_on_the_same_line() {
        use Severity::*;
        let marks = strongest_marks([
            (0, Info),
            (1, Warning),
            (1, Error),
            (2, Error),
            (2, Warning),
            (3, Warning),
        ]);
        assert_eq!(
            marks,
            BTreeMap::from([(1, Error), (2, Error), (3, Warning)])
        );
    }
}
