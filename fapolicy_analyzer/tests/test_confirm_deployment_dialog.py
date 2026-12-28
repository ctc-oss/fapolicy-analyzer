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

import gi
from fapolicy_analyzer.ui.changeset_wrapper import (
    TrustChangeset,
    RuleChangeset,
    ConfigChangeset,
    TrustFilterChangeset,
)
from fapolicy_analyzer.ui.confirm_deployment_dialog import ConfirmDeploymentDialog
from fapolicy_analyzer.ui.config.config_difference_dialog import ConfigDifferenceDialog
from fapolicy_analyzer.ui.strings import (
    CHANGESET_ACTION_ADD_TRUST,
    CHANGESET_ACTION_DEL_TRUST,
    CHANGESET_ACTION_RULES,
    CHANGESET_ACTION_CONFIG,
    CHANGESET_ACTION_FILTER,
)
from unittest.mock import MagicMock
from helpers import delayed_gui_action

gi.require_version("GtkSource", "3.0")
from gi.repository import Gtk  # isort: skip


def test_creates_widget():
    widget = ConfirmDeploymentDialog([], None, None, parent=Gtk.Window())
    assert type(widget) is ConfirmDeploymentDialog


def test_adds_dialog_to_parent():
    parent = Gtk.Window()
    widget = ConfirmDeploymentDialog([], None, None, parent=parent, plan=[]).get_ref()
    assert widget.get_transient_for() == parent


def test_dialog_actions_responses(mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.ancillary_trust_file_list.epoch_to_string",
        return_value="10-01-2020",
    )

    dialog = ConfirmDeploymentDialog([], None, None, parent=Gtk.Window(), plan=[]).get_ref()
    for expected in [Gtk.ResponseType.YES, Gtk.ResponseType.NO]:
        button = dialog.get_widget_for_response(expected)
        delayed_gui_action(button.clicked, delay=1)
        response = dialog.run()
        assert response == expected


def test_load_path_action_list():
    changeset = TrustChangeset()
    changeset.add("/tmp/add.txt")
    changeset.delete("/tmp/del.txt")
    widget = ConfirmDeploymentDialog([changeset], None, None, Gtk.Window(), plan=["trust"])
    view = widget.get_object("changesTreeView")
    rows = [x for x in view.get_model()]
    assert (CHANGESET_ACTION_ADD_TRUST, "/tmp/add.txt") in [(r[0], r[1]) for r in rows]
    assert (CHANGESET_ACTION_DEL_TRUST, "/tmp/del.txt") in [(r[0], r[1]) for r in rows]


def test_load_rules(mocker):
    changeset = RuleChangeset()
    changeset.parse("allow perm=any all : all")
    mocker.patch(
        "fapolicy_analyzer.ui.rules.rules_difference_dialog.rules_difference",
        return_value="+allow perm=any all : all\n-deny perm=any all : all",
    )
    config_changeset = ConfigChangeset()
    config_changeset.parse("permissive = 0")
    mocker.patch(
        "fapolicy_analyzer.ui.config.config_difference_dialog.config_difference",
        return_value="+permissive = 0\n-nice_val = 14",
    )
    filter_changeset = TrustFilterChangeset()
    filter_changeset.parse("+ /")
    mocker.patch(
        "fapolicy_analyzer.ui.config.trust_filter_difference_dialog.trust_filter_difference",
        return_value="++ /",
    )
    widget = ConfirmDeploymentDialog(
        [changeset, config_changeset, filter_changeset],
        MagicMock(),
        MagicMock(),
        Gtk.Window(),
        plan=["configuration", "rules", "filter"],
    )
    view = widget.get_object("changesTreeView")
    rows = [x for x in view.get_model()]
    assert (CHANGESET_ACTION_RULES, "1 addition and 1 removal made") in [
        (r[0], r[1]) for r in rows
    ]
    assert (CHANGESET_ACTION_CONFIG, "1 addition and 1 removal made") in [
        (r[0], r[1]) for r in rows
    ]
    assert (CHANGESET_ACTION_FILTER, "1 addition made") in [(r[0], r[1]) for r in rows]


def test_preview_uses_planned_resources_only(mocker):
    changeset = TrustChangeset()
    changeset.add("/tmp/reverted.txt")
    rules = mocker.patch("fapolicy_analyzer.ui.confirm_deployment_dialog.filter_rule_diff")
    config = mocker.patch("fapolicy_analyzer.ui.confirm_deployment_dialog.filter_config_diff")
    mocker.patch(
        "fapolicy_analyzer.ui.confirm_deployment_dialog.filter_trust_filter_diff", return_value=[]
    )
    system = MagicMock()
    system.deployment_plan.return_value = ["filter"]
    widget = ConfirmDeploymentDialog([changeset], system, MagicMock())
    system.deployment_plan.assert_called_once_with()
    rows = widget.get_object("changesTreeView").get_model()
    assert [row[0] for row in rows] == [CHANGESET_ACTION_FILTER]
    assert widget.get_object("expandFilterButton").get_visible()
    assert not widget.get_object("expandRuleButton").get_visible()
    assert not widget.get_object("expandConfigButton").get_visible()
    config.assert_not_called()
    rules.assert_not_called()


def test_config_diff_shows_repeated_lines_and_missing_newline(mocker):
    previous = MagicMock()
    current = MagicMock()
    previous.config_text.return_value = "# a-b\n\n\nuid = root\n"
    current.config_text.return_value = "# a-b\n# a-b\n\nuid = root"
    mocker.patch(
        "fapolicy_analyzer.ui.config.config_difference_dialog.config_difference",
        return_value=" # a-b\n+# a-b\n \n-\n-uid = root\n+uid = root\n\\ No newline at end of file\n",
    )
    dialog = ConfigDifferenceDialog(current, previous)
    assert sorted(row[0] for row in dialog.prev_list.treeView.get_model()) == ["-", "-uid = root"]
    assert sorted(row[0] for row in dialog.new_list.treeView.get_model()) == [
        "+# a-b",
        "+uid = root\n\\ No newline at end of file",
    ]
