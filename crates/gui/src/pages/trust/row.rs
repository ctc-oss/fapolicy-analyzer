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

//! One row of a trust file list (the Python `_row_data` tuple).

use std::cmp::Ordering;
use std::path::Path;
use std::rc::Rc;
use std::time::UNIX_EPOCH;

use gtk::glib;
use gtk::subclass::prelude::*;

use crate::trust::changes::{ChangeMark, PendingTrustChanges};
use crate::trust::{TrustEntry, TrustKind, TrustStatus};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowData {
    pub path: String,
    pub status: TrustStatus,
    /// Last modified, seconds since the epoch; `None` when missing.
    pub mtime: Option<u64>,
    pub mtime_text: String,
    pub change: Option<ChangeMark>,
    /// The trust entry; `None` for a pending delete, which is no longer in the
    /// (changed) database but is still listed so it can be reviewed.
    pub entry: Option<Rc<TrustEntry>>,
}

impl RowData {
    pub fn from_entry(entry: Rc<TrustEntry>, pending: &PendingTrustChanges, clock: &Clock) -> Self {
        let mtime = entry.last_modified();
        RowData {
            path: entry.path.clone(),
            status: entry.status,
            mtime,
            mtime_text: clock.format(mtime),
            change: pending.mark(&entry.path),
            entry: Some(entry),
        }
    }

    /// A path a pending changeset deletes. Status reflects only whether the file
    /// exists (`d` or `u`), as in `AncillaryTrustFileList.load_store`.
    pub fn pending_delete(path: &str, clock: &Clock) -> Self {
        let mtime = Path::new(path)
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        let status = if Path::new(path).is_file() {
            TrustStatus::Discrepancy
        } else {
            TrustStatus::Unknown
        };
        RowData {
            path: path.to_string(),
            status,
            mtime,
            mtime_text: clock.format(mtime),
            change: Some(ChangeMark::Delete),
            entry: None,
        }
    }

    pub fn is_pending_delete(&self) -> bool {
        self.entry.is_none()
    }

    /// "Trust" applies to files whose contents no longer match (status `d`).
    pub fn is_trustable(&self) -> bool {
        self.status == TrustStatus::Discrepancy
    }

    /// "Untrust" applies to trusted entries and to missing ones that are still in
    /// the database (a pending delete cannot be deleted again).
    pub fn is_untrustable(&self) -> bool {
        match self.status {
            TrustStatus::Trusted => true,
            TrustStatus::Unknown => !self.is_pending_delete(),
            TrustStatus::Discrepancy => false,
        }
    }

    pub fn style(&self, kind: TrustKind) -> RowStyle {
        RowStyle::of(kind, self.status, self.is_pending_delete())
    }
}

/// How a row is drawn: trust column markup and the class for the other cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowStyle {
    pub markup: &'static str,
    pub css_class: &'static str,
}

impl RowStyle {
    /// Same colors as `__status_markup` in the Python lists. The system list has
    /// no separate unknown style; it falls into the discrepancy branch.
    pub fn of(kind: TrustKind, status: TrustStatus, pending_delete: bool) -> RowStyle {
        const TRUSTED: &str = "<b><u>T</u></b> / D";
        const DISCREPANCY: &str = "T / <b><u>D</u></b>";
        if pending_delete {
            return RowStyle {
                markup: "T/D",
                css_class: "trust-plain",
            };
        }
        match (status, kind) {
            (TrustStatus::Trusted, _) => RowStyle {
                markup: TRUSTED,
                css_class: "trust-trusted",
            },
            (TrustStatus::Unknown, TrustKind::Ancillary) => RowStyle {
                markup: "T / D",
                css_class: "trust-unknown",
            },
            (TrustStatus::Discrepancy, _) | (TrustStatus::Unknown, TrustKind::System) => RowStyle {
                markup: DISCREPANCY,
                css_class: "trust-discrepancy",
            },
        }
    }
}

/// Formats modification times relative to today, like `epoch_to_string`:
/// a time of day for files changed since local midnight, otherwise a date.
pub struct Clock {
    midnight: i64,
}

impl Clock {
    pub fn now() -> Clock {
        let midnight = glib::DateTime::now_local()
            .and_then(|now| {
                glib::DateTime::from_local(now.year(), now.month(), now.day_of_month(), 0, 0, 0.0)
            })
            .map(|m| m.to_unix())
            .unwrap_or(0);
        Clock { midnight }
    }

    #[cfg(test)]
    fn with_midnight(midnight: i64) -> Clock {
        Clock { midnight }
    }

