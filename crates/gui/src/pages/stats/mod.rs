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

/// Keep the backend detail (including the selected FIFO) as PyO3 does.
fn flush_notice(result: Result<(), fapolicy_daemon::error::Error>) -> (String, NotificationKind) {
    match result {
        Ok(()) => (
            tr("Cache flush requested. Activation is unconfirmed."),
            NotificationKind::Info,
        ),
        Err(error) => (
            format!("failed to signal cache flush: {error}"),
            NotificationKind::Error,
        ),
    }
}

/// Match datetime.fromtimestamp's half-even rounding before formatting either
/// the status clocks or the chart labels, including a carry to the next second.
fn report_time(time: f64) -> Option<(glib::DateTime, u32)> {
    let micros = (time.fract() * 1e6).round_ties_even() as i64;
    let seconds = (time as i64).checked_add(micros.div_euclid(1_000_000))?;
    let date = glib::DateTime::from_unix_local(seconds).ok()?;
    Some((date, micros.rem_euclid(1_000_000) as u32))
}

fn report_status(rec: &Rec, ts: &RecTs) -> String {
    let stamp = |time: Option<std::time::SystemTime>| {
        time.and_then(|t| report_time(epoch(t)))
            .and_then(|(dt, _)| dt.format("%Y-%m-%d %H:%M:%S").ok())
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
        pub(super) summary: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) status: TemplateChild<gtk::Label>,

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
            imp.summary.set_text(problem.as_deref().unwrap_or_default());
            return;
        };
        let mut status = report_status(rec, ts);
        if let Some(error) = problem {
            status.push_str(&format!("\n{}\n{error}", tr("Statistics unavailable")));
        }
        imp.status.set_text(&status);
        // Match the selectable label used by the Python viewer. A text
        // buffer can scroll its insertion mark past the totals on startup.
        imp.summary.set_text(&summary(rec));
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
            let (message, kind) =
                match gio::spawn_blocking(fapolicy_daemon::pipe::flush_cache).await {
                    Ok(result) => flush_notice(result),
                    Err(_) => (
                        tr("Failed to flush the fapolicyd cache."),
                        NotificationKind::Error,
                    ),
                };
            if kind == NotificationKind::Error {
                log::error!("{message}");
            } else {
                log::debug!("{message}");
            }
            store.notify_user(message, kind);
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

#[cfg(test)]
mod tests {
    use super::*;
    use fapolicy_daemon::error::Error;

    #[test]
    fn flush_reports_the_fifo_failure_or_an_unconfirmed_request() {
        let failure = Error::FapolicydReloadFail("update FIFO unavailable".into());
        let (message, kind) = flush_notice(Err(failure));
        assert_eq!(kind, NotificationKind::Error);
        assert_eq!(
            message,
            "failed to signal cache flush: update FIFO unavailable"
        );
        let (message, kind) = flush_notice(Ok(()));
        assert_eq!(kind, NotificationKind::Info);
        assert_eq!(message, "Cache flush requested. Activation is unconfirmed.");
    }

    #[test]
    fn timestamps_match_datetime_microseconds_across_second_boundaries() {
        let parts = |time| {
            let (dt, us) = report_time(time).unwrap();
            (dt.to_unix(), us)
        };
        assert_eq!(parts(1_798_768_801.999_999_8), (1_798_768_802, 0));
        assert_eq!(parts(-0.000_001_8), (-1, 999_998));
        assert_eq!(parts(0.000_000_5), (0, 0));
        assert_eq!(parts(0.000_001_5), (0, 2));
    }

    #[test]
    fn partial_reports_keep_the_other_clock_and_reset_warning() {
        let rec = Rec {
            metrics_timestamp: Some(std::time::UNIX_EPOCH),
            error: Some("unreadable state".into()),
            ..Default::default()
        };
        let ts = RecTs {
            resets: vec![false, true, false],
            ..Default::default()
        };
        let status = report_status(&rec, &ts);
        assert!(status.starts_with("State  Unavailable\nMetrics  "));
        assert!(!status.contains("Metrics  Unavailable"));
        assert!(status.ends_with("Dashed lines mark counter resets\nReport unavailable. Retrying…"));
    }
}
