# Copyright Concurrent Technologies Corporation 2026
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU General Public License for more details.
#
# You should have received a copy of the GNU General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.

from datetime import datetime
from math import isnan
from pathlib import Path
from time import monotonic
from unittest.mock import Mock, call

import pytest

from fapolicy_analyzer import Rec, RecTs
from fapolicy_analyzer.tests.helpers import refresh_gui
from fapolicy_analyzer.ui.actions import stop_stats
from fapolicy_analyzer.ui.features import stats_feature
from fapolicy_analyzer.ui.stats import StatsViewPage
from fapolicy_analyzer.ui.stats.views import FigureCanvas
from gi.repository import Gtk


@pytest.fixture
def start_stream(fresh_store, mocker):
    # Exercise the real store and GTK event loop without connecting to fapolicyd.
    start = mocker.patch.object(stats_feature, "start_stat_stream")
    fresh_store.add_feature_module(stats_feature.create_stats_feature(fresh_store.dispatch))
    return start


@pytest.fixture
def page(start_stream):
    widget = StatsViewPage()
    yield widget
    widget.dispose()


def test_stream_updates_summary_and_cache_charts(page, start_stream):
    on_sample = start_stream.call_args.args[1]
    start_stream.assert_called_once_with(
        "/run/fapolicyd/fapolicyd.state", on_sample, "/run/fapolicyd/fapolicyd.metrics"
    )
    output = page.get_object("profilerOutput").get_buffer()
    assert output.get_char_count() == 0

    record = Mock(spec=Rec)
    record.summary.return_value = "Object hits: 20"
    record.error.return_value = None
    record.state_timestamp.return_value = 103
    record.metrics_timestamp.return_value = 105
    series = Mock(spec=RecTs)
    series.timestamps.return_value = [100, 105]
    series.state_timestamps.return_value = [101, 103]
    series.resets.return_value = [False, False]
    series.object_hits.return_value = [10, 20]
    series.object_misses.return_value = [1, 2]
    series.subject_hits.return_value = [12, 21]
    series.subject_misses.return_value = [3, 4]
    series.object_slots_in_use.return_value = [30, 28]
    series.subject_slots_in_use.return_value = [40, 41]
    series.object_evictions.return_value = [5, 6]
    series.subject_evictions.return_value = [7, 8]

    on_sample((record, series))
    refresh_gui(delay=0)

    assert output.get_text(*output.get_bounds(), False) == "Object hits: 20"
    for timestamp in (103, 105):
        assert datetime.fromtimestamp(timestamp).strftime("%H:%M:%S") in page.status.get_text()
    charts = {}
    for box in ("lbox", "rbox"):
        for canvas in page.get_object(box).get_children():
            if isinstance(canvas, FigureCanvas):
                assert canvas.get_visible()
                axis = canvas.figure.axes[0]
                for line in axis.lines:
                    expected = [101, 103] if axis.get_title() == "Slots Used" else [100, 105]
                    assert list(line.get_xdata()) == expected
                    assert axis.xaxis.get_major_formatter()(expected[0]) == datetime.fromtimestamp(
                        expected[0]
                    ).strftime("%H:%M:%S")
                charts[axis.get_title()] = [list(line.get_ydata()) for line in axis.lines]
    assert charts == {
        "Object Cache": [[10, 20], [1, 2]],
        "Subject Cache": [[12, 21], [3, 4]],
        "Slots Used": [[30, 28], [40, 41]],
        "Cache Evictions": [[5, 6], [7, 8]],
    }


def test_missing_and_reset_samples_break_the_lines(page, start_stream):
    rec = Mock(spec=Rec)
    error = f"/run/{'x' * 120}/fapolicyd.state: Permission denied (os error 13)"
    rec.error.return_value = error
    rec.summary.return_value = error
    rec.state_timestamp.return_value = None
    rec.metrics_timestamp.return_value = 104
    series = Mock(spec=RecTs)
    series.timestamps.return_value = [100, 101, 103, 104]
    series.resets.return_value = [False, False, False, True]
    series.state_timestamps.return_value = [100]
    for key in ("object", "subject"):
        getattr(series, key + "_slots_in_use").return_value = [None]
        for field in ("hits", "misses", "evictions"):
            getattr(series, key + "_" + field).return_value = [3_000_000_000, None, 3_000_000_001, 0]
    start_stream.call_args.args[1]((rec, series))
    refresh_gui(delay=0)
    view = page.get_object("profilerOutput")
    assert view.get_wrap_mode() == Gtk.WrapMode.WORD_CHAR
    assert view.get_parent().get_policy()[0] == Gtk.PolicyType.NEVER
    assert page.summary.get_text(*page.summary.get_bounds(), False) == error
    assert page.slots.empty.get_visible()
    assert not page.slots.boundaries.get_segments()
    assert "Retrying" in page.status.get_text()
    assert "counter resets" in page.status.get_text()
    for chart in (page.objects, page.subjects, page.evictions):
        assert not chart.empty.get_visible()
        assert chart.boundaries.get_segments()[0][0][0] == 104
        for line in chart.lines:
            values = line.get_ydata()
            assert values[0] == 3_000_000_000 and values[2] == 3_000_000_001 and values[4] == 0
            assert isnan(values[1]) and isnan(values[3])


