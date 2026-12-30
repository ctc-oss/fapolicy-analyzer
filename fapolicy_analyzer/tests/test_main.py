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
import os
import stat
import subprocess
import sys
from pathlib import Path
from unittest.mock import patch

import pytest

from fapolicy_analyzer.ui.__main__ import _LogFileHandler, main
from fapolicy_analyzer.ui.session_manager import sessionManager
from fapolicy_analyzer.util.xdg_utils import app_state_dir_prefix


@pytest.mark.parametrize("env", [{"SSH_TTY": "/dev/pts/0"}, {"DISPLAY": ""}])
def test_launcher_requires_display_before_authentication(env, tmp_path):
    launcher = Path(__file__).resolve().parents[2] / "bin" / "fapolicy-analyzer"
    # An empty search path keeps the real Polkit programs out of the test.
    result = subprocess.run(
        ["/bin/bash", str(launcher), "-vv"],
        env={**env, "PATH": str(tmp_path)},
        capture_output=True,
        text=True,
        timeout=5,
    )
    assert result.returncode == 1
    assert not result.stdout
    assert "DISPLAY" in result.stderr and "ssh -X" in result.stderr
    assert len(result.stderr.splitlines()) == 1


@pytest.mark.parametrize("option", ["-vv", "--help"])
def test_unavailable_display_stops_before_startup(mocker, option, capsys):
    mocker.patch.object(sys, "argv", ["prog", option])
    mocker.patch("fapolicy_analyzer.ui.__main__.Gdk.Display.get_default", return_value=None)
    configure = mocker.patch("fapolicy_analyzer.ui.__main__._configure")
    with pytest.raises(SystemExit) as exit_info:
        main()
    configure.assert_not_called()
    if option == "--help":
        assert exit_info.value.code == 0
        assert "--verbose" in capsys.readouterr().out
    else:
        assert "ssh -X" in str(exit_info.value)


@pytest.fixture
def package_log(tmp_path, monkeypatch):
    directory = tmp_path / "fapolicy-analyzer"
    monkeypatch.setattr("fapolicy_analyzer.ui.__main__._RPM_LOG_DIR", str(directory))
    monkeypatch.setattr("fapolicy_analyzer.util.xdg_utils.app_log_dir", lambda: str(directory))
    return directory / "fapolicy-analyzer.log"


@pytest.mark.parametrize("mask", [0o022, 0o027, 0o077])
def test_new_package_log_mode(package_log, mask):
    previous = os.umask(mask)
    try:
        handler = _LogFileHandler()
        handler.handle(logging.makeLogRecord({"msg": "first launch"}))
        handler.close()
    finally:
        current = os.umask(previous)
    assert current == mask
    assert stat.S_IMODE(package_log.parent.stat().st_mode) == 0o700
    assert stat.S_IMODE(package_log.stat().st_mode) == 0o640
    assert package_log.read_text() == "first launch\n"


@pytest.mark.parametrize("old_mode, expected", [(0o600, 0o600), (0o640, 0o640), (0o644, 0o640)])
def test_existing_package_log_mode(package_log, old_mode, expected):
    package_log.parent.mkdir(mode=0o700)
    package_log.write_text("old log")
    package_log.chmod(old_mode)
    _LogFileHandler().close()
    assert stat.S_IMODE(package_log.stat().st_mode) == expected
    assert package_log.read_text() == ""


@pytest.mark.parametrize("link", [os.symlink, os.link])
def test_refuse_linked_log(tmp_path, package_log, link):
    target = tmp_path / "unrelated"
    target.write_text("unchanged")
    target.chmod(0o644)
    package_log.parent.mkdir(mode=0o700)
    link(target, package_log)
    with pytest.raises(OSError):
        _LogFileHandler()
    assert target.read_text() == "unchanged"
    assert stat.S_IMODE(target.stat().st_mode) == 0o644


