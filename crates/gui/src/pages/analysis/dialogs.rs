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

//! Dialogs of the policy analysis page: `time_select_dialog.py`,
//! `time_format_config_dlg`, `trust_reconciliation_dialog.py` and
//! `confirm_change_dialog.py`.

use std::path::Path;

use gtk::glib;
use gtk::prelude::*;

use crate::analysis::{FileTrust, TimeUnit, TimeWindow, TrustSource};
use crate::dialogs::{self, close_on_escape};
use crate::i18n::tr;
use crate::pages::trust::details::{status_message, TrustFileDetails};
use crate::trust::{TrustEntry, TrustStatus};

fn button_row(buttons: &[&gtk::Button]) -> gtk::Box {
    let row = gtk::Box::builder()
        .spacing(6)
        .halign(gtk::Align::End)
        .build();
    for button in buttons {
        row.append(*button);
    }
    row
}

fn content_box() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_start(16)
        .margin_end(16)
        .margin_top(16)
        .margin_bottom(16)
        .build()
}

/// "Time Selection": how far back to show events. `None` when cancelled.
pub async fn select_time(
    parent: &impl IsA<gtk::Window>,
    current: TimeWindow,
) -> Option<TimeWindow> {
    let amount = gtk::SpinButton::with_range(1.0, 365.0, 1.0);
    amount.set_value(f64::from(current.amount));
    amount.set_hexpand(true);
    let units: Vec<String> = ["Minutes", "Hours", "Days"].into_iter().map(tr).collect();
    let unit = gtk::DropDown::from_strings(&units.iter().map(String::as_str).collect::<Vec<_>>());
    let position = TimeUnit::ALL
        .iter()
        .position(|u| *u == current.unit)
        .unwrap_or(1);
    unit.set_selected(u32::try_from(position).unwrap_or(1));

    let inputs = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    inputs.append(&amount);
    inputs.append(&unit);

    let cancel = gtk::Button::with_label(&tr("Cancel"));
    let confirm = gtk::Button::builder()
        .label(tr("Confirm"))
        .css_classes(["suggested-action"])
        .build();
    let content = content_box();
    content.append(&inputs);
    content.append(&button_row(&[&cancel, &confirm]));

    let window = gtk::Window::builder()
        // msgid from the glade file, trailing space included
        .title(tr("Time Selection "))
        .transient_for(parent)
        .modal(true)
        .resizable(false)
        .child(&content)
        .default_widget(&confirm)
        .build();
    close_on_escape(&window);

    let (tx, rx) = async_channel::bounded::<bool>(1);
    let send = tx.clone();
    confirm.connect_clicked(move |_| {
        let _ = send.try_send(true);
    });
    let send = tx.clone();
    cancel.connect_clicked(move |_| {
        let _ = send.try_send(false);
    });
    window.connect_close_request(move |_| {
        let _ = tx.try_send(false);
        glib::Propagation::Proceed
    });
    window.present();
    let confirmed = rx.recv().await.unwrap_or(false);
    let chosen = TimeWindow {
        amount: u32::try_from(amount.value_as_int()).unwrap_or(1).max(1),
        unit: usize::try_from(unit.selected())
            .ok()
            .and_then(|i| TimeUnit::ALL.get(i).copied())
            .unwrap_or(TimeUnit::Hours),
    };
    window.destroy();
    confirmed.then_some(chosen)
}

/// "Syslog Format Check": events without times cannot be filtered by time.
pub async fn syslog_format_warning(parent: &impl IsA<gtk::Window>) {
    let dialog = gtk::AlertDialog::builder()
        .modal(true)
        .message(tr("Syslog Format Check"))
        .detail(
            tr("\nNo event time found, time filtering will not work.\nPlease update /etc/rsyslog.conf then restart the syslog service.\n\nregexp: \"RSYSLOG_TraditionalFileFormat\"\nreplace: \"RSYSLOG_FileFormat\"\n    ")
                .trim(),
        )
        .buttons([tr("OK")])
        .build();
    let _ = dialog.choose_future(Some(parent)).await;
}

/// What the reconciliation dialog asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reconcile {
    Trust,
    Untrust,
}

/// Which of Trust / Untrust the dialog offers (`set_btn_visibility`).
pub fn reconcile_choices(trust: FileTrust, db_status: Option<TrustStatus>) -> (bool, bool) {
    let trusted = db_status == Some(TrustStatus::Trusted);
    match trust.source {
        TrustSource::System => (!trusted, false),
        TrustSource::Ancillary => (!trusted, trusted),
        TrustSource::Unknown => (true, false),
    }
}

/// "In Database" text of the reconciliation dialog.
fn database_text(file: &str, entry: Option<&TrustEntry>) -> String {
    let unknown = "Unknown";
    format!(
        "{}: {file}\n{}: {}\nSHA256: {}",
        tr("FILE"),
        tr("SIZE"),
        entry.map_or_else(|| unknown.to_string(), |e| e.size.to_string()),
        entry.map_or(unknown, |e| e.hash.as_str()),
    )
}

