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

from unittest.mock import MagicMock

import gi
import pytest

from fapolicy_analyzer.tests.helpers import refresh_gui
from fapolicy_analyzer.ui.ancillary_trust_file_list import AncillaryTrustFileList
from fapolicy_analyzer.ui.changeset_wrapper import (
    Changeset,
    ConfigChangeset,
    TrustChangeset,
)
from fapolicy_analyzer.ui.configs import Colors
from fapolicy_analyzer.ui.strings import (
    CHANGESET_ACTION_ADD,
    CHANGESET_ACTION_DEL,
    FILE_LIST_CHANGES_HEADER,
)

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # isort: skip

_trust = [
    MagicMock(status="d", path="/tmp/1", actual=MagicMock(last_modified=123456789)),
    MagicMock(status="t", path="/tmp/2", actual=MagicMock(last_modified=123456789)),
    MagicMock(status="u", path="/tmp/3", actual=MagicMock(last_modified=123456789)),
]


def _get_column(widget, colName):
    return next(
        iter(
            [
                c
                for c in widget.get_object("treeView").get_columns()
                if c.get_title() == FILE_LIST_CHANGES_HEADER
            ]
        )
    )


@pytest.fixture
def widget():
    widget = AncillaryTrustFileList(trust_func=MagicMock())
    return widget


def test_creates_widget(widget):
    assert type(widget.get_ref()) is Gtk.Box


def test_uses_custom_trust_func():
    trust_func = MagicMock()
    AncillaryTrustFileList(trust_func=trust_func)
    trust_func.assert_called()


def test_uses_custom_markup_func():
    widget = AncillaryTrustFileList(trust_func=MagicMock())
    widget.init_list(len(_trust))
    widget.append_trust(_trust)
    refresh_gui(delay=0.5)
    view = widget.get_object("treeView")
    assert [
        f'T / <span color="{Colors.RED}"><b><u>D</u></b></span>',
        f'<span color="{Colors.GREEN}"><b><u>T</u></b></span> / D',
        "U",
    ] == [x[0] for x in view.get_model()]
    assert [Colors.LIGHT_RED, Colors.LIGHT_GREEN, Colors.LIGHT_ORANGE] == [
        x[4] for x in view.get_model()
    ]
    assert all(row[5] == Colors.TEXT for row in view.get_model())


def test_fires_files_added(widget, mocker):
    mockHandler = MagicMock()
    widget.files_added += mockHandler
    widget.on_addBtn_files_added(["foo"])
    mockHandler.assert_called_with(["foo"])


def test_hides_changes_column(widget):
    changesColumn = _get_column(widget, FILE_LIST_CHANGES_HEADER)
    widget.set_changesets([ConfigChangeset()])
    widget.init_list(len(_trust))
    widget.append_trust(_trust)
    assert not changesColumn.get_visible()


def test_trust_add_actions_in_view(widget):
    changes = TrustChangeset()
    changes.add("/tmp/1")
    widget.set_changesets([changes])
    widget.init_list(len(_trust))
    widget.append_trust(_trust)
    refresh_gui(delay=0.5)
    assert _get_column(widget, FILE_LIST_CHANGES_HEADER).get_visible()
    model = widget.get_object("treeView").get_model()
    assert [(row[2], row[6]) for row in model] == [
        ("/tmp/1", CHANGESET_ACTION_ADD),
        ("/tmp/2", ""),
        ("/tmp/3", ""),
    ]


def test_trust_delete_actions_in_view(widget):
    changes = TrustChangeset()
    changes.delete("/tmp/foz")
    widget.set_changesets([changes])
    widget.init_list(1)
    assert _get_column(widget, FILE_LIST_CHANGES_HEADER).get_visible()

    # A pending deletion should not finish loading before draft entries arrive.
    refresh_gui(delay=0.5)
    widget.append_trust(_trust[:1])
    refresh_gui(delay=0.5)
    model = widget.get_object("treeView").get_model()
    assert sorted((row[2], row[6]) for row in model) == [
        ("/tmp/1", ""),
        ("/tmp/foz", CHANGESET_ACTION_DEL),
    ]


def test_last_trust_action_per_path_after_session_reload_and_clear(widget):
    first = TrustChangeset()
    first.add("/tmp/foz")
    first.delete("/tmp/1")
    last = TrustChangeset()
    last.delete("/tmp/foz")
    last.add("/tmp/1")
    widget.set_changesets([Changeset.load(c.serialize()) for c in (first, last)])
    widget.init_list(1)
    widget.append_trust(_trust[:1])
    refresh_gui(delay=0.5)
    view = widget.get_object("treeView")
    assert sorted((row[2], row[6]) for row in view.get_model()) == [
        ("/tmp/1", CHANGESET_ACTION_ADD),
        ("/tmp/foz", CHANGESET_ACTION_DEL),
    ]

    widget.set_changesets([])
    widget.init_list(1)
    widget.append_trust(_trust[:1])
    refresh_gui(delay=0.5)
    assert not _get_column(widget, FILE_LIST_CHANGES_HEADER).get_visible()
    assert [(row[2], row[6]) for row in view.get_model()] == [("/tmp/1", "")]
