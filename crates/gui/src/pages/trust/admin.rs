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

use std::path::Path;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::details::TrustFileDetails;
use super::list::TrustFileList;
use super::row::{RowData, TrustRow};
use crate::dialogs;
use crate::i18n::tr;
use crate::page::PageContext;
use crate::store::{AppState, CheckProgress, NotificationKind, SystemState, TrustActionKind};
use crate::trust::changes::{PendingTrustChanges, TrustTarget};
use crate::trust::{apply, TrustKind, TrustStatus};

/// The action buttons, which differ per database.
enum Buttons {
    System {
        add_to_ancillary: gtk::Button,
    },
    Ancillary {
        trust: gtk::Button,
        untrust: gtk::Button,
        add_file: gtk::Button,
        destination: Destination,
    },
}

/// The native GTK4 chooser no longer embeds arbitrary controls. Keep the
/// destination alongside the Add File button, with the same primary default.
struct Destination {
    choice: gtk::DropDown,
    custom: gtk::Entry,
}

impl Destination {
    fn new(parent: &gtk::Box) -> Self {
        let choice = gtk::DropDown::builder().hexpand(true).build();
        let hint = tr("Select a file or enter a new name in trust.d");
        choice.set_tooltip_text(Some(&hint));
        let custom = gtk::Entry::builder()
            .placeholder_text(&hint)
            .visible(false)
            .build();
        let title = gtk::Label::new(Some(&tr("Trust destination")));
        title.set_mnemonic_widget(Some(&choice));
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&title);
        line.append(&choice);
        parent.append(&line);
        parent.append(&custom);
        let entry = custom.clone();
        choice.connect_selected_notify(move |choice| {
            entry.set_visible(is_custom(choice));
        });
        Self { choice, custom }
    }

    fn update(&self, system: Option<&SystemState>, editable: bool) {
        let mut names = vec![tr("Primary trust file")];
        if let Some(system) = system {
            let dir = Path::new(&system.config.system.trust_dir_path);
            names.extend(
                system
                    .trust_db
                    .source_files()
                    .keys()
                    .filter_map(|path| path.strip_prefix(dir).ok()?.to_str().map(str::to_owned)),
            );
        }
        names.push(tr("New..."));
        let choices = gtk::StringList::new(&[]);
        for name in &names {
            choices.append(name);
        }
        let previous = self.name();
        self.choice.set_model(Some(&choices));
        self.choice.set_selected(0);
        if let Some(previous) = previous.filter(|name| !name.is_empty()) {
            let idx = names[1..names.len() - 1]
                .iter()
                .position(|n| n == &previous)
                .map_or(names.len() - 1, |i| i + 1);
            self.choice.set_selected(idx as u32);
        }
        self.custom.set_visible(is_custom(&self.choice));
        self.choice.set_sensitive(editable);
        self.custom.set_sensitive(editable);
    }

    fn name(&self) -> Option<String> {
        if self.choice.selected() == 0 {
            return Some(String::new());
        }
        if is_custom(&self.choice) {
            let name = self.custom.text();
            return (!name.is_empty()).then(|| name.to_string());
        }
        self.choice
            .selected_item()?
            .downcast::<gtk::StringObject>()
            .ok()
            .map(|item| item.string().to_string())
    }
}

fn is_custom(choice: &gtk::DropDown) -> bool {
    choice
        .model()
        .is_some_and(|model| choice.selected().checked_add(1) == Some(model.n_items()))
}

/// What the list currently shows, to tell a new check run from more results.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Shown {
    generation: u64,
    entries: usize,
}

// Keep a cached check from constructing an entire System tab in one GTK turn.
const ROW_BATCH: usize = 2048;

impl Shown {
    fn next(&mut self, generation: u64, available: usize, visible: bool) -> std::ops::Range<usize> {
        if self.generation != generation {
            self.generation = generation;
            self.entries = 0;
        }
        let start = self.entries;
        if visible {
            self.entries = available.min(start.saturating_add(ROW_BATCH));
        }
        start..self.entries
    }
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
        pub(super) source_error: OnceCell<gtk::Label>,
        pub(super) editable: Cell<bool>,
        pub(super) revision: Cell<Option<u64>>,
        pub(super) pending: RefCell<PendingTrustChanges>,
        pub(super) shown: Cell<Shown>,
        pub(super) append_source: RefCell<Option<glib::SourceId>>,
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
            if let Some(source) = self.append_source.take() {
                source.remove();
            }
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

        let source_error = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .max_width_chars(45)
            .visible(false)
            .build();
        source_error.add_css_class("error");
        imp.left_box.append(&source_error);
        let _ = imp.source_error.set(source_error);
        let list = TrustFileList::new(kind, kind == TrustKind::Ancillary);
        let this = admin.downgrade();
        list.connect_selection_changed(move |rows| {
            if let Some(this) = this.upgrade() {
                this.on_selection_changed(rows);
            }
        });
        let _ = imp.list.set(list);

