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

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::WindowContext;
use crate::notification::Notification;
use crate::page::{LogSource, Page, PageRequest};
use crate::store::Subscription;
use crate::toolbar::{ActionGroups, ActionToolbar};

#[derive(Default, gtk::CompositeTemplate)]
#[template(file = "../../resources/ui/main_window.ui")]
pub struct MainWindow {
    #[template_child]
    pub(super) overlay: TemplateChild<gtk::Overlay>,
    #[template_child]
    pub(super) notification: TemplateChild<Notification>,
    #[template_child]
    pub(super) toolbar: TemplateChild<ActionToolbar>,
    #[template_child]
    pub(super) main_content: TemplateChild<gtk::Box>,
    #[template_child]
    pub(super) fapd_status_light: TemplateChild<gtk::Image>,

    pub(super) ctx: OnceCell<WindowContext>,
    /// The window's own toolbar actions (Deploy); pages' actions merge after these.
    pub(super) base_actions: OnceCell<ActionGroups>,
    /// Title from the template, before the "*" dirty marker is added.
    pub(super) base_title: OnceCell<String>,
    pub(super) page: RefCell<Option<Box<dyn Page>>>,
    /// File used by Session > Save; set by Open and Save As.
    pub(super) session_file: RefCell<Option<PathBuf>>,
    pub(super) subscriptions: RefCell<Vec<Subscription>>,
    pub(super) monitor: RefCell<Option<glib::JoinHandle<()>>>,
    /// A deployment is running (Deploy is disabled meanwhile).
    pub(super) deploying: Cell<bool>,
    /// Set once the user agreed to discard unapplied changes, so the second
    /// close request goes through.
    pub(super) close_confirmed: Cell<bool>,
    closing: Cell<bool>,
}

#[glib::object_subclass]
impl ObjectSubclass for MainWindow {
    const NAME: &'static str = "FapolicyMainWindow";
    type Type = super::MainWindow;
    type ParentType = gtk::ApplicationWindow;

    fn class_init(klass: &mut Self::Class) {
        // Custom widgets referenced by the template must be registered first.
        Notification::ensure_type();
        ActionToolbar::ensure_type();
        klass.bind_template();
        install_actions(klass);
    }

    fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
        obj.init_template();
    }
}

