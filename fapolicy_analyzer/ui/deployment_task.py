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


from concurrent.futures import ThreadPoolExecutor
from locale import gettext as _
from typing import Callable, TypeVar

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk

T = TypeVar("T")


def deployment_task(task: Callable[[], T]) -> T:
    """Wait for a worker while letting GTK repaint and process timers.

    The deployment operation owns a short-lived subscription. Finish the
    operation before returning, and keep Redux dispatch on the calling thread.
    """
    if not GLib.MainContext.default().is_owner():
        return task()

    parent = next((w for w in Gtk.Window.list_toplevels() if w.is_active()), None)
    dialog = Gtk.Dialog(title=_("Deploy Changes"), transient_for=parent, modal=True)
    dialog.set_deletable(False)
    dialog.connect("delete-event", lambda *_: True)
    spinner = Gtk.Spinner()
    spinner.set_size_request(36, 36)
    dialog.get_content_area().set_border_width(20)
    dialog.get_content_area().add(spinner)
    spinner.start()
    loop = GLib.MainLoop()
    try:
        # Avoid a new window flashing for quick checks. Block interaction
        # immediately, including while waiting for the progress indicator.
        sensitive = parent is not None and parent.get_sensitive()
        if sensitive:
            parent.set_sensitive(False)
        with ThreadPoolExecutor(max_workers=1) as pool:
            result = pool.submit(task)
            result.add_done_callback(lambda _: GLib.idle_add(loop.quit))
            timer = GLib.timeout_source_new(250)
            timer.set_callback(lambda *_: dialog.show_all())
            timer.attach()
            try:
                loop.run()
            finally:
                timer.destroy()
            return result.result()
    finally:
        dialog.destroy()
        if sensitive:
            parent.set_sensitive(True)
