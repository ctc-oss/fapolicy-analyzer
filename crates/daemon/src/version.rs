/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::collections::BTreeSet;
use std::io;

use crate::cli::{Operation, Runner, SystemRunner};
use crate::fapolicyd::Version;
use fapolicy_util::rpm;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum Error {
    #[error("Error reading trust from RPM DB {0}")]
    RpmError(#[from] rpm::Error),
    #[error("could not parse version string {0}")]
    MalformedVersionString(String),
}

impl Version {
    pub fn rules_target(&self) -> fapolicy_rules::Target {
        match *self {
            Version::Release {
                major,
                minor,
                patch,
            } => (major, minor, patch),
            Version::Unknown => fapolicy_rules::DEFAULT_TARGET,
        }
    }
}

/// Parse two or three decimal components and an optional package suffix.
/// A malformed or overflowing third component must not become a zero patch.
pub fn parse_version(text: &str) -> Option<Version> {
    fn number(s: &str) -> Option<u8> {
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    }
    let text = text.trim();
    let release = match text.split_once(['-', '+', '~']) {
        Some((version, suffix))
            if !suffix.is_empty()
                && suffix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_+~^".contains(&b)) =>
        {
            version
        }
        Some(_) => return None,
        None => text,
    };
    let mut parts = release.split('.');
    let major = number(parts.next()?)?;
    let minor = number(parts.next()?)?;
    let patch = number(parts.next().unwrap_or("0"))?;
    parts.next().is_none().then_some(Version::Release {
        major,
        minor,
        patch,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionSource {
    Daemon,
    Rpm,
    Offline,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Supported,
    Unsupported,
    Unknown,
}

/// Trust files are self-describing. Neither the installed daemon version nor
/// the host CLI determines how an imported path is encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustFormat {
    V2,
    V3,
    Headerless,
    Unknown,
}

impl TrustFormat {
    pub fn detect(input: &[u8]) -> Self {
        use fapolicy_trust::read::TrustFormat as Format;
        match Format::detect(input) {
            Format::V2 => Self::V2,
            Format::V3 => Self::V3,
            Format::Headerless => Self::Headerless,
            Format::Unknown => Self::Unknown,
        }
    }
}

/// Before 2.0.3 an in-progress replacement was an ordinary fragment.
/// Include potentially active inputs when the target release is unknown.
pub fn skips_trust_temporaries(version: &Version) -> bool {
    matches!(version, Version::Release { major, minor, patch } if (*major, *minor, *patch) >= (2, 0, 3))
}

/// Installed command availability is independent of permissions and service state.
/// An offline target never fills missing information from the running host.
#[derive(Clone, Debug)]
pub struct Capabilities {
    pub version: Version,
    pub version_source: VersionSource,
    pub cli_version: Version,
    pub cli_options: Option<BTreeSet<String>>,
    /// Only an explicit refusal is evidence of denied access. A successful
    /// help query says nothing about permission to run individual commands.
    pub cli_access_denied: bool,
}

impl Capabilities {
    pub fn offline(version: Version) -> Self {
        Self {
            version,
            version_source: VersionSource::Offline,
            cli_version: Version::Unknown,
            cli_options: None,
            cli_access_denied: false,
        }
    }

    pub fn probe(runner: &impl Runner) -> Self {
        let (version, version_source) = daemon_version(runner);
        // fapolicyd-cli has no --version switch. Query the package owning
        // the executable only when the CLI itself responded.
        let help = runner.run(Operation::CliHelp);
        let cli_access_denied =
            matches!(&help, Err(e) if e.kind() == io::ErrorKind::PermissionDenied);
        let cli_options = stdout(help).and_then(|text| options(&text));
        let cli_version = if cli_options.is_some() {
            stdout(runner.run(Operation::CliPackageVersion))
                .and_then(|text| parse_version(&text))
                .unwrap_or(Version::Unknown)
        } else {
            Version::Unknown
        };
        Self {
            version,
            version_source,
            cli_version,
            cli_options,
            cli_access_denied,
        }
    }

    pub fn cli_compatibility(&self) -> Support {
        if self.version == Version::Unknown || self.cli_version == Version::Unknown {
            Support::Unknown
        } else if self.version == self.cli_version {
            Support::Supported
        } else {
            Support::Unsupported
        }
    }

    /// Reports advertised options. A known version mismatch makes a positive
    /// observation inconclusive for the target daemon. Never authorizes a write.
    pub fn cli_support(&self, option: &str) -> Support {
        match &self.cli_options {
            None => Support::Unknown,
            Some(set) if !set.contains(option) => Support::Unsupported,
            Some(_) if self.cli_compatibility() == Support::Unsupported => Support::Unknown,
            Some(_) => Support::Supported,
        }
    }
}

fn stdout(result: io::Result<crate::cli::Output>) -> Option<String> {
    let output = result.ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn daemon_version(runner: &impl Runner) -> (Version, VersionSource) {
    if let Some(version) = stdout(runner.run(Operation::DaemonVersion))
        .and_then(|text| parse_version(text.trim().strip_prefix("fapolicyd ")?))
    {
        return (version, VersionSource::Daemon);
    }
    // Before 1.4.2, the daemon rejected --version.
    match stdout(runner.run(Operation::DaemonPackageVersion)).and_then(|text| parse_version(&text))
    {
        Some(version) => (version, VersionSource::Rpm),
        None => (Version::Unknown, VersionSource::Unknown),
    }
}

pub fn fapolicyd_version() -> Version {
    daemon_version(&SystemRunner::default()).0
}

// Accept only option declarations in the native help layout. For example,
// "--lint" mentions "--check-rules" in prose, and is not evidence for it.
pub(crate) fn options(help: &str) -> Option<BTreeSet<String>> {
    let mut lines = help.lines();
    if lines.next()?.trim() != "Fapolicyd CLI Tool" {
        return None;
    }
    let flags: BTreeSet<_> = lines
        .filter_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            let first = fields.next()?;
            let flag = if first.len() == 3 && first.starts_with('-') && first.ends_with(',') {
                fields.next()?
            } else {
                first
            };
            let name = flag.strip_prefix("--")?;
            (!name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
            .then(|| flag.to_owned())
        })
        .collect();
    flags.contains("--help").then_some(flags)
}

#[cfg(test)]
mod tests;
