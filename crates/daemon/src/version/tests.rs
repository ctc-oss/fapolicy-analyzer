/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::*;
use crate::cli::Output;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

const HELP: &str = "Fapolicyd CLI Tool\n\n-h, --help     Prints help\n--check-watch_fs  Check mounts\n--lint   Warnings with --check-rules\n";

#[derive(Default)]
struct Fake {
    daemon: Option<&'static str>,
    rpm: Option<&'static str>,
    cli: Option<&'static str>,
    help: Option<&'static str>,
    denied: bool,
    failed: Option<Operation>,
}

impl Runner for Fake {
    fn run(&self, operation: Operation) -> io::Result<Output> {
        let text = match operation {
            Operation::DaemonVersion => self.daemon,
            Operation::DaemonPackageVersion => self.rpm,
            Operation::CliPackageVersion => self.cli,
            Operation::CliHelp if self.denied => return Err(io::ErrorKind::PermissionDenied.into()),
            Operation::CliHelp => self.help,
            _ => panic!("unexpected probe: {operation:?}"),
        }
        .ok_or(io::ErrorKind::NotFound)?;
        Ok(Output {
            status: ExitStatus::from_raw(if self.failed.as_ref() == Some(&operation) {
                1 << 8
            } else {
                0
            }),
            operation,
            stdout: text.as_bytes().to_vec(),
            stderr: Vec::new(),
        })
    }
}

#[test]
fn versions_are_checked_without_narrowing_or_partial_matches() {
    for (text, major, minor, patch) in [
        ("1.3", 1, 3, 0),
        ("0.0", 0, 0, 0),
        ("0.99", 0, 99, 0),
        ("0.9.3", 0, 9, 3),
        ("11.0.3", 11, 0, 3),
        ("2.0.1-1.el9.x86_64\n", 2, 0, 1),
        ("2.0.3~rc1", 2, 0, 3),
    ] {
        assert_eq!(
            parse_version(text),
            Some(Version::Release {
                major,
                minor,
                patch
            })
        );
    }
    for text in [
        "",
        "1",
        "256.0",
        "1.256",
        "2.0.999",
        "1.",
        "1.2.",
        "1.2.x",
        "1.2.3.4",
        "1.2\n3.4",
        "2.0 garbage",
    ] {
        assert_eq!(parse_version(text), None, "{text}");
    }
}

#[test]
fn daemon_version_wins_without_rpm_or_cli() {
    let caps = Capabilities::probe(&Fake {
        daemon: Some("fapolicyd 2.0.3\n"),
        ..Fake::default()
    });
    assert_eq!(caps.version_source, VersionSource::Daemon);
    assert_eq!(caps.version, parse_version("2.0.3").unwrap());
    assert_eq!(caps.cli_support("--check-config"), Support::Unknown);
    assert!(!caps.cli_access_denied);
}

#[test]
fn failed_commands_do_not_supply_evidence() {
    let mut fake = Fake {
        daemon: Some("fapolicyd 2.0.3"),
        rpm: Some("1.3"),
        help: Some(HELP),
        failed: Some(Operation::DaemonVersion),
        ..Fake::default()
    };
    let fallback = Capabilities::probe(&fake);
    assert_eq!(fallback.version_source, VersionSource::Rpm);
    assert_eq!(fallback.version, parse_version("1.3").unwrap());
    fake.failed = Some(Operation::CliHelp);
    assert_eq!(
        Capabilities::probe(&fake).cli_support("--lint"),
        Support::Unknown
    );
}

#[test]
fn legacy_rpm_and_backported_option() {
    let caps = Capabilities::probe(&Fake {
        daemon: Some("Usage: fapolicyd"),
        rpm: Some("1.3\n"),
        cli: Some("1.3.0"),
        help: Some(HELP),
        ..Fake::default()
    });
    assert_eq!(caps.version_source, VersionSource::Rpm);
    assert_eq!(caps.cli_compatibility(), Support::Supported);
    assert_eq!(caps.cli_support("--lint"), Support::Supported);
    assert_eq!(caps.cli_support("--check-watch_fs"), Support::Supported);
    assert_eq!(caps.cli_support("--check-rules"), Support::Unsupported);
    assert_eq!(caps.cli_support("--check"), Support::Unsupported);
}

#[test]
fn cli_help_beats_version_assumptions_but_not_a_mismatch() {
    let mut fake = Fake {
        daemon: Some("fapolicyd 2.0.3"),
        cli: Some("2.0.3"),
        help: Some(HELP),
        ..Fake::default()
    };
    let caps = Capabilities::probe(&fake);
    assert_eq!(caps.cli_support("--test-filter"), Support::Unsupported);
    fake.cli = Some("1.5");
    let mismatch = Capabilities::probe(&fake);
    assert_eq!(mismatch.cli_compatibility(), Support::Unsupported);
    assert_eq!(mismatch.cli_support("--lint"), Support::Unknown);
    assert!(mismatch.cli_options.unwrap().contains("--lint"));
}

#[test]
fn no_host_information_is_inferred_from_missing_or_denied_probes() {
    let caps = Capabilities::probe(&Fake::default());
    assert_eq!(caps.version, Version::Unknown);
    assert_eq!(caps.version_source, VersionSource::Unknown);
    assert_eq!(caps.cli_compatibility(), Support::Unknown);
    let caps = Capabilities::probe(&Fake {
        denied: true,
        ..Fake::default()
    });
    assert!(caps.cli_access_denied);
    assert_eq!(caps.cli_support("--update"), Support::Unknown);
    let malformed = Capabilities::probe(&Fake {
        help: Some("unexpected output"),
        ..Fake::default()
    });
    assert_eq!(malformed.cli_support("--check-config"), Support::Unknown);
}

#[test]
fn offline_readers_use_input_not_host_version() {
    let target = Capabilities::offline(parse_version("2.0").unwrap());
    assert_eq!(target.cli_support("--reload-rules"), Support::Unknown);
    assert_eq!(target.version_source, VersionSource::Offline);
    assert_eq!(
        TrustFormat::detect(b"# AUTOGENERATED FILE VERSION 2\n/a%20b"),
        TrustFormat::V2
    );
    assert_eq!(
        TrustFormat::detect(b"# AUTOGENERATED FILE VERSION 3\n/a%20b"),
        TrustFormat::V3
    );
    assert_eq!(
        TrustFormat::detect(b"\n# AUTOGENERATED FILE VERSION 2\n"),
        TrustFormat::Headerless
    );
    for header in [
        b"# AUTOGENERATED FILE VERSION 2".as_slice(),
        b"# AUTOGENERATED FILE VERSION 2\r\n",
        b"# AUTOGENERATED FILE VERSION 20\n",
    ] {
        assert_eq!(TrustFormat::detect(header), TrustFormat::Unknown);
    }
}

#[test]
fn trust_fragment_exclusions_begin_in_2_0_3() {
    assert!(!skips_trust_temporaries(&Version::Unknown));
    for (version, skips) in [
        ("1.6", false),
        ("2.0.2", false),
        ("2.0.3", true),
        ("2.1", true),
    ] {
        assert_eq!(
            skips_trust_temporaries(&parse_version(version).unwrap()),
            skips
        );
    }
}
