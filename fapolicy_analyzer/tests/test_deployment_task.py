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

import threading

import pytest
from gi.repository import GLib

from fapolicy_analyzer.ui.deployment_task import deployment_task


def test_deployment_keeps_gtk_responsive_and_returns_worker_errors():
    owner = threading.get_ident()
    painted = threading.Event()
    loop = GLib.MainLoop()
    failures = []

    def check():
        assert threading.get_ident() != owner
        assert painted.wait(3)
        raise RuntimeError("native checker rejected line 7")

    def run():
        try:
            GLib.idle_add(painted.set)
            with pytest.raises(RuntimeError, match="line 7"):
                deployment_task(check)
            assert deployment_task(lambda: ["rules"]) == ["rules"]
        except BaseException as error:
            failures.append(error)
        finally:
            loop.quit()

    GLib.idle_add(run)
    loop.run()
    if failures:
        raise failures[0]
