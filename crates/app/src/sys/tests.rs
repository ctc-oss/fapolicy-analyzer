/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::*;
use crate::cfg::All;
use fapolicy_daemon::conf::ops::Changeset as ConfigChanges;
use fapolicy_daemon::fapolicyd::Version;
use fapolicy_rules::ops::Changeset as RuleChanges;
use fapolicy_trust::filter::ops::Changeset as FilterChanges;
use fapolicy_trust::ops::{Changeset as TrustChanges, InsChange};
use std::cell::Cell;
use std::fs;
use std::os::unix::fs::{symlink, MetadataExt};
use tempfile::{tempdir, TempDir};

fn fixture() -> (TempDir, State) {
    let dir = tempdir().unwrap();
    let file = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
    fs::create_dir(file("rules.d")).unwrap();
    fs::create_dir(file("trust.d")).unwrap();
    fs::create_dir(file("lmdb")).unwrap();
    fs::write(file("lmdb/data.mdb"), "untouched").unwrap();
    fs::write(file("config"), "permissive = 0\n").unwrap();
    fs::write(file("filter"), "+ /\n").unwrap();
    fs::write(file("rules.d/base.rules"), "allow perm=any all : all\n").unwrap();
    let mut config = All::default();
    config.system.config_file_path = file("config");
    config.system.trust_filter_conf_path = file("filter");
    config.system.rules_file_path = file("rules.d");
    config.system.trust_file_path = file("local.trust");
    config.system.trust_dir_path = file("trust.d");
    config.system.trust_lmdb_path = file("lmdb");
    config.application.data_dir = file("private");
    let state = State {
        history: History::capture(&config.system, false),
        daemon_config: fapolicy_daemon::conf::from_file(&file("config")).unwrap(),
        trust_filter_config: fapolicy_trust::filter::read::file(&file("filter")).unwrap(),
        rules_db: fapolicy_rules::read::load_rules_db(&file("rules.d")).unwrap(),
        daemon_version: Version::Unknown,
        worker_limits: None,
        trust_db: Default::default(),
        users: vec![],
        groups: vec![],
        config,
    };
    state.history.initialize(&state).unwrap();
    (dir, state)
}

fn config(state: &State, text: &str) -> State {
    let mut edit = ConfigChanges::default();
    edit.set(text).unwrap();
    state.apply_config_changes(edit)
}

fn edit(state: &State, key: Resource) -> State {
    match key {
        Resource::Configuration => config(state, "permissive = 1\n"),
        Resource::Filter => {
            let mut edit = FilterChanges::default();
            edit.set("- /opt").unwrap();
            state.apply_trust_filter_changes(edit)
        }
        Resource::Rules => {
            let mut edit = RuleChanges::default();
            edit.set("[local.rules]\ndeny perm=any all : all").unwrap();
            state.apply_rule_changes(edit)
        }
        Resource::Trust => {
            let mut edit = TrustChanges::default();
            edit.ins("/missing/test", 1, &"a".repeat(64));
            state.apply_trust_changes(edit)
        }
    }
}

fn forbidden<T>() -> Result<T, Error> {
    panic!("unexpected service operation")
}

fn no_writes(state: &State) -> Result<(), Error> {
    deploy(state, false, forbidden, forbidden, forbidden, |_, _, _| {
        panic!("unexpected write")
    })
}

fn rollback(state: &State) -> Result<(), Error> {
    deploy(
        state,
        true,
        || Ok(false),
        forbidden,
        forbidden,
        |_, _, _| panic!("rollback must restore original bytes"),
    )
}

