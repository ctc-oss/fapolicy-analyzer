/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use fapolicy_daemon::svc::{wait_for_service, Handle, State as ServiceState};
use fapolicy_trust::source::TrustSource;

use crate::snapshot::{backup, Snapshot, Source, StagedRules};

use serde::Deserialize;
use serde::Serialize;
use thiserror::Error;

use fapolicy_daemon::fapolicyd::{
    CONFIG_FILE_PATH, RPM_DB_PATH, RULES_FILE_PATH, TRUST_DIR_PATH, TRUST_FILE_PATH,
    TRUST_FILTER_FILE_PATH, TRUST_LMDB_PATH,
};

use crate::app::State;

#[derive(Error, Debug)]
pub enum Error {
    #[error("Deployment failed: {0}")]
    Deployment(#[from] io::Error),
    #[error("Invalid or incomplete {0}. Correct the edits or reload before deploying.")]
    Invalid(&'static str),
    #[error("{0}. Recovery files retained in {1:?}")]
    Recovery(Box<Error>, PathBuf),
    #[error("Failed to write trust; {0}")]
    WriteAncillaryFail(io::Error),
    #[error("Failed to write rules; {0}")]
    WriteRulesFail(io::Error),
    #[error("Failed to write fapolicyd.conf; {0}")]
    WriteConfFail(io::Error),
    #[error("Failed to write trust filter: {0}")]
    WriteFilterFail(io::Error),
    #[error("{0}")]
    DaemonError(#[from] fapolicy_daemon::error::Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Resource {
    Configuration,
    Filter,
    Rules,
    Trust,
}

// Origin is significant for fragments. Ignore trust check results, ordering
// of the trust hash map and system records, which no file writer owns.
type Model = Vec<(String, String)>;

impl Resource {
    fn name(self) -> &'static str {
        match self {
            Self::Configuration => "configuration",
            Self::Filter => "filter",
            Self::Rules => "rules",
            Self::Trust => "trust",
        }
    }

    fn source(self, cfg: &Config, skip_temporary: bool) -> Source {
        match self {
            Self::Configuration => Source::File(cfg.config_file_path.clone().into()),
            Self::Filter => Source::File(cfg.trust_filter_conf_path.clone().into()),
            Self::Rules
                if Path::new(&cfg.rules_file_path).is_dir()
                    || Path::new(&cfg.rules_file_path)
                        .file_name()
                        .is_some_and(|n| n == "rules.d") =>
            {
                Source::Rules(cfg.rules_file_path.clone().into())
            }
            Self::Rules => Source::File(cfg.rules_file_path.clone().into()),
            Self::Trust => Source::Trust {
                directory: cfg.trust_dir_path.clone().into(),
                primary: cfg.trust_file_path.clone().into(),
                skip_temporary,
            },
        }
    }

    fn model(self, state: &State) -> Model {
        match self {
            Self::Configuration => vec![(String::new(), state.daemon_config.text().to_owned())],
            Self::Filter => vec![(String::new(), state.trust_filter_config.text().to_owned())],
            Self::Rules => state.rules_db.source_files().to_vec(),
            Self::Trust => {
                let mut records: Model = state
                    .trust_db
                    .iter()
                    .filter_map(|(_, rec)| {
                        let origin = match &rec.source {
                            Some(TrustSource::System) => return None,
                            Some(TrustSource::DFile(path)) => path.clone(),
                            _ => String::new(),
                        };
                        Some((origin, rec.trusted.to_string()))
                    })
                    .collect();
                records.sort();
                records
            }
        }
    }

    fn validate(self, state: &State, base: &Published) -> Result<(), Error> {
        use fapolicy_daemon::conf::Line as Conf;
        let valid = match self {
            Self::Configuration => {
                if let Some(error) = state.daemon_config.publication_error(state.config_target()) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("Invalid configuration. {error}"),
                    )
                    .into());
                }
                state
                    .daemon_config
                    .iter()
                    .any(|line| matches!(line, Conf::Valid(_)))
            }
            Self::Filter => {
                if let Some(message) = state.trust_filter_config.first_error() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("Invalid filter. {message}"),
                    )
                    .into());
                }
                true
            }
            Self::Rules => {
                base.files.rule_target(&state.rules_db)?;
                if let Some(error) = state.rules_db.validation_error() {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, error).into());
                }
                state.rules_db.compiled()?;
                true
            }
            Self::Trust => {
                state.trust_db.ensure_complete()?;
                complete_trust(base)
                    && state
                        .trust_db
                        .iter()
                        .all(|(_, rec)| rec.is_system() || valid_record(&rec.trusted))
            }
        };
        if valid {
            Ok(())
        } else {
            Err(Error::Invalid(self.name()))
        }
    }

    fn destinations(
        self,
        model: &Model,
        source: &Source,
        state: &State,
    ) -> Result<Vec<PathBuf>, Error> {
        let mut files = BTreeSet::new();
        match source {
            Source::Trust {
                directory, primary, ..
            } => {
                return Ok(fapolicy_trust::write::destinations(
                    &state.trust_db,
                    directory,
                    Some(primary),
                )?);
            }
            Source::Rules(_) if state.rules_db.is_legacy() => (),
            Source::Rules(dir) => {
                for (origin, _) in model {
                    if Path::new(origin).file_name() != Some(origin.as_ref())
                        || !origin.ends_with(".rules")
                    {
                        return Err(Error::Invalid("rule file name"));
                    }
                    files.insert(dir.join(origin));
                }
            }
            Source::File(_) => (),
        }
        Ok(files.into_iter().collect())
    }

    fn write(self, state: &State, staged: Option<StagedRules>) -> Result<(), Error> {
        let cfg = &state.config.system;
        match self {
            Self::Configuration => fapolicy_daemon::conf::write::db(
                &state.daemon_config,
                Path::new(&cfg.config_file_path),
            )
            .map_err(Error::WriteConfFail),
            Self::Filter => fapolicy_trust::filter::write::db(
                &state.trust_filter_config,
                Path::new(&cfg.trust_filter_conf_path),
            )
            .map_err(Error::WriteFilterFail),
            Self::Rules => staged
                .ok_or(Error::Invalid("staged rules"))?
                .publish()
                .map_err(Error::WriteRulesFail),
            Self::Trust => fapolicy_trust::write::publish(
                &state.trust_db,
                Path::new(&cfg.trust_dir_path),
                Some(Path::new(&cfg.trust_file_path)),
            )
            .map_err(Error::WriteAncillaryFail),
        }
    }
}