def test_refuse_linked_log_directory(tmp_path, package_log):
    package_log.parent.symlink_to(tmp_path)
    with pytest.raises(OSError):
        _LogFileHandler()
    assert not package_log.exists()


def test_new_xdg_log_is_private(tmp_path, feature_xdg):
    _LogFileHandler().close()
    path = tmp_path / ".local/state/fapolicy-analyzer/fapolicy-analyzer.log"
    assert stat.S_IMODE(path.stat().st_mode) == 0o600


@pytest.fixture
def session(mocker):
    mocker.patch("fapolicy_analyzer.ui.__main__._LogFileHandler")
    mocker.patch("fapolicy_analyzer.ui.__main__.init_native_logging")
    sessionManager.__init__()
    logging.root.setLevel(logging.WARNING)
    yield sessionManager

    # Reset global objects because they persist between tests.
    sessionManager.__init__()
    logging.root.setLevel(logging.WARNING)


@pytest.fixture
def mocks(mocker):
    return (
        mocker.patch("fapolicy_analyzer.ui.splash_screen.SplashScreen"),
        mocker.patch("fapolicy_analyzer.ui.__main__.Gtk"),
        mocker.patch("fapolicy_analyzer.ui.store.init_store"),
    )


@pytest.fixture
def feature_xdg(mocker, monkeypatch, tmp_path):
    monkeypatch.setenv("HOME", str(tmp_path))
    _home = os.path.expanduser("~")
    fapa = "fapolicy-analyzer"
    mocker.patch(
        "fapolicy_analyzer.util.xdg_utils.app_log_dir",
        return_value=os.path.join(_home, ".local", "state", fapa),
    )
    mocker.patch(
        "fapolicy_analyzer.util.xdg_utils.app_data_dir",
        return_value=os.path.join(_home, ".local", ".share", fapa),
    )
    mocker.patch(
        "fapolicy_analyzer.util.xdg_utils.app_config_dir",
        return_value=os.path.join(_home, ".config", fapa),
    )


@pytest.fixture
def feature_no_xdg(mocker):
    mocker.patch("fapolicy_analyzer.util.xdg_utils.os.path.exists", return_value=False)
    mocker.patch("fapolicy_analyzer.util.xdg_utils.os.makedirs", side_effect=PermissionError)
    fapa = "fapolicy-analyzer"
    mocker.patch(
        "fapolicy_analyzer.util.xdg_utils.app_log_dir",
        return_value=os.path.join("/var", "log", fapa),
    )
    mocker.patch(
        "fapolicy_analyzer.util.xdg_utils.app_data_dir",
        return_value=os.path.join("/usr", "lib", fapa),
    )
    mocker.patch(
        "fapolicy_analyzer.util.xdg_utils.app_config_dir",
        return_value=os.path.join("/etc", fapa),
    )


@pytest.mark.usefixtures("mocks", "session", "feature_xdg")
def test_parse_args_no_options_w_xdg():
    """Create and use the ~/.local/ directory for tmp session files"""
    testargs = ["prog"]
    _home = os.path.expanduser("~")

    xdg_state_home = os.path.join(_home, ".local", ".share")
    expectTmpPath = xdg_state_home + "/fapolicy-analyzer/fapolicy-analyzer.tmp"
    with patch.object(sys, "argv", testargs):
        main()

        assert logging.getLogger().level == logging.WARNING
        assert not sessionManager._SessionManager__bAutosaveEnabled
        assert sessionManager._SessionManager__iTmpFileCount == 2
        assert sessionManager._SessionManager__tmpFileBasename == expectTmpPath


@pytest.mark.usefixtures("mocks", "session", "feature_no_xdg")
def test_parse_args_no_options_wo_xdg():
    """Attempt to create and use the /usr/lib/fapolicy-analyzer/ directory for
    tmp session files, however process does not have privileges. Fall back to
    /tmp/"""

    testargs = ["prog"]

    expectTmpPath = "/tmp/fapolicy-analyzer.tmp"
    with patch.object(sys, "argv", testargs):
        main()

        assert logging.getLogger().level == logging.WARNING
        assert not sessionManager._SessionManager__bAutosaveEnabled
        assert sessionManager._SessionManager__iTmpFileCount == 2
        assert sessionManager._SessionManager__tmpFileBasename == expectTmpPath


