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

import context  # noqa: F401 # isort: skip
import tempfile
from unittest.mock import MagicMock

import gi
import pytest
from callee import InstanceOf
from callee.attributes import Attrs
from callee.collections import Sequence
from mocks import mock_System
from reactivex.subject import Subject

from fapolicy_analyzer import Trust
from fapolicy_analyzer.redux import Action
from fapolicy_analyzer.ui.actions import (
    ADD_NOTIFICATION,
    APPLY_CHANGESETS,
    REQUEST_ANCILLARY_TRUST,
    NotificationType,
)
from fapolicy_analyzer.ui.ancillary_trust_database_admin import (
    AncillaryTrustDatabaseAdmin,
)
from fapolicy_analyzer.ui.changeset_wrapper import TrustChangeset
from fapolicy_analyzer.ui.store import init_store
from fapolicy_analyzer.ui.strings import (
    ANCILLARY_TRUST_LOAD_ERROR,
    ANCILLARY_TRUSTED_FILE_MESSAGE,
    ANCILLARY_UNKNOWN_FILE_MESSAGE,
)

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # isort: skip


def mock_changesets_state(changesets=[], error=False):
    return MagicMock(spec=TrustChangeset, changesets=changesets, error=error)


@pytest.fixture()
def mock_dispatch(mocker):
    return mocker.patch("fapolicy_analyzer.ui.ancillary_trust_database_admin.dispatch")


@pytest.fixture
def widget(mock_dispatch, mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.fs.sha", return_value="abc"
    )
    init_store(mock_System())
    return AncillaryTrustDatabaseAdmin()


def test_creates_widget(widget):
    assert type(widget.get_ref()) is Gtk.Box


def test_updates_trust_details(widget, mocker):
    mocker.patch.object(widget.trustFileDetails, "set_in_database_view")
    mocker.patch.object(widget.trustFileDetails, "set_on_file_system_view")
    mocker.patch.object(widget.trustFileDetails, "set_trust_status")
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.fs.stat",
        return_value="stat for foo file",
    )
    trust = [MagicMock(status="T", path="/tmp/foo", size=1, hash="abc", spec=Trust)]
    widget.on_trust_selection_changed(trust)
    widget.trustFileDetails.set_in_database_view.assert_called_with(
        "File: /tmp/foo\nSize: 1\nSHA256: abc"
    )
    widget.trustFileDetails.set_on_file_system_view.assert_called_with(
        "stat for foo file\nSHA256: abc"
    )
    widget.trustFileDetails.set_trust_status.assert_called_with(
        ANCILLARY_TRUSTED_FILE_MESSAGE
    )


def test_updates_trust_details_for_deleted_files(widget, mocker):
    mocker.patch.object(widget.trustFileDetails, "set_in_database_view")
    mocker.patch.object(widget.trustFileDetails, "set_on_file_system_view")
    mocker.patch.object(widget.trustFileDetails, "set_trust_status")
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.fs.stat",
        return_value="stat for foo file",
    )
    trust = [MagicMock(path="/tmp/foo")]
    widget.on_trust_selection_changed(trust)
    widget.trustFileDetails.set_in_database_view.assert_not_called()
    widget.trustFileDetails.set_on_file_system_view.assert_called_with(
        "stat for foo file\nSHA256: abc"
    )
    widget.trustFileDetails.set_trust_status.assert_called_with(
        ANCILLARY_UNKNOWN_FILE_MESSAGE
    )


def test_clears_trust_details(widget, mocker):
    mocker.patch.object(widget.trustFileDetails, "clear")
    trustBtn = widget.get_object("trustBtn")
    untrustBtn = widget.get_object("untrustBtn")
    trustBtn.set_sensitive(True)
    untrustBtn.set_sensitive(True)
    widget.on_trust_selection_changed(None)
    assert not trustBtn.get_sensitive()
    assert not untrustBtn.get_sensitive()
    widget.trustFileDetails.clear.assert_called()


def test_add_trusted_files(widget, mock_dispatch):
    widget.add_trusted_files("foo")
    mock_dispatch.assert_called_with(
        InstanceOf(Action)
        & Attrs(type=APPLY_CHANGESETS, payload=Sequence(of=InstanceOf(TrustChangeset)))
    )


def test_delete_trusted_files(widget, mock_dispatch):
    widget.add_trusted_files("foo")
    mock_dispatch.assert_called_with(
        InstanceOf(Action)
        & Attrs(
            type=APPLY_CHANGESETS,
            payload=Sequence(of=InstanceOf(TrustChangeset)),
        )
    )