fn valid_record(record: &fapolicy_trust::Trust) -> bool {
    record.path.starts_with('/')
        && !record.path.contains(['\n', '\r', '\0'])
        && record.hash.len() == 64
        && record.hash.bytes().all(|b| b.is_ascii_hexdigit())
}

// Recheck the captured inputs even for hand-built application states.
fn complete_trust(base: &Published) -> bool {
    let mut count = 0;
    for bytes in base.files.inputs() {
        let Ok(file) = fapolicy_trust::read::TrustFile::parse(bytes) else {
            return false;
        };
        count += file.records().count();
    }
    count == base.model.len()
}

struct Published {
    model: Model,
    files: Snapshot,
}

#[derive(Default)]
struct Journal {
    revision: u64,
    rules_warning: Option<String>,
    current: BTreeMap<Resource, Published>,
    previous: BTreeMap<Resource, Published>,
}

/// Immutable editor copies share only the record of what actually reached disk.
/// The intent to edit a resource stays local to that branch of the editor.
#[derive(Clone, Default)]
pub(crate) struct History {
    edited: BTreeSet<Resource>,
    // Capture errors never change. GTK must be able to read them while a
    // deployment holds the journal and the worker logs through Python.
    unavailable: BTreeMap<Resource, String>,
    skip_temporary: bool,
    revision: Arc<AtomicU64>,
    journal: Arc<Mutex<Journal>>,
}

