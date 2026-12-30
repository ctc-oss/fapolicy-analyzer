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

from unittest.mock import MagicMock

from fapolicy_analyzer.ui.actions import (
    CONFIG_CHECK,
    RULES_CHECK,
    Notification,
    NotificationType,
    add_changesets,
    add_notification,
    clear_changesets,
    system_deployed,
)
from fapolicy_analyzer.ui.changeset_wrapper import ConfigChangeset, RuleChangeset
from fapolicy_analyzer.ui.reducers.notification_reducer import (
    handle_remove_notification,
    notification_reducer,
)


def test_native_checks_follow_the_saved_draft():
    other = add_notification("unrelated", NotificationType.ERROR)
    rules = add_notification("bad rule", NotificationType.ERROR, RULES_CHECK)
    config = add_notification("unknown user", NotificationType.ERROR, CONFIG_CHECK)
    state = []
    for notice in (other, rules, config, config):
        state = notification_reducer(state, notice)
    assert list(state) == [other.payload, rules.payload, config.payload]
    for done in (clear_changesets(), system_deployed()):
        assert notification_reducer(state, done) == [other.payload]
    state = notification_reducer(state, add_changesets([ConfigChangeset()]))
    assert state == [other.payload, rules.payload]
    assert notification_reducer(state, add_changesets([RuleChangeset()])) == [other.payload]


def test_handle_remove_notification():
    state = [
        Notification(id=99, text=None, type=NotificationType.ERROR, category=None),
        Notification(id=100, text=None, type=NotificationType.ERROR, category=None),
    ]
    result = handle_remove_notification(
        state,
        MagicMock(payload=Notification(id=99, text=None, type=None, category=None)),
    )
    assert result == state[1:]