#[test]
fn single_edits_only_dispatch_the_selected_writer_and_restore_clean_checkpoints() {
    for key in [
        Resource::Configuration,
        Resource::Filter,
        Resource::Rules,
        Resource::Trust,
    ] {
        let (root, checkpoint) = fixture();
        let cfg = &checkpoint.config.system;
        let unchanged: Vec<_> = [
            Resource::Configuration,
            Resource::Filter,
            Resource::Rules,
            Resource::Trust,
        ]
        .into_iter()
        .filter(|r| *r != key)
        .map(|r| r.source(cfg, false).read().unwrap())
        .collect();
        let candidate = edit(&checkpoint, key);
        assert_eq!(deployment_plan(&candidate).unwrap(), [key.name()]);
        let mut writes = Vec::new();
        let stopped = Cell::new(false);
        deploy(
            &candidate,
            false,
            || Ok(true),
            || {
                stopped.set(true);
                Ok(())
            },
            || {
                assert!(stopped.replace(false));
                Ok(())
            },
            |r, state, staged| {
                assert!(stopped.get());
                writes.push(r);
                r.write(state, staged)
            },
        )
        .unwrap();
        assert!(!stopped.get());
        assert_eq!(writes, [key]);
        assert!(!is_stale(&candidate));
        no_writes(&candidate).unwrap();
        for untouched in &unchanged {
            untouched.check().unwrap();
        }
        rollback(&checkpoint).unwrap();
        for untouched in &unchanged {
            untouched.check().unwrap();
        }
        assert_eq!(
            fs::read_to_string(&cfg.config_file_path).unwrap(),
            "permissive = 0\n"
        );
        assert_eq!(
            fs::read_to_string(&cfg.trust_filter_conf_path).unwrap(),
            "+ /\n"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("rules.d/base.rules")).unwrap(),
            "allow perm=any all : all\n"
        );
        for path in ["local.trust", "compiled.rules", "rules.d/local.rules"] {
            assert!(!root.path().join(path).exists());
        }
        assert_eq!(
            fs::read_to_string(root.path().join("lmdb/data.mdb")).unwrap(),
            "untouched"
        );
        assert!(!is_stale(&checkpoint));
        assert_eq!(
            deployment_plan(&edit(&checkpoint, key)).unwrap(),
            [key.name()]
        );
    }
}

#[test]
fn no_op_and_reverted_edits_skip_service_and_unrelated_resources() {
    let (dir, base) = fixture();
    no_writes(&base).unwrap();
    let changed = edit(&base, Resource::Configuration);
    let reverted = config(&changed, "permissive = 0\n");
    no_writes(&reverted).unwrap();
    let both = edit(&changed, Resource::Filter);
    let only_filter = config(&both, "permissive = 0\n");
    assert_eq!(deployment_plan(&only_filter).unwrap(), ["filter"]);
    assert!(!dir.path().join("private").exists());
    deploy_app_state(&only_filter).unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("config")).unwrap(),
        "permissive = 0\n"
    );
    rollback(&base).unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("filter")).unwrap(),
        "+ /\n"
    );
}

#[test]
fn deployment_requires_spaces_between_assignment_tokens() {
    let (_dir, state) = fixture();
    for text in [
        "permissive=1",
        "permissive =1",
        "permissive= 1",
        "permissive\t=\t1",
    ] {
        let draft = config(&state, text);
        assert_eq!(draft.daemon_config.text(), text);
        assert!(no_writes(&draft).is_err());
    }
    let draft = config(&state, "  permissive   =  1  \n");
    assert_eq!(deployment_plan(&draft).unwrap(), ["configuration"]);
}

#[test]
fn configuration_plan_preserves_exact_formatting_and_line_endings() {
    let (dir, mut base) = fixture();
    assert!(no_writes(&config(&base, "permissive = 1")).is_err());
    base.daemon_version = Version::Release {
        major: 1,
        minor: 4,
        patch: 0,
    };
    let path = dir.path().join("config");
    for text in ["permissive = 0", "\n# comment  \npermissive   = 0\n\n"] {
        let draft = config(&base, text);
        assert_eq!(deployment_plan(&draft).unwrap(), ["configuration"]);
        deploy_app_state(&draft).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        rollback(&base).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "permissive = 0\n");
    }
}

