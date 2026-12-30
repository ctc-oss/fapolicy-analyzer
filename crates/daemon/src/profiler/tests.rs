/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::*;
use fapolicy_rules::read::deserialize_rules_db;
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

const ORIGINAL: &[u8] = b"# preserved verbatim\r\nallow perm=any all : all";
const READY: &str =
    "printf 'Starting to listen' >&2; sleep 0.08; printf ' for events\n' >&2; exec sleep 60";

struct FakeService {
    runtime: PathBuf,
    state: Arc<AtomicBool>,
    starts: Arc<AtomicUsize>,
    fail_restart: bool,
}

impl Service for FakeService {
    fn state(&self) -> Result<State, Error> {
        Ok(if self.state.load(Ordering::Relaxed) {
            State::Active
        } else {
            State::Inactive
        })
    }

    fn stop(&self) -> Result<(), Error> {
        assert!(self.state.swap(false, Ordering::Relaxed));
        fs::remove_dir(&self.runtime)?;
        Ok(())
    }

    fn start(&self) -> Result<(), Error> {
        self.starts.fetch_add(1, Ordering::Relaxed);
        if self.fail_restart {
            return Err(io::Error::other("simulated restart refusal").into());
        }
        assert!(!self.state.swap(true, Ordering::Relaxed));
        fs::create_dir(&self.runtime)?;
        Ok(())
    }
}

struct Fixture {
    profiler: Profiler,
    state: Arc<AtomicBool>,
    starts: Arc<AtomicUsize>,
    dir: TempDir,
}