    pub fn format(&self, mtime: Option<u64>) -> String {
        let Some(secs) = mtime.and_then(|s| i64::try_from(s).ok()) else {
            return crate::i18n::tr("Missing");
        };
        let pattern = if secs >= self.midnight {
            "%H:%M:%S"
        } else {
            "%Y-%m-%d"
        };
        glib::DateTime::from_unix_local(secs)
            .and_then(|t| t.format(pattern))
            .map(|s| s.to_string())
            .unwrap_or_default()
    }
}

/// Column sort orders.
pub mod order {
    use super::*;

    pub fn status(a: &RowData, b: &RowData) -> Ordering {
        a.status.cmp(&b.status).then_with(|| a.path.cmp(&b.path))
    }

    pub fn mtime(a: &RowData, b: &RowData) -> Ordering {
        a.mtime.cmp(&b.mtime).then_with(|| a.path.cmp(&b.path))
    }

    pub fn path(a: &RowData, b: &RowData) -> Ordering {
        a.path.cmp(&b.path)
    }

    pub fn change(a: &RowData, b: &RowData) -> Ordering {
        a.change.cmp(&b.change).then_with(|| a.path.cmp(&b.path))
    }
}

mod imp {
    use std::cell::OnceCell;

    use super::*;

    #[derive(Default)]
    pub struct TrustRow {
        pub(super) data: OnceCell<RowData>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TrustRow {
        const NAME: &'static str = "FapolicyTrustRow";
        type Type = super::TrustRow;
    }

    impl ObjectImpl for TrustRow {}
}

glib::wrapper! {
    /// List model item wrapping an immutable [`RowData`].
    pub struct TrustRow(ObjectSubclass<imp::TrustRow>);
}

impl TrustRow {
    pub fn new(data: RowData) -> TrustRow {
        let row: TrustRow = glib::Object::new();
        // a fresh object's cell is always empty
        let _ = row.imp().data.set(data);
        row
    }

    pub fn data(&self) -> &RowData {
        self.imp()
            .data
            .get()
            .expect("TrustRow is always constructed through TrustRow::new")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(status: TrustStatus, entry: bool) -> RowData {
        RowData {
            path: "/x".into(),
            status,
            mtime: None,
            mtime_text: String::new(),
            change: None,
            entry: entry.then(|| {
                Rc::new(TrustEntry {
                    path: "/x".into(),
                    size: 0,
                    hash: String::new(),
                    status,
                    actual: None,
                })
            }),
        }
    }

    #[test]
    fn trust_and_untrust_rules() {
        assert!(data(TrustStatus::Discrepancy, true).is_trustable());
        assert!(!data(TrustStatus::Trusted, true).is_trustable());

        assert!(data(TrustStatus::Trusted, true).is_untrustable());
        assert!(data(TrustStatus::Unknown, true).is_untrustable());
        // already pending deletion
        assert!(!data(TrustStatus::Unknown, false).is_untrustable());
        assert!(!data(TrustStatus::Discrepancy, true).is_untrustable());
    }

    #[test]
    fn styles_match_python_markup() {
        use TrustKind::*;
        use TrustStatus::*;
        assert_eq!(
            RowStyle::of(System, Trusted, false).css_class,
            "trust-trusted"
        );
        assert_eq!(
            RowStyle::of(System, Unknown, false).css_class,
            "trust-discrepancy"
        );
        assert_eq!(
            RowStyle::of(Ancillary, Unknown, false).css_class,
            "trust-unknown"
        );
        assert_eq!(RowStyle::of(Ancillary, Unknown, false).markup, "T / D");
        assert_eq!(
            RowStyle::of(Ancillary, Trusted, true).css_class,
            "trust-plain"
        );
    }

    #[test]
    fn mtime_today_shows_time_else_date() {
        let midnight = 1_000_000_000;
        let clock = Clock::with_midnight(midnight);
        let today = clock.format(Some(midnight as u64 + 60));
        let before = clock.format(Some(midnight as u64 - 86_400 * 3));
        assert_eq!(today.len(), "HH:MM:SS".len(), "{today}");
        assert!(today.contains(':'));
        assert_eq!(before.len(), "YYYY-MM-DD".len(), "{before}");
        assert!(before.contains('-'));
    }

    #[test]
    fn sort_orders() {
        let mut a = data(TrustStatus::Trusted, true);
        let mut b = data(TrustStatus::Unknown, true);
        a.path = "/b".into();
        b.path = "/a".into();
        assert_eq!(order::path(&a, &b), Ordering::Greater);
        assert_eq!(order::status(&a, &b), Ordering::Less);
        a.mtime = Some(5);
        assert_eq!(order::mtime(&a, &b), Ordering::Greater); // missing sorts first
    }
}
