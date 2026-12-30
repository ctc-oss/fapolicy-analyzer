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
from unittest.mock import MagicMock

from callee import Attrs, InstanceOf
from gi.repository import Gtk
from fapolicy_analyzer.tests.helpers import assert_literal_wrap
from fapolicy_analyzer.tests.mocks import checked_trust, detail_text, mock_System
from reactivex.subject import Subject

from fapolicy_analyzer.redux import Action
from fapolicy_analyzer.ui.actions import ADD_NOTIFICATION, NotificationType, request_system_trust
from fapolicy_analyzer.ui.configs import Colors
from fapolicy_analyzer.ui.store import init_store
from fapolicy_analyzer.ui.strings import (
    SYSTEM_TRUST_LOAD_ERROR,
    SYSTEM_TRUSTED_FILE_MESSAGE,
)
from fapolicy_analyzer.ui.system_trust_database_admin import SystemTrustDatabaseAdmin


@pytest.fixture()
def mock_dispatch(mocker):
    return mocker.patch("fapolicy_analyzer.ui.system_trust_database_admin.dispatch")


@pytest.fixture()
def mock_system_feature(mocker):
    mockSystemFeature = Subject()
    mocker.patch(
        "fapolicy_analyzer.ui.system_trust_database_admin.get_system_feature",
        return_value=mockSystemFeature,
    )
    yield mockSystemFeature
    mockSystemFeature.on_completed()


@pytest.fixture
def widget(mock_dispatch):
    init_store(mock_System())
    return SystemTrustDatabaseAdmin()


def test_creates_widget(widget):
    assert type(widget.get_ref()) is Gtk.Box


def test_refreshes_a_completed_view_on_checkpoint_change_only(mock_system_feature, mock_dispatch):
    widget = SystemTrustDatabaseAdmin()
    system = MagicMock()
    state = dict(system=system, system_trust=MagicMock(error=None, loading=False, percent_complete=100))
    mock_system_feature.on_next(state)
    mock_dispatch.reset_mock()
    system.system = MagicMock()
    mock_system_feature.on_next(state)
    mock_dispatch.assert_not_called()
    system.checkpoint = MagicMock()
    mock_system_feature.on_next(state)
    mock_system_feature.on_next(state)
    mock_dispatch.assert_called_once_with(request_system_trust())
    widget.get_ref().destroy()


def test_status_markup(widget):
    assert widget.trust_file_list.markup_func("T") == (
        f'<span color="{Colors.GREEN}"><b><u>T</u></b></span> / D',
        Colors.LIGHT_GREEN,
    )
    assert widget.trust_file_list.markup_func("D") == (
        f'T / <span color="{Colors.RED}"><b><u>D</u></b></span>',
        Colors.LIGHT_RED,
    )


@pytest.mark.parametrize("algorithm", ["SHA-256", "SHA-512"])
def test_long_trust_fields_wrap_without_resizing_the_window(widget, algorithm):
    details = widget.trustFileDetails
    record = checked_trust(path="/" + "long/" * 100, algorithm=algorithm)
    widget.on_trust_selection_changed([record])
    assert_literal_wrap(details.get_object("inDatabaseView"), record.hash)
    assert_literal_wrap(details.get_object("onFileSystemView"), record.actual.hash)
    assert_literal_wrap(details.get_object("fileTrustStatusView"), SYSTEM_TRUSTED_FILE_MESSAGE)


def test_updates_trust_details(widget, mocker):
    stat = mocker.patch("fapolicy_analyzer.util.fs.stat")
    digest = mocker.patch("fapolicy_analyzer.util.fs.sha")
    path = "/tmp/foo 'quoted' $(foo)"
    trust = checked_trust(path=path, source="Debian", source_id=3)
    widget.on_trust_selection_changed([trust])
    details = widget.trustFileDetails
    assert detail_text(details, "inDatabaseView") == (
        f"File: {path}\nSource: Debian (3)\nSize: 0\nSHA-512: {trust.hash}"
    )
    assert detail_text(details, "onFileSystemView").startswith(
        f"Size: 0\nSHA-512: {trust.actual.hash}\nModified: "
    )
    assert detail_text(details, "fileTrustStatusView") == SYSTEM_TRUSTED_FILE_MESSAGE
    # A second source for the same path has its own check and digest.
    other = checked_trust(
        "D", path, source="RPM", source_id=1, algorithm="SHA-1", hash="0" * 40
    )
    other.actual.hash = "1" * 40
    widget.on_trust_selection_changed([other])
    assert "Source: RPM (1)" in detail_text(details, "inDatabaseView")
    assert "SHA-1: " + other.actual.hash in detail_text(details, "onFileSystemView")
    assert "SHA-512" not in detail_text(details, "onFileSystemView")
    widget.on_trust_selection_changed(None)
    assert detail_text(details, "onFileSystemView") == ""
    stat.assert_not_called()
    digest.assert_not_called()


def test_disables_add_button(widget):
    addBtn = widget.get_object("addBtn")
    addBtn.set_sensitive(True)
    assert addBtn.get_sensitive()
    widget.on_trust_selection_changed(None)
    assert not addBtn.get_sensitive()


def test_fires_file_added_to_ancillary_trust(widget):
    handler = MagicMock()
    widget.file_added_to_ancillary_trust += handler
    widget.on_trust_selection_changed([checked_trust("D", "/foo")])
    addBtn = widget.get_object("addBtn")
    addBtn.clicked()
    handler.assert_called_with("/foo")