#[test]
fn invalid_changed_data_is_rejected_before_service_or_backup() {
    let (dir, state) = fixture();
    for draft in [
        "permissive=bad",
        "permissive=1",
        "nice_val = 21",
        "q_size = 1\nq_size = 2",
    ] {
        let changed = config(&state, draft);
        let error = no_writes(&changed).unwrap_err().to_string();
        assert!(error.contains("Invalid configuration. Line"), "{error}");
        assert!(deployment_plan(&changed).is_err());
    }
    assert!(no_writes(&state.apply_trust_filter_changes(FilterChanges::default())).is_err());
    assert!(no_writes(&state.apply_rule_changes(RuleChanges::default())).is_err());
    fs::write(dir.path().join("local.trust"), "/bad row\n").unwrap();
    let mut incomplete = state.clone();
    incomplete.history = History::capture(&state.config.system, false);
    incomplete.history.initialize(&incomplete).unwrap();
    assert!(no_writes(&edit(&incomplete, Resource::Trust)).is_err());
    assert!(!dir.path().join("private").exists());
}

#[test]
fn changed_content_links_and_added_packages_conflict_before_service() {
    let (dir, state) = fixture();
    let cfg = dir.path().join("config");
    let candidate = edit(&state, Resource::Configuration);
    deployment_plan(&candidate).unwrap();
    fs::write(&cfg, "permissive = 1\n").unwrap();
    assert!(is_stale(&candidate));
    assert!(no_writes(&candidate).is_err());
    fs::remove_file(&cfg).unwrap();
    symlink("filter", &cfg).unwrap();
    assert!(no_writes(&candidate).is_err());
    let rules = edit(&state, Resource::Rules);
    deployment_plan(&rules).unwrap();
    fs::write(dir.path().join("rules.d/10-vendor.rules"), "new").unwrap();
    assert!(no_writes(&rules).is_err());
    assert!(!dir.path().join("private").exists());
    assert_eq!(fs::read_to_string(cfg).unwrap(), "+ /\n");
}

#[test]
fn backup_failure_prevents_writes_and_stop() {
    let (dir, base) = fixture();
    fs::write(dir.path().join("private"), "not a directory").unwrap();
    let candidate = edit(&base, Resource::Configuration);
    assert!(deploy(
        &candidate,
        false,
        || Ok(true),
        forbidden,
        forbidden,
        |_, _, _| panic!()
    )
    .is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("config")).unwrap(),
        "permissive = 0\n"
    );
}

#[test]
fn conflict_after_stop_retains_private_recovery_evidence_and_resumes_service() {
    let (dir, base) = fixture();
    let path = dir.path().join("config");
    let candidate = edit(&base, Resource::Configuration);
    let restarted = Cell::new(false);
    let result = deploy(
        &candidate,
        false,
        || Ok(true),
        || {
            fs::write(&path, "other editor")?;
            Ok(())
        },
        || {
            restarted.set(true);
            Ok(())
        },
        |_, _, _| panic!(),
    );
    let Err(Error::Recovery(_, recovery)) = result else {
        panic!("expected conflict")
    };
    assert!(restarted.get());
    assert_eq!(fs::read_to_string(path).unwrap(), "other editor");
    assert_eq!(recovery.metadata().unwrap().mode() & 0o777, 0o700);
    assert_eq!(
        fs::read_to_string(recovery.join("0")).unwrap(),
        "permissive = 0\n"
    );
    assert_eq!(recovery.join("0").metadata().unwrap().mode() & 0o777, 0o600);
    let manifest = fs::read_to_string(recovery.join("manifest")).unwrap();
    assert!(manifest.contains("absent") && manifest.contains("compiled.rules"));
    assert!(!manifest.contains("data.mdb"));
}

#[test]
fn generated_output_is_observed_after_restart_and_rollback_conflicts_on_later_drift() {
    let (dir, base) = fixture();
    let rules = edit(&base, Resource::Rules);
    let path = dir.path().join("compiled.rules");
    deploy(
        &rules,
        false,
        || Ok(true),
        || Ok(()),
        || {
            fs::write(
                &path,
                format!(
                    "## This file is automatically generated from {}\ndeny perm=any all : all\n",
                    base.config.system.rules_file_path
                ),
            )?;
            Ok(())
        },
        Resource::write,
    )
    .unwrap();
    assert!(!is_stale(&rules));
    fs::write(&path, "manual change").unwrap();
    assert!(rollback(&base).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "manual change");
}