impl History {
    pub fn capture(cfg: &Config, skip_temporary: bool) -> Self {
        let mut journal = Journal::default();
        let mut unavailable = BTreeMap::new();
        for key in [
            Resource::Configuration,
            Resource::Filter,
            Resource::Rules,
            Resource::Trust,
        ] {
            match key.source(cfg, skip_temporary).read() {
                Ok(files) => {
                    journal.current.insert(
                        key,
                        Published {
                            files,
                            model: vec![],
                        },
                    );
                }
                Err(error) => {
                    unavailable.insert(key, error.to_string());
                }
            }
        }
        Self {
            journal: Arc::new(Mutex::new(journal)),
            unavailable,
            skip_temporary,
            ..Self::default()
        }
    }

    pub fn mark_edited(&mut self, resource: Resource) {
        // Clones of one view observe its successful publication. An edit
        // creates a separate draft, so publishing a sibling cannot rebase it.
        self.revision = Arc::new(AtomicU64::new(self.revision.load(Ordering::Relaxed)));
        self.edited.insert(resource);
    }

    fn lock(&self) -> Result<MutexGuard<'_, Journal>, Error> {
        self.journal
            .lock()
            .map_err(|_| Error::Invalid("deployment history"))
    }

    pub fn initialize(&self, state: &State) -> Result<(), Error> {
        let mut journal = self.lock()?;
        for (key, published) in &mut journal.current {
            published.files.check()?;
            published.model = key.model(state);
        }
        Ok(())
    }
}

struct Change {
    key: Resource,
    model: Model,
    destinations: Vec<PathBuf>,
}

fn plan(state: &State, journal: &Journal, rollback: bool) -> Result<Vec<Change>, Error> {
    let cfg = &state.config.system;
    let mut plan = Vec::new();
    let revision = state.history.revision.load(Ordering::Relaxed);
    let keys: Vec<_> = if rollback {
        if journal.previous.is_empty() {
            return Ok(plan);
        }
        // An older checkpoint or a sibling draft can agree on the last
        // changed resource and still carry different unrelated edits.
        if revision.checked_add(1) != Some(journal.revision)
            || state.history.edited.iter().any(|key| {
                !journal.previous.contains_key(key)
                    && journal
                        .current
                        .get(key)
                        .is_none_or(|base| key.model(state) != base.model)
            })
        {
            return Err(Error::Invalid("rollback checkpoint"));
        }
        journal.previous.keys().copied().collect()
    } else {
        state.history.edited.iter().copied().collect()
    };
    for key in keys {
        if let Some(reason) = state.history.unavailable.get(&key) {
            return Err(io::Error::other(format!("Cannot deploy {}: {reason}", key.name())).into());
        }
        let base = journal
            .current
            .get(&key)
            .ok_or(Error::Invalid(key.name()))?;
        let model = key.model(state);
        if !rollback && model == base.model {
            continue;
        }
        if !rollback && revision != journal.revision {
            return Err(io::Error::other(
                "Deployment conflict. Another draft was deployed. Reload before retrying.",
            )
            .into());
        }
        let source = key.source(cfg, state.history.skip_temporary);
        let destinations = if rollback {
            let prior = &journal.previous[&key];
            if prior.model != model {
                return Err(Error::Invalid("rollback checkpoint"));
            }
            prior.files.paths().cloned().collect()
        } else {
            key.validate(state, base)?;
            key.destinations(&model, &source, state)?
        };
        base.files
            .validate(&source, Path::new(&cfg.trust_lmdb_path), &destinations)?;
        if journal.current.iter().any(|(other, published)| {
            *other != key
                && published
                    .files
                    .paths()
                    .any(|p| destinations.contains(p) || base.files.paths().any(|own| own == p))
        }) {
            return Err(Error::Invalid("overlapping deployment paths"));
        }
        base.files.check()?;
        plan.push(Change {
            key,
            model,
            destinations,
        });
    }
    Ok(plan)
}

/// A readable link can still be unsafe to publish. Include snapshot failures
/// even if every underlying record was readable.
pub fn trust_source_errors(state: &State) -> Vec<String> {
    let mut errors = state.trust_db.source_errors().to_vec();
    if let Some(message) = state.history.unavailable.get(&Resource::Trust) {
        if !errors.contains(message) {
            errors.push(message.clone());
        }
    }
    errors
}