impl Fixture {
    fn new(active: bool, script: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("fake-daemon");
        let rules = dir.path().join("compiled.rules");
        fs::write(&rules, ORIGINAL).unwrap();
        let runtime = dir.path().join("run");
        if active {
            fs::create_dir(&runtime).unwrap();
        }
        fs::write(
            &program,
            format!(
                "#!/bin/sh\ntest -d '{}' || exit 7\n{script}\n",
                runtime.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let state = Arc::new(AtomicBool::new(active));
        let starts = Arc::new(AtomicUsize::new(0));
        let service = FakeService {
            runtime: runtime.clone(),
            state: state.clone(),
            starts: starts.clone(),
            fail_restart: false,
        };
        let mut profiler = Profiler::new();
        profiler.program = program;
        profiler.rules = rules;
        profiler.runtime = runtime;
        profiler.service = Box::new(service);
        profiler.target = || fapolicy_rules::DEFAULT_TARGET;
        profiler.check = |_| Ok(None);
        profiler.submit = || Ok(());
        profiler.timeout = Duration::from_secs(3);
        Self {
            profiler,
            state,
            starts,
            dir,
        }
    }

    fn assert_restored(&self, active: bool) {
        assert_eq!(self.state.load(Ordering::Relaxed), active);
        assert_eq!(self.starts.load(Ordering::Relaxed), usize::from(active));
        assert_eq!(fs::read(&self.profiler.rules).unwrap(), ORIGINAL);
        assert!(lock_policy(self.dir.path()).is_ok());
    }
}

fn rules(decision: &str) -> DB {
    deserialize_rules_db(&format!(
        "[10-custom.rules]\n{decision} perm=any all : all\n"
    ))
    .unwrap()
}

#[test]
fn two_live_changes_preserve_original_and_never_claim_activation() {
    let mut f = Fixture::new(true, READY);
    let p = &mut f.profiler;
    let ino = fs::metadata(&p.rules).unwrap().ino();
    assert!(p.reload(&rules("deny")).is_err());
    let log = p.activate().unwrap();
    assert!(lock_policy(f.dir.path()).is_err());
    assert_eq!(fs::read(&p.rules).unwrap(), ORIGINAL);
    p.reload(&rules("deny")).unwrap();
    let first = fs::read(&p.rules).unwrap();
    assert_eq!(first, rules("deny").compiled().unwrap());
    p.reload(&rules("allow")).unwrap();
    let second = fs::read(&p.rules).unwrap();
    assert_ne!(second, first);
    p.submit = || Err(Error::FapolicydReloadFail("no reader".into()));
    assert!(p
        .reload(&rules("deny"))
        .unwrap_err()
        .to_string()
        .contains("no reader"));
    assert_eq!(fs::read(&p.rules).unwrap(), second);
    p.check = |_| Err(io::Error::other("invalid candidate"));
    assert!(p
        .reload(&rules("deny"))
        .unwrap_err()
        .to_string()
        .contains("invalid candidate"));
    assert_eq!(fs::read(&p.rules).unwrap(), second);
    let capture = fs::read_to_string(log).unwrap();
    assert_eq!(capture.matches("reload submitted").count(), 2);
    assert!(capture
        .lines()
        .filter(|l| l.starts_with("# profiler"))
        .all(|l| l.contains("active-policy=unknown")));
    p.deactivate().unwrap();
    assert!(p.reload(&rules("deny")).is_err());
    p.deactivate().unwrap();
    assert_eq!(fs::metadata(&p.rules).unwrap().ino(), ino);
    f.assert_restored(true);
}

#[test]
fn start_and_first_reload_without_original_leave_no_override() {
    for initial in [true, false] {
        let mut f = Fixture::new(false, READY);
        let p = &mut f.profiler;
        fs::remove_file(&p.rules).unwrap();
        let db = rules("deny");
        p.activate_with_rules(initial.then_some(&db)).unwrap();
        p.reload(&rules("allow")).unwrap();
        p.deactivate().unwrap();
        assert!(!p.rules.exists());
        assert!(!p.runtime.exists());
        assert_eq!(f.starts.load(Ordering::Relaxed), 0);
        assert!(!f.state.load(Ordering::Relaxed));
    }
}

#[test]
fn validation_failure_never_stops_service_or_writes_rules() {
    let mut f = Fixture::new(true, READY);
    let p = &mut f.profiler;
    p.check = |_| Err(io::Error::other("native checker rejected candidate"));
    for db in [rules("baddecision"), rules("deny")] {
        assert!(p.activate_with_rules(Some(&db)).is_err());
    }
    assert!(f.state.load(Ordering::Relaxed));
    assert_eq!(f.starts.load(Ordering::Relaxed), 0);
    assert_eq!(fs::read(&p.rules).unwrap(), ORIGINAL);
    assert!(lock_policy(f.dir.path()).is_ok());
}

#[test]
fn early_exit_reports_status_and_any_diagnostic_before_recovery() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    for (script, status, detail) in [
        ("exit 42", 42 << 8, ""),
        ("echo '   ' >&2; exit 0", 0, ""),
        ("kill -TERM $$", libc::SIGTERM, ""),
        (
            "printf '%8192s' '' >&2; echo 'pidfile failed' >&2; exit 1",
            1 << 8,
            ": pidfile failed",
        ),
    ] {
        let mut f = Fixture::new(true, script);
        let error = f
            .profiler
            .activate_with_rules(Some(&rules("deny")))
            .unwrap_err();
        let status = ExitStatus::from_raw(status);
        assert_eq!(
            error.to_string(),
            format!("Profiling daemon exited before readiness ({status}){detail}")
        );
        f.assert_restored(true);
    }
}

#[test]
fn timeout_and_spawn_failure_prevent_target_execution() {
    for script in ["exec sleep 60", "missing"] {
        let mut f = Fixture::new(true, script);
        let p = &mut f.profiler;
        if script == "missing" {
            fs::remove_file(&p.program).unwrap();
        }
        p.timeout = Duration::from_millis(300);
        p.activate_with_rules(Some(&rules("deny"))).unwrap_err();
        f.assert_restored(true);
    }
}

#[test]
fn target_failure_cancellation_and_early_exit_recover_prior_state() {
    for which in ["missing", "cancel", "daemon died"] {
        let script = if which == "daemon died" {
            "echo 'Starting to listen for events' >&2; exec sleep 0.4"
        } else {
            READY
        };
        let mut f = Fixture::new(true, script);
        let p = &mut f.profiler;
        p.activate_with_rules(Some(&rules("deny"))).unwrap();
        let cancelled = AtomicBool::new(false);
        let mut target = if which == "missing" {
            Command::new(f.dir.path().join("missing"))
        } else {
            let mut cmd = Command::new("sleep");
            cmd.arg("60");
            cmd
        };
        let result = run_target(
            &mut target,
            &cancelled,
            || p.is_active(),
            |_, _| {
                if which == "cancel" {
                    cancelled.store(true, Ordering::Relaxed);
                }
            },
        );
        assert_eq!(p.finish(result).is_ok(), which == "cancel");
        f.assert_restored(true);
    }
}

#[test]
fn reports_recovery_failure_alongside_startup_error() {
    let mut f = Fixture::new(true, "echo 'bad pidfile' >&2; exit 1");
    let p = &mut f.profiler;
    p.service = Box::new(FakeService {
        runtime: p.runtime.clone(),
        state: f.state.clone(),
        starts: f.starts.clone(),
        fail_restart: true,
    });
    let error = p
        .activate_with_rules(Some(&rules("deny")))
        .unwrap_err()
        .to_string();
    assert!(error.contains("bad pidfile"), "{error}");
    assert!(error.contains("restart refusal"), "{error}");
    assert_eq!(fs::read(&p.rules).unwrap(), ORIGINAL);
    assert_eq!(f.starts.load(Ordering::Relaxed), 1);
}

#[test]
fn successful_target_only_after_ready_and_drop_restores_the_session() {
    let Fixture {
        mut profiler,
        state,
        starts,
        dir,
    } = Fixture::new(true, READY);
    let path = profiler.activate_with_rules(Some(&rules("deny"))).unwrap();
    let mut ran = false;
    run_target(
        &mut Command::new("true"),
        &AtomicBool::new(false),
        || profiler.is_active(),
        |_, _| {
            assert!(fs::read_to_string(&path)
                .unwrap()
                .contains("Starting to listen for events"));
            ran = true;
        },
    )
    .unwrap();
    assert!(ran);
    drop(profiler);
    assert_eq!(
        fs::read(dir.path().join("compiled.rules")).unwrap(),
        ORIGINAL
    );
    assert!(state.load(Ordering::Relaxed));
    assert_eq!(starts.load(Ordering::Relaxed), 1);
}

#[test]
fn removes_only_foreground_reports_before_service_restart() {
    let mut f = Fixture::new(true, READY);
    let p = &mut f.profiler;
    p.activate().unwrap();
    for name in ["fapolicyd.state", "fapolicyd.metrics", "fapolicyd.timing"] {
        fs::write(p.runtime.join(name), b"foreground report").unwrap();
    }
    // The fake service requires a fresh directory on restart.
    p.deactivate().unwrap();
    f.assert_restored(true);
}

#[test]
fn preserves_preexisting_runtime_and_replacement_directory() {
    for preexisting in [true, false] {
        let mut f = Fixture::new(false, READY);
        let p = &mut f.profiler;
        if preexisting {
            fs::create_dir(&p.runtime).unwrap();
        }
        p.activate().unwrap();
        if !preexisting {
            fs::rename(&p.runtime, f.dir.path().join("old")).unwrap();
            fs::create_dir(&p.runtime).unwrap();
        }
        let state = p.runtime.join("fapolicyd.state");
        fs::write(&state, b"foreign").unwrap();
        p.deactivate().unwrap();
        assert_eq!(fs::read(state).unwrap(), b"foreign");
    }
}

#[test]
fn preserves_unrelated_files_and_linked_reports() {
    let mut f = Fixture::new(false, READY);
    let p = &mut f.profiler;
    p.activate().unwrap();
    let other = p.runtime.join("other");
    fs::write(&other, b"foreign").unwrap();
    let link = p.runtime.join("fapolicyd.state");
    std::os::unix::fs::symlink(&other, &link).unwrap();
    let alias = p.runtime.join("fapolicyd.metrics");
    fs::hard_link(&other, &alias).unwrap();
    p.deactivate().unwrap();
    assert!(link.is_symlink());
    assert_eq!(fs::read(other).unwrap(), b"foreign");
    assert_eq!(fs::read(alias).unwrap(), b"foreign");
}
