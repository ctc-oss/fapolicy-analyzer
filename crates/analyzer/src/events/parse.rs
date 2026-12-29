/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

//! Log fields are selected by syslog_format. They are not policy expressions.
use chrono::{DateTime, Utc};
use nom::error::{Error, ErrorKind};

use super::event::Event;

/// Preserve the original parser entry point. A successful parse always
/// accounts for the entire physical record.
pub fn parse_event(input: &str) -> nom::IResult<&str, Event> {
    match record(input, message(input), &mut false) {
        Ok(Some(event)) => Ok(("", event)),
        _ => Err(nom::Err::Error(Error::new(input, ErrorKind::Verify))),
    }
}

// Recognize a logger tag, not a mention of fapolicyd in another program's
// message. Stop at the first tag or key=value pair.
#[derive(Clone, Copy)]
pub(super) struct Message<'a> {
    pub origin: &'a str,
    pub date: &'a str,
    pub body: &'a str,
}

fn syslog_message(line: &str) -> Option<Message<'_>> {
    let mut rest = line;
    while !rest.is_empty() {
        let (word, next) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        if word.contains('=') {
            return None;
        }
        if let Some(tag) = word.strip_suffix(':') {
            let daemon = tag == "fapolicyd"
                || tag
                    .strip_prefix("fapolicyd[")
                    .and_then(|s| s.strip_suffix(']'))
                    .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()));
            if !daemon {
                return None;
            }
            // Include the hostname and complete daemon tag in the origin.
            // Traditional syslog includes no year or timezone.
            let prefix = line[..line.len() - rest.len()].trim_end();
            let date = match prefix.rsplit_once(char::is_whitespace) {
                Some((date, _)) => date.trim_end(),
                None if looks_like_rfc3339(prefix) => prefix,
                None => "",
            };
            let end = line.len() - rest.len() + word.len();
            return Some(Message {
                origin: line[date.len()..end].trim(),
                date,
                body: next.trim_start(),
            });
        }
        rest = next.trim_start();
    }
    None
}

pub(super) fn message(line: &str) -> Message<'_> {
    let line = line.trim_start();
    if let Some(msg) = syslog_message(line) {
        return msg;
    }

    let (date, body) = debug_message(line);
    Message {
        origin: "",
        date,
        body,
    }
}

fn debug_message(line: &str) -> (&str, &str) {
    // stderr uses "%x %T [ LEVEL ]: " with optional ANSI color around LEVEL.
    // Never strip control sequences or split punctuation inside a field.
    if let Some((prefix, rest)) = line.split_once("]:") {
        if !prefix.contains('=') {
            if let Some((date, _)) = prefix.split_once('[') {
                return (date.trim(), rest.trim_start());
            }
        }
    }
    if let Some((date, rest)) = line.split_once(char::is_whitespace) {
        if looks_like_rfc3339(date) {
            return (date, rest.trim_start());
        }
    }
    ("", line)
}

fn looks_like_rfc3339(word: &str) -> bool {
    matches!(
        word.as_bytes(),
        [_, _, _, _, b'-', _, _, b'-', _, _, b'T' | b't', ..]
    )
}

// Split only on unescaped whitespace. A pair of backslashes escapes itself.
fn tokens(mut rest: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        rest = rest.trim_ascii_start();
        if rest.is_empty() {
            return None;
        }
        let mut escaped = false;
        let end = rest
            .bytes()
            .position(|b| {
                if !escaped && b.is_ascii_whitespace() {
                    return true;
                }
                escaped = !escaped && b == b'\\';
                false
            })
            .unwrap_or(rest.len());
        let (word, next) = rest.split_at(end);
        rest = next;
        Some(word)
    })
}

pub(super) fn raw_field<'a>(line: &'a str, key: &str, object: bool) -> Option<&'a str> {
    let body = message(line).body;
    let mut on_object = false;
    for word in tokens(body) {
        if word == ":" {
            on_object = true;
        } else if let Some((name, value)) = word.split_once('=') {
            if key == name
                && (object == on_object || (!object && matches!(key, "rule" | "dec" | "perm")))
            {
                return Some(value);
            }
        }
    }
    None
}

// Inverse of escape_shell_into in fapolicyd's escape.c. Only control bytes
// are octal. Historical logs can also contain literal backslashes.
fn decode(value: &str, unsupported: &mut bool) -> Result<String, &'static str> {
    let mut chars = value.chars();
    let mut result = String::with_capacity(value.len());
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            result.push(ch);
            continue;
        }
        let next = chars.next().ok_or("Incomplete escape")?;
        match next {
            '"' | '\'' | '`' | '$' | '\\' | '!' | '(' | ')' | '|' | ' ' => result.push(next),
            '0' => {
                let high = chars.next().and_then(|c| c.to_digit(8));
                let low = chars.next().and_then(|c| c.to_digit(8));
                match (high, low) {
                    (Some(h), Some(l)) if h < 4 && h + l > 0 => {
                        result.push((8 * h + l) as u8 as char)
                    }
                    _ => return Err("Invalid octal control escape"),
                }
            }
            other => {
                *unsupported = true;
                result.push('\\');
                result.push(other);
            }
        }
    }
    Ok(result)
}

fn validate(key: &str, value: &str) -> Result<(), &'static str> {
    if value.is_empty() {
        return Err("Empty field value");
    }
    if matches!(value, "?" | "??") {
        return Ok(());
    }
    let valid = match key {
        "uid" | "gid" => value.split(',').all(|v| v.parse::<u32>().is_ok()),
        "rule" | "auid" | "sessionid" => value.parse::<u32>().is_ok(),
        "pid" | "ppid" => value.parse::<i32>().is_ok(),
        _ => true,
    };
    valid
        .then_some(())
        .ok_or("Malformed or out-of-range numeric field")
}

