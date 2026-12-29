/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::fmt::{Display, Formatter};
use std::hash::Hash;

use crate::{bool_to_c, SubjPart};

/// # Subject
/// The subject is the process that is performing actions on system resources.
/// The fields in the rule that describe the subject are written in a `name=value` format.
/// There can be one or more subject fields. Each field is and'ed with others to decide if a rule triggers.
#[derive(Clone, Debug)]
pub struct Subject {
    pub parts: Vec<Part>,
}

impl Subject {
    pub fn new(parts: Vec<Part>) -> Self {
        Subject { parts }
    }

    pub fn is_all(&self) -> bool {
        self.parts.contains(&Part::All)
    }

    pub fn all() -> Self {
        Self::new(vec![SubjPart::All])
    }

    pub fn exe(&self) -> Option<String> {
        match self.parts.iter().find(|p| matches!(p, Part::Exe(_))) {
            Some(Part::Exe(path)) => Some(path.clone()),
            _ => None,
        }
    }

    pub fn comm(&self) -> Option<String> {
        match self.parts.iter().find(|p| matches!(p, Part::Comm(_))) {
            Some(Part::Comm(path)) => Some(path.clone()),
            _ => None,
        }
    }

    pub fn from_exe(path: &str) -> Subject {
        Subject::new(vec![SubjPart::Exe(path.into())])
    }
}

/// # Subject Field
/// Composed with logical AND to create the Subject of the rule
///
/// ## execdirs
/// The `execdirs` option will match against the following list of directories:
/// - `/usr/`
/// - `/bin/`
/// - `/sbin/`
/// - `/lib/`
/// - `/lib64/`
/// - `/usr/libexec/`
///
/// ## systemdirs
/// The `systemdirs` option will match against the same list as `execdirs` but also includes `/etc/`.
///
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum Part {
    SetRef(crate::SetReference),
    /// This matches against any subject. When used, this must be the only subject in the rule.
    All,
    /// This is the shortened command name. When an interpreter starts a program, it usually renames the program to the script rather than the interpreter.
    Comm(String),
    /// This is the user id that the program is running under.
    Uid(u32),
    /// This is the group id that the program is running under.
    Gid(u32),
    /// Audit login identity is independent of the running user's UID.
    Auid(u32),
    SessionId(u32),
    Pid(i32),
    Ppid(i32),
    /// Names and lists are kept symbolic. User and group name lookup
    /// belongs to the daemon on the target, including for offline edits.
    Identifiers {
        field: String,
        values: Vec<String>,
    },
    Dir(crate::dir_type::DirType),
    FileType(crate::Rvalue),
    /// Historical subject device, removed in 1.3.6.
    Device(String),
    /// An executable path, untrusted, or an absolute pattern marked with glob:.
    Exe(String),
    Pattern(String),
    /// This is a boolean describing whether it is required for the subject to be in the trust database or not. A value of 1 means its required while 0 means its not. Trust checking is extended by the integrity setting in fapolicyd.conf. When trust is used on the subject, it could be a daemon. If that daemon gets updated on disk, the trustdb will be updated to the new SHA256 hash. If the integrity setting is not none, the running daemon is not likely to be trusted unless it gets restarted. The default rules are not written in a way that this would happen. But this needs to be highlighted as it may not be obvious when writing a new rule.
    Trust(bool),
}

impl From<Part> for Subject {
    fn from(p: Part) -> Self {
        Subject { parts: vec![p] }
    }
}

impl Display for Subject {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let s: String = self
            .parts
            .iter()
            .map(|p| format!("{p}"))
            .collect::<Vec<String>>()
            .join(" ");
        f.write_fmt(format_args!("{s}"))
    }
}

impl Display for Part {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Part::SetRef(reference) => reference.fmt(f),
            Part::All => f.write_str("all"),
            Part::Comm(cmd) => write!(f, "comm={}", crate::parser::value::render(cmd)),
            Part::Uid(id) => f.write_fmt(format_args!("uid={id}")),
            Part::Gid(id) => f.write_fmt(format_args!("gid={id}")),
            Part::Auid(id) => write!(f, "auid={id}"),
            Part::SessionId(id) => write!(f, "sessionid={id}"),
            Part::Pid(id) => write!(f, "pid={id}"),
            Part::Ppid(id) => write!(f, "ppid={id}"),
            Part::Identifiers { field, values } => write!(
                f,
                "{field}={}",
                crate::parser::value::render(&values.join(","))
            ),
            Part::Dir(dir) => write!(f, "dir={dir}"),
            Part::FileType(t) => write!(f, "ftype={t}"),
            Part::Device(v) => write!(f, "device={}", crate::parser::value::render(v)),
            Part::Exe(id) => write!(f, "exe={}", crate::parser::value::render(id)),
            Part::Pattern(id) => f.write_fmt(format_args!("pattern={id}")),
            Part::Trust(b) => f.write_fmt(format_args!("trust={}", bool_to_c(*b))),
        }
    }
}

impl PartialEq for Subject {
    fn eq(&self, other: &Self) -> bool {
        use crate::hasher;
        hasher(&self.parts) == hasher(&other.parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn eq() {
        let s1 = Subject::new(vec![Part::Gid(1), Part::Uid(1)]);
        let s2 = Subject::new(vec![Part::Uid(1), Part::Gid(1)]);
        assert_eq!(s1, s2);
    }

    #[test]
    fn display() {
        assert_eq!(format!("{}", Part::All), "all");
        assert_eq!(format!("{}", Part::Comm("dnf".into())), "comm=dnf");
        assert_eq!(format!("{}", Part::Uid(42)), "uid=42");
        assert_eq!(format!("{}", Part::Gid(42)), "gid=42");
        assert_eq!(format!("{}", Part::Trust(false)), "trust=0");
        assert_eq!(format!("{}", Part::Trust(true)), "trust=1");
    }

    #[test]
    fn fromstr() -> Result<(), String> {
        assert_eq!(Subject::from(Part::All), Subject::from_str("all")?);
        assert_eq!(
            Subject::from(Part::Comm("dnf".into())),
            Subject::from_str("comm=dnf")?
        );
        assert_eq!(Subject::from(Part::Uid(42)), Subject::from_str("uid=42")?);
        assert_eq!(Subject::from(Part::Gid(42)), Subject::from_str("gid=42")?);
        assert_eq!(
            Subject::from(Part::Trust(true)),
            Subject::from_str("trust=1")?
        );
        assert_eq!(
            Subject::from(Part::Trust(false)),
            Subject::from_str("trust=0")?
        );
        Ok(())
    }
}
