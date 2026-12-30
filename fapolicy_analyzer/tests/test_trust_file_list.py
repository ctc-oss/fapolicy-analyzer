# Copyright Concurrent Technologies Corporation 2021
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

import gi
import pytest

gi.require_version("Gtk", "3.0")
from time import localtime, mktime, strftime
from unittest.mock import MagicMock

from gi.repository import Gtk
from fapolicy_analyzer.tests.helpers import refresh_gui

from fapolicy_analyzer.ui.trust_file_list import TrustFileList, epoch_to_string

_trust = [
    MagicMock(status="u", path="/tmp/bar", actual=MagicMock(last_modified=123456789)),
    MagicMock(status="t", path="/tmp/foo", actual=MagicMock(last_modified=123456789)),
]


@pytest.fixture
def widget():
    widget = TrustFileList(trust_func=MagicMock())
    return widget


def test_creates_widget(widget):
    assert type(widget.get_ref()) is Gtk.Box


def test_uses_custom_trust_func():
    trust_func = MagicMock()
    TrustFileList(trust_func=trust_func)
    trust_func.assert_called()


def test_uses_custom_markup_func(mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.trust_file_list.ThreadPoolExecutor",
        return_value=MagicMock(submit=lambda x, *args: x(*args)),
    )
    markup_func = MagicMock(return_value="t")
    widget = TrustFileList(trust_func=MagicMock(), markup_func=markup_func)
    widget.init_list(2)
    widget.append_trust(_trust)
    markup_func.assert_called_with("t")


def test_loads_trust_store(widget, mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.trust_file_list.ThreadPoolExecutor",
        return_value=MagicMock(submit=lambda x: x()),
    )
    mocker.patch(
        "fapolicy_analyzer.ui.trust_file_list.GLib.idle_add",
        side_effect=lambda x, args: x(args),
    )
    widget.init_list(2)
    widget.append_trust(_trust)
    refresh_gui(delay=0.5)
    view = widget.get_object("treeView")
    assert [t.status for t in _trust] == [x[0] for x in view.get_model()]
    assert [t.path for t in _trust] == [x[2] for x in view.get_model()]


def test_cancels_load_trust_store(widget, mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.trust_file_list.ThreadPoolExecutor",
        return_value=MagicMock(submit=lambda x: x()),
    )
    mockIdleAdd = mocker.patch("fapolicy_analyzer.ui.trust_file_list.GLib.idle_add")
    widget.init_list(2)
    # trust_file_list._executorCanceled = True
    widget.on_destroy()

    widget.append_trust(_trust)
    refresh_gui(delay=0.5)
    mockIdleAdd.assert_not_called()


def test_fires_trust_selection_changed(widget):
    store = Gtk.ListStore(str, str, str, object, str)
    store.append(["f", "o", "o", _trust[0], "baz"])
    widget.load_store(1, store)
    mockHandler = MagicMock()
    widget.trust_selection_changed += mockHandler
    view = widget.get_object("treeView")
    view.get_selection().select_path(Gtk.TreePath.new_first())
    mockHandler.assert_called_with([_trust[0]])


def test_epoch_to_string():
    secsEpochCurrent = int(mktime(localtime()))
    secsEpochOneDayOld = secsEpochCurrent - (24 * 60 * 60)

    # Verify timestamps from today are display in hour:minute:sec format
    strExpected = strftime("%H:%M:%S", localtime(secsEpochCurrent))
    strFromEpochToString = epoch_to_string(secsEpochCurrent)
    assert strExpected == strFromEpochToString

    # Verify timestamps older than today are displayed as calendar date
    strExpected = strftime("%Y-%m-%d", localtime(secsEpochOneDayOld))
    strFromEpochToString = epoch_to_string(secsEpochOneDayOld)
    assert strExpected == strFromEpochToString

    assert epoch_to_string(0) == strftime("%Y-%m-%d", localtime(0))
    assert epoch_to_string(None) == "—"


@pytest.mark.parametrize("status, date", [("U", "Missing"), ("E", "—"), ("?", "—")])
def test_only_missing_checks_are_labelled_missing(widget, status, date):
    record = MagicMock(status=status, actual=None, path="/example")
    assert widget._row_data(record)[1] == date


