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

//! HTML turned into a flat run of styled text, images and anchors that a
//! GtkTextView can show. Block elements become line breaks, lists get bullets or
//! numbers and an indent, whitespace collapses outside `<pre>`. GTK-free.

use super::html::{tokenize, Token};

/// Character style of a run of text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Style {
    /// 1..=6 inside `<h1>`..`<h6>`, else 0.
    pub heading: u8,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub pre: bool,
    pub quote: bool,
    /// List nesting depth.
    pub indent: u8,
    /// Index into [`Document::links`].
    pub link: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String, Style),
    /// An image; `src` as written in the document.
    Image {
        src: String,
        alt: String,
    },
    /// A link target (`id` / `name`).
    Anchor(String),
    /// `<hr>`
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    /// Anchor at the heading (its `id`, or a generated one).
    pub anchor: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub title: Option<String>,
    pub pieces: Vec<Piece>,
    pub headings: Vec<Heading>,
    /// `href` of each link, as written.
    pub links: Vec<String>,
}

impl Document {
    /// All text, for tests and searching.
    pub fn plain_text(&self) -> String {
        self.pieces
            .iter()
            .filter_map(|p| match p {
                Piece::Text(t, _) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }
}

struct List {
    ordered: bool,
    next: u32,
}

#[derive(Default)]
struct Builder {
    doc: Document,
    style: Style,
    bold: u32,
    italic: u32,
    code: u32,
    pre: u32,
    quote: u32,
    links: Vec<Option<usize>>,
    lists: Vec<List>,
    /// Inside `<head>`, `<title>`, `<script>` or `<style>`.
    hidden: u32,
    in_title: bool,
    title: String,
    /// Newlines owed before the next content.
    pending_breaks: usize,
    at_line_start: bool,
    /// The last emitted character was a (collapsed) space.
    last_space: bool,
    heading: Option<(u8, String, String)>,
    /// Cells emitted in the current table row.
    cells: u32,
}

impl Builder {
    fn refresh_style(&mut self) {
        self.style = Style {
            heading: self.heading.as_ref().map_or(0, |h| h.0),
            bold: self.bold > 0,
            italic: self.italic > 0,
            code: self.code > 0,
            pre: self.pre > 0,
            quote: self.quote > 0,
            indent: u8::try_from(self.lists.len()).unwrap_or(u8::MAX),
            link: self.links.last().copied().flatten(),
        };
    }

    /// Ask for at least `n` line breaks before the next content.
    fn block(&mut self, n: usize) {
        self.pending_breaks = self.pending_breaks.max(n);
    }

    fn flush_breaks(&mut self) {
        if self.pending_breaks > 0 {
            // a collapsed space before a line break is not content
            if let Some(Piece::Text(last, _)) = self.doc.pieces.last_mut() {
                let trimmed = last.trim_end_matches(' ').len();
                last.truncate(trimmed);
            }
            if !self.doc.pieces.is_empty() {
                self.doc.pieces.push(Piece::Text(
                    "\n".repeat(self.pending_breaks),
                    Style::default(),
                ));
            }
            self.pending_breaks = 0;
            self.at_line_start = true;
            self.last_space = false;
        }
    }

    fn emit(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.flush_breaks();
        if let Some((_, _, heading_text)) = self.heading.as_mut() {
            heading_text.push_str(text);
        }
        match self.doc.pieces.last_mut() {
            Some(Piece::Text(last, style)) if *style == self.style => last.push_str(text),
            _ => self
                .doc
                .pieces
                .push(Piece::Text(text.to_string(), self.style.clone())),
        }
        self.at_line_start = text.ends_with('\n');
        self.last_space = text.ends_with(' ');
    }

    fn text(&mut self, text: &str) {
        if self.hidden > 0 {
            if self.in_title {
                self.title.push_str(text);
            }
            return;
        }
        if self.pre > 0 {
            self.emit(text);
            return;
        }
        let mut collapsed = String::with_capacity(text.len());
        let mut space = false;
        for c in text.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                space = true;
            } else {
                if space {
                    collapsed.push(' ');
                }
                space = false;
                collapsed.push(c);
            }
        }
        if space {
            collapsed.push(' ');
        }
        let leading_space_allowed = !(self.at_line_start
            || self.last_space
            || self.pending_breaks > 0
            || self.doc.pieces.is_empty());
        let collapsed = if leading_space_allowed {
            collapsed.as_str()
        } else {
            collapsed.trim_start()
        };
        self.emit(collapsed);
    }

