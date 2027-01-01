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

//! Cache chart inputs. Retain exact counts until plotting, including zero.
//! Missing observations still contribute to the time range.

use fapolicy_daemon::stats::RecTs;

use super::chart::{span_scale, Scale};

#[derive(Debug)]
pub struct Plot {
    pub span: Scale,
    pub resets: Vec<f64>,
    pub lines: [Vec<Point>; 2],
}

#[derive(Debug)]
pub struct Point {
    pub time: f64,
    pub count: u64,
    /// Start a new path after a missing measurement or a metrics reset.
    pub connected: bool,
}

impl Plot {
    pub fn counters(ts: &RecTs, first: &[Option<u64>], second: &[Option<u64>]) -> Self {
        Self::new(&ts.timestamps, &ts.resets, [first, second])
    }

    pub fn slots(ts: &RecTs) -> Self {
        Self::new(
            &ts.state_timestamps,
            &[],
            [&ts.object_slots_in_use, &ts.subject_slots_in_use],
        )
    }

    fn new(times: &[f64], resets: &[bool], values: [&[Option<u64>]; 2]) -> Self {
        let lines = values.map(|counts| {
            let mut previous = false;
            times
                .iter()
                .zip(counts)
                .enumerate()
                .filter_map(|(i, (&time, &value))| {
                    let connected = previous && !resets.get(i).copied().unwrap_or_default();
                    previous = value.is_some();
                    value.map(|count| Point {
                        time,
                        count,
                        connected,
                    })
                })
                .collect()
        });
        Self {
            span: span_scale(times.iter().copied()),
            resets: times
                .iter()
                .zip(resets)
                .filter_map(|(&t, &reset)| reset.then_some(t))
                .collect(),
            lines,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_and_gap_break_each_counter_independently() {
        let ts = RecTs {
            timestamps: vec![100., 101., 103., 104., 105.],
            resets: vec![false, false, false, true, false],
            object_hits: vec![Some(3_000_000_000), None, Some(u64::MAX), Some(0), Some(1)],
            object_misses: vec![None, Some(2), Some(3), Some(0), None],
            ..Default::default()
        };
        let plot = Plot::counters(&ts, &ts.object_hits, &ts.object_misses);
        let points = |line: &[Point]| {
            line.iter()
                .map(|p| (p.time, p.count, p.connected))
                .collect::<Vec<_>>()
        };
        assert_eq!(plot.resets, [104.]);
        assert_eq!(
            points(&plot.lines[0]),
            [
                (100., 3_000_000_000, false),
                (103., u64::MAX, false),
                (104., 0, false),
                (105., 1, true)
            ]
        );
        assert_eq!(
            points(&plot.lines[1]),
            [(101., 2, false), (103., 3, true), (104., 0, false)]
        );
    }

    #[test]
    fn occupancy_uses_the_state_clock_and_ignores_counter_resets() {
        let ts = RecTs {
            timestamps: vec![1., 2.],
            state_timestamps: vec![6., 8., 10.],
            resets: vec![false, true],
            subject_slots_in_use: vec![Some(1), Some(2), None],
            object_slots_in_use: vec![None; 3],
            ..Default::default()
        };
        let plot = Plot::slots(&ts);
        assert_eq!((plot.span.min, plot.span.max), (6., 10.));
        assert!(plot.resets.is_empty());
        assert!(plot.lines[0].is_empty());
        assert!(plot.lines[1][1].connected);
        assert_eq!(plot.lines[1][1].time, 8.);
        let missing = Plot::counters(&ts, &[None; 2], &[None; 2]);
        assert!(missing.lines.iter().all(Vec::is_empty));
    }
}