def test_tree_count_full(widget, mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.trust_file_list.ThreadPoolExecutor",
        return_value=MagicMock(submit=lambda x: x()),
    )
    mocker.patch(
        "fapolicy_analyzer.ui.trust_file_list.GLib.idle_add",
        side_effect=lambda x, args: x(args),
    )
    widget.init_list(2)
    widget.append_trust(_trust)
    refresh_gui(delay=0.5)
    assert widget.treeCount.get_text() == "2  files"


def test_tree_count_empty(widget, mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.trust_file_list.ThreadPoolExecutor",
        return_value=MagicMock(submit=lambda x: x()),
    )
    mocker.patch(
        "fapolicy_analyzer.ui.trust_file_list.GLib.idle_add",
        side_effect=lambda x, args: x(args),
    )
    widget.init_list(0)
    widget.append_trust([])
    refresh_gui(delay=0.5)
    assert widget.treeCount.get_text() == "0  files"


def test_tree_count_partial(widget, mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.trust_file_list.ThreadPoolExecutor",
        return_value=MagicMock(submit=lambda x: x()),
    )
    mocker.patch(
        "fapolicy_analyzer.ui.trust_file_list.GLib.idle_add",
        side_effect=lambda x, args: x(args),
    )
    widget.init_list(2)
    widget.append_trust(_trust)
    refresh_gui(delay=0.5)
    viewFilter = widget.get_object("search")
    viewFilter.set_text("foo")
    widget.on_search_activate()
    refresh_gui(delay=0.3)
    assert widget.treeCount.get_text() == "1 / 2 files"


def test_interrupted_worker_cannot_append_to_the_replacement_queue(widget, mocker):
    # Run the worker inline and interrupt it after its cancellation check.
    mocker.patch.object(widget._TrustFileList__executor, "submit", side_effect=lambda fn, *args: fn(*args))
    widget.init_list(1)
    old = widget._TrustFileList__queue

    def replace(_data):
        widget.init_list(0)
        return "stale"

    mocker.patch.object(widget, "_row_data", side_effect=replace)
    widget.append_trust(_trust)
    assert old.get_nowait() == "stale"
    assert widget._TrustFileList__queue.empty()


def test_search_replaces_view_and_retains_exact_selected_rows(widget, mocker):
    duplicate = MagicMock(status="e", path="/tmp/foo", actual=None)
    timer = mocker.patch("fapolicy_analyzer.ui.trust_file_list.GLib.timeout_add")

    def load(records):
        store = Gtk.ListStore(str, str, str, object, str, str)
        for record in records:
            store.append(widget._row_data(record))
        widget.load_store(len(records), store)
        widget.on_search_activate()
        assert not widget.search.get_sensitive()
        _, tick, *args = timer.call_args.args
        assert not tick(*args)

    load([*_trust, duplicate])
    rows = widget.treeView.get_model()
    rows.set_sort_column_id(0, Gtk.SortType.DESCENDING)
    widget.select_rows(Gtk.TreePath.new_from_indices([0]), Gtk.TreePath.new_from_indices([2]))
    handler = MagicMock()
    widget.trust_selection_changed += handler

    def search(query):
        widget.search.set_text(query)
        widget.on_search_activate()
        return widget.treeView.get_model()

    matching = search("foo")
    assert [r[3] for r in matching] == [_trust[1], duplicate]
    assert widget.treeCount.get_text() == "2 / 3 files"
    handler.assert_called_once_with([duplicate])
    # A live refilter would emit a deletion for every hidden row.
    deleted = MagicMock()
    matching.connect("row-deleted", deleted)
    assert len(search("/tmp/foo")) == 2
    assert search("") is rows
    deleted.assert_not_called()
    handler.assert_called_with([duplicate])
    assert len(search("absent")) == 0
    handler.assert_called_with(None)
    assert widget.treeCount.get_text() == "0  files"
    assert [r[0] for r in search("")] == ["u", "t", "e"]
    handler.reset_mock()
    widget.select_rows(Gtk.TreePath.new_first())
    handler.assert_called_once_with([_trust[0]])

    widget.search.set_text("foo")
    load(_trust)
    assert [row[3] for row in widget.treeView.get_model()] == [_trust[1]]
    assert widget.treeCount.get_text() == "1 / 2 files"
