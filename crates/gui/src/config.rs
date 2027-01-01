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

//! The `[ui]` table of config.toml, which `fapolicy_app::cfg::All` does not model.
//!
//! The Python UI read this with tomli in `application_feature.py`.

use std::fs;
use std::path::Path;

use serde::Deserialize;
use thiserror::Error;

use crate::page::PageSelection;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("unable to locate config file: {0}")]
    Locate(#[from] fapolicy_app::error::Error),
    #[error("unable to read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("invalid config: {0}")]
    Parse(#[from] toml::de::Error),
}

#[derive(Debug, Default, Deserialize)]
struct ConfigFile {
    #[serde(default)]
    ui: UiConfig,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
pub struct UiConfig {
    /// Page shown at startup, using the Python PAGE_SELECTION values ("rules", "trust", ...)
    pub initial_view: Option<String>,
}

impl UiConfig {
    /// Read the `[ui]` table from the application config file.
    pub fn load() -> Result<UiConfig, ConfigError> {
        let path = fapolicy_app::cfg::All::config_file()?;
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Result<UiConfig, ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.display().to_string(),
            source,
        })?;
        Self::parse(&text)
    }

    fn parse(text: &str) -> Result<UiConfig, ConfigError> {
        Ok(toml::from_str::<ConfigFile>(text)?.ui)
    }

    /// The configured initial page, falling back to the rules admin page
    /// when unset or unrecognized (same default as the Python reducer).
    pub fn initial_page(&self) -> PageSelection {
        match self.initial_view.as_deref() {
            None => PageSelection::RulesAdmin,
            Some(view) => view.parse().unwrap_or_else(|_| {
                log::warn!("Invalid initial page set to {view}");
                PageSelection::RulesAdmin
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ui_table() {
        let cfg =
            UiConfig::parse("[system]\nrules_file_path = '/x'\n[ui]\ninitial_view = 'trust'\n")
                .expect("parse");
        assert_eq!(cfg.initial_page(), PageSelection::TrustDatabaseAdmin);
    }

    #[test]
    fn missing_ui_table_defaults_to_rules() {
        let cfg = UiConfig::parse("[system]\n").expect("parse");
        assert_eq!(cfg.initial_page(), PageSelection::RulesAdmin);
    }

    #[test]
    fn unknown_view_defaults_to_rules() {
        let cfg = UiConfig::parse("[ui]\ninitial_view = 'bogus'\n").expect("parse");
        assert_eq!(cfg.initial_page(), PageSelection::RulesAdmin);
    }

    #[test]
    fn invalid_toml_is_an_error() {
        assert!(UiConfig::parse("[ui\n").is_err());
    }
}
