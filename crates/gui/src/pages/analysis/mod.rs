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

//! Analyze > Syslog / Audit Log / Debug Log: the policy analysis page, replacing
//! `policy_rules_admin_page.py`.
//!
//! Three panes: users and groups, subjects (executables) and objects (files they
//! accessed). Either the user pane or the subject pane is the *primary* one: it
//! lists everything in the log, and its selection limits the other pane. The
//! object pane shows what the selected subject accessed as the selected user or
//! group. The switch button on the primary lists swaps the roles (the Python
//! `Switcher`).
//!
//! The log is read on a worker; selections, the time window and trust changes
//! only re-query the events already in memory.

mod dialogs;
mod list;

use std::cell::{Cell, OnceCell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};

use crate::analysis::details::{group_details, stat, user_details};
use crate::analysis::{AclFilter, EventLog, TimeWindow, TrustIndex, TrustSource};
use crate::i18n::tr;
use crate::page::{LogSource, Page, PageContext, PageRequest};
use crate::store::{CheckProgress, NotificationKind, SystemState, TrustActionKind};
use crate::toolbar::{ActionGroups, UiAction};
use crate::trust::{apply, changes::TrustTarget, TrustEntry, TrustKind};

use dialogs::Reconcile;
use list::{AnalysisList, ListKind, RowData};

/// Which pane lists everything in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Primary {
    #[default]
    Acl,
    Subject,
}

/// Rows a context menu was opened on.
#[derive(Debug, Clone)]
struct MenuTarget {
    rows: Vec<RowData>,
}

#[derive(Default)]
struct State {
    log: Option<Rc<EventLog>>,
    /// Bumped per load; results of older loads are dropped.
    generation: u64,
    loading: bool,
    window: TimeWindow,
    since: Option<i64>,
    trust: TrustIndex,
    primary: Primary,
    user: Option<u32>,
    group: Option<u32>,
    subjects: Vec<String>,
    /// Selection keys include an observation index as paths can repeat.
    objects: Vec<String>,
}

impl State {
    fn acl(&self) -> AclFilter {
        match (self.user, self.group) {
            (Some(uid), _) => AclFilter::User(uid),
            (None, Some(gid)) => AclFilter::Group(gid),
            (None, None) => AclFilter::All,
        }
    }

    fn clear_selection(&mut self) {
        self.user = None;
        self.group = None;
        self.subjects.clear();
        self.objects.clear();
    }
}

struct Lists {
    users: AnalysisList,
    groups: AnalysisList,
    subjects: AnalysisList,
    objects: AnalysisList,
    /// Switch buttons on the user, group and subject lists.
    switch_buttons: [gtk::Button; 3],
    menus: [gtk::PopoverMenu; 4],
}