def test_on_trustBtn_clicked(widget, mock_dispatch, mocker):
    mocker.patch.object(widget.trustFileDetails, "set_in_database_view")
    mocker.patch.object(widget.trustFileDetails, "set_on_file_system_view")
    mocker.patch.object(widget.trustFileDetails, "set_trust_status")
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.fs.stat",
        return_value="stat for foo file",
    )

    temp = tempfile.NamedTemporaryFile()

    trust = [
        MagicMock(status="T", path=temp.name, size=1, hash="abc", spec=Trust),
        MagicMock(status="T", path="/tmp/bar", size=1, hash="abc", spec=Trust),
    ]
    widget.on_trust_selection_changed(trust)
    widget.get_object("trustBtn").clicked()

    mock_dispatch.assert_called_with(
        InstanceOf(Action)
        & Attrs(
            type=APPLY_CHANGESETS,
            payload=Sequence(of=InstanceOf(TrustChangeset)),
        )
    )


def test_on_trustBtn_clicked_empty(widget, mock_dispatch):
    widget.get_object("trustBtn").clicked()
    mock_dispatch.assert_not_any_call(
        InstanceOf(Action)
        & Attrs(
            type=APPLY_CHANGESETS,
            payload=Sequence(of=InstanceOf(TrustChangeset)),
        )
    )


def test_on_untrustBtn_clicked(widget, mock_dispatch, mocker):
    mocker.patch.object(widget.trustFileDetails, "set_in_database_view")
    mocker.patch.object(widget.trustFileDetails, "set_on_file_system_view")
    mocker.patch.object(widget.trustFileDetails, "set_trust_status")
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.fs.stat",
        return_value="stat for foo file",
    )

    mockDialog = MagicMock(
        get_ref=MagicMock(
            return_value=MagicMock(run=MagicMock(return_value=Gtk.ResponseType.YES))
        )
    )
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.RemoveDeletedDialog",
        return_value=mockDialog,
    )
    temp = tempfile.NamedTemporaryFile()

    trust = [
        MagicMock(status="T", path=temp.name, size=1, hash="abc", spec=Trust),
        MagicMock(status="T", path="/tmp/bar", size=1, hash="abc", spec=Trust),
    ]
    widget.on_trust_selection_changed(trust)
    widget.get_object("untrustBtn").clicked()
    mock_dispatch.assert_called_with(
        InstanceOf(Action)
        & Attrs(
            type=APPLY_CHANGESETS,
            payload=Sequence(of=InstanceOf(TrustChangeset)),
        )
    )


def test_on_untrustBtn_clicked_no_remove(widget, mocker):
    mockDialog = MagicMock(
        get_ref=MagicMock(
            return_value=MagicMock(run=MagicMock(return_value=Gtk.ResponseType.NO))
        )
    )
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.RemoveDeletedDialog",
        return_value=mockDialog,
    )
    mock_delete_func = mocker.patch.object(widget, "delete_trusted_files")
    temp = tempfile.NamedTemporaryFile()

    trust = [
        MagicMock(status="T", path=temp.name, size=1, hash="abc", spec=Trust),
        MagicMock(status="T", path="/tmp/bar", size=1, hash="abc", spec=Trust),
    ]
    widget.on_trust_selection_changed(trust)
    widget.get_object("untrustBtn").clicked()
    mock_delete_func.assert_not_called()


def test_on_untrustBtn_clicked_empty(widget, mock_dispatch):
    widget.get_object("untrustBtn").clicked()
    mock_dispatch.assert_not_any_call(
        InstanceOf(Action)
        & Attrs(
            type=APPLY_CHANGESETS,
            payload=Sequence(of=InstanceOf(TrustChangeset)),
        )
    )


def test_on_file_added(widget, mock_dispatch):
    widget.on_files_added("foo")
    mock_dispatch.assert_called_with(
        InstanceOf(Action)
        & Attrs(type=APPLY_CHANGESETS, payload=Sequence(of=InstanceOf(TrustChangeset)))
    )


def test_on_file_added_empty(widget, mock_dispatch):
    widget.on_files_added(None)
    mock_dispatch.assert_not_any_call(
        InstanceOf(Action)
        & Attrs(type=APPLY_CHANGESETS, payload=Sequence(of=InstanceOf(TrustChangeset)))
    )


def test_on_file_deleted(widget, mock_dispatch):
    widget.on_files_deleted("foo")
    mock_dispatch.assert_called_with(
        InstanceOf(Action)
        & Attrs(type=APPLY_CHANGESETS, payload=Sequence(of=InstanceOf(TrustChangeset)))
    )


def test_on_file_deleted_empty(widget, mock_dispatch):
    widget.on_files_deleted(None)
    mock_dispatch.assert_not_any_call(
        InstanceOf(Action)
        & Attrs(type=APPLY_CHANGESETS, payload=Sequence(of=InstanceOf(TrustChangeset)))
    )


def test_reloads_trust_w_changeset_change(mock_dispatch, mocker):
    mockSystemFeature = Subject()
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.get_system_feature",
        return_value=mockSystemFeature,
    )
    mockSystemFeature.on_next({"changesets": mock_changesets_state()})
    init_store(mock_System())
    widget = AncillaryTrustDatabaseAdmin()
    mockTrustListSetChangeset = mocker.patch.object(
        widget.trust_file_list, "set_changesets"
    )

    changesets = [MagicMock()]
    changesets_state = mock_changesets_state(changesets)
    mockSystemFeature.on_next(
        {
            "changesets": changesets_state,
            "ancillary_trust": MagicMock(error=None, percent_complete=100),
        }
    )
    mockTrustListSetChangeset.assert_called_with(changesets)
    mock_dispatch.assert_called_with(
        InstanceOf(Action) & Attrs(type=REQUEST_ANCILLARY_TRUST)
    )


