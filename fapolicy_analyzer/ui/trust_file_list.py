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

from concurrent.futures import ThreadPoolExecutor
from locale import gettext as _  # skip
from queue import Empty, Queue
from threading import Event
from time import localtime, mktime, monotonic, strftime, strptime

import gi

import fapolicy_analyzer.ui.strings as strings
from fapolicy_analyzer.ui.configs import Colors
from fapolicy_analyzer.ui.searchable_list import SearchableList
from fapolicy_analyzer.ui.strings import (
    FILE_LABEL,
    FILES_LABEL,
    FILTERING_DISABLED_DURING_LOADING_MESSAGE,
)
from fapolicy_analyzer.util.format import f

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk, Pango  # isort: skip


def epoch_to_string(secsEpoch):
    if secsEpoch is not None:
        # If last modified after midnight, display mtime, otherwise date
        # This strips off the hours, minutes, seconds to yield midnight 00:00:00
        timeMidnight = strptime(strftime("%d %b %y", localtime()), "%d %b %y")
        secsEpochMidnight = int(mktime(timeMidnight))

        if secsEpoch >= secsEpochMidnight:
            return strftime("%H:%M:%S", localtime(secsEpoch))
        else:
            return strftime("%Y-%m-%d", localtime(secsEpoch))
    else:
        return "—"


def status_markup(status):
    status = status.upper()
    if status == "T":
        return f'<span color="{Colors.GREEN}"><b><u>T</u></b></span> / D', Colors.LIGHT_GREEN
    if status == "D":
        return f'T / <span color="{Colors.RED}"><b><u>D</u></b></span>', Colors.LIGHT_RED
    return (status if status in ("E", "U") else "?"), Colors.LIGHT_ORANGE


