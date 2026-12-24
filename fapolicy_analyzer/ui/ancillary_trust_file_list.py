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

import os.path
from types import SimpleNamespace

import gi

import fapolicy_analyzer.ui.strings as strings
from fapolicy_analyzer.ui.add_file_button import AddFileButton
from fapolicy_analyzer.ui.changeset_wrapper import TrustChangeset
from fapolicy_analyzer.ui.configs import Colors
from fapolicy_analyzer.ui.trust_file_list import TrustFileList, epoch_to_string

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # isort: skip


class AncillaryTrustFileList(TrustFileList):
    def __init__(self, trust_func):
        self.__changes_column: Gtk.TreeViewColumn = None
        self.__changeset_map = {}
        addBtn = AddFileButton()
        addBtn.files_added += self.on_addBtn_files_added

        super().__init__(trust_func, self.__status_markup, addBtn.get_ref())

    def __status_markup(self, status):
        s = status.lower()
        return (
            ("<b><u>T</u></b> / D", Colors.LIGHT_GREEN)
            if s == "t"
            else ("T / <b><u>D</u></b>", Colors.LIGHT_RED, Colors.WHITE)
            if s == "d"
            else ("T / D", Colors.ORANGE)
        )

    def _columns(self):
        self.__changes_column = Gtk.TreeViewColumn(
            strings.FILE_LIST_CHANGES_HEADER,
            Gtk.CellRendererText(background=Colors.LIGHT_GRAY),
            text=6,
        )
        self.__changes_column.set_sort_column_id(6)
        return [self.__changes_column, *super()._columns()]

    def _row_data(self, data):
        base_data = super()._row_data(data)
        changes = (
            strings.CHANGESET_ACTION_ADD
            if self.__changeset_map.get(data.path) == "Add"
            else ""
        )
        return [*base_data, changes]

    def set_changesets(self, changesets):
        # The last queued trust action for each path wins.
        actions = {}
        for change in changesets or []:
            if isinstance(change, TrustChangeset):
                actions.update(change.action_map())
        self.__changeset_map = actions

    def init_list(self, count_of_trust_entries):
        store = Gtk.ListStore(str, str, str, object, str, str, str)
        self.load_store(count_of_trust_entries, store)

    def load_store(self, count_of_trust_entries, store):
        self.__changes_column.set_visible(bool(self.__changeset_map))

        for pth, action in self.__changeset_map.items():
            if action != "Del":
                continue
            file_exists = os.path.isfile(pth)
            status = "d" if file_exists else "u"
            data = SimpleNamespace(path=pth, status=status)
            secs_epoch = int(os.path.getmtime(pth)) if file_exists else None
            date_time = epoch_to_string(secs_epoch)
            store.append(
                [
                    "T/D",
                    date_time,
                    pth,
                    data,
                    Colors.WHITE,
                    Colors.BLACK,
                    strings.CHANGESET_ACTION_DEL,
                ]
            )

        # The loader counts all rows, including deletions absent from the draft.
        super().load_store(count_of_trust_entries + len(store), store)

    def on_addBtn_files_added(self, files):
        if files:
            self.files_added(files)
