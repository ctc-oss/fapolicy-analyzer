# Copyright Concurrent Technologies Corporation 2022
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

from importlib import reload
from unittest.mock import MagicMock, call

import pytest
from callee import InstanceOf
from callee.attributes import Attrs

import fapolicy_analyzer.ui.store as store
from fapolicy_analyzer.redux import Action, ReduxFeatureModule, create_store
from fapolicy_analyzer.ui.actions import (
    ERROR_SYSTEM_INITIALIZATION,
    SYSTEM_CHECKPOINT_SET,
    SYSTEM_RECEIVED,
    ancillary_trust_load_started,
    apply_changesets,
    deploy_system,
    error_ancillary_trust,
    error_events,
    error_groups,
    error_rules,
    error_rules_text,
    error_system_trust,
    error_users,
    received_events,
    received_groups,
    received_rules,
    received_rules_text,
    received_users,
    request_ancillary_trust,
    request_events,
    request_groups,
    request_rules,
    request_rules_text,
    request_system_trust,
    request_users,
    restore_system_checkpoint,
    system_trust_load_started,
)
from fapolicy_analyzer.ui.changeset_wrapper import TrustChangeset
from fapolicy_analyzer.ui.features.system_feature import create_system_feature
from fapolicy_analyzer.ui.store import dispatch, init_store
from fapolicy_analyzer.ui.strings import SYSTEM_INITIALIZATION_ERROR
from fapolicy_analyzer.ui.types import LogType


@pytest.fixture
def mock_dispatch():
    return MagicMock()


@pytest.fixture(autouse=True)
def mock_idle_add(mocker):
    mock_glib = mocker.patch("fapolicy_analyzer.ui.features.system_feature.GLib")
    mock_glib.idle_add = lambda fn, *args: fn(*args)
    return mock_glib


@pytest.fixture(autouse=True)
def mock_threadpoolexecutor(mocker):
    return mocker.patch(
        "fapolicy_analyzer.ui.features.system_feature.ThreadPoolExecutor",
        return_value=MagicMock(submit=lambda x: x()),
    )


@pytest.fixture(autouse=True)
def reload_store():
    reload(store)


def test_creates_system_feature(mock_dispatch):
    assert isinstance(create_system_feature(mock_dispatch), ReduxFeatureModule)


def test_initializes_system(mock_dispatch, mocker):
    system = MagicMock()
    mock_system = mocker.patch(
        "fapolicy_analyzer.ui.features.system_feature.System",
        return_value=system,
    )
    store = create_store()
    store.add_feature_module(create_system_feature(mock_dispatch))
    mock_system.assert_called()
    mock_dispatch.assert_has_calls(
        [
            call(InstanceOf(Action) & Attrs(type=SYSTEM_RECEIVED, payload=system)),
            call(
                InstanceOf(Action) & Attrs(type=SYSTEM_CHECKPOINT_SET, payload=system)
            ),
        ]
    )


def test_uses_provided_system(mock_dispatch, mocker):
    mock_system = mocker.patch("fapolicy_analyzer.ui.features.system_feature.System")
    system = mock_system()
    mock_system.reset_mock()
    store = create_store()
    store.add_feature_module(create_system_feature(mock_dispatch, system))
    mock_system.assert_not_called()
    mock_dispatch.assert_has_calls(
        [
            call(InstanceOf(Action) & Attrs(type=SYSTEM_RECEIVED, payload=system)),
            call(
                InstanceOf(Action) & Attrs(type=SYSTEM_CHECKPOINT_SET, payload=system)
            ),
        ]
    )


def test_handles_system_initialization_error(mock_dispatch, mocker):
    mock_system = mocker.patch(
        "fapolicy_analyzer.ui.features.system_feature.System",
        side_effect=RuntimeError(),
    )
    store = create_store()
    store.add_feature_module(create_system_feature(mock_dispatch))
    mock_system.assert_called()
    mock_dispatch.assert_called_with(
        InstanceOf(Action)
        & Attrs(
            type=ERROR_SYSTEM_INITIALIZATION,
            payload=SYSTEM_INITIALIZATION_ERROR,
        )
    )


