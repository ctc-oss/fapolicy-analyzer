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
from unittest.mock import MagicMock

import gi
import pytest

from fapolicy_analyzer.ui.add_file_button import AddFileButton

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # isort: skip


@pytest.fixture
def widget():
    return AddFileButton()


def test_creates_widget(widget):
    assert type(widget.get_ref()) is Gtk.Button


def test_fires_files_added(widget, mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.add_file_button.FileChooserDialog.run",
        return_value=Gtk.ResponseType.OK,
    )
    mocker.patch(
        "fapolicy_analyzer.ui.add_file_button.FileChooserDialog.get_filenames",
        return_value=["foo"],
    )
    mockHandler = MagicMock()
    widget.files_added += mockHandler
    addBtn = widget.get_ref()
    addBtn.set_parent(Gtk.Window())
    addBtn.clicked()
    mockHandler.assert_called_with(["foo"])


def test_fires_files_w_spaces_added(widget, mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.add_file_button.FileChooserDialog.run",
        return_value=Gtk.ResponseType.OK,
    )
    mocker.patch(
        "fapolicy_analyzer.ui.add_file_button.FileChooserDialog.get_filenames",
        return_value=["/tmp/a file name with spaces"],
    )
    mocker.patch(
        "fapolicy_analyzer.ui.add_file_button.Gtk.MessageDialog.run",
        return_value=Gtk.ResponseType.OK,
    )
    mockHandler = MagicMock()
    widget.files_added += mockHandler
    addBtn = widget.get_ref()
    addBtn.set_parent(Gtk.Window())
    addBtn.clicked()
    mockHandler.assert_called_once_with(["/tmp/a file name with spaces"])


def test_add_to_fragment(widget, mocker):
    widget.fragments = ["nested/site"]
    handler = MagicMock()
    widget.files_added += handler

    def choose(dialog):
        choice = dialog.get_extra_widget().get_children()[1]
        choice.set_active(1)
        return ["/tmp/two words", "/tmp/unavailable"]

    mocker.patch("fapolicy_analyzer.ui.add_file_button.FileChooserDialog.get_filenames", choose)
    widget.get_ref().set_parent(Gtk.Window())
    widget.get_ref().clicked()
    handler.assert_called_once_with(["/tmp/two words", "/tmp/unavailable"], "nested/site")
