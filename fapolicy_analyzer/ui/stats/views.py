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
from math import nan

from matplotlib.backends.backend_gtk3agg import FigureCanvasGTK3Agg as FigureCanvas
from matplotlib.collections import LineCollection
from matplotlib.figure import Figure
from matplotlib.ticker import FuncFormatter, MaxNLocator

from fapolicy_analyzer.ui.configs import Colors


def _points(times, values, resets):
    """Break the line before a reset and at each unavailable measurement."""
    x, y = [], []
    for i, (time, value) in enumerate(zip(times, values)):
        if i and resets and resets[i]:
            x.append(time)
            y.append(nan)
        x.append(time)
        y.append(value if value is not None else nan)
    return x, y


class CacheChart:
    def __init__(self, title, labels):
        figure = Figure(figsize=(4, 2), dpi=100, facecolor=Colors.SURFACE)
        self.canvas = FigureCanvas(figure)
        self.canvas.set_size_request(250, 158)
        figure.subplots_adjust(left=0.15, right=0.90, bottom=0.20, top=0.78)
        self.axis = figure.add_subplot(facecolor=Colors.SURFACE)
        self.axis.set_title(title, fontsize=10)
        self.axis.tick_params(labelsize=8)
        self.axis.yaxis.set_major_locator(MaxNLocator(nbins=4, integer=True))
        self.axis.yaxis.get_offset_text().set_fontsize(8)
        self.axis.grid(axis="y", alpha=0.25)
        self.axis.set_xticks([])
        self.axis.yaxis.set_visible(False)
        self.lines = [self.axis.plot([], [], marker="o", markersize=3, label=label)[0] for label in labels]
        self.axis.legend(fontsize=8, ncol=2)
        self.boundaries = LineCollection(
            [], transform=self.axis.get_xaxis_transform(), colors="#a51d2d", linestyles="dashed", linewidths=1
        )
        self.axis.add_collection(self.boundaries, autolim=False)
        self.empty = self.axis.text(
            0.5, 0.4, _("No measurements"), transform=self.axis.transAxes, fontsize=9, ha="center"
        )

    def update(self, times, first, second, resets=()):
        for line, values in zip(self.lines, (first, second)):
            line.set_data(*_points(times, values, resets))
        has_data = any(value is not None for series in (first, second) for value in series)
        self.empty.set_visible(not has_data)
        self.axis.yaxis.set_visible(has_data)
        self.boundaries.set_segments([[(t, 0), (t, 1)] for t, reset in zip(times, resets) if reset])
        self.axis.relim()
        self.axis.autoscale_view(scalex=False)
        # Use actual observation times even when only one report is present.
        if times:
            start, end = min(times), max(times)
            span = end - start
            margin = span * 0.05 if span else 1
            self.axis.set_xlim(start - margin, end + margin)
            self.axis.set_xticks([start] if not span else [start, end])
            fmt = "%H:%M:%S.%f" if 0 < span < 1 else "%H:%M:%S"
            self.axis.xaxis.set_major_formatter(FuncFormatter(lambda t, _: datetime.fromtimestamp(t).strftime(fmt)))
        else:
            self.axis.set_xticks([])
        self.canvas.draw_idle()
