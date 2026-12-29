/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::Serialize;

use fapolicy_analyzer::users::{read_groups, read_users, Group, User};
use fapolicy_daemon::conf::ops::Changeset as ConfChanges;
use fapolicy_daemon::conf::{ValidationTarget, WorkerLimits, DB as ConfDB};
use fapolicy_daemon::fapolicyd::Version;
use fapolicy_rules::db::DB as RulesDB;
use fapolicy_rules::ops::Changeset as RuleChanges;
use fapolicy_rules::read::load_rules_db;
use fapolicy_trust::db::DB as TrustDB;
use fapolicy_trust::filter::db::DB as FilterDB;
use fapolicy_trust::filter::ops::Changeset as FilterChanges;
use fapolicy_trust::ops::Changeset as TrustChanges;
use fapolicy_trust::{check, load};

use crate::cfg::{data_dir, All};
use crate::error::Error;
use crate::sys::{History, Resource};

/// Represents an immutable view of the application state.
/// Carries along the configuration that provided the state.
#[derive(Clone)]
pub struct State {
    pub(crate) history: History,
    pub config: All,
    pub trust_db: TrustDB,
    pub rules_db: RulesDB,
    pub users: Vec<User>,
    pub groups: Vec<Group>,
    pub daemon_config: ConfDB,
    pub daemon_version: Version,
    pub(crate) worker_limits: Option<WorkerLimits>,
    pub trust_filter_config: FilterDB,
}

// Match the path checks used during deployment, including redundant
// separators and "." components. Other files may describe another host.
pub(crate) fn is_local_config(path: &str) -> bool {
    std::path::absolute(path)
        .is_ok_and(|p| p == Path::new(fapolicy_daemon::fapolicyd::CONFIG_FILE_PATH))
}

impl State {
    pub fn rules_target(&self) -> fapolicy_rules::Target {
        self.daemon_version.rules_target()
    }

    pub fn empty(cfg: &All) -> State {
        State {
            history: History::default(),
            config: cfg.clone(),
            trust_db: TrustDB::default(),
            rules_db: RulesDB::default(),
            users: vec![],
            groups: vec![],
            daemon_config: ConfDB::default(),
            worker_limits: None,
            daemon_version: fapolicy_daemon::version(),
            trust_filter_config: FilterDB::default(),
        }
    }

    pub fn load(cfg: &All) -> Result<State, Error> {
        let daemon_version = fapolicy_daemon::version();
        let skip_temporary = fapolicy_daemon::version::skips_trust_temporaries(&daemon_version);
        let history = History::capture(&cfg.system, skip_temporary);
        let trust_db = load::trust_db_for(
            &PathBuf::from(&cfg.system.trust_lmdb_path),
            &PathBuf::from(&cfg.system.trust_dir_path),
            Some(&PathBuf::from(&cfg.system.trust_file_path)),
            skip_temporary,
        )?;
        let mut rules_db = load_rules_db(&cfg.system.rules_file_path)?;
        let target = daemon_version.rules_target();
        rules_db.set_compiler_version(target);
        let rules_db = rules_db.validate_for(target);
        let state = State {
            history,
            config: cfg.clone(),
            trust_db,
            rules_db,
            users: read_users()?,
            groups: read_groups()?,
            daemon_config: fapolicy_daemon::conf::from_file(&cfg.system.config_file_path)?,
            worker_limits: is_local_config(&cfg.system.config_file_path).then(WorkerLimits::local),
            daemon_version,
            trust_filter_config: fapolicy_trust::filter::read::file(
                &cfg.system.trust_filter_conf_path,
            )?,
        };
        state.history.initialize(&state)?;
        Ok(state)
    }

    /// Both the editor and publication use the selected system's observations.
    pub fn config_target(&self) -> ValidationTarget<'_> {
        ValidationTarget {
            version: &self.daemon_version,
            workers: self.worker_limits,
            ..Default::default()
        }
    }

    pub fn load_checked(cfg: &All) -> Result<State, Error> {
        let state = State::load(cfg)?;
        let trust_db = check::disk_sync(&state.trust_db)?;
        Ok(State { trust_db, ..state })
    }

    /// Apply a trust changeset to this state, results in a new immutable state
    pub fn apply_trust_changes(&self, changes: TrustChanges) -> Self {
        self.try_apply_trust_changes(changes)
            .expect("failed to apply trust changes")
    }

    /// Fallible editor entry point for trust operations that read local files.
    pub fn try_apply_trust_changes(&self, changes: TrustChanges) -> Result<Self, Error> {
        let mut next = self.edit(Resource::Trust);
        next.trust_db =
            changes.try_apply_in(next.trust_db, Path::new(&self.config.system.trust_dir_path))?;
        Ok(next)
    }

    pub fn apply_rule_changes(&self, changes: RuleChanges) -> Self {
        let mut next = self.edit(Resource::Rules);
        next.rules_db = changes.apply().clone().validate_for(self.rules_target());
        next.rules_db.inherit_target(&self.rules_db);
        next.rules_db.set_compiler_version(self.rules_target());
        next
    }

    pub fn apply_config_changes(&self, changes: ConfChanges) -> Self {
        let mut next = self.edit(Resource::Configuration);
        next.daemon_config = changes.apply().clone();
        next
    }

    pub fn apply_trust_filter_changes(&self, changes: FilterChanges) -> Self {
        let mut next = self.edit(Resource::Filter);
        next.trust_filter_config = changes.apply().clone();
        next
    }

    fn edit(&self, resource: Resource) -> Self {
        let mut next = self.clone();
        next.history.mark_edited(resource);
        next
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "data_dir")]
    pub data_dir: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            data_dir: data_dir(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_local_config;

    #[test]
    fn equivalent_system_paths_use_local_limits() {
        assert!(is_local_config("/etc/fapolicyd/fapolicyd.conf"));
        assert!(is_local_config("/etc//fapolicyd/./fapolicyd.conf"));
        assert!(!is_local_config("/tmp/etc/fapolicyd/fapolicyd.conf"));
    }
}