#[test]
fn sibling_drafts_cannot_revert_a_published_edit() {
    let (dir, base) = fixture();
    let accepted = edit(&base, Resource::Configuration);
    deploy_app_state(&accepted).unwrap();
    let pending = edit(&accepted, Resource::Filter);
    let newer = config(&accepted, "permissive = 0\n");
    deploy_app_state(&newer).unwrap();
    assert!(is_stale(&pending));
    assert!(no_writes(&pending).is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("filter")).unwrap(),
        "+ /\n"
    );
    rollback(&accepted).unwrap();
    assert_eq!(deployment_plan(&accepted).unwrap(), Vec::<&str>::new());
    assert_eq!(
        deployment_plan(&edit(&accepted, Resource::Filter)).unwrap(),
        ["filter"]
    );
}

#[test]
fn only_the_previous_checkpoint_can_undo_the_latest_deployment() {
    let (dir, initial) = fixture();
    let first = edit(&initial, Resource::Configuration);
    deploy_app_state(&first).unwrap();
    let sibling = config(&first, "permissive = 0\n");
    let second = edit(&first, Resource::Filter);
    deploy_app_state(&second).unwrap();
    // Both an older revision and an unrelated draft agree on the filter.
    let current = Resource::Filter
        .source(&second.config.system, false)
        .read()
        .unwrap();
    assert!(rollback(&initial).is_err());
    assert!(rollback(&sibling).is_err());
    current.check().unwrap();
    rollback(&first).unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("filter")).unwrap(),
        "+ /\n"
    );
    assert!(!is_stale(&first));
}

#[test]
fn restart_failure_must_not_turn_a_retry_into_a_successful_no_op() {
    let (_dir, base) = fixture();
    let candidate = edit(&base, Resource::Configuration);
    let result = deploy(
        &candidate,
        false,
        || Ok(true),
        || Ok(()),
        || Err(io::Error::other("restart failed").into()),
        Resource::write,
    );
    let Err(Error::Recovery(_, recovery)) = result else {
        panic!("expected recovery location")
    };
    assert!(recovery.join("manifest").is_file());
    assert!(is_stale(&candidate));
    assert!(deployment_plan(&candidate).is_err());
    assert!(no_writes(&candidate).is_err());
}

#[test]
fn guard_compiler_targets_before_stopping_for_an_unrelated_edit() {
    let (dir, mut base) = fixture();
    let compiled = dir.path().join("compiled.rules");
    fs::write(&compiled, "existing output").unwrap();
    fs::hard_link(&compiled, dir.path().join("alias")).unwrap();
    base.history = History::capture(&base.config.system, false);
    base.history.initialize(&base).unwrap();
    let candidate = edit(&base, Resource::Configuration);
    assert!(deploy(
        &candidate,
        false,
        || Ok(true),
        forbidden,
        forbidden,
        |_, _, _| panic!()
    )
    .is_err());
    assert!(!dir.path().join("private").exists());
    // The inactive path has no compilation side effects.
    deploy_app_state(&candidate).unwrap();
    assert_eq!(fs::read_to_string(compiled).unwrap(), "existing output");
}

