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

//! One trust database tab: file list on the left, details and actions on the
//! right. Replaces `system_trust_database_admin.py` and
//! `ancillary_trust_database_admin.py` (plus `add_file_button.py` and
//! `remove_deleted_dialog.py`).

use std::path::{Path, PathBuf};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::details::TrustFileDetails;
use super::list::TrustFileList;
use super::row::{Clock, RowData, TrustRow};
use crate::dialogs;
use crate::i18n::tr;
use crate::page::PageContext;
use crate::store::{AppState, CheckProgress};
use crate::trust::changes::PendingTrustChanges;
use crate::trust::{apply, TrustKind, TrustStatus};

/// The action buttons, which differ per database.
enum Buttons {
    System {
        add_to_ancillary: gtk::Button,
    },
    Ancillary {
        trust: gtk::Button,
        untrust: gtk::Button,
    },
}

/// What the list currently shows, to tell a new check run from more results.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Shown {
    generation: u64,
    entries: usize,
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use super::*;
    use crate::store::Subscription;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(file = "../../../resources/ui/trust_admin.ui")]
    pub struct TrustAdmin {
        #[template_child]
        pub(super) left_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) details: TemplateChild<TrustFileDetails>,
        #[template_child]
        pub(super) button_box: TemplateChild<gtk::Box>,

        pub(super) kind: Cell<Option<TrustKind>>,
        pub(super) ctx: OnceCell<PageContext>,
        pub(super) list: OnceCell<TrustFileList>,
        pub(super) buttons: OnceCell<Buttons>,
        pub(super) selection: RefCell<Vec<TrustRow>>,
        pub(super) shown: Cell<Shown>,
        pub(super) subscription: RefCell<Option<Subscription>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TrustAdmin {
        const NAME: &'static str = "FapolicyTrustAdmin";
        type Type = super::TrustAdmin;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            TrustFileDetails::ensure_type();
            klass.bind_template();
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TrustAdmin {
        fn dispose(&self) {
            self.subscription.take();
            self.selection.take();
            self.dispose_template();
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for TrustAdmin {}
}

glib::wrapper! {
    pub struct TrustAdmin(ObjectSubclass<imp::TrustAdmin>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TrustAdmin {
    pub fn new(kind: TrustKind, ctx: &PageContext) -> TrustAdmin {
        let admin: TrustAdmin = glib::Object::new();
        let imp = admin.imp();
        imp.kind.set(Some(kind));
        let _ = imp.ctx.set(ctx.clone());

        let list = TrustFileList::new(kind, kind == TrustKind::Ancillary);
        imp.left_box.append(&list);
        let this = admin.downgrade();
        list.connect_selection_changed(move |rows| {
            if let Some(this) = this.upgrade() {
                this.on_selection_changed(rows);
            }
        });
        let _ = imp.list.set(list);

        let buttons = admin.create_buttons(kind);
        let _ = imp.buttons.set(buttons);

        let this = admin.downgrade();
        let subscription = ctx.store.select(
            move |state| {
                let check = state.trust.get(kind);
                (
                    check.generation,
                    check.entries.len(),
                    check.progress.clone(),
                )
            },
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.sync_with_store();
                }
            },
        );
        imp.subscription.replace(Some(subscription));
        admin
    }

    fn kind(&self) -> TrustKind {
        self.imp().kind.get().unwrap_or(TrustKind::System)
    }

    fn ctx(&self) -> &PageContext {
        self.imp()
            .ctx
            .get()
            .expect("TrustAdmin is always constructed through TrustAdmin::new")
    }

    fn list(&self) -> &TrustFileList {
        self.imp()
            .list
            .get()
            .expect("TrustAdmin is always constructed through TrustAdmin::new")
    }

    fn create_buttons(&self, kind: TrustKind) -> Buttons {
        let button_box = &self.imp().button_box;
        let button = |label: &str| {
            let button = gtk::Button::with_label(label);
            button.set_sensitive(false);
            button_box.append(&button);
            button
        };

        match kind {
            TrustKind::System => {
                let add_to_ancillary = button(&tr("Add To Ancillary Trust Database"));
                self.on_click(&add_to_ancillary, |this| async move {
                    let paths = this.selected_paths();
                    apply::add_files(&this.ctx().store, &paths).await;
                });
                Buttons::System { add_to_ancillary }
            }
            TrustKind::Ancillary => {
                let trust = button(&tr("Trust"));
                self.on_click(&trust, |this| async move {
                    let paths = this.selected_paths();
                    apply::add_files(&this.ctx().store, &paths).await;
                });
                let untrust = button(&tr("Untrust"));
                self.on_click(
                    &untrust,
                    |this| async move { this.untrust_selected().await },
                );

                let add_file = gtk::Button::builder()
                    .icon_name("list-add")
                    .tooltip_text(tr("Add File"))
                    .valign(gtk::Align::Center)
                    .build();
                self.on_click(
                    &add_file,
                    |this| async move { this.add_files_from_disk().await },
                );
                self.list().add_action_button(&add_file);

                Buttons::Ancillary { trust, untrust }
            }
        }
    }

    /// Run an async handler on click, holding the widget only weakly.
    fn on_click<F, Fut>(&self, button: &gtk::Button, handler: F)
    where
        F: Fn(TrustAdmin) -> Fut + 'static,
        Fut: std::future::Future<Output = ()> + 'static,
    {
        let this = self.downgrade();
        let handler = std::rc::Rc::new(handler);
        button.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                let handler = std::rc::Rc::clone(&handler);
                glib::spawn_future_local(async move { handler(this).await });
            }
        });
    }

    /// Bring the list up to date with the store (the Python `on_next_system`).
    fn sync_with_store(&self) {
        let kind = self.kind();
        let ctx = self.ctx();
        let state = ctx.store.state();
        let check = state.trust.get(kind);
        let list = self.list();
        let shown = self.imp().shown.get();
        let clock = Clock::now();

        if check.generation != shown.generation {
            // A new run: rebuild, listing pending deletes first (ancillary only).
            let pending = pending_changes(kind, &state);
            let mut rows: Vec<TrustRow> = pending
                .deleted
                .iter()
                .map(|path| TrustRow::new(RowData::pending_delete(path, &clock)))
                .collect();
            let deletes = rows.len();
            rows.extend(
                check.entries.iter().map(|entry| {
                    TrustRow::new(RowData::from_entry(entry.clone(), &pending, &clock))
                }),
            );
            list.reset(&rows, check.total + deletes);
            list.set_changes_column_visible(!pending.is_empty());
            self.on_selection_changed(Vec::new());
        } else if check.entries.len() > shown.entries {
            let pending = pending_changes(kind, &state);
            let rows: Vec<TrustRow> = check.entries[shown.entries..]
                .iter()
                .map(|entry| TrustRow::new(RowData::from_entry(entry.clone(), &pending, &clock)))
                .collect();
            list.append(&rows);
        }

        self.imp().shown.set(Shown {
            generation: check.generation,
            entries: check.entries.len(),
        });
        list.set_progress(check.percent());
        list.set_loading(check.progress == CheckProgress::Running && check.entries.is_empty());
    }

    fn on_selection_changed(&self, rows: Vec<TrustRow>) {
        let imp = self.imp();
        let all =
            |pred: fn(&RowData) -> bool| !rows.is_empty() && rows.iter().all(|r| pred(r.data()));

        match imp.buttons.get() {
            Some(Buttons::System { add_to_ancillary }) => {
                add_to_ancillary.set_sensitive(all(|d| d.status != TrustStatus::Trusted));
            }
            Some(Buttons::Ancillary { trust, untrust }) => {
                trust.set_sensitive(all(RowData::is_trustable));
                untrust.set_sensitive(all(RowData::is_untrustable));
            }
            None => {}
        }

        match rows.last() {
            Some(last) => imp.details.show(self.kind(), last.data()),
            None => imp.details.clear(),
        }
        imp.selection.replace(rows);
    }

    fn selected_paths(&self) -> Vec<String> {
        self.imp()
            .selection
            .borrow()
            .iter()
            .map(|row| row.data().path.clone())
            .collect()
    }

    async fn untrust_selected(&self) {
        let paths = self.selected_paths();
        let missing = paths.iter().filter(|p| !Path::new(p).is_file()).count();
        if missing > 0 && !self.confirm_remove_missing(missing).await {
            return;
        }
        apply::delete_files(&self.ctx().store, &paths).await;
    }

    async fn confirm_remove_missing(&self, missing: usize) -> bool {
        let Some(window) = self.root().and_downcast::<gtk::Window>() else {
            return false;
        };
        // msgid kept from remove_deleted_dialog.py
        let text = tr("{len(deleted)} file{plural(len(deleted))[0]} cannot be found on disk")
            .replace("{len(deleted)}", &missing.to_string())
            .replace(
                "{plural(len(deleted))[0]}",
                if missing > 1 { "s" } else { "" },
            );
        dialogs::confirm(
            &window,
            &text,
            &tr("Do you wish to continue?"),
            &tr("No"),
            &tr("Yes"),
        )
        .await
    }

    /// The ancillary list's "+" button (add_file_button.py).
    async fn add_files_from_disk(&self) {
        let Some(window) = self.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let dialog = gtk::FileDialog::builder()
            .title(tr("Add File"))
            .accept_label(tr("Add"))
            .modal(true)
            .build();
        let files = match dialog.open_multiple_future(Some(&window)).await {
            Ok(files) => files,
            Err(e) => {
                if !e.matches(gtk::DialogError::Dismissed) {
                    log::warn!("add file dialog failed: {e}");
                }
                return;
            }
        };
        let paths: Vec<PathBuf> = files
            .iter::<gio::File>()
            .filter_map(Result::ok)
            .filter_map(|f| f.path())
            .filter(|p| p.is_file())
            .collect();

        let (accepted, rejected) = split_whitespace_paths(paths);
        if !rejected.is_empty() {
            warn_whitespace(&window, &rejected).await;
        }
        if !accepted.is_empty() {
            apply::add_files(&self.ctx().store, &accepted).await;
        }
    }
}

