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

use fapolicy_app::cfg::All;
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

/// The shared loader creates a missing configuration. The preview must not
/// create a file that belongs to the Python package. Read both views of the
/// settings from the same snapshot, including any site-specific overrides.
pub fn load() -> Result<(All, UiConfig), ConfigError> {
    load_from(&All::config_file()?)
}

fn load_from(path: &Path) -> Result<(All, UiConfig), ConfigError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && fs::symlink_metadata(path)
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            return Ok((All::default(), UiConfig::default()));
        }
        Err(source) => {
            return Err(ConfigError::Read {
                path: path.display().to_string(),
                source,
            })
        }
    };
    let settings = toml::from_str(&text)?;
    let ui = UiConfig::parse(&text).unwrap_or_else(|e| {
        log::warn!("using default UI settings: {e}");
        UiConfig::default()
    });
    Ok((settings, ui))
}

impl UiConfig {
    fn parse(text: &str) -> Result<UiConfig, ConfigError> {
        Ok(toml::from_str::<ConfigFile>(text)?.ui)
    }

    /// Shared settings may name a view disabled in this particular build.
    /// Apply the same availability checks as the menu.
    pub fn initial_page(&self) -> PageSelection {
        let Some(view) = self.initial_view.as_deref() else {
            return PageSelection::RulesAdmin;
        };
        match view.parse() {
            Ok(PageSelection::AnalyzeAudit) if !crate::AUDIT_AVAILABLE => {}
            Ok(PageSelection::StatsView) if !crate::STATS_AVAILABLE => {}
            Ok(page) => return page,
            Err(_) => {}
        }
        log::warn!("Invalid or unavailable initial page set to {view}");
        PageSelection::RulesAdmin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_shared_settings_leave_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("absent/config.toml");
        let (settings, ui) = load_from(&path).unwrap();
        assert_eq!(settings.data_dir(), All::default().data_dir());
        assert_eq!(ui, UiConfig::default());
        assert!(!dir.path().join("absent").exists());
    }

    #[test]
    fn shared_settings_are_read_without_rewriting_or_repairing_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let text = "# site settings\n[system]\n[application]\ndata_dir='/site'\n[ui]\ninitial_view='trust'\n";
        fs::write(&path, text).unwrap();
        let (settings, ui) = load_from(&path).unwrap();
        assert_eq!(settings.data_dir(), "/site");
        assert_eq!(ui.initial_page(), PageSelection::TrustDatabaseAdmin);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        fs::write(&path, "[invalid").unwrap();
        assert!(load_from(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "[invalid");
    }

    #[test]
    fn broken_configuration_link_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::os::unix::fs::symlink("missing", &path).unwrap();
        assert!(matches!(load_from(&path), Err(ConfigError::Read { .. })));
        assert!(!dir.path().join("missing").exists());
    }

    #[test]
    fn startup_honors_build_features() {
        for (page, enabled) in [
            (PageSelection::AnalyzeAudit, crate::AUDIT_AVAILABLE),
            (PageSelection::StatsView, crate::STATS_AVAILABLE),
        ] {
            let ui = UiConfig {
                initial_view: Some(page.to_string()),
            };
            assert_eq!(
                ui.initial_page(),
                if enabled {
                    page
                } else {
                    PageSelection::RulesAdmin
                }
            );
        }
    }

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
