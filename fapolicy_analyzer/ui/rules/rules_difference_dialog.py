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

from fapolicy_analyzer import System, rules_difference
from fapolicy_analyzer.ui.ui_widget import UIBuilderWidget
from fapolicy_analyzer.ui.searchable_list import SearchableList

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Pango  # isort: skip


def filter_rule_diff(previous_system, current_system):
    # Keep unchanged context so a move shows the new order on both sides.
    rows = []
    for line in rules_difference(previous_system, current_system).split("\n"):
        if line.startswith((" ", "-", "+")):
            rows.append(line)
        elif line.startswith("\\ ") and rows:
            rows[-1] += "\n" + line
    return rows


class RulesDifferenceDialog(UIBuilderWidget):
    def __init__(
        self,
        current_system: System,
        previous_system: System,
        parent=None,
    ):
        super().__init__()
        if parent:
            self.get_ref().set_transient_for(parent)

        rows = filter_rule_diff(previous_system, current_system)
        self.prev_list = self._pane("prevContent", rows, "-")
        self.new_list = self._pane("newContent", rows, "+")

    def _pane(self, container, rows, marker):
        # SearchableList sorts the model. Sort on source position, never policy text.
        column = Gtk.TreeViewColumn("", Gtk.CellRendererText(), text=0, weight=2)
        pane = SearchableList([column], defaultSortIndex=1, view_headers_visible=False)
        # A clipped path should have a visible scrollbar even before pointer movement.
        pane.treeView.get_ancestor(Gtk.ScrolledWindow).set_overlay_scrolling(False)
        # The generic row count includes headings, comments and blank lines.
        pane.treeCount.get_parent().hide()
        self.get_object(container).pack_start(pane.get_ref(), True, True, 0)
        store = Gtk.ListStore(str, int, int)
        first_change = None
        for line in rows:
            if first_change is None and line[0] != " ":
                first_change = len(store)
            if line[0] in (" ", marker):
                weight = Pango.Weight.BOLD if line[0] == marker else Pango.Weight.NORMAL
                store.append((line, len(store), weight))

        pane.load_store(store)
        if first_change is not None and len(store):
            path = Gtk.TreePath.new_from_indices([min(first_change, len(store) - 1)])
            pane.treeView.scroll_to_cell(path, None, True, 0.25, 0)
        return pane
