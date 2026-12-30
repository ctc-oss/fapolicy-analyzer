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

import logging
from locale import gettext as _

import gi

from fapolicy_analyzer.events import Events

import fapolicy_analyzer.ui.strings as strings
from fapolicy_analyzer.ui.actions import (
    NotificationType,
    add_notification,
    request_system_trust,
)
from fapolicy_analyzer.ui.store import dispatch, get_system_feature
from fapolicy_analyzer.ui.trust_file_details import (
    TrustFileDetails,
    has_check,
    source_label,
)
from fapolicy_analyzer.ui.trust_file_list import TrustFileList, status_markup
from fapolicy_analyzer.ui.ui_widget import UIConnectedWidget

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # isort: skip


class _PublishedTrustList(TrustFileList):
    def __init__(self, trust_func, markup_func=None):
        super().__init__(trust_func, markup_func)
        # Avoid measuring every offscreen row after a search. Display line
        # breaks as glyphs in the list and keep the original path in the model.
        for column in self.treeView.get_columns():
            column.set_sizing(Gtk.TreeViewColumnSizing.FIXED)
            cell = column.get_cells()[0]
            cell.set_property("single-paragraph-mode", True)
            if not column.get_expand():
                column.set_cell_data_func(cell, self._fit_metadata)
        self.treeView.set_fixed_height_mode(True)

    def _fit_metadata(self, column, cell, *_):
        # A longer source or date may first appear far down the list.
        # Grow only as needed, leaving the remaining space for the path.
        width = cell.get_preferred_width(self.treeView)[1]
        width += self.treeView.style_get_property("horizontal-separator")
        if width > max(column.get_width(), column.get_min_width()):
            column.set_min_width(width)
            column.queue_resize()

    def _columns(self):
        columns = super()._columns()
        source = Gtk.TreeViewColumn(
            _("Published source"), Gtk.CellRendererText(), text=6
        )
        source.set_sort_column_id(6)
        columns.insert(1, source)
        return columns

    def init_list(self, count_of_trust_entries):
        store = Gtk.ListStore(str, str, str, object, str, str, str)
        self.load_store(count_of_trust_entries, store)

    def _row_data(self, data):
        return [*super()._row_data(data), source_label(data)]


class SystemTrustDatabaseAdmin(UIConnectedWidget, Events):
    __events__ = ["file_added_to_ancillary_trust"]
    selectedFiles = None

    def __init__(self):
        UIConnectedWidget.__init__(
            self, get_system_feature(), on_next=self.on_next_system
        )
        Events.__init__(self)
        self.__error = None
        self.__loading = False
        self.__loading_timestamp = None
        self.__loading_percent = -1
        self.__checkpoint = None

        self.trust_file_list = _PublishedTrustList(
            trust_func=self.__load_trust, markup_func=status_markup
        )
        self.trust_file_list.trust_selection_changed += self.on_trust_selection_changed
        self.get_object("leftBox").pack_start(
            self.trust_file_list.get_ref(), True, True, 0
        )

        self.trustFileDetails = TrustFileDetails()
        self.get_object("rightBox").pack_start(
            self.trustFileDetails.get_ref(), True, True, 0
        )

    def __load_trust(self):
        self.__loading = True
        self.__loading_percent = -1
        dispatch(request_system_trust())

    def on_next_system(self, system):
        def started_loading(state):
            return (
                self.__loading
                and state.loading
                and state.percent_complete >= 0
                and (
                    self.__loading_percent == -1
                    or (state.percent_complete == 0 and self.__loading_timestamp != state.timestamp)
                )
            )

        def still_loading(state):
            return (
                self.__loading
                and state.loading
                and state.percent_complete > 0
                and self.__loading_percent != state.percent_complete
            )

        def done_loading(state):
            return (
                self.__loading and not state.loading and state.percent_complete >= 100
            )

        # A draft edit alone cannot change the published rows. A new
        # checkpoint can, even when the previous load already finished.
        checkpoint = getattr(system.get("system"), "checkpoint", None)
        previous = self.__checkpoint
        self.__checkpoint = checkpoint
        if previous is not None and checkpoint is not previous:
            self.__load_trust()
            return

        trust_state = system.get("system_trust")

        if not trust_state.loading and self.__error != trust_state.error:
            self.__error = trust_state.error
            self.__loading = False
            logging.error("%s: %s", strings.SYSTEM_TRUST_LOAD_ERROR, self.__error)
            dispatch(
                add_notification(
                    strings.SYSTEM_TRUST_LOAD_ERROR, NotificationType.ERROR
                )
            )
        elif started_loading(trust_state):
            self.__loading_timestamp = trust_state.timestamp
            self.__error = None
            self.__loading_percent = (
                trust_state.percent_complete if trust_state.percent_complete >= 0 else 0
            )
            self.trust_file_list.set_loading(True)
            self.trust_file_list.init_list(trust_state.trust_count)
            self.trust_file_list.append_trust(trust_state.trust)
        elif still_loading(trust_state):
            self.__error = None
            self.__loading_percent = trust_state.percent_complete
            self.trust_file_list.append_trust(trust_state.last_set_completed)
        elif done_loading(trust_state):
            self.__error = None
            self.__loading = False
            self.__loading_percent = 100

    def on_trust_selection_changed(self, trusts):
        self.selectedFiles = trusts
        self.get_object("addBtn").set_sensitive(self._can_add())
        if trusts:
            self.trustFileDetails.render(trusts[-1], "st")
        else:
            self.trustFileDetails.clear()

    def _can_add(self):
        return bool(self.selectedFiles) and all(
            has_check(t, "D") for t in self.selectedFiles
        )

    def on_addBtn_clicked(self, *args):
        if self._can_add():
            self.file_added_to_ancillary_trust(
                *[sfile.path for sfile in self.selectedFiles]
            )
