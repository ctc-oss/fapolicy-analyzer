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

//! User-facing strings used by the main window.
//!
//! The msgids are copied byte-for-byte from `fapolicy_analyzer/ui/strings.py`
//! (including their odd leading/trailing whitespace) so the existing `.po`
//! catalogs keep matching. Display code trims where the layout needs it.

use crate::i18n::tr;

pub fn open_file_label() -> String {
    tr("Open File")
}

pub fn save_as_file_label() -> String {
    tr("Save As...")
}

pub fn fa_session_files_filter_label() -> String {
    tr("FA Session files")
}

pub fn any_files_filter_label() -> String {
    tr("Any files")
}

pub fn fapd_start_error() -> String {
    tr("On-line fapolicyd start failed")
}

pub fn fapd_stop_error() -> String {
    tr("On-line fapolicyd stop failed")
}

pub fn autosave_action_dialog_text() -> String {
    tr("\n        Restore your prior session now?\n\n    Yes: Immediately loads your prior session\n\n    No: Continue starting fapolicy-analyzer.\n\n        Your prior session will still be available\n        and can be loaded at any point during\n        this current session by invoking 'Restore'\n        under the 'File' menu.\n\n        ")
}

pub fn autosave_restore_error() -> String {
    tr("An error occurred trying to restore a prior autosaved edit session")
}

pub fn session_open_error(file: &str) -> String {
    // msgid keeps the Python f-string placeholder so the catalog entry matches
    tr("An error occurred trying to open the session file, {self.strSessionFilename}")
        .replace("{self.strSessionFilename}", file)
}

pub fn session_save_error(file: &str) -> String {
    tr("An error occurred trying to save the session file, {file}").replace("{file}", file)
}

pub fn prior_session_title() -> String {
    tr("Prior Session Detected")
}

pub fn trust_db_read_failure_title() -> String {
    tr("Trust Database")
}

pub fn trust_db_read_failure_text() -> String {
    tr("\nThe fapolicyd trusted resources database\ncould not be opened and/or read, or the rule file(s)\nlocation is incorrectly specified in the config file.\n\nTypical reasons for this failure:\n\n1. The database does not exist or was not initialized.\n\nEither the fapolicyd daemon package has not been\ninstalled or if installed, has not been executed. The first\nexecution of the fapolicyd daemon will create and\npopulate the trust database.\n\n2. The user does not have read permission to access\nthe database directory or its contents.\n[Default: /var/lib/fapolicyd]\n\n3. The rule file(s) location is incorrectly specified in\n/etc/fapolicy-analyzer/config.toml or\n$(HOME)/.config/fapolicy-analyzer/config.toml\n\n4. The user does not have appropriate privileges to\naccess or create the log or config file.\n    ")
}

pub fn unsaved_dialog_title() -> String {
    tr("Unsaved Changes")
}

pub fn unsaved_rules_navigate_text() -> String {
    tr("You have unsaved changes to the rules. If you navigate away, your changes will be lost.\n\nWould you like to continue?")
}

pub fn unsaved_config_navigate_text() -> String {
    tr("You have unsaved changes to the config. If you navigate away, your changes will be lost.\n\nWould you like to continue?")
}

pub fn unapplied_changes_title() -> String {
    tr("Unapplied Changes")
}

pub fn unapplied_changes_text() -> String {
    // The original dialog translates its primary and secondary text separately.
    format!(
        "{}\n\n{}",
        tr("\nThere are unapplied changes."),
        tr("Your changes will be lost.")
    )
}

pub fn unsaved_deploy_text(editor: &str) -> String {
    tr("You have unsaved changes in the following editors.\n\n{editors}\n\nThese edits will stay in the editor and will be excluded from this deployment. Would you like to continue?")
        .replace("{editors}", editor)
}

pub fn deploy_success() -> String {
    tr("Changes successfully deployed.")
}

pub fn deploy_error(detail: &str) -> String {
    tr("Deployment failed. {error}").replace("{error}", detail)
}

pub fn revert_error(detail: &str) -> String {
    tr("Could not finish reverting changes. {error}").replace("{error}", detail)
}

pub fn revert_success() -> String {
    tr("Successfully reverted to the previous state.")
}

pub fn fa_archive_files_filter_label() -> String {
    tr("fapolicyd archive files")
}

/// New in the GTK4 UI: deploying can take up to 30 s while fapolicyd restarts.
pub fn deploying() -> String {
    tr("Deploying changes...")
}

/// New in the GTK4 UI: the requested pre-deploy archive could not be written.
pub fn archive_error() -> String {
    tr("The fapolicyd archive could not be saved; nothing was deployed.")
}

pub fn deploy_label() -> String {
    tr("Deploy")
}

pub fn deploy_tooltip() -> String {
    tr("Deploy Changesets")
}

pub fn yes() -> String {
    tr("Yes")
}

pub fn no() -> String {
    tr("No")
}

pub fn ok() -> String {
    tr("OK")
}

pub fn cancel() -> String {
    tr("Cancel")
}