fn preflight_config(
    state: &State,
    changes: &[Change],
    check: impl FnOnce(&[u8]) -> io::Result<()>,
) -> Result<(), Error> {
    if changes.iter().any(|c| c.key == Resource::Configuration)
        && crate::app::is_local_config(&state.config.system.config_file_path)
    {
        check(state.daemon_config.text().as_bytes())?;
    }
    Ok(())
}

/// Cheap edit intent for the toolbar. Publication independently validates
/// each model against the selected target and the original disk snapshots.
pub fn pending_resources(state: &State) -> Result<Vec<&'static str>, Error> {
    let journal = state.history.lock()?;
    Ok(state
        .history
        .edited
        .iter()
        .filter(|key| {
            journal
                .current
                .get(key)
                .is_none_or(|base| key.model(state) != base.model)
        })
        .map(|key| key.name())
        .collect())
}

pub fn rules_publication_warning(state: &State) -> Result<Option<String>, Error> {
    Ok(state.history.lock()?.rules_warning.clone())
}

pub fn deployment_plan(state: &State) -> Result<Vec<&'static str>, Error> {
    let journal = state.history.lock()?;
    let changes = plan(state, &journal, false)?;
    preflight_config(
        state,
        &changes,
        fapolicy_daemon::cli::check_config_candidate,
    )?;
    Ok(changes.iter().map(|item| item.key.name()).collect())
}

pub fn is_stale(state: &State) -> bool {
    state.history.lock().map_or(true, |journal| {
        state.history.revision.load(Ordering::Relaxed) != journal.revision
            || !state.history.unavailable.is_empty()
            || journal.current.values().any(|p| p.files.check().is_err())
    })
}

fn policy_lock() -> io::Result<std::fs::File> {
    let path = Path::new(fapolicy_daemon::fapolicyd::COMPILED_RULES_PATH);
    fapolicy_daemon::profiler::lock_policy(path.parent().unwrap())
}

pub fn deploy_app_state(state: &State) -> Result<(), Error> {
    // Direct publication can touch the live policy without restarting it.
    // Offline paths must remain usable without a local installation.
    let cfg = &state.config.system;
    let live = crate::app::is_local_config(&cfg.config_file_path)
        || std::path::absolute(&cfg.rules_file_path).is_ok_and(|p| p == Path::new(RULES_FILE_PATH));
    let _lock = live.then(policy_lock).transpose()?;
    deploy(
        state,
        false,
        || Ok(false),
        || Ok(()),
        || Ok(()),
        Resource::write,
    )
}

pub fn deploy_with_service(state: &State, rollback: bool) -> Result<(), Error> {
    // A service restart can recompile the policy even for a trust-only edit.
    // Keep this nonblocking guard through validation and any recovery.
    let _lock = policy_lock()?;
    let handle = Handle::default();
    deploy(
        state,
        rollback,
        || Ok(handle.active()?),
        || {
            handle.stop()?;
            wait_for_service(&handle, ServiceState::Inactive, 15)?;
            Ok(())
        },
        || {
            handle.start()?;
            wait_for_service(&handle, ServiceState::Active, 15)?;
            Ok(())
        },
        Resource::write,
    )
}

fn deploy(
    state: &State,
    rollback: bool,
    is_active: impl FnOnce() -> Result<bool, Error>,
    stop: impl FnOnce() -> Result<(), Error>,
    restart: impl FnOnce() -> Result<(), Error>,
    write: impl FnMut(Resource, &State, Option<StagedRules>) -> Result<(), Error>,
) -> Result<(), Error> {
    deploy_checked(
        state,
        rollback,
        is_active,
        stop,
        restart,
        write,
        fapolicy_daemon::cli::check_rules_candidate,
    )
}

fn rule_diagnostic(state: &State, error: io::Error) -> io::Error {
    // Keep the complete native message even if its format is unfamiliar.
    let detail = error.to_string();
    let line = detail.split("line").skip(1).find_map(|tail| {
        let digits = tail
            .trim_start_matches([' ', ':'])
            .split(|c: char| !c.is_ascii_digit())
            .next()?;
        digits.parse::<usize>().ok()
    });
    if let Some(number) = line {
        if let Ok(map) = state.rules_db.locations() {
            if let Some((_, origin, line, _)) =
                map.iter().find(|(compiled, ..)| *compiled == number)
            {
                return io::Error::new(error.kind(), format!("{origin}:{line}: {detail}"));
            }
        }
    }
    error
}