#[test]
fn editing_trust_cannot_drop_a_partial_record_or_target_the_database() {
    let (dir, mut base) = fixture();
    let trust = dir.path().join("local.trust");
    let line = format!("/opt/example 1 {}", "f".repeat(64));
    fs::write(&trust, &line).unwrap();
    base.trust_db.put(fapolicy_trust::db::Rec::from_source(
        fapolicy_trust::parse::trust_record(&line).unwrap(),
        TrustSource::Ancillary,
    ));
    base.history = History::capture(&base.config.system, false);
    base.history.initialize(&base).unwrap();
    assert!(no_writes(&edit(&base, Resource::Trust)).is_err());
    assert_eq!(fs::read_to_string(trust).unwrap(), line);
    let mut candidate = edit(&base, Resource::Configuration);
    candidate.config.system.config_file_path =
        dir.path().join("lmdb/data.mdb").display().to_string();
    assert!(no_writes(&candidate).is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("lmdb/data.mdb")).unwrap(),
        "untouched"
    );
}

#[test]
fn partial_publications_leave_the_manifest_and_original_bytes_available() {
    let (dir, base) = fixture();
    let cfg = dir.path().join("config");
    let edited = edit(&edit(&base, Resource::Configuration), Resource::Filter);
    let result = deploy(
        &edited,
        false,
        || Ok(false),
        forbidden,
        forbidden,
        |key, state, staged| {
            if key == Resource::Filter {
                return Err(io::Error::other("write failed").into());
            }
            key.write(state, staged)
        },
    );
    let Err(Error::Recovery(_, recovery)) = result else {
        panic!("expected recovery location")
    };
    assert_ne!(fs::read_to_string(cfg).unwrap(), "permissive = 0\n");
    assert!(is_stale(&base));
    assert_eq!(
        fs::read_to_string(recovery.join("0")).unwrap(),
        "permissive = 0\n"
    );
    assert_eq!(fs::read_to_string(recovery.join("1")).unwrap(), "+ /\n");
    assert!(recovery.join("manifest").is_file());
}

#[test]
fn failed_trust_reads_return_an_error_without_a_partial_draft() {
    let (dir, base) = fixture();
    let mut changes = TrustChanges::default();
    changes.add(&base.config.system.config_file_path);
    changes.add(dir.path().join("removed").to_str().unwrap());
    assert!(base.try_apply_trust_changes(changes).is_err());
    assert!(base.trust_db.is_empty());
    no_writes(&base).unwrap();
}

#[test]
fn worker_limit_failure_prevents_writes_and_service_stop() {
    let (dir, mut state) = fixture();
    state.daemon_version = Version::Release {
        major: 2,
        minor: 0,
        patch: 3,
    };
    let text = "decision_threads = 4\n";
    assert!(deployment_plan(&config(&state, text)).is_ok());
    state.worker_limits = Some(fapolicy_daemon::conf::WorkerLimits {
        online_cpus: Some(2),
        max_open_files: Some(65536),
        memory_budget: Some(1 << 30),
    });
    let draft = config(&state, text);
    assert!(deployment_plan(&draft)
        .unwrap_err()
        .to_string()
        .contains("CPU count of 2"));
    assert!(no_writes(&draft).is_err());
    assert!(!dir.path().join("private").exists());
}

#[test]
fn snapshot_tracks_nested_trust_inputs_and_target_exclusions() {
    let (dir, state) = fixture();
    let tree = dir.path().join("trust.d");
    let nested = tree.join("vendor");
    fs::create_dir(&nested).unwrap();
    let fragment = nested.join("team");
    fs::write(&fragment, "").unwrap();
    symlink("team", nested.join("alias.trust")).unwrap();
    let temporary = tree.join(".fapolicyd-tmp-123abc");
    let snapshot = |skip| {
        Resource::Trust
            .source(&state.config.system, skip)
            .read()
            .unwrap()
    };
    let original = snapshot(true);
    let older = snapshot(false);
    assert_eq!(original.paths().count(), 2); // optional primary and team
    assert!(original.paths().any(|p| p == &fragment));
    fs::write(&temporary, "partial").unwrap();
    original.check().unwrap();
    assert!(older.check().is_err());
    fs::write(&fragment, "updated").unwrap();
    assert!(original.check().is_err());
}