def test_apply_changset_epic(mocker):
    result_system = MagicMock()
    mock_add_action = mocker.patch(
        "fapolicy_analyzer.ui.features.system_feature.add_changesets",
        return_value=result_system,
    )
    mock_system = MagicMock()
    mock_apply = MagicMock()
    changeset = TrustChangeset()
    changeset.apply_to_system = mock_apply
    init_store(mock_system)
    dispatch(apply_changesets(changeset))
    mock_apply.assert_called_with(mock_system)
    mock_add_action.assert_called_with((changeset,))


@pytest.mark.parametrize("failure", [RuntimeError, OSError])
def test_failed_trust_read_discards_the_whole_draft_and_allows_retry(failure):
    original = MagicMock()
    first = MagicMock()
    failed = MagicMock()
    failed.apply_to_system.side_effect = failure("trust input disappeared")
    retry = MagicMock()
    init_store(original)
    dispatch(apply_changesets(first, failed))
    failed.apply_to_system.assert_called_once_with(first.apply_to_system.return_value)
    dispatch(apply_changesets(retry))
    retry.apply_to_system.assert_called_once_with(original)


def test_apply_changset_epic_error(mocker):
    mock_error_action = mocker.patch(
        "fapolicy_analyzer.ui.features.system_feature.error_apply_changesets"
    )
    mock_changeset = MagicMock(
        apply_to_system=MagicMock(side_effect=Exception("apply changeset error"))
    )
    mock_system = MagicMock()
    init_store(mock_system)
    dispatch(apply_changesets(mock_changeset))
    mock_error_action.assert_called_with("apply changeset error")


@pytest.mark.parametrize(
    "action_to_dispatch, payload, system_fn_to_mock, receive_action_to_mock",
    [
        (
            request_events,
            (LogType.debug, MagicMock()),
            "load_debuglog",
            received_events,
        ),
        (request_events, (LogType.syslog, None), "load_syslog", received_events),
        (request_events, (LogType.audit, None), "load_auditlog", received_events),
        (request_users, None, "users", received_users),
        (request_groups, None, "groups", received_groups),
        (request_rules, None, "rules", received_rules),
        (request_rules_text, None, "rules_text", received_rules_text),
    ],
)
def test_request_epic(
    action_to_dispatch, payload, system_fn_to_mock, receive_action_to_mock, mocker
):
    mock_return_value = MagicMock()
    mock_system_fn = MagicMock(return_value=mock_return_value)
    mock_system = MagicMock(**{system_fn_to_mock: mock_system_fn})
    mock_received_action = mocker.patch(
        f"fapolicy_analyzer.ui.features.system_feature.{receive_action_to_mock.__name__}"
    )

    init_store(mock_system)
    dispatch(action_to_dispatch(*(payload or [])))

    mock_system_fn.assert_called()
    mock_received_action.assert_called_with(mock_return_value)


@pytest.mark.parametrize(
    "action_to_dispatch, payload, system_fn_to_mock, error_action_to_mock",
    [
        (request_events, (LogType.debug, MagicMock()), "load_debuglog", error_events),
        (request_events, (LogType.audit, MagicMock()), "load_auditlog", error_events),
        (request_events, (LogType.syslog, None), "load_syslog", error_events),
        (request_users, None, "users", error_users),
        (request_groups, None, "groups", error_groups),
        (request_rules, None, "rules", error_rules),
        (request_rules_text, None, "rules_text", error_rules_text),
    ],
)
def test_request_epic_error(
    action_to_dispatch, payload, system_fn_to_mock, error_action_to_mock, mocker
):
    mock_system = MagicMock(
        **{
            system_fn_to_mock: MagicMock(
                side_effect=Exception(f"{system_fn_to_mock} error")
            )
        }
    )
    mock_error_action = mocker.patch(
        f"fapolicy_analyzer.ui.features.system_feature.{error_action_to_mock.__name__}"
    )
    init_store(mock_system)
    dispatch(action_to_dispatch(*(payload or [])))
    mock_error_action.assert_called_with(f"{system_fn_to_mock} error")


