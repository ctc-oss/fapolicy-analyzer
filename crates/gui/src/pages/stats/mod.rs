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

use fapolicy_daemon::stats::{epoch, Rec, RecTs};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use crate::i18n::tr;
use crate::page::{Page, PageContext};
use crate::stats::{series::Plot, summary};
use crate::store::NotificationKind;
use crate::toolbar::{ActionGroups, UiAction};

use chart::StatsChart;

fn report_status(rec: &Rec, ts: &RecTs) -> String {
    let stamp = |time: Option<std::time::SystemTime>| {
        time.and_then(|t| glib::DateTime::from_unix_local(epoch(t).floor() as i64).ok())
            .and_then(|dt| dt.format("%Y-%m-%d %H:%M:%S").ok())
            .map_or_else(|| tr("Unavailable"), |s| s.to_string())
    };
    let mut lines = vec![
        tr("State  {time}").replace("{time}", &stamp(rec.state_timestamp)),
        tr("Metrics  {time}").replace("{time}", &stamp(rec.metrics_timestamp)),
    ];
    if ts.resets.contains(&true) {
        lines.push(tr("Dashed lines mark counter resets"));
    }
    if rec.error.is_some() {
        lines.push(tr("Report unavailable. Retrying…"));
    }
    lines.join("\n")
}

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
        #[template_child]
        pub(super) status: TemplateChild<gtk::Label>,
        pub(super) last_error: RefCell<Option<String>>,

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
        let cache = [tr("Hits"), tr("Misses")];
        let types = [tr("Object"), tr("Subject")];
        let charts = Charts {
            objects: StatsChart::new(&tr("Object Cache"), cache.clone()),
            subjects: StatsChart::new(&tr("Subject Cache"), cache),
            slots: StatsChart::new(&tr("Slots Used"), types.clone()),
            evictions: StatsChart::new(&tr("Cache Evictions"), types),
        };
        charts.evictions.set_vexpand(false);
        imp.left_box.append(&charts.evictions);
        imp.right_box.append(&charts.objects);
        imp.right_box.append(&charts.subjects);
        imp.right_box.append(&charts.slots);
        let _ = imp.charts.set(charts);

        let this = page.downgrade();
        let subscription = ctx.store.select(
            |state| {
                (
                    state.stats.running,
                    state.stats.samples,
                    state.stats.problem.clone(),
                )
            },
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
        let (history, running, problem) = {
            let state = self.ctx().store.state();
            let stats = &state.stats;
            (stats.history.clone(), stats.running, stats.problem.clone())
        };
        let imp = self.imp();
        let Some((rec, ts)) = history.as_deref() else {
            imp.status.set_text(&if running {
                tr("Waiting for reports")
            } else {
                tr("Statistics unavailable")
            });
            imp.summary
                .buffer()
                .set_text(problem.as_deref().unwrap_or_default());
            return;
        };
        let mut status = report_status(rec, ts);
        if let Some(error) = problem {
            status.push_str(&format!("\n{}\n{error}", tr("Statistics unavailable")));
        }
        imp.status.set_text(&status);
        let buffer = imp.summary.buffer();
        buffer.set_text(&summary(rec));
        // The backend appends diagnostics below the totals. Reveal a new
        // problem once, then leave the reader's scroll position alone.
        if *imp.last_error.borrow() != rec.error {
            let target = if rec.error.is_some() {
                buffer.end_iter()
            } else {
                buffer.start_iter()
            };
            buffer.place_cursor(&target);
            imp.summary.scroll_mark_onscreen(&buffer.get_insert());
            imp.last_error.replace(rec.error.clone());
        }
        if let Some(charts) = imp.charts.get() {
            charts
                .objects
                .set_plot(Plot::counters(ts, &ts.object_hits, &ts.object_misses));
            charts
                .subjects
                .set_plot(Plot::counters(ts, &ts.subject_hits, &ts.subject_misses));
            charts.slots.set_plot(Plot::slots(ts));
            charts.evictions.set_plot(Plot::counters(
                ts,
                &ts.object_evictions,
                &ts.subject_evictions,
            ));
        }
    }

    /// Submitting a FIFO request does not prove that the daemon applied it.
    fn flush(&self) {
        let store = self.ctx().store.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(fapolicy_daemon::pipe::flush_cache).await;
            match result {
                Ok(Ok(())) => {
                    store.notify_user(
                        tr("Cache flush requested. Activation is unconfirmed."),
                        NotificationKind::Info,
                    );
                }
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
