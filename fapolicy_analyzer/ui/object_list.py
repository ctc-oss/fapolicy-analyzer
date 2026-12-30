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

from locale import gettext as _

import gi
from fapolicy_analyzer.events import Events

from fapolicy_analyzer.ui.strings import (
    FILE_LIST_RULE_ID_HEADER,
    FILE_LIST_PERM_HEADER,
    ACCESS_ALLOWED_TOOLTIP,
    ACCESS_DENIED_TOOLTIP,
)
from fapolicy_analyzer.ui.configs import Colors
from fapolicy_analyzer.ui.subject_list import SubjectList

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # isort: skip


class ObjectList(SubjectList, Events):
    def __init__(self):
        super().__init__()
        self.__events__ = [
            "file_selection_changed",
            "rule_view_activate",
        ]
        Events.__init__(self)
        self.reconcileContextMenu = self._build_reconcile_context_menu()
        self.get_object("treeView").set_tooltip_column(8)
        self.selection_changed += self._rule_selection_changed

    def _columns(self):
        columns = super()._columns()

        rule_cell = Gtk.CellRendererText(background=Colors.LIGHT_GRAY)
        rule_column = Gtk.TreeViewColumn(FILE_LIST_RULE_ID_HEADER, rule_cell, text=7)
        rule_column.set_sort_column_id(7)
        columns.insert(0, rule_column)

        perm_cell = Gtk.CellRendererText(background=Colors.LIGHT_GRAY, xalign=0.5)
        perm_column = Gtk.TreeViewColumn(FILE_LIST_PERM_HEADER, perm_cell, text=6)
        perm_column.set_sort_column_id(6)
        columns.insert(2, perm_column)
        return columns

    def __markup(self, value, options, seperator=" / ", multiValue=False):
        def wrap(x):
            return f"<u><b>{x}</b></u>"

        valueSet = set(value.upper()) if multiValue else {value.upper()}
        matches = set(options).intersection(valueSet)
        return seperator.join([wrap(o) if o in matches else o for o in options])

    def __colors(self, access, status, trust):
        green = (Colors.LIGHT_GREEN, Colors.TEXT, ACCESS_ALLOWED_TOOLTIP)
        orange = (Colors.LIGHT_ORANGE, Colors.TEXT, ACCESS_ALLOWED_TOOLTIP)
        red = (Colors.LIGHT_RED, Colors.TEXT, ACCESS_DENIED_TOOLTIP)
        if access in ("?", "F"):
            return Colors.LIGHT_GRAY, Colors.TEXT, _("No allow or deny decision recorded")
        if access.upper() != "A":
            return red
        elif trust.lower() in ["at", "st"] and status.lower() == "t":
            return green
        else:
            return orange

    def _build_reconcile_context_menu(self):
        menu = super()._build_reconcile_context_menu()
        rulesItem = Gtk.MenuItem.new_with_label("Go To Rule")
        rulesItem.connect("activate", self.on_rule_menu_activate)
        rulesItem.set_sensitive(False)
        self.rule_item = rulesItem
        menu.append(rulesItem)
        menu.show_all()
        return menu

    def _rule_selection_changed(self, rows):
        self.rule_item.set_sensitive(bool(rows and len(rows) == 1 and rows[0][9] is not None))

    def on_rule_menu_activate(self, *args):
        model, paths = self.get_object("treeView").get_selection().get_selected_rows()
        if len(paths) == 1:
            row = model[paths[0]]
            if row[9] is not None:
                self.rule_view_activate(rule_id=row[9], policy_identity=row[10])

    def load_store(self, objects, **kwargs):
        self._systemTrust = kwargs.get("systemTrust", [])
        self._ancillaryTrust = kwargs.get("ancillaryTrust", [])
        store = Gtk.ListStore(str, str, str, object, str, str, str, str, str, object, str)
        for event in objects:
            o = event.object
            rule = str(event.rule_id) if event.rule_id is not None else "—"
            status, status_tooltip = self._trust_markup(o)
            if o.access in ("?", "F"):
                access = _("Fallback") if o.access == "F" else "?"
            else:
                access = self.__markup(o.access.upper(), ["A", "D"])
            bg_color, txt_color, access_tooltip = self.__colors(o.access, o.trust_status, o.trust)
            tooltip = status_tooltip + "\n" + access_tooltip
            store.append(
                [
                    status,
                    access,
                    o.file,
                    o,
                    bg_color,
                    txt_color,
                    o.perm,
                    rule,
                    tooltip,
                    event.linked_rule_id,
                    event.policy_identity,
                ]
            )

        # call grandfather SearchableList's load_store method
        super(SubjectList, self).load_store(store)
