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

//! Native Cache Stats charts. Plot the actual report times and mark resets.

use std::cell::RefCell;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, pango};

use crate::i18n::tr;
use crate::stats::chart::{tick_label, value_scale};
use crate::stats::series::Plot;

const COLORS: [&str; 2] = ["#1f77b4", "#ff7f0e"];

fn time_label(time: f64, subsecond: bool) -> String {
    let Ok(dt) = glib::DateTime::from_unix_local(time.floor() as i64) else {
        return tr("Unavailable");
    };
    let Ok(hms) = dt.format("%H:%M:%S") else {
        return tr("Unavailable");
    };
    if subsecond {
        format!("{hms}.{:06}", ((time - time.floor()) * 1e6) as u32)
    } else {
        hms.to_string()
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct StatsChart {
        pub(super) title: RefCell<String>,
        pub(super) labels: RefCell<[String; 2]>,
        pub(super) plot: RefCell<Option<Plot>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StatsChart {
        const NAME: &'static str = "FapolicyStatsChart";
        type Type = super::StatsChart;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for StatsChart {}

    impl WidgetImpl for StatsChart {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Horizontal => (160, 320, -1, -1),
                _ => (150, 158, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().draw(snapshot);
        }
    }
}

glib::wrapper! {
    pub struct StatsChart(ObjectSubclass<imp::StatsChart>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl StatsChart {
    pub fn new(title: &str, labels: [String; 2]) -> StatsChart {
        let chart: StatsChart = glib::Object::builder()
            .property("hexpand", true)
            .property("vexpand", true)
            .build();
        chart.imp().title.replace(title.to_string());
        chart.imp().labels.replace(labels);
        chart.update_property(&[gtk::accessible::Property::Label(title)]);
        chart
    }

    pub fn set_plot(&self, plot: Plot) {
        self.imp().plot.replace(Some(plot));
        self.queue_draw();
    }

    fn layout(&self, markup: &str) -> pango::Layout {
        let layout = self.create_pango_layout(None);
        layout.set_markup(markup);
        layout
    }

    fn draw_text(
        snapshot: &gtk::Snapshot,
        layout: &pango::Layout,
        x: f32,
        y: f32,
        color: &gdk::RGBA,
    ) {
        snapshot.save();
        snapshot.translate(&graphene::Point::new(x, y));
        snapshot.append_layout(layout, color);
        snapshot.restore();
    }

    fn draw(&self, snapshot: &gtk::Snapshot) {
        let (width, height) = (self.width() as f32, self.height() as f32);
        if width < 40.0 || height < 40.0 {
            return;
        }
        let fg = self.color();
        let faint = gdk::RGBA::new(fg.red(), fg.green(), fg.blue(), 0.15);

        // title
        let title = self.layout(&format!(
            "<b>{}</b>",
            glib::markup_escape_text(&self.imp().title.borrow())
        ));
        let (title_w, title_h) = title.pixel_size();
        Self::draw_text(snapshot, &title, (width - title_w as f32) / 2.0, 2.0, &fg);

        let plot = self.imp().plot.borrow();
        let Some(plot) = plot
            .as_ref()
            .filter(|p| p.lines.iter().any(|l| !l.is_empty()))
        else {
            let empty = self.layout(&glib::markup_escape_text(&tr("No measurements")));
            let (w, h) = empty.pixel_size();
            Self::draw_text(
                snapshot,
                &empty,
                (width - w as f32) / 2.0,
                (height - h as f32) / 2.0,
                &fg,
            );
            return;
        };
        let y_scale = value_scale(plot.lines.iter().flatten().map(|p| p.count as f64), 4);
        let x_scale = &plot.span;
        let labels: Vec<pango::Layout> = y_scale
            .ticks
            .iter()
            .map(|t| self.layout(&tick_label(*t)))
            .collect();
        let label_w = labels.iter().map(|l| l.pixel_size().0).max().unwrap_or(0) as f32;
        let label_h = labels.first().map_or(0, |l| l.pixel_size().1) as f32;

        let left = label_w + 10.0;
        // Keep the legend outside the data area, including on a one-point chart.
        let legend = self
            .imp()
            .labels
            .borrow()
            .each_ref()
            .map(|s| self.layout(&glib::markup_escape_text(s)));
        let legend_width = legend
            .iter()
            .map(|l| l.pixel_size().0 as f32 + 32.0)
            .sum::<f32>();
        let mut x = ((width - legend_width) / 2.0).max(0.0);
        let y = title_h as f32 + 5.0;
        for (label, color) in legend.iter().zip(COLORS) {
            let (w, h) = label.pixel_size();
            if let Ok(rgba) = gdk::RGBA::parse(color) {
                snapshot.append_color(
                    &rgba,
                    &graphene::Rect::new(x, y + h as f32 / 2.0 - 1.0, 16.0, 3.0),
                );
            }
            Self::draw_text(snapshot, label, x + 20.0, y, &fg);
            x += w as f32 + 32.0;
        }
        let top = y + label_h * 1.5 + 2.0;
        let right = width - 8.0;
        let bottom = height - 8.0 - label_h;
        let (plot_w, plot_h) = (right - left, bottom - top);
        if plot_w < 10.0 || plot_h < 10.0 {
            return;
        }
        let y_of = |v: f64| bottom - (y_scale.fraction(v) as f32) * plot_h;
        let x_of = |v: f64| left + (0.05 + 0.9 * x_scale.fraction(v) as f32) * plot_w;

        let span = x_scale.max - x_scale.min;
        let time = |at| self.layout(&time_label(at, span > 0.0 && span < 1.0));
        let start = time(x_scale.min);
        let end = time(x_scale.max);
        if span > 0.0 && (start.pixel_size().0 + end.pixel_size().0) as f32 + 8.0 < width {
            Self::draw_text(
                snapshot,
                &start,
                left.min(width - (start.pixel_size().0 + end.pixel_size().0) as f32 - 8.0),
                bottom + 4.0,
                &fg,
            );
            Self::draw_text(
                snapshot,
                &end,
                right - end.pixel_size().0 as f32,
                bottom + 4.0,
                &fg,
            );
        } else {
            Self::draw_text(
                snapshot,
                &end,
                (width - end.pixel_size().0 as f32) / 2.0,
                bottom + 4.0,
                &fg,
            );
        }

        for (tick, label) in y_scale.ticks.iter().zip(&labels) {
            let y = y_of(*tick);
            snapshot.append_color(&faint, &graphene::Rect::new(left, y, plot_w, 1.0));
            let (w, h) = label.pixel_size();
            Self::draw_text(
                snapshot,
                label,
                left - 6.0 - w as f32,
                y - h as f32 / 2.0,
                &fg,
            );
        }

        let cr = snapshot.append_cairo(&graphene::Rect::new(0.0, 0.0, width, height));
        // frame
        cr.set_source_rgba(
            f64::from(fg.red()),
            f64::from(fg.green()),
            f64::from(fg.blue()),
            0.5,
        );
        cr.set_line_width(1.0);
        cr.rectangle(
            f64::from(left) + 0.5,
            f64::from(top) + 0.5,
            f64::from(plot_w),
            f64::from(plot_h),
        );
        let _ = cr.stroke();

        cr.set_source_rgb(0.65, 0.11, 0.18);
        cr.set_dash(&[4.0, 3.0], 0.0);
        for &at in &plot.resets {
            let x = f64::from(x_of(at));
            cr.move_to(x, f64::from(top));
            cr.line_to(x, f64::from(bottom));
        }
        let _ = cr.stroke();
        cr.set_dash(&[], 0.0);
        cr.set_line_width(1.5);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        for (points, color) in plot.lines.iter().zip(COLORS) {
            let Ok(rgba) = gdk::RGBA::parse(color) else {
                continue;
            };
            cr.set_source_rgb(rgba.red().into(), rgba.green().into(), rgba.blue().into());
            let xy = |p: &crate::stats::series::Point| {
                (f64::from(x_of(p.time)), f64::from(y_of(p.count as f64)))
            };
            for point in points {
                let (x, y) = xy(point);
                if point.connected {
                    cr.line_to(x, y);
                } else {
                    cr.move_to(x, y);
                }
            }
            let _ = cr.stroke();
            // Isolated measurements (e.g. immediately after a reset) stay visible.
            for point in points {
                let (x, y) = xy(point);
                cr.new_sub_path();
                cr.arc(x, y, 2.4, 0.0, std::f64::consts::TAU);
            }
            let _ = cr.fill();
        }
    }
}