def test_load_trust(mocker):
    mockChangeset = mock_changesets_state()
    mockSystemFeature = Subject()
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.get_system_feature",
        return_value=mockSystemFeature,
    )
    init_store(mock_System())
    widget = AncillaryTrustDatabaseAdmin()
    mockAppendTrust = mocker.patch.object(widget.trust_file_list, "append_trust")
    mockInitList = mocker.patch.object(widget.trust_file_list, "init_list")
    mockSystemFeature.on_next(
        {
            "changesets": mock_changesets_state([mockChangeset]),
            "ancillary_trust": MagicMock(error=False, percent_complete=-1),
        }
    )
    mockSystemFeature.on_next(
        {
            "changesets": mock_changesets_state([mockChangeset]),
            "ancillary_trust": MagicMock(
                error=False, loading=True, percent_complete=0, trust_count=1, trust=[]
            ),
        }
    )

    mockInitList.assert_called_once_with(1)
    mockAppendTrust.assert_called_once_with([])
    mockAppendTrust.reset_mock()

    mockSystemFeature.on_next(
        {
            "changesets": mock_changesets_state([mockChangeset]),
            "ancillary_trust": MagicMock(
                error=False,
                loading=True,
                percent_complete=100,
                last_set_completed="trust",
                trust_count=1,
            ),
        }
    )

    mockAppendTrust.assert_called_once_with("trust")

    mockSystemFeature.on_next(
        {
            "changesets": mock_changesets_state([mockChangeset]),
            "ancillary_trust": MagicMock(
                error=False,
                loading=False,
                percent_complete=100,
                last_set_completed="trust",
                trust_count=1,
            ),
        }
    )


def test_load_trust_in_progress(mocker):
    mockChangeset = mock_changesets_state()
    mockSystemFeature = Subject()
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.get_system_feature",
        return_value=mockSystemFeature,
    )
    init_store(mock_System())
    widget = AncillaryTrustDatabaseAdmin()
    mockAppendTrust = mocker.patch.object(widget.trust_file_list, "append_trust")
    mockInitList = mocker.patch.object(widget.trust_file_list, "init_list")
    mockSystemFeature.on_next(
        {
            "changesets": mock_changesets_state([mockChangeset]),
            "ancillary_trust": MagicMock(
                error=False,
                loading=True,
                percent_complete=10,
                trust_count=10,
                trust=["trust1"],
            ),
        }
    )

    mockInitList.assert_called_once_with(10)
    mockAppendTrust.assert_called_once_with(["trust1"])
    # the rest of the test would be the same as test_load_trust


def test_load_trust_w_exception(mock_dispatch, mocker):
    mockSystemFeature = Subject()
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_database_admin.get_system_feature",
        return_value=mockSystemFeature,
    )
    mockSystemFeature.on_next({"changesets": mock_changesets_state()})
    init_store(mock_System())
    AncillaryTrustDatabaseAdmin()

    mockSystemFeature.on_next(
        {
            "changesets": mock_changesets_state(),
            "ancillary_trust": MagicMock(loading=False, error="foo"),
        }
    )
    mock_dispatch.assert_called_with(
        InstanceOf(Action)
        & Attrs(
            type=ADD_NOTIFICATION,
            payload=Attrs(type=NotificationType.ERROR, text=ANCILLARY_TRUST_LOAD_ERROR),
        )
    )


def test_incomplete_sources_are_visible_and_read_only(widget, mock_dispatch):
    source = MagicMock()
    source.trust_source_errors.return_value = [
        "/etc/fapolicyd/trust.d/vendor/team: line 2: missing final newline",
        "unreadable primary",
    ]
    state = {
        "system": MagicMock(system=source),
        "changesets": mock_changesets_state(),
        "ancillary_trust": MagicMock(error=False, percent_complete=-1),
    }
    widget.on_next_system(state)
    assert widget.source_error.get_visible()
    assert "vendor/team: line 2" in widget.source_error.get_text()
    assert "unreadable primary" in widget.source_error.get_tooltip_text()
    assert not widget.trust_file_list.get_object("actionButtons").get_sensitive()
    assert not widget.get_object("untrustBtn").get_sensitive()
    mock_dispatch.reset_mock()
    widget.add_trusted_files("/somewhere")
    widget.delete_trusted_files("/other")
    mock_dispatch.assert_not_called()

    source.trust_source_errors.return_value = []
    widget.on_next_system(state)
    assert not widget.source_error.get_visible()
    assert widget.trust_file_list.get_object("actionButtons").get_sensitive()