@pytest.mark.usefixtures("mocks", "session")
def test_parse_args_all_options():
    testargs = ["prog", "-v", "-a", "-s", "/tmp/TmpFileTemplate.tmp", "-c", "3"]
    with patch.object(sys, "argv", testargs):
        main()

        assert logging.getLogger().level == logging.WARNING
        assert sessionManager._SessionManager__bAutosaveEnabled
        assert sessionManager._SessionManager__iTmpFileCount == 3
        assert (
            sessionManager._SessionManager__tmpFileBasename
            == "/tmp/TmpFileTemplate.tmp"
        )


@pytest.mark.usefixtures("session", "feature_xdg")
def test_main_no_options_w_xdg(mocks):
    testargs = ["prog"]
    _home = os.path.expanduser("~")
    xdg_state_home = os.path.join(_home, ".local", ".share")
    expectTmpPath = xdg_state_home + "/fapolicy-analyzer/fapolicy-analyzer.tmp"

    with patch.object(sys, "argv", testargs):
        mockSplash, mockGtk, mockStore = mocks
        main()

        assert logging.getLogger().level == logging.WARNING
        assert not sessionManager._SessionManager__bAutosaveEnabled
        assert sessionManager._SessionManager__iTmpFileCount == 2
        assert sessionManager._SessionManager__tmpFileBasename == expectTmpPath
        mockSplash.assert_called_once()
        mockGtk.main.assert_called_once()
        mockStore.assert_called_once()


@pytest.mark.usefixtures("session", "feature_no_xdg")
def test_main_no_options_wo_xdg(mocks):
    """Attempt to create and use the /usr/lib/fapolicy-analyzer/ directory for
    tmp session files, however process does not have privileges. Fall back to
    /tmp/"""

    testargs = ["prog"]
    expectTmpPath = "/tmp/fapolicy-analyzer.tmp"

    with patch.object(sys, "argv", testargs):
        mockSplash, mockGtk, mockStore = mocks
        main()

        assert logging.getLogger().level == logging.WARNING
        assert not sessionManager._SessionManager__bAutosaveEnabled
        assert sessionManager._SessionManager__iTmpFileCount == 2
        assert sessionManager._SessionManager__tmpFileBasename == expectTmpPath
        mockSplash.assert_called_once()
        mockGtk.main.assert_called_once()
        mockStore.assert_called_once()


@pytest.mark.usefixtures("session")
def test_main_all_options(mocks):
    """As above, the '-s' option should overide the XDG_STATE_HOME env"""
    testargs = ["prog", "-v", "-a", "-s", "/tmp/TmpFileTemplate.tmp", "-c", "3"]

    with patch.object(sys, "argv", testargs):
        mockSplash, mockGtk, mockStore = mocks
        main()

        assert logging.getLogger().level == logging.WARNING
        assert sessionManager._SessionManager__bAutosaveEnabled
        assert sessionManager._SessionManager__iTmpFileCount == 3
        assert (
            sessionManager._SessionManager__tmpFileBasename
            == "/tmp/TmpFileTemplate.tmp"
        )
        mockSplash.assert_called_once()
        mockGtk.main.assert_called_once()
        mockStore.assert_called_once()


def test_xdg_state_dir_prefix_w_exception(mocker):
    """Simulate a directory creation failure to execute the exception
    handling code.
    """
    mocker.patch("os.path.exists", return_value=False)
    mockMakeDirs = mocker.patch("os.makedirs", side_effect=IOError)
    generatedFullPath = app_state_dir_prefix("FapTestTmp")
    mockMakeDirs.assert_called()
    assert generatedFullPath == "/tmp/FapTestTmp"
