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

//! Small modal prompts used by the main window.
//!
//! GTK4 has no blocking `Dialog::run()`, so these are async and resolve to the
//! user's choice. They replace unapplied_changes_dialog.glade, the restore prompt
//! in main_window.py and the trust failure dialog in splash_screen.py.

use gtk::prelude::*;

use crate::page::UnsavedChanges;
use crate::strings;

/// Close a window with Escape.
pub fn close_on_escape(window: &gtk::Window) {
    let shortcuts = gtk::ShortcutController::new();
    shortcuts.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::NamedAction::new("window.close")),
    ));
    window.add_controller(shortcuts);
}

/// Ask a two-button question; resolves to `true` when the affirmative button is chosen.
/// Escape or closing the dialog counts as the negative answer.
pub async fn confirm(
    parent: &impl IsA<gtk::Window>,
    title: &str,
    detail: &str,
    negative: &str,
    affirmative: &str,
) -> bool {
    let dialog = gtk::AlertDialog::builder()
        .modal(true)
        .message(title)
        .detail(detail.trim())
        .buttons([negative, affirmative])
        .cancel_button(0)
        .default_button(1)
        .build();
    matches!(dialog.choose_future(Some(parent)).await, Ok(1))
}

/// "There are unapplied changes." Resolves to `true` to discard them and continue.
pub async fn discard_unapplied_changes(parent: &impl IsA<gtk::Window>) -> bool {
    confirm(
        parent,
        &strings::unapplied_changes_title(),
        &strings::unapplied_changes_text(),
        &strings::cancel(),
        &strings::ok(),
    )
    .await
}

/// Leaving a page with unsaved edits. Resolves to `true` to navigate anyway.
pub async fn discard_unsaved_page(parent: &impl IsA<gtk::Window>, kind: UnsavedChanges) -> bool {
    let text = match kind {
        UnsavedChanges::Rules => strings::unsaved_rules_navigate_text(),
        UnsavedChanges::Config | UnsavedChanges::Filter => strings::unsaved_config_navigate_text(),
    };
    confirm(
        parent,
        &strings::unsaved_dialog_title(),
        &text,
        &strings::cancel(),
        &strings::ok(),
    )
    .await
}

/// "Prior Session Detected". Resolves to `true` to restore it now.
pub async fn restore_prior_session(parent: &impl IsA<gtk::Window>) -> bool {
    confirm(
        parent,
        &strings::prior_session_title(),
        &strings::autosave_action_dialog_text(),
        &strings::no(),
        &strings::yes(),
    )
    .await
}

/// The trust database or rules could not be loaded. Resolves when dismissed.
pub async fn trust_db_read_failure(parent: Option<&gtk::Window>) {
    let dialog = gtk::AlertDialog::builder()
        .modal(true)
        .message(strings::trust_db_read_failure_title())
        .detail(strings::trust_db_read_failure_text().trim())
        .buttons([strings::ok()])
        .build();
    // Any outcome (OK, Escape, closed) just means "dismissed".
    let _ = dialog.choose_future(parent).await;
}