#[test]
fn unsafe_snapshot_is_reported_even_if_linked_primary_is_readable() {
    let (dir, mut state) = fixture();
    fs::write(dir.path().join("real"), "").unwrap();
    symlink("real", dir.path().join("local.trust")).unwrap();
    state.history = History::capture(&state.config.system, false);
    state.history.initialize(&state).unwrap();
    assert!(trust_source_errors(&state)
        .iter()
        .any(|m| m.contains("local.trust")));
    assert!(no_writes(&edit(&state, Resource::Trust)).is_err());
    assert!(dir.path().join("local.trust").is_symlink());
}

#[test]
fn filter_source_precedence_and_explicit_override() {
    let dir = tempdir().unwrap();
    let current = dir.path().join("fapolicyd-filter.conf");
    let current = current.to_str().unwrap();
    let legacy = dir.path().join("rpm-filter.conf");
    fs::write(current, "+ /\n").unwrap();
    assert_eq!(preferred_filter_path(current), current);
    fs::write(&legacy, " + /invalid\n").unwrap();
    assert_eq!(Path::new(&preferred_filter_path(current)), legacy);
    let db = fapolicy_trust::filter::read::file(&preferred_filter_path(current)).unwrap();
    assert_eq!(db.text(), " + /invalid\n");
    assert!(!db.is_valid());

    let settings = dir.path().join("config.toml");
    fs::write(&settings, format!("trust_filter_conf_path = '{current}'\n")).unwrap();
    let cfg: Config = confy::load_path(&settings).unwrap();
    assert_eq!(cfg.trust_filter_conf_path, current);
    assert_eq!(
        Resource::Filter.source(&cfg, false),
        Source::File(current.into())
    );
    fs::remove_file(current).unwrap();
    assert_eq!(Path::new(&preferred_filter_path(current)), legacy);
}

#[test]
fn only_changed_filter_bytes_are_written_and_restored() {
    let (dir, base) = fixture();
    let change = |text| {
        let mut filter = FilterChanges::default();
        filter.set(text).unwrap();
        base.apply_trust_filter_changes(filter)
    };
    no_writes(&change("+ /\n")).unwrap();
    let error = no_writes(&change("+ /\n  - usr/")).unwrap_err();
    assert!(error.to_string().contains("Line 2:"));
    assert!(!dir.path().join("private").exists());
    for text in ["+ /", "+ /\n\n", "  # keep\r\n+\t/\r\n - usr/"] {
        let draft = change(text);
        assert_eq!(deployment_plan(&draft).unwrap(), ["filter"]);
        deploy_app_state(&draft).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("filter")).unwrap(), text);
        rollback(&base).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("filter")).unwrap(),
            "+ /\n"
        );
    }
}

fn rules_edit(state: &State, text: &str) -> State {
    let mut changes = RuleChanges::default();
    changes.set(text).unwrap();
    state.apply_rule_changes(changes)
}

fn reload_rules(state: &mut State) {
    state.rules_db =
        fapolicy_rules::read::load_rules_db(&state.config.system.rules_file_path).unwrap();
    state.history = History::capture(&state.config.system, false);
    state.history.initialize(state).unwrap();
}

#[test]
fn native_errors_and_timeouts_precede_backups_and_service_stop() {
    let (root, base) = fixture();
    let draft = rules_edit(&base, "[local.rules]\n# header\n\ndeny perm=any all : all");
    for kind in [io::ErrorKind::InvalidData, io::ErrorKind::TimedOut] {
        let err = deploy_checked(
            &draft,
            false,
            || Ok(true),
            forbidden,
            forbidden,
            Resource::write,
            |bytes| {
                assert_eq!(bytes, draft.rules_db.compiled().unwrap());
                Err(io::Error::new(kind, "rules: line:2: candidate rejected"))
            },
        )
        .unwrap_err();
        assert!(err
            .to_string()
            .contains("local.rules:3: rules: line:2: candidate rejected"));
        assert!(!root.path().join("private").exists());
        assert!(!is_stale(&base));
    }
}