fn pending_changes(kind: TrustKind, state: &AppState) -> PendingTrustChanges {
    match kind {
        TrustKind::Ancillary => PendingTrustChanges::from_changesets(&state.changesets),
        TrustKind::System => PendingTrustChanges::default(),
    }
}

/// fapolicyd does not support paths containing whitespace (fapolicyd issue 109),
/// so those are rejected before they reach the trust file.
fn split_whitespace_paths(paths: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    paths
        .into_iter()
        .partition(|p| !p.to_string_lossy().chars().any(char::is_whitespace))
}

async fn warn_whitespace(window: &gtk::Window, rejected: &[PathBuf]) {
    let list = rejected
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let detail = tr("fapolicyd currently does not support paths containing spaces. The following paths will not be added to the Trusted Files List.\n(fapolicyd: V TBD)\n\n") + &list;
    let dialog = gtk::AlertDialog::builder()
        .modal(true)
        .message(tr("File path(s) contains embedded whitespace."))
        .detail(detail)
        .buttons([tr("OK")])
        .build();
    let _ = dialog.choose_future(Some(window)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_paths_are_rejected() {
        let (accepted, rejected) = split_whitespace_paths(vec![
            PathBuf::from("/usr/bin/ok"),
            PathBuf::from("/tmp/has space"),
            PathBuf::from("/tmp/has\ttab"),
        ]);
        assert_eq!(accepted, vec![PathBuf::from("/usr/bin/ok")]);
        assert_eq!(rejected.len(), 2);
    }
}
