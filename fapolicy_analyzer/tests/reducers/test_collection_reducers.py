# Copyright Concurrent Technologies Corporation 2021, 2022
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

import pytest

from fapolicy_analyzer.ui.reducers import event_reducer as events
from fapolicy_analyzer.ui.reducers import group_reducer as groups
from fapolicy_analyzer.ui.reducers import rule_reducer as rules
from fapolicy_analyzer.ui.reducers import user_reducer as users


def _case(state_type, field, handler):
    return pytest.param(state_type, field, handler, id=handler.__name__)


@pytest.mark.parametrize(
    "state_type, field, handler",
    [
        _case(events.EventState, "log", events.handle_request_events),
        _case(groups.GroupState, "groups", groups.handle_request_groups),
        _case(rules.RuleState, "rules", rules.handle_request_rules),
        _case(users.UserState, "users", users.handle_request_users),
    ],
)
def test_request(state_type, field, handler):
    state = state_type(error=None, loading=False, **{field: []})
    result = handler(state, MagicMock())
    assert isinstance(result, state_type)
    assert result == state_type(error=None, loading=True, **{field: []})


@pytest.mark.parametrize(
    "state_type, field, handler",
    [
        _case(events.EventState, "log", events.handle_received_events),
        _case(groups.GroupState, "groups", groups.handle_received_groups),
        _case(rules.RuleState, "rules", rules.handle_received_rules),
        _case(users.UserState, "users", users.handle_received_users),
    ],
)
def test_receive(state_type, field, handler):
    state = state_type(error=None, loading=False, **{field: []})
    result = handler(state, MagicMock(payload=["foo"]))
    assert isinstance(result, state_type)
    assert result == state_type(error=None, loading=False, **{field: ["foo"]})


@pytest.mark.parametrize(
    "state_type, field, handler",
    [
        _case(events.EventState, "log", events.handle_error_events),
        _case(groups.GroupState, "groups", groups.handle_error_groups),
        _case(rules.RuleState, "rules", rules.handle_error_rules),
        _case(users.UserState, "users", users.handle_error_users),
    ],
)
def test_error(state_type, field, handler):
    state = state_type(error=None, loading=False, **{field: []})
    result = handler(state, MagicMock(payload="foo"))
    assert isinstance(result, state_type)
    assert result == state_type(error="foo", loading=False, **{field: []})
