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

//! Tool > Profiler, replacing `profiler_page.py`: run a target under a profiling
//! fapolicyd, watch it, then read its output or analyze the events it caused.
//!
//! The run itself belongs to [`crate::profiler::ProfilerService`]; this page only
//! edits the form and renders the store's profiler state, so it can be closed and
//! reopened while a target runs.

use std::cell::{Cell, OnceCell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use crate::i18n::tr;
use crate::page::{LogSource, Page, PageContext, PageRequest};
use crate::profiler::args::ProfilerForm;
use crate::profiler::output::{done_markup, progress_markup, read_log, LogSection};
use crate::store::{Action, ProfilerAction, ProfilerPhase};
use crate::toolbar::{ActionGroups, UiAction};

mod imp {
    use super::*;
    use crate::store::Subscription;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(file = "../../resources/ui/profiler_page.ui")]
    pub struct ProfilerPage {
        #[template_child]
        pub(super) form: TemplateChild<gtk::Grid>,
        #[template_child]
        pub(super) execute_entry: TemplateChild<gtk::Entry>,
        #[template_child]
        pub(super) args_entry: TemplateChild<gtk::Entry>,
        #[template_child]
        pub(super) user_entry: TemplateChild<gtk::Entry>,
        #[template_child]
        pub(super) dir_entry: TemplateChild<gtk::Entry>,
        #[template_child]
        pub(super) env_entry: TemplateChild<gtk::Entry>,
        #[template_child]
        pub(super) output: TemplateChild<gtk::TextView>,

        pub(super) ctx: OnceCell<PageContext>,
        /// Serial of the finished run whose logs are shown (or being read).
        pub(super) shown_run: Cell<u64>,
        pub(super) subscription: RefCell<Option<Subscription>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ProfilerPage {
        const NAME: &'static str = "FapolicyProfilerPage";
        type Type = super::ProfilerPageWidget;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ProfilerPage {
        fn dispose(&self) {
            self.subscription.take();
            self.dispose_template();
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for ProfilerPage {}
}

glib::wrapper! {
    pub struct ProfilerPageWidget(ObjectSubclass<imp::ProfilerPage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ProfilerPageWidget {
    pub fn new(ctx: &PageContext) -> ProfilerPageWidget {
        let page: ProfilerPageWidget = glib::Object::new();
        let _ = page.imp().ctx.set(ctx.clone());

        // the form of the last run comes back with the page (`needs_state`)
        let form = ctx.store.state().profiler.form.clone();
        page.set_form(&form);

        let this = page.downgrade();
        let subscription = ctx.store.select(
            |state| {
                let p = &state.profiler;
                (
                    p.phase,
                    p.pid,
                    p.elapsed,
                    p.stopping_ticks,
                    p.finished.as_ref().map(|f| f.serial),
                )
            },
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.render();
                }
            },
        );
        page.imp().subscription.replace(Some(subscription));
        page.render();
        page
    }

    fn ctx(&self) -> &PageContext {
        self.imp()
            .ctx
            .get()
            .expect("ProfilerPage is always constructed through ProfilerPage::new")
    }

    fn form(&self) -> ProfilerForm {
        let imp = self.imp();
        ProfilerForm {
            executable: imp.execute_entry.text().to_string(),
            arguments: imp.args_entry.text().to_string(),
            user: imp.user_entry.text().to_string(),
            directory: imp.dir_entry.text().to_string(),
            env: imp.env_entry.text().to_string(),
        }
    }

    fn set_form(&self, form: &ProfilerForm) {
        let imp = self.imp();
        imp.execute_entry.set_text(&form.executable);
        imp.args_entry.set_text(&form.arguments);
        imp.user_entry.set_text(&form.user);
        imp.dir_entry.set_text(&form.directory);
        imp.env_entry.set_text(&form.env);
    }

    fn set_output(&self, markup: &str) {
        let buffer = self.imp().output.buffer();
        buffer.set_text("");
        let mut end = buffer.end_iter();
        buffer.insert_markup(&mut end, markup);
    }

    /// Show the store's profiler state.
    fn render(&self) {
        let (progress, running, finished) = {
            let state = self.ctx().store.state();
            let p = &state.profiler;
            (progress_markup(p), p.is_running(), p.finished.clone())
        };
        self.imp().form.set_sensitive(!running);
        self.ctx().navigator.refresh_toolbar();

        if let Some(markup) = progress {
            self.imp().shown_run.set(0);
            self.set_output(&markup);
            return;
        }
        let Some(run) = finished else {
            self.imp().shown_run.set(0);
            self.set_output("");
            return;
        };
        if self.imp().shown_run.replace(run.serial) == run.serial {
            return;
        }
        // read the logs off the main thread; they can be large
        let this = self.downgrade();
        glib::spawn_future_local(async move {
            let sections = gio::spawn_blocking(move || {
                run.logs
                    .as_ref()
                    .map(|logs| {
                        [
                            (format!("`{}` stdout", run.display), logs.stdout.clone()),
                            (format!("`{}` stderr", run.display), logs.stderr.clone()),
                            (
                                tr("fapolicyd (permissive, active policy unconfirmed)"),
                                logs.events.clone(),
                            ),
                        ]
                        .into_iter()
                        .map(|(title, path)| LogSection {
                            content: read_log(&path),
                            title,
                            path,
                        })
                        .collect::<Vec<_>>()
                    })
                    .map(|sections| {
                        (
                            run.serial,
                            done_markup(&run.form, &sections, run.error.as_deref()),
                        )
                    })
                    .unwrap_or_else(|| {
                        (
                            run.serial,
                            done_markup(&run.form, &[], run.error.as_deref()),
                        )
                    })
            })
            .await;
            let (Some(this), Ok((serial, markup))) = (this.upgrade(), sections) else {
                return;
            };
            if this.imp().shown_run.get() == serial {
                this.set_output(&markup);
            }
        });
    }

    fn start(&self) {
        let form = self.form();
        self.ctx().profiler.start(&form);
    }

    fn stop(&self) {
        self.ctx().profiler.stop();
    }

    /// Analyze: open the policy analysis page on the run's fapolicyd events.
    fn analyze(&self) {
        let events = self
            .ctx()
            .store
            .state()
            .profiler
            .analysis_log()
            .map(|logs| logs.events.clone());
        if let Some(path) = events {
            self.ctx()
                .navigator
                .navigate(PageRequest::PolicyAnalysis(LogSource::DebugLog {
                    path,
                    from_profiler: true,
                }));
        }
    }

    fn clear(&self) {
        self.set_form(&ProfilerForm::default());
        self.ctx()
            .store
            .dispatch(Action::Profiler(ProfilerAction::Cleared));
    }

    fn actions(&self) -> ActionGroups {
        let store = self.ctx().store.clone();
        let phase = move || store.state().profiler.phase;
        let store = self.ctx().store.clone();
        let has_log = move || store.state().profiler.analysis_log().is_some();

        let action = |name: &str, tooltip: &str, icon: &str, run: fn(&ProfilerPageWidget)| {
            let this = self.downgrade();
            UiAction::new(tr(name), tr(tooltip), icon, move || {
                if let Some(this) = this.upgrade() {
                    run(&this);
                }
            })
        };

        let store = self.ctx().store.clone();
        let start = action(
            "Start",
            "Start Profiling",
            "media-playback-start",
            Self::start,
        )
        .with_sensitivity(move || store.state().can_profile());
        let stoppable = phase.clone();
        let stop = action("Stop", "Stop Profiling", "media-playback-stop", Self::stop)
            .with_sensitivity(move || {
                matches!(
                    stoppable(),
                    ProfilerPhase::Starting | ProfilerPhase::Running
                )
            });
        let idle = phase.clone();
        let analyze = action(
            "Analyze",
            "Analyze Output",
            "applications-science",
            Self::analyze,
        )
        .with_sensitivity(move || idle() == ProfilerPhase::Idle && has_log());
        let clear = action("Clear", "Clear Fields", "edit-clear", Self::clear)
            .with_sensitivity(move || phase() == ProfilerPhase::Idle);

        ActionGroups::new().with_group("profiler", [start, stop, analyze, clear])
    }
}

/// [`Page`] adapter.
pub struct ProfilerPage(ProfilerPageWidget);

impl ProfilerPage {
    pub fn new(ctx: &PageContext) -> ProfilerPage {
        ProfilerPage(ProfilerPageWidget::new(ctx))
    }
}

impl Page for ProfilerPage {
    fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }

    fn actions(&self) -> ActionGroups {
        self.0.actions()
    }
}
