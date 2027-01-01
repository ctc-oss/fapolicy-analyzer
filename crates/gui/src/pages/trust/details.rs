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

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::row::RowData;
use crate::i18n::tr;
use crate::trust::{TrustEntry, TrustKind, TrustStatus};

mod imp {
    use std::cell::Cell;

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
        /// Bumped per request; a file system lookup only lands if still current.
        pub(super) request: Cell<u64>,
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
        self.next_request();
        let imp = self.imp();
        for view in [
            &*imp.in_database_view,
            &*imp.on_file_system_view,
            &*imp.trust_status_view,
        ] {
            view.buffer().set_text("");
        }
    }

    /// Show the details of a row. The file system pane runs `stat` and hashes the
    /// file in the background; the Python UI did this on the main thread.
    pub fn show(&self, kind: TrustKind, row: &RowData) {
        let in_database = row.entry.as_deref().map(database_text).unwrap_or_default();
        self.show_texts(
            &in_database,
            &status_message(kind, row.status),
            Path::new(&row.path),
        );
    }

    /// Fill the panes with given database and status texts; the file system pane
    /// is computed for `path` in the background.
    pub fn show_texts(&self, in_database: &str, status: &str, path: &Path) {
        let request = self.next_request();
        let imp = self.imp();
        imp.in_database_view.buffer().set_text(in_database);
        imp.trust_status_view.buffer().set_text(status);
        imp.on_file_system_view.buffer().set_text(&tr("Loading..."));

        let path = path.to_path_buf();
        let this = self.downgrade();
        glib::spawn_future_local(async move {
            let text = gio::spawn_blocking(move || file_system_text(&path))
                .await
                .unwrap_or_default();
            if let Some(this) = this.upgrade() {
                if this.imp().request.get() == request {
                    this.imp().on_file_system_view.buffer().set_text(&text);
                }
            }
        });
    }

    fn next_request(&self) -> u64 {
        let request = self.imp().request.get() + 1;
        self.imp().request.set(request);
        request
    }
}

/// msgid kept from the Python f-string so existing translations match.
fn database_text(entry: &TrustEntry) -> String {
    tr("File: {trust.path}\nSize: {trust.size}\nSHA256: {trust.hash}")
        .replace("{trust.path}", &entry.path)
        .replace("{trust.size}", &entry.size.to_string())
        .replace("{trust.hash}", &entry.hash)
}

/// `stat` output plus the current SHA256. `stat` runs without a shell, so paths
/// with quotes or spaces are passed safely (the Python code used `getoutput`).
pub fn file_system_text(path: &Path) -> String {
    let stat = crate::analysis::details::stat(path);
    let sha = File::open(path)
        .ok()
        .filter(|f| f.metadata().is_ok_and(|m| m.is_file()))
        .and_then(|f| fapolicy_util::sha::sha256_digest(BufReader::new(f)).ok())
        .unwrap_or_default();

    tr("{fs.stat(trust.path)}\nSHA256: {fs.sha(trust.path)}")
        .replace("{fs.stat(trust.path)}", &stat)
        .replace("{fs.sha(trust.path)}", &sha)
}

pub fn status_message(kind: TrustKind, status: TrustStatus) -> String {
    let msgid = match (kind, status) {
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
    use std::io::Write;

    use super::*;

    #[test]
    fn database_text_fills_placeholders() {
        let entry = TrustEntry {
            path: "/usr/bin/ls".into(),
            size: 42,
            hash: "abc".into(),
            status: TrustStatus::Trusted,
            actual: None,
        };
        assert_eq!(
            database_text(&entry),
            "File: /usr/bin/ls\nSize: 42\nSHA256: abc"
        );
    }

    #[test]
    fn file_system_text_handles_odd_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("it's a file");
        File::create(&path)
            .and_then(|mut f| f.write_all(b"hello"))
            .expect("write");

        let text = file_system_text(&path);
        assert!(text.contains("it's a file"), "{text}");
        assert!(text
            .ends_with("SHA256: 2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"));
    }

    #[test]
    fn missing_file_has_no_hash() {
        let text = file_system_text(Path::new("/no/such/file"));
        assert!(text.ends_with("SHA256: "), "{text}");
    }
}