mod imp {
    use super::*;
    use crate::store::Subscription;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(file = "../../../resources/ui/policy_analysis_page.ui")]
    pub struct PolicyAnalysisPage {
        #[template_child]
        pub(super) time_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) limit_time: TemplateChild<gtk::CheckButton>,
        #[template_child]
        pub(super) summary: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) import_details: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub(super) diagnostics: TemplateChild<gtk::TextView>,
        #[template_child]
        pub(super) delay_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) left_pane: TemplateChild<gtk::Paned>,
        #[template_child]
        pub(super) user_pane: TemplateChild<gtk::Paned>,
        #[template_child]
        pub(super) subject_pane: TemplateChild<gtk::Paned>,
        #[template_child]
        pub(super) user_tabs: TemplateChild<gtk::Notebook>,
        #[template_child]
        pub(super) subject_tabs: TemplateChild<gtk::Notebook>,
        #[template_child]
        pub(super) object_tabs: TemplateChild<gtk::Notebook>,
        #[template_child]
        pub(super) user_details: TemplateChild<gtk::TextView>,
        #[template_child]
        pub(super) subject_details: TemplateChild<gtk::TextView>,
        #[template_child]
        pub(super) object_details: TemplateChild<gtk::TextView>,

        pub(super) ctx: OnceCell<PageContext>,
        pub(super) source: RefCell<Option<LogSource>>,
        pub(super) lists: OnceCell<Lists>,
        pub(super) state: RefCell<State>,
        pub(super) menu_target: RefCell<Option<MenuTarget>>,
        /// Bumped per details request (subjects, objects) so a slow `stat`
        /// cannot overwrite a newer one.
        pub(super) details_request: [Cell<u64>; 2],
        pub(super) subscription: RefCell<Option<Subscription>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PolicyAnalysisPage {
        const NAME: &'static str = "FapolicyPolicyAnalysisPage";
        type Type = super::PolicyAnalysisPage;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for PolicyAnalysisPage {
        fn dispose(&self) {
            self.subscription.take();
            self.dispose_template();
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for PolicyAnalysisPage {}
}

glib::wrapper! {
    pub struct PolicyAnalysisPage(ObjectSubclass<imp::PolicyAnalysisPage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl PolicyAnalysisPage {
    pub fn new(ctx: &PageContext, source: LogSource) -> PolicyAnalysisPage {
        let page: PolicyAnalysisPage = glib::Object::new();
        let imp = page.imp();
        let _ = imp.ctx.set(ctx.clone());
        imp.time_bar
            .set_visible(matches!(source, LogSource::Syslog | LogSource::Audit));
        imp.limit_time
            .set_active(matches!(source, LogSource::Audit));
        let this = page.downgrade();
        imp.limit_time.connect_toggled(move |_| {
            if let Some(this) = this.upgrade() {
                this.apply_time_limit();
            }
        });
        imp.source.replace(Some(source));
        imp.delay_label
            .set_text(&imp.state.borrow().window.display());

        page.build_lists();
        page.install_menu_actions();
        page.apply_primary(Primary::Acl);

        // Trust columns follow the system (trust edits) and finished checks.
        let this = page.downgrade();
        let subscription = ctx.store.select(
            |state| {
                let progress = |p: &CheckProgress| *p == CheckProgress::Running;
                (
                    state.system.as_ref().map(|s| Arc::as_ptr(s) as usize),
                    state.trust.system.generation,
                    progress(&state.trust.system.progress),
                    state.trust.ancillary.generation,
                    progress(&state.trust.ancillary.progress),
                )
            },
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.on_trust_changed();
                }
            },
        );
        imp.subscription.replace(Some(subscription));

        page.refresh();
        page
    }

    fn ctx(&self) -> &PageContext {
        self.imp()
            .ctx
            .get()
            .expect("PolicyAnalysisPage is always constructed through PolicyAnalysisPage::new")
    }

    fn lists(&self) -> &Lists {
        self.imp()
            .lists
            .get()
            .expect("set in PolicyAnalysisPage::new")
    }

    fn source(&self) -> Option<LogSource> {
        self.imp().source.borrow().clone()
    }

    fn system(&self) -> Option<Arc<SystemState>> {
        self.ctx().store.state().system.clone()
    }

    fn window(&self) -> Option<gtk::Window> {
        self.root().and_downcast::<gtk::Window>()
    }

    // ---- setup -------------------------------------------------------------

    fn build_lists(&self) {
        let imp = self.imp();
        let users = AnalysisList::new(ListKind::Users);
        let groups = AnalysisList::new(ListKind::Groups);
        let subjects = AnalysisList::new(ListKind::Subjects);
        let objects = AnalysisList::new(ListKind::Objects);

        imp.user_tabs
            .append_page(&users, Some(&gtk::Label::new(Some(&tr("User")))));
        imp.user_tabs
            .append_page(&groups, Some(&gtk::Label::new(Some(&tr("Group")))));
        imp.subject_tabs
            .append_page(&subjects, Some(&gtk::Label::new(Some(&tr("Subject")))));
        imp.object_tabs
            .append_page(&objects, Some(&gtk::Label::new(Some(&tr("Object")))));

        let switch_button = |list: &AnalysisList| {
            let button = gtk::Button::from_icon_name("network-transmit-receive-symbolic");
            list.add_action_button(&button);
            let this = self.downgrade();
            button.connect_clicked(move |_| {
                if let Some(this) = this.upgrade() {
                    this.switch_primary();
                }
            });
            button
        };
        let switch_buttons = [
            switch_button(&users),
            switch_button(&groups),
            switch_button(&subjects),
        ];

        let this = self.downgrade();
        users.connect_selection_changed(move |rows| {
            if let Some(this) = this.upgrade() {
                this.on_acl_selected(ListKind::Users, &rows);
            }
        });
        let this = self.downgrade();
        groups.connect_selection_changed(move |rows| {
            if let Some(this) = this.upgrade() {
                this.on_acl_selected(ListKind::Groups, &rows);
            }
        });
        let this = self.downgrade();
        subjects.connect_selection_changed(move |rows| {
            if let Some(this) = this.upgrade() {
                this.on_subjects_selected(&rows);
            }
        });
        let this = self.downgrade();
        objects.connect_selection_changed(move |rows| {
            if let Some(this) = this.upgrade() {
                this.on_objects_selected(&rows);
            }
        });

        // switching between the User and Group tabs drops the other's selection
        let this = self.downgrade();
        imp.user_tabs.connect_switch_page(move |_, _, page_num| {
            if let Some(this) = this.upgrade() {
                let lists = this.lists();
                if page_num != 0 {
                    lists.users.unselect_all();
                }
                if page_num != 1 {
                    lists.groups.unselect_all();
                }
            }
        });

        let menus = [&users, &groups, &subjects, &objects].map(|list| {
            let menu = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
            menu.set_has_arrow(false);
            menu.set_parent(list);
            menu
        });
        for list in [&subjects, &objects] {
            let this = self.downgrade();
            list.connect_activate(move |row| {
                if let Some(this) = this.upgrade() {
                    glib::spawn_future_local(async move { this.reconcile(row).await });
                }
            });
            let this = self.downgrade();
            list.connect_context_menu(move |list, rows, x, y| {
                if let Some(this) = this.upgrade() {
                    this.show_context_menu(list, rows, x, y);
                }
            });
        }

        let _ = imp.lists.set(Lists {
            users,
            groups,
            subjects,
            objects,
            switch_buttons,
            menus,
        });
    }

    // ---- loading -----------------------------------------------------------

    /// Read the log again (Refresh button, Open File, page open).
    pub fn refresh(&self) {
        let Some(source) = self.source() else {
            return;
        };
        let Some(system) = self.system() else {
            return;
        };
        let generation = {
            let mut state = self.imp().state.borrow_mut();
            state.generation += 1;
            state.loading = true;
            state.generation
        };
        self.set_loading(true);

        let syslog = system.config.system.syslog_file_path.clone();
        let this = self.downgrade();
        glib::spawn_future_local(async move {
            let result =
                gio::spawn_blocking(move || EventLog::load(&source, &syslog, &system.rules_db))
                    .await
                    .unwrap_or(Err(crate::analysis::LoadError::Panicked));
            let Some(this) = this.upgrade() else {
                return;
            };
            if this.imp().state.borrow().generation != generation {
                return;
            }
            this.loaded(result);
        });
    }

    fn loaded(&self, result: Result<EventLog, crate::analysis::LoadError>) {
        let log = match result {
            Ok(log) => {
                let report = log.report();
                log::info!(
                    "{} events loaded, {} partial, {} rejected, {} ignored",
                    log.len(),
                    log.partial(),
                    report.rejected,
                    report.ignored
                );
                Some(Rc::new(log))
            }
            Err(e) => {
                log::error!("event log load failed: {e}");
                self.ctx().store.notify_user(
                    tr("An error occurred trying to parse the event log file. Please try again or select a different file."),
                    NotificationKind::Error,
                );
                None
            }
        };
        {
            let mut state = self.imp().state.borrow_mut();
            state.loading = false;
            state.log = log;
        }
        self.rebuild_trust_index();
        self.set_loading(false);
        self.apply_time_limit();
    }

    fn set_loading(&self, loading: bool) {
        let lists = self.lists();
        lists.users.set_loading(loading);
        lists.groups.set_loading(loading);
    }

    fn rebuild_trust_index(&self) {
        let Some(system) = self.system() else {
            return;
        };
        let Some(log) = self.imp().state.borrow().log.clone() else {
            return;
        };
        let index = {
            let store = self.ctx().store.state();
            TrustIndex::build(&log, &system.trust_db, &store.trust)
        };
        self.imp().state.borrow_mut().trust = index;
    }

    fn on_trust_changed(&self) {
        if self.imp().state.borrow().log.is_none() {
            return;
        }
        self.rebuild_trust_index();
        self.render_all();
    }

    // ---- rendering ---------------------------------------------------------

    /// Compute one cutoff for all panes, including later selection changes.
    fn apply_time_limit(&self) {
        let imp = self.imp();
        let since = if imp.limit_time.is_active() {
            self.source().and_then(|source| {
                imp.state
                    .borrow()
                    .window
                    .since(&source, glib::real_time() / 1_000_000)
            })
        } else {
            None
        };
        imp.state.borrow_mut().since = since;
        let log = imp.state.borrow().log.clone();
        imp.import_details.popdown();
        imp.import_details.set_visible(false);
        imp.summary.set_text("");
        let buffer = imp.diagnostics.buffer();
        buffer.set_text("");
        if let Some(log) = log {
            let report = log.report();
            let summary = if log.is_empty() && report.diagnostics.is_empty() {
                tr("No usable fapolicyd events were found.")
            } else {
                tr("Showing {shown} of {imported} imported    ·    {partial} partial    ·    {rejected} rejected    ·    {ignored} ignored")
                    .replace("{shown}", &log.since(since).events().count().to_string())
                    .replace("{imported}", &log.len().to_string())
                    .replace("{partial}", &log.partial().to_string())
                    .replace("{rejected}", &report.rejected.to_string())
                    .replace("{ignored}", &report.ignored.to_string())
            };
            imp.summary.set_text(&summary);
            if !report.diagnostics.is_empty() {
                let lines = report
                    .diagnostics
                    .iter()
                    .map(|(line, reason)| {
                        tr("Line {line} · {reason}")
                            .replace("{line}", &line.to_string())
                            .replace("{reason}", reason)
                    })
                    .collect::<Vec<_>>();
                buffer.set_text(&lines.join("\n"));
                buffer.place_cursor(&buffer.start_iter());
                imp.import_details.set_label(
                    &tr("Import details ({count} sampled)")
                        .replace("{count}", &lines.len().to_string()),
                );
                imp.import_details.set_visible(true);
            }
        }
        self.render_all();
    }

    fn since(&self) -> Option<i64> {
        self.imp().state.borrow().since
    }

    /// Fill every list from the log, keeping selections that still exist.
    fn render_all(&self) {
        let primary = self.imp().state.borrow().primary;
        match primary {
            Primary::Acl => {
                self.render_primary_acls();
                self.render_subjects_for_acl();
            }
            Primary::Subject => {
                self.render_primary_subjects();
                self.render_acls_for_subject();
            }
        }
    }

    fn render_primary_acls(&self) {
        let lists = self.lists();
        let (Some(system), Some(log)) = (self.system(), self.imp().state.borrow().log.clone())
        else {
            lists.users.set_rows(Vec::new(), &[]);
            lists.groups.set_rows(Vec::new(), &[]);
            return;
        };
        let analysis = log.since(self.since());
        let (keep_user, keep_group) = {
            let state = self.imp().state.borrow();
            (key_of(state.user), key_of(state.group))
        };
        let users = lists.users.set_rows(
            analysis
                .users(&system.users)
                .into_iter()
                .map(RowData::Acl)
                .collect(),
            &keep_user,
        );
        let groups = lists.groups.set_rows(
            analysis
                .groups(&system.groups)
                .into_iter()
                .map(RowData::Acl)
                .collect(),
            &keep_group,
        );
        lists.users.set_sensitive(true);
        lists.groups.set_sensitive(true);
        {
            let mut state = self.imp().state.borrow_mut();
            state.user = id_of(&users);
            state.group = if state.user.is_some() {
                None
            } else {
                id_of(&groups)
            };
        }
        self.show_acl_details();
    }

    fn render_subjects_for_acl(&self) {
        let lists = self.lists();
        let (acl, keep, log) = {
            let state = self.imp().state.borrow();
            (state.acl(), state.subjects.clone(), state.log.clone())
        };
        let rows = match (acl, log) {
            (AclFilter::All, _) | (_, None) => None,
            (acl, Some(log)) => {
                let state = self.imp().state.borrow();
                Some(
                    log.since(self.since())
                        .subjects(acl, &state.trust)
                        .into_iter()
                        .map(RowData::subject)
                        .collect(),
                )
            }
        };
        let selected = match rows {
            Some(rows) => {
                lists.subjects.set_sensitive(true);
                lists.subjects.set_rows(rows, &keep)
            }
            None => {
                lists.subjects.set_sensitive(false);
                lists.subjects.set_rows(Vec::new(), &[])
            }
        };
        self.imp().state.borrow_mut().subjects = selected;
        self.show_file_details(ListKind::Subjects);
        self.render_objects();
    }

    fn render_primary_subjects(&self) {
        let lists = self.lists();
        let (keep, log) = {
            let state = self.imp().state.borrow();
            (state.subjects.clone(), state.log.clone())
        };
        let rows = log
            .map(|log| {
                let state = self.imp().state.borrow();
                log.since(self.since())
                    .subjects(AclFilter::All, &state.trust)
                    .into_iter()
                    .map(RowData::subject)
                    .collect()
            })
            .unwrap_or_default();
        lists.subjects.set_sensitive(true);
        let selected = lists.subjects.set_rows(rows, &keep);
        self.imp().state.borrow_mut().subjects = selected;
        self.show_file_details(ListKind::Subjects);
    }

    fn render_acls_for_subject(&self) {
        let lists = self.lists();
        let (subject, keep_user, keep_group, log) = {
            let state = self.imp().state.borrow();
            (
                state.subjects.last().cloned(),
                key_of(state.user),
                key_of(state.group),
                state.log.clone(),
            )
        };
        let (users, groups) = match (subject, log, self.system()) {
            (Some(subject), Some(log), Some(system)) => {
                let (users, groups) = log.since(self.since()).acls_for_subject(
                    &subject,
                    &system.users,
                    &system.groups,
                );
                lists.users.set_sensitive(true);
                lists.groups.set_sensitive(true);
                (
                    lists
                        .users
                        .set_rows(users.into_iter().map(RowData::Acl).collect(), &keep_user),
                    lists
                        .groups
                        .set_rows(groups.into_iter().map(RowData::Acl).collect(), &keep_group),
                )
            }
            _ => {
                lists.users.set_sensitive(false);
                lists.groups.set_sensitive(false);
                (
                    lists.users.set_rows(Vec::new(), &[]),
                    lists.groups.set_rows(Vec::new(), &[]),
                )
            }
        };
        {
            let mut state = self.imp().state.borrow_mut();
            state.user = id_of(&users);
            state.group = if state.user.is_some() {
                None
            } else {
                id_of(&groups)
            };
        }
        self.show_acl_details();
        self.render_objects();
    }

    fn render_objects(&self) {
        let lists = self.lists();
        let (subject, acl, keep, log) = {
            let state = self.imp().state.borrow();
            (
                state.subjects.last().cloned(),
                state.acl(),
                state.objects.clone(),
                state.log.clone(),
            )
        };
        let selected = match (subject, acl, log) {
            (Some(subject), acl, Some(log)) if acl != AclFilter::All => {
                let rows = {
                    let state = self.imp().state.borrow();
                    log.since(self.since())
                        .objects(&subject, acl, &state.trust)
                        .into_iter()
                        .map(RowData::object)
                        .collect()
                };
                lists.objects.set_sensitive(true);
                lists.objects.set_rows(rows, &keep)
            }
            _ => {
                lists.objects.set_sensitive(false);
                lists.objects.set_rows(Vec::new(), &[])
            }
        };
        self.imp().state.borrow_mut().objects = selected;
        self.show_file_details(ListKind::Objects);
    }

    // ---- selection ---------------------------------------------------------

    fn on_acl_selected(&self, kind: ListKind, rows: &[RowData]) {
        let id = rows.last().and_then(RowData::acl).map(|acl| acl.id);
        let primary = {
            let mut state = self.imp().state.borrow_mut();
            let current = if kind == ListKind::Users {
                state.user
            } else {
                state.group
            };
            if id == current {
                return;
            }
            if kind == ListKind::Users {
                state.user = id;
                state.group = None;
            } else {
                state.group = id;
                state.user = None;
            }
            state.primary
        };
        self.show_acl_details();
        match primary {
            Primary::Acl => self.render_subjects_for_acl(),
            Primary::Subject => self.render_objects(),
        }
    }

    fn on_subjects_selected(&self, rows: &[RowData]) {
        let files: Vec<String> = rows
            .iter()
            .filter_map(|r| r.file().map(str::to_string))
            .collect();
        let primary = {
            let mut state = self.imp().state.borrow_mut();
            if state.subjects == files {
                return;
            }
            state.subjects = files;
            state.primary
        };
        self.show_file_details(ListKind::Subjects);
        match primary {
            Primary::Acl => self.render_objects(),
            Primary::Subject => self.render_acls_for_subject(),
        }
    }

    fn on_objects_selected(&self, rows: &[RowData]) {
        let keys: Vec<_> = rows.iter().map(RowData::key).collect();
        {
            let mut state = self.imp().state.borrow_mut();
            if state.objects == keys {
                return;
            }
            state.objects = keys;
        }
        self.show_file_details(ListKind::Objects);
    }

    /// The switch button: the other pane becomes the primary one, selections
    /// are dropped (as in `on_switcher_button_clicked`).
    fn switch_primary(&self) {
        let next = match self.imp().state.borrow().primary {
            Primary::Acl => Primary::Subject,
            Primary::Subject => Primary::Acl,
        };
        self.imp().state.borrow_mut().clear_selection();
        self.apply_primary(next);
        self.render_all();
    }

    /// Put the primary pane first and show the switch buttons on its lists.
    fn apply_primary(&self, primary: Primary) {
        let imp = self.imp();
        imp.state.borrow_mut().primary = primary;
        // strong references while the panes are out of the paned
        let user_pane: gtk::Paned = (*imp.user_pane).clone();
        let subject_pane: gtk::Paned = (*imp.subject_pane).clone();
        let (first, second) = match primary {
            Primary::Acl => (user_pane, subject_pane),
            Primary::Subject => (subject_pane, user_pane),
        };
        let left = &imp.left_pane;
        if left.start_child().as_ref() != Some(first.upcast_ref()) {
            // each pane keeps its width when they trade places
            let (width, position) = (left.width(), left.position());
            left.set_start_child(None::<&gtk::Widget>);
            left.set_end_child(None::<&gtk::Widget>);
            left.set_start_child(Some(&first));
            left.set_end_child(Some(&second));
            if width > position {
                left.set_position(width - position);
            }
        }
        let lists = self.lists();
        let [users, groups, subjects] = &lists.switch_buttons;
        users.set_visible(primary == Primary::Acl);
        groups.set_visible(primary == Primary::Acl);
        subjects.set_visible(primary == Primary::Subject);
    }

    // ---- details -----------------------------------------------------------

    fn show_acl_details(&self) {
        let (user, group) = {
            let state = self.imp().state.borrow();
            (state.user, state.group)
        };
        let text = match (self.system(), user, group) {
            (Some(system), Some(uid), _) => user_details(uid, &system.users, &system.groups),
            (Some(system), None, Some(gid)) => group_details(gid, &system.groups),
            _ => String::new(),
        };
        let text = match user.or(group) {
            Some(id) if text.is_empty() => {
                format!("{} ({id})", tr("Local account details unavailable"))
            }
            _ => text,
        };
        self.imp().user_details.buffer().set_text(&text);
    }

    /// `stat` of the last selected subject or object, run in the background.
    fn show_file_details(&self, kind: ListKind) {
        let imp = self.imp();
        let (view, file, counter) = {
            let state = imp.state.borrow();
            match kind {
                ListKind::Objects => (
                    &*imp.object_details,
                    self.lists()
                        .objects
                        .selected()
                        .last()
                        .and_then(RowData::file)
                        .map(str::to_owned),
                    &imp.details_request[1],
                ),
                _ => (
                    &*imp.subject_details,
                    state.subjects.last().cloned(),
                    &imp.details_request[0],
                ),
            }
        };
        let request = counter.get() + 1;
        counter.set(request);
        let buffer = view.buffer();
        let Some(file) = file else {
            buffer.set_text("");
            return;
        };
        let this = self.downgrade();
        glib::spawn_future_local(async move {
            let text = gio::spawn_blocking(move || stat(Path::new(&file)))
                .await
                .unwrap_or_default();
            if let Some(this) = this.upgrade() {
                let index = usize::from(kind == ListKind::Objects);
                if this.imp().details_request[index].get() == request {
                    buffer.set_text(&text);
                }
            }
        });
    }

    // ---- trust reconciliation ----------------------------------------------

    /// The checked trust entry of a file in the database its trust comes from
    /// (`__find_db_trust`).
    fn trust_entry(&self, file: &str, source: TrustSource) -> Option<TrustEntry> {
        let kind = match source {
            TrustSource::System => TrustKind::System,
            TrustSource::Ancillary => TrustKind::Ancillary,
            TrustSource::Unknown => return None,
        };
        let state = self.ctx().store.state();
        let rec = state.system.as_ref()?.trust_db.get(file)?;
        state
            .trust
            .get(kind)
            .entries
            .iter()
            .find(|entry| entry.matches(rec))
            .map(|entry| (**entry).clone())
    }

    // A log identifies a path, not which of several sources the user wants
    // to edit. Ambiguous rows must be edited on the trust page instead.
    fn can_edit_trust(&self, file: &str, source: TrustSource) -> bool {
        self.ctx()
            .store
            .state()
            .system
            .as_ref()
            .is_some_and(|system| {
                let db = &system.trust_db;
                Path::new(file).is_absolute()
                    && fapolicy_app::sys::trust_source_errors(system).is_empty()
                    && db.editable_for(file).len() <= 1
                    && db.active_for(file).len() <= 1
                    && (source != TrustSource::Unknown || db.get(file).is_none())
            })
    }

    fn row_trust(row: &RowData) -> Option<(String, crate::analysis::FileTrust)> {
        match row {
            RowData::Subject(r, _) => Some((r.file.clone(), r.trust)),
            RowData::Object(r, _) => Some((r.file.clone(), r.trust)),
            RowData::Acl(_) => None,
        }
    }

    /// Double click or "Reconcile File": compare the file with its database
    /// entry, and trust or untrust it.
    async fn reconcile(&self, row: RowData) {
        let Some((file, trust)) = Self::row_trust(&row) else {
            return;
        };
        let Some(window) = self.window() else {
            return;
        };
        let entry = self.trust_entry(&file, trust.source);
        let store = &self.ctx().store;
        let revision = store.state().revision;
        let editable = self.can_edit_trust(&file, trust.source);
        let decision = dialogs::reconcile(&window, &file, trust, entry.as_ref(), editable).await;
        if store.state().revision != revision {
            return;
        }
        let action = match decision {
            Some(Reconcile::Trust) => TrustActionKind::Add,
            Some(Reconcile::Untrust) => TrustActionKind::Del,
            None => return,
        };
        let target = TrustTarget {
            path: file,
            destination: entry.and_then(|entry| entry.destination),
        };
        apply::files(store, vec![target], action).await;
    }

    /// Files to trust and untrust among `rows` (the multi-row context menu).
    fn trust_changes(&self, rows: &[RowData]) -> (usize, Vec<TrustTarget>, Vec<TrustTarget>) {
        let mut trust = Vec::new();
        let mut untrust = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (file, file_trust) in rows.iter().filter_map(Self::row_trust) {
            if !seen.insert(file.clone()) {
                continue;
            }
            if !self.can_edit_trust(&file, file_trust.source) {
                continue;
            }
            let entry = self
                .trust_entry(&file, file_trust.source)
                .filter(TrustEntry::has_check);
            let choices = dialogs::reconcile_choices(file_trust, entry.as_ref().map(|e| e.status));
            let target = TrustTarget {
                path: file,
                destination: entry.and_then(|entry| entry.destination),
            };
            match choices {
                (true, false) => trust.push(target),
                (false, true) => untrust.push(target),
                _ => {}
            }
        }
        (seen.len(), trust, untrust)
    }

    fn show_context_menu(&self, list: &AnalysisList, rows: Vec<RowData>, x: f64, y: f64) {
        let menu = gio::Menu::new();
        if rows.len() == 1 {
            menu.append(Some(&tr("Reconcile File")), Some("analysis.reconcile"));
            if matches!(&rows[0], RowData::Object(row, _) if row.link.is_some()) {
                menu.append(Some(&tr("Go To Rule")), Some("analysis.go-to-rule"));
            }
        } else if rows.len() > 1 {
            let (_, trust, untrust) = self.trust_changes(&rows);
            match (trust.is_empty(), untrust.is_empty()) {
                (true, false) => menu.append(Some(&tr("Untrust Files")), Some("analysis.untrust")),
                (false, true) => menu.append(Some(&tr("Trust Files")), Some("analysis.trust")),
                _ => return,
            }
        } else {
            return;
        }
        self.imp().menu_target.replace(Some(MenuTarget { rows }));

        let lists = self.lists();
        let index = match list.kind() {
            ListKind::Users => 0,
            ListKind::Groups => 1,
            ListKind::Subjects => 2,
            ListKind::Objects => 3,
        };
        let popover = &lists.menus[index];
        popover.set_menu_model(Some(&menu));
        // truncation to whole pixels is intended
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.popup();
    }

    fn install_menu_actions(&self) {
        let group = gio::SimpleActionGroup::new();
        let action = |name: &str, run: fn(PolicyAnalysisPage, Vec<RowData>)| {
            let action = gio::SimpleAction::new(name, None);
            let this = self.downgrade();
            action.connect_activate(move |_, _| {
                if let Some(this) = this.upgrade() {
                    let target = this.imp().menu_target.take();
                    if let Some(target) = target {
                        run(this, target.rows);
                    }
                }
            });
            group.add_action(&action);
        };
        action("reconcile", |page, rows| {
            if let Some(row) = rows.into_iter().next() {
                glib::spawn_future_local(async move { page.reconcile(row).await });
            }
        });
        action("go-to-rule", |page, rows| {
            let Some(RowData::Object(row, _)) = rows.first() else {
                return;
            };
            let (Some(link), Some(system)) = (row.link.clone(), page.system()) else {
                return;
            };
            let this = page.downgrade();
            let generation = page.imp().state.borrow().generation;
            glib::spawn_future_local(async move {
                let draft = system.clone();
                let rule = gio::spawn_blocking(move || link.resolve(&draft.rules_db))
                    .await
                    .ok()
                    .flatten();
                let Some(page) = this.upgrade() else {
                    return;
                };
                if page.root().is_none() || generation != page.imp().state.borrow().generation {
                    return;
                }
                if let Some(id) = rule.filter(|_| {
                    page.system()
                        .is_some_and(|current| Arc::ptr_eq(&system, &current))
                }) {
                    page.ctx().navigator.navigate(PageRequest::RulesAdmin {
                        highlight_rule: Some(id),
                    });
                } else {
                    page.ctx().store.notify_user(
                        tr("The event does not match the current policy."),
                        NotificationKind::Warn,
                    );
                }
            });
        });
        action("trust", |page, rows| {
            glib::spawn_future_local(async move { page.change_trust(rows).await });
        });
        action("untrust", |page, rows| {
            glib::spawn_future_local(async move { page.change_trust(rows).await });
        });
        self.insert_action_group("analysis", Some(&group));
    }

    /// Trust / Untrust Files on several rows, after "Confirm Trust Changes".
    async fn change_trust(&self, rows: Vec<RowData>) {
        let Some(window) = self.window() else {
            return;
        };
        let store = &self.ctx().store;
        let revision = store.state().revision;
        let (total, trust, untrust) = self.trust_changes(&rows);
        if !dialogs::confirm_trust_changes(&window, total, trust.len(), untrust.len()).await {
            return;
        }
        if store.state().revision != revision {
            return;
        }
        if !trust.is_empty() {
            apply::files(store, trust, TrustActionKind::Add).await;
        }
        if !untrust.is_empty() {
            apply::files(store, untrust, TrustActionKind::Del).await;
        }
    }

    // ---- toolbar -----------------------------------------------------------

    /// Time button updates the filter without re-importing the log.
    async fn select_time(&self) {
        let Some(window) = self.window() else {
            return;
        };
        let current = self.imp().state.borrow().window;
        if let Some(chosen) = dialogs::select_time(&window, current).await {
            self.imp().state.borrow_mut().window = chosen;
            self.imp().delay_label.set_text(&chosen.display());
            if self.imp().limit_time.is_active() {
                self.apply_time_limit();
            } else {
                self.imp().limit_time.set_active(true);
            }
        }
    }

    /// Open File button (debug logs): analyze another file.
    async fn open_file(&self) {
        let Some(window) = self.window() else {
            return;
        };
        let dialog = gtk::FileDialog::builder()
            .title(tr("Open File"))
            .modal(true)
            .build();
        let Ok(file) = dialog.open_future(Some(&window)).await else {
            return;
        };
        let Some(path) = file.path().filter(|p| p.is_file()) else {
            return;
        };
        let from_profiler = matches!(
            self.source(),
            Some(LogSource::DebugLog {
                from_profiler: true,
                ..
            })
        );
        self.imp().source.replace(Some(LogSource::DebugLog {
            path,
            from_profiler,
        }));
        self.imp().state.borrow_mut().clear_selection();
        self.refresh();
    }

    fn actions(&self) -> ActionGroups {
        let this = self.downgrade();
        let refresh = UiAction::new(
            tr("Refresh"),
            tr("Refresh Data"),
            "view-refresh",
            move || {
                if let Some(this) = this.upgrade() {
                    this.refresh();
                }
            },
        );
        let second = match self.source() {
            Some(LogSource::Syslog | LogSource::Audit) => {
                let this = self.downgrade();
                UiAction::new(
                    tr("Time"),
                    tr("Time Selection"),
                    "alarm-symbolic",
                    move || {
                        if let Some(this) = this.upgrade() {
                            glib::spawn_future_local(async move { this.select_time().await });
                        }
                    },
                )
            }
            _ => {
                let this = self.downgrade();
                UiAction::new(
                    tr("Open File"),
                    tr("Open Log File"),
                    "document-open",
                    move || {
                        if let Some(this) = this.upgrade() {
                            glib::spawn_future_local(async move { this.open_file().await });
                        }
                    },
                )
            }
        };
        ActionGroups::new().with_group("analyze", [refresh, second])
    }
}

fn key_of(id: Option<u32>) -> Vec<String> {
    id.map(|id| vec![id.to_string()]).unwrap_or_default()
}

fn id_of(keys: &[String]) -> Option<u32> {
    keys.last().and_then(|k| k.parse().ok())
}

/// [`Page`] adapter.
pub struct AnalysisPage(PolicyAnalysisPage);

impl AnalysisPage {
    pub fn new(ctx: &PageContext, source: LogSource) -> AnalysisPage {
        AnalysisPage(PolicyAnalysisPage::new(ctx, source))
    }
}

impl Page for AnalysisPage {
    fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }

    fn actions(&self) -> ActionGroups {
        self.0.actions()
    }
}
