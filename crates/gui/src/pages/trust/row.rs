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
use std::rc::Rc;

use gtk::glib;
use gtk::subclass::prelude::*;

use crate::i18n::tr;
use crate::trust::changes::{ChangeMark, PendingTrustChanges, TrustTarget};
use crate::trust::{TrustEntry, TrustKind, TrustStatus};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowData {
    // Live rows already own the path through the shared trust entry.
    deleted_path: String,
    pub source: String,
    pub status: TrustStatus,
    /// Last modified, seconds since the epoch; `None` when missing.
    pub mtime: Option<u64>,
    pub change: Option<ChangeMark>,
    /// The trust entry; `None` for a pending delete, which is no longer in the
    /// (changed) database but is still listed so it can be reviewed.
    pub entry: Option<Rc<TrustEntry>>,
}

impl RowData {
    pub fn from_entry(entry: Rc<TrustEntry>, pending: &PendingTrustChanges) -> Self {
        let mtime = entry.last_modified();
        let source = match &entry.destination {
            Some(name) => destination_label(Some(name)),
            None => entry.source_label(),
        };
        RowData {
            deleted_path: String::new(),
            source,
            status: entry.status,
            mtime,
            change: pending
                .mark(entry.path(), entry.destination.as_deref())
                .filter(|mark| *mark == ChangeMark::Add),
            entry: Some(entry),
        }
    }

    /// Deleted rows have no checker result. Never probe a former path on GTK.
    pub fn pending_delete(target: &TrustTarget) -> Self {
        RowData {
            deleted_path: target.path.clone(),
            source: destination_label(target.destination.as_deref()),
            status: TrustStatus::Unknown,
            mtime: None,
            change: Some(ChangeMark::Delete),
            entry: None,
        }
    }

    pub fn path(&self) -> &str {
        self.entry.as_ref().map_or(&self.deleted_path, |e| e.path())
    }

    /// Date formatting is only needed for cells GTK actually binds.
    pub fn mtime_text(&self) -> String {
        if self.status == TrustStatus::Missing {
            tr("Missing")
        } else {
            Clock::now().format(self.mtime)
        }
    }

    pub fn is_pending_delete(&self) -> bool {
        self.entry.is_none()
    }

    pub fn destination(&self) -> Option<&str> {
        self.entry.as_ref()?.destination.as_deref()
    }

    pub fn is_trustable(&self) -> bool {
        self.status == TrustStatus::Discrepancy
            && self.entry.as_ref().is_some_and(|entry| entry.has_check())
    }

    pub fn is_untrustable(&self) -> bool {
        self.entry.as_ref().is_some_and(|entry| match self.status {
            TrustStatus::Trusted => entry.has_check(),
            TrustStatus::Missing => entry.record.is_verifiable(),
            _ => false,
        })
    }

    pub fn style(&self, kind: TrustKind) -> RowStyle {
        RowStyle::of(kind, self.status, self.is_pending_delete())
    }
}

fn destination_label(destination: Option<&str>) -> String {
    match destination {
        Some("") => tr("Primary"),
        Some(fragment) => fragment.to_owned(),
        None => tr("Unknown"),
    }
}

/// How a row is drawn: trust column markup and the class for the other cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowStyle {
    pub markup: &'static str,
    pub css_class: &'static str,
}

impl RowStyle {
    pub fn of(_kind: TrustKind, status: TrustStatus, pending_delete: bool) -> RowStyle {
        if pending_delete {
            return RowStyle {
                markup: "?",
                css_class: "trust-plain",
            };
        }
        let (markup, css_class) = match status {
            TrustStatus::Trusted => ("<b><u>T</u></b> / D", "trust-trusted"),
            TrustStatus::Discrepancy => ("T / <b><u>D</u></b>", "trust-discrepancy"),
            TrustStatus::Missing => ("U", "trust-unknown"),
            TrustStatus::Error => ("E", "trust-unknown"),
            TrustStatus::Unknown => ("?", "trust-unknown"),
        };
        RowStyle { markup, css_class }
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
            return "—".to_owned();
        };
        let pattern = if secs >= self.midnight {
            "%H:%M:%S"
        } else {
            "%Y-%m-%d"
        };
        glib::DateTime::from_unix_local(secs)
            .and_then(|t| t.format(pattern))
            .map(|s| s.to_string())
            .unwrap_or_else(|_| "—".to_owned())
    }
}

/// Column sort orders.
pub mod order {
    use super::*;

    pub fn status(a: &RowData, b: &RowData) -> Ordering {
        a.status.cmp(&b.status).then_with(|| path(a, b))
    }

