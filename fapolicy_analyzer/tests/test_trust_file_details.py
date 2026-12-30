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

import pytest
import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk
from fapolicy_analyzer.ui.trust_file_details import TrustFileDetails


@pytest.fixture
def widget():
    return TrustFileDetails()


def test_creates_widget(widget):
    assert type(widget.get_ref()) is Gtk.Grid


def test_set_and_clear_details(widget):
    widget.set_in_database_view("stored")
    widget.set_on_file_system_view("actual")
    widget.set_trust_status("status")
    fields = [
        widget.get_object(name)
        for name in ("inDatabaseView", "onFileSystemView", "fileTrustStatusView")
    ]
    assert [field.get_text() for field in fields] == ["stored", "actual", "status"]
    widget.clear()
    assert all(field.get_text() == "" for field in fields)
