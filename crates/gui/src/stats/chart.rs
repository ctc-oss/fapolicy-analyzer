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

//! Axis scaling for the stats charts (what matplotlib's `autoscale_view` did in
//! `stats/views.py`). GTK-free.

/// A value range with evenly spaced "nice" tick marks.
#[derive(Debug, Clone, PartialEq)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    pub ticks: Vec<f64>,
}

impl Scale {
    /// Map `value` into `0.0..=1.0` (0 at `min`).
    pub fn fraction(&self, value: f64) -> f64 {
        if self.max > self.min {
            (value - self.min) / (self.max - self.min)
        } else {
            0.5
        }
    }
}

/// 1, 2, 2.5 or 5 times a power of ten, at least `raw`.
fn nice_step(raw: f64) -> f64 {
    if !(raw.is_finite() && raw > 0.0) {
        return 1.0;
    }
    let magnitude = 10f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let nice = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 2.5 {
        2.5
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * magnitude
}

/// A scale covering `values` with at most about `max_ticks` ticks. Flat or empty
/// data gets a small range around the value so the line sits mid-chart.
pub fn value_scale(values: impl IntoIterator<Item = f64>, max_ticks: usize) -> Scale {
    let (lo, hi) = values
        .into_iter()
        .filter(|v| v.is_finite())
        .fold(None, |acc: Option<(f64, f64)>, v| match acc {
            None => Some((v, v)),
            Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
        })
        .unwrap_or((0.0, 1.0));
    // Adding one to a large u64 converted to f64 can leave it unchanged.
    // Allow some breathing room for a flat counter and keep adjacent ticks
    // distinct even near the upper end of the counter range.
    let magnitude = lo.abs().max(hi.abs());
    let padding = if hi > lo {
        0.0
    } else {
        (magnitude * 0.01).max(1.0)
    };
    let (lo, hi) = (lo - padding, hi + padding);
    let step = nice_step(
        ((hi - lo) / max_ticks.max(1) as f64)
            .max(2.0 * f64::EPSILON * magnitude)
            .max(1.0),
    );
    let min = (lo / step).floor() * step;
    let max = (hi / step).ceil() * step;
    let count = ((max - min) / step).round() as usize;
    let ticks = (0..=count).map(|i| min + step * i as f64).collect();
    Scale { min, max, ticks }
}

/// A scale spanning the observation times. The chart labels the endpoints.
pub fn span_scale(values: impl IntoIterator<Item = f64>) -> Scale {
    let (min, max) = values
        .into_iter()
        .fold(None, |acc: Option<(f64, f64)>, v| match acc {
            None => Some((v, v)),
            Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
        })
        .unwrap_or((0.0, 1.0));
    Scale {
        min,
        max,
        ticks: Vec::new(),
    }
}

/// Abbreviate large tick labels only when the suffix preserves the tick.
pub fn tick_label(value: f64) -> String {
    if value.abs() >= 10_000.0 {
        for (unit, suffix) in [
            (1e18, "E"),
            (1e15, "P"),
            (1e12, "T"),
            (1e9, "G"),
            (1e6, "M"),
            (1e3, "k"),
        ] {
            if value.abs() >= unit && value % (unit / 100.0) == 0.0 {
                return format!("{}{suffix}", trim(value / unit));
            }
        }
    }
    trim(value)
}

fn trim(value: f64) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_string()
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_ticks() {
        let scale = value_scale([3.0, 97.0], 5);
        assert_eq!(scale.min, 0.0);
        assert_eq!(scale.max, 100.0);
        assert_eq!(scale.ticks, vec![0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
        assert!((scale.fraction(50.0) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn flat_and_empty_data() {
        let flat = value_scale([1549.0, 1549.0], 4);
        assert!(flat.min < 1549.0 && flat.max > 1549.0);
        let empty = value_scale(std::iter::empty(), 4);
        assert_eq!((empty.min, empty.max), (0.0, 1.0));
    }

    #[test]
    fn labels() {
        assert_eq!(tick_label(0.0), "0");
        assert_eq!(tick_label(2.5), "2.5");
        assert_eq!(tick_label(1500.0), "1500");
        assert_eq!(tick_label(25_000.0), "25k");
        assert_eq!(tick_label(1_250_000.0), "1.25M");
        assert_eq!(tick_label(3_000_000_000.0), "3G");
        assert_eq!(tick_label(3_000_000_001.0), "3000000001");
    }

    #[test]
    fn large_counter_ticks_remain_distinct() {
        let top = u64::MAX as f64;
        let flat = value_scale([top], 4);
        assert!(flat.min < top && flat.max > top);
        for scale in [flat, value_scale([top - 8192.0, top], 4)] {
            assert!(scale.ticks.len() >= 2);
            for pair in scale.ticks.windows(2) {
                assert!(pair[0] < pair[1]);
                assert_ne!(tick_label(pair[0]), tick_label(pair[1]));
            }
        }
    }

    #[test]
    fn span() {
        let s = span_scale([10.0, 4.0, 7.0]);
        assert_eq!((s.min, s.max), (4.0, 10.0));
    }
}
