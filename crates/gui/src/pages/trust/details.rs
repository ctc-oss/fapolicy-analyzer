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

//! "In Database" / "On File System" / "File Trust Status" panes, replacing
//! `trust_file_details.py` and the detail text built in the trust admin classes.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::row::RowData;
use crate::i18n::tr;
use crate::trust::{TrustEntry, TrustKind, TrustStatus};

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(file = "../../../resources/ui/trust_file_details.ui")]
    pub struct TrustFileDetails {
        #[template_child]
        pub(super) in_database_view: TemplateChild<gtk::TextView>,
        #[template_child]
        pub(super) on_file_system_view: TemplateChild<gtk::TextView>,
        #[template_child]
        pub(super) trust_status_view: TemplateChild<gtk::TextView>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TrustFileDetails {
        const NAME: &'static str = "FapolicyTrustFileDetails";
        type Type = super::TrustFileDetails;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TrustFileDetails {
        fn dispose(&self) {
            self.dispose_template();
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for TrustFileDetails {}
}

glib::wrapper! {
    pub struct TrustFileDetails(ObjectSubclass<imp::TrustFileDetails>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for TrustFileDetails {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl TrustFileDetails {
    pub fn clear(&self) {
        let imp = self.imp();
        for view in [
            &*imp.in_database_view,
            &*imp.on_file_system_view,
            &*imp.trust_status_view,
        ] {
            view.buffer().set_text("");
        }
    }

    /// Render exactly the snapshot used for the selected row, even if the
    /// file changes or disappears between the check and the selection.
    pub fn show(&self, kind: TrustKind, row: &RowData) {
        if let Some(entry) = &row.entry {
            self.show_record(Some(kind), row.path(), Some(entry));
        } else {
            self.show_texts(
                &stored_text(row.path(), &row.source, None),
                &file_system_text(None),
                &tr("Pending removal"),
            );
        }
    }

    pub fn show_record(&self, kind: Option<TrustKind>, file: &str, entry: Option<&TrustEntry>) {
        let status = entry
            .and_then(|entry| entry.record.diagnostic())
            .map(str::to_owned)
            .unwrap_or_else(|| match (kind, entry) {
                (Some(kind), Some(entry)) => status_message(kind, entry.status),
                _ => tr("The trust status of this file is unknown"),
            });
        self.show_texts(
            &database_text(file, entry),
            &file_system_text(entry),
            &status,
        );
    }

    fn show_texts(&self, stored: &str, actual: &str, status: &str) {
        let imp = self.imp();
        // A soft wrap must not introduce an apparent hyphen into a digest
        // or filename. Keep a single literal-text tag in each buffer.
        for (view, text) in [
            (&*imp.in_database_view, stored),
            (&*imp.on_file_system_view, actual),
            (&*imp.trust_status_view, status),
        ] {
            let buffer = view.buffer();
            let table = buffer.tag_table();
            if table.lookup("literal").is_none() {
                table.add(
                    &gtk::TextTag::builder()
                        .name("literal")
                        .insert_hyphens(false)
                        .build(),
                );
            }
            buffer.set_text(text);
            let (start, end) = buffer.bounds();
            buffer.apply_tag_by_name("literal", &start, &end);
        }
    }
}

// Substitute once so a filename like "{source}" remains literal.
fn fields(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some((before, tail)) = rest.split_once('{') {
        out.push_str(before);
        let Some((key, after)) = tail.split_once('}') else {
            out.push('{');
            rest = tail;
            break;
        };
        if let Some((_, value)) = values.iter().find(|(name, _)| *name == key) {
            out.push_str(value);
        } else {
            out.push('{');
            out.push_str(key);
            out.push('}');
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn metadata(size: Option<u64>, algorithm: Option<&str>, hash: Option<&str>) -> String {
    let unknown = tr("Unknown");
    let size = size.map(|size| size.to_string());
    fields(
        &tr("Size: {size}\n{algorithm}: {digest}"),
        &[
            ("size", size.as_deref().unwrap_or(&unknown)),
            ("algorithm", algorithm.unwrap_or(&tr("Unknown algorithm"))),
            (
                "digest",
                hash.filter(|hash| !hash.is_empty()).unwrap_or(&unknown),
            ),
        ],
    )
}

pub(crate) fn database_text(file: &str, entry: Option<&TrustEntry>) -> String {
    let source = entry
        .map(TrustEntry::source_label)
        .unwrap_or_else(|| tr("Unknown"));
    stored_text(file, &source, entry)
}

fn stored_text(file: &str, source: &str, entry: Option<&TrustEntry>) -> String {
    if let Some(entry) = entry {
        if !entry.record.is_verifiable() {
            if let Some((_, value)) = entry.record.raw_entry() {
                let raw = format!("b'{}'", value.escape_ascii());
                return fields(
                    &tr("Key: {key}\nSource: {source}\nValue: {value}"),
                    &[("key", file), ("source", source), ("value", &raw)],
                );
            }
        }
    }
    let header = fields(
        &tr("File: {path}\nSource: {source}\n"),
        &[("path", file), ("source", source)],
    );
    header
        + &metadata(
            entry.map(|e| e.record.trusted.size),
            entry.and_then(|e| e.record.algorithm()),
            entry.map(|e| e.record.trusted.hash.as_str()),
        )
}

fn file_system_text(entry: Option<&TrustEntry>) -> String {
    let actual = entry.and_then(TrustEntry::actual);
    let mut text = metadata(
        actual.map(|a| a.size),
        entry.and_then(|e| e.record.algorithm()),
        actual.map(|a| a.hash.as_str()),
    );
    if let Some(time) = actual
        .and_then(|a| i64::try_from(a.last_modified).ok())
        .and_then(|secs| glib::DateTime::from_unix_local(secs).ok())
        .and_then(|time| time.format("%Y-%m-%d %H:%M:%S %Z").ok())
    {
        text.push_str(&tr("\nModified: {time}").replace("{time}", time.as_str()));
    }
    text
}

pub fn status_message(kind: TrustKind, status: TrustStatus) -> String {
    let msgid = match (kind, status) {
        (_, TrustStatus::Error) => "The file could not be read.",
        (_, TrustStatus::Missing) => "The file is missing.",
        (TrustKind::System, TrustStatus::Trusted) => {
            "This file is trusted in the System Trust Database."
        }
        (TrustKind::System, TrustStatus::Discrepancy) => {
            "There is a discrepancy between this file and the System Trust Database."
        }
        (TrustKind::System, TrustStatus::Unknown) => {
            "The trust status of this file is unknown in the System Trust Database."
        }
        (TrustKind::Ancillary, TrustStatus::Trusted) => {
            "This file is trusted in the Ancillary Trust Database."
        }
        (TrustKind::Ancillary, TrustStatus::Discrepancy) => {
            "There is a discrepancy between this file and the Ancillary Trust Database."
        }
        (TrustKind::Ancillary, TrustStatus::Unknown) => {
            "The trust status of this file is unknown in the Ancillary Trust Database."
        }
    };
    tr(msgid)
}

#[cfg(test)]
mod tests {
    use fapolicy_trust::{db::Rec, source::TrustSource, Trust};
    use std::path::Path;

    use super::*;

    fn checked(path: &str) -> TrustEntry {
        let record = Rec::from_source(
            Trust::new(path, 42, &"a".repeat(64)),
            TrustSource::Ancillary,
        );
        TrustEntry::checked(&record, Path::new(""))
    }

    #[test]
    fn database_text_fills_placeholders() {
        let path = "/usr/bin/{source}";
        let entry = checked(path);
        assert_eq!(
            database_text(path, Some(&entry)),
            format!(
                "File: {path}\nSource: Primary\nSize: 42\nSHA-256: {}",
                "a".repeat(64)
            )
        );
    }

    #[test]
    fn file_system_text_handles_odd_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("it's a file");
        std::fs::write(&path, b"hello").expect("write");
        let entry = checked(path.to_str().expect("UTF-8"));
        std::fs::write(&path, b"different").expect("replace");
        let text = file_system_text(Some(&entry));
        assert!(text.contains(
            "Size: 5\nSHA-256: 2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        ));
        assert!(text.contains("Modified: "));
        std::fs::remove_file(&path).expect("remove after checking");
        assert_eq!(file_system_text(Some(&entry)), text);
        let refreshed = checked(path.to_str().expect("UTF-8"));
        assert_eq!(refreshed.status, TrustStatus::Missing);
    }

    #[test]
    fn missing_file_has_no_hash() {
        let entry = checked("/no/such/file");
        assert_eq!(entry.status, TrustStatus::Missing);
        assert_eq!(
            file_system_text(Some(&entry)),
            "Size: Unknown\nSHA-256: Unknown"
        );
    }
}
