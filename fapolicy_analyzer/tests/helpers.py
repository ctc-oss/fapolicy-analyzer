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
import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Pango
from time import sleep


def refresh_gui(delay=0.1, max_retries=1):
    while Gtk.events_pending():
        Gtk.main_iteration_do(blocking=False)
    sleep(delay)
    if Gtk.events_pending() and max_retries:
        refresh_gui(max_retries=max_retries - 1)
    elif Gtk.events_pending:
        logging.warning("helpers::refresh_gui::Exceeded max_retries")


def assert_literal_wrap(label, value):
    assert label.get_line_wrap() and label.get_line_wrap_mode() == Pango.WrapMode.WORD_CHAR
    scroll = label.get_ancestor(Gtk.ScrolledWindow)
    assert scroll.get_policy()[0] == Gtk.PolicyType.NEVER
    start = label.get_text().index(value)
    end = start + len(value)
    label.select_region(start, end)
    assert label.get_selection_bounds() == (True, start, end)

    # Copying the text alone cannot detect Pango's display-only hyphens.
    layout = label.get_layout().copy()
    layout.set_width(110 * Pango.SCALE)
    assert layout.is_wrapped()
    assert not any(
        run.item.analysis.flags & Pango.ANALYSIS_FLAG_NEED_HYPHEN
        for line in layout.get_lines_readonly()
        for run in line.runs
    )