@pytest.mark.parametrize(
    "action_to_dispatch, payload, system_fn_to_mock, receive_action_to_mock",
    [
        (
            request_ancillary_trust,
            None,
            "check_ancillary_trust",
            ancillary_trust_load_started,
        ),
        (request_system_trust, None, "check_system_trust", system_trust_load_started),
    ],
)
def test_request_trust(
    action_to_dispatch, payload, system_fn_to_mock, receive_action_to_mock, mocker
):
    mock_return_value = MagicMock()
    mock_system_fn = mocker.patch(
        f"fapolicy_analyzer.ui.features.system_feature.{system_fn_to_mock}",
        return_value=mock_return_value,
    )
    mock_received_action = mocker.patch(
        f"fapolicy_analyzer.ui.features.system_feature.{receive_action_to_mock.__name__}"
    )
    mocker.patch(
        "fapolicy_analyzer.ui.features.system_feature.time.time", return_value=1
    )

    mock_system = MagicMock()
    init_store(mock_system)
    dispatch(action_to_dispatch(*(payload or [])))

    mock_system_fn.assert_called()
    mock_received_action.assert_called_with(mock_return_value, 1)


@pytest.mark.parametrize(
    "action_to_dispatch, payload, system_fn_to_mock, error_action_to_mock",
    [
        (request_ancillary_trust, None, "check_ancillary_trust", error_ancillary_trust),
        (request_system_trust, None, "check_system_trust", error_system_trust),
    ],
)
def test_request_trust_error(
    action_to_dispatch, payload, system_fn_to_mock, error_action_to_mock, mocker
):
    mocker.patch(
        f"fapolicy_analyzer.ui.features.system_feature.{system_fn_to_mock}",
        side_effect=Exception(f"{system_fn_to_mock} error"),
    )
    mock_error_action = mocker.patch(
        f"fapolicy_analyzer.ui.features.system_feature.{error_action_to_mock.__name__}"
    )
    mock_system = MagicMock()
    init_store(mock_system)
    dispatch(action_to_dispatch(*(payload or [])))
    mock_error_action.assert_called_with(f"{system_fn_to_mock} error")


@pytest.mark.parametrize(
    "request_trust, checker",
    [
        (request_system_trust, "check_system_trust"),
        (request_ancillary_trust, "check_ancillary_trust"),
    ],
)
@pytest.mark.parametrize("view_refreshes", [True, False])
def test_late_trust_callbacks_cannot_update_or_finish_a_new_draft(
    request_trust, checker, view_refreshes, mocker, mock_idle_add, mock_dispatch
):
    check = mocker.patch(
        f"fapolicy_analyzer.ui.features.system_feature.{checker}", return_value=1
    )
    original = MagicMock()
    change = MagicMock()
    draft = change.apply_to_system.return_value
    redux = create_store()
    redux.add_feature_module(create_system_feature(mock_dispatch, original))
    queued = []
    mock_idle_add.idle_add = lambda fn, *args: queued.append((fn, args))

    def drain():
        while queued:
            fn, args = queued.pop(0)
            fn(*args)

    redux.dispatch(request_trust())
    target, old_update, old_done = check.call_args.args
    assert target is original
    old_update(["queued"], 1)
    redux.dispatch(apply_changesets(change))
    mock_dispatch.reset_mock()
    if view_refreshes:
        redux.dispatch(request_trust())
    else:
        # An open view that didn't issue a fresh request still needs its rows.
        drain()
        mock_dispatch.assert_called_once_with(request_trust())
        redux.dispatch(mock_dispatch.call_args.args[0])
    target, update, done = check.call_args.args
    assert target is draft
    mock_dispatch.reset_mock()
    old_update(["late"], 1)
    old_done()
    drain()
    original.merge.assert_not_called()
    draft.merge.assert_not_called()
    mock_dispatch.assert_not_called()

    # The replacement check is still pending until its own completion.
    redux.dispatch(request_trust())
    assert check.call_count == 2
    update(["current"], 1)
    done()
    drain()
    draft.merge.assert_called_once_with(["current"])
    assert mock_dispatch.call_count == 2
    redux.dispatch(request_trust())
    assert check.call_count == 3


def test_request_events_epic_bad_request(mocker):
    mock_received_action = mocker.patch(
        "fapolicy_analyzer.ui.features.system_feature.received_events"
    )

    init_store(MagicMock())
    dispatch(request_events("foo", None))

    mock_received_action.assert_called_with([])


@pytest.fixture
def snapshot(mocker):
    return mocker.patch("fapolicy_analyzer.ui.features.system_feature.fapd_dbase_snapshot", return_value=True)


def test_empty_deployment_plan_skips_predeploy_archive_and_deploy(snapshot):
    system = MagicMock()
    system.deployment_plan.return_value = []
    init_store(system)
    dispatch(deploy_system())
    snapshot.assert_not_called()
    system.deploy.assert_not_called()