def test_load_trust(mock_system_feature, mocker):
    mock_system_feature.on_next({"changesets": []})
    init_store(mock_System())
    widget = SystemTrustDatabaseAdmin()
    mockAppendTrust = mocker.patch.object(widget.trust_file_list, "append_trust")
    mockInitList = mocker.patch.object(widget.trust_file_list, "init_list")
    mock_system_feature.on_next(
        {
            "changesets": [],
            "system_trust": MagicMock(error=False, percent_complete=-1),
        }
    )
    mock_system_feature.on_next(
        {
            "changesets": [],
            "system_trust": MagicMock(
                error=False, loading=True, percent_complete=0, trust_count=1, trust=[]
            ),
        }
    )

    mockInitList.assert_called_once_with(1)
    mockAppendTrust.assert_called_once_with([])
    mockAppendTrust.reset_mock()

    mock_system_feature.on_next(
        {
            "changesets": [],
            "system_trust": MagicMock(
                error=False,
                loading=True,
                percent_complete=100,
                last_set_completed="trust",
                trust_count=1,
            ),
        }
    )

    mockAppendTrust.assert_called_once_with("trust")

    mock_system_feature.on_next(
        {
            "changesets": [],
            "system_trust": MagicMock(
                error=False,
                loading=False,
                percent_complete=100,
                last_set_completed="trust",
                trust_count=1,
            ),
        }
    )


def test_load_trust_in_progress(mock_system_feature, mocker):
    mock_system_feature.on_next({"changesets": []})
    init_store(mock_System())
    widget = SystemTrustDatabaseAdmin()
    mockAppendTrust = mocker.patch.object(widget.trust_file_list, "append_trust")
    mockInitList = mocker.patch.object(widget.trust_file_list, "init_list")
    mock_system_feature.on_next(
        {
            "changesets": [],
            "system_trust": MagicMock(
                error=False,
                loading=True,
                percent_complete=10,
                trust_count=10,
                trust=["trust"],
            ),
        }
    )

    mockInitList.assert_called_once_with(10)
    mockAppendTrust.assert_called_once_with(["trust"])
    # the rest of the test would be the same as test_load_trust


def test_load_trust_w_exception(mock_dispatch, mock_system_feature):
    mock_system_feature.on_next({"changesets": []})
    init_store(mock_System())
    SystemTrustDatabaseAdmin()

    mock_system_feature.on_next(
        {"changesets": [], "system_trust": MagicMock(loading=False, error="foo")}
    )
    mock_dispatch.assert_called_with(
        InstanceOf(Action)
        & Attrs(
            payload=Attrs(type=NotificationType.ERROR, text=SYSTEM_TRUST_LOAD_ERROR),
            type=ADD_NOTIFICATION,
        )
    )


def test_opaque_and_malformed_records_are_diagnostic_only(widget, mocker):
    stat = mocker.patch("fapolicy_analyzer.util.fs.stat")
    digest = mocker.patch("fapolicy_analyzer.util.fs.sha")
    handler = MagicMock()
    widget.file_added_to_ancillary_trust += handler
    key = "a" * 128
    opaque = MagicMock(
        status="?",
        path=key,
        is_verifiable=False,
        source="RPM",
        source_id=1,
        raw_value=b"1 12 abc",
        diagnostic="Opaque key",
        actual=None,
    )
    widget.on_trust_selection_changed([opaque])
    add = widget.get_object("addBtn")
    assert not add.get_sensitive()
    add.clicked()
    handler.assert_not_called()
    stat.assert_not_called()
    digest.assert_not_called()
    assert detail_text(widget.trustFileDetails, "fileTrustStatusView") == opaque.diagnostic
    row = widget.trust_file_list._row_data(opaque)
    assert row[1] != "Missing" and row[2] == key and row[6] == "RPM (1)"


def test_published_duplicates_keep_their_own_origin(widget):
    rows = [
        MagicMock(
            path="/same",
            source=name,
            source_id=num,
            status="T",
            actual=None,
            diagnostic=None,
        )
        for name, num in [("RPM", 1), ("File", 2), ("Debian", 3)]
    ]
    view = widget.trust_file_list
    view.init_list(len(rows))
    for row in rows:
        view._store.append(view._row_data(row))
    assert sorted(row[6] for row in view._store) == [
        "Debian (3)",
        "File (2)",
        "RPM (1)",
    ]


def test_published_list_uses_one_line_per_record_and_fits_late_metadata(widget):
    view = widget.trust_file_list
    tree = view.treeView
    assert tree.get_fixed_height_mode()
    trust, source, mtime, path = tree.get_columns()
    assert path.get_expand()
    view.init_list(2)
    store = view._store
    ordinary = store.append(view._row_data(checked_trust("E", "/a", source="RPM", source_id=1)))
    record = checked_trust(path="/b\nsecond line", source="Unsupported", source_id=4294967295)
    late = store.append(view._row_data(record))

    # A short first row must not determine the available space for every record.
    for column in (trust, source, mtime):
        cell = column.get_cells()[0]
        for row in (ordinary, late, ordinary):
            column.cell_set_cell_data(store, row, False, False)
            assert column.get_min_width() >= cell.get_preferred_width(tree)[1]

    path.cell_set_cell_data(store, late, False, False)
    assert path.get_cells()[0].get_property("single-paragraph-mode")
    assert store[late][2] == record.path
    tree.get_selection().select_iter(late)
    assert record.path in detail_text(widget.trustFileDetails, "inDatabaseView")
