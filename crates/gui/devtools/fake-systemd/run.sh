#!/bin/bash
# Start a private "system" bus with a fake systemd that answers for fapolicyd.service,
# for exercising daemon start/stop and Deploy without a real fapolicyd.
#
#   eval "$(crates/gui/devtools/fake-systemd/run.sh)"   # exports DBUS_SYSTEM_BUS_ADDRESS
#   target/debug/fapolicy-analyzer-gui ...
#
# Calls are logged to $FAKE_SYSTEMD_DIR/calls.log. Needs dbus-daemon and dbus-python
# (python3-dbus, python3-gobject). Stop with: kill $FAKE_SYSTEMD_PIDS
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
dir="${FAKE_SYSTEMD_DIR:-$(mktemp -d)}"
socket="$dir/system_bus_socket"
cat > "$dir/bus.conf" <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>system</type>
  <listen>unix:path=$socket</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow user="*"/><allow own="*"/><allow send_type="method_call"/>
    <allow send_destination="*"/><allow receive_sender="*"/>
  </policy>
</busconfig>
CONF
dbus-daemon --config-file="$dir/bus.conf" --nofork >"$dir/dbus.log" 2>&1 &
bus_pid=$!
for _ in $(seq 50); do [ -S "$socket" ] && break; sleep 0.1; done
"${PYTHON:-python3}" "$here/fake_systemd.py" "$dir/calls.log" "unix:path=$socket" >"$dir/fake.log" 2>&1 &
fake_pid=$!
sleep 1
echo "export DBUS_SYSTEM_BUS_ADDRESS=unix:path=$socket"
echo "export FAKE_SYSTEMD_DIR=$dir"
echo "export FAKE_SYSTEMD_PIDS='$bus_pid $fake_pid'"
