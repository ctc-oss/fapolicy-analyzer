// Copyright Concurrent Technologies Corporation 2026
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Blocking planning, backup and publication. Keep the original checkpoint
//! and its shared backend journal alive through the entire decision window.

use std::path::Path;
use std::sync::Arc;

use fapolicy_app::sys;
use thiserror::Error;

use super::backup;
use super::summary::DeploySummary;
use crate::store::{Changeset, SystemState};

#[derive(Debug, Error)]
pub enum DeployError {
    #[error(transparent)]
    Transaction(#[from] sys::Error),
    #[error("{0}")]
    Archive(std::io::Error),
    #[error("The deployment plan changed. Review the pending changes and try again.")]
    Changed,
    #[error("Could not confirm restoration of all planned resources. Save your edits separately and reload the system.")]
    Unconfirmed,
    #[error(
        "The deployment worker stopped unexpectedly. Check the files and service before retrying."
    )]
    Worker,
}

/// Captured once, before showing the user what will be changed.
pub struct Plan {
    draft: Arc<SystemState>,
    checkpoint: Arc<SystemState>,
    resources: Vec<&'static str>,
}

impl Plan {
    pub fn prepare(
        draft: Arc<SystemState>,
        checkpoint: Arc<SystemState>,
    ) -> Result<Option<Self>, DeployError> {
        let resources = sys::deployment_plan(&draft)?;
        if resources.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            draft,
            checkpoint,
            resources,
        }))
    }

    pub fn summary(&self, edits: &[Changeset]) -> DeploySummary {
        DeploySummary::new(edits, &self.draft, &self.checkpoint, &self.resources)
    }

    /// Recheck after confirmation. The service transaction separately checks
    /// again under the policy lock, after any potentially slow archive work.
    pub fn publish(self, archive: Option<&Path>, stamp: &str) -> Result<Published, DeployError> {
        if sys::deployment_plan(&self.draft)? != self.resources {
            return Err(DeployError::Changed);
        }
        if let Some(path) = archive {
            backup::check_destination(path, &self.draft.config.system)
                .and_then(|()| backup::snapshot(Some(path), stamp))
                .map_err(DeployError::Archive)?;
            log::info!("Requested fapolicyd archive written to {}", path.display());
        }
        match backup::snapshot(None, stamp) {
            Ok(path) => log::info!("fapolicyd backup written to {}", path.display()),
            Err(error) => log::warn!("fapolicyd pre-deploy backup failed, continuing: {error}"),
        }
        sys::deploy_with_service(&self.draft, false)?;
        let warning = sys::rules_publication_warning(&self.draft)?;
        Ok(Published {
            plan: self,
            warning,
        })
    }
}

/// A rollback is only available after an actual, nonempty publication.
pub struct Published {
    plan: Plan,
    pub warning: Option<String>,
}

impl Published {
    /// Use the exact pre-edit snapshot. Reloading or replaying first would
    /// replace the journal that records original bytes and absent files.
    pub fn revert(self) -> Result<Option<String>, DeployError> {
        let Plan {
            checkpoint,
            draft,
            resources,
        } = self.plan;
        sys::deploy_with_service(&checkpoint, true)?;
        // A forward write of the old checkpoint used to return Ok for an
        // empty plan. A real rollback makes the exact draft pending again.
        if sys::pending_resources(&draft)? != resources {
            return Err(DeployError::Unconfirmed);
        }
        Ok(sys::rules_publication_warning(&checkpoint)?)
    }
}
