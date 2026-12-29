# Copyright Concurrent Technologies Corporation 2024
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

from typing import Callable

from gi.repository import GLib
from reactivex import operators as ops

from fapolicy_analyzer import start_stat_stream
from fapolicy_analyzer.redux import Action, ReduxFeatureModule, create_feature_module
from fapolicy_analyzer.ui.actions import (
    START_STATS_REQUEST,
    STATS_KILL_REQUEST,
    stats_initialization_error,
    stats_started,
    stats_termination_error,
    stats_update,
    terminating_stats,
)
from fapolicy_analyzer.ui.reducers import stats_reducer

STATS_FEATURE = "stats"
STATE_PATH = "/run/fapolicyd/fapolicyd.state"
METRICS_PATH = "/run/fapolicyd/fapolicyd.metrics"


def create_stats_feature(dispatch: Callable) -> ReduxFeatureModule:
    # Navigation creates the new page before disposing the previous one.
    # Share a single native watcher until the last page has closed.
    owners = set()
    handle = None
    generation = None

    def deliver(source, payload):
        if generation is source:
            rec, ts = payload
            dispatch(stats_update(rec.summary(), rec, ts))
        return GLib.SOURCE_REMOVE

    def close():
        nonlocal handle, generation
        owners.clear()
        old, handle = handle, None
        generation = None
        if old is not None:
            old.kill()

    def request(action: Action):
        nonlocal handle, generation
        if action.type == START_STATS_REQUEST:
            if handle is None:
                source = object()

                def receive(payload):
                    # Check the source on the GTK thread. A queued callback may
                    # run after the page is closed and another stream started.
                    GLib.idle_add(deliver, source, payload)

                try:
                    handle = start_stat_stream(STATE_PATH, receive, METRICS_PATH)
                except (OSError, RuntimeError) as error:
                    return stats_initialization_error(str(error))
                generation = source
            owners.add(action.payload)
            return stats_started(STATE_PATH)

        owners.discard(action.payload)
        if action.payload is not None and owners:
            return None
        try:
            close()
        except (OSError, RuntimeError) as error:
            return stats_termination_error(str(error))
        return terminating_stats()

    def epic(actions):
        return actions.pipe(
            ops.filter(lambda action: action.type in (START_STATS_REQUEST, STATS_KILL_REQUEST)),
            ops.map(request),
            ops.filter(lambda action: action is not None),
            ops.finally_action(close),
        )

    return create_feature_module(STATS_FEATURE, stats_reducer, epic=epic)
