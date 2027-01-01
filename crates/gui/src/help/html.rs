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

//! A small, tolerant HTML tokenizer for the user guide (markdown2 output: headings,
//! paragraphs, lists, code, links, images). It never fails: anything it does not
//! understand is passed through as text or skipped. GTK-free.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Start {
        /// Lowercase tag name.
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    End(String),
    /// Text with entities decoded.
    Text(String),
}

impl Token {
    /// Value of an attribute on a start tag.
    pub fn attr(&self, key: &str) -> Option<&str> {
        match self {
            Token::Start { attrs, .. } => attrs
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str()),
            _ => None,
        }
    }
}

/// Elements whose content is not markup.
const RAW_TEXT: [&str; 2] = ["script", "style"];

pub fn tokenize(input: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut rest = input;
    let mut text = String::new();

    let flush = |text: &mut String, tokens: &mut Vec<Token>| {
        if !text.is_empty() {
            tokens.push(Token::Text(decode_entities(text)));
            text.clear();
        }
    };

    while let Some(lt) = rest.find('<') {
        text.push_str(&rest[..lt]);
        rest = &rest[lt..];

        if let Some(after) = rest.strip_prefix("<!--") {
            flush(&mut text, &mut tokens);
            rest = after.find("-->").map_or("", |end| &after[end + 3..]);
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            flush(&mut text, &mut tokens);
            rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
            continue;
        }
        if let Some(after) = rest.strip_prefix("</") {
            if after.starts_with(|c: char| c.is_ascii_alphabetic()) {
                flush(&mut text, &mut tokens);
                let end = after.find('>').unwrap_or(after.len());
                let name = after[..end].trim().to_ascii_lowercase();
                tokens.push(Token::End(name));
                rest = after.get(end + 1..).unwrap_or("");
                continue;
            }
        }
        let after = &rest[1..];
        if !after.starts_with(|c: char| c.is_ascii_alphabetic()) {
            // a lone '<' is text
            text.push('<');
            rest = after;
            continue;
        }
        flush(&mut text, &mut tokens);
        let (token, remaining) = start_tag(after);
        rest = remaining;
        if let Token::Start {
            ref name,
            self_closing: false,
            ..
        } = token
        {
            if RAW_TEXT.contains(&name.as_str()) {
                let close = format!("</{name}");
                let end = rest.to_ascii_lowercase().find(&close).unwrap_or(rest.len());
                rest = &rest[end..];
            }
        }
        tokens.push(token);
    }
    text.push_str(rest);
    flush(&mut text, &mut tokens);
    tokens
}

/// Parse `name attr="v" ...>` (after the '<').
fn start_tag(input: &str) -> (Token, &str) {
    let name_end = input
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(input.len());
    let name = input[..name_end].to_ascii_lowercase();
    let mut rest = &input[name_end..];
    let mut attrs = Vec::new();
    let mut self_closing = false;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if let Some(after) = rest.strip_prefix('>') {
            rest = after;
            break;
        }
        if let Some(after) = rest.strip_prefix("/>") {
            self_closing = true;
            rest = after;
            break;
        }
        if let Some(after) = rest.strip_prefix('/') {
            rest = after;
            continue;
        }
        let key_end = rest
            .find(|c: char| c.is_whitespace() || c == '=' || c == '>' || c == '/')
            .unwrap_or(rest.len());
        let key = rest[..key_end].to_ascii_lowercase();
        rest = rest[key_end..].trim_start();
        let value = if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let body = &after[1..];
                    let end = body.find(quote).unwrap_or(body.len());
                    rest = body.get(end + 1..).unwrap_or("");
                    decode_entities(&body[..end])
                }
                _ => {
                    let end = after
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .unwrap_or(after.len());
                    rest = &after[end..];
                    decode_entities(&after[..end])
                }
            }
        } else {
            String::new()
        };
        if !key.is_empty() {
            attrs.push((key, value));
        } else {
            // not an attribute; skip a character to make progress
            let mut chars = rest.chars();
            chars.next();
            rest = chars.as_str();
        }
    }
    let self_closing = self_closing || is_void(&name);
    (
        Token::Start {
            name,
            attrs,
            self_closing,
        },
        rest,
    )
}

fn is_void(name: &str) -> bool {
    matches!(
        name,
        "br" | "hr" | "img" | "meta" | "link" | "input" | "area" | "base" | "col" | "wbr"
    )
}

fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "bull" => '•',
        "middot" => '·',
        "times" => '×',
        "rarr" => '→',
        "larr" => '←',
        _ => return None,
    })
}

/// Decode `&name;`, `&#123;` and `&#x7b;`; unknown entities stay as written.
pub fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest[1..]
            .find(';')
            .filter(|&end| end <= 10)
            .and_then(|end| {
                let name = &rest[1..1 + end];
                let c = if let Some(num) = name.strip_prefix('#') {
                    let value = match num.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => num.parse().ok(),
                    };
                    value.and_then(char::from_u32)
                } else {
                    named_entity(name)
                };
                c.map(|c| (c, end + 2))
            });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    // A literal or encoded NUL would terminate a GTK string prematurely.
    if out.contains('\0') {
        out.replace('\0', "�")
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(name: &str, attrs: &[(&str, &str)], self_closing: bool) -> Token {
        Token::Start {
            name: name.into(),
            attrs: attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            self_closing,
        }
    }

    #[test]
    fn damaged_guide_strings_are_safe_for_display() {
        assert_eq!(decode_entities("a\0b&#x0;c&#0;d"), "a�b�c�d");
    }

    #[test]
    fn tags_text_and_attributes() {
        let tokens = tokenize(
            r#"<!DOCTYPE html><!-- c --><H2 id="a-b">Hi &amp; bye</h2><img src='x.png' alt=pic /><p class=x>1 < 2</p>"#,
        );
        assert_eq!(
            tokens,
            vec![
                start("h2", &[("id", "a-b")], false),
                Token::Text("Hi & bye".into()),
                Token::End("h2".into()),
                start("img", &[("src", "x.png"), ("alt", "pic")], true),
                start("p", &[("class", "x")], false),
                Token::Text("1 < 2".into()),
                Token::End("p".into()),
            ]
        );
        assert_eq!(tokens[0].attr("id"), Some("a-b"));
    }

    #[test]
    fn void_elements_and_raw_text() {
        let tokens = tokenize("<br><hr><script>if (a < b) {}</script>x");
        assert_eq!(
            tokens,
            vec![
                start("br", &[], true),
                start("hr", &[], true),
                start("script", &[], false),
                Token::End("script".into()),
                Token::Text("x".into()),
            ]
        );
    }

    #[test]
    fn entities() {
        assert_eq!(
            decode_entities("&lt;reboot&gt; &#65;&#x42; &bogus; & x"),
            "<reboot> AB &bogus; & x"
        );
    }

    #[test]
    fn truncated_input_does_not_panic() {
        for input in [
            "<",
            "<a href=\"x",
            "<!-- open",
            "</",
            "<p",
            "a & b &#;",
            "<a b='c",
        ] {
            let _ = tokenize(input);
        }
    }
}
