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

from unittest.mock import Mock

import pytest

from fapolicy_analyzer import Rec, RecTs
from fapolicy_analyzer.tests.helpers import refresh_gui
from fapolicy_analyzer.ui.features import stats_feature
from fapolicy_analyzer.ui.stats import StatsViewPage
from fapolicy_analyzer.ui.stats.views import FigureCanvas


@pytest.fixture
def start_stream(fresh_store, mocker, monkeypatch):
    # Exercise the real store and GTK event loop without connecting to fapolicyd.
    monkeypatch.setattr(stats_feature, "_handle", None, raising=False)
    start = mocker.patch.object(stats_feature, "start_stat_stream")
    fresh_store.add_feature_module(stats_feature.create_stats_feature(fresh_store.dispatch))
    return start


@pytest.fixture
def page(start_stream):
    widget = StatsViewPage()
    yield widget
    widget.dispose()


def test_stream_updates_summary_and_cache_charts(page, start_stream):
    start_stream.assert_called_once()
    on_sample = start_stream.call_args.args[1]
    output = page.get_object("profilerOutput").get_buffer()
    assert output.get_char_count() == 0

    record = Mock(spec=Rec)
    record.summary.return_value = "Object hits: 20"
    series = Mock(spec=RecTs)
    series.timestamps.return_value = [100, 105]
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
    charts = {}
    for box in ("lbox", "rbox"):
        for canvas in page.get_object(box).get_children():
            if isinstance(canvas, FigureCanvas):
                assert canvas.get_visible()
                axis = canvas.figure.axes[0]
                for line in axis.lines:
                    assert list(line.get_xdata()) == [100, 105]
                charts[axis.get_title()] = [list(line.get_ydata()) for line in axis.lines]
    assert charts == {
        "Object Cache": [[10, 20], [1, 2]],
        "Subject Cache": [[12, 21], [3, 4]],
        "Slots Used": [[30, 28], [40, 41]],
        "Cache Evictions": [[5, 6], [7, 8]],
    }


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
