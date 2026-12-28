/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::*;
use std::fs;
use std::path::Path;

// Replace only the program. Keep the real operation's argument boundaries
// and run the fixture through the same stdin, environment and limits.
fn fixture(runner: &SystemRunner, op: Operation, script: &str) -> io::Result<Output> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("fake cli");
    fs::write(&path, script)?;
    let actual = op.command()?;
    assert!(Path::new(actual.get_program()).is_absolute());
    let mut cmd = Command::new("/bin/sh");
    cmd.arg(path).args(actual.get_args());
    runner.execute(cmd, op)
}

const CURRENT: Version = Version::Release {
    major: 1,
    minor: 4,
    patch: 3,
};

#[test]
fn arguments_are_literal_and_results_are_lossless() {
    let op = Operation::FileTypeExt("/tmp/one file;$(false) [x]".into());
    let output = fixture(
        &SystemRunner::default(),
        op.clone(),
        r#"
        test "$LC_ALL" = C && test "$#" = 2 && test "$1" = --ftype-ext || exit 2
        if read -r line; then exit 1; fi
        printf '%s\000\377' "$2"
        printf 'warning\n' >&2
    "#,
    )
    .unwrap();
    assert_eq!(output.operation, op);
    assert_eq!(output.stdout, b"/tmp/one file;$(false) [x]\0\xff");
    assert_eq!(output.stderr, b"warning\n");
    assert_eq!(output.outcome(&CURRENT), Outcome::Success);
    assert_eq!(
        Operation::FileTypeExt("--verbose".into())
            .command()
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
}

#[test]
fn codes_are_specific_to_the_tool_command_and_release() {
    use Outcome::*;
    let runner = SystemRunner::default();
    for (code, expected) in [
        Success,
        Failure,
        Usage,
        PathOrConfig,
        Database,
        RulesOrFilter,
        DaemonIpc,
        IoOrPermission,
        Internal,
        NoOp,
        Unknown(10),
    ]
    .into_iter()
    .enumerate()
    {
        let o = fixture(&runner, Operation::CheckConfig, &format!("exit {code}")).unwrap();
        assert_eq!(o.status.code(), Some(code as i32));
        assert_eq!(o.outcome(&CURRENT), expected);
    }
    let o = fixture(
        &runner,
        Operation::CheckRules {
            path: "/tmp/draft".into(),
            lint: true,
        },
        r#"test "$1 $2 $3" = "--check-rules /tmp/draft --lint" || exit 2
           echo 'Policy lint warning: no terminal broad execute deny found' >&2
           exit 1"#,
    )
    .unwrap();
    assert_eq!(o.outcome(&CURRENT), Findings);
    let failure = fixture(
        &runner,
        o.operation.clone(),
        "echo 'Cannot allocate argument list' >&2; exit 1",
    )
    .unwrap();
    assert_eq!(failure.outcome(&CURRENT), Failure);
    assert_eq!(o.outcome(&Version::Unknown), Unknown(1));
    assert_eq!(
        o.outcome(&Version::Release {
            major: 1,
            minor: 4,
            patch: 2
        }),
        Unknown(1)
    );
    let rpm = fixture(&runner, Operation::CliPackageVersion, "exit 2").unwrap();
    assert_eq!(rpm.outcome(&CURRENT), Unknown(2));
    let killed = fixture(&runner, Operation::CliHelp, "kill -TERM $$").unwrap();
    assert_eq!(killed.outcome(&CURRENT), Signal(libc::SIGTERM));
    let missing = tempfile::tempdir().unwrap();
    assert_eq!(
        runner
            .execute(
                Command::new(missing.path().join("missing")),
                Operation::CliHelp
            )
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn output_budget_covers_both_streams_and_stops_floods() {
    let runner = SystemRunner {
        timeout: Duration::from_secs(2),
        max_bytes: 8,
    };
    let o = fixture(&runner, Operation::CliHelp, "printf 1234; printf 5678 >&2").unwrap();
    assert_eq!(o.stderr, b"5678");
    for script in [
        "printf 1234; printf 56789 >&2",
        "while :; do printf abc; done",
        "while :; do printf abc >&2; done",
    ] {
        assert_eq!(
            fixture(&runner, Operation::CliHelp, script)
                .unwrap_err()
                .kind(),
            io::ErrorKind::FileTooLarge
        );
    }
}

#[test]
fn deadline_applies_to_both_running_processes_and_inherited_descriptors() {
    let runner = SystemRunner {
        timeout: Duration::from_millis(150),
        ..SystemRunner::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("escaped");
    let op = Operation::FileTypeExt(marker.clone());
    let start = Instant::now();
    for script in [
        r#"(sleep 1; touch "$2") & exit 0"#,
        "exec >/dev/null 2>&1; sleep 10",
    ] {
        assert_eq!(
            fixture(&runner, op.clone(), script).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
    }
    assert!(start.elapsed() < Duration::from_secs(3));
    std::thread::sleep(Duration::from_millis(1000));
    assert!(!marker.exists());
}
