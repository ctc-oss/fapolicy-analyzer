# Copyright Concurrent Technologies Corporation 2023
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
from fapolicy_analyzer.ui.confirm_deployment_dialog import ConfirmDeploymentDialog
from fapolicy_analyzer.ui.rules.rules_difference_dialog import RulesDifferenceDialog
from unittest.mock import MagicMock

gi.require_version("GtkSource", "3.0")
from gi.repository import Gtk  # isort: skip


def preview(mocker, diff, parent=None):
    mocker.patch(
        "fapolicy_analyzer.ui.rules.rules_difference_dialog.rules_difference",
        return_value=diff,
    )
    return RulesDifferenceDialog(MagicMock(), MagicMock(), parent=parent)


def rows(pane):
    return [row[0] for row in pane.treeView.get_model()]


def test_empty_preview(mocker):
    parent = Gtk.Window()
    widget = preview(mocker, "", parent)
    assert widget.get_ref().get_transient_for() == parent
    assert rows(widget.prev_list) == rows(widget.new_list) == []


def test_move_keeps_first_match_order_in_both_panes_and_search(mocker):
    allow = "allow perm=open all : path=/etc/hosts"
    deny = "deny perm=open all : path=/etc/hosts"
    widget = preview(mocker, f" [2-site.rules]\n-{allow}\n {deny}\n+{allow}\n [10-end.rules]\n")
    for pane, rules in (
        (widget.prev_list, ["-" + allow, " " + deny]),
        (widget.new_list, [" " + deny, "+" + allow]),
    ):
        expected = [" [2-site.rules]", *rules, " [10-end.rules]"]
        assert rows(pane) == expected
        pane.search.set_text("/etc/hosts")
        pane.search.emit("activate")
        assert rows(pane) == rules
        pane.search.set_text("")
        pane.search.emit("activate")
        assert rows(pane) == expected


def test_repeated_rules_long_paths_and_missing_newline(mocker):
    glob = "allow perm=open all : path=glob:/home/*/bin/a+b-tool"
    path = 'allow perm=open all : path="/opt/' + "long path/" * 12 + 'a-b+c"'
    diff = f" {glob}\n-{glob}\n-{path}\n+{path}\n\\ No newline at end of file\n"
    widget = preview(mocker, diff)
    assert rows(widget.prev_list) == [" " + glob, "-" + glob, "-" + path]
    assert rows(widget.new_list) == [" " + glob, "+" + path + "\n\\ No newline at end of file"]
    for pane in (widget.prev_list, widget.new_list):
        scroll = pane.treeView.get_parent()
        assert isinstance(scroll, Gtk.ScrolledWindow)
        assert scroll.get_policy()[0] == Gtk.PolicyType.AUTOMATIC
        assert not scroll.get_overlay_scrolling()
        assert not pane.treeCount.get_parent().get_visible()
        assert scroll.get_parent().get_ancestor(Gtk.ScrolledWindow) is None

    confirm = ConfirmDeploymentDialog([], MagicMock(), MagicMock(), plan=["rules"])
    summary = confirm.get_object("changesTreeView").get_model()
    assert [row[1] for row in summary] == ["1 addition and 2 removals made"]