def test_invalid_deployment_plan_skips_predeploy_archive_and_deploy(mocker, snapshot):
    error = mocker.patch("fapolicy_analyzer.ui.features.system_feature.error_deploying_system")
    system = MagicMock()
    system.deployment_plan.side_effect = RuntimeError("Invalid configuration")
    init_store(system)
    dispatch(deploy_system())
    error.assert_called_once_with("Invalid configuration")
    snapshot.assert_not_called()
    system.deploy.assert_not_called()


def test_deploy_system_epic(mocker, snapshot):
    mock_system = MagicMock()
    mock_system.deployment_plan.return_value = ["configuration"]
    mock_received_action = mocker.patch(
        "fapolicy_analyzer.ui.features.system_feature.system_deployed"
    )
    init_store(mock_system)
    dispatch(deploy_system())
    snapshot.assert_called_once_with()
    mock_system.deploy.assert_called_once_with()
    mock_received_action.assert_called_with()


def test_deploy_system_epic_error(mocker, snapshot):
    mock_system = MagicMock(
        deploy=MagicMock(side_effect=Exception("deploy system error"))
    )
    mock_system.deployment_plan.return_value = ["configuration"]
    mock_error_action = mocker.patch(
        "fapolicy_analyzer.ui.features.system_feature.error_deploying_system"
    )
    init_store(mock_system)
    dispatch(deploy_system())
    snapshot.assert_called_once_with()
    mock_error_action.assert_called_with("deploy system error")


def test_failed_rollback_keeps_current_system_and_allows_retry(mocker):
    checkpoint = MagicMock()
    staged = MagicMock()
    changeset = MagicMock()
    changeset.apply_to_system.return_value = staged
    rollback = mocker.patch(
        "fapolicy_analyzer.ui.features.system_feature.rollback_fapolicyd",
        side_effect=[RuntimeError("conflict at /path"), None],
    )
    init_store(checkpoint)
    dispatch(apply_changesets(changeset))
    states = []
    subscription = store.get_system_feature().subscribe(lambda value: states.append(value["system"]))
    try:
        dispatch(restore_system_checkpoint())
        assert states[-1].system is staged
        assert states[-1].error == "conflict at /path"
        # The backing system used by subsequent changes must also remain staged.
        changeset.apply_to_system.reset_mock()
        dispatch(apply_changesets(changeset))
        changeset.apply_to_system.assert_called_once_with(staged)
        dispatch(restore_system_checkpoint())
        assert states[-1].system is checkpoint
        assert states[-1].error is None
        assert rollback.call_args_list == [call(checkpoint), call(checkpoint)]
    finally:
        subscription.dispose()


@pytest.mark.parametrize("replay_fails", [False, True])
def test_rollback_preserves_pending_edits_during_replay(mocker, replay_fails):
    checkpoint, staged, replayed = MagicMock(), MagicMock(), MagicMock()
    change = MagicMock()
    change.apply_to_system.side_effect = [staged, RuntimeError("trust file gone") if replay_fails else replayed]
    rollback = mocker.patch("fapolicy_analyzer.ui.features.system_feature.rollback_fapolicyd")
    init_store(checkpoint)
    dispatch(apply_changesets(change))
    states = []
    subscription = store.get_system_feature().subscribe(states.append)
    try:
        dispatch(restore_system_checkpoint(change))
        rollback.assert_called_once_with(checkpoint)
        assert change.apply_to_system.call_args_list == [call(checkpoint), call(checkpoint)]
        assert all(state["changesets"].changesets == [change] for state in states)
        system = states[-1]["system"]
        if replay_fails:
            assert system.system is staged
            assert "files were restored" in system.error
            assert "trust file gone" in system.error
        else:
            assert system.system is replayed
            assert system.error is None
    finally:
        subscription.dispose()


def test_deploy_system_epic_snapshot_error(mocker, snapshot):
    snapshot.return_value = False
    mock_logger = mocker.patch("fapolicy_analyzer.ui.features.system_feature.logging")
    mock_system = MagicMock()
    mock_system.deployment_plan.return_value = ["configuration"]
    init_store(mock_system)
    dispatch(deploy_system())
    mock_system.deploy.assert_called_once_with()
    mock_logger.warning.assert_called_with(
        "Fapolicyd pre-deploy backup failed, continuing with deployment."
    )
