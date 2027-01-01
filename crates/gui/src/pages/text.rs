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

use std::sync::Arc;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::dialogs;
use crate::i18n::tr;
use crate::operations::apply_locked;
use crate::page::{Page, PageContext, UnsavedChanges};
use crate::pages::editor::{Syntax, TextEditor};
use crate::pages::tree::{status_nodes, TreeList};
use crate::store::NotificationKind;
use crate::textdoc::{status_lines, Diagnostic, Parsed, TextDoc};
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
        /// The editor text is known to be valid (loaded, or validated since the
        /// last edit without errors).
        pub(super) validated: Cell<bool>,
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
            |state| state.system.as_ref().map(|s| Arc::as_ptr(s) as usize),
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

    /// Show the document of the current system state (Python `on_next_system`).
    /// Edits are kept when the system changed for another reason and the
    /// document text is what was loaded before.
    fn load_from_system(&self) {
        let Some(system) = self.ctx().store.state().system.clone() else {
            return;
        };
        let doc = self.doc();
        let text = doc.text(&system);
        let imp = self.imp();
        if imp.loaded_text.borrow().as_deref() == Some(text.as_str()) {
            return;
        }
        // A session import or a slow save can complete after the user
        // has typed again. Update the comparison base, never the newer text.
        if self.is_dirty()
            && imp.submitted.borrow().as_deref() != Some(self.editor().text().as_str())
        {
            imp.loaded_text.replace(Some(text));
            self.ctx().navigator.refresh_toolbar();
            return;
        }
        self.editor().set_text(&text);
        imp.loaded_text.replace(Some(text));
        self.show_diagnostics(&doc.diagnostics(&system));
        imp.validated.set(true);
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

    fn on_edited(&self) {
        self.imp().validated.set(false);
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
    fn parse(&self) -> Option<Parsed> {
        let doc = self.doc();
        match doc.parse(&self.editor().text()) {
            Ok(parsed) => {
                self.show_diagnostics(&parsed.diagnostics);
                self.imp().validated.set(parsed.valid);
                self.ctx().navigator.refresh_toolbar();
                Some(parsed)
            }
            Err(e) => {
                log::error!("Error setting changeset {doc:?}: {e}");
                self.ctx()
                    .store
                    .notify_user(doc.parse_error_message(), NotificationKind::Error);
                None
            }
        }
    }

    /// Validate button.
    pub fn validate(&self) {
        self.parse();
    }

    /// Save button. Text with errors needs confirmation (`saveOverrideDialog`).
    pub async fn save(&self) {
        let submitted = self.editor().text();
        let Some(parsed) = self.parse() else {
            return;
        };
        if !parsed.valid && !self.confirm_override().await {
            return;
        }
        let store = &self.ctx().store;
        let _reservation = store.mutation().await;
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
            &tr("There are syntax errors in the text editor.\n\nProceed only if you are sure you know what you are doing."),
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
        let validate = validate
            .with_sensitivity(move || this.upgrade().is_some_and(|p| !p.imp().validated.get()));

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
        // the Python main window used the config text for both pages
        self.0.is_dirty().then_some(UnsavedChanges::Config)
    }
}
