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

//! A small line chart widget for the stats page, replacing the matplotlib
//! `FigureCanvasGTK3Agg` figures in `stats/views.py` (matplotlib has no GTK4
//! backend on EL9). Title, legend, value axis with ticks, no time labels (the
//! Python charts hid them too). Lines are drawn with cairo, text with Pango, so
//! labels follow the theme's font and color.

use std::cell::RefCell;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, pango};

use crate::stats::chart::{span_scale, tick_label, value_scale};

/// matplotlib's first two default colors (C0, C1), as in the Python charts.
pub const COLORS: [&str; 2] = ["#1f77b4", "#ff7f0e"];

#[derive(Debug, Clone, Default)]
pub struct Series {
    pub label: String,
    pub points: Vec<(f64, f64)>,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct StatsChart {
        pub(super) title: RefCell<String>,
        pub(super) series: RefCell<Vec<Series>>,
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
                _ => (150, 200, -1, -1),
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
    pub fn new(title: &str) -> StatsChart {
        let chart: StatsChart = glib::Object::builder()
            .property("hexpand", true)
            .property("vexpand", true)
            .build();
        chart.imp().title.replace(title.to_string());
        chart.update_property(&[gtk::accessible::Property::Label(title)]);
        chart
    }

    pub fn set_series(&self, series: Vec<Series>) {
        self.imp().series.replace(series);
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
        let series = self.imp().series.borrow();

        // title
        let title = self.layout(&format!(
            "<b>{}</b>",
            glib::markup_escape_text(&self.imp().title.borrow())
        ));
        let (title_w, title_h) = title.pixel_size();
        Self::draw_text(snapshot, &title, (width - title_w as f32) / 2.0, 2.0, &fg);

        // value axis
        let y_scale = value_scale(series.iter().flat_map(|s| s.points.iter().map(|p| p.1)), 4);
        let x_scale = span_scale(series.iter().flat_map(|s| s.points.iter().map(|p| p.0)));
        let labels: Vec<pango::Layout> = y_scale
            .ticks
            .iter()
            .map(|t| self.layout(&tick_label(*t)))
            .collect();
        let label_w = labels.iter().map(|l| l.pixel_size().0).max().unwrap_or(0) as f32;
        let label_h = labels.first().map_or(0, |l| l.pixel_size().1) as f32;

        let left = label_w + 10.0;
        let top = title_h as f32 + 8.0;
        let right = width - 8.0;
        let bottom = height - 6.0 - label_h / 2.0;
        let (plot_w, plot_h) = (right - left, bottom - top);
        if plot_w < 10.0 || plot_h < 10.0 {
            return;
        }
        let y_of = |v: f64| bottom - (y_scale.fraction(v) as f32) * plot_h;
        let x_of = |v: f64| left + (x_scale.fraction(v) as f32) * plot_w;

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

        // lines
        cr.set_line_width(1.5);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        for (s, color) in series.iter().zip(COLORS.iter().cycle()) {
            let Ok(rgba) = gdk::RGBA::parse(*color) else {
                continue;
            };
            cr.set_source_rgba(
                f64::from(rgba.red()),
                f64::from(rgba.green()),
                f64::from(rgba.blue()),
                1.0,
            );
            let mut points = s.points.iter();
            if let Some((x, y)) = points.next() {
                cr.move_to(f64::from(x_of(*x)), f64::from(y_of(*y)));
                if s.points.len() == 1 {
                    // a single sample still shows as a short mark
                    cr.rel_line_to(1.0, 0.0);
                }
                for (x, y) in points {
                    cr.line_to(f64::from(x_of(*x)), f64::from(y_of(*y)));
                }
                let _ = cr.stroke();
            }
        }

        // legend, top right inside the plot
        let mut y = top + 6.0;
        let entries: Vec<(pango::Layout, &str)> = series
            .iter()
            .zip(COLORS.iter().cycle())
            .map(|(s, c)| (self.layout(&glib::markup_escape_text(&s.label)), *c))
            .collect();
        let legend_w = entries
            .iter()
            .map(|(l, _)| l.pixel_size().0)
            .max()
            .unwrap_or(0) as f32;
        let x = right - legend_w - 34.0;
        let legend_h: f32 = entries
            .iter()
            .map(|(l, _)| l.pixel_size().1 as f32 + 2.0)
            .sum();
        // a backing opposite to the text color keeps the legend readable
        // over the lines in light and dark themes
        let luminance = 0.2126 * fg.red() + 0.7152 * fg.green() + 0.0722 * fg.blue();
        let shade = if luminance < 0.5 { 1.0 } else { 0.0 };
        let backing = gdk::RGBA::new(shade, shade, shade, 0.75);
        snapshot.append_color(
            &backing,
            &graphene::Rect::new(x - 6.0, y - 3.0, legend_w + 40.0, legend_h + 4.0),
        );
        for (layout, color) in &entries {
            let (_, h) = layout.pixel_size();
            if let Ok(rgba) = gdk::RGBA::parse(*color) {
                snapshot.append_color(
                    &rgba,
                    &graphene::Rect::new(x, y + h as f32 / 2.0 - 1.0, 18.0, 3.0),
                );
            }
            Self::draw_text(snapshot, layout, x + 24.0, y, &fg);
            y += h as f32 + 2.0;
        }
    }
}
