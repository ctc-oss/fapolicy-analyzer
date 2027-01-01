#!/usr/bin/env python3

# Copyright Concurrent Technologies Corporation 2026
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

"""Minimal fake systemd for testing fapolicyd start/stop over D-Bus.
Logs every call to the file given as argv[1]."""
import sys, time
import dbus, dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

LOG = open(sys.argv[1], "a", buffering=1)
def log(msg): LOG.write(f"{time.strftime('%H:%M:%S')} {msg}\n")

state = {"active": "active"}
UNIT = "/org/freedesktop/systemd1/unit/fapolicyd_2eservice"

class Manager(dbus.service.Object):
    @dbus.service.method("org.freedesktop.systemd1.Manager", in_signature="ss", out_signature="o")
    def StopUnit(self, name, mode):
        log(f"StopUnit {name} {mode}")
        state["active"] = "deactivating"
        GLib.timeout_add(800, lambda: state.update(active="inactive") or False)
        return dbus.ObjectPath("/org/freedesktop/systemd1/job/1")
    @dbus.service.method("org.freedesktop.systemd1.Manager", in_signature="ss", out_signature="o")
    def StartUnit(self, name, mode):
        log(f"StartUnit {name} {mode}")
        state["active"] = "activating"
        GLib.timeout_add(800, lambda: state.update(active="active") or False)
        return dbus.ObjectPath("/org/freedesktop/systemd1/job/2")

class Unit(dbus.service.Object):
    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, iface, prop):
        value = {"ActiveState": state["active"], "LoadState": "loaded"}.get(prop, "")
        return dbus.String(value, variant_level=1)
    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}")
    def GetAll(self, iface):
        return {"ActiveState": state["active"], "LoadState": "loaded"}

DBusGMainLoop(set_as_default=True)
bus = dbus.bus.BusConnection(sys.argv[2])
name = dbus.service.BusName("org.freedesktop.systemd1", bus)
Manager(bus, "/org/freedesktop/systemd1")
Unit(bus, UNIT)
log("fake systemd ready")
GLib.MainLoop().run()