    pub fn mtime(a: &RowData, b: &RowData) -> Ordering {
        a.mtime.cmp(&b.mtime).then_with(|| path(a, b))
    }

    pub fn path(a: &RowData, b: &RowData) -> Ordering {
        a.path().cmp(b.path()).then_with(|| a.source.cmp(&b.source))
    }

    pub fn source(a: &RowData, b: &RowData) -> Ordering {
        a.source.cmp(&b.source).then_with(|| a.path().cmp(b.path()))
    }

    pub fn change(a: &RowData, b: &RowData) -> Ordering {
        a.change.cmp(&b.change).then_with(|| path(a, b))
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
        use fapolicy_trust::{
            db::Rec,
            source::TrustSource,
            stat::{Actual, Status},
            Trust,
        };
        if !entry {
            return RowData::pending_delete(&TrustTarget {
                path: "/x".into(),
                destination: Some(String::new()),
            });
        }
        let trust = Trust::new("/x", 0, &"0".repeat(64));
        let actual = Actual {
            size: 0,
            hash: trust.hash.clone(),
            last_modified: 0,
        };
        let mut record = Rec::from_source(trust.clone(), TrustSource::Ancillary);
        record.status = match status {
            TrustStatus::Trusted => Some(Status::Trusted(trust, actual)),
            TrustStatus::Discrepancy => Some(Status::Discrepancy(trust, actual)),
            TrustStatus::Missing => Some(Status::Missing(trust)),
            _ => None,
        };
        RowData::from_entry(
            Rc::new(TrustEntry {
                record,
                status,
                destination: Some(String::new()),
            }),
            &PendingTrustChanges::default(),
        )
    }

    #[test]
    fn trust_and_untrust_rules() {
        assert!(data(TrustStatus::Discrepancy, true).is_trustable());
        assert!(!data(TrustStatus::Trusted, true).is_trustable());

        assert!(data(TrustStatus::Trusted, true).is_untrustable());
        assert!(data(TrustStatus::Missing, true).is_untrustable());
        for status in [TrustStatus::Unknown, TrustStatus::Error] {
            assert!(!data(status, true).is_untrustable());
            assert!(!data(status, true).is_trustable());
        }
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
            "trust-unknown"
        );
        assert_eq!(
            RowStyle::of(Ancillary, Unknown, false).css_class,
            "trust-unknown"
        );
        assert_eq!(RowStyle::of(Ancillary, Unknown, false).markup, "?");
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
    fn unavailable_mtime_is_distinct_from_a_missing_file() {
        let clock = Clock::with_midnight(0);
        assert_eq!(clock.format(None), "—");
        assert_eq!(clock.format(Some(u64::MAX)), "—");
        assert_eq!(data(TrustStatus::Missing, true).mtime_text(), "Missing");
    }

    #[test]
    fn duplicate_paths_sort_by_source_when_other_fields_match() {
        let mut a = data(TrustStatus::Trusted, true);
        let mut b = a.clone();
        a.source = "Primary".into();
        b.source = "site.trust".into();
        for compare in [
            order::path,
            order::source,
            order::status,
            order::mtime,
            order::change,
        ] {
            assert_eq!(compare(&a, &b), Ordering::Less);
            assert_eq!(compare(&b, &a), Ordering::Greater);
        }
    }

    #[test]
    fn sort_orders() {
        let mut a = data(TrustStatus::Trusted, true);
        let mut b = data(TrustStatus::Unknown, true);
        Rc::get_mut(a.entry.as_mut().unwrap())
            .unwrap()
            .record
            .trusted
            .path = "/b".into();
        Rc::get_mut(b.entry.as_mut().unwrap())
            .unwrap()
            .record
            .trusted
            .path = "/a".into();
        assert_eq!(order::path(&a, &b), Ordering::Greater);
        assert_eq!(order::status(&a, &b), Ordering::Less);
        a.mtime = Some(5);
        b.mtime = None;
        assert_eq!(order::mtime(&a, &b), Ordering::Greater); // missing sorts first
    }

    #[test]
    fn a_pending_delete_cannot_be_edited_again() {
        let deleted = RowData::pending_delete(&TrustTarget {
            path: "/dev/null".into(),
            destination: Some("site.trust".into()),
        });
        assert_eq!(deleted.source, "site.trust");
        assert_eq!(deleted.mtime, None);
        assert_eq!(deleted.mtime_text(), "—");
        assert_eq!(deleted.status, TrustStatus::Unknown);
        assert!(!deleted.is_trustable() && !deleted.is_untrustable());
    }
}
