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

//! Daemon > Config and Daemon > Trust Filter: one page type editing either
//! fapolicyd.conf or fapolicyd-filter.conf as text, replacing
//! `config/config_admin_page.py` and `config/trust_filter_admin_page.py` (which
//! differed only in names and strings).
//!
//! The editor holds the working text. Validate parses it and lists the problems
//! in Status Information (and underlines their lines). Save applies it as a
//! changeset, asking first when it has errors; the page then reloads from the
//! new system state.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::dialogs;
use crate::i18n::tr;
use crate::operations::apply_locked;
use crate::page::{Page, PageContext, UnsavedChanges};
use crate::pages::editor::{Syntax, TextEditor};
use crate::pages::tree::{status_nodes, TreeList};
use crate::store::{Action, NotificationId, NotificationKind};
use crate::textdoc::{preserve_buffer, status_lines, Diagnostic, Parsed, TextDoc};
use crate::toolbar::{ActionGroups, UiAction};

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use super::*;
    use crate::store::Subscription;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(file = "../../resources/ui/text_admin_page.ui")]
    pub struct TextAdminPage {
        #[template_child]
        pub(super) editor_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) status_frame: TemplateChild<gtk::Frame>,

        pub(super) ctx: OnceCell<PageContext>,
        pub(super) doc: OnceCell<TextDoc>,
        pub(super) editor: OnceCell<TextEditor>,
        pub(super) status: OnceCell<TreeList>,
        /// Document text as last loaded from the system state.
        pub(super) loaded_text: RefCell<Option<String>>,
        /// Buffer submitted by the writer currently holding the queue.
        pub(super) submitted: RefCell<Option<String>>,
        /// None after edits, Some(false) when validation reported errors.
        pub(super) validated: Cell<Option<bool>>,
        pub(super) validation_note: Cell<Option<NotificationId>>,
        pub(super) subscription: RefCell<Option<Subscription>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TextAdminPage {
        const NAME: &'static str = "FapolicyTextAdminPage";
        type Type = super::TextAdminPage;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TextAdminPage {
        fn dispose(&self) {
            self.subscription.take();
            self.obj().dismiss_validation_note();
            self.dispose_template();
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for TextAdminPage {}
}

glib::wrapper! {
    pub struct TextAdminPage(ObjectSubclass<imp::TextAdminPage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TextAdminPage {
    pub fn new(ctx: &PageContext, doc: TextDoc) -> TextAdminPage {
        let page: TextAdminPage = glib::Object::new();
        let imp = page.imp();
        let _ = imp.ctx.set(ctx.clone());
        let _ = imp.doc.set(doc);

        let editor = TextEditor::new(Syntax::Doc(doc));
        imp.editor_box.append(editor.widget());
        let this = page.downgrade();
        editor.connect_edited(move || {
            if let Some(this) = this.upgrade() {
                this.on_edited();
            }
        });
        let _ = imp.editor.set(editor);

        // severity groups start collapsed, as in the Python status pane
        let status = TreeList::new(|_| false);
        imp.status_frame.set_child(Some(&status));
        let _ = imp.status.set(status);

        let this = page.downgrade();
        let subscription = ctx.store.select(
            |state| state.revision,
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.load_from_system();
                }
            },
        );
        imp.subscription.replace(Some(subscription));
        page
    }

    fn ctx(&self) -> &PageContext {
        self.imp()
            .ctx
            .get()
            .expect("TextAdminPage is always constructed through TextAdminPage::new")
    }

    pub fn doc(&self) -> TextDoc {
        *self.imp().doc.get().expect("set in TextAdminPage::new")
    }

    fn editor(&self) -> &TextEditor {
        self.imp().editor.get().expect("set in TextAdminPage::new")
    }

    fn status(&self) -> &TreeList {
        self.imp().status.get().expect("set in TextAdminPage::new")
    }

    /// Refresh the comparison base after a save or session import. Even
    /// unchanged text can have different diagnostics on a new daemon target.
    fn load_from_system(&self) {
        let Some(system) = self.ctx().store.state().system.clone() else {
            return;
        };
        let doc = self.doc();
        let imp = self.imp();
        if doc == TextDoc::Filter {
            imp.status_frame
                .set_label(Some(&system.config.system.trust_filter_conf_path));
        }
        self.dismiss_validation_note();
        let text = doc.text(&system);
        let current = self.editor().text();
        let preserve = preserve_buffer(
            &current,
            imp.loaded_text.borrow().as_deref(),
            imp.submitted.borrow().as_deref(),
        );
        if preserve && current != text {
            self.editor().clear_marks();
            self.invalidate();
        } else {
            if current != text {
                self.editor().set_text(&text);
            }
            self.show_diagnostics(&doc.diagnostics(&system));
            imp.validated.set(Some(true));
        }
        imp.loaded_text.replace(Some(text));
        self.ctx().navigator.refresh_toolbar();
    }

    fn show_diagnostics(&self, diagnostics: &[Diagnostic]) {
        let doc = self.doc();
        self.status().set_roots(status_nodes(
            status_lines(diagnostics),
            &doc.invalid_header(),
            "status",
        ));
        self.editor().mark_lines(
            diagnostics
                .iter()
                .filter_map(|d| Some((d.line?, d.severity))),
        );
    }

    fn dismiss_validation_note(&self) {
        if let Some(id) = self.imp().validation_note.take() {
            self.ctx().store.dispatch(Action::RemoveNotification(id));
        }
    }

    fn invalidate(&self) {
        self.dismiss_validation_note();
        // Drop stale entries even when the previous validation failed.
        if self.imp().validated.take().is_some() {
            self.status().set_roots(Vec::new());
        }
    }

    fn on_edited(&self) {
        if self.doc() == TextDoc::Config {
            self.ctx()
                .store
                .clear_check(crate::store::PolicyCheck::Config);
        }
        self.invalidate();
        self.ctx().navigator.refresh_toolbar();
    }

    /// The editor text differs from what was loaded.
    pub fn is_dirty(&self) -> bool {
        self.imp()
            .loaded_text
            .borrow()
            .as_deref()
            .is_some_and(|loaded| loaded != self.editor().text())
    }

    /// Parse the editor text and show the result; a text that cannot be parsed at
    /// all is reported.
    fn parse(&self, text: &str) -> Option<Parsed> {
        let doc = self.doc();
        let system = self.ctx().store.state().system.clone()?;
        self.dismiss_validation_note();
        match doc.parse(text, system.config_target()) {
            Ok(parsed) => {
                self.show_diagnostics(&parsed.diagnostics);
                self.imp().validated.set(Some(parsed.valid));
                self.ctx().navigator.refresh_toolbar();
                Some(parsed)
            }
            Err(e) => {
                self.editor().clear_marks();
                self.on_edited();
                log::error!("Error setting changeset {doc:?}: {e}");
                let id = self
                    .ctx()
                    .store
                    .notify_user(doc.parse_error_message(), NotificationKind::Error);
                self.imp().validation_note.set(id);
                None
            }
        }
    }

    /// Validate button.
    pub fn validate(&self) {
        self.parse(&self.editor().text());
    }

    /// Save button. Text with errors needs confirmation (`saveOverrideDialog`).
    pub async fn save(&self) {
        let submitted = self.editor().text();
        let store = &self.ctx().store;
        let _reservation = store.mutation().await;
        if self.root().is_none() || submitted != self.editor().text() || !self.is_dirty() {
            return;
        }
        let Some(parsed) = self.parse(&submitted) else {
            return;
        };
        if !parsed.valid && !self.confirm_override().await {
            return;
        }
        self.imp().submitted.replace(Some(submitted));
        apply_locked(store, vec![parsed.changeset]).await;
        self.imp().submitted.take();
    }

    async fn confirm_override(&self) -> bool {
        let Some(window) = self.root().and_downcast::<gtk::Window>() else {
            return false;
        };
        dialogs::confirm(
            &window,
            // both glade files use this title
            &tr("Confirm Config Save"),
            &tr("This draft failed validation. Save it anyway?"),
            &tr("Cancel"),
            &tr("Proceed"),
        )
        .await
    }

    fn actions(&self) -> ActionGroups {
        let doc = self.doc();

        let this = self.downgrade();
        let validate = UiAction::new(
            tr("Validate"),
            doc.validate_tooltip(),
            "emblem-default",
            move || {
                if let Some(this) = this.upgrade() {
                    this.validate();
                }
            },
        );
        let this = self.downgrade();
        let validate = validate.with_sensitivity(move || {
            this.upgrade()
                .is_some_and(|p| p.imp().validated.get() != Some(true))
        });

        let this = self.downgrade();
        let save = UiAction::new(tr("Save"), doc.save_tooltip(), "document-save", move || {
            if let Some(this) = this.upgrade() {
                glib::spawn_future_local(async move { this.save().await });
            }
        });
        let this = self.downgrade();
        let save = save.with_sensitivity(move || this.upgrade().is_some_and(|p| p.is_dirty()));

        ActionGroups::new().with_group(doc.action_group(), [validate, save])
    }
}

/// [`Page`] adapter.
pub struct TextPage(TextAdminPage);

impl TextPage {
    pub fn new(ctx: &PageContext, doc: TextDoc) -> TextPage {
        TextPage(TextAdminPage::new(ctx, doc))
    }
}

impl Page for TextPage {
    fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }

    fn actions(&self) -> ActionGroups {
        self.0.actions()
    }

    fn unsaved_changes(&self) -> Option<UnsavedChanges> {
        self.0.is_dirty().then_some(match self.0.doc() {
            TextDoc::Config => UnsavedChanges::Config,
            TextDoc::Filter => UnsavedChanges::Filter,
        })
    }
}