    fn anchor(&mut self, id: &str) {
        self.doc.pieces.push(Piece::Anchor(id.to_string()));
    }

    fn start(&mut self, token: &Token) {
        let Token::Start { name, .. } = token else {
            return;
        };
        if let Some(id) = token.attr("id").or_else(|| token.attr("name")) {
            if !name.starts_with('h') || name.len() != 2 {
                self.anchor(id);
            }
        }
        match name.as_str() {
            "head" | "script" | "style" => self.hidden += 1,
            "title" => {
                self.hidden += 1;
                self.in_title = true;
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = name[1..].parse().unwrap_or(1);
                self.block(2);
                self.flush_breaks();
                let anchor = token
                    .attr("id")
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("heading-{}", self.doc.headings.len() + 1));
                self.anchor(&anchor);
                self.heading = Some((level, anchor, String::new()));
            }
            "p" | "div" | "section" | "article" | "main" | "header" | "footer" | "nav"
            | "table" | "dl" => self.block(2),
            "ul" | "ol" => {
                self.block(if self.lists.is_empty() { 2 } else { 1 });
                self.lists.push(List {
                    ordered: name == "ol",
                    next: token
                        .attr("start")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(1),
                });
            }
            "li" => {
                self.block(1);
                self.refresh_style();
                let marker = match self.lists.last_mut() {
                    Some(list) if list.ordered => {
                        let n = list.next;
                        list.next = list.next.saturating_add(1);
                        format!("{n}. ")
                    }
                    _ => "• ".to_string(),
                };
                self.emit(&marker);
                self.at_line_start = true;
            }
            "pre" => {
                self.block(2);
                self.pre += 1;
            }
            "blockquote" => {
                self.block(2);
                self.quote += 1;
            }
            "br" => {
                self.refresh_style();
                self.emit("\n");
            }
            "hr" => {
                self.block(2);
                self.flush_breaks();
                self.doc.pieces.push(Piece::Rule);
                self.block(2);
            }
            "img" => {
                self.flush_breaks();
                if let Some(src) = token.attr("src") {
                    self.doc.pieces.push(Piece::Image {
                        src: src.to_string(),
                        alt: token.attr("alt").unwrap_or_default().to_string(),
                    });
                    self.at_line_start = false;
                }
            }
            "strong" | "b" | "th" | "dt" => self.bold += 1,
            "em" | "i" | "cite" => self.italic += 1,
            "code" | "kbd" | "samp" | "tt" => self.code += 1,
            "a" => {
                let link = token.attr("href").map(|href| {
                    self.doc.links.push(href.to_string());
                    self.doc.links.len() - 1
                });
                self.links.push(link);
            }
            "tr" => {
                self.block(1);
                self.cells = 0;
            }
            _ => {}
        }
        if matches!(name.as_str(), "td" | "th") {
            if self.cells > 0 {
                self.refresh_style();
                self.emit(" │ ");
            }
            self.cells += 1;
        }
        self.refresh_style();
    }

    fn end(&mut self, name: &str) {
        match name {
            "head" | "script" | "style" => self.hidden = self.hidden.saturating_sub(1),
            "title" => {
                self.hidden = self.hidden.saturating_sub(1);
                self.in_title = false;
                let title = self.title.split_whitespace().collect::<Vec<_>>().join(" ");
                if !title.is_empty() {
                    self.doc.title = Some(title);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if let Some((level, anchor, text)) = self.heading.take() {
                    self.doc.headings.push(Heading {
                        level,
                        text: text.trim().to_string(),
                        anchor,
                    });
                }
                self.block(2);
            }
            "p" | "div" | "section" | "article" | "main" | "header" | "footer" | "nav"
            | "table" | "dl" => self.block(2),
            "ul" | "ol" => {
                self.lists.pop();
                self.block(if self.lists.is_empty() { 2 } else { 1 });
            }
            "li" | "tr" | "dd" => self.block(1),
            "pre" => {
                self.pre = self.pre.saturating_sub(1);
                self.block(2);
            }
            "blockquote" => {
                self.quote = self.quote.saturating_sub(1);
                self.block(2);
            }
            "strong" | "b" | "th" | "dt" => self.bold = self.bold.saturating_sub(1),
            "em" | "i" | "cite" => self.italic = self.italic.saturating_sub(1),
            "code" | "kbd" | "samp" | "tt" => self.code = self.code.saturating_sub(1),
            "a" => {
                // whitespace before </a> is not part of the link's underline
                if let Some(Piece::Text(text, style)) = self.doc.pieces.last_mut() {
                    if style.link.is_some() && text.ends_with(' ') {
                        text.pop();
                        self.last_space = false;
                    }
                }
                self.links.pop();
            }
            _ => {}
        }
        self.refresh_style();
    }

    fn finish(mut self) -> Document {
        // drop trailing blank lines
        while let Some(Piece::Text(text, _)) = self.doc.pieces.last_mut() {
            let trimmed = text.trim_end_matches(['\n', ' ']).len();
            if trimmed == 0 {
                self.doc.pieces.pop();
            } else {
                text.truncate(trimmed);
                break;
            }
        }
        self.doc
    }
}

