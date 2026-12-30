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

import logging
import time
from concurrent.futures import ThreadPoolExecutor
from functools import partial
from locale import gettext as _
from typing import Callable, Dict, Sequence

import gi
from reactivex import of
from reactivex import operators as ops
from reactivex.operators import catch, filter, map

from fapolicy_analyzer import (
    System,
    Trust,
    check_ancillary_trust,
    check_system_trust,
    rollback_fapolicyd,
)
from fapolicy_analyzer.redux import (
    Action,
    ReduxFeatureModule,
    combine_epics,
    create_feature_module,
    of_init_feature,
    of_type,
)
from fapolicy_analyzer.ui.deployment_task import deployment_task
from fapolicy_analyzer.ui.actions import (
    APPLY_CHANGESETS,
    DEPLOY_SYSTEM,
    REQUEST_ANCILLARY_TRUST,
    REQUEST_CONFIG_TEXT,
    REQUEST_EVENTS,
    REQUEST_GROUPS,
    REQUEST_RULES,
    REQUEST_RULES_TEXT,
    REQUEST_SYSTEM_TRUST,
    REQUEST_USERS,
    RESTORE_SYSTEM_CHECKPOINT,
    SET_SYSTEM_CHECKPOINT,
    NotificationType,
    add_changesets,
    add_notification,
    ancillary_trust_load_complete,
    ancillary_trust_load_started,
    error_ancillary_trust,
    error_apply_changesets,
    error_config_text,
    error_deploying_system,
    error_events,
    error_groups,
    error_rules,
    error_rules_text,
    error_system_trust,
    error_users,
    init_system,
    received_ancillary_trust_update,
    received_config_text,
    received_events,
    received_groups,
    received_rules,
    received_rules_text,
    received_system_trust_update,
    received_users,
    request_ancillary_trust,
    request_system_trust,
    system_checkpoint_set,
    system_deployed,
    system_initialization_error,
    system_received,
    system_trust_load_complete,
    system_trust_load_started,
    error_trust_filter_text,
    REQUEST_TRUST_FILTER_TEXT,
    received_trust_filter_text,
)
from fapolicy_analyzer.ui.reducers import system_reducer
from fapolicy_analyzer.ui.strings import REAPPLY_CHANGESETS_ERROR_MSG, SYSTEM_INITIALIZATION_ERROR
from fapolicy_analyzer.ui.types import LogType
from fapolicy_analyzer.util.fapd_dbase import fapd_dbase_snapshot

gi.require_version("Gtk", "3.0")
from gi.repository import GLib  # isort: skip

SYSTEM_FEATURE = "system"
_system: System
_checkpoint: System