pub(super) fn record(
    line: &str,
    message: Message<'_>,
    unsupported: &mut bool,
) -> Result<Option<Event>, &'static str> {
    let Message {
        date: prefix, body, ..
    } = message;
    if body.starts_with('#') || !body.contains('=') {
        return Ok(None);
    }
    // Debug startup echoes the policy verbatim. A separator alone only
    // signals a custom event if the record starts with a field or ':'.
    // Always diagnose malformed records with an explicit decision or rule.
    let field_start = tokens(body)
        .next()
        .is_some_and(|s| s == ":" || s.contains('='));
    if !tokens(body)
        .any(|s| s.starts_with("dec=") || s.starts_with("rule=") || (field_start && s == ":"))
    {
        return Ok(None);
    }
    if body.contains(['\r', '\n', '\0']) {
        return Err("Unexpected control character in event");
    }
    let mut event = Event {
        raw: line.into(),
        ..Event::default()
    };
    if let Some(first) = prefix.split_whitespace().next() {
        if looks_like_rfc3339(first) {
            let time =
                DateTime::parse_from_rfc3339(first).map_err(|_| "Invalid RFC3339 timestamp")?;
            event.when = Some(time.with_timezone(&Utc));
            event.timestamp = Some(first.to_string());
        } else {
            // Locale dates and traditional syslog lack an absolute offset.
            event.timestamp = Some(prefix.to_string());
        }
    }

    let mut object = false;
    for token in tokens(body) {
        if token == ":" && !object {
            object = true;
            continue;
        }
        let (key, raw) = token.split_once('=').ok_or("Expected a key=value field")?;
        if key.is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err("Invalid field name");
        }
        let value = decode(raw, unsupported)?;
        validate(key, &value)?;
        let side = if object {
            &mut event.object
        } else {
            &mut event.subject
        };
        side.push((key.into(), value));
    }
    if !object && event.field("dec").is_none() {
        return Err("Missing decision or object separator");
    }
    Ok(Some(event))
}

#[cfg(test)]
mod tests {
    use super::super::event::Perspective;
    use super::*;

    #[test]
    fn legacy_credentials_and_timestamp() {
        let line = "2021-12-28T11:59:09.388568+02:00 fedora fapolicyd[17294]: rule=3 dec=allow_syslog perm=execute uid=1004 gid=100,1002 pid=50519 exe=/usr/bin/bash : path=/usr/lib64/ld-2.33.so ftype=application/x-sharedlib trust=1";
        let ("", e) = parse_event(line).unwrap() else {
            panic!("unparsed fields")
        };
        assert_eq!(
            e.when.unwrap().to_rfc3339(),
            "2021-12-28T09:59:09.388568+00:00"
        );
        assert_eq!(e.gids(), [100, 1002]);
        assert_eq!(e.uids(), [1004]);
        assert_eq!(e.rule_id(), Some(3));
        assert_eq!(e.field("dec"), Some("allow_syslog"));
        assert_eq!(e.field("perm"), Some("execute"));
        assert_eq!(e.field("pid"), Some("50519"));
    }

    #[test]
    fn default_and_customized_fields() {
        let line = "12/28/26 16:39:45 [ \x1b[1;32mDEBUG\x1b[0m ]: rule=3 dec=allow perm=open auid=1000 pid=41 exe=/bin/cat : path=/tmp/a ftype=text/plain trust=1";
        let e: Event = line.parse().unwrap();
        assert_eq!(e.timestamp.as_deref(), Some("12/28/26 16:39:45"));
        assert_eq!(e.when, None);
        assert!(e.uids().is_empty() && e.gids().is_empty());
        assert_eq!(e.field("auid"), Some("1000"));
        assert!(Perspective::All.fit(&e));
        assert!(!Perspective::User(1000).fit(&e));

        let e: Event = "uid=0,1001,4294967295 gid=2,3 auid=4294967295 sessionid=? trust=9 exe=? : path=?? rule=0 dec=no-opinion trust=1 extra=x:y=z".parse().unwrap();
        assert_eq!(e.uids(), [0, 1001]);
        assert!(Perspective::User(1001).fit(&e) && Perspective::Group(3).fit(&e));
        assert_eq!(e.field("auid"), Some("4294967295"));
        assert_eq!(e.field("sessionid"), Some("?"));
        assert_eq!(e.field("trust"), Some("9"));
        assert_eq!(e.object_field("trust"), Some("1"));
        assert_eq!(e.object_field("extra"), Some("x:y=z"));
        assert_eq!(e.rule_id(), Some(0));
        assert_eq!(e.exe(), None);
        assert_eq!(e.path(), None);
    }

    #[test]
    fn log_escapes_are_decoded_once() {
        let line = r"dec=deny exe=/bin/a\ b : path=/tmp/a\ b\011\\011%20=x:y";
        let e: Event = line.parse().unwrap();
        assert_eq!(e.exe(), Some("/bin/a b"));
        assert_eq!(e.path(), Some("/tmp/a b\t\\011%20=x:y"));
        assert_eq!(e.to_string(), line);
    }

    #[test]
    fn invalid_records_do_not_produce_partial_success() {
        for invalid in [
            "2021-02-29T11:59:09.388568+00:00 host fapolicyd: dec=deny",
            "2021-12-28T25:59:09.388568+00:00 host fapolicyd: dec=allow",
            "dec=deny uid=4294967296",
            "dec=deny pid=2147483648",
            "dec=deny gid=34,",
            "dec=deny : path=/tmp/p trailing",
            "dec=deny : path=/tmp/p\\",
            "dec=deny : path=/tmp/p\\01",
        ] {
            assert!(parse_event(invalid).is_err(), "{invalid}");
        }
    }
}