fn deploy_checked(
    state: &State,
    rollback: bool,
    is_active: impl FnOnce() -> Result<bool, Error>,
    stop: impl FnOnce() -> Result<(), Error>,
    restart: impl FnOnce() -> Result<(), Error>,
    mut write: impl FnMut(Resource, &State, Option<StagedRules>) -> Result<(), Error>,
    native: impl FnOnce(&[u8]) -> io::Result<Option<String>>,
) -> Result<(), Error> {
    let mut journal = state.history.lock()?;
    journal.rules_warning = None;
    let changes = plan(state, &journal, rollback)?;
    if changes.is_empty() {
        return Ok(());
    }

    // Rollback restores the captured file bytes rather than a new draft.
    if !rollback {
        preflight_config(
            state,
            &changes,
            fapolicy_daemon::cli::check_config_candidate,
        )?;
    }

    // The packaged service runs fagenrules on every start. Also protect
    // those inputs when an unrelated edit requires a restart.
    let active = is_active()?;
    let publish_rules = changes.iter().any(|change| change.key == Resource::Rules);
    let watch_rules = active && !publish_rules;
    let mut staged = None;
    let checked = if publish_rules {
        let before = &journal.current[&Resource::Rules];
        if rollback {
            Resource::Rules.validate(state, before)?;
        }
        let bytes = state.rules_db.checked_candidate(state.rules_target())?;
        let warning = native(&bytes).map_err(|e| rule_diagnostic(state, e))?;
        // The native check may have taken seconds. Do not back up or
        // publish a policy whose inputs changed during that window.
        before.files.check()?;
        let prior = rollback.then(|| &journal.previous[&Resource::Rules].files);
        staged = Some(
            before
                .files
                .stage_rules(&state.rules_db, &bytes, prior, active)?,
        );
        journal.rules_warning =
            warning.map(|reason| format!("{reason}. Rules checked with the local grammar only."));
        Some(bytes)
    } else if watch_rules {
        state.rules_db.compiled().ok()
    } else {
        None
    };
    let compilation = if watch_rules {
        let files = &journal
            .current
            .get(&Resource::Rules)
            .ok_or(Error::Invalid("rules snapshot"))?
            .files;
        let cfg = &state.config.system;
        files.validate(
            &Resource::Rules.source(cfg, state.history.skip_temporary),
            Path::new(&cfg.trust_lmdb_path),
            &[],
        )?;
        files.check()?;
        Some(files)
    } else {
        None
    };
    let copies = changes.iter().map(|change| {
        (
            &journal.current[&change.key].files,
            change.destinations.clone(),
        )
    });
    let copies = copies.chain(compilation.map(|files| (files, vec![])));
    let recovery = backup(Path::new(state.config.data_dir()), copies)?;
    let check = || -> Result<(), Error> {
        if let Some(inputs) = compilation {
            inputs.check()?;
        }
        for change in &changes {
            journal.current[&change.key].files.check()?;
        }
        Ok(())
    };
    check()?;
    if active {
        stop()?;
    }
    let publish = (|| -> Result<_, Error> {
        check()?;
        let mut published = BTreeMap::new();
        for change in &changes {
            let key = change.key;
            let before = &journal.current[&key].files;
            before.check()?;
            if key == Resource::Rules {
                if rollback {
                    staged
                        .take()
                        .ok_or(Error::Invalid("staged rules"))?
                        .publish()?;
                } else {
                    write(key, state, staged.take())?;
                }
            } else if rollback {
                journal.previous[&key].files.restore(before)?;
            } else {
                write(key, state, None)?;
            }
            let files = key
                .source(&state.config.system, state.history.skip_temporary)
                .read()?;
            if key == Resource::Rules && (active || !rollback) {
                files.verify_rules(&state.rules_db, checked.as_deref())?;
            }
            published.insert(
                key,
                Published {
                    model: change.model.clone(),
                    files,
                },
            );
        }
        Ok(published)
    })();
    let resumed = if active { restart() } else { Ok(()) };
    let mut published = publish.map_err(|error| {
        let failure = match &resumed {
            Ok(()) => error,
            Err(resume_error) => io::Error::other(format!(
                "{error}. Service restart also failed: {resume_error}"
            ))
            .into(),
        };
        Error::Recovery(Box::new(failure), recovery.clone())
    })?;
    // A failed restart leaves the previous snapshots in place. Treat the
    // newly written files as drift until the operator recovers or reloads.
    resumed.map_err(|e| Error::Recovery(Box::new(e), recovery.clone()))?;
    if active {
        let inputs = journal
            .current
            .get_mut(&Resource::Rules)
            .filter(|_| watch_rules);
        for updated in published.values_mut().chain(inputs) {
            updated
                .files
                .after_restart(checked.as_deref())
                .map_err(|e| Error::Recovery(Box::new(e.into()), recovery.clone()))?;
        }
    }
    journal.revision += 1;
    state
        .history
        .revision
        .store(journal.revision, Ordering::Relaxed);
    journal.previous.clear();
    for (key, updated) in published {
        if let Some(prior) = journal.current.insert(key, updated) {
            if !rollback {
                journal.previous.insert(key, prior);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

/// default path for the syslog log file in RH environments
const RHEL_SYSLOG_LOG_FILE_PATH: &str = "/var/log/messages";

/// host system configuration information
/// generally loaded from the XDG user configuration
#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    // rules.d path
    #[serde(default = "rules_file_path")]
    pub rules_file_path: String,

    // lmdb directory path
    #[serde(default = "trust_lmdb_path")]
    pub trust_lmdb_path: String,

    // rpmdb path
    #[serde(default = "system_trust_path")]
    pub system_trust_path: String,

    // trust.d path
    #[serde(default = "trust_dir_path")]
    pub trust_dir_path: String,

    // fapolicyd.trust path
    #[serde(default = "trust_file_path")]
    pub trust_file_path: String,

    // syslog messages file path
    #[serde(default = "syslog_file_path")]
    pub syslog_file_path: String,

    // fapolicyd.conf path
    #[serde(default = "daemon_conf_path")]
    pub config_file_path: String,

    // Resolve only omitted paths. An explicit override always wins.
    #[serde(default = "trust_filter_conf_path")]
    pub trust_filter_conf_path: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            trust_lmdb_path: TRUST_LMDB_PATH.to_string(),
            rules_file_path: RULES_FILE_PATH.to_string(),
            system_trust_path: RPM_DB_PATH.to_string(),
            trust_dir_path: TRUST_DIR_PATH.to_string(),
            trust_file_path: TRUST_FILE_PATH.to_string(),
            syslog_file_path: RHEL_SYSLOG_LOG_FILE_PATH.to_string(),
            config_file_path: CONFIG_FILE_PATH.to_string(),
            trust_filter_conf_path: trust_filter_conf_path(),
        }
    }
}

//
// private helpers for serde
//

fn trust_lmdb_path() -> String {
    TRUST_LMDB_PATH.into()
}

fn rules_file_path() -> String {
    RULES_FILE_PATH.into()
}

fn system_trust_path() -> String {
    RPM_DB_PATH.into()
}

fn trust_dir_path() -> String {
    TRUST_DIR_PATH.into()
}

fn trust_file_path() -> String {
    TRUST_FILE_PATH.into()
}

fn syslog_file_path() -> String {
    RHEL_SYSLOG_LOG_FILE_PATH.into()
}

fn daemon_conf_path() -> String {
    CONFIG_FILE_PATH.into()
}

fn trust_filter_conf_path() -> String {
    preferred_filter_path(TRUST_FILTER_FILE_PATH)
}

// Match filter_load_file(NULL). Once selected, the same path is used for
// reads, snapshots, deployment and rollback. A parse error in the legacy
// file must remain visible, even when a valid modern file exists.
fn preferred_filter_path(current: &str) -> String {
    use std::os::unix::fs::OpenOptionsExt;
    let legacy = Path::new(current).with_file_name("rpm-filter.conf");
    if std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&legacy)
        .is_ok()
    {
        legacy.to_string_lossy().into_owned()
    } else {
        current.into()
    }
}
