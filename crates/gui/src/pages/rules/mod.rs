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

//! Tool > Rules: the rules admin page, replacing `rules/rules_admin_page.py`.
//!
//! The editor holds the working text. Validate parses it and shows the result in
//! the Rules View, Status Information and as underlines in the editor. Save
//! applies it as a rules changeset (asking first when it has invalid rules); the
//! page then reloads from the new system state. Profile writes the rules for a
//! running profiler.

mod view;

use std::sync::Arc;

use fapolicy_rules::{db::DB as RulesDB, Target};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use crate::dialogs;
use crate::i18n::tr;
use crate::operations::apply_locked;
use crate::page::{Page, PageContext, UnsavedChanges};
use crate::pages::editor::{Syntax, TextEditor};
use crate::pages::tree::TreeList;
use crate::rules::{diagnostics, loaded_diagnostics, rule_items, rules_text, Parsed};
use crate::store::{Action, Changeset, NotificationId, NotificationKind};
use crate::textdoc::{preserve_buffer, Diagnostic};
use crate::toolbar::{ActionGroups, UiAction};

use view::{status_nodes, RulesView};

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use super::*;
    use crate::store::Subscription;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(file = "../../../resources/ui/rules_admin_page.ui")]
    pub struct RulesAdminPage {
        #[template_child]
        pub(super) notebook: TemplateChild<gtk::Notebook>,
        #[template_child]
        pub(super) editor_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) editor_tab_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) view_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) status_frame: TemplateChild<gtk::Frame>,

        pub(super) ctx: OnceCell<PageContext>,
        pub(super) editor: OnceCell<TextEditor>,
        pub(super) view: OnceCell<RulesView>,
        pub(super) status: OnceCell<TreeList>,
        /// Rules text as last loaded from the system state.
        pub(super) loaded_text: RefCell<Option<String>>,
        pub(super) target: Cell<Option<Target>>,
        pub(super) validation_note: Cell<Option<NotificationId>>,
        /// Buffer submitted by the writer currently holding the queue.
        pub(super) submitted: RefCell<Option<String>>,
        /// The editor text has been validated since the last edit.
        pub(super) validated: Cell<bool>,
        pub(super) subscription: RefCell<Option<Subscription>>,
        /// Refreshes the toolbar when profiling starts or ends (Profile button).
        pub(super) profiler_watch: RefCell<Option<Subscription>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RulesAdminPage {
        const NAME: &'static str = "FapolicyRulesAdminPage";
        type Type = super::RulesAdminPage;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for RulesAdminPage {
        fn dispose(&self) {
            self.subscription.take();
            self.profiler_watch.take();
            self.obj().dismiss_validation_note();
            self.dispose_template();
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for RulesAdminPage {}
}

glib::wrapper! {
    pub struct RulesAdminPage(ObjectSubclass<imp::RulesAdminPage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl RulesAdminPage {
    pub fn new(ctx: &PageContext) -> RulesAdminPage {
        let page: RulesAdminPage = glib::Object::new();
        let imp = page.imp();
        let _ = imp.ctx.set(ctx.clone());

        let editor = TextEditor::new(Syntax::Rules);
        imp.editor_box.append(editor.widget());
        let this = page.downgrade();
        editor.connect_edited(move || {
            if let Some(this) = this.upgrade() {
                this.on_edited();
            }
        });
        let _ = imp.editor.set(editor);

        let view = RulesView::new();
        imp.view_box.append(view.widget());
        let _ = imp.view.set(view);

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
        let navigator = std::rc::Rc::clone(&ctx.navigator);
        let watch = ctx.store.select(
            |state| state.profiler.is_running(),
            move |_| navigator.refresh_toolbar(),
        );
        imp.profiler_watch.replace(Some(watch));
        page
    }

    fn ctx(&self) -> &PageContext {
        self.imp()
            .ctx
            .get()
            .expect("RulesAdminPage is always constructed through RulesAdminPage::new")
    }

    fn editor(&self) -> &TextEditor {
        self.imp().editor.get().expect("set in RulesAdminPage::new")
    }

    fn view(&self) -> &RulesView {
        self.imp().view.get().expect("set in RulesAdminPage::new")
    }

    fn status(&self) -> &TreeList {
        self.imp().status.get().expect("set in RulesAdminPage::new")
    }

    /// Show the rules of the current system state (Python `on_next_system`).
    /// Edits are kept when the system changed for another reason (e.g. a trust
    /// change) and its rules text is what was loaded before.
    fn load_from_system(&self) {
        let Some(system) = self.ctx().store.state().system.clone() else {
            return;
        };
        let text = rules_text(&system.rules_db);
        let imp = self.imp();
        let target = system.rules_target();
        let same_target = imp.target.replace(Some(target)) == Some(target);
        if same_target
            && imp.submitted.borrow().is_none()
            && imp.loaded_text.borrow().as_deref() == Some(text.as_str())
        {
            return;
        }

        let current = self.editor().text();
        let preserve = preserve_buffer(
            &current,
            imp.loaded_text.borrow().as_deref(),
            imp.submitted.borrow().as_deref(),
        );
        if preserve && current != text {
            // A load or a slow save completed after the user typed again.
            // Retain even an edit that reverted to the previous baseline.
            if !same_target {
                self.editor().clear_marks();
                self.invalidate();
            }
        } else {
            self.dismiss_validation_note();
            if current != text {
                self.editor().set_text(&text);
            }
            self.show_rules(&system.rules_db, &loaded_diagnostics(&system.rules_db));
        }
        imp.loaded_text.replace(Some(text));
        self.update_dirty_state();
    }

    fn show_rules(&self, db: &RulesDB, messages: &[Diagnostic]) {
        self.view().render(rule_items(db));
        self.show_diagnostics(messages);
        self.imp().validated.set(true);
    }

    fn show_diagnostics(&self, messages: &[Diagnostic]) {
        self.status().set_roots(status_nodes(messages));
        self.editor()
            .mark_lines(messages.iter().filter_map(|d| Some((d.line?, d.severity))));
    }

    fn dismiss_validation_note(&self) {
        if let Some(id) = self.imp().validation_note.take() {
            self.ctx().store.dispatch(Action::RemoveNotification(id));
        }
    }

    fn invalidate(&self) {
        let imp = self.imp();
        if imp.validated.replace(false) || imp.validation_note.get().is_some() {
            self.dismiss_validation_note();
            self.view().render(Vec::new());
            self.status().set_roots(Vec::new());
        }
    }

    fn on_edited(&self) {
        self.ctx()
            .store
            .clear_check(crate::store::PolicyCheck::Rules);
        self.invalidate();
        self.update_dirty_state();
    }

    /// The editor text differs from what was loaded.
    pub fn is_dirty(&self) -> bool {
        self.imp()
            .loaded_text
            .borrow()
            .as_deref()
            .is_some_and(|loaded| loaded != self.editor().text())
    }

    fn update_dirty_state(&self) {
        let label = if self.is_dirty() {
            tr("Rules Editor *")
        } else {
            tr("Rules Editor")
        };
        self.imp().editor_tab_label.set_text(&label);
        self.ctx().navigator.refresh_toolbar();
    }

    /// Both Validate and Save report document diagnostics, including sets.
    fn parse(&self, text: &str) -> Option<Parsed> {
        let target = self.imp().target.get()?;
        self.dismiss_validation_note();
        let (parsed, note) = match Parsed::from_text(text, target) {
            Ok(parsed) => {
                let db = parsed.changes.get();
                self.show_rules(db, &diagnostics(db, text));
                let note = parsed
                    .validation_error
                    .as_ref()
                    .map(|error| tr("Policy validation failed. {error}").replace("{error}", error));
                (Some(parsed), note)
            }
            Err(e) => {
                log::error!("Error setting changeset rules: {e}");
                self.imp().validated.set(false);
                self.view().render(Vec::new());
                self.show_diagnostics(&[e.diagnostic()]);
                let title = tr("Error parsing the rules text. See log for more details.");
                (None, Some(format!("{title} {e}")))
            }
        };
        if let Some(note) = note {
            let id = self.ctx().store.notify_user(note, NotificationKind::Error);
            self.imp().validation_note.set(id);
        }
        self.ctx().navigator.refresh_toolbar();
        parsed
    }

    /// Validate button.
    pub fn validate(&self) {
        self.parse(&self.editor().text());
    }

    /// Save button. Invalid rules or sets need confirmation (`saveOverrideDialog`).
    pub async fn save(&self) {
        let submitted = self.editor().text();
        let store = &self.ctx().store;
        let _reservation = store.mutation().await;
        // A queued save must validate against the latest target and only
        // submit the text the user asked to save.
        if self.root().is_none() || submitted != self.editor().text() || !self.is_dirty() {
            return;
        }
        let Some(parsed) = self.parse(&submitted) else {
            return;
        };
        if parsed.validation_error.is_some() && !self.confirm_override().await {
            return;
        }
        self.imp().submitted.replace(Some(submitted));
        apply_locked(store, vec![Changeset::Rules(parsed.changes)]).await;
        self.imp().submitted.take();
    }

    async fn confirm_override(&self) -> bool {
        let Some(window) = self.root().and_downcast::<gtk::Window>() else {
            return false;
        };
        dialogs::confirm(
            &window,
            &tr("Confirm Rule Save"),
            &tr("This draft failed validation. Save it anyway?"),
            &tr("Cancel"),
            &tr("Proceed"),
        )
        .await
    }

    /// Profile button: give a running profiler the current (saved) rules.
    pub async fn load_in_profiler(&self) {
        let Some(system) = self.ctx().store.state().system.clone() else {
            return;
        };
        let result = gio::spawn_blocking(move || crate::rules::reload_profiler_rules(&system))
            .await
            .unwrap_or_else(|_| Err(crate::rules::ProfilerReloadError::NoRulesDir));
        if let Err(e) = result {
            log::error!("profiler rules reload failed: {e}");
            self.ctx()
                .store
                .notify_user(e.to_string(), NotificationKind::Error);
        }
    }

    /// Select a rule in the Rules View (from the policy analysis "rule view" link).
    pub fn highlight_rule(&self, rule_id: usize) {
        self.imp().notebook.set_current_page(Some(1));
        if !self.view().highlight_rule(rule_id) {
            log::warn!("rule {rule_id} not found");
        }
    }

    fn actions(&self) -> ActionGroups {
        let action = |name: &str, tooltip: &str, icon: &str, run: fn(RulesAdminPage)| {
            let this = self.downgrade();
            UiAction::new(tr(name), tr(tooltip), icon, move || {
                if let Some(this) = this.upgrade() {
                    run(this);
                }
            })
        };

        let this = self.downgrade();
        let validate = action("Validate", "Validate Rules", "emblem-default", |page| {
            page.validate()
        })
        .with_sensitivity(move || this.upgrade().is_some_and(|p| !p.imp().validated.get()));

        let this = self.downgrade();
        let save = action("Save", "Save Rules", "document-save", |page| {
            glib::spawn_future_local(async move { page.save().await });
        })
        .with_sensitivity(move || this.upgrade().is_some_and(|p| p.is_dirty()));

        // Enabled only while a profiling session runs and the rules are saved.
        let this = self.downgrade();
        let store = self.ctx().store.clone();
        let profile = action(
            "Profile",
            "Apply to Profiler",
            "media-seek-forward",
            |page| {
                glib::spawn_future_local(async move { page.load_in_profiler().await });
            },
        )
        .with_sensitivity(move || {
            let profiling_active = store.state().profiler.is_running();
            profiling_active && this.upgrade().is_some_and(|p| !p.is_dirty())
        });

        ActionGroups::new().with_group("rules", [validate, save, profile])
    }
}

/// [`Page`] adapter.
pub struct RulesPage(RulesAdminPage);

impl RulesPage {
    pub fn new(ctx: &PageContext, highlight_rule: Option<usize>) -> RulesPage {
        let page = RulesAdminPage::new(ctx);
        if let Some(rule_id) = highlight_rule {
            page.highlight_rule(rule_id);
        }
        RulesPage(page)
    }
}

impl Page for RulesPage {
    fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }

    fn actions(&self) -> ActionGroups {
        self.0.actions()
    }

    fn unsaved_changes(&self) -> Option<UnsavedChanges> {
        self.0.is_dirty().then_some(UnsavedChanges::Rules)
    }
}