pub fn parse(html: &str) -> Document {
    let mut builder = Builder::default();
    let mut tokens = tokenize(html).into_iter().peekable();
    while let Some(token) = tokens.next() {
        match &token {
            Token::Start {
                name, self_closing, ..
            } => {
                builder.start(&token);
                if *self_closing && !matches!(name.as_str(), "br" | "hr" | "img") {
                    builder.end(name);
                }
                // a newline right after <pre> is not content
                if name == "pre" {
                    if let Some(Token::Text(text)) = tokens.peek_mut() {
                        if let Some(stripped) = text.strip_prefix('\n') {
                            *text = stripped.to_string();
                        }
                    }
                }
            }
            Token::End(name) => builder.end(name),
            Token::Text(text) => builder.text(text),
        }
    }
    builder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUIDE: &str = r##"<!DOCTYPE html>
<html><head><meta charset="utf-8" /><title>File  Access
Policy Analyzer</title></head>
<body>
<h1 id="intro">Introduction</h1>

<p>A <em>graphical</em> tool for
   fapolicyd. See <a href="#usage">usage</a>.</p>

<ol>
<li>Editing rules</li>
<li>Analyzing <code>logs</code>
<ul><li>nested</li></ul></li>
</ol>
<hr />
<h2 id="usage">Usage</h2>
<p><img src="media/a.png" alt="toolbar" /></p>
<pre><code>dnf install
  fapolicy-analyzer
</code></pre>
<p>&lt;reboot&gt;</p>
</body></html>"##;

    #[test]
    fn structure() {
        let doc = parse(GUIDE);
        assert_eq!(doc.title.as_deref(), Some("File Access Policy Analyzer"));
        assert_eq!(
            doc.headings,
            vec![
                Heading {
                    level: 1,
                    text: "Introduction".into(),
                    anchor: "intro".into()
                },
                Heading {
                    level: 2,
                    text: "Usage".into(),
                    anchor: "usage".into()
                },
            ]
        );
        assert_eq!(doc.links, vec!["#usage".to_string()]);
        assert_eq!(
            doc.plain_text(),
            "Introduction\n\nA graphical tool for fapolicyd. See usage.\n\n1. Editing rules\n2. Analyzing logs\n• nested\n\n\n\nUsage\n\n\n\ndnf install\n  fapolicy-analyzer\n\n\n<reboot>"
        );
        assert!(doc.pieces.contains(&Piece::Rule));
        assert!(doc.pieces.contains(&Piece::Anchor("usage".into())));
        assert!(doc.pieces.contains(&Piece::Image {
            src: "media/a.png".into(),
            alt: "toolbar".into()
        }));
    }

    #[test]
    fn styles() {
        let doc = parse(GUIDE);
        let style_of = |needle: &str| {
            doc.pieces.iter().find_map(|p| match p {
                Piece::Text(t, s) if t.contains(needle) => Some(s.clone()),
                _ => None,
            })
        };
        assert_eq!(style_of("Introduction").map(|s| s.heading), Some(1));
        assert!(style_of("graphical").is_some_and(|s| s.italic));
        assert_eq!(style_of("usage").and_then(|s| s.link), Some(0));
        assert!(style_of("logs").is_some_and(|s| s.code && s.indent == 1));
        assert!(style_of("nested").is_some_and(|s| s.indent == 2));
        assert!(style_of("dnf install").is_some_and(|s| s.pre && s.code));
    }

    #[test]
    fn maximal_list_start_cannot_wrap() {
        let output = parse(r#"<ol start="4294967295"><li>one</li><li>two</li></ol>"#).plain_text();
        assert!(output.contains("4294967295. one"));
        assert!(output.ends_with("4294967295. two"));
    }

    #[test]
    fn tables() {
        let doc = parse(
            "<table><tr><th>Key</th><th>Value</th></tr><tr><td>a</td><td>b</td></tr></table>",
        );
        assert_eq!(doc.plain_text(), "Key │ Value\na │ b");
    }
}