class TrustFileList(SearchableList):
    def __init__(self, trust_func, markup_func=None, *args):
        self.__events__ = [
            *super().__events__,
            "files_added",
            "files_deleted",
            "trust_selection_changed",
        ]

        super().__init__(
            self._columns(),
            *args,
            searchColumnIndex=2,
            defaultSortIndex=2,
            defaultSortDirection=Gtk.SortType.ASCENDING,
            selection_type="multi",
        )
        self.trust_func = trust_func
        self.markup_func = markup_func
        self.__executor = ThreadPoolExecutor(max_workers=100)
        self.__event = Event()
        self.__rows = None
        self.refresh()
        self.selection_changed += self.__handle_selection_changed
        self.get_ref().connect("destroy", self.on_destroy)
        self.total = 0

    def __handle_selection_changed(self, data):
        trust = [datum[3] for datum in data] if data else None
        self.trust_selection_changed(trust)

    def _columns(self):
        # trust status column
        trustColumn = Gtk.TreeViewColumn(
            strings.FILE_LIST_TRUST_HEADER,
            Gtk.CellRendererText(background=Colors.LIGHT_GRAY, xalign=0.5),
            markup=0,
        )
        trustColumn.set_sort_column_id(0)

        # modification time column
        mtimeRenderer = Gtk.CellRendererText()
        mtimeColumn = Gtk.TreeViewColumn(
            strings.FILE_LIST_MTIME_HEADER,
            mtimeRenderer,
            text=1,
            cell_background=4,
            foreground=5,
        )
        mtimeColumn.set_sort_column_id(1)

        # fullpath column
        # Keep both ends of long paths visible. The details pane holds the
        # complete path, and filtering still uses the full model value.
        fileRenderer = Gtk.CellRendererText(ellipsize=Pango.EllipsizeMode.MIDDLE)
        fileColumn = Gtk.TreeViewColumn(
            strings.FILE_LIST_FILE_HEADER,
            fileRenderer,
            text=2,
            cell_background=4,
            foreground=5,
        )
        fileColumn.set_sort_column_id(2)
        fileColumn.set_expand(True)
        fileColumn.set_sizing(Gtk.TreeViewColumnSizing.FIXED)
        fileColumn.set_fixed_width(100)
        return [trustColumn, mtimeColumn, fileColumn]

    def _update_list_status(self, count):
        label = FILE_LABEL if self.total == 1 else FILES_LABEL
        denom_str = (
            ""
            if count == 0 or count == self.total
            else " ".join(["/", str(self.total)])
        )
        super()._update_list_status(" ".join([str(count), denom_str, label]))

    def _update_loading_status(self, status):
        super()._update_list_status(status)

    def _row_data(self, data):
        status, *rest = (
            self.markup_func(data.status) if self.markup_func else (data.status,)
        )
        bg_color, *rest = rest if rest else (Colors.SURFACE,)
        txt_color, *rest = rest if rest else (Colors.TEXT,)
        actual = data.actual
        date_time = (
            _("Missing")
            if data.status.upper() == "U"
            else epoch_to_string(actual.last_modified if actual else None)
        )
        return status, date_time, data.path, data, bg_color, txt_color

    def on_destroy(self, *args):
        self.__event.set()
        self.__executor.shutdown()
        return False

    def refresh(self):
        self.trust_func()

    def init_list(self, count_of_trust_entries):
        store = Gtk.ListStore(str, str, str, object, str, str)
        self.load_store(count_of_trust_entries, store)

    def load_store(self, count_of_trust_entries, store):
        # Aim to spend half of each interval draining ready rows, leaving
        # time for input, progress updates and repaints on the GTK thread.
        interval_ms = 12
        budget_seconds = (interval_ms / 1000) / 2
        last_percent = -1
        columns = range(store.get_n_columns())

        def process_rows(queue, total, store, event):
            nonlocal last_percent
            deadline = monotonic() + budget_seconds
            while not event.is_set():
                try:
                    row = queue.get_nowait()
                except Empty:
                    break
                store.insert_with_valuesv(-1, columns, row)
                queue.task_done()
                if monotonic() >= deadline:
                    break

            if event.is_set():
                return False

            count = self._get_tree_count()
            if count < total:
                pct = int(count / total * 100)
                if pct == last_percent:
                    return True
                last_percent = pct
                self._update_loading_status(f(_("Loading trust {pct}% complete...")))
                self._update_progress(pct)
                return True
            else:
                if self.search.get_text():
                    self._apply_search()
                else:
                    self._update_list_status(count)
                self._update_progress(100)
                self.search.set_sensitive(True)
                self.search.set_tooltip_text(None)
                return False

        self.__event.set()  # cancel any processing currently running
        self.__rows = store
        super().load_store(store, filterable=False)
        self._update_loading_status("Loading trust 0% complete...")
        self.set_loading(False)
        self.search.set_sensitive(False)
        self.search.set_tooltip_text(FILTERING_DISABLED_DURING_LOADING_MESSAGE)
        self.total = count_of_trust_entries
        self.__queue = Queue()
        self.__event = Event()
        GLib.timeout_add(
            interval_ms,
            process_rows,
            self.__queue,
            count_of_trust_entries,
            self._store,
            self.__event,
        )

    def on_search_activate(self, *args):
        if self.__rows is not None and self.search.get_sensitive():
            self._apply_search()

    def _filter_view(self, model, treeiter, data):
        return self.__query in model.get_value(treeiter, self.searchColumnIndex)

    def _apply_search(self):
        # Refiltering a live sorted view emits a change for every row that
        # comes or goes. Build the new view off-screen and swap it in once.
        selection = self.treeSelection
        model, paths = selection.get_selected_rows()
        if model is not self.__rows:
            paths = [
                self._store.convert_path_to_child_path(model.convert_path_to_child_path(path))
                for path in paths
            ]
        # ListStore iters survive sorting, even for duplicate file paths.
        selected = [self.__rows.get_iter(p) for p in paths]
        self.__query = self.search.get_text()
        selection.handler_block_by_func(self.on_view_selection_changed)
        try:
            super().load_store(self.__rows, filterable=bool(self.__query))
            model = self.treeView.get_model()
            for row in selected:
                path = self.__rows.get_path(row)
                if self.__query:
                    path = self._store.convert_child_path_to_path(path)
                    if path is None:
                        continue
                    path = model.convert_child_path_to_path(path)
                selection.select_path(path)
        finally:
            selection.handler_unblock_by_func(self.on_view_selection_changed)
        if selected:
            self.on_view_selection_changed(selection)

    def append_trust(self, trust):
        def process_trust(trust, event, queue):
            for data in trust:
                if event.is_set():
                    return
                queue.put(self._row_data(data))

        if not self.__event.is_set():
            self.__executor.submit(process_trust, trust, self.__event, self.__queue)
