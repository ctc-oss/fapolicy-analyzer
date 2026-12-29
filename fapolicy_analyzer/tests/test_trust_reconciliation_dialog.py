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

import context  # noqa: F401

gi.require_version("Gtk", "3.0")
from unittest.mock import MagicMock

from gi.repository import Gtk
from mocks import checked_trust, detail_text

from fapolicy_analyzer.ui.strings import (
    ANCILLARY_DISCREPANCY_FILE_MESSAGE,
    ANCILLARY_TRUSTED_FILE_MESSAGE,
    ANCILLARY_UNKNOWN_FILE_MESSAGE,
    SYSTEM_DISCREPANCY_FILE_MESSAGE,
    SYSTEM_TRUSTED_FILE_MESSAGE,
    SYSTEM_UNKNOWN_FILE_MESSAGE,
    UNKNOWN_FILE_MESSAGE,
)
from fapolicy_analyzer.ui.trust_reconciliation_dialog import TrustReconciliationDialog


def test_creates_widget():
    widget = TrustReconciliationDialog(MagicMock(trust="u", file="/foo"))
    assert type(widget.get_ref()) is Gtk.Dialog


def test_adds_dialog_to_parent():
    parent = Gtk.Window()
    widget = TrustReconciliationDialog(MagicMock(trust="u", file="/foo"), parent=parent)
    assert widget.get_ref().get_transient_for() == parent


def test_shows_checked_metadata_only(mocker):
    stat = mocker.patch("fapolicy_analyzer.util.fs.stat")
    digest = mocker.patch("fapolicy_analyzer.util.fs.sha")
    trust = checked_trust("D", "/tmp/quoted'path", source="Debian", source_id=3)
    subject = MagicMock(trust="ST", file=trust.path)
    widget = TrustReconciliationDialog(subject, databaseTrust=trust)
    assert detail_text(widget.details, "inDatabaseView") == (
        f"File: {trust.path}\nSource: Debian (3)\nSize: 0\nSHA-512: {trust.hash}"
    )
    assert detail_text(widget.details, "onFileSystemView").startswith(
        f"Size: 0\nSHA-512: {trust.actual.hash}\nModified: "
    )
    stat.assert_not_called()
    digest.assert_not_called()


@pytest.mark.parametrize(
    "trust, record, message, action",
    [
        ("st", checked_trust("T"), SYSTEM_TRUSTED_FILE_MESSAGE, None),
        ("st", checked_trust("D"), SYSTEM_DISCREPANCY_FILE_MESSAGE, "trustBtn"),
        ("st", checked_trust("?"), SYSTEM_UNKNOWN_FILE_MESSAGE, None),
        ("st", checked_trust("U"), "The file is missing.", None),
        ("st", checked_trust("E", diagnostic="Access denied"), "Access denied", None),
        ("at", checked_trust("T"), ANCILLARY_TRUSTED_FILE_MESSAGE, "untrustBtn"),
        ("at", checked_trust("D"), ANCILLARY_DISCREPANCY_FILE_MESSAGE, "trustBtn"),
        ("at", checked_trust("?"), ANCILLARY_UNKNOWN_FILE_MESSAGE, None),
        ("at", checked_trust("U"), "The file is missing.", None),
        ("at", checked_trust("E", diagnostic="Read error"), "Read error", None),
        ("at", None, ANCILLARY_UNKNOWN_FILE_MESSAGE, None),
        ("st", None, SYSTEM_UNKNOWN_FILE_MESSAGE, None),
        ("u", None, UNKNOWN_FILE_MESSAGE, "trustBtn"),
        ("baz", None, UNKNOWN_FILE_MESSAGE, None),
    ],
)
def test_reconciliation_actions_and_messages(trust, record, message, action):
    widget = TrustReconciliationDialog(MagicMock(trust=trust, file="/tmp/foo"), record)
    if record is None:
        assert "Size: Unknown" in detail_text(widget.details, "inDatabaseView")
    if record is None or record.actual is None:
        assert "Size: Unknown" in detail_text(widget.details, "onFileSystemView")
    assert detail_text(widget.details, "fileTrustStatusView") == message
    for button in ("trustBtn", "untrustBtn"):
        assert widget.get_object(button).get_visible() == (button == action)
