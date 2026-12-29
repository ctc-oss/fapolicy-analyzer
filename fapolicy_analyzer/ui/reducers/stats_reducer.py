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

from typing import NamedTuple, Optional

from fapolicy_analyzer import Rec, RecTs
from fapolicy_analyzer.redux import Reducer, handle_actions
from fapolicy_analyzer.ui.actions import (
    ERROR_STATS_INIT,
    ERROR_STATS_TERM,
    START_STATS_RESPONSE,
    STATS_KILL_RESPONSE,
    STATS_UPDATE,
)


class StatsStreamState(NamedTuple):
    summary: Optional[str] = None
    running: bool = False
    rec: Optional[Rec] = None
    ts: Optional[RecTs] = None


def started(state, action):
    return state if state.running else StatsStreamState(running=True)


def failed(state, action):
    return StatsStreamState(summary=action.payload)


def updated(state, action):
    summary, rec, ts = action.payload
    return StatsStreamState(summary=summary, rec=rec, ts=ts, running=True)


stats_reducer: Reducer = handle_actions(
    {
        START_STATS_RESPONSE: started,
        STATS_UPDATE: updated,
        STATS_KILL_RESPONSE: lambda state, action: StatsStreamState(),
        ERROR_STATS_INIT: failed,
        ERROR_STATS_TERM: failed,
    },
    StatsStreamState(),
)
