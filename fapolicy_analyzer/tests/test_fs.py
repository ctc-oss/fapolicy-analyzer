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

import subprocess

from fapolicy_analyzer.util.fs import sha


def test_sha(tmp_path):
    path = tmp_path / "now_is_the_time.tmp.txt"
    path.write_text("Now is the time for all good men to come to the aid of their country\n", encoding="utf-8")
    expected = subprocess.check_output(["sha256sum", path], text=True).split()[0]
    assert sha(str(path)) == expected