def test_overlapping_views_share_one_stream_and_late_callback_is_ignored(start_stream):
    first = StatsViewPage()
    second = StatsViewPage()
    start_stream.assert_called_once()
    first.get_ref().destroy()
    start_stream.return_value.kill.assert_not_called()
    stale = Mock(spec=Rec)
    start_stream.call_args.args[1]((stale, Mock(spec=RecTs)))
    second.dispose()
    start_stream.return_value.kill.assert_called_once_with()
    reopened = StatsViewPage()
    refresh_gui(delay=0)
    assert start_stream.call_count == 2
    stale.summary.assert_not_called()
    assert reopened.summary.get_char_count() == 0
    reopened.dispose()
    assert start_stream.return_value.kill.call_args_list == [call(), call()]


def test_quit_stops_all_views_once(start_stream, fresh_store):
    page = StatsViewPage()
    fresh_store.dispatch(stop_stats())
    start_stream.return_value.kill.assert_called_once_with()
    page.dispose()
    start_stream.return_value.kill.assert_called_once_with()


def test_stream_failure_does_not_disable_reopening(start_stream):
    handle = Mock()
    start_stream.side_effect = [RuntimeError("Watcher failed"), handle]
    first = StatsViewPage()
    assert first.summary.get_text(*first.summary.get_bounds(), False) == "Watcher failed"
    first.dispose()
    second = StatsViewPage()
    assert second.summary.get_char_count() == 0
    second.dispose()
    handle.kill.assert_called_once_with()


def test_real_reports_reconnect(fresh_store, monkeypatch, tmp_path):
    state = tmp_path / "fapolicyd.state"
    metrics = tmp_path / "fapolicyd.metrics"
    monkeypatch.setattr(stats_feature, "STATE_PATH", str(state))
    monkeypatch.setattr(stats_feature, "METRICS_PATH", str(metrics))
    fresh_store.add_feature_module(stats_feature.create_stats_feature(fresh_store.dispatch))

    def replace(path, fixture):
        data = Path(__file__).resolve().parents[2] / "crates" / "daemon" / "tests" / "data"
        pending = tmp_path / "report.new"
        pending.write_bytes((data / fixture).read_bytes())
        pending.replace(path)

    def wait_for(condition):
        deadline = monotonic() + 5
        while not condition():
            assert monotonic() < deadline, page.status.get_text()
            refresh_gui(delay=0.02)

    def last(chart):
        values = chart.lines[0].get_ydata()
        return values[-1] if len(values) else None

    replace(state, "state.2")
    page = StatsViewPage()
    try:
        wait_for(lambda: last(page.slots) == 123)
        assert page.objects.empty.get_visible()
        replace(metrics, "metrics.2")
        wait_for(lambda: last(page.objects) == 600)
        assert last(page.subjects) == 3_000_000_000
        metrics.unlink()
        wait_for(lambda: isnan(last(page.objects)))
        assert str(metrics) in page.summary.get_text(*page.summary.get_bounds(), False)
        assert last(page.slots) == 123
        assert "Retrying" in page.status.get_text()
        replace(metrics, "metrics.2")
        wait_for(lambda: last(page.objects) == 600)
        state.unlink()
        wait_for(lambda: isnan(last(page.slots)))
        assert str(state) in page.summary.get_text(*page.summary.get_bounds(), False)
        replace(state, "state.2")
        wait_for(lambda: last(page.slots) == 123)
        assert str(tmp_path) not in page.summary.get_text(*page.summary.get_bounds(), False)
        assert "Retrying" not in page.status.get_text()
        assert list(page.objects.lines[0].get_ydata()).count(600) == 2

        # A legacy combined report takes precedence over leftover metrics.
        replace(state, "state.0")
        wait_for(lambda: last(page.objects) == 4)
        assert last(page.slots) == 6
        assert page.objects.boundaries.get_segments()
    finally:
        page.dispose()


def test_flush_action_signals_daemon(page, mocker):
    flush_cache = mocker.patch("fapolicy_analyzer.ui.stats.stats_view_page.signal_flush_cache")
    (action,) = page.actions["stats"]
    action.signals["clicked"](None)
    flush_cache.assert_called_once_with()


@pytest.mark.parametrize("error", [None, RuntimeError("update FIFO unavailable")])
def test_flush_reports_submission_or_failure(page, mocker, error):
    from fapolicy_analyzer.ui.actions import NotificationType

    scope = "fapolicy_analyzer.ui.stats.stats_view_page."
    mocker.patch(scope + "signal_flush_cache", side_effect=error)
    dispatch = mocker.patch(scope + "dispatch")
    page.on_flush_cache_clicked(None)
    notice = dispatch.call_args.args[0].payload
    if error:
        assert notice.type == NotificationType.ERROR
        assert "FIFO unavailable" in notice.text
    else:
        assert notice.type == NotificationType.INFO
        assert "unconfirmed" in notice.text
