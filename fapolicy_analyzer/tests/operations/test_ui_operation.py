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

from unittest.mock import MagicMock

import pytest
from fapolicy_analyzer.ui.operations.ui_operation import UIOperation


@pytest.fixture
def op(monkeypatch):
    monkeypatch.setattr(UIOperation, "__abstractmethods__", set())
    return UIOperation()


@pytest.mark.parametrize("method", ["get_text", "get_icon", "run", "dispose"])
def test_default_operation(op, method):
    assert getattr(op, method)() is None


def test_calls_dispose(op):
    cleanup = MagicMock()
    with op as active:
        active.dispose = cleanup
    cleanup.assert_called_once_with()