/// Menu actions. Names match `<attribute name="action">` in main_window.ui.
fn install_actions(klass: &mut <MainWindow as ObjectSubclass>::Class) {
    use super::MainWindow as W;

    // File
    klass.install_action("win.quit", None, |win: &W, _, _| win.close());

    // Analyze
    klass.install_action("win.analyze-syslog", None, |win: &W, _, _| {
        win.navigate_later(PageRequest::PolicyAnalysis(LogSource::Syslog));
    });
    klass.install_action("win.analyze-audit", None, |win: &W, _, _| {
        win.navigate_later(PageRequest::PolicyAnalysis(LogSource::Audit));
    });
    klass.install_action_async("win.analyze-debug-log", None, |win: W, _, _| async move {
        win.analyze_debug_log().await;
    });

    // Tool
    klass.install_action("win.trust", None, |win: &W, _, _| {
        win.navigate_later(PageRequest::TrustDatabaseAdmin);
    });
    klass.install_action("win.rules", None, |win: &W, _, _| {
        win.navigate_later(PageRequest::RulesAdmin {
            highlight_rule: None,
        });
    });
    klass.install_action("win.profiler", None, |win: &W, _, _| {
        win.navigate_later(PageRequest::Profiler);
    });

    // Daemon
    klass.install_action_async("win.fapd-start", None, |win: W, _, _| async move {
        let ctx = win.ctx();
        ctx.daemon.start(&ctx.store).await;
    });
    klass.install_action_async("win.fapd-stop", None, |win: W, _, _| async move {
        let ctx = win.ctx();
        ctx.daemon.stop(&ctx.store).await;
    });
    klass.install_action("win.config", None, |win: &W, _, _| {
        win.navigate_later(PageRequest::Config);
    });
    klass.install_action("win.trust-filter", None, |win: &W, _, _| {
        win.navigate_later(PageRequest::TrustFilter);
    });
    klass.install_action("win.stats-view", None, |win: &W, _, _| {
        win.navigate_later(PageRequest::StatsView);
    });

    // Session
    klass.install_action_async("win.session-open", None, |win: W, _, _| async move {
        win.open_session().await;
    });
    klass.install_action_async("win.session-restore", None, |win: W, _, _| async move {
        win.restore_session().await;
    });
    klass.install_action_async("win.session-save", None, |win: W, _, _| async move {
        win.save_session().await;
    });
    klass.install_action_async("win.session-save-as", None, |win: W, _, _| async move {
        win.save_session_as().await;
    });

    // Help
    klass.install_action("win.help", None, |win: &W, _, _| {
        crate::help::show_user_guide(win)
    });
    klass.install_action("win.about", None, |win: &W, _, _| win.show_about());

    // Keyboard shortcuts (the menu shows them via Application::set_accels_for_action)
    let ctrl = gdk::ModifierType::CONTROL_MASK;
    klass.add_binding_action(gdk::Key::q, ctrl, "win.quit");
    klass.add_binding_action(gdk::Key::o, ctrl, "win.session-open");
    klass.add_binding_action(gdk::Key::s, ctrl, "win.session-save");
    klass.add_binding_action(
        gdk::Key::s,
        ctrl | gdk::ModifierType::SHIFT_MASK,
        "win.session-save-as",
    );
    klass.add_binding_action(gdk::Key::F1, gdk::ModifierType::empty(), "win.help");
    // Let child editors and search entries handle Escape first.
    klass.add_binding(gdk::Key::Escape, gdk::ModifierType::empty(), |win| {
        win.imp().notification.dismiss_key()
    });
}

impl ObjectImpl for MainWindow {
    fn dispose(&self) {
        if let Some(monitor) = self.monitor.take() {
            monitor.abort();
        }
        // A focused search entry must lose focus while it still belongs
        // to a window. Unparenting it first leaves GTK without a root
        // when it unwinds the focus chain on Ctrl+Q.
        gtk::prelude::GtkWindowExt::set_focus(&*self.obj(), gtk::Widget::NONE);
        self.subscriptions.take();
        self.page.take();
        // Detach the outer box before disposing its template children.
        self.obj().set_child(gtk::Widget::NONE);
        self.dispose_template();
    }
}

impl WidgetImpl for MainWindow {}

impl WindowImpl for MainWindow {
    /// Replaces `on_delete_event` / `on_destroy`: confirm before discarding
    /// unstaged edits or changesets that were never deployed.
    fn close_request(&self) -> glib::Propagation {
        let obj = self.obj();
        let store = &obj.ctx().store;
        if self.close_confirmed.get()
            || (!obj.ctx().profiler.is_running()
                && !store.mutating()
                && !store.state().is_dirty()
                && obj.unsaved_page().is_none())
        {
            return self.parent_close_request();
        }
        if self.closing.replace(true) {
            return glib::Propagation::Stop;
        }
        let win = obj.clone();
        glib::spawn_future_local(async move {
            let store = &win.ctx().store;
            crate::operations::idle(store).await;
            let dirty = store.state().is_dirty() || win.unsaved_page().is_some();
            if !dirty || crate::dialogs::discard_unapplied_changes(&win).await {
                win.set_sensitive(false);
                if win.ctx().profiler.stop_before_close().await {
                    win.imp().close_confirmed.set(true);
                    win.close();
                } else {
                    win.set_sensitive(true);
                    win.imp().closing.set(false);
                }
            } else {
                win.imp().closing.set(false);
            }
        });
        glib::Propagation::Stop
    }
}

impl ApplicationWindowImpl for MainWindow {}
