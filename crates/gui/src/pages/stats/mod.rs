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

//! Daemon > Cache Stats, replacing `stats/stats_view_page.py`: fapolicyd's latest
//! report and four charts of the last five minutes, plus "Flush Cache".

mod chart;

use std::cell::{OnceCell, RefCell};

use fapolicy_daemon::stats::Rec;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use crate::i18n::tr;
use crate::page::{Page, PageContext};
use crate::stats::{summary, History};
use crate::store::NotificationKind;
use crate::toolbar::{ActionGroups, UiAction};

use chart::{Series, StatsChart};

struct Charts {
    objects: StatsChart,
    subjects: StatsChart,
    slots: StatsChart,
    evictions: StatsChart,
}

mod imp {
    use super::*;
    use crate::store::Subscription;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(file = "../../../resources/ui/stats_page.ui")]
    pub struct StatsPage {
        #[template_child]
        pub(super) left_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) right_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) summary: TemplateChild<gtk::TextView>,

        pub(super) ctx: OnceCell<PageContext>,
        pub(super) charts: OnceCell<Charts>,
        pub(super) subscription: RefCell<Option<Subscription>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StatsPage {
        const NAME: &'static str = "FapolicyStatsPage";
        type Type = super::StatsPageWidget;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for StatsPage {
        fn dispose(&self) {
            self.subscription.take();
            self.dispose_template();
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for StatsPage {}
}

glib::wrapper! {
    pub struct StatsPageWidget(ObjectSubclass<imp::StatsPage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl StatsPageWidget {
    pub fn new(ctx: &PageContext) -> StatsPageWidget {
        let page: StatsPageWidget = glib::Object::new();
        let imp = page.imp();
        let _ = imp.ctx.set(ctx.clone());

        // chart titles and labels as in stats/views.py
        let charts = Charts {
            objects: StatsChart::new(&tr("Object Cache")),
            subjects: StatsChart::new(&tr("Subject Cache")),
            slots: StatsChart::new(&tr("Slots Used")),
            evictions: StatsChart::new(&tr("Cache Evictions")),
        };
        imp.left_box.append(&charts.evictions);
        imp.right_box.append(&charts.objects);
        imp.right_box.append(&charts.subjects);
        imp.right_box.append(&charts.slots);
        let _ = imp.charts.set(charts);

        let this = page.downgrade();
        let subscription = ctx.store.select(
            |state| (state.stats.samples, state.stats.problem.clone()),
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.render();
                }
            },
        );
        imp.subscription.replace(Some(subscription));
        ctx.stats.start();
        page.render();
        page
    }

    fn ctx(&self) -> &PageContext {
        self.imp()
            .ctx
            .get()
            .expect("StatsPage is always constructed through StatsPage::new")
    }

    fn render(&self) {
        let (history, problem) = {
            let state = self.ctx().store.state();
            (state.stats.history.clone(), state.stats.problem.clone())
        };
        let text = match (history.latest(), problem) {
            (Some(rec), _) => summary(rec),
            (None, Some(problem)) => format!(
                "{}\n\n{problem}\n\n{}",
                tr("Waiting for fapolicyd statistics..."),
                tr("fapolicyd writes them when do_stat_report = 1 in fapolicyd.conf.")
            ),
            (None, None) => tr("Waiting for fapolicyd statistics..."),
        };
        self.imp().summary.buffer().set_text(&text);

        let Some(charts) = self.imp().charts.get() else {
            return;
        };
        let pair = |a: &str, fa: fn(&Rec) -> i32, b: &str, fb: fn(&Rec) -> i32, h: &History| {
            vec![
                Series {
                    label: tr(a),
                    points: h.series(fa),
                },
                Series {
                    label: tr(b),
                    points: h.series(fb),
                },
            ]
        };
        charts.objects.set_series(pair(
            "Hits",
            |r| r.object_hits,
            "Misses",
            |r| r.object_misses,
            &history,
        ));
        charts.subjects.set_series(pair(
            "Hits",
            |r| r.subject_hits,
            "Misses",
            |r| r.subject_misses,
            &history,
        ));
        // the second label is "Subjects" in the Python chart; kept for its msgid
        charts.slots.set_series(pair(
            "Object",
            |r| r.object_slots_in_use.0,
            "Subjects",
            |r| r.subject_slots_in_use.0,
            &history,
        ));
        charts.evictions.set_series(pair(
            "Object",
            |r| r.object_evictions.0,
            "Subject",
            |r| r.subject_evictions.0,
            &history,
        ));
    }

    /// Flush button: ask fapolicyd to flush its caches (`signal_flush_cache`). The
    /// FIFO write can block while nobody reads it, so it runs on a worker.
    fn flush(&self) {
        let store = self.ctx().store.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(fapolicy_daemon::pipe::flush_cache).await;
            match result {
                Ok(Ok(())) => log::info!("fapolicyd cache flush requested"),
                Ok(Err(e)) => {
                    log::error!("failed to signal cache flush: {e:?}");
                    store.notify_user(
                        tr("Failed to flush the fapolicyd cache."),
                        NotificationKind::Error,
                    );
                }
                Err(_) => log::error!("cache flush panicked"),
            }
        });
    }

    fn actions(&self) -> ActionGroups {
        let this = self.downgrade();
        let flush = UiAction::new(tr("Flush"), tr("Flush Cache"), "edit-clear", move || {
            if let Some(this) = this.upgrade() {
                this.flush();
            }
        });
        ActionGroups::new().with_group("stats", [flush])
    }
}

/// [`Page`] adapter.
pub struct StatsPage(StatsPageWidget);

impl StatsPage {
    pub fn new(ctx: &PageContext) -> StatsPage {
        StatsPage(StatsPageWidget::new(ctx))
    }
}

impl Page for StatsPage {
    fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }

    fn actions(&self) -> ActionGroups {
        self.0.actions()
    }
}
