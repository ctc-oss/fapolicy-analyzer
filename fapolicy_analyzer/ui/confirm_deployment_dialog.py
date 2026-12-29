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
from typing import Optional, Sequence

import gi
from fapolicy_analyzer import System
from fapolicy_analyzer.ui.rules.rules_difference_dialog import (
    RulesDifferenceDialog,
    filter_rule_diff,
)
from fapolicy_analyzer.ui.config.config_difference_dialog import (
    ConfigDifferenceDialog,
    filter_config_diff,
)
from fapolicy_analyzer.ui.config.trust_filter_difference_dialog import (
    TrustFilterDifferenceDialog,
    filter_trust_filter_diff,
)
from fapolicy_analyzer.ui.changeset_wrapper import Changeset, TrustChangeset
from fapolicy_analyzer.ui.configs import Colors
from fapolicy_analyzer.ui.strings import (
    CHANGESET_ACTION_ADD_TRUST,
    CHANGESET_ACTION_DEL_TRUST,
    CHANGESET_ACTION_RULES,
    CHANGESET_ACTION_CONFIG,
    CHANGESET_ACTION_FILTER,
    DEPLOY_ANCILLARY_CONFIRM_DLG_ACTION_COL_HDR,
    DEPLOY_ANCILLARY_CONFIRM_DLG_CHANGE_COL_HDR,
)
from fapolicy_analyzer.ui.ui_widget import UIBuilderWidget

gi.require_version("GtkSource", "3.0")
from gi.repository import Gtk  # isort: skip


class ConfirmDeploymentDialog(UIBuilderWidget):
    def __init__(
        self,
        changesets: Sequence[Changeset],
        current_system: System,
        previous_system: System,
        parent: Gtk.Window = None,
        *,
        plan: Optional[Sequence[str]] = None,
    ):
        super().__init__()

        if parent:
            self.get_ref().set_transient_for(parent)

        changes_view = self.get_object("changesTreeView")
        self.__config_changes_view(changes_view)
        self.__current_system = current_system
        self.__previous_system = previous_system
        if plan is None:
            plan = current_system.deployment_plan() if current_system is not None else []
        changes_view.set_model(self.__load_store(changesets, plan))

    def __config_changes_view(self, view: Gtk.TreeView):
        columnAction = Gtk.TreeViewColumn(
            DEPLOY_ANCILLARY_CONFIRM_DLG_ACTION_COL_HDR,
            Gtk.CellRendererText(background=Colors.LIGHT_GRAY),
            text=0,
        )
        columnAction.set_sort_column_id(0)
        view.append_column(columnAction)

        columnFile = Gtk.TreeViewColumn(
            DEPLOY_ANCILLARY_CONFIRM_DLG_CHANGE_COL_HDR, Gtk.CellRendererText(), text=1
        )
        columnFile.set_sort_column_id(1)
        view.append_column(columnFile)

    def __load_store(
        self, changesets: Sequence[Changeset], plan: Sequence[str]
    ) -> Gtk.ListStore:
        # Only the backend plan determines what will be written. The edit history
        # can include reverted changes, and a filtered diff can hide changed lines.
        store = Gtk.ListStore(str, str)
        if "trust" in plan:
            actions = {"Add": CHANGESET_ACTION_ADD_TRUST, "Del": CHANGESET_ACTION_DEL_TRUST}
            for change in changesets:
                if isinstance(change, TrustChangeset):
                    for path, action, destination in change.edits():
                        if destination:
                            path = f"{path}  [trust.d/{destination}]"
                        store.append((actions.get(action, _("Edit Trust")), path))
            if not len(store):
                store.append((_("Edit Trust"), _("File trust")))

        editors = (
            ("configuration", CHANGESET_ACTION_CONFIG, "expandConfigButton", filter_config_diff),
            ("filter", CHANGESET_ACTION_FILTER, "expandFilterButton", filter_trust_filter_diff),
            ("rules", CHANGESET_ACTION_RULES, "expandRuleButton", filter_rule_diff),
        )
        for resource, action, button, difference in editors:
            self.get_object(button).set_visible(resource in plan)
            if resource not in plan:
                continue
            diffs = difference(self.__previous_system, self.__current_system)
            adds = sum(line.startswith("+") for line in diffs)
            dels = sum(line.startswith("-") for line in diffs)
            parts = []
            if adds:
                parts.append(f"{adds} addition{'s' if adds > 1 else ''}")
            if dels:
                parts.append(f"{dels} removal{'s' if dels > 1 else ''}")
            message = " and ".join(parts) + " made" if parts else _("Changed")
            store.append((action, message))
        return store

    def get_save_state(self) -> bool:
        return self.get_object("saveStateCbn").get_active()

    def on_expandRuleButton_clicked(self, *args):
        diff_dialog = RulesDifferenceDialog(
            self.__current_system, self.__previous_system
        ).get_ref()
        diff_dialog.run()
        diff_dialog.destroy()

    def on_expandConfigButton_clicked(self, *args):
        diff_dialog = ConfigDifferenceDialog(
            self.__current_system, self.__previous_system
        ).get_ref()
        diff_dialog.run()
        diff_dialog.destroy()

    def on_expandFilterButton_clicked(self, *args):
        diff_dialog = TrustFilterDifferenceDialog(
            self.__current_system, self.__previous_system
        ).get_ref()
        diff_dialog.run()
        diff_dialog.destroy()