/// "Trust Reconsiliation" for one file: its database entry, what is on disk and
/// its status, with Trust / Untrust where they apply.
pub async fn reconcile(
    parent: &impl IsA<gtk::Window>,
    file: &str,
    trust: FileTrust,
    entry: Option<TrustEntry>,
) -> Option<Reconcile> {
    let details = TrustFileDetails::default();
    details.set_size_request(560, 420);
    let status = match trust.kind() {
        Some(kind) => status_message(
            kind,
            entry.as_ref().map_or(TrustStatus::Unknown, |e| e.status),
        ),
        None => tr("The trust status of this file is unknown"),
    };
    details.show_texts(
        &database_text(file, entry.as_ref()),
        &status,
        Path::new(file),
    );

    let (can_trust, can_untrust) = reconcile_choices(trust, entry.as_ref().map(|e| e.status));
    let trust_button = gtk::Button::builder()
        .label(tr("Trust"))
        .visible(can_trust)
        .build();
    let untrust_button = gtk::Button::builder()
        .label(tr("Untrust"))
        .visible(can_untrust)
        .build();
    let cancel = gtk::Button::with_label(&tr("Cancel"));
    let content = content_box();
    content.append(&details);
    content.append(&button_row(&[&trust_button, &untrust_button, &cancel]));

    let window = gtk::Window::builder()
        // msgid from the glade file, spelling included
        .title(tr("Trust Reconsiliation"))
        .transient_for(parent)
        .modal(true)
        .child(&content)
        .build();
    close_on_escape(&window);

    let (tx, rx) = async_channel::bounded::<Option<Reconcile>>(1);
    let send = tx.clone();
    trust_button.connect_clicked(move |_| {
        let _ = send.try_send(Some(Reconcile::Trust));
    });
    let send = tx.clone();
    untrust_button.connect_clicked(move |_| {
        let _ = send.try_send(Some(Reconcile::Untrust));
    });
    let send = tx.clone();
    cancel.connect_clicked(move |_| {
        let _ = send.try_send(None);
    });
    window.connect_close_request(move |_| {
        let _ = tx.try_send(None);
        glib::Propagation::Proceed
    });
    window.present();
    let answer = rx.recv().await.unwrap_or(None);
    window.destroy();
    answer
}

/// Text of "Confirm Trust Changes" (msgids are the Python f-string templates).
pub fn trust_change_text(total: usize, additions: usize, deletions: usize) -> String {
    let plural = |count: usize| if count > 1 { "s" } else { "" };
    let changes = additions + deletions;
    let mut parts = Vec::new();
    if deletions > 0 {
        parts.push(
            tr("{deletions} file{plural(deletions)} will be untrusted.")
                .replace("{deletions}", &deletions.to_string())
                .replace("{plural(deletions)}", plural(deletions)),
        );
    }
    if additions > 0 {
        parts.push(
            tr("{additions} file{plural(additions)} will be trusted.")
                .replace("{additions}", &additions.to_string())
                .replace("{plural(additions)}", plural(additions)),
        );
    }
    if total > changes {
        let unaffected = total - changes;
        parts.push(
            tr("{total - (total_changes)} file{plural(total - (total_changes))} from the System Trust Database will be unaffected.")
                .replace("{total - (total_changes)}", &unaffected.to_string())
                .replace("{plural(total - (total_changes))}", plural(unaffected)),
        );
    }
    parts.push(tr("Do you wish to continue?"));
    parts.join(" ")
}

/// "Confirm Trust Changes" before trusting / untrusting several files.
pub async fn confirm_trust_changes(
    parent: &impl IsA<gtk::Window>,
    total: usize,
    additions: usize,
    deletions: usize,
) -> bool {
    dialogs::confirm(
        parent,
        &tr("Confirm Trust Changes"),
        &trust_change_text(total, additions, deletions),
        &tr("No"),
        &tr("Yes"),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_text() {
        assert_eq!(
            trust_change_text(5, 2, 0),
            "2 files will be trusted. 3 files from the System Trust Database will be unaffected. Do you wish to continue?"
        );
        assert_eq!(
            trust_change_text(1, 0, 1),
            "1 file will be untrusted. Do you wish to continue?"
        );
    }

    #[test]
    fn choices() {
        let at = FileTrust {
            source: TrustSource::Ancillary,
            status: TrustStatus::Trusted,
        };
        assert_eq!(
            reconcile_choices(at, Some(TrustStatus::Trusted)),
            (false, true)
        );
        assert_eq!(
            reconcile_choices(at, Some(TrustStatus::Discrepancy)),
            (true, false)
        );
        let st = FileTrust {
            source: TrustSource::System,
            ..at
        };
        assert_eq!(
            reconcile_choices(st, Some(TrustStatus::Trusted)),
            (false, false)
        );
        assert_eq!(reconcile_choices(FileTrust::UNKNOWN, None), (true, false));
    }

    #[test]
    fn database_text_unknown() {
        assert_eq!(
            database_text("/x", None),
            "FILE: /x\nSIZE: Unknown\nSHA256: Unknown"
        );
    }
}