        let buttons = admin.create_buttons(kind);
        let _ = imp.buttons.set(buttons);
        imp.left_box.append(admin.list());

        let this = admin.downgrade();
        let subscription = ctx.store.select(
            move |state| {
                let check = state.trust.get(kind);
                (
                    state.revision,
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
        admin.connect_map(Self::sync_with_store);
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
                    this.trust_selected().await;
                });
                Buttons::System { add_to_ancillary }
            }
            TrustKind::Ancillary => {
                let trust = button(&tr("Trust"));
                self.on_click(&trust, |this| async move {
                    this.trust_selected().await;
                });
                let untrust = button(&tr("Untrust"));
                self.on_click(
                    &untrust,
                    |this| async move { this.untrust_selected().await },
                );

                let add_file = gtk::Button::builder()
                    .icon_name("list-add-symbolic")
                    .tooltip_text(tr("Add File"))
                    .valign(gtk::Align::Center)
                    .build();
                self.on_click(
                    &add_file,
                    |this| async move { this.add_files_from_disk().await },
                );
                self.list().add_action_button(&add_file);

                let destination = Destination::new(&self.imp().left_box);
                Buttons::Ancillary {
                    trust,
                    untrust,
                    add_file,
                    destination,
                }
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
        if self.imp().revision.replace(Some(state.revision)) != Some(state.revision) {
            self.update_sources(&state);
            self.imp().pending.replace(pending_changes(kind, &state));
        }
        let check = state.trust.get(kind);
        let list = self.list();
        let imp = self.imp();
        let mut shown = imp.shown.get();
        let reset = shown.generation != check.generation;
        let visible = kind == TrustKind::Ancillary || self.is_mapped();
        let range = shown.next(check.generation, check.entries.len(), visible);
        imp.shown.set(shown);
        if reset {
            // Discard stale selection and edits even if the new list is hidden.
            let pending = imp.pending.borrow();
            let deletes: Vec<_> = pending
                .deleted
                .iter()
                .map(|path| TrustRow::new(RowData::pending_delete(path)))
                .collect();
            list.reset(&deletes, check.total + deletes.len());
            list.set_changes_column_visible(!pending.is_empty());
            self.on_selection_changed(Vec::new());
        }
        if !range.is_empty() {
            let pending = imp.pending.borrow();
            let rows: Vec<_> = check.entries[range]
                .iter()
                .map(|entry| TrustRow::new(RowData::from_entry(entry.clone(), &pending)))
                .collect();
            list.append(&rows);
        }

        let behind = shown.entries < check.entries.len();
        let percent = if behind {
            Some((shown.entries.saturating_mul(100) / check.total.max(check.entries.len())) as u8)
        } else {
            check.percent()
        };
        list.set_progress(percent);
        list.set_loading(
            (behind || check.progress == CheckProgress::Running) && shown.entries == 0,
        );
        if visible && behind && imp.append_source.borrow().is_none() {
            // Read the current generation on every turn. A refresh or navigation
            // must never append a captured slice of an obsolete check.
            let weak = self.downgrade();
            imp.append_source
                .replace(Some(glib::idle_add_local_once(move || {
                    if let Some(this) = weak.upgrade() {
                        this.imp().append_source.take();
                        this.sync_with_store();
                    }
                })));
        }
    }

    fn update_sources(&self, state: &AppState) {
        let system = state.system.as_deref();
        let errors = system
            .map(fapolicy_app::sys::trust_source_errors)
            .unwrap_or_default();
        let editable = system.is_some() && errors.is_empty();
        self.imp().editable.set(editable);
        if let Some(label) = self.imp().source_error.get() {
            label.set_visible(!errors.is_empty());
            if let Some(first) = errors.first() {
                label.set_text(&format!(
                    "{}\n{first}",
                    tr("Trust sources are read-only. Correct the problem and reload.")
                ));
                label.set_tooltip_text(Some(&errors.join("\n")));
            }
        }
        if let Some(Buttons::Ancillary {
            add_file,
            destination,
            ..
        }) = self.imp().buttons.get()
        {
            add_file.set_sensitive(editable);
            destination.update(system, editable);
        }
        self.on_selection_changed(self.list().selected_rows());
    }

    fn on_selection_changed(&self, rows: Vec<TrustRow>) {
        let imp = self.imp();
        let all = |pred: fn(&RowData) -> bool| {
            imp.editable.get() && !rows.is_empty() && rows.iter().all(|r| pred(r.data()))
        };

        match imp.buttons.get() {
            Some(Buttons::System { add_to_ancillary }) => {
                add_to_ancillary.set_sensitive(all(RowData::is_trustable));
            }
            Some(Buttons::Ancillary { trust, untrust, .. }) => {
                trust.set_sensitive(all(|d| d.destination().is_some() && d.is_trustable()));
                untrust.set_sensitive(all(|d| d.destination().is_some() && d.is_untrustable()));
            }
            None => {}
        }

        match rows.last() {
            Some(last) => imp.details.show(self.kind(), last.data()),
            None => imp.details.clear(),
        }
    }

