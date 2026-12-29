/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::error::RuleParseError::InvalidValue;
use super::parse::{StrTrace, TraceResult};
use nom::Slice;

/// Decode a rule or set value like next_rule_token in fapolicyd. Quotes
/// protect spaces, but the daemon splits on commas *after* decoding.
pub(super) fn value<'a>(i: StrTrace<'a>, field: &str) -> TraceResult<'a, String> {
    let mut chars = i.current.char_indices().peekable();
    let mut result = String::new();
    let mut quoted = false;
    let mut end = i.current.len();
    let error = |pos, msg| nom::Err::Error(InvalidValue(i.slice(pos..), msg));
    while let Some((pos, c)) = chars.next() {
        match c {
            '\0' | '\n' | '\r' => return Err(error(pos, "Invalid character in rule value")),
            '\\' if quoted && matches!(chars.peek(), Some((_, '"' | '\\'))) => {
                if let Some((_, escaped)) = chars.next() {
                    result.push(escaped);
                }
            }
            '"' if quoted => {
                quoted = false;
                if let Some(&(next, c)) = chars.peek() {
                    if !matches!(c, ' ' | '\t' | ',') {
                        return Err(error(next, "Unexpected text after closing quote"));
                    }
                }
            }
            '"' if pos == 0 || i.current[..pos].ends_with([',', '=']) => quoted = true,
            ' ' | '\t' if !quoted => {
                end = pos;
                break;
            }
            _ => result.push(c),
        }
    }
    if quoted {
        return Err(error(0, "Unterminated quoted value"));
    }
    for item in result.split(',') {
        if item.is_empty() {
            return Err(error(0, "Empty rule or set value"));
        }
        // Set definitions are checked where they are referenced.
        if field != "%" {
            check_glob(field, item).map_err(|msg| error(0, msg))?;
        }
    }
    Ok((i.slice(end..), result))
}

pub(crate) fn check_glob(field: &str, value: &str) -> Result<(), &'static str> {
    if let Some(pattern) = value.strip_prefix("glob:") {
        if !matches!(field, "exe" | "path") {
            return Err("glob: is valid only with exe and path");
        }
        if !pattern.starts_with('/') {
            return Err("Expected an absolute path after glob:");
        }
    }
    Ok(())
}

/// Encode edited values without introducing escapes for literal backslashes
/// outside quotes. Do not interpret shell escapes or percent encoding.
pub(crate) fn render(value: &str) -> String {
    value
        .split(',')
        .map(|item| {
            if item.contains([' ', '\t', '"']) {
                let escaped = item.replace('\\', "\\\\").replace('"', "\\\"");
                format!("\"{escaped}\"")
            } else {
                item.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}
