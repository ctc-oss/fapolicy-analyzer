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

//! The main application window, replacing `main_window.py` / `main_window.glade`.

mod imp;

use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use crate::build_info::BuildInfo;
use crate::config::UiConfig;
use crate::daemon::{Daemon, FapdStatus};
use crate::i18n::tr;
use crate::page::{self, LogSource, Navigator, PageContext, PageRequest, PageSelection};
use crate::profiler::ProfilerService;
use crate::session::SessionManager;
use crate::stats::StatsService;
use crate::store::{NotificationKind, Store};
use crate::toolbar::{ActionGroups, UiAction};
use crate::trust::TrustChecker;
use crate::{deploy, dialogs, privilege, strings, AUDIT_AVAILABLE, STATS_AVAILABLE};

/// Everything the window needs from the application, provided at construction.
pub struct WindowContext {
    pub store: Store,
    pub daemon: Daemon,
    pub trust: TrustChecker,
    pub profiler: ProfilerService,
    pub stats: StatsService,
    pub session: SessionManager,
    pub ui_config: UiConfig,
}

glib::wrapper! {
    pub struct MainWindow(ObjectSubclass<imp::MainWindow>)
        @extends gtk::ApplicationWindow, gtk::Window, gtk::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

/// Menu accelerators, registered with the application so the menus display them.
pub const ACCELS: &[(&str, &[&str])] = &[
    ("win.quit", &["<Control>q"]),
    ("win.session-open", &["<Control>o"]),
    ("win.session-save", &["<Control>s"]),
    ("win.session-save-as", &["<Control><Shift>s"]),
    ("win.help", &["F1"]),
];

impl MainWindow {
    pub fn new(app: &gtk::Application, ctx: WindowContext) -> MainWindow {
        let window: MainWindow = glib::Object::builder().property("application", app).build();
        if window.imp().ctx.set(ctx).is_err() {
            unreachable!("context is set exactly once, here");
        }
        window.setup();
        window
    }

    fn ctx(&self) -> &WindowContext {
        self.imp()
            .ctx
            .get()
            .expect("MainWindow is always constructed through MainWindow::new")
    }

    /// One-time wiring after construction (the Python `__init__` body).
    fn setup(&self) {
        let imp = self.imp();
        let ctx = self.ctx();

        let title = self.title().map(|t| t.to_string()).unwrap_or_default();
        let _ = imp.base_title.set(title);

        imp.main_content.add_css_class("analyzer-content");
        imp.notification.bind(&ctx.store);

        // Initial menu state
        let is_root = ctx.daemon.control_permitted();
        self.action_set_enabled("win.session-restore", false);
        self.action_set_enabled("win.profiler", privilege::profiler_enabled(is_root));
        self.action_set_enabled("win.analyze-audit", AUDIT_AVAILABLE);
        self.action_set_enabled("win.stats-view", STATS_AVAILABLE);
        self.show_daemon_status(FapdStatus::Unknown);

        let _ = imp.base_actions.set(self.window_actions());
        self.rebuild_toolbar();

        self.subscribe_to_store();
    }

    /// Toolbar actions available on every page.
    fn window_actions(&self) -> ActionGroups {
        let store = self.ctx().store.clone();
        let win = self.downgrade();
        let deploy = UiAction::new(
            strings::deploy_label(),
            strings::deploy_tooltip(),
            "system-software-update",
            move || {
                if let Some(win) = win.upgrade() {
                    glib::spawn_future_local(async move { win.deploy().await });
                }
            },
        );
        let win = self.downgrade();
        let deploy = deploy.with_sensitivity(move || {
            let deploying = win.upgrade().is_some_and(|w| w.imp().deploying.get());
            store.state().can_deploy() && !deploying
        });
        ActionGroups::new().with_group("actions", [deploy])
    }

    fn subscribe_to_store(&self) {
        let store = &self.ctx().store;
        let win = self.downgrade();
        let dirty = store.select(
            |state| state.is_dirty(),
            move |dirty| {
                if let Some(win) = win.upgrade() {
                    win.show_dirty(*dirty);
                }
            },
        );

        let win = self.downgrade();
        let daemon = store.select(
            |state| state.daemon_status,
            move |status| {
                if let Some(win) = win.upgrade() {
                    win.show_daemon_status(*status);
                }
            },
        );

        let win = self.downgrade();
        let profiling = store.select(
            |state| state.profiler.phase,
            move |_| {
                if let Some(win) = win.upgrade() {
                    win.rebuild_toolbar();
                    win.show_daemon_status(win.ctx().store.state().daemon_status);
                }
            },
        );
        self.imp()
            .subscriptions
            .replace(vec![dirty, daemon, profiling]);
    }

    /// Title gets a leading "*" while there are undeployed changesets.
    fn show_dirty(&self, dirty: bool) {
        let imp = self.imp();
        let base = imp.base_title.get().map(String::as_str).unwrap_or_default();
        let title = if dirty {
            format!("*{base}")
        } else {
            base.to_string()
        };
        self.set_title(Some(&title));
        imp.toolbar.refresh_sensitivity();
    }

    fn show_daemon_status(&self, status: FapdStatus) {
        let light = &self.imp().fapd_status_light;
        light.set_icon_name(Some(status.icon_name()));
        light.set_tooltip_text(Some(status.tooltip()));

        let permitted = self
            .imp()
            .ctx
            .get()
            .is_some_and(|ctx| ctx.daemon.control_permitted());
        let (start, stop) = status.controls_enabled(
            permitted && !self.imp().deploying.get() && !self.ctx().profiler.is_running(),
        );
        self.action_set_enabled("win.fapd-start", start);
        self.action_set_enabled("win.fapd-stop", stop);
    }

    /// Startup work once the window is visible (the Python `on_start` plus the
    /// initial-page load from `on_next_application`).
    pub async fn start(&self) {
        let ctx = self.ctx();

        ctx.trust.check_all();

        self.offer_session_restore().await;

        let status = ctx.daemon.refresh(&ctx.store).await;
        if privilege::daemon_monitoring_enabled() && status != FapdStatus::Unknown {
            let monitor = ctx.daemon.spawn_monitor(ctx.store.clone());
            self.imp().monitor.replace(Some(monitor));
        }

        let initial = ctx.ui_config.initial_page();
        self.open_selection(initial).await;
    }

    async fn offer_session_restore(&self) {
        let ctx = self.ctx();
        let found = ctx.session.detect_previous_session();
        self.action_set_enabled("win.session-restore", found);
        if found && dialogs::restore_prior_session(self).await {
            self.restore_session().await;
        }
    }

    // ---- navigation --------------------------------------------------------

    fn page_context(&self) -> PageContext {
        let ctx = self.ctx();
        PageContext {
            store: ctx.store.clone(),
            daemon: ctx.daemon.clone(),
            trust: ctx.trust.clone(),
            profiler: ctx.profiler.clone(),
            stats: ctx.stats.clone(),
            navigator: Rc::new(WindowNavigator(self.downgrade())),
        }
    }

    /// Navigate from a synchronous callback.
    fn navigate_later(&self, request: PageRequest) {
        let win = self.clone();
        glib::spawn_future_local(async move { win.navigate(request).await });
    }

    fn unsaved_page(&self) -> Option<page::UnsavedChanges> {
        self.imp()
            .page
            .borrow()
            .as_ref()
            .and_then(|page| page.unsaved_changes())
    }

    /// Replace the current page, confirming first if it has unsaved edits
    /// (the Python `__pack_main_content`).
    pub async fn navigate(&self, request: PageRequest) {
        if let Some(kind) = self.unsaved_page() {
            if !dialogs::discard_unsaved_page(self, kind).await {
                return;
            }
        }

        log::debug!("navigating to {request:?}");
        let page = page::route(request, &self.page_context());
        self.set_page(page);
    }

    fn set_page(&self, page: Box<dyn page::Page>) {
        let imp = self.imp();
        if let Some(old) = imp.page.take() {
            imp.main_content.remove(&old.widget());
        }
        let widget = page.widget();
        widget.set_vexpand(true);
        imp.main_content.append(&widget);
        imp.page.replace(Some(page));
        self.rebuild_toolbar();
    }

    fn rebuild_toolbar(&self) {
        let imp = self.imp();
        let base = imp.base_actions.get().cloned().unwrap_or_default();
        let page = imp
            .page
            .borrow()
            .as_ref()
            .map(|p| p.actions())
            .unwrap_or_default();
        let base = if self.ctx().profiler.is_running()
            && !page.groups().any(|(name, _)| name == "profiler")
        {
            let service = self.ctx().profiler.clone();
            let store = self.ctx().store.clone();
            let stop = UiAction::new(
                tr("Stop"),
                tr("Stop Profiling"),
                "media-playback-stop",
                move || service.stop(),
            )
            .with_sensitivity(move || {
                store.state().profiler.phase != crate::store::ProfilerPhase::Stopping
            });
            base.with_group("actions", [stop])
        } else {
            base
        };
        let merged = base.merge(&page);
        imp.toolbar.rebuild(&merged);
    }

    /// Open a page chosen by `PageSelection` (menu or config), prompting for
    /// a file where the page needs one.
    async fn open_selection(&self, selection: PageSelection) {
        let request = match selection {
            PageSelection::TrustDatabaseAdmin => PageRequest::TrustDatabaseAdmin,
            PageSelection::RulesAdmin => PageRequest::RulesAdmin {
                highlight_rule: None,
            },
            PageSelection::AnalyzeAudit => PageRequest::PolicyAnalysis(LogSource::Audit),
            PageSelection::AnalyzeSyslog => PageRequest::PolicyAnalysis(LogSource::Syslog),
            PageSelection::AnalyzeFromDebug => return self.analyze_debug_log().await,
            PageSelection::Profiler => PageRequest::Profiler,
            PageSelection::Config => PageRequest::Config,
            PageSelection::TrustFilter => PageRequest::TrustFilter,
            PageSelection::StatsView => PageRequest::StatsView,
        };
        self.navigate(request).await;
    }

    async fn analyze_debug_log(&self) {
        let dialog = gtk::FileDialog::builder()
            .title(strings::open_file_label())
            .modal(true)
            .build();
        if let Some(path) = chosen_path(dialog.open_future(Some(self)).await) {
            self.navigate(PageRequest::PolicyAnalysis(LogSource::DebugLog {
                path,
                from_profiler: false,
            }))
            .await;
        }
    }

    // ---- deploy ------------------------------------------------------------

    /// The Deploy toolbar button. Disabled while a deployment is in progress.
    async fn deploy(&self) {
        let imp = self.imp();
        if imp.deploying.replace(true) {
            return;
        }
        imp.toolbar.refresh_sensitivity();

        let ctx = self.ctx();
        self.show_daemon_status(ctx.store.state().daemon_status);
        let unsaved = self.unsaved_page();
        deploy::deploy_changesets(self, &ctx.store, unsaved).await;
        let status = ctx.daemon.refresh(&ctx.store).await;
        imp.deploying.set(false);
        self.show_daemon_status(status);
        imp.toolbar.refresh_sensitivity();
    }

    // ---- session -----------------------------------------------------------

    async fn open_session(&self) {
        let dialog = session_file_dialog(&strings::open_file_label());
        let Some(path) = chosen_path(dialog.open_future(Some(self)).await) else {
            return;
        };
        let ctx = self.ctx();
        match ctx.session.open_edit_session(&path, &ctx.store).await {
            // Session > Save now writes back to the file that was opened
            Ok(()) => {
                self.imp().session_file.replace(Some(path));
            }
            Err(e) => {
                log::error!("opening session failed: {e}");
                let title = strings::session_open_error(&path.display().to_string());
                let text = match e {
                    crate::session::SessionError::Apply { reason, .. } => {
                        format!("{title}\n{reason}")
                    }
                    _ => title,
                };
                ctx.store.notify_user(text, NotificationKind::Error);
            }
        }
    }

    pub(super) async fn restore_session(&self) {
        let ctx = self.ctx();
        if !ctx.session.restore_previous_session(&ctx.store).await {
            ctx.store
                .notify_user(strings::autosave_restore_error(), NotificationKind::Error);
            return;
        }
        self.action_set_enabled("win.session-restore", false);
    }

    async fn save_session(&self) {
        crate::operations::idle(&self.ctx().store).await;
        let current = self.imp().session_file.borrow().clone();
        match current {
            Some(path) => {
                self.write_session(&path).await;
            }
            None => self.save_session_as().await,
        }
    }

    async fn save_session_as(&self) {
        let dialog = session_file_dialog(&strings::save_as_file_label());
        // GTK4's save dialog confirms overwrites itself
        if let Some(path) = chosen_path(dialog.save_future(Some(self)).await) {
            if self.write_session(&path).await {
                self.imp().session_file.replace(Some(path));
            }
        }
    }

    async fn write_session(&self, path: &std::path::Path) -> bool {
        let ctx = self.ctx();
        match ctx.session.save_current(&ctx.store, path).await {
            Ok(()) => true,
            Err(e) => {
                log::error!("saving session failed: {e}");
                let text = strings::session_save_error(&path.display().to_string());
                ctx.store.notify_user(text, NotificationKind::Error);
                false
            }
        }
    }

    // ---- help --------------------------------------------------------------

    fn show_about(&self) {
        let about = gtk::AboutDialog::builder()
            .transient_for(self)
            .modal(true)
            // Preserve the Glade msgid, including its spelling, for gettext.
            .title(tr("About File Acccess Policy Analyzer"))
            .program_name("File Access Policy Analyzer")
            .version(format!("v{}", env!("CARGO_PKG_VERSION")))
            .comments(BuildInfo::embedded().summary())
            .website("https://github.com/ctc-oss/fapolicy-analyzer/wiki")
            .website_label(tr("Visit our Wiki for more information"))
            .logo_icon_name("changes-prevent")
            .license_type(gtk::License::Gpl30)
            .build();
        about.add_css_class("analyzer-about");
        about.present();
    }
}

/// [`Navigator`] for pages; holds the window weakly so pages don't keep it alive.
struct WindowNavigator(glib::WeakRef<MainWindow>);

impl Navigator for WindowNavigator {
    fn navigate(&self, request: PageRequest) {
        if let Some(win) = self.0.upgrade() {
            win.navigate_later(request);
        }
    }

    fn refresh_toolbar(&self) {
        if let Some(win) = self.0.upgrade() {
            win.imp().toolbar.refresh_sensitivity();
        }
    }
}

/// File chooser for session JSON files.
fn session_file_dialog(title: &str) -> gtk::FileDialog {
    let sessions = gtk::FileFilter::new();
    sessions.set_name(Some(&strings::fa_session_files_filter_label()));
    sessions.add_pattern("*.json");

    let any = gtk::FileFilter::new();
    any.set_name(Some(&strings::any_files_filter_label()));
    any.add_pattern("*");

    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&sessions);
    filters.append(&any);

    gtk::FileDialog::builder()
        .title(title)
        .modal(true)
        .filters(&filters)
        .default_filter(&sessions)
        .build()
}

/// Local path from a file dialog result; `None` when cancelled or not a local file.
fn chosen_path(result: Result<gio::File, glib::Error>) -> Option<PathBuf> {
    match result {
        Ok(file) => file.path(),
        Err(e)
            if e.matches(gtk::DialogError::Dismissed) || e.matches(gtk::DialogError::Cancelled) =>
        {
            None
        }
        Err(e) => {
            log::warn!("file dialog failed: {e}");
            None
        }
    }
}