    fn targets(&self, action: TrustActionKind) -> Option<Vec<TrustTarget>> {
        if !self.imp().editable.get() {
            return None;
        }
        // Always derive edits from the current visible selection, including
        // after a confirmation dialog or an incremental filter update.
        let rows = self.list().selected_rows();
        if rows.is_empty() {
            return None;
        }
        rows.iter()
            .map(|row| {
                let data = row.data();
                if !match action {
                    TrustActionKind::Add => data.is_trustable(),
                    TrustActionKind::Del => data.is_untrustable(),
                } {
                    return None;
                }
                let destination = match self.kind() {
                    TrustKind::System => None,
                    TrustKind::Ancillary => Some(data.destination()?.to_owned()),
                };
                Some(TrustTarget {
                    path: data.path().to_owned(),
                    destination,
                })
            })
            .collect()
    }

    async fn trust_selected(&self) {
        if let Some(targets) = self.targets(TrustActionKind::Add) {
            apply::files(&self.ctx().store, targets, TrustActionKind::Add).await;
        }
    }

    async fn untrust_selected(&self) {
        let Some(targets) = self.targets(TrustActionKind::Del) else {
            return;
        };
        let missing = self
            .list()
            .selected_rows()
            .iter()
            .filter(|row| row.data().status == TrustStatus::Missing)
            .count();
        let revision = self.ctx().store.state().revision;
        if missing > 0 && !self.confirm_remove_missing(missing).await {
            return;
        }
        if self.ctx().store.state().revision == revision
            && self.targets(TrustActionKind::Del).as_ref() == Some(&targets)
        {
            apply::files(&self.ctx().store, targets, TrustActionKind::Del).await;
        }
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
        let Some(Buttons::Ancillary { destination, .. }) = self.imp().buttons.get() else {
            return;
        };
        let Some(name) = destination.name() else {
            destination.custom.grab_focus();
            return;
        };
        let revision = self.ctx().store.state().revision;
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
        if !self.imp().editable.get() || self.ctx().store.state().revision != revision {
            return;
        }
        let targets: Option<Vec<TrustTarget>> = files
            .iter::<gio::File>()
            .map(|file| add_target(&file.ok()?.path()?, &name))
            .collect();
        if let Some(targets) = targets {
            apply::files(&self.ctx().store, targets, TrustActionKind::Add).await;
        } else {
            self.ctx()
                .store
                .notify_user(tr("Error applying changes"), NotificationKind::Error);
        }
    }
}

fn add_target(path: &Path, name: &str) -> Option<TrustTarget> {
    let path = path.to_str()?;
    (!path.contains(['\r', '\n', '\0'])).then(|| TrustTarget {
        path: path.to_owned(),
        destination: Some(name.to_owned()),
    })
}

fn pending_changes(kind: TrustKind, state: &AppState) -> PendingTrustChanges {
    match (kind, state.system.as_deref(), state.checkpoint.as_deref()) {
        (TrustKind::Ancillary, Some(current), Some(previous)) => {
            PendingTrustChanges::between(&state.changesets, current, previous)
        }
        _ => PendingTrustChanges::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_rows_pause_when_hidden_and_restart_on_refresh() {
        let mut shown = Shown::default();
        let total = ROW_BATCH + 1;
        assert_eq!(shown.next(1, total, false), 0..0);
        assert_eq!(shown.next(1, total, true), 0..ROW_BATCH);
        assert_eq!(shown.next(1, total, false), ROW_BATCH..ROW_BATCH);
        assert_eq!(shown.next(1, total, true), ROW_BATCH..total);
        assert_eq!(shown.next(2, 5, false), 0..0);
        assert_eq!(shown.next(2, 5, true), 0..5);
        assert_eq!(shown.next(3, 4, true), 0..4);
    }

    #[test]
    fn whitespace_paths_are_rejected() {
        // Only record separators are forbidden by the current trust format.
        assert!(add_target(Path::new("/tmp/a\nb"), "").is_none());
        assert!(add_target(Path::new("/tmp/a\rb"), "").is_none());
        let spaced = add_target(Path::new("/tmp/has space"), "site.trust").expect("valid path");
        assert_eq!(spaced.path, "/tmp/has space");
        assert_eq!(spaced.destination.as_deref(), Some("site.trust"));
        assert_eq!(
            add_target(Path::new("/tmp/a"), "")
                .expect("primary")
                .destination
                .as_deref(),
            Some("")
        );
    }
}
