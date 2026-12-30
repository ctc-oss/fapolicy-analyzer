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


from datetime import datetime
from locale import gettext as _

from reactivex.operators import distinct_until_changed

from fapolicy_analyzer import signal_flush_cache
from fapolicy_analyzer.events import Events
from fapolicy_analyzer.ui.actions import NotificationType, add_notification, start_stats, stop_stats
from fapolicy_analyzer.ui.reducers.stats_reducer import StatsStreamState
from fapolicy_analyzer.ui.stats.views import CacheChart
from fapolicy_analyzer.ui.store import dispatch, get_stats_feature
from fapolicy_analyzer.ui.ui_page import UIAction, UIPage
from fapolicy_analyzer.ui.ui_widget import UIConnectedWidget, configure_literal_label


def _timestamp(time):
    return datetime.fromtimestamp(time).strftime("%Y-%m-%d %H:%M:%S") if time is not None else _("Unavailable")


class StatsViewPage(UIConnectedWidget, UIPage, Events):
    def __init__(self):
        stream = get_stats_feature().pipe(distinct_until_changed())
        UIConnectedWidget.__init__(self, feature=stream, on_next=self.on_event)
        self.__events__ = []
        self._unsaved_changes = False
        Events.__init__(self)
        actions = {
            "stats": [
                UIAction(
                    "Flush",
                    "Flush Cache",
                    "edit-clear",
                    {"clicked": self.on_flush_cache_clicked},
                )
            ],
        }
        UIPage.__init__(self, actions)
        self.status = self.get_object("statsStatus")
        self.summary = self.get_object("profilerOutput")
        configure_literal_label(self.summary, monospace=True)
        cache = (_("Hits"), _("Misses"))
        types = (_("Object"), _("Subject"))
        self.objects = CacheChart(_("Object Cache"), cache)
        self.subjects = CacheChart(_("Subject Cache"), cache)
        self.slots = CacheChart(_("Slots Used"), types)
        self.evictions = CacheChart(_("Cache Evictions"), types)
        for chart in (self.objects, self.subjects, self.slots):
            self.get_object("rbox").pack_start(chart.canvas, True, True, 0)
            chart.canvas.show()
        self.get_object("lbox").pack_start(self.evictions.canvas, False, True, 0)
        self.evictions.canvas.show()

        self._owner = object()
        self.get_ref().connect("destroy", self._on_destroy)
        dispatch(start_stats(self._owner))

    def _on_destroy(self, widget):
        # GTK can destroy this widget directly or through UIWidget.dispose().
        super()._dispose()
        dispatch(stop_stats(self._owner))

    def on_event(self, stats: StatsStreamState):
        self.summary.set_text(stats.summary or "")
        if stats.ts is None:
            self.status.set_text(_("Waiting for reports") if stats.running else _("Statistics unavailable"))
            return
        ts = stats.ts
        times = ts.timestamps()
        resets = ts.resets()
        status = [
            _("State  {time}").format(time=_timestamp(stats.rec.state_timestamp())),
            _("Metrics  {time}").format(time=_timestamp(stats.rec.metrics_timestamp())),
        ]
        if any(resets):
            status.append(_("Dashed lines mark counter resets"))
        if stats.rec.error():
            status.append(_("Report unavailable. Retrying…"))
        self.status.set_text("\n".join(status))
        self.objects.update(times, ts.object_hits(), ts.object_misses(), resets)
        self.subjects.update(times, ts.subject_hits(), ts.subject_misses(), resets)
        self.evictions.update(times, ts.object_evictions(), ts.subject_evictions(), resets)
        self.slots.update(ts.state_timestamps(), ts.object_slots_in_use(), ts.subject_slots_in_use())

    def on_flush_cache_clicked(self, _button):
        try:
            signal_flush_cache()
        except RuntimeError as error:
            dispatch(add_notification(str(error), NotificationType.ERROR))
        else:
            dispatch(add_notification(_("Cache flush requested. Activation is unconfirmed.")))