#[test]
fn changed_input_or_legacy_shadow_invalidates_the_native_check() {
    for path in ["rules.d/base.rules", "fapolicyd.rules"] {
        let (root, base) = fixture();
        let draft = edit(&base, Resource::Rules);
        let error = deploy_checked(
            &draft,
            false,
            || Ok(true),
            forbidden,
            forbidden,
            Resource::write,
            |_| {
                fs::write(root.path().join(path), "updated elsewhere")?;
                Ok(None)
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("conflict"));
        assert!(!root.path().join("private").exists());
        assert_eq!(
            fs::read(root.path().join(path)).unwrap(),
            b"updated elsewhere"
        );
    }
}

#[test]
fn local_grammar_blocks_invalid_sets_and_unsupported_features() {
    let (root, mut base) = fixture();
    base.daemon_version = Version::Release {
        major: 1,
        minor: 4,
        patch: 0,
    };
    for text in [
        "%ids=0,\nallow perm=open all : all",
        "%languages=text/plain\n%languages+=text/x-test\nallow perm=open all : all",
    ] {
        let draft = rules_edit(&base, text);
        assert_eq!(pending_resources(&draft).unwrap(), ["rules"]);
        assert!(deployment_plan(&draft).is_err());
        assert!(no_writes(&draft).is_err());
        assert!(!root.path().join("private").exists());
    }
}

#[test]
fn changed_fragments_are_staged_and_rollback_checks_original_bytes() {
    use std::os::unix::fs::PermissionsExt;
    let (root, mut base) = fixture();
    let dir = root.path().join("rules.d");
    let vendor = dir.join("base.rules");
    let local = dir.join("local.rules");
    fs::write(dir.join(".hidden.rules"), "private").unwrap();
    fs::write(&local, "# header\nallow perm=any all : all").unwrap();
    fs::set_permissions(&local, fs::Permissions::from_mode(0o640)).unwrap();
    let inode = |p: &Path| fs::metadata(p).unwrap().ino();
    let vendor_ino = inode(&vendor);
    let old_ino = inode(&local);
    reload_rules(&mut base);
    let draft = rules_edit(
        &base,
        &base
            .rules_db
            .editor_text()
            .replace("# header\nallow", "# header\ndeny"),
    );
    let expected = draft.rules_db.compiled().unwrap();
    deploy_checked(
        &draft,
        false,
        || Ok(false),
        forbidden,
        forbidden,
        Resource::write,
        |bytes| {
            assert_eq!(bytes, expected);
            Ok(Some("No --check-rules".into()))
        },
    )
    .unwrap();
    assert!(rules_publication_warning(&draft)
        .unwrap()
        .unwrap()
        .contains("--check-rules"));
    assert!(pending_resources(&draft).unwrap().is_empty());
    assert_eq!(
        fs::read(root.path().join("compiled.rules")).unwrap(),
        expected
    );
    assert_eq!(
        fs::read(&local).unwrap(),
        b"# header\ndeny perm=any all : all"
    );
    assert_eq!(local.metadata().unwrap().mode() & 0o777, 0o640);
    assert_ne!(inode(&local), old_ino);
    assert_eq!(inode(&vendor), vendor_ino);
    assert_eq!(fs::read(dir.join(".hidden.rules")).unwrap(), b"private");
    deploy_checked(
        &base,
        true,
        || Ok(false),
        forbidden,
        forbidden,
        Resource::write,
        |bytes| {
            assert_eq!(bytes, base.rules_db.compiled().unwrap());
            Ok(None)
        },
    )
    .unwrap();
    assert_eq!(
        fs::read(&local).unwrap(),
        b"# header\nallow perm=any all : all"
    );
    assert!(!root.path().join("compiled.rules").exists());
    assert_eq!(inode(&vendor), vendor_ino);
    assert_eq!(rules_publication_warning(&base).unwrap(), None);
}

#[test]
fn native_recompilation_must_match_the_entire_candidate() {
    let (root, base) = fixture();
    let draft = edit(&base, Resource::Rules);
    let err = deploy_checked(
        &draft,
        false,
        || Ok(true),
        || Ok(()),
        || {
            fs::write(
                root.path().join("compiled.rules"),
                base.rules_db.compiled()?,
            )?;
            Ok(())
        },
        Resource::write,
        |_| Ok(None),
    )
    .unwrap_err();
    assert!(err.to_string().contains("conflict"));
    assert!(is_stale(&draft));
}

#[test]
fn refuse_shadowed_fragments_but_support_standalone_legacy_file() {
    let (root, mut base) = fixture();
    let legacy = root.path().join("fapolicyd.rules");
    fs::write(&legacy, "allow perm=any all : all").unwrap();
    reload_rules(&mut base);
    let text = "[fapolicyd.rules]\n# legacy\ndeny perm=any all : all";
    assert!(no_writes(&rules_edit(&base, text))
        .unwrap_err()
        .to_string()
        .contains("Conflicting"));
    fs::remove_file(root.path().join("rules.d/base.rules")).unwrap();
    reload_rules(&mut base);
    let draft = rules_edit(&base, text);
    deploy_checked(
        &draft,
        false,
        || Ok(false),
        forbidden,
        forbidden,
        Resource::write,
        |bytes| {
            assert_eq!(bytes, b"# legacy\ndeny perm=any all : all");
            Ok(None)
        },
    )
    .unwrap();
    assert_eq!(
        fs::read(&legacy).unwrap(),
        b"# legacy\ndeny perm=any all : all"
    );
    assert!(!root.path().join("compiled.rules").exists());
    assert_eq!(
        fs::read_dir(root.path().join("rules.d")).unwrap().count(),
        0
    );
}

#[test]
fn no_fragments_leaves_compiled_output_untouched() {
    let (root, mut base) = fixture();
    let compiled = root.path().join("compiled.rules");
    fs::write(&compiled, "allow perm=any all : all").unwrap();
    fs::remove_file(root.path().join("rules.d/base.rules")).unwrap();
    reload_rules(&mut base);
    let draft = edit(&base, Resource::Rules);
    assert!(no_writes(&draft)
        .unwrap_err()
        .to_string()
        .contains("No source fragments"));
    assert_eq!(fs::read(compiled).unwrap(), b"allow perm=any all : all");
    assert!(!root.path().join("private").exists());
}

#[test]
fn only_check_changed_live_configuration_and_preserve_the_draft() {
    let (_tmp, state) = fixture();
    let text = "# exact draft\npermissive = 1\n";
    let mut draft = config(&state, text);
    let changes = plan(&draft, &draft.history.lock().unwrap(), false).unwrap();
    preflight_config(&draft, &changes, |_| panic!("offline draft")).unwrap();
    draft.config.system.config_file_path = fapolicy_daemon::fapolicyd::CONFIG_FILE_PATH.into();
    preflight_config(&draft, &[], |_| panic!("unchanged")).unwrap();
    preflight_config(&draft, &changes, |bytes| {
        assert_eq!(bytes, text.as_bytes());
        Ok(())
    })
    .unwrap();
    let rejection = preflight_config(&draft, &changes, |_| {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unknown account",
        ))
    })
    .unwrap_err();
    assert!(rejection.to_string().contains("unknown account"));
    assert_eq!(draft.daemon_config.text(), text);
    assert_eq!(
        fs::read_to_string(&state.config.system.config_file_path).unwrap(),
        "permissive = 0\n"
    );
}

#[test]
fn trust_diagnostics_are_available_during_publication() {
    let (_dir, mut state) = fixture();
    state
        .history
        .unavailable
        .insert(Resource::Trust, "unreadable fragment".into());
    let (send, recv) = std::sync::mpsc::channel();
    let journal = state.history.lock().unwrap();
    let reader = state.clone();
    let worker = std::thread::spawn(move || send.send(trust_source_errors(&reader)));
    let result = recv.recv_timeout(std::time::Duration::from_secs(2));
    drop(journal);
    worker.join().unwrap().unwrap();
    assert_eq!(result.unwrap(), ["unreadable fragment"]);
}