def create_system_feature(
    dispatch: Callable, system: System = None
) -> ReduxFeatureModule:
    """
    Creates a Redux feature of type System

    Keyword arguments:
    dispatch -- the Redux Store dispatch method, used for dispatching actions
    system -- the fapolicy_analyzer.System object, defaults to None. If not provided,
              a new System object will be initialized.  Used for testing purposes only.
    """

    trust_checks: Dict[str, object] = {}

    def _init_system() -> Action:
        def execute_system():
            try:
                system = System()
                GLib.idle_add(finish, system)
            except RuntimeError:
                logging.exception(SYSTEM_INITIALIZATION_ERROR)
                GLib.idle_add(finish, None)

        def finish(system: System):
            global _system, _checkpoint
            logging.debug(f"system_feature::finish::system = {type(system)}")
            _system = system
            _checkpoint = _system

            if executor:
                executor.shutdown()

            if system:
                dispatch(system_received(system))
                dispatch(system_checkpoint_set(_checkpoint))
            else:
                dispatch(system_initialization_error(SYSTEM_INITIALIZATION_ERROR))

        if system:
            executor = None
            finish(system)
        else:
            executor = ThreadPoolExecutor(max_workers=1)
            executor.submit(execute_system)
        return init_system()

    def _resume_check(kind):
        # An open view may already have requested the replacement check.
        if kind not in trust_checks:
            dispatch(
                request_system_trust()
                if kind == REQUEST_SYSTEM_TRUST
                else request_ancillary_trust()
            )

    def _set_system(system: System, *, refresh_trust=False):
        global _system
        if system is _system:
            return
        # Invalidate queued responses before scheduling fresh checks for views
        # still waiting. A rollback can restore the very same draft object.
        # Analysis uses these lists even after the Trust Admin page closes.
        # Recheck a new publication even if both previous checks finished.
        checks = (REQUEST_SYSTEM_TRUST, REQUEST_ANCILLARY_TRUST) if refresh_trust else tuple(trust_checks)
        trust_checks.clear()
        _system = system
        for kind in checks:
            GLib.idle_add(_resume_check, kind)

    def _draft(base: System, changesets) -> System:
        for change in changesets:
            base = change.apply_to_system(base)
        return base

    def _apply_changesets(action: Action) -> Action:
        try:
            candidate = _draft(_system, action.payload)
        except Exception as error:
            return error_apply_changesets(str(error))

        _set_system(candidate)
        dispatch(system_received(candidate))
        return add_changesets(action.payload)

    def _check_trust(action, check, started, received, complete) -> Action:
        kind = action.type
        if kind in trust_checks:
            return action

        target = _system
        token = object()
        trust_checks[kind] = token
        timestamp = time.time()

        # Check ownership on the GTK thread, including for callbacks already
        # queued when the user switched drafts or restored a checkpoint.
        def update(updates: Sequence[Trust], count: int):
            if trust_checks.get(kind) is token:
                target.merge(updates)
                dispatch(received(updates, count, timestamp))

        def done():
            if trust_checks.get(kind) is token:
                del trust_checks[kind]
                dispatch(complete(timestamp))

        try:
            total = check(
                target, partial(GLib.idle_add, update), partial(GLib.idle_add, done)
            )
        except Exception:
            del trust_checks[kind]
            raise
        return started(total, timestamp)

    def _get_ancillary_trust(action: Action) -> Action:
        return _check_trust(
            action,
            check_ancillary_trust,
            ancillary_trust_load_started,
            received_ancillary_trust_update,
            ancillary_trust_load_complete,
        )

    def _get_system_trust(action: Action) -> Action:
        return _check_trust(
            action,
            check_system_trust,
            system_trust_load_started,
            received_system_trust_update,
            system_trust_load_complete,
        )

    def _deployment_result(operation: Callable[[Action], Action], action: Action) -> Action:
        # Catch each request separately so an error does not close the action stream.
        try:
            return operation(action)
        except Exception as error:
            logging.getLogger(__name__).exception("Request %s failed", action.type)
            return error_deploying_system(str(error))

    def _publish(system: System) -> None:
        if not system.deployment_plan():
            return
        if not fapd_dbase_snapshot():
            logging.warning(
                "Fapolicyd pre-deploy backup failed, continuing with deployment."
            )
        system.deploy()

    def _deploy_system(_: Action) -> Action:
        deployment_task(partial(_publish, _system))
        return system_deployed()

    def _refresh_trust(target: System, previous: System) -> System:
        # A publication read failure cannot undo a successful file operation.
        try:
            refreshed, confirmed = deployment_task(
                partial(target.refreshed_trust, previous)
            )
        except RuntimeError as error:
            refreshed = target
            warning = _(
                "Could not refresh System Trust. Showing the previous snapshot. {error}"
            ).format(error=error)
        else:
            if confirmed:
                return refreshed
            warning = _(
                "The published database does not yet confirm the file changes. "
                "System Trust shows the last available publication."
            )
        logging.warning("%s", warning)
        dispatch(add_notification(warning, NotificationType.WARN))
        return refreshed

    def _set_checkpoint(action: Action) -> Action:
        global _checkpoint
        _set_system(_refresh_trust(_system, _checkpoint), refresh_trust=True)
        _checkpoint = _system
        dispatch(system_received(_system))
        return system_checkpoint_set(_checkpoint)

    def _restore_checkpoint(action: Action) -> Action:
        global _checkpoint
        deployment_task(partial(rollback_fapolicyd, _checkpoint))
        restored = _refresh_trust(_checkpoint, _system)
        # A pending trust edit can fail to read a file after rollback. Keep the
        # old draft and its edit queue intact until all changes replay.
        try:
            candidate = _draft(restored, action.payload or ())
        except Exception as error:
            return error_deploying_system(REAPPLY_CHANGESETS_ERROR_MSG.format(error=error))
        _set_system(candidate, refresh_trust=True)
        _checkpoint = restored
        dispatch(system_checkpoint_set(restored))
        return system_received(_system)

    def _get_events(action: Action) -> Action:
        log_type, file = action.payload
        if log_type == LogType.debug:
            events = _system.load_debuglog(file)
        elif log_type == LogType.audit:
            events = _system.load_auditlog()
        elif log_type == LogType.syslog:
            events = _system.load_syslog()
        else:
            events = []
        return received_events(events)

    def _get_users(_: Action) -> Action:
        users = _system.users()
        return received_users(users)

    def _get_groups(_: Action) -> Action:
        groups = _system.groups()
        return received_groups(groups)

    def _get_rules(_: Action) -> Action:
        rules = _system.rules()
        return received_rules(rules)

    def _get_rules_text(_: Action) -> Action:
        text = _system.rules_text()
        return received_rules_text(text)

    def _get_config_text(_: Action) -> Action:
        text = _system.config_text()
        return received_config_text(text)

    def _get_trust_filter_text(_: Action) -> Action:
        text = _system.trust_filter_text()
        return received_trust_filter_text(text)

    def request_init_epic(actions):
        return actions.pipe(
            of_init_feature(SYSTEM_FEATURE),
            ops.map(lambda _: _init_system()),
            catch(lambda ex, source: print("==============")),
        )

    def request_apply_changesets_epic(actions):
        return actions.pipe(
            of_type(APPLY_CHANGESETS),
            map(_apply_changesets),
        )

    def request_ancillary_trust_epic(actions):
        return actions.pipe(
            of_type(REQUEST_ANCILLARY_TRUST),
            map(_get_ancillary_trust),
            filter(lambda a: a.type != REQUEST_ANCILLARY_TRUST),
            catch(lambda ex, source: of(error_ancillary_trust(str(ex)))),
        )

    def request_system_trust_epic(actions):
        return actions.pipe(
            of_type(REQUEST_SYSTEM_TRUST),
            map(_get_system_trust),
            filter(lambda a: a.type != REQUEST_SYSTEM_TRUST),
            catch(lambda ex, source: of(error_system_trust(str(ex)))),
        )

    def request_deploy_system_epic(actions):
        return actions.pipe(
            of_type(DEPLOY_SYSTEM),
            map(partial(_deployment_result, _deploy_system)),
        )

    def request_set_system_checkpoint_epic(actions):
        return actions.pipe(
            of_type(SET_SYSTEM_CHECKPOINT), map(_set_checkpoint)
        )

    def request_restore_system_checkpoint_epic(actions):
        return actions.pipe(
            of_type(RESTORE_SYSTEM_CHECKPOINT),
            map(partial(_deployment_result, _restore_checkpoint)),
        )

    def request_events_epic(actions):
        return actions.pipe(
            of_type(REQUEST_EVENTS),
            map(_get_events),
            catch(lambda ex, source: of(error_events(str(ex)))),
        )

    def request_users_epic(actions):
        return actions.pipe(
            of_type(REQUEST_USERS),
            map(_get_users),
            catch(lambda ex, source: of(error_users(str(ex)))),
        )

    def request_groups_epic(actions):
        return actions.pipe(
            of_type(REQUEST_GROUPS),
            map(_get_groups),
            catch(lambda ex, source: of(error_groups(str(ex)))),
        )

    def request_rules_epic(actions):
        return actions.pipe(
            of_type(REQUEST_RULES),
            map(_get_rules),
            catch(lambda ex, source: of(error_rules(str(ex)))),
        )

    def request_rules_text_epic(actions):
        return actions.pipe(
            of_type(REQUEST_RULES_TEXT),
            map(_get_rules_text),
            catch(lambda ex, source: of(error_rules_text(str(ex)))),
        )

    def request_config_text_epic(actions):
        return actions.pipe(
            of_type(REQUEST_CONFIG_TEXT),
            map(_get_config_text),
            catch(lambda ex, source: of(error_config_text(str(ex)))),
        )

    def request_trust_filter_text_epic(actions):
        return actions.pipe(
            of_type(REQUEST_TRUST_FILTER_TEXT),
            map(_get_trust_filter_text),
            catch(lambda ex, source: of(error_trust_filter_text(str(ex)))),
        )

    system_epic = combine_epics(
        request_init_epic,
        request_apply_changesets_epic,
        request_deploy_system_epic,
        request_ancillary_trust_epic,
        request_config_text_epic,
        request_trust_filter_text_epic,
        request_events_epic,
        request_groups_epic,
        request_rules_epic,
        request_rules_text_epic,
        request_system_trust_epic,
        request_users_epic,
        request_restore_system_checkpoint_epic,
        request_set_system_checkpoint_epic,
    )

    return create_feature_module(SYSTEM_FEATURE, system_reducer, epic=system_epic)
