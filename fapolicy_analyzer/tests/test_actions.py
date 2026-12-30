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

import pytest

from fapolicy_analyzer.redux import Action
from fapolicy_analyzer.ui import actions as a
from fapolicy_analyzer.ui.types import LogType

TIMESTAMP = 1_700_000_000.123456


def checked_payload(action, kind):
    assert type(action) is Action
    assert action.type == kind
    return action.payload


@pytest.mark.parametrize("notification_type", list(a.NotificationType))
def test_add_notification(notification_type):
    action = a.add_notification("foo", notification_type)
    assert type(action) is Action
    assert action.type == a.ADD_NOTIFICATION
    assert type(action.payload) is a.Notification
    assert action.payload.id >= 0
    assert action.payload.text == "foo"
    assert action.payload.type is notification_type


def test_remove_notification():
    action = a.remove_notification(100)
    assert type(action) is Action
    assert action.type == a.REMOVE_NOTIFICATION
    assert type(action.payload) is a.Notification
    assert action.payload.id == 100
    assert action.payload.text == ""
    assert action.payload.type is None


@pytest.mark.parametrize(
    "factory, kind",
    [
        (a.clear_changesets, a.CLEAR_CHANGESETS),
        (a.request_ancillary_trust, a.REQUEST_ANCILLARY_TRUST),
        (a.request_system_trust, a.REQUEST_SYSTEM_TRUST),
        (a.deploy_system, a.DEPLOY_SYSTEM),
        (a.system_deployed, a.SYSTEM_DEPLOYED),
        (a.set_system_checkpoint, a.SET_SYSTEM_CHECKPOINT),
        (a.restore_system_checkpoint, a.RESTORE_SYSTEM_CHECKPOINT),
        (a.request_users, a.REQUEST_USERS),
        (a.request_groups, a.REQUEST_GROUPS),
        (a.request_rules, a.REQUEST_RULES),
        (a.request_rules_text, a.REQUEST_RULES_TEXT),
        (a.profiler_init, a.PROFILING_INIT_EVENT),
        (a.stop_profiling, a.PROFILING_KILL_REQUEST),
        (a.terminating_profiler, a.PROFILING_KILL_RESPONSE),
        (a.profiler_done, a.PROFILING_DONE_EVENT),
        (a.clear_profiler_state, a.PROFILER_CLEAR_STATE_CMD),
        (a.init_system, a.INIT_SYSTEM),
        (a.request_app_config, a.REQUEST_APP_CONFIG),
    ],
)
def test_no_payload(factory, kind):
    assert checked_payload(factory(), kind) is None


@pytest.mark.parametrize(
    "factory, kind",
    [
        (a.error_apply_changesets, a.ERROR_APPLY_CHANGESETS),
        (a.error_ancillary_trust, a.ERROR_ANCILLARY_TRUST),
        (a.error_system_trust, a.ERROR_SYSTEM_TRUST),
        (a.error_deploying_system, a.ERROR_DEPLOYING_SYSTEM),
        (a.error_events, a.ERROR_EVENTS),
        (a.error_users, a.ERROR_USERS),
        (a.error_groups, a.ERROR_GROUPS),
        (a.error_rules, a.ERROR_RULES),
        (a.error_rules_text, a.ERROR_RULES_TEXT),
        (a.system_initialization_error, a.ERROR_SYSTEM_INITIALIZATION),
        (a.error_app_config, a.ERROR_APP_CONFIG),
    ],
)
def test_error_payload(factory, kind):
    assert checked_payload(factory("foo"), kind) == "foo"


@pytest.mark.parametrize(
    "factory, kind",
    [
        (a.add_changesets, a.ADD_CHANGESETS),
        (a.system_checkpoint_set, a.SYSTEM_CHECKPOINT_SET),
        (a.system_received, a.SYSTEM_RECEIVED),
    ],
)
def test_object_payload(factory, kind):
    value = MagicMock()
    assert checked_payload(factory(value), kind) is value


def test_apply_changesets():
    change = MagicMock()
    assert checked_payload(a.apply_changesets(change), a.APPLY_CHANGESETS) == (change,)


@pytest.mark.parametrize(
    "factory, kind",
    [
        (a.received_events, a.RECEIVED_EVENTS),
        (a.received_users, a.RECEIVED_USERS),
        (a.received_groups, a.RECEIVED_GROUPS),
        (a.received_rules, a.RECEIVED_RULES),
    ],
)
def test_collection_payload(factory, kind):
    rows = [MagicMock()]
    assert checked_payload(factory(rows), kind) == rows


@pytest.mark.parametrize(
    "factory, kind, value",
    [
        (a.received_rules_text, a.RECEIVED_RULES_TEXT, "some awesome rules!"),
        (a.modify_rules_text, a.MODIFY_RULES_TEXT, "some modified rules!"),
        (a.received_app_config, a.RECEIVED_APP_CONFIG, {"initial_view": "foo"}),
        (a.profiler_exec, a.PROFILING_EXEC_EVENT, 999),
        (a.profiler_tick, a.PROFILING_TICK_EVENT, 999),
        (a.ancillary_trust_load_complete, a.ANCILLARY_TRUST_LOAD_COMPLETE, TIMESTAMP),
        (a.system_trust_load_complete, a.SYSTEM_TRUST_LOAD_COMPLETE, TIMESTAMP),
    ],
)
def test_value_payload(factory, kind, value):
    assert checked_payload(factory(value), kind) == value


@pytest.mark.parametrize(
    "factory, kind, value",
    [
        (a.start_profiling, a.START_PROFILING_REQUEST, {"cmd": "foo"}),
        (a.profiling_started, a.START_PROFILING_RESPONSE, "cmd"),
    ],
)
def test_profile_payload_identity(factory, kind, value):
    assert checked_payload(factory(value), kind) is value


@pytest.mark.parametrize(
    "factory, kind",
    [
        (a.ancillary_trust_load_started, a.ANCILLARY_TRUST_LOAD_STARTED),
        (a.system_trust_load_started, a.SYSTEM_TRUST_LOAD_STARTED),
    ],
)
def test_load_started(factory, kind):
    assert checked_payload(factory(1, TIMESTAMP), kind) == (1, TIMESTAMP)


@pytest.mark.parametrize(
    "factory, kind",
    [
        (a.received_ancillary_trust_update, a.RECEIVED_ANCILLARY_TRUST_UPDATE),
        (a.received_system_trust_update, a.RECEIVED_SYSTEM_TRUST_UPDATE),
    ],
)
def test_trust_update(factory, kind):
    rows = [MagicMock()]
    assert checked_payload(factory(rows, 1, TIMESTAMP), kind) == (rows, 1, TIMESTAMP)


@pytest.mark.parametrize(
    "args, expected",
    [
        pytest.param((LogType.audit,), (LogType.audit, None), id="audit"),
        pytest.param((LogType.syslog,), (LogType.syslog, None), id="syslog"),
        pytest.param((LogType.debug, "foo"), (LogType.debug, "foo"), id="debug"),
    ],
)
def test_request_events(args, expected):
    assert checked_payload(a.request_events(*args), a.REQUEST_EVENTS) == expected


def test_set_output():
    values = ("foo", "bar", "baz")
    assert checked_payload(a.set_profiler_output(*values), a.PROFILER_SET_OUTPUT_CMD) == values
